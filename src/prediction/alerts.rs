use std::collections::HashMap;

use chrono::Utc;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::db::open_db;

#[derive(Debug, Clone, Serialize)]
pub struct AlertItem {
    pub id: i64,
    pub symbol: String,
    pub name: String,
    pub kind: String,
    pub title: String,
    pub detail: String,
    pub before_value: Option<String>,
    pub after_value: Option<String>,
    pub read: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AlertList {
    pub items: Vec<AlertItem>,
    pub unread: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct MonitorItem {
    pub symbol: String,
    pub name: String,
    pub enabled: bool,
    pub last_checked_at: Option<String>,
    pub last_alert_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MonitorState {
    pub items: Vec<MonitorItem>,
    pub poll_secs: u64,
    pub unread: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Baseline {
    pub report_date: String,
    pub holder_count: Option<f64>,
    pub holders: HashMap<String, (f64, f64)>,
}

pub fn list_alerts(limit: usize) -> Result<AlertList, String> {
    let conn = open_db()?;
    let unread: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM holder_alerts WHERE read=0",
            [],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    let mut statement = conn
        .prepare(
            "SELECT id, symbol, name, kind, title, detail, before_value, after_value, read, created_at
             FROM holder_alerts ORDER BY id DESC LIMIT ?1",
        )
        .map_err(|error| error.to_string())?;
    let items = statement
        .query_map(params![limit as i64], |row| {
            Ok(AlertItem {
                id: row.get(0)?,
                symbol: row.get(1)?,
                name: row.get(2)?,
                kind: row.get(3)?,
                title: row.get(4)?,
                detail: row.get(5)?,
                before_value: row.get(6)?,
                after_value: row.get(7)?,
                read: row.get::<_, i64>(8)? != 0,
                created_at: row.get(9)?,
            })
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    Ok(AlertList {
        items,
        unread: unread as usize,
    })
}

pub fn insert_alert(
    symbol: &str,
    name: &str,
    kind: &str,
    title: &str,
    detail: &str,
    before_value: Option<&str>,
    after_value: Option<&str>,
) -> Result<AlertItem, String> {
    let conn = open_db()?;
    let created_at = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO holder_alerts
         (symbol, name, kind, title, detail, before_value, after_value, read, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8)",
        params![
            symbol,
            name,
            kind,
            title,
            detail,
            before_value,
            after_value,
            created_at
        ],
    )
    .map_err(|error| error.to_string())?;
    let id = conn.last_insert_rowid();
    conn.execute(
        "UPDATE holder_monitor SET last_alert_at=?2 WHERE symbol=?1",
        params![symbol, created_at],
    )
    .map_err(|error| error.to_string())?;
    Ok(AlertItem {
        id,
        symbol: symbol.to_string(),
        name: name.to_string(),
        kind: kind.to_string(),
        title: title.to_string(),
        detail: detail.to_string(),
        before_value: before_value.map(str::to_string),
        after_value: after_value.map(str::to_string),
        read: false,
        created_at,
    })
}

pub fn mark_alerts_read(ids: Option<&[i64]>) -> Result<usize, String> {
    let conn = open_db()?;
    let changed = match ids {
        Some(ids) if !ids.is_empty() => {
            let mut statement = conn
                .prepare("UPDATE holder_alerts SET read=1 WHERE id=?1")
                .map_err(|error| error.to_string())?;
            let mut total = 0;
            for id in ids {
                total += statement
                    .execute(params![id])
                    .map_err(|error| error.to_string())?;
            }
            total
        }
        _ => conn
            .execute("UPDATE holder_alerts SET read=1 WHERE read=0", [])
            .map_err(|error| error.to_string())?,
    };
    Ok(changed)
}

pub fn clear_alerts() -> Result<usize, String> {
    let conn = open_db()?;
    conn.execute("DELETE FROM holder_alerts", [])
        .map_err(|error| error.to_string())
}

pub fn get_baseline(symbol: &str) -> Option<Baseline> {
    let conn = open_db().ok()?;
    let payload: Option<String> = conn
        .query_row(
            "SELECT baseline FROM holder_monitor WHERE symbol=?1",
            params![symbol],
            |row| row.get(0),
        )
        .optional()
        .ok()
        .flatten()?;
    serde_json::from_str(&payload?).ok()
}

pub fn save_baseline(symbol: &str, baseline: &Baseline) -> Result<(), String> {
    let conn = open_db()?;
    let payload = serde_json::to_string(baseline).map_err(|error| error.to_string())?;
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE holder_monitor SET baseline=?2, last_checked_at=?3 WHERE symbol=?1",
        params![symbol, payload, now],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub fn add_monitor(symbol: &str, name: &str) -> Result<(), String> {
    let conn = open_db()?;
    let name = if name.trim().is_empty() { symbol } else { name.trim() };
    conn.execute(
        "INSERT INTO holder_monitor (symbol, name, enabled) VALUES (?1, ?2, 1)
         ON CONFLICT(symbol) DO UPDATE SET name=excluded.name, enabled=1",
        params![symbol.trim(), name],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub fn remove_monitor(symbol: &str) -> Result<(), String> {
    let conn = open_db()?;
    conn.execute(
        "DELETE FROM holder_monitor WHERE symbol=?1",
        params![symbol.trim()],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub fn sync_watchlist_monitors() -> Result<(), String> {
    let conn = open_db()?;
    conn.execute(
        "INSERT INTO holder_monitor (symbol, name, enabled)
         SELECT symbol, name, 1 FROM watchlist WHERE true
         ON CONFLICT(symbol) DO UPDATE SET name=excluded.name",
        [],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub fn list_monitors(poll_secs: u64) -> Result<MonitorState, String> {
    let conn = open_db()?;
    let mut statement = conn
        .prepare(
            "SELECT symbol, name, enabled, last_checked_at, last_alert_at
             FROM holder_monitor ORDER BY enabled DESC, symbol ASC",
        )
        .map_err(|error| error.to_string())?;
    let items = statement
        .query_map([], |row| {
            Ok(MonitorItem {
                symbol: row.get(0)?,
                name: row.get(1)?,
                enabled: row.get::<_, i64>(2)? != 0,
                last_checked_at: row.get(3)?,
                last_alert_at: row.get(4)?,
            })
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    let unread: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM holder_alerts WHERE read=0",
            [],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    Ok(MonitorState {
        items,
        poll_secs,
        unread: unread as usize,
    })
}

pub fn enabled_monitor_symbols() -> Result<Vec<(String, String)>, String> {
    let conn = open_db()?;
    let mut statement = conn
        .prepare("SELECT symbol, name FROM holder_monitor WHERE enabled=1 ORDER BY symbol ASC")
        .map_err(|error| error.to_string())?;
    statement
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())
}
