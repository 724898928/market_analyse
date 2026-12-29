use axum::Json;
use axum::extract::{Query, State};

use super::dto::{CompanyPersonQuery, CompanyQuery};
use super::{ApiError, AppState};
use crate::market::{
    canonical_symbol, fetch_company_overview, fetch_company_person, parse_symbol,
};
use crate::model::{CompanyOverview, CompanyPerson};

pub async fn api_company(
    State(state): State<AppState>,
    Query(query): Query<CompanyQuery>,
) -> Result<Json<CompanyOverview>, ApiError> {
    let symbol = query
        .symbol
        .unwrap_or_else(|| "sh600000".to_string())
        .trim()
        .to_string();
    if symbol.is_empty() {
        return Err(ApiError::BadRequest("请输入股票代码".to_string()));
    }
    let symbol = canonical_symbol(&symbol).map_err(ApiError::BadRequest)?;
    let symbol_info = parse_symbol(&symbol).map_err(ApiError::BadRequest)?;
    fetch_company_overview(&state.http, &symbol_info, &symbol)
        .await
        .map(Json)
        .map_err(ApiError::Upstream)
}

pub async fn api_company_person(
    State(state): State<AppState>,
    Query(query): Query<CompanyPersonQuery>,
) -> Result<Json<CompanyPerson>, ApiError> {
    let symbol = query
        .symbol
        .unwrap_or_else(|| "sh600000".to_string())
        .trim()
        .to_string();
    if symbol.is_empty() {
        return Err(ApiError::BadRequest("请输入股票代码".to_string()));
    }
    let name = query.name.unwrap_or_default().trim().to_string();
    if name.is_empty() {
        return Err(ApiError::BadRequest("缺少人员姓名".to_string()));
    }
    let symbol = canonical_symbol(&symbol).map_err(ApiError::BadRequest)?;
    let symbol_info = parse_symbol(&symbol).map_err(ApiError::BadRequest)?;
    fetch_company_person(&state.http, &symbol_info, &symbol, &name)
        .await
        .map(Json)
        .map_err(ApiError::Upstream)
}
