use serde_json::Value;

use crate::market::bars::{align_bar_times, clean_bars, parse_tencent_quote};
use crate::market::time::parse_tencent_time;
use crate::market::util::{fetch_url, value_as_f64};
use crate::model::{KlineBar, Market, MarketData, Period, SymbolInfo};

pub(crate) async fn fetch_tencent_market_data(
    http: &reqwest::Client,
    symbol: &SymbolInfo,
    period: Period,
    limit: usize,
    adjust: u8,
    with_quote: bool,
) -> Result<MarketData, String> {
    let mut last_error = String::new();

    if matches!(symbol.market, Market::HongKong | Market::Us) && period.is_intraday() {
        last_error = "腾讯接口暂不支持港股/美股分钟K线".to_string();
    } else {
        for candidate in &symbol.tencent_symbols {
            match fetch_tencent(http, candidate, symbol.market, period, limit, adjust).await {
                Ok(mut data) => {
                    if !with_quote {
                        data.quote = None;
                    }
                    align_bar_times(&mut data.bars, symbol.market, period, data.quote.as_ref());
                    return Ok(data);
                }
                Err(error) => last_error = error,
            }
        }
    }

    Err(last_error)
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
}
