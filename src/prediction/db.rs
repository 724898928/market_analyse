use std::collections::HashMap;
use std::env;
use std::time::Duration;

use rusqlite::{Connection, params};

use crate::market::canonical_symbol;

pub(crate) const DB_ENV: &str = "PREDICTION_DB";
const DEFAULT_DB: &str = "predictions.db";

fn db_path() -> String {
    env::var(DB_ENV).unwrap_or_else(|_| DEFAULT_DB.to_string())
}

pub fn open_db() -> Result<Connection, String> {
    let conn = Connection::open(db_path()).map_err(|error| error.to_string())?;
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(|error| error.to_string())?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE IF NOT EXISTS predictions (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             symbol TEXT NOT NULL,
             period TEXT NOT NULL,
             source TEXT NOT NULL,
             mode TEXT NOT NULL,
             series TEXT NOT NULL,
             base_time_ms INTEGER NOT NULL,
             base_date TEXT NOT NULL,
             base_value REAL NOT NULL,
             horizon INTEGER NOT NULL,
             delta REAL NOT NULL,
             predicted REAL NOT NULL,
             target_time_ms INTEGER NOT NULL,
             target_date TEXT NOT NULL,
             actual REAL,
             absolute_error REAL,
             success INTEGER,
             created_at TEXT NOT NULL,
             UNIQUE(symbol, period, source, mode, series, base_time_ms, horizon, target_time_ms)
         );
         CREATE INDEX IF NOT EXISTS idx_predictions_lookup
             ON predictions(symbol, period, source, mode, target_time_ms);
          CREATE TABLE IF NOT EXISTS watchlist (
              symbol TEXT PRIMARY KEY,
              name TEXT NOT NULL,
              created_at TEXT NOT NULL,
              analyzed_at TEXT NOT NULL,
              hits INTEGER NOT NULL DEFAULT 0,
              pinned INTEGER NOT NULL DEFAULT 0,
              pin_order INTEGER NOT NULL DEFAULT 0
          );
          CREATE TABLE IF NOT EXISTS settings (
              key TEXT PRIMARY KEY,
              value TEXT NOT NULL
          );
          CREATE TABLE IF NOT EXISTS notes (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              title TEXT NOT NULL,
              content TEXT NOT NULL,
              created_at TEXT NOT NULL,
              updated_at TEXT NOT NULL,
              pinned INTEGER NOT NULL DEFAULT 0,
              pin_order INTEGER NOT NULL DEFAULT 0,
              symbol TEXT NOT NULL DEFAULT '',
              symbol_name TEXT NOT NULL DEFAULT ''
          );
          CREATE TABLE IF NOT EXISTS holder_cache (
              symbol TEXT PRIMARY KEY,
              payload TEXT NOT NULL,
              fetched_at TEXT NOT NULL
          );
          CREATE TABLE IF NOT EXISTS holder_monitor (
              symbol TEXT PRIMARY KEY,
              name TEXT NOT NULL DEFAULT '',
              enabled INTEGER NOT NULL DEFAULT 1,
              baseline TEXT,
              last_checked_at TEXT,
              last_alert_at TEXT
          );
          CREATE TABLE IF NOT EXISTS holder_alerts (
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
          CREATE INDEX IF NOT EXISTS idx_holder_alerts_created
              ON holder_alerts(created_at DESC, id DESC);
          CREATE TABLE IF NOT EXISTS company_event_analysis (
              symbol TEXT PRIMARY KEY,
              name TEXT NOT NULL DEFAULT '',
              bias TEXT NOT NULL DEFAULT 'pending',
              score REAL NOT NULL DEFAULT 0,
              confidence REAL NOT NULL DEFAULT 0,
              summary TEXT NOT NULL DEFAULT '',
              event_count INTEGER NOT NULL DEFAULT 0,
              positive_count INTEGER NOT NULL DEFAULT 0,
              negative_count INTEGER NOT NULL DEFAULT 0,
              neutral_count INTEGER NOT NULL DEFAULT 0,
              latest_event_date TEXT NOT NULL DEFAULT '',
              analyzed_at TEXT NOT NULL DEFAULT '',
              last_error TEXT NOT NULL DEFAULT ''
          );
          CREATE TABLE IF NOT EXISTS company_events (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              symbol TEXT NOT NULL,
              event_key TEXT NOT NULL,
              source TEXT NOT NULL,
              title TEXT NOT NULL,
              summary TEXT NOT NULL DEFAULT '',
              event_date TEXT NOT NULL DEFAULT '',
              event_type TEXT NOT NULL DEFAULT '',
              url TEXT NOT NULL DEFAULT '',
              impact TEXT NOT NULL DEFAULT 'neutral',
              score REAL NOT NULL DEFAULT 0,
              reason TEXT NOT NULL DEFAULT '',
              UNIQUE(symbol, event_key)
          );
          CREATE INDEX IF NOT EXISTS idx_company_events_symbol_date
              ON company_events(symbol, event_date DESC, id DESC);",
    )
    .map_err(|error| error.to_string())?;
    ensure_watchlist_columns(&conn)?;
    ensure_note_columns(&conn)?;
    Ok(conn)
}

fn ensure_watchlist_columns(conn: &Connection) -> Result<(), String> {
    let mut statement = conn
        .prepare("PRAGMA table_info(watchlist)")
        .map_err(|error| error.to_string())?;
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    drop(statement);

    if !columns.iter().any(|column| column == "pinned") {
        conn.execute(
            "ALTER TABLE watchlist ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .map_err(|error| error.to_string())?;
    }
    if !columns.iter().any(|column| column == "pin_order") {
        conn.execute(
            "ALTER TABLE watchlist ADD COLUMN pin_order INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn ensure_note_columns(conn: &Connection) -> Result<(), String> {
    let mut statement = conn
        .prepare("PRAGMA table_info(notes)")
        .map_err(|error| error.to_string())?;
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    drop(statement);

    if !columns.iter().any(|column| column == "pinned") {
        conn.execute(
            "ALTER TABLE notes ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .map_err(|error| error.to_string())?;
    }
    if !columns.iter().any(|column| column == "pin_order") {
        conn.execute(
            "ALTER TABLE notes ADD COLUMN pin_order INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .map_err(|error| error.to_string())?;
    }
    if !columns.iter().any(|column| column == "symbol") {
        conn.execute(
            "ALTER TABLE notes ADD COLUMN symbol TEXT NOT NULL DEFAULT ''",
            [],
        )
        .map_err(|error| error.to_string())?;
    }
    if !columns.iter().any(|column| column == "symbol_name") {
        conn.execute(
            "ALTER TABLE notes ADD COLUMN symbol_name TEXT NOT NULL DEFAULT ''",
            [],
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

pub fn normalize_symbol_keys() -> Result<(), String> {
    let conn = open_db()?;
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|error| error.to_string())?;
    match normalize_symbol_keys_with(&conn) {
        Ok(()) => conn.execute_batch("COMMIT").map_err(|error| error.to_string()),
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(error)
        }
    }
}

fn normalize_symbol_keys_with(conn: &Connection) -> Result<(), String> {
    migrate_watchlist_symbols(conn)?;
    migrate_notes_symbols(conn)?;
    migrate_holder_cache_symbols(conn)?;
    migrate_holder_monitor_symbols(conn)?;
    migrate_holder_alerts_symbols(conn)?;
    dedupe_holder_alerts_with(conn)?;
    migrate_prediction_symbols(conn)?;
    Ok(())
}

fn dedupe_holder_alerts_with(conn: &Connection) -> Result<(), String> {
    conn.execute(
        "UPDATE holder_alerts
         SET created_at = (
             SELECT MAX(dup.created_at)
             FROM holder_alerts AS dup
             WHERE dup.symbol = holder_alerts.symbol
               AND dup.kind = holder_alerts.kind
               AND dup.title = holder_alerts.title
               AND dup.detail = holder_alerts.detail
         )
         WHERE id IN (
             SELECT MAX(id)
             FROM holder_alerts
             GROUP BY symbol, kind, title, detail
             HAVING COUNT(*) > 1
         )",
        [],
    )
    .map_err(|error| error.to_string())?;
    conn.execute(
        "DELETE FROM holder_alerts
         WHERE id NOT IN (
             SELECT MAX(id)
             FROM holder_alerts
             GROUP BY symbol, kind, title, detail
         )",
        [],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

fn canonical_or_same(symbol: &str) -> String {
    canonical_symbol(symbol).unwrap_or_else(|_| symbol.to_string())
}

fn distinct_symbols(conn: &Connection, table: &str) -> Result<Vec<String>, String> {
    let sql = format!("SELECT DISTINCT symbol FROM {table} WHERE symbol<>''");
    let mut statement = conn.prepare(&sql).map_err(|error| error.to_string())?;
    statement
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())
}

fn symbol_exists(conn: &Connection, table: &str, symbol: &str) -> Result<bool, String> {
    let sql = format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE symbol=?1)");
    conn.query_row(&sql, params![symbol], |row| row.get::<_, i64>(0))
        .map(|exists| exists != 0)
        .map_err(|error| error.to_string())
}

fn migrate_watchlist_symbols(conn: &Connection) -> Result<(), String> {
    for old in distinct_symbols(conn, "watchlist")? {
        let target = canonical_or_same(&old);
        if target == old {
            continue;
        }
        if !symbol_exists(conn, "watchlist", &target)? {
            conn.execute(
                "UPDATE watchlist SET symbol=?2 WHERE symbol=?1",
                params![old, target],
            )
            .map_err(|error| error.to_string())?;
            continue;
        }
        conn.execute(
            "UPDATE watchlist SET
                 hits = hits + COALESCE((SELECT hits FROM watchlist WHERE symbol=?1), 0),
                 analyzed_at = CASE
                     WHEN COALESCE((SELECT analyzed_at FROM watchlist WHERE symbol=?1), '') > analyzed_at
                     THEN (SELECT analyzed_at FROM watchlist WHERE symbol=?1)
                     ELSE analyzed_at
                 END,
                 created_at = CASE
                     WHEN COALESCE((SELECT created_at FROM watchlist WHERE symbol=?1), '') <> ''
                          AND (created_at='' OR (SELECT created_at FROM watchlist WHERE symbol=?1) < created_at)
                     THEN (SELECT created_at FROM watchlist WHERE symbol=?1)
                     ELSE created_at
                 END,
                 pinned = MAX(pinned, COALESCE((SELECT pinned FROM watchlist WHERE symbol=?1), 0)),
                 pin_order = CASE
                     WHEN pinned=1 AND COALESCE((SELECT pinned FROM watchlist WHERE symbol=?1), 0)=1 THEN
                         CASE
                             WHEN pin_order<=0 THEN COALESCE((SELECT pin_order FROM watchlist WHERE symbol=?1), 0)
                             WHEN COALESCE((SELECT pin_order FROM watchlist WHERE symbol=?1), 0)<=0 THEN pin_order
                             ELSE MIN(pin_order, (SELECT pin_order FROM watchlist WHERE symbol=?1))
                         END
                     WHEN pinned=1 THEN pin_order
                     ELSE COALESCE((SELECT pin_order FROM watchlist WHERE symbol=?1), pin_order)
                 END,
                 name = CASE
                     WHEN trim(name)<>'' AND name<>?2 AND name<>?1 THEN name
                     ELSE COALESCE((SELECT name FROM watchlist WHERE symbol=?1), name)
                 END
             WHERE symbol=?2",
            params![old, target],
        )
        .map_err(|error| error.to_string())?;
        conn.execute("DELETE FROM watchlist WHERE symbol=?1", params![old])
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn migrate_notes_symbols(conn: &Connection) -> Result<(), String> {
    for old in distinct_symbols(conn, "notes")? {
        let target = canonical_or_same(&old);
        if target == old {
            continue;
        }
        conn.execute(
            "UPDATE notes SET symbol=?2 WHERE symbol=?1",
            params![old, target],
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn migrate_holder_cache_symbols(conn: &Connection) -> Result<(), String> {
    for old in distinct_symbols(conn, "holder_cache")? {
        let target = canonical_or_same(&old);
        if target == old {
            continue;
        }
        if !symbol_exists(conn, "holder_cache", &target)? {
            conn.execute(
                "UPDATE holder_cache SET symbol=?2 WHERE symbol=?1",
                params![old, target],
            )
            .map_err(|error| error.to_string())?;
            continue;
        }
        let old_fetched: String = conn
            .query_row(
                "SELECT fetched_at FROM holder_cache WHERE symbol=?1",
                params![old],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())?;
        let target_fetched: String = conn
            .query_row(
                "SELECT fetched_at FROM holder_cache WHERE symbol=?1",
                params![target],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())?;
        if old_fetched > target_fetched {
            conn.execute(
                "UPDATE holder_cache SET
                     payload=(SELECT payload FROM holder_cache WHERE symbol=?1),
                     fetched_at=(SELECT fetched_at FROM holder_cache WHERE symbol=?1)
                 WHERE symbol=?2",
                params![old, target],
            )
            .map_err(|error| error.to_string())?;
        }
        conn.execute("DELETE FROM holder_cache WHERE symbol=?1", params![old])
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[derive(Clone)]
struct MonitorRow {
    symbol: String,
    raw_symbol: String,
    name: String,
    enabled: i64,
    baseline: Option<String>,
    last_checked_at: Option<String>,
    last_alert_at: Option<String>,
}

fn baseline_report_date(payload: &str) -> String {
    serde_json::from_str::<serde_json::Value>(payload)
        .ok()
        .and_then(|value| {
            value
                .get("report_date")
                .and_then(|date| date.as_str())
                .map(str::to_string)
        })
        .unwrap_or_default()
}

fn max_opt(a: Option<String>, b: Option<String>) -> Option<String> {
    match (a, b) {
        (Some(a), Some(b)) => Some(if b > a { b } else { a }),
        (a, b) => a.or(b),
    }
}

fn merge_monitor_row(existing: &mut MonitorRow, other: MonitorRow, canonical: &str) {
    let name = {
        let placeholders = [
            canonical,
            existing.raw_symbol.as_str(),
            other.raw_symbol.as_str(),
        ];
        let candidates = [existing.name.trim(), other.name.trim()];
        candidates
            .iter()
            .find(|name| {
                !name.is_empty() && !placeholders.iter().any(|placeholder| placeholder == *name)
            })
            .map(|name| (*name).to_string())
    };
    if let Some(name) = name {
        existing.name = name;
    } else if existing.name.trim().is_empty() {
        existing.name = canonical.to_string();
    }
    existing.enabled = existing.enabled.max(other.enabled);
    existing.baseline = match (existing.baseline.take(), other.baseline) {
        (Some(a), Some(b)) => {
            if baseline_report_date(&b) > baseline_report_date(&a) {
                Some(b)
            } else {
                Some(a)
            }
        }
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    existing.last_checked_at = max_opt(existing.last_checked_at.take(), other.last_checked_at);
    existing.last_alert_at = max_opt(existing.last_alert_at.take(), other.last_alert_at);
}

fn migrate_holder_monitor_symbols(conn: &Connection) -> Result<(), String> {
    let mut statement = conn
        .prepare(
            "SELECT symbol, name, enabled, baseline, last_checked_at, last_alert_at
             FROM holder_monitor ORDER BY symbol ASC",
        )
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([], |row| {
            let symbol: String = row.get(0)?;
            Ok(MonitorRow {
                raw_symbol: symbol.clone(),
                symbol,
                name: row.get(1)?,
                enabled: row.get(2)?,
                baseline: row.get(3)?,
                last_checked_at: row.get(4)?,
                last_alert_at: row.get(5)?,
            })
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    drop(statement);

    let mut changed = false;
    let mut merged: HashMap<String, MonitorRow> = HashMap::new();
    for row in rows {
        let canonical = canonical_or_same(&row.symbol);
        if canonical != row.symbol {
            changed = true;
        }
        match merged.remove(&canonical) {
            None => {
                let mut normalized = row;
                normalized.symbol = canonical.clone();
                merged.insert(canonical, normalized);
            }
            Some(mut existing) => {
                changed = true;
                merge_monitor_row(&mut existing, row, &canonical);
                merged.insert(canonical, existing);
            }
        }
    }
    if !changed {
        return Ok(());
    }
    conn.execute("DELETE FROM holder_monitor", [])
        .map_err(|error| error.to_string())?;
    for row in merged.values() {
        conn.execute(
            "INSERT INTO holder_monitor
                 (symbol, name, enabled, baseline, last_checked_at, last_alert_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                row.symbol,
                row.name,
                row.enabled,
                row.baseline,
                row.last_checked_at,
                row.last_alert_at
            ],
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn migrate_holder_alerts_symbols(conn: &Connection) -> Result<(), String> {
    for old in distinct_symbols(conn, "holder_alerts")? {
        let target = canonical_or_same(&old);
        if target == old {
            continue;
        }
        conn.execute(
            "UPDATE holder_alerts SET symbol=?2 WHERE symbol=?1",
            params![old, target],
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn migrate_prediction_symbols(conn: &Connection) -> Result<(), String> {
    for old in distinct_symbols(conn, "predictions")? {
        let target = canonical_or_same(&old);
        if target == old {
            continue;
        }
        conn.execute(
            "UPDATE OR IGNORE predictions SET symbol=?2 WHERE symbol=?1",
            params![old, target],
        )
        .map_err(|error| error.to_string())?;
        conn.execute("DELETE FROM predictions WHERE symbol=?1", params![old])
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_legacy_notes_table() {
        let path = std::env::temp_dir().join(format!(
            "market_analyse_notes_migrate_{}.db",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE notes (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                content TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );",
        )
        .unwrap();
        ensure_note_columns(&conn).unwrap();
        let mut statement = conn.prepare("PRAGMA table_info(notes)").unwrap();
        let columns = statement
            .query_map([], |row| row.get::<_, String>(1))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert!(columns.iter().any(|column| column == "symbol"));
        assert!(columns.iter().any(|column| column == "symbol_name"));
        drop(statement);
        drop(conn);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn dedupes_holder_alerts_keeping_latest_time() {
        let conn = Connection::open_in_memory().unwrap();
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
            INSERT INTO holder_alerts
                (id, symbol, kind, title, detail, created_at)
            VALUES
                (1, 'sh600152', '新进前十', 'Title', 'Detail', '2026-01-01T00:00:00+00:00'),
                (2, 'sh600152', '新进前十', 'Title', 'Detail', '2026-01-02T00:00:00+00:00'),
                (3, 'sh600152', '新进前十', 'Title', 'Other', '2026-01-01T12:00:00+00:00');",
        )
        .unwrap();

        dedupe_holder_alerts_with(&conn).unwrap();

        let rows: Vec<(i64, String)> = conn
            .prepare("SELECT id, created_at FROM holder_alerts ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![
                (2, "2026-01-02T00:00:00+00:00".to_string()),
                (3, "2026-01-01T12:00:00+00:00".to_string())
            ]
        );
    }
}
