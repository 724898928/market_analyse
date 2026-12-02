use axum::Json;
use axum::extract::Query;
use serde_json::json;

use super::ApiError;
use super::dto::{PredictionQuery, WatchBatchRemove, WatchQuery};
use crate::market::parse_symbol;
use crate::prediction;

pub async fn api_predictions(
    Query(query): Query<PredictionQuery>,
) -> Result<Json<prediction::PredictionHistory>, ApiError> {
    let symbol = query
        .symbol
        .unwrap_or_else(|| "sh600000".to_string())
        .trim()
        .to_string();
    if symbol.is_empty() {
        return Err(ApiError::BadRequest("请输入股票代码".to_string()));
    }
    let limit = query.limit.unwrap_or(120).clamp(10, 500);
    prediction::history(
        &symbol,
        query.period.as_deref(),
        query.source.as_deref(),
        query.mode.as_deref(),
        limit,
    )
    .map(Json)
    .map_err(ApiError::Upstream)
}

pub async fn api_watchlist() -> Result<Json<Vec<prediction::WatchItem>>, ApiError> {
    prediction::list_watch()
        .map(Json)
        .map_err(ApiError::Upstream)
}

pub async fn api_watch_add(
    Query(query): Query<WatchQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let symbol = query.symbol.unwrap_or_default().trim().to_string();
    if symbol.is_empty() {
        return Err(ApiError::BadRequest("请输入股票代码".to_string()));
    }
    parse_symbol(&symbol).map_err(ApiError::BadRequest)?;
    prediction::add_watch(&symbol, query.name.as_deref().unwrap_or(""))
        .map_err(ApiError::Upstream)?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn api_watch_remove(
    Query(query): Query<WatchQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let symbol = query.symbol.unwrap_or_default().trim().to_string();
    if symbol.is_empty() {
        return Err(ApiError::BadRequest("请输入股票代码".to_string()));
    }
    parse_symbol(&symbol).map_err(ApiError::BadRequest)?;
    prediction::remove_watch(&symbol).map_err(ApiError::Upstream)?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn api_watch_batch_remove(
    Json(input): Json<WatchBatchRemove>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let symbols: Vec<String> = input
        .symbols
        .into_iter()
        .map(|symbol| symbol.trim().to_string())
        .filter(|symbol| !symbol.is_empty())
        .collect();
    if symbols.is_empty() {
        return Err(ApiError::BadRequest("请选择要删除的自选股".to_string()));
    }
    for symbol in &symbols {
        parse_symbol(symbol).map_err(ApiError::BadRequest)?;
    }
    let removed = prediction::remove_watches(&symbols).map_err(ApiError::Upstream)?;
    Ok(Json(json!({ "ok": true, "removed": removed })))
}
