mod bars;
mod eastmoney;
mod events;
mod holders;
mod leaders;
mod symbol;
mod tencent;
mod time;
mod tonghuashun;
mod util;

pub(crate) use holders::fetch_eastmoney_holders;
pub use events::fetch_company_events;
pub use leaders::fetch_daily_leaders;
pub use symbol::{canonical_symbol, parse_symbol};

use crate::model::{DataSource, MarketData, Period, Quote, SymbolInfo};

pub async fn fetch_market_data(
    http: &reqwest::Client,
    symbol: &SymbolInfo,
    period: Period,
    limit: usize,
    adjust: u8,
    source: DataSource,
) -> Result<MarketData, String> {
    fetch_market_data_inner(http, symbol, period, limit, adjust, source, true).await
}

pub async fn fetch_market_bars(
    http: &reqwest::Client,
    symbol: &SymbolInfo,
    period: Period,
    limit: usize,
    adjust: u8,
    source: DataSource,
) -> Result<MarketData, String> {
    fetch_market_data_inner(http, symbol, period, limit, adjust, source, false).await
}

async fn fetch_market_data_inner(
    http: &reqwest::Client,
    symbol: &SymbolInfo,
    period: Period,
    limit: usize,
    adjust: u8,
    source: DataSource,
    with_quote: bool,
) -> Result<MarketData, String> {
    let mut errors = Vec::new();
    let order: &[DataSource] = match source {
        DataSource::Auto => &[
            DataSource::Tonghuashun,
            DataSource::Tencent,
            DataSource::Eastmoney,
        ],
        DataSource::Tonghuashun => &[DataSource::Tonghuashun],
        DataSource::Tencent => &[DataSource::Tencent, DataSource::Tonghuashun],
        DataSource::Eastmoney => &[DataSource::Eastmoney, DataSource::Tonghuashun],
    };

    for &provider in order {
        let result = match provider {
            DataSource::Tonghuashun => {
                tonghuashun::fetch_tonghuashun_market_data(
                    http, symbol, period, limit, adjust, with_quote,
                )
                .await
            }
            DataSource::Tencent => {
                tencent::fetch_tencent_market_data(http, symbol, period, limit, adjust, with_quote)
                    .await
            }
            DataSource::Eastmoney => {
                eastmoney::fetch_eastmoney_market_data(
                    http, symbol, period, limit, adjust, with_quote,
                )
                .await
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
