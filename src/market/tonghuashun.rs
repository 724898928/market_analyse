use chrono::NaiveDate;
use serde_json::Value;

use crate::market::bars::{align_bar_times, clean_bars};
use crate::market::time::parse_tencent_time;
use crate::market::util::{fetch_url, value_as_f64};
use crate::model::{KlineBar, Market, MarketData, Period, Quote, SymbolInfo};

pub(crate) async fn fetch_tonghuashun_market_data(
    http: &reqwest::Client,
    symbol: &SymbolInfo,
    period: Period,
    limit: usize,
    adjust: u8,
    with_quote: bool,
) -> Result<MarketData, String> {
    if symbol.market != Market::AShare {
        return Err("同花顺数据源暂不支持港股/美股".to_string());
    }
    let code = symbol
        .ths_symbols
        .first()
        .ok_or_else(|| "同花顺数据源缺少股票代码".to_string())?;
    let code = code.strip_prefix("hs_").unwrap_or(code);

    let period_code = match period {
        Period::Day => match adjust {
            0 => "00",
            2 => "02",
            _ => "01",
        },
        Period::Week => "11",
        Period::Month => "21",
        Period::Min60 => "60",
        _ => return Err("同花顺数据源不支持该分钟周期，请选用腾讯行情".to_string()),
    };
    let file = if period == Period::Min60 || limit <= 360 {
        "last360.js"
    } else {
        "all.js"
    };
    let url = format!("https://d.10jqka.com.cn/v6/line/hs_{code}/{period_code}/{file}");
    let kline_task = async {
        let bytes = fetch_url(http, &url).await?;
        let text =
            std::str::from_utf8(&bytes).map_err(|error| format!("解析同花顺行情失败: {error}"))?;
        let value = jsonp_value(text)?;
        let raw = value
            .get("data")
            .and_then(Value::as_str)
            .ok_or_else(|| "同花顺行情未返回K线数据".to_string())?;
        let bars = clean_bars(parse_bars(raw), limit);
        if bars.is_empty() {
            return Err("该代码暂无有效同花顺K线数据".to_string());
        }
        let name = value
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| !name.trim().is_empty())
            .unwrap_or("未知名称")
            .to_string();
        Ok::<(String, Vec<KlineBar>), String>((name, bars))
    };
    let quote_task = async {
        if with_quote {
            fetch_quote_node(http, code).await
        } else {
            None
        }
    };
    let (kline_result, quote_node) = tokio::join!(kline_task, quote_task);
    let (name, bars) = kline_result?;
    let quote = quote_node.and_then(|node| build_quote(&node, code, &bars));
    let mut data = MarketData {
        name,
        bars,
        quote,
        source: "ths",
        verification: None,
    };
    align_bar_times(&mut data.bars, symbol.market, period, data.quote.as_ref());
    Ok(data)
}

fn jsonp_value(text: &str) -> Result<Value, String> {
    let start = text.find('{').ok_or_else(|| "同花顺返回格式异常".to_string())?;
    let end = text.rfind('}').ok_or_else(|| "同花顺返回格式异常".to_string())?;
    if end <= start {
        return Err("同花顺返回格式异常".to_string());
    }
    serde_json::from_str(&text[start..=end]).map_err(|error| format!("解析同花顺行情失败: {error}"))
}

fn parse_ths_time(raw: &str) -> Option<(i64, String)> {
    if let Some(parsed) = parse_tencent_time(raw) {
        return Some(parsed);
    }
    let date = NaiveDate::parse_from_str(raw, "%Y%m%d").ok()?;
    Some((
        date.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis(),
        date.format("%Y-%m-%d").to_string(),
    ))
}

fn parse_bars(raw: &str) -> Vec<KlineBar> {
    let mut bars = Vec::new();
    for line in raw.split(';') {
        let parts: Vec<&str> = line.split(',').collect();
        if parts.len() < 7 {
            continue;
        }
        let Some((time_ms, label)) = parse_ths_time(parts[0]) else {
            continue;
        };
        let (Some(open), Some(high), Some(low), Some(close), Some(volume)) = (
            value_as_f64(&Value::from(parts[1])),
            value_as_f64(&Value::from(parts[2])),
            value_as_f64(&Value::from(parts[3])),
            value_as_f64(&Value::from(parts[4])),
            value_as_f64(&Value::from(parts[5])),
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
            amount: value_as_f64(&Value::from(parts[6])).unwrap_or(0.0),
        });
    }
    bars
}

fn quote_from_bar(code: &str, bars: &[KlineBar]) -> Option<Quote> {
    let last = bars.last()?;
    let prev_close = bars.iter().rev().nth(1).map(|bar| bar.close);
    let change = prev_close.map(|prev| last.close - prev);
    let change_pct = prev_close
        .filter(|prev| *prev > 0.0)
        .map(|prev| (last.close - prev) / prev * 100.0);
    let digits: String = last.label.chars().filter(|c| c.is_ascii_digit()).collect();
    let time = if digits.len() >= 12 {
        format!("{digits}00")
    } else {
        format!("{digits}150000")
    };

    Some(Quote {
        name: String::new(),
        code: code.to_string(),
        price: Some(last.close),
        high: Some(last.high),
        low: Some(last.low),
        open: Some(last.open),
        prev_close,
        change,
        change_pct,
        volume: Some(last.volume / 100.0),
        amount: Some(last.amount),
        time: Some(time),
        delayed: false,
        volume_unit: Some("手".to_string()),
        ..Quote::default()
    })
}

async fn fetch_quote_node(http: &reqwest::Client, code: &str) -> Option<Value> {
    let url = format!("https://d.10jqka.com.cn/v6/line/hs_{code}/01/today.js");
    let bytes = fetch_url(http, &url).await.ok()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    let value = jsonp_value(text).ok()?;
    value.get(format!("hs_{code}")).cloned()
}

fn build_quote(node: &Value, code: &str, bars: &[KlineBar]) -> Option<Quote> {
    let field = |key: &str| node.get(key).and_then(value_as_f64);
    let price = field("11")?;
    let open = field("7");
    let high = field("8");
    let low = field("9");
    let volume = field("13").map(|value| value / 100.0);

    let date = node.get("1").and_then(Value::as_str).unwrap_or("");
    let clock = node.get("dt").and_then(Value::as_str).unwrap_or("");
    let time = NaiveDate::parse_from_str(date, "%Y%m%d").ok().and_then(|day| {
        chrono::NaiveTime::parse_from_str(clock, "%H%M")
            .ok()
            .map(|value| format!("{}{}00", day.format("%Y%m%d"), value.format("%H%M")))
    });
    let bar_date: String = bars
        .last()
        .map(|bar| bar.label.chars().filter(|c| c.is_ascii_digit()).take(8).collect())
        .unwrap_or_default();
    if open.is_none()
        || high.is_none()
        || low.is_none()
        || volume.unwrap_or(0.0) <= 0.0
        || time.is_none()
        || date < bar_date.as_str()
    {
        return quote_from_bar(code, bars);
    }

    let prev_close = bars.iter().rev().nth(1).map(|bar| bar.close).or(field("66"));
    let change = prev_close.map(|prev| price - prev);
    let change_pct = prev_close
        .filter(|prev| *prev > 0.0)
        .map(|prev| (price - prev) / prev * 100.0);

    Some(Quote {
        name: String::new(),
        code: code.to_string(),
        price: Some(price),
        high,
        low,
        open,
        prev_close,
        change,
        change_pct,
        volume,
        amount: field("19"),
        time,
        delayed: false,
        volume_unit: Some("手".to_string()),
        ..Quote::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_jsonp_and_bars() {
        let text = "quotebridge_v6_line_hs_600000_01_last360({\"name\":\"浦发银行\",\"data\":\"20261201,10.12,10.26,10.03,10.26,73191548,744227660.00;20261202,10.17,10.38,10.10,10.26,72897662,749426330.00\"})";
        let value = jsonp_value(text).unwrap();
        let bars = clean_bars(parse_bars(value["data"].as_str().unwrap()), 10);
        assert_eq!(bars.len(), 2);
        assert_eq!(bars[1].label, "2026-12-02");
        assert_eq!(bars[1].open, 10.17);
        assert_eq!(bars[1].close, 10.26);
        assert_eq!(bars[1].volume, 72_897_662.0);
    }

    #[test]
    fn rejects_invalid_jsonp() {
        assert!(jsonp_value("no json here").is_err());
    }

    #[test]
    fn quote_time_matches_last_bar() {
        let bars = clean_bars(
            parse_bars(
                "20261201,10.12,10.26,10.03,10.26,73191548,744227660.00;\
                 20261202,10.17,10.38,10.10,10.26,72897662,749426330.00",
            ),
            10,
        );
        let quote = quote_from_bar("600000", &bars).unwrap();
        assert_eq!(quote.time.as_deref(), Some("20261202150000"));
        assert_eq!(quote.price, Some(10.26));
    }
}
