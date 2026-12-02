use axum::Json;
use serde_json::json;

use super::ApiError;
use crate::control::notes;

pub async fn api_notes() -> Result<Json<Vec<notes::Note>>, ApiError> {
    notes::list().map(Json).map_err(ApiError::Upstream)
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
