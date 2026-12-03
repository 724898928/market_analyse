use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde_json::json;

mod dto;
mod market;
mod notes;
mod prediction;
mod task;

use market::{api_kline, api_leaders, api_quote};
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
        .route("/assets/echarts.min.js", get(echarts_js))
        .route("/api/kline", get(api_kline))
        .route("/api/quote", get(api_quote))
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
