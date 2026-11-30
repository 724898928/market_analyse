use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::prediction::open_db;

#[derive(Debug, Serialize)]
pub struct Note {
    pub id: i64,
    pub title: String,
    pub content: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Deserialize)]
pub struct NoteInput {
    pub title: String,
    pub content: String,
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

fn normalize(input: NoteInput) -> (String, String) {
    let title = input.title.trim();
    let title = if title.is_empty() {
        "未命名笔记".to_string()
    } else {
        title.to_string()
    };
    (title, input.content)
}

fn get(conn: &Connection, id: i64) -> Result<Option<Note>, String> {
    conn.query_row(
        "SELECT id, title, content, created_at, updated_at FROM notes WHERE id=?1",
        params![id],
        |row| {
            Ok(Note {
                id: row.get(0)?,
                title: row.get(1)?,
                content: row.get(2)?,
                created_at: row.get(3)?,
                updated_at: row.get(4)?,
            })
        },
    )
    .optional()
    .map_err(|error| error.to_string())
}

pub fn list() -> Result<Vec<Note>, String> {
    let conn = open_db()?;
    let mut statement = conn
        .prepare(
            "SELECT id, title, content, created_at, updated_at
             FROM notes
             ORDER BY updated_at DESC, id DESC",
        )
        .map_err(|error| error.to_string())?;
    statement
        .query_map([], |row| {
            Ok(Note {
                id: row.get(0)?,
                title: row.get(1)?,
                content: row.get(2)?,
                created_at: row.get(3)?,
                updated_at: row.get(4)?,
            })
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())
}

pub fn add(input: NoteInput) -> Result<Note, String> {
    let (title, content) = normalize(input);
    let now = Utc::now().to_rfc3339();
    let conn = open_db()?;
    conn.execute(
        "INSERT INTO notes (title, content, created_at, updated_at) VALUES (?1, ?2, ?3, ?3)",
        params![title, content, now],
    )
    .map_err(|error| error.to_string())?;
    get(&conn, conn.last_insert_rowid())?.ok_or_else(|| "保存笔记失败".to_string())
}

pub fn update(input: NoteUpdate) -> Result<Option<Note>, String> {
    let (title, content) = normalize(NoteInput {
        title: input.title,
        content: input.content,
    });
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
