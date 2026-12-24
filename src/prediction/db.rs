use std::env;
use std::time::Duration;

use rusqlite::Connection;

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
              symbol TEXT NOT NULL DEFAULT ''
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
              ON holder_alerts(created_at DESC, id DESC);",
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
        drop(statement);
        drop(conn);
        let _ = std::fs::remove_file(&path);
    }
}
