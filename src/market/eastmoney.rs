use std::collections::HashMap;

use serde::Deserialize;
use serde_json::Value;

use crate::market::bars::{align_bar_times, clean_bars};
use crate::market::time::parse_time_ms;
use crate::market::util::{fetch_url, field_f64, field_string};
use crate::model::{KlineBar, KlineData, MarketData, Period, Quote, SymbolInfo};

pub(crate) async fn fetch_eastmoney_market_data(
    http: &reqwest::Client,
    symbol: &SymbolInfo,
    period: Period,
    limit: usize,
    adjust: u8,
    with_quote: bool,
) -> Result<MarketData, String> {
    let mut last_error = String::new();

    for secid in &symbol.eastmoney_secids {
        let (kline_result, quote_result) = tokio::join!(
            fetch_eastmoney_kline(http, secid, period, limit, adjust),
            fetch_eastmoney_quote(http, secid),
        );
        match kline_result {
            Ok(mut kline) => {
                let quote = if with_quote { quote_result.ok() } else { None };
                align_bar_times(&mut kline.bars, symbol.market, period, quote.as_ref());
                return Ok(MarketData {
                    name: kline.name,
                    bars: kline.bars,
                    quote,
                    source: "eastmoney",
                    verification: None,
                });
            }
            Err(error) => last_error = error,
        }
    }

    Err(last_error)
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
    let query = format!("secid={secid}&fields=f43,f44,f45,f46,f47,f48,f57,f58,f59,f60,f169,f170");
    let url = format!("https://push2.eastmoney.com/api/qt/stock/get?{query}");
    let bytes = fetch_url(http, &url).await?;
    let text = decode_eastmoney_text(&bytes);

    let response: EmQuoteResponse =
        serde_json::from_str(&text).map_err(|error| format!("解析实时报价失败: {error}"))?;
    let data = response
        .data
        .ok_or_else(|| "实时报价暂不可用".to_string())?;
    let fields = data.fields;

    let decimal = field_f64(&fields, "f59").unwrap_or(2.0).clamp(0.0, 6.0) as i32;
    let scale = 10f64.powi(decimal);
    let price = field_f64(&fields, "f43").map(|value| value / scale);

    if price.is_none() {
        return Err("实时报价暂不可用".to_string());
    }

    let fallback_code = secid
        .split_once('.')
        .map(|(_, code)| code.to_string())
        .unwrap_or_else(|| secid.to_string());

    Ok(Quote {
        name: field_string(&fields, "f58").unwrap_or_default(),
        code: field_string(&fields, "f57").unwrap_or(fallback_code),
        price,
        high: field_f64(&fields, "f44").map(|value| value / scale),
        low: field_f64(&fields, "f45").map(|value| value / scale),
        open: field_f64(&fields, "f46").map(|value| value / scale),
        prev_close: field_f64(&fields, "f60").map(|value| value / scale),
        change: field_f64(&fields, "f169").map(|value| value / scale),
        change_pct: field_f64(&fields, "f170").map(|value| value / 100.0),
        volume: field_f64(&fields, "f47"),
        amount: field_f64(&fields, "f48"),
        time: None,
        delayed: false,
    })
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
}
