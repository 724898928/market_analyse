use std::collections::HashMap;
use std::time::Duration;

use chrono::{DateTime, Utc};
use rusqlite::{OptionalExtension, params};

use super::db::open_db;
use crate::model::{HolderInfo, HolderSummary};

const CACHE_TTL: Duration = Duration::from_secs(6 * 3600);

pub fn get_holder_cache(symbol: &str, force: bool) -> Option<HolderInfo> {
    if force {
        return get_holder_cache_row(symbol).map(|(payload, _)| payload).and_then(|payload| serde_json::from_str(&payload).ok());
    }
    get_holder_cache_with_ttl(symbol, CACHE_TTL)
}

pub fn get_holder_cache_with_ttl(symbol: &str, ttl: Duration) -> Option<HolderInfo> {
    let (payload, fetched_at) = get_holder_cache_row(symbol)?;
    let age = DateTime::parse_from_rfc3339(&fetched_at)
        .ok()
        .and_then(|time| Utc::now().signed_duration_since(time).to_std().ok());
    if age.map(|age| age > ttl).unwrap_or(true) {
        return None;
    }
    serde_json::from_str(&payload).ok()
}

fn get_holder_cache_row(symbol: &str) -> Option<(String, String)> {
    let conn = open_db().ok()?;
    conn.query_row(
        "SELECT payload, fetched_at FROM holder_cache WHERE symbol=?1",
        params![symbol.trim()],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
    )
    .optional()
    .ok()
    .flatten()
}

pub fn save_holder_cache(symbol: &str, info: &HolderInfo) -> Result<(), String> {
    let conn = open_db()?;
    let payload = serde_json::to_string(info).map_err(|error| error.to_string())?;
    conn.execute(
        "INSERT INTO holder_cache (symbol, payload, fetched_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(symbol) DO UPDATE SET payload=excluded.payload, fetched_at=excluded.fetched_at",
        params![symbol.trim(), payload, Utc::now().to_rfc3339()],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub fn list_holder_summaries() -> HashMap<String, HolderSummary> {
    let Ok(conn) = open_db() else {
        return HashMap::new();
    };
    let mut statement = match conn.prepare("SELECT symbol, payload FROM holder_cache") {
        Ok(statement) => statement,
        Err(_) => return HashMap::new(),
    };
    let rows = statement
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
        .ok()
        .map(|rows| rows.filter_map(Result::ok).collect::<Vec<_>>())
        .unwrap_or_default();
    rows.into_iter()
        .filter_map(|(symbol, payload)| {
            let info: HolderInfo = serde_json::from_str(&payload).ok()?;
            Some((symbol, info.summary()))
        })
        .collect()
}

pub fn stale_holder_symbols(symbols: &[String]) -> Vec<String> {
    symbols
        .iter()
        .filter(|symbol| get_holder_cache(symbol, false).is_none())
        .cloned()
        .collect()
}
