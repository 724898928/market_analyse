mod bars;
pub(crate) mod cninfo;
mod company;
mod company_analysis;
mod eastmoney;
mod events;
mod holders;
mod leaders;
mod search;
mod sina;
mod symbol;
mod tencent;
mod time;
mod tonghuashun;
mod util;

use self::bars::{append_period_bar_from_daily, append_quote_bar, needs_period_bar};
pub(crate) use holders::{fetch_eastmoney_holders, normalize_holder_info_changes};
pub use company::{fetch_company_overview, fetch_company_person};
pub use events::fetch_company_events;
pub use leaders::fetch_daily_leaders;
pub use search::{ResolvedSymbol, resolve_symbol};
pub use symbol::{canonical_symbol, parse_symbol};

use std::collections::HashMap;

use tokio::sync::broadcast;

use crate::model::{
    DataSource, KlineBar, MarketData, Period, Quote, SymbolInfo, VerificationBuilder,
};

type ProviderResult = Result<MarketData, String>;

const PROVIDER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(4);
const QUOTE_ENRICH_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(1500);
const QUOTE_PRELOAD_GRACE: std::time::Duration = std::time::Duration::from_millis(400);
const HEDGE_DELAY: std::time::Duration = std::time::Duration::from_millis(600);
const COMPANY_MARKET_FAST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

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

pub(crate) async fn fetch_company_market_snapshot(
    http: &reqwest::Client,
    symbol: &SymbolInfo,
) -> Result<MarketData, String> {
    let fast = tokio::time::timeout(
        COMPANY_MARKET_FAST_TIMEOUT,
        tencent::fetch_tencent_market_data(http, symbol, Period::Day, 90, 1, true),
    )
    .await;
    if let Ok(Ok(data)) = fast
        && !data.bars.is_empty()
    {
        return Ok(data);
    }
    fetch_market_data(http, symbol, Period::Day, 90, 1, DataSource::Auto).await
}

fn provider_order(source: DataSource) -> &'static [DataSource] {
    match source {
        DataSource::Auto => &[
            DataSource::Tonghuashun,
            DataSource::Tencent,
            DataSource::Eastmoney,
            DataSource::Sina,
        ],
        DataSource::Tonghuashun => &[
            DataSource::Tonghuashun,
            DataSource::Tencent,
            DataSource::Eastmoney,
            DataSource::Sina,
        ],
        DataSource::Tencent => &[
            DataSource::Tencent,
            DataSource::Tonghuashun,
            DataSource::Eastmoney,
            DataSource::Sina,
        ],
        DataSource::Eastmoney => &[
            DataSource::Eastmoney,
            DataSource::Tonghuashun,
            DataSource::Tencent,
            DataSource::Sina,
        ],
        DataSource::Sina => &[
            DataSource::Sina,
            DataSource::Eastmoney,
            DataSource::Tonghuashun,
            DataSource::Tencent,
        ],
    }
}

fn check_order(
    source: DataSource,
    symbol: &SymbolInfo,
    period: Period,
    adjust: u8,
) -> Vec<DataSource> {
    let sina_ok = adjust != 2 && sina::supports(symbol, period);
    let mut order = Vec::with_capacity(4);
    if source != DataSource::Sina && sina_ok {
        order.push(DataSource::Sina);
    }
    let candidates: &[DataSource] = match source {
        DataSource::Auto => &[
            DataSource::Eastmoney,
            DataSource::Tencent,
            DataSource::Tonghuashun,
        ],
        DataSource::Tonghuashun => &[
            DataSource::Eastmoney,
            DataSource::Tencent,
            DataSource::Sina,
        ],
        DataSource::Tencent => &[
            DataSource::Eastmoney,
            DataSource::Tonghuashun,
            DataSource::Sina,
        ],
        DataSource::Eastmoney => &[
            DataSource::Tencent,
            DataSource::Tonghuashun,
            DataSource::Sina,
        ],
        DataSource::Sina => &[
            DataSource::Eastmoney,
            DataSource::Tonghuashun,
            DataSource::Tencent,
        ],
    };
    for &candidate in candidates {
        if candidate == DataSource::Sina && !sina_ok {
            continue;
        }
        if !order.contains(&candidate) {
            order.push(candidate);
        }
    }
    order
}

fn provider_key(provider: DataSource) -> &'static str {
    match provider {
        DataSource::Auto => "auto",
        DataSource::Tonghuashun => "ths",
        DataSource::Tencent => "tencent",
        DataSource::Eastmoney => "eastmoney",
        DataSource::Sina => "sina",
    }
}

fn source_name(key: &str) -> &'static str {
    match key {
        "ths" => "同花顺",
        "tencent" => "腾讯行情",
        "eastmoney" => "东方财富",
        "sina" => "新浪财经",
        _ => "未知来源",
    }
}

async fn fetch_provider(
    provider: DataSource,
    http: &reqwest::Client,
    symbol: &SymbolInfo,
    period: Period,
    limit: usize,
    adjust: u8,
    with_quote: bool,
) -> Result<MarketData, String> {
    match provider {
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
            eastmoney::fetch_eastmoney_market_data(http, symbol, period, limit, adjust, with_quote)
                .await
        }
        DataSource::Sina => {
            sina::fetch_sina_market_data(http, symbol, period, limit, with_quote).await
        }
        DataSource::Auto => unreachable!(),
    }
}

#[allow(clippy::too_many_arguments)]
async fn fetch_provider_limited(
    provider: DataSource,
    http: &reqwest::Client,
    symbol: &SymbolInfo,
    period: Period,
    limit: usize,
    adjust: u8,
    with_quote: bool,
) -> Result<MarketData, String> {
    match tokio::time::timeout(
        PROVIDER_TIMEOUT,
        fetch_provider(provider, http, symbol, period, limit, adjust, with_quote),
    )
    .await
    {
        Ok(result) => result,
        Err(_) => Err(format!("请求超时（{} 秒）", PROVIDER_TIMEOUT.as_secs())),
    }
}

fn chain_errors(
    order: &[DataSource],
    completed: &HashMap<DataSource, ProviderResult>,
    upto: usize,
) -> Vec<String> {
    let mut errors = Vec::new();
    for &provider in order.iter().take(upto) {
        match completed.get(&provider) {
            Some(Err(error)) => errors.push(format!("{}: {error}", provider.label())),
            Some(Ok(_)) => {}
            None => errors.push(format!("{}: 响应较慢，已切换备用源", provider.label())),
        }
    }
    errors
}

fn chain_error_result(
    order: &[DataSource],
    completed: &HashMap<DataSource, ProviderResult>,
) -> (ProviderResult, Vec<String>, HashMap<DataSource, ProviderResult>) {
    let errors = chain_errors(order, completed, order.len());
    let joined = if errors.is_empty() {
        "无可用数据源".to_string()
    } else {
        errors.join("；")
    };
    (Err(joined), errors, completed.clone())
}

async fn fetch_chain(
    order: &[DataSource],
    mut results: broadcast::Receiver<(DataSource, ProviderResult)>,
    hedge: Option<std::time::Duration>,
) -> (
    ProviderResult,
    Vec<String>,
    HashMap<DataSource, ProviderResult>,
) {
    if order.is_empty() {
        return (Err("无可用数据源".to_string()), Vec::new(), HashMap::new());
    }
    let mut completed: HashMap<DataSource, ProviderResult> = HashMap::new();
    let mut hedge_sleep = hedge.map(|delay| Box::pin(tokio::time::sleep(delay)));
    let mut hedge_expired = false;
    loop {
        let best = order
            .iter()
            .enumerate()
            .find_map(|(index, provider)| match completed.get(provider) {
                Some(Ok(data)) => Some((index, data.clone())),
                _ => None,
            });
        if let Some((index, data)) = best {
            let earlier_completed = order[..index]
                .iter()
                .all(|provider| completed.contains_key(provider));
            if index == 0 || hedge_expired || earlier_completed {
                let errors = chain_errors(order, &completed, index);
                return (Ok(data), errors, completed);
            }
        }
        if order
            .iter()
            .all(|provider| completed.contains_key(provider))
        {
            return chain_error_result(order, &completed);
        }
        if !hedge_expired
            && let Some(sleep) = hedge_sleep.as_mut()
        {
            tokio::select! {
                message = results.recv() => {
                    match message {
                        Ok((provider, result)) => {
                            completed.insert(provider, result);
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => {}
                        Err(broadcast::error::RecvError::Closed) => {
                            return chain_error_result(order, &completed);
                        }
                    }
                }
                _ = sleep.as_mut() => {
                    hedge_expired = true;
                }
            }
            continue;
        }
        match results.recv().await {
            Ok((provider, result)) => {
                completed.insert(provider, result);
            }
            Err(broadcast::error::RecvError::Lagged(_)) => {}
            Err(broadcast::error::RecvError::Closed) => {
                return chain_error_result(order, &completed);
            }
        }
    }
}

fn bar_key(period: Period, label: &str) -> String {
    let digits: String = label.chars().filter(|ch| ch.is_ascii_digit()).collect();
    let take = if period.is_intraday() { 12 } else { 8 };
    digits.chars().take(take).collect()
}

fn volume_in_shares(source: &str, volume: f64) -> f64 {
    match source {
        "ths" => volume,
        "eastmoney" | "tencent" | "sina" => volume * 100.0,
        _ => volume,
    }
}

fn quote_date(time: Option<&str>) -> String {
    time.map(|value| {
        value
            .chars()
            .filter(|ch| ch.is_ascii_digit())
            .take(8)
            .collect()
    })
    .unwrap_or_default()
}

fn apply_market_checks(
    mut builder: VerificationBuilder,
    primary: &MarketData,
    check: &MarketData,
    period: Period,
    market: crate::model::Market,
    with_quote: bool,
) -> VerificationBuilder {
    let mut check_map: HashMap<String, &KlineBar> = HashMap::new();
    for bar in &check.bars {
        check_map.insert(bar_key(period, &bar.label), bar);
    }

    let mut common: Vec<(&KlineBar, &KlineBar)> = Vec::new();
    let primary_len = if period.is_intraday() {
        primary.bars.len().saturating_sub(1)
    } else {
        primary.bars.len()
    };
    for bar in primary.bars[..primary_len].iter().rev() {
        if let Some(other) = check_map.get(&bar_key(period, &bar.label)) {
            common.push((bar, *other));
            if common.len() >= 3 {
                break;
            }
        }
    }

    if let Some((p, c)) = common.first() {
        builder = builder
            .note(format!(
                "最近公共K线: 主源 {} / 校验源 {}",
                p.label, c.label
            ));
        let tolerance = (0.002, 0.02);
        builder = builder
            .check_number(
                "kline.close",
                "收盘价",
                Some(p.close),
                Some(c.close),
                tolerance.0,
                tolerance.1,
            )
            .check_number(
                "kline.open",
                "开盘价",
                Some(p.open),
                Some(c.open),
                tolerance.0,
                tolerance.1,
            )
            .check_number(
                "kline.high",
                "最高价",
                Some(p.high),
                Some(c.high),
                tolerance.0,
                tolerance.1,
            )
            .check_number(
                "kline.low",
                "最低价",
                Some(p.low),
                Some(c.low),
                tolerance.0,
                tolerance.1,
            );
        if market == crate::model::Market::AShare
            && p.volume > 0.0
            && c.volume > 0.0
        {
            let p_volume = volume_in_shares(primary.source, p.volume);
            let c_volume = volume_in_shares(check.source, c.volume);
            builder = builder
                .check_number(
                    "kline.volume",
                    "成交量（统一为股）",
                    Some(p_volume),
                    Some(c_volume),
                    0.02,
                    100.0,
                )
                .note("成交量比较已按来源单位统一换算为股");
        }
        if common.len() >= 2 {
            let matched = common.iter().all(|(p, c)| {
                (p.close - c.close).abs()
                    <= 0.02_f64.max(0.002 * p.close.abs().max(c.close.abs()))
            });
            let p_text = common
                .iter()
                .rev()
                .map(|(p, _)| format!("{:.2}", p.close))
                .collect::<Vec<_>>()
                .join(" / ");
            let c_text = common
                .iter()
                .rev()
                .map(|(_, c)| format!("{:.2}", c.close))
                .collect::<Vec<_>>()
                .join(" / ");
            builder = builder.add_check(crate::model::FieldCheck {
                field: "kline.close_history".to_string(),
                label: format!("最近{}根收盘价", common.len()),
                primary: p_text,
                secondary: c_text,
                status: if matched { "match" } else { "mismatch" }.to_string(),
                detail: "容差: 相对 0.20% / 绝对 0.02".to_string(),
            });
        }
        if bar_key(period, &p.label) != bar_key(period, &c.label) {
            builder = builder.note("主源与校验源最新K线时间不一致，已比较最近公共K线");
        }
    } else {
        let p_latest = primary.bars.last().map(|bar| bar.label.as_str()).unwrap_or("-");
        let c_latest = check.bars.last().map(|bar| bar.label.as_str()).unwrap_or("-");
        builder = builder.note(format!(
            "未找到公共K线时间点（主源最新 {p_latest} / 校验源最新 {c_latest}）"
        ));
    }

    if with_quote
        && let (Some(pq), Some(cq)) = (primary.quote.as_ref(), check.quote.as_ref())
    {
        let p_date = quote_date(pq.time.as_deref());
        let c_date = quote_date(cq.time.as_deref());
        if !p_date.is_empty() && p_date == c_date {
            builder = builder.check_number(
                "quote.price",
                "实时报价最新价",
                pq.price,
                cq.price,
                0.002,
                0.02,
            );
        } else if !p_date.is_empty() || !c_date.is_empty() {
            builder = builder.note("实时报价日期不同，未比较实时报价");
        }
    }

    builder
}

async fn enrich_market_quote(
    http: &reqwest::Client,
    symbol: &SymbolInfo,
    with_quote: bool,
    preload: eastmoney::QuotePreload,
    data: &mut MarketData,
) {
    if !with_quote {
        return;
    }
    if let Some(quote) = data.quote.as_mut() {
        let _ = tokio::time::timeout(
            QUOTE_ENRICH_TIMEOUT,
            eastmoney::enrich_quote(http, symbol, quote, preload),
        )
        .await;
    }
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
    let order = provider_order(source);
    let check_list = check_order(source, symbol, period, adjust);
    let mut providers: Vec<DataSource> = Vec::new();
    for &provider in order.iter().chain(check_list.iter()) {
        if !providers.contains(&provider) {
            providers.push(provider);
        }
    }
    let (results_tx, primary_rx) = broadcast::channel::<(DataSource, ProviderResult)>(16);
    let check_rx = results_tx.subscribe();
    let mut prewarm = Vec::with_capacity(providers.len());
    for provider in providers {
        let http = http.clone();
        let symbol = symbol.clone();
        let tx = results_tx.clone();
        prewarm.push(tokio::spawn(async move {
            let result = fetch_provider_limited(
                provider, &http, &symbol, period, limit, adjust, with_quote,
            )
            .await;
            let _ = tx.send((provider, result));
        }));
    }
    drop(results_tx);
    let preload_handle = if with_quote && symbol.market != crate::model::Market::AShare {
        let http = http.clone();
        let symbol = symbol.clone();
        let with_metrics = matches!(
            source,
            DataSource::Auto | DataSource::Tonghuashun | DataSource::Sina
        );
        Some(tokio::spawn(async move {
            eastmoney::preload_quote(&http, &symbol, with_metrics).await
        }))
    } else {
        None
    };
    let primary_hedge = Some(HEDGE_DELAY);
    let primary_task = async {
        let (mut primary_res, primary_errors, _) =
            fetch_chain(order, primary_rx, primary_hedge).await;
        let preload = match preload_handle {
            Some(mut handle) => {
                match tokio::time::timeout(QUOTE_PRELOAD_GRACE, &mut handle).await {
                    Ok(Ok(preload)) => preload,
                    _ => {
                        handle.abort();
                        eastmoney::QuotePreload::default()
                    }
                }
            }
            None => eastmoney::QuotePreload::default(),
        };
        if let Ok(data) = primary_res.as_mut() {
            enrich_market_quote(http, symbol, with_quote, preload.clone(), data).await;
        }
        (primary_res, primary_errors, preload)
    };
    let check_task = async {
        if check_list.is_empty() {
            (
                Err("无可用校验源".to_string()),
                Vec::new(),
                HashMap::new(),
            )
        } else {
            fetch_chain(&check_list, check_rx, Some(HEDGE_DELAY)).await
        }
    };
    let ((primary_res, primary_errors, preload), (check_res, check_errors, check_completed)) =
        tokio::join!(primary_task, check_task);
    for handle in prewarm {
        handle.abort();
    }

    let mut result = match (primary_res, check_res) {
        (Ok(mut primary), Ok(mut check)) => {
            if check.source == primary.source
                && let Some(alternate) = check_list.iter().find_map(|&provider| {
                    match check_completed.get(&provider) {
                        Some(Ok(data)) if data.source != primary.source => Some(data.clone()),
                        _ => None,
                    }
                })
            {
                check = alternate;
            }
            let primary_name = source_name(primary.source);
            let same_source = primary.source == check.source;
            let check_name = if same_source {
                "另一校验源"
            } else {
                source_name(check.source)
            };
            let mut builder = VerificationBuilder::new(primary_name, check_name, false)
                .primary(true, "主源返回K线及报价");
            if same_source {
                builder = builder.secondary(false, "交叉校验", "校验源与主源相同，未能独立校验");
            } else {
                builder = builder.secondary(true, "交叉校验", "校验源返回K线及报价");
                builder = apply_market_checks(
                    builder,
                    &primary,
                    &check,
                    period,
                    symbol.market,
                    with_quote,
                );
            }
            if !primary_errors.is_empty() {
                if source == DataSource::Auto {
                    builder = builder.note(format!(
                        "自动模式主源回退记录: {}",
                        primary_errors.join("；")
                    ));
                } else {
                    let intended = provider_key(order[0]);
                    if intended != primary.source {
                        builder = builder.fallback(format!(
                            "{}不可用，已降级至{}",
                            source_name(intended),
                            primary_name
                        ));
                    }
                }
            }
            if !check_errors.is_empty() && !same_source {
                builder = builder.note(format!(
                    "校验源回退记录: {}",
                    check_errors.join("；")
                ));
            }
            if source == DataSource::Sina {
                builder = builder.note("新浪财经K线为不复权数据，已按不复权处理");
            }
            primary.verification = Some(builder.finish());
            Ok(primary)
        }
        (Err(primary_error), Ok(mut check)) => {
            enrich_market_quote(http, symbol, with_quote, preload, &mut check).await;
            let check_name = source_name(check.source);
            let mut builder = VerificationBuilder::new(check_name, "原主源", false)
                .primary(true, "备源返回K线及报价")
                .secondary(
                    false,
                    "原主源",
                    format!("主源不可用: {primary_error}"),
                )
                .fallback(format!("原主源不可用，已降级至{check_name}"));
            if !check_errors.is_empty() {
                builder = builder.note(format!(
                    "备源回退记录: {}",
                    check_errors.join("；")
                ));
            }
            check.verification = Some(builder.finish());
            Ok(check)
        }
        (Err(primary_error), Err(check_error)) => Err(format!(
            "行情获取失败: {primary_error}；校验源: {check_error}"
        )),
        (Ok(mut primary), Err(check_error)) => {
            let primary_name = source_name(primary.source);
            let mut builder = VerificationBuilder::new(primary_name, "交叉校验源", false)
                .primary(true, "主源返回K线及报价")
                .secondary(false, "交叉校验", check_error);
            if !primary_errors.is_empty() && source != DataSource::Auto {
                let intended = provider_key(order[0]);
                if intended != primary.source {
                    builder = builder.fallback(format!(
                        "{}不可用，已降级至{}",
                        source_name(intended),
                        primary_name
                    ));
                }
            }
            if source == DataSource::Sina {
                builder = builder.note("新浪财经K线为不复权数据，已按不复权处理");
            }
            primary.verification = Some(builder.finish());
            Ok(primary)
        }
    };
    if let Ok(data) = result.as_mut()
        && let Some(quote) = data.quote.as_ref()
    {
        append_quote_bar(
            &mut data.bars,
            quote,
            symbol.market,
            period,
            adjust,
            data.source,
            limit,
        );
    }
    let stale_period = result
        .as_ref()
        .is_ok_and(|data| needs_period_bar(&data.bars, data.quote.as_ref(), period));
    if stale_period {
        let quote = result.as_ref().ok().and_then(|data| data.quote.clone());
        let result_source = result.as_ref().ok().map(|data| data.source);
        let source = result
            .as_ref()
            .ok()
            .and_then(|data| DataSource::parse(Some(data.source)).ok());
        if let (Some(quote), Some(source), Some(result_source)) = (quote, source, result_source) {
            let direct = fetch_provider_limited(
                source,
                http,
                symbol,
                Period::Day,
                40,
                adjust,
                false,
            )
            .await;
            let mut daily = match direct {
                Ok(daily) if !daily.bars.is_empty() => Some(daily),
                _ => Box::pin(fetch_market_data_inner(
                    http,
                    symbol,
                    Period::Day,
                    40,
                    adjust,
                    source,
                    false,
                ))
                .await
                .ok(),
            };
            if let Some(daily) = daily.as_mut()
                && daily.source == result_source
            {
                append_quote_bar(
                    &mut daily.bars,
                    &quote,
                    symbol.market,
                    Period::Day,
                    adjust,
                    daily.source,
                    40,
                );
                if let Ok(data) = result.as_mut() {
                    append_period_bar_from_daily(
                        &mut data.bars,
                        &daily.bars,
                        &quote,
                        period,
                        limit,
                    );
                }
            }
        }
    }
    result
}

pub async fn fetch_quote(
    http: &reqwest::Client,
    symbol: &SymbolInfo,
    source: DataSource,
) -> Result<Quote, String> {
    let data = fetch_market_data(http, symbol, Period::Day, 3, 0, source).await?;
    data.quote.ok_or_else(|| "实时报价暂不可用".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bar_keys() {
        assert_eq!(bar_key(Period::Day, "2026-12-25"), "20261225");
        assert_eq!(bar_key(Period::Week, "2026-12-25"), "20261225");
        assert_eq!(
            bar_key(Period::Min60, "2026-12-28 14:40:00"),
            "202612281440"
        );
    }

    #[test]
    fn converts_volume_units() {
        assert_eq!(volume_in_shares("ths", 100.0), 100.0);
        assert_eq!(volume_in_shares("eastmoney", 100.0), 10_000.0);
        assert_eq!(volume_in_shares("sina", 100.0), 10_000.0);
    }

    #[test]
    fn builds_order_for_sina() {
        assert_eq!(provider_order(DataSource::Sina)[0], DataSource::Sina);
        assert_eq!(provider_order(DataSource::Auto)[0], DataSource::Tonghuashun);
    }

    fn placeholder_market_data(source: &'static str) -> MarketData {
        MarketData {
            name: String::new(),
            bars: Vec::new(),
            quote: None,
            source,
            verification: None,
        }
    }

    #[tokio::test]
    async fn hedges_to_fallback_when_preferred_is_slow() {
        let order = [DataSource::Tonghuashun, DataSource::Tencent];
        let (tx, rx) = broadcast::channel(4);
        let _ = tx.send((DataSource::Tencent, Ok(placeholder_market_data("tencent"))));
        let (result, errors, _) =
            fetch_chain(&order, rx, Some(std::time::Duration::from_millis(20))).await;
        assert_eq!(result.unwrap().source, "tencent");
        assert!(errors[0].contains("响应较慢"));
    }

    #[tokio::test]
    async fn prefers_priority_when_preferred_is_ready() {
        let order = [DataSource::Tonghuashun, DataSource::Tencent];
        let (tx, rx) = broadcast::channel(4);
        let _ = tx.send((DataSource::Tencent, Ok(placeholder_market_data("tencent"))));
        let _ = tx.send((DataSource::Tonghuashun, Ok(placeholder_market_data("ths"))));
        let (result, errors, _) =
            fetch_chain(&order, rx, Some(std::time::Duration::from_millis(500))).await;
        assert_eq!(result.unwrap().source, "ths");
        assert!(errors.is_empty());
    }

    #[tokio::test]
    async fn strict_mode_waits_for_preferred_priority() {
        let order = [DataSource::Eastmoney, DataSource::Tencent];
        let (tx, rx) = broadcast::channel(4);
        let _ = tx.send((DataSource::Tencent, Ok(placeholder_market_data("tencent"))));
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            let _ = tx.send((DataSource::Eastmoney, Ok(placeholder_market_data("eastmoney"))));
        });
        let (result, errors, _) = fetch_chain(&order, rx, None).await;
        assert_eq!(result.unwrap().source, "eastmoney");
        assert!(errors.is_empty());
    }

}
