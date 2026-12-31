use reqwest::Url;
use serde_json::Value;

use crate::market::symbol::canonical_symbol;
use crate::market::util::fetch_url;

const EASTMONEY_SUGGEST_URL: &str = "https://searchapi.eastmoney.com/api/suggest/get";
const EASTMONEY_TOKEN: &str = "D43BF722C8E33BDC906FB84D85E326E8";
const TENCENT_SMARTBOX_URL: &str = "https://smartbox.gtimg.cn/s3/";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSymbol {
    pub symbol: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Candidate {
    symbol: String,
    code: String,
    name: String,
}

pub async fn resolve_symbol(
    http: &reqwest::Client,
    input: &str,
) -> Result<ResolvedSymbol, String> {
    let raw = input.trim();
    if raw.is_empty() {
        return Err("请输入股票名称或代码".to_string());
    }
    if let Ok(symbol) = canonical_symbol(raw) {
        return Ok(ResolvedSymbol { symbol, name: None });
    }

    let (eastmoney_result, tencent_result) = tokio::join!(
        search_eastmoney(http, raw),
        search_tencent(http, raw),
    );
    let mut had_success = false;
    let mut last_error = String::new();

    match eastmoney_result {
        Ok(candidates) => {
            had_success = true;
            if let Some(candidate) = select_candidate(&candidates, raw) {
                return resolved_candidate(candidate);
            }
        }
        Err(error) => last_error = error,
    }

    match tencent_result {
        Ok(candidates) => {
            had_success = true;
            if let Some(candidate) = select_candidate(&candidates, raw) {
                return resolved_candidate(candidate);
            }
        }
        Err(error) => last_error = error,
    }

    if had_success || last_error.is_empty() {
        Err(format!(
            "未找到「{raw}」对应的股票，请输入正确的股票名称或代码"
        ))
    } else {
        Err(last_error)
    }
}

fn resolved_candidate(candidate: &Candidate) -> Result<ResolvedSymbol, String> {
    let symbol = canonical_symbol(&candidate.symbol)?;
    let name = candidate.name.trim();
    Ok(ResolvedSymbol {
        symbol,
        name: (!name.is_empty()).then(|| name.to_string()),
    })
}

fn select_candidate<'a>(candidates: &'a [Candidate], input: &str) -> Option<&'a Candidate> {
    let query = input.trim();
    candidates
        .iter()
        .find(|candidate| code_matches(&candidate.code, query))
        .or_else(|| {
            candidates
                .iter()
                .find(|candidate| candidate.name.trim().eq_ignore_ascii_case(query))
        })
        .or_else(|| candidates.first())
}

fn code_matches(code: &str, input: &str) -> bool {
    if code.eq_ignore_ascii_case(input) {
        return true;
    }
    if !code.chars().all(|ch| ch.is_ascii_digit())
        || !input.chars().all(|ch| ch.is_ascii_digit())
    {
        return false;
    }
    let left = code.trim_start_matches('0');
    let right = input.trim_start_matches('0');
    !left.is_empty() && left == right
}

async fn search_eastmoney(
    http: &reqwest::Client,
    input: &str,
) -> Result<Vec<Candidate>, String> {
    let mut url =
        Url::parse(EASTMONEY_SUGGEST_URL).map_err(|error| format!("解析搜索地址失败: {error}"))?;
    url.query_pairs_mut()
        .append_pair("input", input)
        .append_pair("type", "14")
        .append_pair("token", EASTMONEY_TOKEN)
        .append_pair("count", "20");
    let bytes = fetch_url(http, url.as_str()).await?;
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|error| format!("解析股票搜索失败: {error}"))?;
    Ok(parse_eastmoney_candidates(&value))
}

fn parse_eastmoney_candidates(value: &Value) -> Vec<Candidate> {
    value
        .pointer("/QuotationCodeTable/Data")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(parse_eastmoney_item).collect())
        .unwrap_or_default()
}

fn parse_eastmoney_item(item: &Value) -> Option<Candidate> {
    let code = text_field(item, "Code")?.trim().to_string();
    let name = text_field(item, "Name").unwrap_or_default().trim().to_string();
    let quote_id = text_field(item, "QuoteID").unwrap_or_default();
    let market = text_field(item, "MktNum")
        .or_else(|| quote_id.split_once('.').map(|(prefix, _)| prefix.to_string()))
        .unwrap_or_default();
    let security_type = text_field(item, "SecurityTypeName").unwrap_or_default();

    let symbol = match market.trim() {
        "116" => hk_symbol(&code)?,
        "105" | "106" | "107" => us_symbol(&code)?,
        "1" => a_share_symbol("sh", &code)?,
        "0" => {
            let prefix = if is_beijing(&code, &security_type) {
                "bj"
            } else {
                "sz"
            };
            a_share_symbol(prefix, &code)?
        }
        _ => return None,
    };
    Some(Candidate { symbol, code, name })
}

fn text_field(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(|field| match field {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    })
}

fn a_share_symbol(prefix: &str, code: &str) -> Option<String> {
    if code.len() == 6 && code.chars().all(|ch| ch.is_ascii_digit()) {
        Some(format!("{prefix}{code}"))
    } else {
        None
    }
}

fn is_beijing(code: &str, security_type: &str) -> bool {
    security_type.contains('京')
        || code.starts_with("920")
        || code.starts_with('4')
        || code.starts_with('8')
}

fn hk_symbol(code: &str) -> Option<String> {
    if code.is_empty() || code.len() > 5 || !code.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    Some(format!("hk{code:0>5}"))
}

fn us_symbol(code: &str) -> Option<String> {
    if code.is_empty()
        || code.len() > 12
        || !code
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '.' || ch == '-' || ch == '_')
    {
        return None;
    }
    Some(format!("us{}", code.to_ascii_uppercase()))
}

async fn search_tencent(
    http: &reqwest::Client,
    input: &str,
) -> Result<Vec<Candidate>, String> {
    let mut url =
        Url::parse(TENCENT_SMARTBOX_URL).map_err(|error| format!("解析搜索地址失败: {error}"))?;
    url.query_pairs_mut()
        .append_pair("q", input)
        .append_pair("t", "all");
    let bytes = fetch_url(http, url.as_str()).await?;
    let text = std::str::from_utf8(&bytes)
        .map(|value| value.to_string())
        .unwrap_or_else(|_| encoding_rs::GB18030.decode(&bytes).0.into_owned());
    Ok(parse_tencent_smartbox(&text))
}

fn parse_tencent_smartbox(text: &str) -> Vec<Candidate> {
    let Some(start) = text.find("v_hint=\"") else {
        return Vec::new();
    };
    let body_start = start + "v_hint=\"".len();
    let Some(end) = text[body_start..].find('"') else {
        return Vec::new();
    };
    let body = &text[body_start..body_start + end];
    if body.trim().is_empty() || body.trim() == "N" {
        return Vec::new();
    }
    let decoded = serde_json::from_str::<String>(&format!("\"{body}\""))
        .unwrap_or_else(|_| body.to_string());
    decoded
        .split('^')
        .filter_map(parse_tencent_record)
        .collect()
}

fn parse_tencent_record(record: &str) -> Option<Candidate> {
    let mut fields = record.split('~');
    let market = fields.next()?.trim().to_ascii_lowercase();
    let raw_code = fields.next()?.trim();
    let name = fields.next().unwrap_or_default().trim().to_string();
    if raw_code.is_empty() || name.is_empty() {
        return None;
    }

    let (symbol, code) = match market.as_str() {
        "sh" | "sz" | "bj" => (
            a_share_symbol(&market, raw_code)?,
            raw_code.to_string(),
        ),
        "hk" => (hk_symbol(raw_code)?, raw_code.to_string()),
        "us" => {
            let upper = raw_code.to_ascii_uppercase();
            (
                us_symbol(&upper)?,
                upper.split('.').next().unwrap_or(&upper).to_string(),
            )
        }
        _ => return None,
    };
    Some(Candidate { symbol, code, name })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_eastmoney_candidates_and_maps_markets() {
        let value = json!({
            "QuotationCodeTable": {
                "Data": [
                    { "Code": "600519", "Name": "贵州茅台", "MktNum": "1", "QuoteID": "1.600519", "SecurityTypeName": "沪A" },
                    { "Code": "159206", "Name": "卫星ETF永赢", "MktNum": "0", "QuoteID": "0.159206", "SecurityTypeName": "基金" },
                    { "Code": "920185", "Name": "贝特瑞", "MktNum": "0", "QuoteID": "0.920185", "SecurityTypeName": "京A" },
                    { "Code": "00700", "Name": "腾讯控股", "MktNum": "116", "QuoteID": "116.00700", "SecurityTypeName": "港股" },
                    { "Code": "AAPL", "Name": "苹果", "MktNum": "105", "QuoteID": "105.AAPL", "SecurityTypeName": "美股" },
                    { "Code": "AHLA", "Name": "阿里巴巴", "MktNum": "185", "QuoteID": "185.AHLA", "SecurityTypeName": "德股" }
                ]
            }
        });
        let candidates = parse_eastmoney_candidates(&value);
        let symbols: Vec<&str> = candidates
            .iter()
            .map(|candidate| candidate.symbol.as_str())
            .collect();
        assert_eq!(
            symbols,
            vec!["sh600519", "sz159206", "bj920185", "hk00700", "usAAPL"]
        );
        assert_eq!(
            select_candidate(&candidates, "贵州茅台").unwrap().symbol,
            "sh600519"
        );
        assert_eq!(
            select_candidate(&candidates, "700").unwrap().symbol,
            "hk00700"
        );
        assert_eq!(
            select_candidate(&candidates, "aapl").unwrap().symbol,
            "usAAPL"
        );
    }

    #[test]
    fn parses_tencent_smartbox_fallback() {
        let text = r#"v_hint="sh~600519~\u8d35\u5dde\u8305\u53f0~gzmt~GP-A^hk~00700~\u817e\u8baf\u63a7\u80a1~txkg~GP^us~aapl.oq~\u82f9\u679c~pg~GP""#;
        let candidates = parse_tencent_smartbox(text);
        assert_eq!(candidates.len(), 3);
        assert_eq!(candidates[0].symbol, "sh600519");
        assert_eq!(candidates[0].name, "贵州茅台");
        assert_eq!(candidates[1].symbol, "hk00700");
        assert_eq!(candidates[2].symbol, "usAAPL.OQ");
        assert_eq!(candidates[2].code, "AAPL");
        assert_eq!(select_candidate(&candidates, "苹果").unwrap().symbol, "usAAPL.OQ");
    }
}
