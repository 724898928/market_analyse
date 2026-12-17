use axum::Json;
use serde_json::json;

use axum::extract::Query;

use super::ApiError;
use super::dto::NoteQuery;
use crate::control::notes;

pub async fn api_notes(
    Query(query): Query<NoteQuery>,
) -> Result<Json<notes::NoteList>, ApiError> {
    notes::list(query.symbol.as_deref())
        .map(Json)
        .map_err(ApiError::Upstream)
}

pub async fn api_note_pin(
    Json(input): Json<notes::NotePinInput>,
) -> Result<Json<notes::NotePinState>, ApiError> {
    notes::set_pin(input.id, input.pinned)
        .map(Json)
        .map_err(|error| {
            if error.starts_with("最多置顶") || error == "笔记不存在" {
                ApiError::BadRequest(error)
            } else {
                ApiError::Upstream(error)
            }
        })
}

pub async fn api_note_pin_limit() -> Result<Json<serde_json::Value>, ApiError> {
    let limit = notes::get_pin_limit().map_err(ApiError::Upstream)?;
    Ok(Json(json!({ "pin_limit": limit })))
}

pub async fn api_set_note_pin_limit(
    Json(input): Json<notes::NotePinLimitInput>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let limit = notes::set_pin_limit(input.pin_limit).map_err(ApiError::Upstream)?;
    Ok(Json(json!({ "pin_limit": limit })))
}

pub async fn api_note_add(
    Json(input): Json<notes::NoteInput>,
) -> Result<Json<notes::Note>, ApiError> {
    notes::add(input).map(Json).map_err(ApiError::Upstream)
}

pub async fn api_note_update(
    Json(input): Json<notes::NoteUpdate>,
) -> Result<Json<Option<notes::Note>>, ApiError> {
    notes::update(input).map(Json).map_err(ApiError::Upstream)
}

pub async fn api_note_remove(
    Json(input): Json<notes::NoteId>,
) -> Result<Json<serde_json::Value>, ApiError> {
    notes::remove(input.id).map_err(ApiError::Upstream)?;
    Ok(Json(json!({ "ok": true })))
}
