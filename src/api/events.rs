use std::sync::atomic::Ordering;

use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;
use serde_json::json;

use super::{ApiError, AppState};
use crate::market::canonical_symbol;
use crate::model::{EventBoard, EventRunSummary};
use crate::prediction::events;

#[derive(Debug, Deserialize)]
pub struct EventRunQuery {
    pub symbol: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct EventPollQuery {
    pub secs: Option<String>,
}

pub async fn api_events(State(state): State<AppState>) -> Result<Json<EventBoard>, ApiError> {
    let poll_secs = state.event_poll_secs.load(Ordering::Relaxed);
    events::list_event_board(poll_secs, events::event_running())
        .map(Json)
        .map_err(ApiError::Upstream)
}

pub async fn api_events_run(
    State(state): State<AppState>,
    Query(query): Query<EventRunQuery>,
) -> Result<Json<EventRunSummary>, ApiError> {
    let target = match query
        .symbol
        .as_deref()
        .map(str::trim)
        .filter(|symbol| !symbol.is_empty())
    {
        Some(raw) => {
            let canonical = canonical_symbol(raw).map_err(ApiError::BadRequest)?;
            let targets = events::watchlist_targets().map_err(ApiError::Upstream)?;
            let found = targets
                .into_iter()
                .find(|(symbol, _)| symbol == &canonical)
                .ok_or_else(|| ApiError::BadRequest("该股票不在自选股中".to_string()))?;
            Some(found)
        }
        None => None,
    };
    let summary = events::run_event_analysis(&state.http, target).await;
    Ok(Json(summary))
}

pub async fn api_events_poll(
    State(state): State<AppState>,
    Query(query): Query<EventPollQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let raw = query.secs.unwrap_or_default();
    let secs = raw
        .trim()
        .parse::<u64>()
        .map_err(|_| ApiError::BadRequest("分析间隔需为整数秒".to_string()))?;
    if !(events::EVENT_POLL_SECS_MIN..=events::EVENT_POLL_SECS_MAX).contains(&secs) {
        return Err(ApiError::BadRequest(format!(
            "分析间隔需在 {}-{} 秒之间",
            events::EVENT_POLL_SECS_MIN,
            events::EVENT_POLL_SECS_MAX
        )));
    }
    let saved = events::save_event_poll_secs(secs).map_err(ApiError::Upstream)?;
    state.event_poll_secs.store(saved, Ordering::Relaxed);
    state.event_poll_notify.notify_one();
    Ok(Json(json!({ "ok": true, "poll_secs": saved })))
}
