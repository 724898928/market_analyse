use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde_json::json;
use tokio::sync::Notify;

use crate::market::{ResolvedSymbol, resolve_symbol};

mod alerts;
mod company;
mod dto;
mod events;
mod holders;
mod market;
mod notes;
mod prediction;
mod task;

pub use alerts::{AlertHub, poll_all};
use alerts::{
    api_alerts, api_alerts_clear, api_alerts_read, api_alerts_stream, api_monitor,
    api_monitor_add, api_monitor_check, api_monitor_poll, api_monitor_remove, api_monitor_scope,
};
use company::{api_company, api_company_person};
use events::{api_events, api_events_poll, api_events_run};
use holders::api_holders;
use market::{api_intraday, api_kline, api_leaders, api_quote};
use notes::{
    api_note_add, api_note_pin, api_note_pin_limit, api_note_remove, api_note_update, api_notes,
    api_set_note_pin_limit,
};
use prediction::{
    api_pin_limit, api_predictions, api_set_pin_limit, api_watch_add, api_watch_batch_remove,
    api_watch_pin, api_watch_remove, api_watchlist,
};
use task::api_task;

#[derive(Clone)]
pub struct AppState {
    pub http: reqwest::Client,
    pub alerts: AlertHub,
    pub poll_secs: Arc<AtomicU64>,
    pub poll_notify: Arc<Notify>,
    pub event_poll_secs: Arc<AtomicU64>,
    pub event_poll_notify: Arc<Notify>,
}

pub(crate) async fn resolve_symbol_query(
    state: &AppState,
    input: &str,
) -> Result<ResolvedSymbol, ApiError> {
    resolve_symbol(&state.http, input).await.map_err(|error| {
        if error.starts_with("未找到") || error.starts_with("请输入") {
            ApiError::BadRequest(error)
        } else {
            ApiError::Upstream(error)
        }
    })
}

pub(crate) enum ApiError {
    BadRequest(String),
    Upstream(String),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::BadRequest(message) => (StatusCode::BAD_REQUEST, message),
            Self::Upstream(message) => (StatusCode::BAD_GATEWAY, message),
        };
        (status, Json(json!({ "error": message }))).into_response()
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(index))
        .route("/notes", get(index))
        .route("/company", get(index))
        .route("/assets/echarts.min.js", get(echarts_js))
        .route("/api/kline", get(api_kline))
        .route("/api/intraday", get(api_intraday))
        .route("/api/quote", get(api_quote))
        .route("/api/company", get(api_company))
        .route("/api/company/person", get(api_company_person))
        .route("/api/holders", get(api_holders))
        .route("/api/alerts", get(api_alerts))
        .route("/api/alerts/read", post(api_alerts_read))
        .route("/api/alerts/clear", post(api_alerts_clear))
        .route("/api/alerts/stream", get(api_alerts_stream))
        .route("/api/events", get(api_events))
        .route("/api/events/run", post(api_events_run))
        .route("/api/events/poll", post(api_events_poll))
        .route("/api/monitor", get(api_monitor))
        .route("/api/monitor/add", post(api_monitor_add))
        .route("/api/monitor/remove", post(api_monitor_remove))
        .route("/api/monitor/check", post(api_monitor_check))
        .route("/api/monitor/poll", post(api_monitor_poll))
        .route("/api/monitor/scope", post(api_monitor_scope))
        .route("/api/leaders", get(api_leaders))
        .route("/api/predictions", get(api_predictions))
        .route("/api/watchlist", get(api_watchlist))
        .route("/api/watchlist/pin-limit", get(api_pin_limit).post(api_set_pin_limit))
        .route("/api/watchlist/pin", post(api_watch_pin))
        .route("/api/watchlist/add", post(api_watch_add))
        .route("/api/watchlist/remove", delete(api_watch_remove))
        .route("/api/watchlist/batch-remove", post(api_watch_batch_remove))
        .route("/api/task", get(api_task))
        .route("/api/notes", get(api_notes))
        .route("/api/notes/pin-limit", get(api_note_pin_limit).post(api_set_note_pin_limit))
        .route("/api/notes/pin", post(api_note_pin))
        .route("/api/notes/add", post(api_note_add))
        .route("/api/notes/update", post(api_note_update))
        .route("/api/notes/remove", post(api_note_remove))
        .layer(DefaultBodyLimit::max(32 * 1024 * 1024))
}

async fn index() -> impl IntoResponse {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    (headers, Html(include_str!("../static/index.html")))
}

async fn echarts_js() -> impl IntoResponse {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/javascript; charset=utf-8"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=86400"),
    );
    (headers, include_str!("../static/echarts.min.js"))
}
