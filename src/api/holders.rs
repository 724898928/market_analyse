use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::Json;
use axum::extract::{Query, State};

use super::{ApiError, AppState, dto::HolderQuery, resolve_symbol_query};
use crate::market::{fetch_eastmoney_holders, normalize_holder_info_changes, parse_symbol};
use crate::model::{HolderInfo, SymbolInfo};
use crate::prediction;

static REFRESHING: AtomicBool = AtomicBool::new(false);

pub async fn api_holders(
    State(state): State<AppState>,
    Query(query): Query<HolderQuery>,
) -> Result<Json<HolderInfo>, ApiError> {
    let symbol = query
        .symbol
        .unwrap_or_else(|| "sh600000".to_string())
        .trim()
        .to_string();
    if symbol.is_empty() {
        return Err(ApiError::BadRequest("请输入股票名称或代码".to_string()));
    }
    let symbol = resolve_symbol_query(&state, &symbol).await?.symbol;
    let symbol_info = parse_symbol(&symbol).map_err(ApiError::BadRequest)?;
    let force = matches!(query.refresh.as_deref(), Some("1" | "true" | "TRUE" | "True"));
    load_holder_info(
        &state.http,
        &symbol_info,
        &symbol,
        force,
        Duration::from_secs(5 * 60),
    )
    .await
        .ok_or_else(|| ApiError::Upstream("未获取到股东/主力数据（仅支持A股）".to_string()))
        .map(Json)
}

pub fn cached_holder_info(symbol_key: &str, freshness: Duration) -> Option<HolderInfo> {
    let mut cached = prediction::get_holder_cache_with_ttl(symbol_key, freshness)?;
    normalize_holder_info_changes(&mut cached);
    Some(cached)
}

pub async fn load_holder_info(
    http: &reqwest::Client,
    symbol_info: &SymbolInfo,
    symbol_key: &str,
    force: bool,
    freshness: Duration,
) -> Option<HolderInfo> {
    if !force && let Some(cached) = cached_holder_info(symbol_key, freshness) {
        return Some(cached);
    }
    match fetch_eastmoney_holders(http, symbol_info).await {
        Ok(Some(info)) => {
            let _ = prediction::save_holder_cache(symbol_key, &info);
            Some(info)
        }
        Ok(None) => None,
        Err(_) => prediction::get_holder_cache(symbol_key, true).map(|mut cached| {
            normalize_holder_info_changes(&mut cached);
            cached
        }),
    }
}

pub async fn refresh_watch_holders(http: &reqwest::Client) {
    if REFRESHING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }

    let symbols = match prediction::list_watch() {
        Ok(list) => list.items.into_iter().map(|item| item.symbol).collect::<Vec<_>>(),
        Err(_) => {
            REFRESHING.store(false, Ordering::Release);
            return;
        }
    };
    let stale = prediction::stale_holder_symbols(&symbols);
    let mut join_set = tokio::task::JoinSet::new();
    for chunk in stale.chunks(4) {
        for symbol in chunk {
            let Ok(symbol_info) = parse_symbol(symbol) else {
                continue;
            };
            let symbol = symbol.clone();
            let http = http.clone();
            join_set.spawn(async move {
                let _ = load_holder_info(
                    &http,
                    &symbol_info,
                    &symbol,
                    true,
                    Duration::from_secs(6 * 3600),
                )
                .await;
            });
        }
        while join_set.join_next().await.is_some() {}
    }
    REFRESHING.store(false, Ordering::Release);
}
