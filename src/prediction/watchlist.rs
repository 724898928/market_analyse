use chrono::Utc;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use super::db::open_db;

const DEFAULT_PIN_LIMIT: usize = 5;
const MAX_PIN_LIMIT: usize = 50;

#[derive(Serialize)]
pub struct WatchItem {
    pub symbol: String,
    pub name: String,
    pub created_at: String,
    pub analyzed_at: String,
    pub hits: i64,
    pub pinned: bool,
}

#[derive(Serialize)]
pub struct WatchList {
    pub items: Vec<WatchItem>,
    pub pin_limit: usize,
}

#[derive(Serialize)]
pub struct PinState {
    pub symbol: String,
    pub pinned: bool,
    pub pinned_count: usize,
    pub pin_limit: usize,
}

fn clean_watch_input(symbol: &str, name: &str) -> (String, String) {
    let symbol = symbol.trim().to_string();
    let name = name.trim();
    let name = if name.is_empty() {
        symbol.clone()
    } else {
        name.to_string()
    };
    (symbol, name)
}

fn read_pin_limit(conn: &rusqlite::Connection) -> Result<usize, String> {
    let value: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key='pin_limit'",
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

fn pinned_symbols(conn: &rusqlite::Connection) -> Result<Vec<String>, String> {
    let mut statement = conn
        .prepare(
            "SELECT symbol FROM watchlist WHERE pinned=1
             ORDER BY pin_order ASC, analyzed_at DESC, created_at DESC",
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
        "INSERT INTO settings (key, value) VALUES ('pin_limit', ?1)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![limit.to_string()],
    )
    .map_err(|error| error.to_string())?;

    let pinned = pinned_symbols(&conn)?;
    for symbol in pinned.iter().skip(limit) {
        conn.execute(
            "UPDATE watchlist SET pinned=0, pin_order=0 WHERE symbol=?1",
            params![symbol],
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(limit)
}

pub fn set_pin(symbol: &str, pinned: bool) -> Result<PinState, String> {
    let symbol = symbol.trim();
    if symbol.is_empty() {
        return Err("请输入股票代码".to_string());
    }
    let conn = open_db()?;
    let limit = read_pin_limit(&conn)?;
    let exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM watchlist WHERE symbol=?1)",
            params![symbol],
            |row| row.get::<_, i64>(0),
        )
        .map(|value| value != 0)
        .map_err(|error| error.to_string())?;
    if !exists {
        return Err("该股票不在自选股中".to_string());
    }

    if pinned {
        let current = pinned_symbols(&conn)?;
        if !current.iter().any(|item| item == symbol) && current.len() >= limit {
            return Err(format!("最多置顶 {limit} 只，请先取消其他置顶"));
        }
        let next_order: i64 = current.len() as i64 + 1;
        conn.execute(
            "UPDATE watchlist SET pinned=1, pin_order=?2 WHERE symbol=?1",
            params![symbol, next_order],
        )
        .map_err(|error| error.to_string())?;
    } else {
        conn.execute(
            "UPDATE watchlist SET pinned=0, pin_order=0 WHERE symbol=?1",
            params![symbol],
        )
        .map_err(|error| error.to_string())?;
    }

    Ok(PinState {
        symbol: symbol.to_string(),
        pinned,
        pinned_count: pinned_symbols(&conn)?.len(),
        pin_limit: limit,
    })
}

pub fn record_analysis(symbol: &str, name: &str) -> Result<(), String> {
    if symbol.trim().is_empty() || symbol.eq_ignore_ascii_case("demo") {
        return Ok(());
    }
    let (symbol, name) = clean_watch_input(symbol, name);
    let conn = open_db()?;
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO watchlist (symbol, name, created_at, analyzed_at, hits)
         VALUES (?1, ?2, ?3, ?3, 1)
         ON CONFLICT(symbol) DO UPDATE SET
             name=excluded.name, analyzed_at=excluded.analyzed_at, hits=watchlist.hits+1",
        params![symbol, name, now],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub fn add_watch(symbol: &str, name: &str) -> Result<(), String> {
    let (symbol, name) = clean_watch_input(symbol, name);
    if symbol.is_empty() {
        return Err("请输入股票代码".to_string());
    }
    let conn = open_db()?;
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO watchlist (symbol, name, created_at, analyzed_at, hits)
         VALUES (?1, ?2, ?3, ?3, 0)
         ON CONFLICT(symbol) DO UPDATE SET name=excluded.name",
        params![symbol, name, now],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub fn remove_watch(symbol: &str) -> Result<(), String> {
    let symbol = symbol.trim();
    if symbol.is_empty() {
        return Ok(());
    }
    let conn = open_db()?;
    conn.execute("DELETE FROM watchlist WHERE symbol=?1", params![symbol])
        .map_err(|error| error.to_string())?;
    Ok(())
}

pub fn remove_watches(symbols: &[String]) -> Result<usize, String> {
    let mut conn = open_db()?;
    let transaction = conn.transaction().map_err(|error| error.to_string())?;
    let mut statement = transaction
        .prepare("DELETE FROM watchlist WHERE symbol=?1")
        .map_err(|error| error.to_string())?;
    let mut removed = 0usize;
    for symbol in symbols {
        removed += statement
            .execute(params![symbol.trim()])
            .map_err(|error| error.to_string())?;
    }
    drop(statement);
    transaction.commit().map_err(|error| error.to_string())?;
    Ok(removed)
}

pub fn list_watch() -> Result<WatchList, String> {
    let conn = open_db()?;
    let mut statement = conn
        .prepare(
            "SELECT symbol, name, created_at, analyzed_at, hits, pinned
             FROM watchlist
             ORDER BY pinned DESC, pin_order ASC, analyzed_at DESC, created_at DESC",
        )
        .map_err(|error| error.to_string())?;
    let items = statement
        .query_map([], |row| {
            Ok(WatchItem {
                symbol: row.get(0)?,
                name: row.get(1)?,
                created_at: row.get(2)?,
                analyzed_at: row.get(3)?,
                hits: row.get(4)?,
                pinned: row.get::<_, i64>(5)? != 0,
            })
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;

    Ok(WatchList {
        items,
        pin_limit: read_pin_limit(&conn)?,
    })
}
