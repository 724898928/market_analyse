use std::collections::HashMap;

use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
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
    pub scope: String,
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
             FROM holder_alerts ORDER BY created_at DESC, id DESC LIMIT ?1",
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
    insert_alert_with(
        &conn,
        symbol,
        name,
        kind,
        title,
        detail,
        before_value,
        after_value,
    )
}

fn insert_alert_with(
    conn: &Connection,
    symbol: &str,
    name: &str,
    kind: &str,
    title: &str,
    detail: &str,
    before_value: Option<&str>,
    after_value: Option<&str>,
) -> Result<AlertItem, String> {
    let created_at = Utc::now().to_rfc3339();
    let existing = conn
        .query_row(
            "SELECT id, name, before_value, after_value, read
             FROM holder_alerts
             WHERE symbol=?1 AND kind=?2 AND title=?3 AND detail=?4
             ORDER BY id DESC LIMIT 1",
            params![symbol, kind, title, detail],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            },
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let alert = if let Some((id, existing_name, before, after, read)) = existing {
        conn.execute(
            "UPDATE holder_alerts SET created_at=?2 WHERE id=?1",
            params![id, created_at],
        )
        .map_err(|error| error.to_string())?;
        AlertItem {
            id,
            symbol: symbol.to_string(),
            name: existing_name,
            kind: kind.to_string(),
            title: title.to_string(),
            detail: detail.to_string(),
            before_value: before,
            after_value: after,
            read: read != 0,
            created_at,
        }
    } else {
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
        AlertItem {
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
        }
    };
    conn.execute(
        "UPDATE holder_monitor SET last_alert_at=?2 WHERE symbol=?1",
        params![symbol, alert.created_at],
    )
    .map_err(|error| error.to_string())?;
    Ok(alert)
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

fn normalize_monitor_symbol(symbol: &str) -> String {
    let trimmed = symbol.trim();
    crate::market::canonical_symbol(trimmed).unwrap_or_else(|_| trimmed.to_string())
}

pub fn add_monitor(symbol: &str, name: &str) -> Result<(), String> {
    let conn = open_db()?;
    let symbol = normalize_monitor_symbol(symbol);
    let name = if name.trim().is_empty() {
        symbol.as_str()
    } else {
        name.trim()
    };
    let symbol = symbol.as_str();
    conn.execute(
        "INSERT INTO holder_monitor (symbol, name, enabled) VALUES (?1, ?2, 1)
         ON CONFLICT(symbol) DO UPDATE SET
             name=CASE
                 WHEN trim(holder_monitor.name)='' OR holder_monitor.name=holder_monitor.symbol
                 THEN excluded.name
                 ELSE holder_monitor.name
             END,
             enabled=1",
        params![symbol, name],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub fn remove_monitor(symbol: &str) -> Result<(), String> {
    let conn = open_db()?;
    conn.execute(
        "DELETE FROM holder_monitor WHERE symbol=?1",
        params![normalize_monitor_symbol(symbol)],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub const MONITOR_SCOPE_ALL: &str = "all";
pub const MONITOR_SCOPE_PINNED: &str = "pinned";
const MONITOR_SCOPE_KEY: &str = "holder_monitor_scope";

pub fn parse_monitor_scope(value: &str) -> Option<&'static str> {
    match value.trim() {
        "" | "all" | "watchlist" => Some(MONITOR_SCOPE_ALL),
        "pinned" | "pinned_watchlist" => Some(MONITOR_SCOPE_PINNED),
        _ => None,
    }
}

pub fn get_monitor_scope() -> String {
    let Ok(conn) = open_db() else {
        return MONITOR_SCOPE_ALL.to_string();
    };
    let stored: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key=?1",
            params![MONITOR_SCOPE_KEY],
            |row| row.get(0),
        )
        .optional()
        .ok()
        .flatten();
    stored
        .as_deref()
        .and_then(parse_monitor_scope)
        .unwrap_or(MONITOR_SCOPE_ALL)
        .to_string()
}

pub fn save_monitor_scope(scope: &str) -> Result<String, String> {
    let normalized = parse_monitor_scope(scope)
        .ok_or_else(|| format!("监控范围无效: {scope}（可用 all / pinned）"))?;
    let conn = open_db()?;
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![MONITOR_SCOPE_KEY, normalized],
    )
    .map_err(|error| error.to_string())?;
    Ok(normalized.to_string())
}

pub fn sync_watchlist_monitors() -> Result<(), String> {
    let pinned_only = get_monitor_scope() == MONITOR_SCOPE_PINNED;
    let mut conn = open_db()?;
    let tx = conn.transaction().map_err(|error| error.to_string())?;
    let items = {
        let mut statement = tx
            .prepare("SELECT symbol, name, pinned FROM watchlist")
            .map_err(|error| error.to_string())?;
        statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(|error| error.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?
    };
    tx.execute("UPDATE holder_monitor SET enabled=0", [])
        .map_err(|error| error.to_string())?;
    for (symbol, name, pinned) in items {
        let canonical = normalize_monitor_symbol(&symbol);
        let watch_name = name.trim();
        let meaningful =
            !watch_name.is_empty() && watch_name != symbol && watch_name != canonical;
        let existing: Option<String> = tx
            .query_row(
                "SELECT name FROM holder_monitor WHERE symbol=?1",
                params![canonical],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        let final_name = if meaningful {
            watch_name.to_string()
        } else if let Some(existing_name) = existing {
            let trimmed = existing_name.trim();
            if trimmed.is_empty() || trimmed == canonical || trimmed == symbol {
                canonical.clone()
            } else {
                existing_name
            }
        } else {
            canonical.clone()
        };
        let enabled = if pinned_only && pinned == 0 { 0 } else { 1 };
        tx.execute(
            "INSERT INTO holder_monitor (symbol, name, enabled) VALUES (?1, ?2, ?3)
             ON CONFLICT(symbol) DO UPDATE SET name=excluded.name, enabled=excluded.enabled",
            params![canonical, final_name, enabled],
        )
        .map_err(|error| error.to_string())?;
    }
    tx.commit().map_err(|error| error.to_string())?;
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
        scope: get_monitor_scope(),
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

pub const POLL_SECS_MIN: u64 = 30;
pub const POLL_SECS_MAX: u64 = 3600;
const POLL_SECS_KEY: &str = "holder_poll_secs";

pub fn clamp_poll_secs(secs: u64) -> u64 {
    secs.clamp(POLL_SECS_MIN, POLL_SECS_MAX)
}

pub fn get_poll_secs(default_secs: u64) -> u64 {
    let default_secs = clamp_poll_secs(default_secs);
    let Ok(conn) = open_db() else {
        return default_secs;
    };
    conn.query_row(
        "SELECT value FROM settings WHERE key=?1",
        params![POLL_SECS_KEY],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .ok()
    .flatten()
    .and_then(|value| value.trim().parse::<u64>().ok())
    .map(clamp_poll_secs)
    .unwrap_or(default_secs)
}

pub fn save_poll_secs(secs: u64) -> Result<u64, String> {
    let secs = clamp_poll_secs(secs);
    let conn = open_db()?;
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![POLL_SECS_KEY, secs.to_string()],
    )
    .map_err(|error| error.to_string())?;
    Ok(secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(conn: &Connection) {
        conn.execute_batch(
            "CREATE TABLE holder_alerts (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                symbol TEXT NOT NULL,
                name TEXT NOT NULL DEFAULT '',
                kind TEXT NOT NULL,
                title TEXT NOT NULL,
                detail TEXT NOT NULL,
                before_value TEXT,
                after_value TEXT,
                read INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL
            );
            CREATE TABLE holder_monitor (
                symbol TEXT PRIMARY KEY,
                last_alert_at TEXT
            );",
        )
        .unwrap();
    }

    #[test]
    fn duplicate_alert_only_updates_time() {
        let conn = Connection::open_in_memory().unwrap();
        setup(&conn);
        conn.execute(
            "INSERT INTO holder_alerts
             (id, symbol, name, kind, title, detail, before_value, after_value, read, created_at)
             VALUES (7, 'sh600152', 'Old Name', '新进前十', 'Title', 'Detail', 'before', 'after', 1, '2020-01-01T00:00:00+00:00')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO holder_monitor (symbol, last_alert_at) VALUES ('sh600152', 'old')",
            [],
        )
        .unwrap();

        let alert = insert_alert_with(
            &conn,
            "sh600152",
            "New Name",
            "新进前十",
            "Title",
            "Detail",
            Some("new before"),
            Some("new after"),
        )
        .unwrap();

        assert_eq!(alert.id, 7);
        assert_eq!(alert.name, "Old Name");
        assert_eq!(alert.before_value.as_deref(), Some("before"));
        assert_eq!(alert.after_value.as_deref(), Some("after"));
        assert!(alert.read);
        assert_ne!(alert.created_at, "2020-01-01T00:00:00+00:00");
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM holder_alerts", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
        let last_alert_at: String = conn
            .query_row(
                "SELECT last_alert_at FROM holder_monitor WHERE symbol='sh600152'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(last_alert_at, alert.created_at);

        let other = insert_alert_with(
            &conn,
            "sh600152",
            "Other",
            "新进前十",
            "Title",
            "Other detail",
            None,
            None,
        )
        .unwrap();
        assert_ne!(other.id, 7);
        assert!(!other.read);
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM holder_alerts", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 2);
    }
}
