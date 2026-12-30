use axum::Json;
use axum::extract::{Query, State};
use serde_json::json;

use super::ApiError;
use super::AppState;
use super::resolve_symbol_query;
use super::dto::{
    PinLimitInput, PredictionQuery, WatchBatchRemove, WatchPinQuery, WatchQuery, WatchRefreshQuery,
};
use super::holders::refresh_watch_holders;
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
    let symbol = crate::market::canonical_symbol(&symbol).unwrap_or(symbol);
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

pub async fn api_watchlist(
    State(state): State<AppState>,
    Query(query): Query<WatchRefreshQuery>,
) -> Result<Json<prediction::WatchList>, ApiError> {
    let force = matches!(
        query.refresh.as_deref(),
        Some("1" | "true" | "TRUE" | "True")
    );
    if force {
        refresh_watch_holders(&state.http).await;
    } else {
        let http = state.http.clone();
        tokio::spawn(async move {
            refresh_watch_holders(&http).await;
        });
    }
    prediction::list_watch()
        .map(Json)
        .map_err(ApiError::Upstream)
}

pub async fn api_watch_pin(
    Query(query): Query<WatchPinQuery>,
) -> Result<Json<prediction::PinState>, ApiError> {
    let symbol = query.symbol.unwrap_or_default().trim().to_string();
    if symbol.is_empty() {
        return Err(ApiError::BadRequest("请输入股票代码".to_string()));
    }
    parse_symbol(&symbol).map_err(ApiError::BadRequest)?;
    let pinned = match query.pinned.as_deref().map(str::trim) {
        None | Some("") => true,
        Some(value) if matches!(value, "1" | "true" | "TRUE" | "True") => true,
        Some(value) if matches!(value, "0" | "false" | "FALSE" | "False") => false,
        Some(value) => {
            return Err(ApiError::BadRequest(format!(
                "pinned 参数无效: {value}（可用 true / false）"
            )));
        }
    };
    let state = prediction::set_pin(&symbol, pinned).map_err(|error| {
        if error.starts_with("最多置顶") || error.contains("不在自选股") {
            ApiError::BadRequest(error)
        } else {
            ApiError::Upstream(error)
        }
    })?;
    let _ = prediction::alerts::sync_watchlist_monitors();
    Ok(Json(state))
}

pub async fn api_pin_limit() -> Result<Json<serde_json::Value>, ApiError> {
    let limit = prediction::get_pin_limit().map_err(ApiError::Upstream)?;
    Ok(Json(json!({ "pin_limit": limit })))
}

pub async fn api_set_pin_limit(
    Json(input): Json<PinLimitInput>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let limit = input.pin_limit.ok_or_else(|| {
        ApiError::BadRequest("请输入置顶数量".to_string())
    })?;
    let limit = prediction::set_pin_limit(limit).map_err(ApiError::Upstream)?;
    let _ = prediction::alerts::sync_watchlist_monitors();
    Ok(Json(json!({ "pin_limit": limit })))
}

pub async fn api_watch_add(
    State(state): State<AppState>,
    Query(query): Query<WatchQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let symbol = query.symbol.unwrap_or_default().trim().to_string();
    if symbol.is_empty() {
        return Err(ApiError::BadRequest("请输入股票名称或代码".to_string()));
    }
    let resolved = resolve_symbol_query(&state, &symbol).await?;
    let name = query.name.unwrap_or_default();
    let name = if name.trim().is_empty() {
        resolved.name.unwrap_or_default()
    } else {
        name.trim().to_string()
    };
    prediction::add_watch(&resolved.symbol, &name).map_err(ApiError::Upstream)?;
    let _ = prediction::alerts::sync_watchlist_monitors();
    Ok(Json(json!({ "ok": true, "symbol": resolved.symbol, "name": name })))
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
    let _ = prediction::alerts::remove_monitor(&symbol);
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
    for symbol in &symbols {
        let _ = prediction::alerts::remove_monitor(symbol);
    }
    Ok(Json(json!({ "ok": true, "removed": removed })))
}
