mod api;
mod market;
mod model;
mod prediction;
mod control;

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use axum::http::{HeaderMap, HeaderValue, header};
use tokio::sync::Notify;

use crate::api::AppState;

#[tokio::main]
async fn main() {
    let mut default_headers = HeaderMap::new();
    default_headers.insert(
        header::REFERER,
        HeaderValue::from_static("https://quote.eastmoney.com/"),
    );
    default_headers.insert(
        header::ACCEPT,
        HeaderValue::from_static("application/json, text/plain, */*"),
    );
    default_headers.insert(
        header::ACCEPT_LANGUAGE,
        HeaderValue::from_static("zh-CN,zh;q=0.9,en;q=0.8"),
    );

    let http = reqwest::Client::builder()
        .user_agent(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
             (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        )
        .default_headers(default_headers)
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(15))
        .build()
        .expect("创建 HTTP 客户端失败");

    let _ = crate::prediction::normalize_symbol_keys();
    let _ = crate::prediction::normalize_watch_pin_orders();
    let alerts = api::AlertHub::default();
    let env_poll_secs = std::env::var("HOLDER_POLL_SECS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(120);
    let poll_secs = Arc::new(AtomicU64::new(crate::prediction::alerts::get_poll_secs(env_poll_secs)));
    let poll_notify = Arc::new(Notify::new());
    let env_event_poll_secs = std::env::var("EVENT_POLL_SECS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(crate::prediction::events::EVENT_POLL_SECS_DEFAULT);
    let event_poll_secs = Arc::new(AtomicU64::new(
        crate::prediction::events::get_event_poll_secs(env_event_poll_secs),
    ));
    let event_poll_notify = Arc::new(Notify::new());

    let state = AppState {
        http: http.clone(),
        alerts: alerts.clone(),
        poll_secs: poll_secs.clone(),
        poll_notify: poll_notify.clone(),
        event_poll_secs: event_poll_secs.clone(),
        event_poll_notify: event_poll_notify.clone(),
    };
    let monitor_state = state.clone();
    tokio::spawn(async move {
        api::poll_all(&monitor_state.http, &monitor_state.alerts).await;
        loop {
            let secs = monitor_state
                .poll_secs
                .load(Ordering::Relaxed)
                .max(1);
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(secs)) => {
                    api::poll_all(&monitor_state.http, &monitor_state.alerts).await;
                }
                _ = monitor_state.poll_notify.notified() => {}
            }
        }
    });

    let event_state = state.clone();
    tokio::spawn(async move {
        let _ = crate::prediction::events::run_event_analysis(&event_state.http, None).await;
        loop {
            let secs = event_state
                .event_poll_secs
                .load(Ordering::Relaxed)
                .max(1);
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(secs)) => {
                    let _ = crate::prediction::events::run_event_analysis(&event_state.http, None).await;
                }
                _ = event_state.event_poll_notify.notified() => {}
            }
        }
    });

    let app = api::router().with_state(state);

    let port = std::env::var("PORT")
        .ok()
        .and_then(|value| value.parse::<u16>().ok())
        .unwrap_or(3000);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .unwrap_or_else(|error| panic!("无法监听 {addr}: {error}"));

    println!("K线导数分析器已启动: http://{addr}");
    println!("行情通道: 同花顺 / 腾讯行情 / 东方财富（自动模式依次尝试）");
    println!("按 Ctrl+C 停止服务");

    axum::serve(listener, app).await.expect("Web 服务运行失败");
}
// 修改流通股占比和变化的数据精确度