mod bars;
mod demo;
mod eastmoney;
mod futu;
mod futu_parse;
mod leaders;
mod symbol;
mod tencent;
mod time;
mod util;

pub use demo::{demo_kline, demo_quote};
pub use leaders::fetch_daily_leaders;
pub use symbol::parse_symbol;

use crate::model::{DataSource, MarketData, Period, Quote, SymbolInfo};

pub fn futu_configured() -> bool {
    futu_token().is_some()
}

pub(crate) fn futu_token() -> Option<String> {
    ["FUTU_ACCESS_TOKEN", "FUTU_TOKEN"]
        .iter()
        .find_map(|key| std::env::var(key).ok())
        .map(|token| token.trim().to_string())
        .filter(|token| !token.is_empty())
}

pub(crate) fn futu_base_url() -> String {
    std::env::var("FUTU_BASE_URL")
        .ok()
        .map(|url| url.trim().trim_end_matches('/').to_string())
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| "https://webapi.futunn.com".to_string())
}

pub async fn fetch_market_data(
    http: &reqwest::Client,
    symbol: &SymbolInfo,
    period: Period,
    limit: usize,
    adjust: u8,
    source: DataSource,
) -> Result<MarketData, String> {
    let mut errors = Vec::new();
    let order: &[DataSource] = match source {
        DataSource::Auto => &[DataSource::Futu, DataSource::Tencent, DataSource::Eastmoney],
        DataSource::Futu => &[DataSource::Futu],
        DataSource::Tencent => &[DataSource::Tencent],
        DataSource::Eastmoney => &[DataSource::Eastmoney],
    };

    for &provider in order {
        if provider == DataSource::Futu && !futu_configured() {
            if source == DataSource::Auto {
                continue;
            }
            errors.push(format!(
                "{}: 未配置 FUTU_ACCESS_TOKEN 或 FUTU_TOKEN",
                provider.label()
            ));
            continue;
        }

        let result = match provider {
            DataSource::Futu => {
                futu::fetch_futu_market_data(http, symbol, period, limit, adjust).await
            }
            DataSource::Tencent => {
                tencent::fetch_tencent_market_data(http, symbol, period, limit, adjust).await
            }
            DataSource::Eastmoney => {
                eastmoney::fetch_eastmoney_market_data(http, symbol, period, limit, adjust).await
            }
            DataSource::Auto => unreachable!(),
        };

        match result {
            Ok(data) => return Ok(data),
            Err(error) => errors.push(format!("{}: {error}", provider.label())),
        }
    }

    Err(format!("行情获取失败: {}", errors.join("；")))
}

pub async fn fetch_quote(
    http: &reqwest::Client,
    symbol: &SymbolInfo,
    source: DataSource,
) -> Result<Quote, String> {
    let data = fetch_market_data(http, symbol, Period::Day, 3, 0, source).await?;
    data.quote.ok_or_else(|| "实时报价暂不可用".to_string())
}
