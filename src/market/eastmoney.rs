use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use chrono::{NaiveDate, Utc};
use serde::Deserialize;
use serde_json::Value;

use crate::market::bars::{align_bar_times, clean_bars};
use crate::market::holders::eastmoney_secucode;
use crate::market::time::parse_time_ms;
use crate::market::util::{fetch_url, field_f64, field_string, value_as_f64};
use crate::model::{KlineBar, KlineData, Market, MarketData, Period, Quote, QuoteLevel, SymbolInfo};

const QUOTE_FIELDS: &str = "f11,f12,f13,f14,f15,f16,f17,f18,f19,f20,f31,f32,f33,f34,f35,f36,f37,f38,f39,f40,f43,f44,f45,f46,f47,f48,f49,f50,f51,f52,f57,f58,f59,f60,f71,f84,f85,f106,f116,f117,f124,f161,f162,f163,f164,f167,f168,f169,f170,f171,f174,f175,f191,f192,f260,f261,f602";
const INDEX_SECID: &str = "1.000300";
const HISTORY_TTL: Duration = Duration::from_secs(30 * 60);
const DIVIDEND_TTL: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Debug, Clone, Default)]
pub(crate) struct QuotePreload {
    metrics: Option<Quote>,
    history: Option<HistoryStats>,
    dividend: Option<f64>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct HistoryStats {
    history_high: Option<f64>,
    history_low: Option<f64>,
    beta: Option<f64>,
}

impl HistoryStats {
    pub(crate) fn from_points(stock: &[HistoryPoint], index: &[HistoryPoint]) -> Self {
        Self {
            history_high: stock
                .iter()
                .map(|point| point.high)
                .filter(|value| value.is_finite() && *value > 0.0)
                .reduce(f64::max),
            history_low: stock
                .iter()
                .map(|point| point.low)
                .filter(|value| value.is_finite() && *value > 0.0)
                .reduce(f64::min),
            beta: compute_beta(stock, index),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct HistoryPoint {
    pub(crate) date: String,
    pub(crate) close: f64,
    pub(crate) high: f64,
    pub(crate) low: f64,
}

type HistoryCache = Mutex<HashMap<String, (Instant, HistoryStats)>>;
type DividendCache = Mutex<HashMap<String, (Instant, Option<f64>)>>;

static HISTORY_CACHE: LazyLock<HistoryCache> = LazyLock::new(|| Mutex::new(HashMap::new()));
static DIVIDEND_CACHE: LazyLock<DividendCache> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) async fn fetch_eastmoney_market_data(
    http: &reqwest::Client,
    symbol: &SymbolInfo,
    period: Period,
    limit: usize,
    adjust: u8,
    with_quote: bool,
) -> Result<MarketData, String> {
    if symbol.eastmoney_secids.len() <= 1 {
        let Some(secid) = symbol.eastmoney_secids.first() else {
            return Err("缺少东方财富证券代码".to_string());
        };
        return fetch_eastmoney_secid(
            http,
            secid,
            symbol.market,
            period,
            limit,
            adjust,
            with_quote,
        )
        .await;
    }

    let count = symbol.eastmoney_secids.len();
    let mut errors = vec![String::new(); count];
    let mut set = tokio::task::JoinSet::new();
    for (index, secid) in symbol.eastmoney_secids.iter().cloned().enumerate() {
        let http = http.clone();
        let market = symbol.market;
        set.spawn(async move {
            (
                index,
                fetch_eastmoney_secid(
                    &http, &secid, market, period, limit, adjust, with_quote,
                )
                .await,
            )
        });
    }
    while let Some(joined) = set.join_next().await {
        match joined {
            Ok((_, Ok(data))) => {
                set.abort_all();
                return Ok(data);
            }
            Ok((index, Err(error))) => errors[index] = error,
            Err(error) => errors.push(format!("查询任务失败: {error}")),
        }
    }
    Err(errors
        .into_iter()
        .rev()
        .find(|error| !error.is_empty())
        .unwrap_or_else(|| "未获取到有效行情数据".to_string()))
}

async fn fetch_eastmoney_secid(
    http: &reqwest::Client,
    secid: &str,
    market: Market,
    period: Period,
    limit: usize,
    adjust: u8,
    with_quote: bool,
) -> Result<MarketData, String> {
    let (kline_result, quote_result) = tokio::join!(
        fetch_eastmoney_kline(http, secid, period, limit, adjust),
        fetch_eastmoney_quote(http, secid),
    );
    let mut kline = kline_result?;
    let quote = if with_quote { quote_result.ok() } else { None };
    align_bar_times(&mut kline.bars, market, period, quote.as_ref());
    Ok(MarketData {
        name: kline.name,
        bars: kline.bars,
        quote,
        source: "eastmoney",
        verification: None,
    })
}

async fn fetch_eastmoney_kline(
    http: &reqwest::Client,
    secid: &str,
    period: Period,
    limit: usize,
    adjust: u8,
) -> Result<KlineData, String> {
    let query = format!(
        "secid={secid}&fields1=f1,f2,f3,f4,f5,f6&fields2=f51,f52,f53,f54,f55,f56,f57,f58,f59,f60,f61&klt={}&fqt={adjust}&end=20500101&lmt={limit}",
        period.klt()
    );
    let url = format!("https://push2his.eastmoney.com/api/qt/stock/kline/get?{query}");
    let bytes = fetch_url(http, &url).await?;
    let text = decode_eastmoney_text(&bytes);

    let response: EmKlineResponse =
        serde_json::from_str(&text).map_err(|error| format!("解析K线数据失败: {error}"))?;
    let data = response.data.ok_or_else(|| {
        if response.msg.trim().is_empty() {
            "未找到该代码的K线数据，请检查代码格式或市场前缀".to_string()
        } else {
            format!("行情接口提示: {}", response.msg.trim())
        }
    })?;

    let mut bars = Vec::with_capacity(data.klines.len());
    for line in &data.klines {
        let parts: Vec<&str> = line.split(',').collect();
        if parts.len() < 7 {
            continue;
        }
        let Some(time_ms) = parse_time_ms(parts[0]) else {
            continue;
        };
        let (Ok(open), Ok(close), Ok(high), Ok(low), Ok(volume)) = (
            parts[1].trim().parse::<f64>(),
            parts[2].trim().parse::<f64>(),
            parts[3].trim().parse::<f64>(),
            parts[4].trim().parse::<f64>(),
            parts[5].trim().parse::<f64>(),
        ) else {
            continue;
        };
        let amount = parts[6].trim().parse::<f64>().unwrap_or(0.0);
        bars.push(KlineBar {
            time_ms,
            label: parts[0].trim().to_string(),
            open,
            high,
            low,
            close,
            volume,
            amount,
        });
    }

    let bars = clean_bars(bars, limit);

    if bars.is_empty() {
        return Err("未获取到有效的K线数据".to_string());
    }

    let name = if data.name.trim().is_empty() {
        "未知名称".to_string()
    } else {
        data.name.trim().to_string()
    };

    Ok(KlineData { name, bars })
}

async fn fetch_eastmoney_quote(http: &reqwest::Client, secid: &str) -> Result<Quote, String> {
    let query = format!("secid={secid}&fields={QUOTE_FIELDS}");
    let url = format!("https://push2.eastmoney.com/api/qt/stock/get?{query}");
    let bytes = fetch_url(http, &url).await?;
    let text = decode_eastmoney_text(&bytes);

    let response: EmQuoteResponse =
        serde_json::from_str(&text).map_err(|error| format!("解析实时报价失败: {error}"))?;
    let data = response
        .data
        .ok_or_else(|| "实时报价暂不可用".to_string())?;
    parse_eastmoney_quote(secid, data.fields)
}

fn quote_time(secid: &str, fields: &HashMap<String, Value>) -> Option<String> {
    let timestamp = field_f64(fields, "f124").filter(|value| *value > 0.0)? as i64;
    let zone: chrono_tz::Tz = if secid.starts_with("116.") {
        chrono_tz::Asia::Hong_Kong
    } else if secid.starts_with("105.")
        || secid.starts_with("106.")
        || secid.starts_with("107.")
    {
        chrono_tz::America::New_York
    } else {
        chrono_tz::Asia::Shanghai
    };
    chrono::DateTime::from_timestamp(timestamp, 0)
        .map(|datetime| datetime.with_timezone(&zone).format("%Y%m%d%H%M%S").to_string())
}

fn parse_eastmoney_quote(secid: &str, fields: HashMap<String, Value>) -> Result<Quote, String> {
    let decimal = field_f64(&fields, "f59").unwrap_or(2.0).clamp(0.0, 6.0) as i32;
    let scale = 10f64.powi(decimal);
    let price_of = |key: &str| field_f64(&fields, key).map(|value| value / scale);
    let ratio_of = |key: &str| field_f64(&fields, key).map(|value| value / 100.0);
    let price = price_of("f43");

    if price.is_none() {
        return Err("实时报价暂不可用".to_string());
    }

    let fallback_code = secid
        .split_once('.')
        .map(|(_, code)| code.to_string())
        .unwrap_or_else(|| secid.to_string());
    let volume_unit = if secid.starts_with("1.") || secid.starts_with("0.") {
        "手"
    } else {
        "股"
    }
    .to_string();
    let lot_size = field_f64(&fields, "f602")
        .filter(|value| *value > 0.0)
        .or_else(|| field_f64(&fields, "f106").filter(|value| *value > 0.0));

    let buy_keys = [
        ("f19", "f20"),
        ("f17", "f18"),
        ("f15", "f16"),
        ("f13", "f14"),
        ("f11", "f12"),
    ];
    let sell_keys = [
        ("f39", "f40"),
        ("f37", "f38"),
        ("f35", "f36"),
        ("f33", "f34"),
        ("f31", "f32"),
    ];
    let levels = |keys: [(&str, &str); 5]| -> Vec<QuoteLevel> {
        keys.iter()
            .filter_map(|(price_key, volume_key)| {
                let level_price = price_of(price_key);
                let level_volume = field_f64(&fields, volume_key);
                if level_price.is_none() && level_volume.is_none() {
                    None
                } else {
                    Some(QuoteLevel {
                        price: level_price,
                        volume: level_volume,
                    })
                }
            })
            .collect()
    };

    Ok(Quote {
        name: field_string(&fields, "f58").unwrap_or_default(),
        code: field_string(&fields, "f57").unwrap_or(fallback_code),
        price,
        high: price_of("f44"),
        low: price_of("f45"),
        open: price_of("f46"),
        prev_close: price_of("f60"),
        change: price_of("f169"),
        change_pct: ratio_of("f170"),
        volume: field_f64(&fields, "f47"),
        amount: field_f64(&fields, "f48"),
        time: quote_time(secid, &fields),
        delayed: false,
        volume_unit: Some(volume_unit),
        avg_price: price_of("f71"),
        turnover_rate: ratio_of("f168"),
        amplitude: ratio_of("f171"),
        volume_ratio: ratio_of("f50"),
        pe_dynamic: ratio_of("f162"),
        pe_static: ratio_of("f163"),
        pe_ttm: ratio_of("f164"),
        pb: ratio_of("f167"),
        total_market_cap: field_f64(&fields, "f116"),
        float_market_cap: field_f64(&fields, "f117"),
        total_shares: field_f64(&fields, "f84"),
        float_shares: field_f64(&fields, "f85"),
        limit_up: price_of("f51"),
        limit_down: price_of("f52"),
        outer_volume: field_f64(&fields, "f49"),
        inner_volume: field_f64(&fields, "f161"),
        week52_high: price_of("f174"),
        week52_low: price_of("f175"),
        history_high: None,
        history_low: None,
        dividend_ttm: None,
        dividend_yield_ttm: None,
        beta: None,
        lot_size,
        after_hours_volume: field_f64(&fields, "f260"),
        after_hours_amount: field_f64(&fields, "f261"),
        commission_ratio: ratio_of("f191"),
        commission_diff: field_f64(&fields, "f192"),
        bids: levels(buy_keys),
        asks: levels(sell_keys),
    })
}

pub(crate) async fn preload_quote(
    http: &reqwest::Client,
    symbol: &SymbolInfo,
    with_metrics: bool,
) -> QuotePreload {
    let secid = symbol.eastmoney_secids.first().cloned();
    let metrics_future = async {
        if !with_metrics {
            return None;
        }
        match secid.as_deref() {
            Some(secid) => fetch_eastmoney_quote(http, secid).await.ok(),
            None => None,
        }
    };
    let history_future = async {
        match secid.as_deref() {
            Some(secid) => fetch_history_stats(http, secid).await,
            None => None,
        }
    };
    let (metrics, history, dividend) = tokio::join!(
        metrics_future,
        history_future,
        fetch_dividend_ttm(http, symbol),
    );
    QuotePreload {
        metrics,
        history,
        dividend,
    }
}

pub(crate) async fn enrich_quote(
    http: &reqwest::Client,
    symbol: &SymbolInfo,
    quote: &mut Quote,
    preload: QuotePreload,
) {
    let needs_metrics = quote.pe_ttm.is_none() && quote.total_market_cap.is_none();
    let eastmoney_metrics = if needs_metrics {
        preload.metrics
    } else {
        None
    };
    let had_eastmoney_metrics = eastmoney_metrics.is_some();
    if let Some(metrics) = eastmoney_metrics {
        merge_quote_metrics(quote, metrics);
    }
    let history = preload.history;
    let preload_dividend = preload.dividend;
    let needs_dividend = symbol.market == Market::AShare
        && quote.dividend_ttm.is_none()
        && preload_dividend.is_none();

    let tencent_symbol = symbol.tencent_symbols.first().cloned();
    let needs_tencent_metrics = needs_metrics && !had_eastmoney_metrics;
    let needs_levels =
        symbol.market == Market::AShare && quote.bids.is_empty() && quote.asks.is_empty();
    let needs_history_fallback = history.is_none() && symbol.market == Market::AShare;
    let tencent_metrics_future = async {
        if !needs_tencent_metrics {
            return None;
        }
        match tencent_symbol.as_deref() {
            Some(tencent_symbol) => {
                super::tencent::fetch_tencent_direct_quote(http, tencent_symbol, symbol.market)
                    .await
            }
            None => None,
        }
    };
    let levels_future = async {
        if !needs_levels {
            return None;
        }
        match tencent_symbol.as_deref() {
            Some(tencent_symbol) => {
                super::tencent::fetch_tencent_levels(http, tencent_symbol).await
            }
            None => None,
        }
    };
    let history_future = async {
        if !needs_history_fallback {
            return None;
        }
        match tencent_symbol.as_deref() {
            Some(tencent_symbol) => {
                super::tencent::fetch_tencent_history_stats(http, tencent_symbol).await
            }
            None => None,
        }
    };
    let dividend_future = async {
        if !needs_dividend {
            return None;
        }
        tokio::time::timeout(Duration::from_millis(700), fetch_dividend_ttm(http, symbol))
            .await
            .unwrap_or_default()
    };
    let (tencent_metrics, tencent_levels, tencent_history, fetched_dividend) =
        tokio::join!(tencent_metrics_future, levels_future, history_future, dividend_future);

    if let Some(metrics) = tencent_metrics {
        merge_quote_metrics(quote, metrics);
    }
    if quote.volume_unit.is_none() {
        quote.volume_unit = Some(
            if symbol.market == Market::AShare {
                "手"
            } else {
                "股"
            }
            .to_string(),
        );
    }
    if quote.dividend_ttm.is_none() {
        quote.dividend_ttm = preload_dividend.or(fetched_dividend);
    }
    if quote.dividend_yield_ttm.is_none() {
        if let (Some(dividend), Some(price)) = (quote.dividend_ttm, quote.price) {
            if price > 0.0 {
                quote.dividend_yield_ttm = Some(dividend / price * 100.0);
            }
        }
    }
    if let Some(stats) = history {
        apply_history(quote, stats, symbol.market);
    }
    if quote.bids.is_empty() && quote.asks.is_empty() {
        if let Some((bids, asks)) = tencent_levels {
            quote.bids = bids;
            quote.asks = asks;
        }
    }
    if let Some(stats) = tencent_history {
        apply_history(quote, stats, symbol.market);
    }
}

fn apply_history(quote: &mut Quote, stats: HistoryStats, market: Market) {
    quote.history_high = max_price(stats.history_high, quote.high);
    quote.history_low = min_price(stats.history_low, quote.low);
    if quote.beta.is_none() && market == Market::AShare {
        quote.beta = stats.beta;
    }
}

fn merge_quote_metrics(target: &mut Quote, source: Quote) {
    target.time = target.time.take().or(source.time);
    target.volume_unit = target.volume_unit.take().or(source.volume_unit);
    target.avg_price = target.avg_price.or(source.avg_price);
    target.turnover_rate = target.turnover_rate.or(source.turnover_rate);
    target.amplitude = target.amplitude.or(source.amplitude);
    target.volume_ratio = target.volume_ratio.or(source.volume_ratio);
    target.pe_dynamic = target.pe_dynamic.or(source.pe_dynamic);
    target.pe_static = target.pe_static.or(source.pe_static);
    target.pe_ttm = target.pe_ttm.or(source.pe_ttm);
    target.pb = target.pb.or(source.pb);
    target.total_market_cap = target.total_market_cap.or(source.total_market_cap);
    target.float_market_cap = target.float_market_cap.or(source.float_market_cap);
    target.total_shares = target.total_shares.or(source.total_shares);
    target.float_shares = target.float_shares.or(source.float_shares);
    target.limit_up = target.limit_up.or(source.limit_up);
    target.limit_down = target.limit_down.or(source.limit_down);
    target.outer_volume = target.outer_volume.or(source.outer_volume);
    target.inner_volume = target.inner_volume.or(source.inner_volume);
    target.week52_high = target.week52_high.or(source.week52_high);
    target.week52_low = target.week52_low.or(source.week52_low);
    target.dividend_ttm = target.dividend_ttm.or(source.dividend_ttm);
    target.dividend_yield_ttm = target.dividend_yield_ttm.or(source.dividend_yield_ttm);
    target.beta = target.beta.or(source.beta);
    target.lot_size = target.lot_size.or(source.lot_size);
    target.after_hours_volume = target.after_hours_volume.or(source.after_hours_volume);
    target.after_hours_amount = target.after_hours_amount.or(source.after_hours_amount);
    target.commission_ratio = target.commission_ratio.or(source.commission_ratio);
    target.commission_diff = target.commission_diff.or(source.commission_diff);
    if target.bids.is_empty() {
        target.bids = source.bids;
    }
    if target.asks.is_empty() {
        target.asks = source.asks;
    }
}

async fn fetch_history_stats(http: &reqwest::Client, secid: &str) -> Option<HistoryStats> {
    if let Some(stats) = cached_history(secid) {
        return Some(stats);
    }

    let (stock_result, index_result) = tokio::join!(
        fetch_history_series(http, secid, 1),
        fetch_history_series(http, INDEX_SECID, 0),
    );
    let stock = stock_result.ok()?;
    if stock.is_empty() {
        return None;
    }
    let index = index_result.unwrap_or_default();
    let stats = HistoryStats::from_points(&stock, &index);

    if let Ok(mut cache) = HISTORY_CACHE.lock() {
        cache.insert(secid.to_string(), (Instant::now(), stats));
    }
    Some(stats)
}

fn cached_history(secid: &str) -> Option<HistoryStats> {
    let cache = HISTORY_CACHE.lock().ok()?;
    let (stored_at, stats) = cache.get(secid)?;
    (stored_at.elapsed() < HISTORY_TTL).then_some(*stats)
}

async fn fetch_history_series(
    http: &reqwest::Client,
    secid: &str,
    fqt: u8,
) -> Result<Vec<HistoryPoint>, String> {
    let url = format!(
        "https://push2his.eastmoney.com/api/qt/stock/kline/get?secid={secid}&fields1=f1,f2,f3&fields2=f51,f53,f54,f55&klt=101&fqt={fqt}&beg=19900101&end=20500101&lmt=10000"
    );
    let bytes = fetch_url(http, &url).await?;
    let text = decode_eastmoney_text(&bytes);
    let response: EmKlineResponse =
        serde_json::from_str(&text).map_err(|error| format!("解析历史K线失败: {error}"))?;
    let data = response.data.ok_or_else(|| "历史K线暂不可用".to_string())?;
    let mut points = Vec::with_capacity(data.klines.len());
    for line in &data.klines {
        let parts: Vec<&str> = line.split(',').collect();
        if parts.len() < 4 {
            continue;
        }
        let (Ok(close), Ok(high), Ok(low)) = (
            parts[1].trim().parse::<f64>(),
            parts[2].trim().parse::<f64>(),
            parts[3].trim().parse::<f64>(),
        ) else {
            continue;
        };
        points.push(HistoryPoint {
            date: parts[0].trim().to_string(),
            close,
            high,
            low,
        });
    }
    Ok(points)
}

async fn fetch_dividend_ttm(http: &reqwest::Client, symbol: &SymbolInfo) -> Option<f64> {
    let (_, secucode) = eastmoney_secucode(symbol)?;
    let code = secucode.split_once('.').map(|(code, _)| code)?;
    if let Some(value) = cached_dividend(&secucode) {
        return value;
    }

    let url = format!(
        "https://datacenter-web.eastmoney.com/api/data/v1/get?reportName=RPT_SHAREBONUS_DET&columns=ALL&filter=(SECURITY_CODE=\"{code}\")&pageNumber=1&pageSize=30&sortColumns=EX_DIVIDEND_DATE&sortTypes=-1&source=WEB&client=WEB"
    );
    let bytes = fetch_url(http, &url).await.ok()?;
    let text = decode_eastmoney_text(&bytes);
    let value: Value = serde_json::from_str(&text).ok()?;
    let rows = value
        .pointer("/result/data")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let today = Utc::now()
        .with_timezone(&chrono_tz::Asia::Shanghai)
        .date_naive();
    let cutoff = today - chrono::Duration::days(365);
    let mut total = 0.0;
    let mut has_dividend = false;
    for row in rows {
        let Some(date_text) = row.get("EX_DIVIDEND_DATE").and_then(Value::as_str) else {
            continue;
        };
        let date_part = date_text.split_whitespace().next().unwrap_or(date_text);
        let Ok(ex_date) = NaiveDate::parse_from_str(date_part, "%Y-%m-%d") else {
            continue;
        };
        if ex_date > today || ex_date <= cutoff {
            continue;
        }
        let Some(bonus) = row.get("PRETAX_BONUS_RMB").and_then(value_as_f64) else {
            continue;
        };
        if bonus.is_finite() && bonus > 0.0 {
            total += bonus / 10.0;
            has_dividend = true;
        }
    }
    let result = has_dividend.then_some(total);
    if let Ok(mut cache) = DIVIDEND_CACHE.lock() {
        cache.insert(secucode, (Instant::now(), result));
    }
    result
}

fn cached_dividend(secucode: &str) -> Option<Option<f64>> {
    let cache = DIVIDEND_CACHE.lock().ok()?;
    let (stored_at, value) = cache.get(secucode)?;
    (stored_at.elapsed() < DIVIDEND_TTL).then_some(*value)
}

fn compute_beta(stock: &[HistoryPoint], index: &[HistoryPoint]) -> Option<f64> {
    if stock.len() < 2 || index.len() < 2 {
        return None;
    }
    let index_by_date: HashMap<&str, f64> = index
        .iter()
        .filter(|point| point.close.is_finite() && point.close > 0.0)
        .map(|point| (point.date.as_str(), point.close))
        .collect();
    let pairs: Vec<(f64, f64)> = stock
        .iter()
        .filter(|point| point.close.is_finite() && point.close > 0.0)
        .filter_map(|point| {
            index_by_date
                .get(point.date.as_str())
                .map(|&index_close| (point.close, index_close))
        })
        .collect();
    if pairs.len() < 3 {
        return None;
    }
    let returns: Vec<(f64, f64)> = pairs
        .windows(2)
        .filter_map(|window| {
            let (previous_stock, previous_index) = window[0];
            let (current_stock, current_index) = window[1];
            if previous_stock <= 0.0 || previous_index <= 0.0 {
                return None;
            }
            Some((
                (current_stock - previous_stock) / previous_stock,
                (current_index - previous_index) / previous_index,
            ))
        })
        .collect();
    if returns.len() < 2 {
        return None;
    }
    let window = if returns.len() > 250 {
        &returns[returns.len() - 250..]
    } else {
        &returns[..]
    };
    let count = window.len() as f64;
    let mean_stock = window.iter().map(|(stock, _)| stock).sum::<f64>() / count;
    let mean_index = window.iter().map(|(_, index)| index).sum::<f64>() / count;
    let mut covariance = 0.0;
    let mut variance = 0.0;
    for (stock_return, index_return) in window {
        covariance += (stock_return - mean_stock) * (index_return - mean_index);
        variance += (index_return - mean_index).powi(2);
    }
    if variance <= f64::EPSILON {
        None
    } else {
        Some(covariance / variance)
    }
}

fn max_price(left: Option<f64>, right: Option<f64>) -> Option<f64> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.max(right)),
        (Some(value), None) | (None, Some(value)) => Some(value),
        (None, None) => None,
    }
}

fn min_price(left: Option<f64>, right: Option<f64>) -> Option<f64> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (Some(value), None) | (None, Some(value)) => Some(value),
        (None, None) => None,
    }
}

pub(crate) fn decode_eastmoney_text(bytes: &[u8]) -> String {
    let utf8 = std::str::from_utf8(bytes)
        .ok()
        .map(|text| text.trim_start_matches('\u{feff}').to_string());
    let (gbk, _, _) = encoding_rs::GB18030.decode(bytes);
    let gbk = gbk.into_owned();

    match utf8 {
        Some(text)
            if !text.contains('\u{fffd}') && (!contains_cjk(&gbk) || contains_cjk(&text)) =>
        {
            text
        }
        _ => gbk,
    }
}

fn contains_cjk(text: &str) -> bool {
    text.chars().any(|character| {
        matches!(
            character as u32,
            0x3400..=0x9FFF | 0xF900..=0xFAFF
        )
    })
}

#[derive(Deserialize)]
struct EmKlineResponse {
    data: Option<EmKlineData>,
    #[serde(default)]
    msg: String,
}

#[derive(Deserialize)]
struct EmKlineData {
    #[serde(default)]
    name: String,
    #[serde(default)]
    klines: Vec<String>,
}

#[derive(Deserialize)]
struct EmQuoteResponse {
    data: Option<EmQuoteData>,
}

#[derive(Deserialize)]
struct EmQuoteData {
    #[serde(flatten)]
    fields: HashMap<String, Value>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_eastmoney_utf8_and_gb18030() {
        let utf8 = "{\"name\":\"浦发银行\"}".as_bytes();
        assert!(decode_eastmoney_text(utf8).contains("浦发银行"));

        let (gbk, _, _) = encoding_rs::GB18030.encode("{\"name\":\"浦发银行\"}");
        assert!(decode_eastmoney_text(&gbk).contains("浦发银行"));
    }

    #[test]
    fn parses_eastmoney_detail_quote_fields() {
        let first = serde_json::json!({
            "f57": "603712", "f58": "七一二", "f59": 2,
            "f43": 1273, "f44": 1363, "f45": 1258, "f46": 1359, "f60": 1355,
            "f169": -82, "f170": -605, "f47": 457655, "f48": 589664690,
            "f49": 189347, "f161": 268308, "f50": 65, "f168": 593, "f171": 775,
            "f162": -5255, "f163": -1997, "f164": -2305, "f167": 262,
            "f116": 9827560000.0, "f117": 9827560000.0, "f84": 772000000, "f85": 772000000
        });
        let second = serde_json::json!({
            "f51": 1491, "f52": 1220, "f71": 1288, "f174": 2448, "f175": 981,
            "f191": 760, "f192": 428, "f602": 100, "f260": 540, "f261": 687420,
            "f19": 1272, "f20": 534, "f17": 1271, "f18": 583, "f15": 1270, "f16": 383,
            "f13": 1269, "f14": 738, "f11": 1268, "f12": 792,
            "f39": 1273, "f40": 96, "f37": 1274, "f38": 850, "f35": 1275, "f36": 677,
            "f33": 1276, "f34": 557, "f31": 1277, "f32": 422
        });
        let mut fields: HashMap<String, Value> = HashMap::new();
        for part in [first, second] {
            fields.extend(serde_json::from_value::<HashMap<String, Value>>(part).unwrap());
        }
        let quote = parse_eastmoney_quote("1.603712", fields).unwrap();
        let close = |actual: Option<f64>, expected: f64| {
            assert!((actual.unwrap() - expected).abs() < 1e-9);
        };

        assert_eq!(quote.name, "七一二");
        assert_eq!(quote.code, "603712");
        assert_eq!(quote.volume_unit.as_deref(), Some("手"));
        close(quote.price, 12.73);
        close(quote.high, 13.63);
        close(quote.low, 12.58);
        close(quote.open, 13.59);
        close(quote.prev_close, 13.55);
        close(quote.change, -0.82);
        close(quote.change_pct, -6.05);
        close(quote.volume, 457_655.0);
        close(quote.amount, 589_664_690.0);
        close(quote.avg_price, 12.88);
        close(quote.turnover_rate, 5.93);
        close(quote.amplitude, 7.75);
        close(quote.volume_ratio, 0.65);
        close(quote.pe_dynamic, -52.55);
        close(quote.pe_static, -19.97);
        close(quote.pe_ttm, -23.05);
        close(quote.pb, 2.62);
        close(quote.total_market_cap, 9_827_560_000.0);
        close(quote.float_shares, 772_000_000.0);
        close(quote.limit_up, 14.91);
        close(quote.limit_down, 12.2);
        close(quote.outer_volume, 189_347.0);
        close(quote.inner_volume, 268_308.0);
        close(quote.week52_high, 24.48);
        close(quote.week52_low, 9.81);
        close(quote.lot_size, 100.0);
        close(quote.after_hours_volume, 540.0);
        close(quote.after_hours_amount, 687_420.0);
        close(quote.commission_ratio, 7.6);
        close(quote.commission_diff, 428.0);
        assert_eq!(quote.bids.len(), 5);
        assert_eq!(quote.asks.len(), 5);
        close(quote.bids[0].price, 12.72);
        close(quote.bids[0].volume, 534.0);
        close(quote.bids[4].price, 12.68);
        close(quote.bids[4].volume, 792.0);
        close(quote.asks[0].price, 12.73);
        close(quote.asks[0].volume, 96.0);
        close(quote.asks[4].price, 12.77);
        close(quote.asks[4].volume, 422.0);
    }

    #[test]
    fn parses_eastmoney_quote_time_by_market() {
        let mut fields = HashMap::new();
        fields.insert(
            "f124".to_string(),
            Value::from(
                NaiveDate::from_ymd_opt(2026, 12, 31)
                    .unwrap()
                    .and_hms_opt(5, 50, 53)
                    .unwrap()
                    .and_utc()
                    .timestamp() as f64,
            ),
        );
        assert_eq!(
            quote_time("1.600000", &fields).as_deref(),
            Some("20261231135053")
        );
        assert_eq!(
            quote_time("116.00700", &fields).as_deref(),
            Some("20261231135053")
        );
        assert_eq!(
            quote_time("105.AAPL", &fields).as_deref(),
            Some("20261231005053")
        );

        let us_fields = HashMap::from([(
            "f124".to_string(),
            Value::from(
                NaiveDate::from_ymd_opt(2026, 1, 15)
                    .unwrap()
                    .and_hms_opt(21, 0, 0)
                    .unwrap()
                    .and_utc()
                    .timestamp() as f64,
            ),
        )]);
        assert_eq!(
            quote_time("106.BABA", &us_fields).as_deref(),
            Some("20260115160000")
        );
    }

    #[test]
    fn computes_beta_from_aligned_daily_returns() {
        let point = |date: &str, close: f64| HistoryPoint {
            date: date.to_string(),
            close,
            high: close,
            low: close,
        };
        let stock = vec![point("2026-12-26", 100.0), point("2026-12-29", 110.0), point("2026-12-30", 99.0)];
        let index = vec![point("2026-12-26", 100.0), point("2026-12-29", 105.0), point("2026-12-30", 99.75)];
        let beta = compute_beta(&stock, &index).unwrap();
        assert!((beta - 2.0).abs() < 1e-12);
    }
}
