use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};

use axum::Json;
use axum::extract::{Query, State};
use axum::response::sse::{Event, Sse};
use futures_core::Stream;
use serde::Deserialize;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use super::{ApiError, AppState, dto::{WatchQuery, WatchRefreshQuery}};
use crate::market::fetch_eastmoney_holders;
use crate::prediction::{self, alerts::{AlertItem, Baseline}};

static POLLING: AtomicBool = AtomicBool::new(false);

type Change = (String, String, String, Option<String>, Option<String>);

#[derive(Clone, Default)]
pub struct AlertHub {
    clients: Arc<Mutex<Vec<UnboundedSender<AlertItem>>>>,
    inflight: Arc<Mutex<HashSet<String>>>,
}

impl AlertHub {
    fn begin_check(&self, symbol: &str) -> bool {
        self.inflight
            .lock()
            .map(|mut set| set.insert(symbol.to_string()))
            .unwrap_or(false)
    }

    fn end_check(&self, symbol: &str) {
        if let Ok(mut set) = self.inflight.lock() {
            set.remove(symbol);
        }
    }

    pub fn subscribe(&self) -> UnboundedReceiver<AlertItem> {
        let (tx, rx) = mpsc::unbounded_channel();
        if let Ok(mut clients) = self.clients.lock() {
            clients.retain(|client| !client.is_closed());
            clients.push(tx);
        }
        rx
    }

    pub fn publish(&self, alert: &AlertItem) {
        if let Ok(mut clients) = self.clients.lock() {
            clients.retain(|client| client.send(alert.clone()).is_ok());
        }
    }
}

pub struct AlertStream {
    rx: UnboundedReceiver<AlertItem>,
}

impl Stream for AlertStream {
    type Item = Result<Event, Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        match self.rx.poll_recv(cx) {
            Poll::Ready(Some(alert)) => {
                let data = serde_json::to_string(&alert).unwrap_or_else(|_| "{}".to_string());
                Poll::Ready(Some(Ok(Event::default().event("alert").data(data))))
            }
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct AlertQuery {
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct AlertReadInput {
    pub ids: Option<Vec<i64>>,
}

pub async fn api_alerts(Query(query): Query<AlertQuery>) -> Result<Json<prediction::alerts::AlertList>, ApiError> {
    prediction::alerts::list_alerts(query.limit.unwrap_or(80).clamp(1, 300))
        .map(Json)
        .map_err(ApiError::Upstream)
}

pub async fn api_alerts_read(
    Json(input): Json<AlertReadInput>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let changed = prediction::alerts::mark_alerts_read(input.ids.as_deref())
        .map_err(ApiError::Upstream)?;
    Ok(Json(serde_json::json!({ "ok": true, "changed": changed })))
}

pub async fn api_alerts_clear() -> Result<Json<serde_json::Value>, ApiError> {
    let removed = prediction::alerts::clear_alerts().map_err(ApiError::Upstream)?;
    Ok(Json(serde_json::json!({ "ok": true, "removed": removed })))
}

pub async fn api_alerts_stream(State(state): State<AppState>) -> Sse<AlertStream> {
    Sse::new(AlertStream {
        rx: state.alerts.subscribe(),
    })
}

pub async fn api_monitor(
    State(state): State<AppState>,
) -> Result<Json<prediction::alerts::MonitorState>, ApiError> {
    prediction::alerts::list_monitors(state.poll_secs.load(Ordering::Relaxed))
        .map(Json)
        .map_err(ApiError::Upstream)
}

#[derive(Debug, Deserialize)]
pub struct PollQuery {
    pub secs: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ScopeQuery {
    pub scope: Option<String>,
}

pub async fn api_monitor_poll(
    State(state): State<AppState>,
    Query(query): Query<PollQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let raw = query.secs.unwrap_or_default();
    let secs = raw
        .trim()
        .parse::<u64>()
        .map_err(|_| ApiError::BadRequest("轮询间隔需为整数秒".to_string()))?;
    if !(prediction::alerts::POLL_SECS_MIN..=prediction::alerts::POLL_SECS_MAX).contains(&secs) {
        return Err(ApiError::BadRequest(format!(
            "轮询间隔需在 {}-{} 秒之间",
            prediction::alerts::POLL_SECS_MIN,
            prediction::alerts::POLL_SECS_MAX
        )));
    }
    let saved = prediction::alerts::save_poll_secs(secs).map_err(ApiError::Upstream)?;
    state.poll_secs.store(saved, Ordering::Relaxed);
    state.poll_notify.notify_one();
    Ok(Json(
        serde_json::json!({ "ok": true, "poll_secs": saved }),
    ))
}

pub async fn api_monitor_scope(
    State(state): State<AppState>,
    Query(query): Query<ScopeQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let raw = query.scope.unwrap_or_default();
    if prediction::alerts::parse_monitor_scope(&raw).is_none() || raw.trim().is_empty() {
        return Err(ApiError::BadRequest("监控范围无效（可用 all / pinned）".to_string()));
    }
    let saved = prediction::alerts::save_monitor_scope(&raw).map_err(ApiError::Upstream)?;
    let _ = prediction::alerts::sync_watchlist_monitors();
    state.poll_notify.notify_one();
    Ok(Json(serde_json::json!({ "ok": true, "scope": saved })))
}

pub async fn api_monitor_add(
    Query(query): Query<WatchQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let symbol = query
        .symbol
        .unwrap_or_default()
        .trim()
        .to_string();
    if symbol.is_empty() {
        return Err(ApiError::BadRequest("请输入股票代码".to_string()));
    }
    crate::market::parse_symbol(&symbol).map_err(ApiError::BadRequest)?;
    prediction::alerts::add_monitor(&symbol, query.name.as_deref().unwrap_or(""))
        .map_err(ApiError::Upstream)?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn api_monitor_remove(
    Query(query): Query<WatchQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let symbol = query
        .symbol
        .unwrap_or_default()
        .trim()
        .to_string();
    if symbol.is_empty() {
        return Err(ApiError::BadRequest("请输入股票代码".to_string()));
    }
    prediction::alerts::remove_monitor(&symbol).map_err(ApiError::Upstream)?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

pub async fn api_monitor_check(
    State(state): State<AppState>,
    Query(query): Query<WatchRefreshQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let symbol = query.symbol.map(|value| value.trim().to_string()).filter(|v| !v.is_empty());
    if let Some(symbol) = symbol {
        let items = prediction::alerts::list_monitors(state.poll_secs.load(Ordering::Relaxed))
            .map_err(ApiError::Upstream)?;
        let name = items
            .items
            .iter()
            .find(|item| item.symbol == symbol)
            .map(|item| item.name.clone())
            .unwrap_or_else(|| symbol.clone());
        let emitted = check_symbol(&state.http, &symbol, &name, &state.alerts)
            .await
            .map_err(ApiError::Upstream)?;
        Ok(Json(serde_json::json!({ "ok": true, "alerts": emitted })))
    } else {
        poll_all(&state.http, &state.alerts).await;
        let alerts = prediction::alerts::list_alerts(50).map_err(ApiError::Upstream)?;
        Ok(Json(serde_json::json!({ "ok": true, "unread": alerts.unread })))
    }
}

pub async fn poll_all(http: &reqwest::Client, hub: &AlertHub) {
    if POLLING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let _ = prediction::alerts::sync_watchlist_monitors();
    let symbols = prediction::alerts::enabled_monitor_symbols().unwrap_or_default();
    let mut join_set = tokio::task::JoinSet::new();
    for chunk in symbols.chunks(4) {
        for (symbol, name) in chunk {
            let symbol = symbol.clone();
            let name = name.clone();
            let http = http.clone();
            let hub = hub.clone();
            join_set.spawn(async move {
                let _ = check_symbol(&http, &symbol, &name, &hub).await;
            });
        }
        while join_set.join_next().await.is_some() {}
    }
    POLLING.store(false, Ordering::Release);
}

pub async fn check_symbol(
    http: &reqwest::Client,
    symbol: &str,
    name: &str,
    hub: &AlertHub,
) -> Result<Vec<AlertItem>, String> {
    let canonical = crate::market::canonical_symbol(symbol)
        .unwrap_or_else(|_| symbol.trim().to_string());
    let symbol = canonical.as_str();
    if !hub.begin_check(symbol) {
        return Ok(Vec::new());
    }
    let result = check_symbol_inner(http, symbol, name, hub).await;
    hub.end_check(symbol);
    result
}

async fn check_symbol_inner(
    http: &reqwest::Client,
    symbol: &str,
    name: &str,
    hub: &AlertHub,
) -> Result<Vec<AlertItem>, String> {
    let symbol_info = crate::market::parse_symbol(symbol)?;
    let Some(info) = fetch_eastmoney_holders(http, &symbol_info).await? else {
        return Ok(Vec::new());
    };
    let report = info
        .reports
        .first()
        .ok_or_else(|| "未获取到股东报告数据".to_string())?;
    let current = Baseline {
        report_date: report.report_date.clone(),
        holder_count: report.holder_count,
        holders: report
            .holders
            .iter()
            .filter(|row| !row.name.trim().is_empty())
            .map(|row| {
                (
                    row.name.trim().to_string(),
                    (row.shares.unwrap_or(0.0), row.ratio.unwrap_or(0.0)),
                )
            })
            .collect::<HashMap<_, _>>(),
    };
    let previous = prediction::alerts::get_baseline(symbol);
    let _ = prediction::save_holder_cache(symbol, &info);

    let mut emitted = Vec::new();
    if let Some(previous) = previous {
        for (kind, title, detail, before, after) in detect_changes(&previous, &current) {
            match prediction::alerts::insert_alert(
                symbol,
                name,
                &kind,
                &title,
                &detail,
                before.as_deref(),
                after.as_deref(),
            ) {
                Ok(alert) => {
                    hub.publish(&alert);
                    emitted.push(alert);
                }
                Err(error) => return Err(error),
            }
        }
    }
    let _ = prediction::alerts::save_baseline(symbol, &current);
    Ok(emitted)
}

fn fmt_shares(value: f64) -> String {
    if value.abs() >= 1e8 {
        format!("{:.2}亿股", value / 1e8)
    } else if value.abs() >= 1e4 {
        format!("{:.2}万股", value / 1e4)
    } else {
        format!("{:.0}股", value)
    }
}

fn fmt_signed_shares(value: f64) -> String {
    if value > 0.0 {
        format!("+{}", fmt_shares(value))
    } else if value < 0.0 {
        format!("-{}", fmt_shares(-value))
    } else {
        "0股".to_string()
    }
}

fn detect_changes(previous: &Baseline, current: &Baseline) -> Vec<Change> {
    let mut out = Vec::new();
    if previous.report_date != current.report_date
        && !previous.report_date.is_empty()
        && !current.report_date.is_empty()
    {
        out.push((
            "报告期更新".to_string(),
            "股东报告期更新".to_string(),
            format!("报告期由 {} 更新为 {}", previous.report_date, current.report_date),
            Some(previous.report_date.clone()),
            Some(current.report_date.clone()),
        ));
    }

    for (holder, &(shares, ratio)) in &current.holders {
        match previous.holders.get(holder) {
            None => out.push((
                "新进前十".to_string(),
                format!("{holder} 新进前十"),
                format!("持股 {}，占流通股 {ratio:.2}%", fmt_shares(shares)),
                None,
                Some(format!("{} / {ratio:.2}%", fmt_shares(shares))),
            )),
            Some(&(old_shares, old_ratio)) => {
                if (shares - old_shares).abs() > old_shares.abs() * 0.0001 + 1.0 {
                    out.push((
                        "持股变动".to_string(),
                        format!("{holder} 持股变动"),
                        format!(
                            "持股由 {} 变为 {}（{}，占比 {:+.2}pp）",
                            fmt_shares(old_shares),
                            fmt_shares(shares),
                            fmt_signed_shares(shares - old_shares),
                            ratio - old_ratio
                        ),
                        Some(format!("{} / {:.2}%", fmt_shares(old_shares), old_ratio)),
                        Some(format!("{} / {:.2}%", fmt_shares(shares), ratio)),
                    ));
                }
            }
        }
    }

    for holder in previous.holders.keys() {
        if !current.holders.contains_key(holder) {
            let (shares, ratio) = previous.holders[holder];
            out.push((
                "退出前十".to_string(),
                format!("{holder} 退出前十"),
                format!("原持股 {}，占流通股 {ratio:.2}%", fmt_shares(shares)),
                Some(format!("{} / {:.2}%", fmt_shares(shares), ratio)),
                None,
            ));
        }
    }

    if let (Some(old_count), Some(new_count)) = (previous.holder_count, current.holder_count)
        && (new_count - old_count).abs() >= 1.0
    {
        let pct = if old_count > 0.0 {
            (new_count / old_count - 1.0) * 100.0
        } else {
            0.0
        };
        out.push((
            "股东户数变动".to_string(),
            "股东户数变动".to_string(),
            format!("由 {old_count:.0} 户变为 {new_count:.0} 户（{pct:+.2}%）"),
            Some(format!("{old_count:.0} 户")),
            Some(format!("{new_count:.0} 户")),
        ));
    }
    out.truncate(20);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_new_exit_and_share_changes() {
        let mut previous = Baseline {
            report_date: "2026-06-30".to_string(),
            holder_count: Some(1000.0),
            holders: HashMap::new(),
        };
        previous
            .holders
            .insert("甲公司".to_string(), (1000.0, 5.0));
        previous
            .holders
            .insert("乙公司".to_string(), (800.0, 4.0));

        let mut current = Baseline {
            report_date: "2026-09-30".to_string(),
            holder_count: Some(900.0),
            holders: HashMap::new(),
        };
        current
            .holders
            .insert("甲公司".to_string(), (1200.0, 6.0));
        current
            .holders
            .insert("丙公司".to_string(), (500.0, 2.5));

        let changes = detect_changes(&previous, &current);
        let kinds: Vec<&str> = changes
            .iter()
            .map(|item| item.0.as_str())
            .collect();
        assert!(kinds.contains(&"报告期更新"));
        assert!(kinds.contains(&"持股变动"));
        assert!(kinds.contains(&"退出前十"));
        assert!(kinds.contains(&"新进前十"));
        assert!(kinds.contains(&"股东户数变动"));
        let share_change = changes
            .iter()
            .find(|item| item.0 == "持股变动")
            .unwrap();
        assert!(share_change.2.contains("（+200股，占比 +1.00pp）"));
    }

    #[test]
    fn no_alerts_for_unchanged_baseline() {
        let mut baseline = Baseline {
            report_date: "2026-09-30".to_string(),
            holder_count: Some(1000.0),
            holders: HashMap::new(),
        };
        baseline
            .holders
            .insert("甲公司".to_string(), (1000.0, 5.0));
        assert!(detect_changes(&baseline, &baseline).is_empty());
    }
}
