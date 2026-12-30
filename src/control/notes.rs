use std::io::{Read, Write};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use chrono::Utc;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::prediction::open_db;

const DEFAULT_PIN_LIMIT: usize = 5;
const MAX_PIN_LIMIT: usize = 50;
const CONTENT_PREFIX: &str = "ZLIB1:";

fn compress_content(content: &str) -> Result<String, String> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(content.as_bytes())
        .map_err(|error| format!("压缩笔记内容失败: {error}"))?;
    let bytes = encoder
        .finish()
        .map_err(|error| format!("压缩笔记内容失败: {error}"))?;
    Ok(format!("{CONTENT_PREFIX}{}", BASE64.encode(bytes)))
}

fn decompress_content(content: &str) -> String {
    let Some(encoded) = content.strip_prefix(CONTENT_PREFIX) else {
        return content.to_string();
    };
    let Ok(bytes) = BASE64.decode(encoded) else {
        return content.to_string();
    };
    let mut decoder = ZlibDecoder::new(&bytes[..]);
    let mut decoded = String::new();
    if decoder.read_to_string(&mut decoded).is_ok() {
        decoded
    } else {
        content.to_string()
    }
}

#[derive(Debug, Serialize)]
pub struct Note {
    pub id: i64,
    pub symbol: String,
    pub symbol_name: String,
    pub title: String,
    pub content: String,
    pub created_at: String,
    pub updated_at: String,
    pub pinned: bool,
    pub pin_order: i64,
}

#[derive(Debug, Serialize)]
pub struct NoteList {
    pub items: Vec<Note>,
    pub pin_limit: usize,
}

#[derive(Debug, Serialize)]
pub struct NotePinState {
    pub id: i64,
    pub pinned: bool,
    pub pinned_count: usize,
    pub pin_limit: usize,
}

#[derive(Debug, Deserialize)]
pub struct NoteInput {
    pub title: String,
    pub content: String,
    #[serde(default)]
    pub symbol: Option<String>,
    #[serde(default, alias = "name")]
    pub symbol_name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct NoteUpdate {
    pub id: i64,
    pub title: String,
    pub content: String,
}

#[derive(Debug, Deserialize)]
pub struct NoteId {
    pub id: i64,
}

#[derive(Debug, Deserialize)]
pub struct NotePinInput {
    pub id: i64,
    pub pinned: bool,
}

#[derive(Debug, Deserialize)]
pub struct NotePinLimitInput {
    pub pin_limit: usize,
}

fn normalize(input: NoteInput) -> (String, String, String, String) {
    let title = input.title.trim();
    let title = if title.is_empty() {
        "未命名笔记".to_string()
    } else {
        title.to_string()
    };
    let symbol = input.symbol.unwrap_or_default().trim().to_string();
    let symbol_name = if symbol.is_empty() {
        String::new()
    } else {
        input
            .symbol_name
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    (symbol, symbol_name, title, input.content)
}

fn lookup_local_symbol_name(conn: &Connection, symbol: &str) -> Result<Option<String>, String> {
    if symbol.trim().is_empty() {
        return Ok(None);
    }
    let name: Option<String> = conn
        .query_row(
            "SELECT name FROM watchlist
             WHERE symbol=?1 AND TRIM(name) != '' AND name != symbol
             UNION ALL
             SELECT name FROM holder_monitor
             WHERE symbol=?1 AND TRIM(name) != '' AND name != symbol
             LIMIT 1",
            params![symbol],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    Ok(name
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty()))
}

fn resolve_symbol_name(
    conn: &Connection,
    symbol: &str,
    provided: &str,
) -> Result<String, String> {
    if symbol.is_empty() {
        return Ok(String::new());
    }
    let provided = provided.trim();
    if !provided.is_empty() {
        return Ok(provided.to_string());
    }
    Ok(lookup_local_symbol_name(conn, symbol)?.unwrap_or_default())
}

fn row_to_note(row: &rusqlite::Row<'_>) -> Result<Note, rusqlite::Error> {
    Ok(Note {
        id: row.get(0)?,
        title: row.get(1)?,
        content: decompress_content(&row.get::<_, String>(2)?),
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
        pinned: row.get::<_, i64>(5)? != 0,
        pin_order: row.get(6)?,
        symbol: row.get(7)?,
        symbol_name: row.get(8)?,
    })
}

fn get(conn: &Connection, id: i64) -> Result<Option<Note>, String> {
    conn.query_row(
        "SELECT id, title, content, created_at, updated_at, pinned, pin_order, symbol, symbol_name
         FROM notes WHERE id=?1",
        params![id],
        row_to_note,
    )
    .optional()
    .map_err(|error| error.to_string())
}

fn read_pin_limit(conn: &Connection) -> Result<usize, String> {
    let value: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key='note_pin_limit'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let limit = value
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(DEFAULT_PIN_LIMIT);
    Ok(limit.min(MAX_PIN_LIMIT))
}

fn pinned_ids(conn: &Connection) -> Result<Vec<i64>, String> {
    let mut statement = conn
        .prepare(
            "SELECT id FROM notes WHERE pinned=1
             ORDER BY pin_order ASC, updated_at DESC, id DESC",
        )
        .map_err(|error| error.to_string())?;
    statement
        .query_map([], |row| row.get(0))
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())
}

pub fn get_pin_limit() -> Result<usize, String> {
    read_pin_limit(&open_db()?)
}

pub fn set_pin_limit(limit: usize) -> Result<usize, String> {
    let conn = open_db()?;
    let limit = limit.min(MAX_PIN_LIMIT);
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('note_pin_limit', ?1)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![limit.to_string()],
    )
    .map_err(|error| error.to_string())?;

    let pinned = pinned_ids(&conn)?;
    for id in pinned.iter().skip(limit) {
        conn.execute(
            "UPDATE notes SET pinned=0, pin_order=0 WHERE id=?1",
            params![id],
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(limit)
}

pub fn set_pin(id: i64, pinned: bool) -> Result<NotePinState, String> {
    let conn = open_db()?;
    let limit = read_pin_limit(&conn)?;
    let exists = get(&conn, id)?.is_some();
    if !exists {
        return Err("笔记不存在".to_string());
    }

    if pinned {
        let current = pinned_ids(&conn)?;
        if !current.contains(&id) && current.len() >= limit {
            return Err(format!("最多置顶 {limit} 篇，请先取消其他置顶"));
        }
        conn.execute(
            "UPDATE notes SET pinned=1, pin_order=?2 WHERE id=?1",
            params![id, current.len() as i64 + 1],
        )
        .map_err(|error| error.to_string())?;
    } else {
        conn.execute(
            "UPDATE notes SET pinned=0, pin_order=0 WHERE id=?1",
            params![id],
        )
        .map_err(|error| error.to_string())?;
    }

    Ok(NotePinState {
        id,
        pinned,
        pinned_count: pinned_ids(&conn)?.len(),
        pin_limit: limit,
    })
}

pub fn list(symbol_filter: Option<&str>) -> Result<NoteList, String> {
    let conn = open_db()?;
    let filter = symbol_filter.unwrap_or("").trim();
    let mut statement = conn
        .prepare(
            "SELECT id, title, content, created_at, updated_at, pinned, pin_order, symbol, symbol_name
             FROM notes
             WHERE ?1 = '' OR symbol = ?1
             ORDER BY pinned DESC, pin_order ASC, updated_at DESC, id DESC",
        )
        .map_err(|error| error.to_string())?;
    let mut items = statement
        .query_map(params![filter], row_to_note)
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    drop(statement);

    for note in &mut items {
        if note.symbol.is_empty() || !note.symbol_name.trim().is_empty() {
            continue;
        }
        if let Some(name) = lookup_local_symbol_name(&conn, &note.symbol)? {
            conn.execute(
                "UPDATE notes SET symbol_name=?1 WHERE id=?2 AND TRIM(symbol_name) = ''",
                params![name, note.id],
            )
            .map_err(|error| error.to_string())?;
            note.symbol_name = name;
        }
    }

    Ok(NoteList {
        items,
        pin_limit: read_pin_limit(&conn)?,
    })
}

pub fn add(input: NoteInput) -> Result<Note, String> {
    let (symbol, symbol_name, title, content) = normalize(input);
    let content = compress_content(&content)?;
    let now = Utc::now().to_rfc3339();
    let conn = open_db()?;
    let symbol_name = resolve_symbol_name(&conn, &symbol, &symbol_name)?;
    conn.execute(
        "INSERT INTO notes (title, content, created_at, updated_at, symbol, symbol_name)
         VALUES (?1, ?2, ?3, ?3, ?4, ?5)",
        params![title, content, now, symbol, symbol_name],
    )
    .map_err(|error| error.to_string())?;
    get(&conn, conn.last_insert_rowid())?.ok_or_else(|| "保存笔记失败".to_string())
}

pub fn update(input: NoteUpdate) -> Result<Option<Note>, String> {
    let (_, _, title, content) = normalize(NoteInput {
        title: input.title,
        content: input.content,
        symbol: None,
        symbol_name: None,
    });
    let content = compress_content(&content)?;
    let now = Utc::now().to_rfc3339();
    let conn = open_db()?;
    conn.execute(
        "UPDATE notes SET title=?1, content=?2, updated_at=?3 WHERE id=?4",
        params![title, content, now, input.id],
    )
    .map_err(|error| error.to_string())?;
    get(&conn, input.id)
}

pub fn remove(id: i64) -> Result<(), String> {
    let conn = open_db()?;
    conn.execute("DELETE FROM notes WHERE id=?1", params![id])
        .map_err(|error| error.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_symbol_and_title() {
        let (symbol, symbol_name, title, content) = normalize(NoteInput {
            title: "  ".to_string(),
            content: "正文".to_string(),
            symbol: Some(" sh600000 ".to_string()),
            symbol_name: Some(" 浦发银行 ".to_string()),
        });
        assert_eq!(symbol, "sh600000");
        assert_eq!(symbol_name, "浦发银行");
        assert_eq!(title, "未命名笔记");
        assert_eq!(content, "正文");
    }

    #[test]
    fn compresses_and_restores_content() {
        let original = "<p>交易心得</p>".repeat(20);
        let stored = compress_content(&original).unwrap();
        assert!(stored.starts_with(CONTENT_PREFIX));
        assert!(stored.len() < original.len());
        assert_eq!(decompress_content(&stored), original);
    }

    #[test]
    fn keeps_legacy_uncompressed_content() {
        let legacy = "<p>旧笔记</p>";
        assert_eq!(decompress_content(legacy), legacy);
        assert_eq!(decompress_content("ZLIB1:not-base64"), "ZLIB1:not-base64");
    }
}
