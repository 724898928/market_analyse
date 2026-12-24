mod api;
mod market;
mod model;
mod prediction;
mod control;

use std::net::SocketAddr;
use std::time::Duration;

use axum::http::{HeaderMap, HeaderValue, header};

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
        .timeout(Duration::from_secs(15))
        .build()
        .expect("创建 HTTP 客户端失败");

    let alerts = api::AlertHub::default();
    let poll_secs = std::env::var("HOLDER_POLL_SECS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(120)
        .clamp(30, 3600);

    let monitor_state = AppState {
        http: http.clone(),
        alerts: alerts.clone(),
        poll_secs,
    };
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(poll_secs));
        loop {
            ticker.tick().await;
            api::poll_all(&monitor_state.http, &monitor_state.alerts).await;
        }
    });

    let app = api::router().with_state(AppState { http, alerts, poll_secs });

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
