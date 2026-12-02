use chrono::{Duration as ChronoDuration, Utc};
use serde_json::Value;

use super::futu_parse::{format_futu_time, futu_autype, futu_ktype, parse_futu_bars};
use super::{futu_base_url, futu_token};
use crate::market::bars::{align_bar_times, clean_bars};
use crate::market::util::value_as_f64;
use crate::model::{KlineBar, KlineData, MarketData, Period, Quote, SymbolInfo};

pub(crate) async fn fetch_futu_market_data(
    http: &reqwest::Client,
    symbol: &SymbolInfo,
    period: Period,
    limit: usize,
    adjust: u8,
) -> Result<MarketData, String> {
    let token = futu_token().ok_or_else(|| {
        "未配置 FUTU_ACCESS_TOKEN 或 FUTU_TOKEN（富途 OAuth access_token）".to_string()
    })?;
    let base = futu_base_url();
    let mut last_error = String::new();

    for code in &symbol.futu_symbols {
        let (kline_result, quote_result) = tokio::join!(
            fetch_futu_kline(
                http,
                &base,
                &token,
                code,
                symbol.market,
                period,
                limit,
                adjust
            ),
            fetch_futu_quote(http, &base, &token, code, symbol.market),
        );
        match kline_result {
            Ok(mut kline) => {
                let quote = quote_result.ok();
                align_bar_times(&mut kline.bars, symbol.market, period, quote.as_ref());
                let name = quote
                    .as_ref()
                    .map(|quote| quote.name.clone())
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or(kline.name);
                return Ok(MarketData {
                    name,
                    bars: kline.bars,
                    quote,
                    source: "futu",
                });
            }
            Err(error) => last_error = error,
        }
    }

    Err(if last_error.is_empty() {
        "富途未返回该代码的数据".to_string()
    } else {
        last_error
    })
}

struct FutuKlinePage {
    bars: Vec<KlineBar>,
    next_time: i64,
    next_page_token: Option<String>,
    has_more: bool,
    name: String,
}

#[allow(clippy::too_many_arguments)]
async fn fetch_futu_kline(
    http: &reqwest::Client,
    base: &str,
    token: &str,
    code: &str,
    market: crate::model::Market,
    period: Period,
    limit: usize,
    adjust: u8,
) -> Result<KlineData, String> {
    let page_size = if limit > 370 { 370 } else { limit.max(1) };
    let end = (Utc::now() + ChronoDuration::days(2))
        .format("%Y-%m-%d")
        .to_string();
    let mut all_bars = Vec::new();
    let mut next_time = 0i64;
    let mut next_page_token: Option<String> = None;
    let mut first = true;
    let mut name = String::new();

    for _ in 0..8 {
        if all_bars.len() >= limit {
            break;
        }
        let num = if next_page_token.is_some() || limit > 370 {
            page_size
        } else {
            (limit - all_bars.len()).min(page_size)
        };
        let page = fetch_futu_kline_page(
            http,
            base,
            token,
            code,
            market,
            period,
            num,
            adjust,
            first,
            &end,
            next_time,
            next_page_token.as_deref(),
        )
        .await?;

        if name.trim().is_empty() {
            name = page.name.clone();
        }
        if page.bars.is_empty() {
            break;
        }
        all_bars.extend(page.bars);
        if !page.has_more {
            break;
        }
        next_page_token = page.next_page_token;
        next_time = page.next_time;
        first = false;
        if next_page_token.is_none() && next_time <= 0 {
            break;
        }
    }

    let bars = clean_bars(all_bars, limit);
    if bars.is_empty() {
        return Err("富途未返回有效的K线数据".to_string());
    }
    Ok(KlineData {
        name: if name.trim().is_empty() {
            "未知名称".to_string()
        } else {
            name
        },
        bars,
    })
}

#[allow(clippy::too_many_arguments)]
async fn fetch_futu_kline_page(
    http: &reqwest::Client,
    base: &str,
    token: &str,
    code: &str,
    market: crate::model::Market,
    period: Period,
    num: usize,
    adjust: u8,
    first: bool,
    end: &str,
    next_time: i64,
    page_token: Option<&str>,
) -> Result<FutuKlinePage, String> {
    let mut url = format!(
        "{base}/api/v1.0/quote/{code}/history-kline?num={num}&ktype={}&autype={}&extended_time=0",
        futu_ktype(period),
        futu_autype(market, period, adjust),
    );
    if first {
        url.push_str(&format!("&end={end}"));
    } else if let Some(page_token_value) = page_token {
        url.push_str(&format!("&page_token={page_token_value}"));
    } else if next_time > 0 {
        url.push_str(&format!("&next_time={next_time}"));
    }

    let value = fetch_futu_json(http, &url, token, None).await?;
    let data = value
        .get("data")
        .and_then(Value::as_object)
        .ok_or_else(|| "富途接口未返回K线数据".to_string())?;
    let list = data
        .get("kline_list")
        .and_then(Value::as_array)
        .ok_or_else(|| "富途接口未返回K线列表".to_string())?;
    let bars = parse_futu_bars(list, market, period);
    let next_time = data.get("next_time").and_then(Value::as_i64).unwrap_or(0);
    let pagination = data.get("pagination");
    let has_more = pagination
        .and_then(|page| page.get("has_more"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let next_page_token = pagination
        .and_then(|page| page.get("next_page_token"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let name = list
        .iter()
        .find_map(|item| {
            let text = item
                .get("sc_name")
                .and_then(Value::as_str)
                .or_else(|| item.get("name").and_then(Value::as_str))
                .or_else(|| item.get("tc_name").and_then(Value::as_str))?;
            let text = text.trim();
            (!text.is_empty()).then(|| text.to_string())
        })
        .unwrap_or_default();

    Ok(FutuKlinePage {
        bars,
        next_time,
        next_page_token,
        has_more,
        name,
    })
}

async fn fetch_futu_quote(
    http: &reqwest::Client,
    base: &str,
    token: &str,
    code: &str,
    market: crate::model::Market,
) -> Result<Quote, String> {
    let url = format!("{base}/api/v1.0/quote/stock-quote");
    let body = serde_json::json!({ "code_list": [code] });
    let value = fetch_futu_json(http, &url, token, Some(&body)).await?;
    let quote = value
        .get("data")
        .and_then(|data| data.get("quote_list"))
        .and_then(Value::as_array)
        .and_then(|list| list.first())
        .ok_or_else(|| "富途接口未返回实时报价".to_string())?;

    let price = quote
        .get("last_price")
        .and_then(value_as_f64)
        .ok_or_else(|| "富途实时报价缺少最新价".to_string())?;
    let prev_close = quote.get("prev_close_price").and_then(value_as_f64);
    let change = prev_close.map(|prev| price - prev);
    let change_pct = prev_close
        .and_then(|prev| (prev.abs() > f64::EPSILON).then(|| (price - prev) / prev * 100.0));
    let time = quote
        .get("data_time")
        .and_then(Value::as_i64)
        .and_then(|ms| format_futu_time(ms, market, "%Y-%m-%d %H:%M:%S"));
    let name = quote
        .get("sc_name")
        .and_then(Value::as_str)
        .or_else(|| quote.get("name").and_then(Value::as_str))
        .or_else(|| quote.get("tc_name").and_then(Value::as_str))
        .unwrap_or("")
        .trim()
        .to_string();

    Ok(Quote {
        name: if name.is_empty() {
            "未知名称".to_string()
        } else {
            name
        },
        code: quote
            .get("code")
            .and_then(crate::market::util::value_as_string)
            .unwrap_or_else(|| code.to_string()),
        price: Some(price),
        high: quote.get("high_price").and_then(value_as_f64),
        low: quote.get("low_price").and_then(value_as_f64),
        open: quote.get("open_price").and_then(value_as_f64),
        prev_close,
        change,
        change_pct,
        volume: quote.get("volume").and_then(value_as_f64),
        amount: quote.get("turnover").and_then(value_as_f64),
        time,
        delayed: false,
    })
}

async fn fetch_futu_json(
    http: &reqwest::Client,
    url: &str,
    token: &str,
    body: Option<&Value>,
) -> Result<Value, String> {
    let builder = if let Some(body) = body {
        http.post(url).json(body)
    } else {
        http.get(url)
    };
    let response = builder
        .bearer_auth(token)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|error| format!("请求富途接口失败: {error}"))?;
    let status = response.status();
    let bytes = response
        .bytes()
        .await
        .map_err(|error| format!("读取富途响应失败: {error}"))?;
    let parsed = serde_json::from_slice::<Value>(&bytes);

    if !status.is_success() {
        let message = parsed
            .as_ref()
            .ok()
            .and_then(futu_error_message)
            .unwrap_or("无错误详情");
        return Err(format!("富途接口返回 HTTP {status}: {message}"));
    }

    let value = parsed.map_err(|error| format!("解析富途响应失败: {error}"))?;
    let ret_code = value.get("ret_code").and_then(Value::as_i64).unwrap_or(-1);
    if ret_code != 0 {
        let message = futu_error_message(&value).unwrap_or("未知错误");
        return Err(format!("富途接口提示: {message}（ret_code={ret_code}）"));
    }
    Ok(value)
}

fn futu_error_message(value: &Value) -> Option<&str> {
    value.get("ret_msg").and_then(Value::as_str).or_else(|| {
        value
            .get("error")
            .and_then(|error| error.get("message"))
            .and_then(Value::as_str)
    })
}
