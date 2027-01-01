use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use chrono::{Duration as ChronoDuration, NaiveDate, Utc};
use serde_json::Value;

use crate::market::bars::{align_bar_times, clean_bars, parse_tencent_quote};
use crate::market::eastmoney::{HistoryPoint, HistoryStats};
use crate::market::time::parse_tencent_time;
use crate::market::util::{fetch_url, value_as_f64};
use crate::model::{KlineBar, Market, MarketData, Period, Quote, QuoteLevel, SymbolInfo};

const TENCENT_HISTORY_TTL: Duration = Duration::from_secs(30 * 60);

type TencentHistoryCache = Mutex<HashMap<String, (Instant, HistoryStats)>>;

static TENCENT_HISTORY_CACHE: LazyLock<TencentHistoryCache> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) async fn fetch_tencent_market_data(
    http: &reqwest::Client,
    symbol: &SymbolInfo,
    period: Period,
    limit: usize,
    adjust: u8,
    with_quote: bool,
) -> Result<MarketData, String> {
    if matches!(symbol.market, Market::HongKong | Market::Us) && period.is_intraday() {
        if symbol.market == Market::HongKong && period == Period::Min1 {
            return fetch_tencent_hk_minute(http, symbol, limit, with_quote).await;
        }
        return Err("腾讯接口暂不支持港股/美股分钟K线".to_string());
    }
    if symbol.tencent_symbols.is_empty() {
        return Err("腾讯行情缺少股票代码".to_string());
    }

    let mut data = if symbol.tencent_symbols.len() == 1 {
        fetch_tencent(
            http,
            &symbol.tencent_symbols[0],
            symbol.market,
            period,
            limit,
            adjust,
        )
        .await?
    } else {
        let count = symbol.tencent_symbols.len();
        let mut errors = vec![String::new(); count];
        let mut set = tokio::task::JoinSet::new();
        for (index, candidate) in symbol.tencent_symbols.iter().cloned().enumerate() {
            let http = http.clone();
            let market = symbol.market;
            set.spawn(async move {
                (
                    index,
                    fetch_tencent(&http, &candidate, market, period, limit, adjust).await,
                )
            });
        }
        let mut found = None;
        while let Some(joined) = set.join_next().await {
            match joined {
                Ok((_, Ok(data))) => {
                    set.abort_all();
                    found = Some(data);
                    break;
                }
                Ok((index, Err(error))) => errors[index] = error,
                Err(error) => errors.push(format!("查询任务失败: {error}")),
            }
        }
        match found {
            Some(data) => data,
            None => {
                return Err(errors
                    .into_iter()
                    .rev()
                    .find(|error| !error.is_empty())
                    .unwrap_or_else(|| "未获取到有效行情数据".to_string()));
            }
        }
    };
    if !with_quote {
        data.quote = None;
    }
    align_bar_times(&mut data.bars, symbol.market, period, data.quote.as_ref());
    Ok(data)
}

async fn fetch_tencent_hk_minute(
    http: &reqwest::Client,
    symbol: &crate::model::SymbolInfo,
    limit: usize,
    with_quote: bool,
) -> Result<MarketData, String> {
    let code = symbol
        .tencent_symbols
        .first()
        .ok_or_else(|| "腾讯行情缺少股票代码".to_string())?;
    let url = format!("https://web.ifzq.gtimg.cn/appstock/app/minute/query?code={code}");
    let bytes = fetch_url(http, &url).await?;
    let text = std::str::from_utf8(&bytes).map_err(|error| format!("解析腾讯分时失败: {error}"))?;
    let value: Value =
        serde_json::from_str(text).map_err(|error| format!("解析腾讯分时失败: {error}"))?;
    let code_num = value.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code_num != 0 {
        let message = value.get("msg").and_then(Value::as_str).unwrap_or("未知错误");
        return Err(format!("腾讯分时接口提示: {message}"));
    }
    let node = value
        .get("data")
        .and_then(Value::as_object)
        .and_then(|data| data.get(code))
        .and_then(Value::as_object)
        .ok_or_else(|| "腾讯分时接口未返回该代码数据".to_string())?;
    let payload = node
        .get("data")
        .and_then(Value::as_object)
        .ok_or_else(|| "腾讯分时接口未返回分时数据".to_string())?;
    let date = payload.get("date").and_then(Value::as_str).unwrap_or("");
    let rows = payload
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| "腾讯分时接口未返回分时序列".to_string())?;
    let bars = parse_minute_bars(date, rows, limit);
    if bars.is_empty() {
        return Err("该代码暂无有效分时数据".to_string());
    }
    let quote = parse_tencent_quote(node, code, Market::HongKong);
    let name = quote
        .as_ref()
        .map(|quote| quote.name.clone())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "未知名称".to_string());
    Ok(MarketData {
        name,
        bars,
        quote: if with_quote { quote } else { None },
        source: "tencent",
        verification: None,
    })
}

fn parse_minute_bars(date: &str, rows: &[Value], limit: usize) -> Vec<KlineBar> {
    if date.is_empty() {
        return Vec::new();
    }
    let mut bars = Vec::new();
    let mut previous_volume = 0.0;
    let mut previous_amount = 0.0;
    for row in rows {
        let Some(line) = row.as_str() else {
            continue;
        };
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 4 {
            continue;
        }
        let (Ok(price), Ok(cumulative_volume), Ok(cumulative_amount)) = (
            parts[1].parse::<f64>(),
            parts[2].parse::<f64>(),
            parts[3].parse::<f64>(),
        ) else {
            continue;
        };
        let volume = (cumulative_volume - previous_volume).max(0.0);
        let amount = (cumulative_amount - previous_amount).max(0.0);
        previous_volume = cumulative_volume;
        previous_amount = cumulative_amount;
        let Some((time_ms, label)) = parse_tencent_time(&format!("{date}{}", parts[0])) else {
            continue;
        };
        bars.push(KlineBar {
            time_ms,
            label,
            open: price,
            high: price,
            low: price,
            close: price,
            volume,
            amount,
        });
    }
    clean_bars(bars, limit)
}

async fn fetch_tencent(
    http: &reqwest::Client,
    symbol: &str,
    market: Market,
    period: Period,
    limit: usize,
    adjust: u8,
) -> Result<MarketData, String> {
    let (url, key) = if period.is_intraday() {
        if !matches!(market, Market::AShare) {
            return Err("腾讯接口暂不支持港股/美股分钟K线".to_string());
        }
        let minutes = period.klt();
        (
            format!(
                "https://ifzq.gtimg.cn/appstock/app/kline/mkline?param={symbol},m{minutes},,{limit}"
            ),
            format!("m{minutes}"),
        )
    } else {
        let period_key = match period {
            Period::Day => "day",
            Period::Week => "week",
            Period::Month => "month",
            _ => unreachable!(),
        };
        let fq = if market == Market::AShare {
            match adjust {
                1 => "qfq",
                2 => "hfq",
                _ => "",
            }
        } else {
            ""
        };
        let key = if market == Market::AShare {
            match adjust {
                1 => format!("qfq{period_key}"),
                2 => format!("hfq{period_key}"),
                _ => period_key.to_string(),
            }
        } else {
            period_key.to_string()
        };
        (
            format!(
                "https://ifzq.gtimg.cn/appstock/app/fqkline/get?param={symbol},{period_key},,,{limit},{fq}"
            ),
            key,
        )
    };

    let bytes = fetch_url(http, &url).await?;
    let text = std::str::from_utf8(&bytes).map_err(|error| format!("解析腾讯行情失败: {error}"))?;
    let value: Value =
        serde_json::from_str(text).map_err(|error| format!("解析腾讯行情失败: {error}"))?;

    let code = value.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code != 0 {
        let message = value
            .get("msg")
            .and_then(Value::as_str)
            .unwrap_or("未知错误");
        return Err(format!("腾讯行情接口提示: {message}"));
    }

    let data = value
        .get("data")
        .and_then(Value::as_object)
        .ok_or_else(|| "腾讯行情接口未返回数据".to_string())?;
    let node = data
        .get(symbol)
        .or_else(|| data.values().next())
        .and_then(Value::as_object)
        .ok_or_else(|| "腾讯行情接口未返回该代码的数据".to_string())?;

    let array = node
        .get(&key)
        .and_then(Value::as_array)
        .filter(|items| !items.is_empty())
        .or_else(|| {
            node.iter().find_map(|(name, value)| {
                if matches!(
                    name.as_str(),
                    "qt" | "mx_price" | "prec" | "version" | "pandata" | "vcm"
                ) {
                    return None;
                }
                value.as_array().filter(|items| !items.is_empty())
            })
        })
        .ok_or_else(|| "该代码暂无历史K线数据".to_string())?;

    let bars = clean_bars(parse_tencent_bars(array), limit);
    if bars.is_empty() {
        return Err("该代码暂无有效历史K线数据".to_string());
    }

    let quote = parse_tencent_quote(node, symbol, market);
    let name = quote
        .as_ref()
        .map(|quote| quote.name.clone())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "未知名称".to_string());

    Ok(MarketData {
        name,
        bars,
        quote,
            source: "tencent",
            verification: None,
    })
}

pub(crate) async fn fetch_tencent_levels(
    http: &reqwest::Client,
    tencent_symbol: &str,
) -> Option<(Vec<QuoteLevel>, Vec<QuoteLevel>)> {
    let url = format!("https://qt.gtimg.cn/q={tencent_symbol}");
    let bytes = fetch_url(http, &url).await.ok()?;
    let (text, _, _) = encoding_rs::GB18030.decode(&bytes);
    parse_tencent_levels(&text)
}

pub(crate) async fn fetch_tencent_direct_quote(
    http: &reqwest::Client,
    tencent_symbol: &str,
    market: Market,
) -> Option<Quote> {
    let url = format!("https://qt.gtimg.cn/q={tencent_symbol}");
    let bytes = fetch_url(http, &url).await.ok()?;
    let (text, _, _) = encoding_rs::GB18030.decode(&bytes);
    let line = text.lines().find(|line| line.contains("=\""))?;
    let payload = line.split_once("=\"")?.1.trim_end_matches(|c: char| {
        c == ';' || c == '"' || c.is_whitespace()
    });
    let array: Vec<Value> = payload
        .split('~')
        .map(|value| Value::String(value.to_string()))
        .collect();
    if array.len() < 35 {
        return None;
    }
    let mut qt = serde_json::Map::new();
    qt.insert(tencent_symbol.to_string(), Value::Array(array));
    let mut node = serde_json::Map::new();
    node.insert("qt".to_string(), Value::Object(qt));
    parse_tencent_quote(&node, tencent_symbol, market)
}

pub(crate) async fn fetch_tencent_history_stats(
    http: &reqwest::Client,
    tencent_symbol: &str,
) -> Option<HistoryStats> {
    if let Some(stats) = cached_tencent_history(tencent_symbol) {
        return Some(stats);
    }
    let today = Utc::now()
        .with_timezone(&chrono_tz::Asia::Shanghai)
        .date_naive();
    let mut end = today;
    let mut points = Vec::new();
    for _ in 0..12 {
        let url = format!(
            "https://web.ifzq.gtimg.cn/appstock/app/fqkline/get?param={tencent_symbol},day,1990-01-01,{},640,qfq",
            end.format("%Y-%m-%d")
        );
        let bytes = match fetch_url(http, &url).await {
            Ok(bytes) => bytes,
            Err(_) if points.is_empty() => return None,
            Err(_) => break,
        };
        let text = std::str::from_utf8(&bytes).ok()?;
        let value: Value = serde_json::from_str(text).ok()?;
        let node = value.get("data")?.get(tencent_symbol)?;
        let array = node
            .get("qfqday")
            .or_else(|| node.get("day"))
            .and_then(Value::as_array)?;
        if array.is_empty() {
            break;
        }
        let mut earliest: Option<NaiveDate> = None;
        for item in array {
            let Some(parts) = item.as_array() else {
                continue;
            };
            if parts.len() < 6 {
                continue;
            }
            let Some(date) = parts[0].as_str() else {
                continue;
            };
            let (Some(close), Some(high), Some(low)) = (
                value_as_f64(&parts[2]),
                value_as_f64(&parts[3]),
                value_as_f64(&parts[4]),
            ) else {
                continue;
            };
            let Ok(parsed_date) = NaiveDate::parse_from_str(date, "%Y-%m-%d") else {
                continue;
            };
            earliest = Some(match earliest {
                Some(current) if current <= parsed_date => current,
                _ => parsed_date,
            });
            points.push(HistoryPoint {
                date: date.to_string(),
                close,
                high,
                low,
            });
        }
        if array.len() < 640 {
            break;
        }
        let Some(earliest) = earliest else {
            break;
        };
        let next_end = earliest - ChronoDuration::days(1);
        if next_end >= end {
            break;
        }
        end = next_end;
    }
    if points.is_empty() {
        return None;
    }
    points.sort_by(|left, right| left.date.cmp(&right.date));
    points.dedup_by(|left, right| left.date == right.date);

    let index_url = format!(
        "https://web.ifzq.gtimg.cn/appstock/app/fqkline/get?param=sh000300,day,1990-01-01,{},640,",
        today.format("%Y-%m-%d")
    );
    let mut index_points = Vec::new();
    if let Ok(bytes) = fetch_url(http, &index_url).await {
        if let Ok(text) = std::str::from_utf8(&bytes) {
            if let Ok(value) = serde_json::from_str::<Value>(text) {
                if let Some(array) = value
                    .get("data")
                    .and_then(|data| data.get("sh000300"))
                    .and_then(|node| node.get("day"))
                    .and_then(Value::as_array)
                {
                    for item in array {
                        let Some(parts) = item.as_array() else {
                            continue;
                        };
                        if parts.len() < 5 {
                            continue;
                        }
                        let (Some(date), Some(close), Some(high), Some(low)) = (
                            parts[0].as_str(),
                            value_as_f64(&parts[2]),
                            value_as_f64(&parts[3]),
                            value_as_f64(&parts[4]),
                        ) else {
                            continue;
                        };
                        index_points.push(HistoryPoint {
                            date: date.to_string(),
                            close,
                            high,
                            low,
                        });
                    }
                }
            }
        }
    }
    let stats = HistoryStats::from_points(&points, &index_points);
    if let Ok(mut cache) = TENCENT_HISTORY_CACHE.lock() {
        cache.insert(tencent_symbol.to_string(), (Instant::now(), stats));
    }
    Some(stats)
}

fn cached_tencent_history(tencent_symbol: &str) -> Option<HistoryStats> {
    let cache = TENCENT_HISTORY_CACHE.lock().ok()?;
    let (stored_at, stats) = cache.get(tencent_symbol)?;
    (stored_at.elapsed() < TENCENT_HISTORY_TTL).then_some(*stats)
}

fn parse_tencent_levels(text: &str) -> Option<(Vec<QuoteLevel>, Vec<QuoteLevel>)> {
    let line = text.lines().find(|line| line.contains("=\""))?;
    let payload = line.split_once("=\"")?.1.trim_end_matches(|c: char| {
        c == ';' || c == '"' || c.is_whitespace()
    });
    let parts: Vec<&str> = payload.split('~').collect();
    if parts.len() < 29 {
        return None;
    }
    let levels = |start: usize| -> Vec<QuoteLevel> {
        (0..5)
            .filter_map(|offset| {
                let price = parts
                    .get(start + offset * 2)
                    .and_then(|value| value.trim().parse::<f64>().ok())
                    .filter(|value| *value > 0.0);
                let volume = parts
                    .get(start + offset * 2 + 1)
                    .and_then(|value| value.trim().parse::<f64>().ok());
                if price.is_none() && volume.is_none() {
                    None
                } else {
                    Some(QuoteLevel { price, volume })
                }
            })
            .collect()
    };
    let bids = levels(9);
    let asks = levels(19);
    if bids.is_empty() && asks.is_empty() {
        None
    } else {
        Some((bids, asks))
    }
}

fn parse_tencent_bars(array: &[Value]) -> Vec<KlineBar> {
    let mut bars = Vec::with_capacity(array.len());

    for item in array {
        let Some(parts) = item.as_array() else {
            continue;
        };
        if parts.len() < 6 {
            continue;
        }
        let Some(raw_time) = parts[0].as_str() else {
            continue;
        };
        let Some((time_ms, label)) = parse_tencent_time(raw_time) else {
            continue;
        };
        let (Some(open), Some(close), Some(high), Some(low), Some(volume)) = (
            value_as_f64(&parts[1]),
            value_as_f64(&parts[2]),
            value_as_f64(&parts[3]),
            value_as_f64(&parts[4]),
            value_as_f64(&parts[5]),
        ) else {
            continue;
        };

        bars.push(KlineBar {
            time_ms,
            label,
            open,
            high,
            low,
            close,
            volume,
            amount: 0.0,
        });
    }

    bars
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_hk_minute_rows() {
        let rows = vec![
            json!("0930 350.000 315488 110429859.12"),
            json!("0931 352.200 837462 293531591.52"),
            json!("bad row"),
        ];
        let bars = parse_minute_bars("20261231", &rows, 10);
        assert_eq!(bars.len(), 2);
        assert_eq!(bars[0].label, "2026-12-31 09:30");
        assert_eq!(bars[0].close, 350.0);
        assert_eq!(bars[0].volume, 315_488.0);
        assert!((bars[0].amount - 110_429_859.12).abs() < 1e-6);
        assert_eq!(bars[1].label, "2026-12-31 09:31");
        assert_eq!(bars[1].close, 352.2);
        assert_eq!(bars[1].volume, 837_462.0 - 315_488.0);
        assert!((bars[1].amount - (293_531_591.52 - 110_429_859.12)).abs() < 1e-6);
        assert!(parse_minute_bars("", &rows, 10).is_empty());
    }

    #[test]
    fn parses_tencent_bars_and_quote() {
        let value = json!({
            "code": 0,
            "data": {
                "sh600000": {
                    "qfqday": [
                        ["2026-11-24", "10.62", "10.69", "10.75", "10.45", "724504.000"],
                        ["2026-11-25", "10.74", "10.67", "10.79", "10.52", "717581"]
                    ],
                    "qt": {
                        "market": ["2026-11-25 17:30:22|SH_close_交易中"],
                        "sh600000": [
                            "1", "浦发银行", "600000", "10.67", "10.69", "10.74", "717581",
                            "428940", "288641", "10.67", "901", "10.66", "554", "10.65",
                            "221", "10.64", "1912", "10.63", "1874", "10.68", "646",
                            "10.69", "5212", "10.70", "540", "10.71", "763", "10.72",
                            "558", "", "20261125161450", "-0.02", "-0.19", "10.79",
                            "10.52", "10.67/717581/761740930", "717581", "76174", "0.22",
                            "6.86"
                        ]
                    }
                }
            }
        });

        let data = value.get("data").unwrap().as_object().unwrap();
        let node = data.get("sh600000").unwrap().as_object().unwrap();
        let array = node.get("qfqday").unwrap().as_array().unwrap();
        let bars = clean_bars(parse_tencent_bars(array), 10);

        assert_eq!(bars.len(), 2);
        assert_eq!(bars[1].label, "2026-11-25");
        assert_eq!(bars[1].open, 10.74);
        assert_eq!(bars[1].close, 10.67);
        assert_eq!(bars[1].high, 10.79);
        assert_eq!(bars[1].low, 10.52);
        assert_eq!(bars[1].volume, 717581.0);

        let quote = parse_tencent_quote(node, "sh600000", Market::AShare).unwrap();
        assert_eq!(quote.name, "浦发银行");
        assert_eq!(quote.code, "600000");
        assert_eq!(quote.price, Some(10.67));
        assert_eq!(quote.change_pct, Some(-0.19));
        assert_eq!(quote.amount, Some(761_740_000.0));
        assert_eq!(quote.time.as_deref(), Some("20261125161450"));
        assert!(!quote.delayed);
    }

    #[test]
    fn marks_delayed_tencent_quotes() {
        let value = json!({
            "qt": {
                "usAAPL.OQ": ["delay", "苹果", "AAPL.OQ", "354.07"]
            }
        });
        let node = value.as_object().unwrap();
        let quote = parse_tencent_quote(node, "usAAPL.OQ", Market::Us).unwrap();
        assert!(quote.delayed);
        assert_eq!(quote.price, Some(354.07));
    }

    #[test]
    fn parses_direct_tencent_order_book() {
        let mut fields = vec![String::new(); 29];
        fields[0] = "1".to_string();
        fields[1] = "七一二".to_string();
        fields[3] = "12.73".to_string();
        fields[9] = "12.72".to_string();
        fields[10] = "534".to_string();
        fields[19] = "12.73".to_string();
        fields[20] = "96".to_string();
        let text = format!("v_sh603712=\"{}\";", fields.join("~"));
        let (bids, asks) = parse_tencent_levels(&text).unwrap();
        assert_eq!(bids.len(), 1);
        assert_eq!(asks.len(), 1);
        assert_eq!(bids[0].price, Some(12.72));
        assert_eq!(bids[0].volume, Some(534.0));
        assert_eq!(asks[0].price, Some(12.73));
        assert_eq!(asks[0].volume, Some(96.0));
    }

    #[test]
    fn parses_tencent_detail_metrics() {
        let mut fields = vec![String::new(); 80];
        let values = [
            (0, "1"), (1, "浦发银行"), (2, "600000"), (3, "10.67"), (4, "10.69"),
            (5, "10.74"), (6, "717581"), (7, "428940"), (8, "288641"),
            (9, "10.67"), (10, "901"), (11, "10.66"), (12, "554"), (13, "10.65"),
            (14, "221"), (15, "10.64"), (16, "1912"), (17, "10.63"), (18, "1874"),
            (19, "10.68"), (20, "646"), (21, "10.69"), (22, "5212"), (23, "10.70"),
            (24, "540"), (25, "10.71"), (26, "763"), (27, "10.72"), (28, "558"),
            (30, "20261125161450"), (31, "-0.02"), (32, "-0.19"), (33, "10.79"),
            (34, "10.52"), (37, "76174"), (38, "0.22"), (39, "6.86"), (43, "1.58"),
            (44, "2965.8"), (45, "2965.8"), (46, "0.62"), (47, "11.76"), (48, "9.62"),
            (49, "1.05"), (50, "123"), (51, "10.66"), (52, "6.50"), (53, "7.10"),
            (58, "10.50"), (59, "123"), (67, "12.00"), (68, "8.00"),
            (72, "2780000000"), (73, "2780000000"), (74, "5.50"),
        ];
        for (index, value) in values {
            fields[index] = value.to_string();
        }
        let array: Vec<Value> = fields.into_iter().map(Value::String).collect();
        let value = json!({
            "qt": {
                "sh600000": array
            }
        });
        let node = value.as_object().unwrap();
        let quote = parse_tencent_quote(node, "sh600000", Market::AShare).unwrap();
        let close = |actual: Option<f64>, expected: f64| {
            assert!((actual.unwrap() - expected).abs() < 1e-9);
        };
        assert_eq!(quote.volume_unit.as_deref(), Some("手"));
        close(quote.volume, 717_581.0);
        close(quote.avg_price, 10.66);
        close(quote.turnover_rate, 0.22);
        close(quote.amplitude, 1.58);
        close(quote.volume_ratio, 1.05);
        close(quote.pe_dynamic, 6.5);
        close(quote.pe_static, 7.1);
        close(quote.pe_ttm, 6.86);
        close(quote.pb, 0.62);
        close(quote.total_market_cap, 296_580_000_000.0);
        close(quote.float_market_cap, 296_580_000_000.0);
        close(quote.total_shares, 2_780_000_000.0);
        close(quote.float_shares, 2_780_000_000.0);
        close(quote.limit_up, 11.76);
        close(quote.limit_down, 9.62);
        close(quote.outer_volume, 428_940.0);
        close(quote.inner_volume, 288_641.0);
        close(quote.week52_high, 12.0);
        close(quote.week52_low, 8.0);
        close(quote.after_hours_volume, 123.0);
        close(quote.after_hours_amount, 105_000.0);
        close(quote.commission_ratio, 5.5);
        close(quote.commission_diff, 123.0);
        assert_eq!(quote.bids.len(), 5);
        assert_eq!(quote.asks.len(), 5);
        close(quote.bids[0].price, 10.67);
        close(quote.bids[0].volume, 901.0);
        close(quote.asks[0].price, 10.68);
        close(quote.asks[0].volume, 646.0);
    }
}
