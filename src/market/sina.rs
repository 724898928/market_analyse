use serde_json::Value;

use crate::market::bars::{align_bar_times, clean_bars};
use crate::market::time::parse_time_ms;
use crate::market::util::{value_as_f64, value_as_string};
use crate::model::{KlineBar, Market, MarketData, Period, Quote, QuoteLevel, SymbolInfo};

pub(crate) fn supports(symbol: &SymbolInfo, period: Period) -> bool {
    if symbol.market != Market::AShare || period == Period::Min1 {
        return false;
    }
    symbol
        .tencent_symbols
        .first()
        .is_some_and(|code| code.starts_with("sh") || code.starts_with("sz"))
}

fn sina_symbol(symbol: &SymbolInfo) -> Result<&str, String> {
    if symbol.market != Market::AShare {
        return Err("新浪财经仅支持A股数据".to_string());
    }
    let code = symbol
        .tencent_symbols
        .first()
        .ok_or_else(|| "新浪财经缺少股票代码".to_string())?;
    if !code.starts_with("sh") && !code.starts_with("sz") {
        return Err("新浪财经不支持北交所证券".to_string());
    }
    Ok(code)
}

fn scale(period: Period) -> Result<u32, String> {
    match period {
        Period::Min5 => Ok(5),
        Period::Min15 => Ok(15),
        Period::Min30 => Ok(30),
        Period::Min60 => Ok(60),
        Period::Day => Ok(240),
        Period::Week => Ok(1200),
        Period::Month => Ok(7200),
        Period::Min1 => Err("新浪财经暂不支持1分钟K线".to_string()),
    }
}

pub(crate) async fn fetch_sina_market_data(
    http: &reqwest::Client,
    symbol: &SymbolInfo,
    period: Period,
    limit: usize,
    with_quote: bool,
) -> Result<MarketData, String> {
    let code = sina_symbol(symbol)?;
    let scale = scale(period)?;
    let (kline_result, quote_result) = tokio::join!(
        fetch_sina_kline(http, code, scale, limit, period),
        fetch_sina_quote(http, code),
    );
    let (name, mut bars) = kline_result?;
    let quote = if with_quote { quote_result.ok() } else { None };
    align_bar_times(&mut bars, symbol.market, period, quote.as_ref());
    Ok(MarketData {
        name: quote
            .as_ref()
            .map(|quote| quote.name.clone())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or(name),
        bars,
        quote,
        source: "sina",
        verification: None,
    })
}

async fn fetch_sina_kline(
    http: &reqwest::Client,
    code: &str,
    scale: u32,
    limit: usize,
    period: Period,
) -> Result<(String, Vec<KlineBar>), String> {
    let url = format!(
        "https://quotes.sina.cn/cn/api/jsonp_v2.php/var%20x=/CN_MarketDataService.getKLineData?symbol={code}&scale={scale}&ma=no&datalen={limit}"
    );
    let response = http
        .get(&url)
        .header(reqwest::header::REFERER, "https://finance.sina.com.cn/")
        .send()
        .await
        .map_err(|error| format!("新浪K线请求失败: {error}"))?;
    if !response.status().is_success() {
        return Err(format!("新浪K线接口返回 HTTP {}", response.status()));
    }
    let text = response
        .text()
        .await
        .map_err(|error| format!("读取新浪K线响应失败: {error}"))?;
    let start = text
        .find('[')
        .ok_or_else(|| "新浪K线返回格式异常（缺少数组）".to_string())?;
    let end = text
        .rfind(']')
        .filter(|end| *end > start)
        .ok_or_else(|| "新浪K线返回格式异常（数组不完整）".to_string())?;
    let items: Vec<Value> = serde_json::from_str(&text[start..=end])
        .map_err(|error| format!("解析新浪K线失败: {error}"))?;
    if items.is_empty() {
        return Err("新浪K线未返回数据".to_string());
    }

    let mut bars = Vec::with_capacity(items.len());
    for item in &items {
        let Some(day) = item.get("day").and_then(value_as_string) else {
            continue;
        };
        let day = day.trim().to_string();
        let Some(time_ms) = parse_time_ms(&day) else {
            continue;
        };
        let (Some(open), Some(high), Some(low), Some(close)) = (
            item.get("open").and_then(value_as_f64),
            item.get("high").and_then(value_as_f64),
            item.get("low").and_then(value_as_f64),
            item.get("close").and_then(value_as_f64),
        ) else {
            continue;
        };
        let volume_shares = item.get("volume").and_then(value_as_f64).unwrap_or(0.0);
        let amount = item.get("amount").and_then(value_as_f64).unwrap_or(0.0);
        bars.push(KlineBar {
            time_ms,
            label: if period.is_intraday() {
                day
            } else {
                day.chars().take(10).collect()
            },
            open,
            high,
            low,
            close,
            volume: volume_shares / 100.0,
            amount,
        });
    }
    let bars = clean_bars(bars, limit);
    if bars.is_empty() {
        return Err("新浪K线无有效数据".to_string());
    }
    Ok(("未知名称".to_string(), bars))
}

async fn fetch_sina_quote(http: &reqwest::Client, code: &str) -> Result<Quote, String> {
    let url = format!("https://hq.sinajs.cn/list={code}");
    let bytes = fetch_url_with_referer(http, &url, "https://finance.sina.com.cn/").await?;
    let (text, _, _) = encoding_rs::GB18030.decode(&bytes);
    parse_sina_quote(&text, code)
}

async fn fetch_url_with_referer(
    http: &reqwest::Client,
    url: &str,
    referer: &str,
) -> Result<Vec<u8>, String> {
    let response = http
        .get(url)
        .header(reqwest::header::REFERER, referer)
        .send()
        .await
        .map_err(|error| format!("新浪请求失败: {error}"))?;
    if !response.status().is_success() {
        return Err(format!("新浪接口返回 HTTP {}", response.status()));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|error| format!("读取新浪响应失败: {error}"))?;
    Ok(bytes.to_vec())
}

fn parse_sina_quote(text: &str, code: &str) -> Result<Quote, String> {
    let start = text
        .find("=\"")
        .map(|index| index + 2)
        .ok_or_else(|| "新浪行情返回格式异常".to_string())?;
    let end = text[start..]
        .find('"')
        .map(|index| start + index)
        .ok_or_else(|| "新浪行情返回格式异常".to_string())?;
    let payload = &text[start..end];
    let parts: Vec<&str> = payload.split(',').collect();
    if parts.len() < 32 {
        return Err("新浪行情尚未返回有效报价".to_string());
    }
    let name = parts[0].trim().to_string();
    let open = parts[1].trim().parse::<f64>().ok();
    let prev_close = parts[2].trim().parse::<f64>().ok();
    let price = parts[3].trim().parse::<f64>().ok();
    let high = parts[4].trim().parse::<f64>().ok();
    let low = parts[5].trim().parse::<f64>().ok();
    let volume = parts[8]
        .trim()
        .parse::<f64>()
        .ok()
        .map(|value| value / 100.0);
    let amount = parts[9].trim().parse::<f64>().ok();
    let date = parts[30].trim();
    let clock = parts[31].trim();
    let time = if date.is_empty() || clock.is_empty() {
        None
    } else {
        Some(format!("{date} {clock}"))
    };
    let Some(price) = price.filter(|value| *value > 0.0) else {
        return Err("新浪行情未返回有效价格".to_string());
    };
    let change = prev_close.map(|prev| price - prev);
    let change_pct = prev_close
        .filter(|prev| *prev > 0.0)
        .map(|prev| (price - prev) / prev * 100.0);
    let levels = |start: usize| -> Vec<QuoteLevel> {
        (0..5)
            .filter_map(|offset| {
                let level_volume = parts
                    .get(start + offset * 2)
                    .and_then(|value| value.trim().parse::<f64>().ok())
                    .map(|value| value / 100.0);
                let level_price = parts
                    .get(start + offset * 2 + 1)
                    .and_then(|value| value.trim().parse::<f64>().ok())
                    .filter(|value| *value > 0.0);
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
        name,
        code: code
            .strip_prefix("sh")
            .or_else(|| code.strip_prefix("sz"))
            .unwrap_or(code)
            .to_string(),
        price: Some(price),
        high,
        low,
        open,
        prev_close,
        change,
        change_pct,
        volume,
        amount,
        time,
        delayed: false,
        volume_unit: Some("手".to_string()),
        bids: levels(10),
        asks: levels(20),
        ..Quote::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sina_quote() {
        let text = "var hq_str_sh600519=\"贵州茅台,1500.000,1490.000,1528.000,1532.000,1488.000,1527.900,1528.000,2772700,4248801419.000,100,1527.900,200,1527.800,300,1527.700,400,1527.600,500,1527.500,600,1528.100,700,1528.200,800,1528.300,900,1528.400,1000,1528.500,2026-12-28,15:00:00,00\";";
        let quote = parse_sina_quote(text, "sh600519").unwrap();
        assert_eq!(quote.name, "贵州茅台");
        assert_eq!(quote.code, "600519");
        assert_eq!(quote.price, Some(1528.0));
        assert_eq!(quote.prev_close, Some(1490.0));
        assert_eq!(quote.volume, Some(27727.0));
        assert_eq!(quote.time.as_deref(), Some("2026-12-28 15:00:00"));
        assert!((quote.change_pct.unwrap() - 2.5503).abs() < 0.01);
    }

    #[test]
    fn parses_sina_kline_jsonp() {
        let text = "var x=([{\"day\":\"2026-12-25\",\"open\":\"1500.000\",\"high\":\"1535.000\",\"low\":\"1495.000\",\"close\":\"1531.490\",\"volume\":\"2068055\"}]);";
        let start = text.find('[').unwrap();
        let end = text.rfind(']').unwrap();
        let items: Vec<Value> = serde_json::from_str(&text[start..=end]).unwrap();
        assert_eq!(
            items[0].get("day").and_then(value_as_string).as_deref(),
            Some("2026-12-25")
        );
        assert_eq!(
            items[0].get("volume").and_then(value_as_f64),
            Some(2068055.0)
        );
    }

    #[test]
    fn supports_only_shenzhen_and_shanghai_a_shares() {
        let info = |code: &str, market| SymbolInfo {
            tencent_symbols: vec![code.to_string()],
            eastmoney_secids: vec![],
            ths_symbols: vec![],
            market,
        };
        assert!(supports(&info("sh600519", Market::AShare), Period::Day));
        assert!(supports(&info("sz000001", Market::AShare), Period::Min60));
        assert!(!supports(&info("bj430047", Market::AShare), Period::Day));
        assert!(!supports(&info("hk00700", Market::HongKong), Period::Day));
        assert!(!supports(&info("sh600519", Market::AShare), Period::Min1));
    }
}
