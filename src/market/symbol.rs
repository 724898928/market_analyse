use crate::model::{Market, SymbolInfo};

pub fn canonical_symbol(input: &str) -> Result<String, String> {
    let raw = input.trim();
    let info = parse_symbol(raw)?;
    if info.market == Market::Us {
        let upper = raw.to_ascii_uppercase();
        let ticker = upper.strip_prefix("US").unwrap_or(&upper);
        return Ok(format!("us{ticker}"));
    }
    Ok(info
        .tencent_symbols
        .first()
        .cloned()
        .unwrap_or_else(|| raw.to_string()))
}

pub fn parse_symbol(input: &str) -> Result<SymbolInfo, String> {
    let raw = input.trim();
    if raw.is_empty() {
        return Err("请输入股票代码".to_string());
    }
    let normalized = raw.to_ascii_lowercase();

    if let Some(code) = normalized.strip_prefix("sh") {
        let code = parse_a_share_code(code, raw)?;
        return Ok(SymbolInfo {
            tencent_symbols: vec![format!("sh{code}")],
            eastmoney_secids: vec![format!("1.{code}")],
            ths_symbols: vec![format!("hs_{code}")],
            market: Market::AShare,
        });
    }
    if let Some(code) = normalized.strip_prefix("sz") {
        let code = parse_a_share_code(code, raw)?;
        return Ok(SymbolInfo {
            tencent_symbols: vec![format!("sz{code}")],
            eastmoney_secids: vec![format!("0.{code}")],
            ths_symbols: vec![format!("hs_{code}")],
            market: Market::AShare,
        });
    }
    if let Some(code) = normalized.strip_prefix("bj") {
        let code = parse_a_share_code(code, raw)?;
        return Ok(SymbolInfo {
            tencent_symbols: vec![format!("bj{code}")],
            eastmoney_secids: vec![format!("0.{code}")],
            ths_symbols: vec![format!("hs_{code}")],
            market: Market::AShare,
        });
    }
    if let Some(code) = normalized.strip_prefix("hk") {
        let code = parse_hk_code(code, raw)?;
        return Ok(SymbolInfo {
            tencent_symbols: vec![format!("hk{code}")],
            eastmoney_secids: vec![format!("116.{code}")],
            ths_symbols: vec![format!("hk_{code}")],
            market: Market::HongKong,
        });
    }
    if let Some(ticker) = normalized.strip_prefix("us") {
        return parse_us_symbol(ticker, raw);
    }
    if normalized.len() == 6 && normalized.chars().all(|c| c.is_ascii_digit()) {
        let (prefix, eastmoney_market) = match normalized.as_bytes()[0] {
            b'9' if normalized.starts_with("920") => ("bj", 0),
            b'6' | b'9' | b'5' => ("sh", 1u16),
            b'0' | b'1' | b'2' | b'3' => ("sz", 0),
            b'4' | b'8' => ("bj", 0),
            _ => return Err(format!("无法判断 {raw} 所属市场，请添加 sh/sz/bj 前缀")),
        };
        return Ok(SymbolInfo {
            tencent_symbols: vec![format!("{prefix}{normalized}")],
            eastmoney_secids: vec![format!("{eastmoney_market}.{normalized}")],
            ths_symbols: vec![format!("hs_{normalized}")],
            market: Market::AShare,
        });
    }

    Err(format!(
        "无法识别的股票代码格式: {raw}（示例：sh600000、000001、hk00700、usAAPL）"
    ))
}

fn parse_a_share_code(code: &str, raw: &str) -> Result<String, String> {
    if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("A股代码应为6位数字: {raw}"));
    }
    Ok(code.to_string())
}

fn parse_hk_code(code: &str, raw: &str) -> Result<String, String> {
    if code.is_empty() || code.len() > 5 || !code.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("港股代码应为1-5位数字: {raw}"));
    }
    Ok(format!("{code:0>5}"))
}

fn parse_us_symbol(input: &str, raw: &str) -> Result<SymbolInfo, String> {
    let (base, suffix) = match input.split_once('.') {
        Some((base, suffix)) => (base, Some(suffix.to_ascii_uppercase())),
        None => (input, None),
    };

    if base.is_empty()
        || base.len() > 12
        || !base
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(format!("美股代码格式不正确: {raw}"));
    }
    if let Some(suffix) = &suffix
        && (suffix.is_empty()
            || suffix.len() > 3
            || !suffix.chars().all(|c| c.is_ascii_alphabetic()))
    {
        return Err(format!("美股市场后缀格式不正确: {raw}"));
    }

    let base = base.to_ascii_uppercase();
    let (tencent_symbols, eastmoney_secids) = match suffix {
        Some(suffix) => {
            let eastmoney_market = match suffix.as_str() {
                "N" => 106,
                "A" => 107,
                _ => 105,
            };
            (
                vec![format!("us{base}.{suffix}")],
                vec![format!("{eastmoney_market}.{base}")],
            )
        }
        None => (
            vec![
                format!("us{base}.OQ"),
                format!("us{base}.N"),
                format!("us{base}.A"),
            ],
            vec![
                format!("105.{base}"),
                format!("106.{base}"),
                format!("107.{base}"),
            ],
        ),
    };

    Ok(SymbolInfo {
        tencent_symbols,
        eastmoney_secids,
        ths_symbols: vec![format!("us_{base}")],
        market: Market::Us,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_share_symbols() {
        let symbol = parse_symbol("sh600000").unwrap();
        assert_eq!(symbol.tencent_symbols, vec!["sh600000"]);
        assert_eq!(symbol.eastmoney_secids, vec!["1.600000"]);
        assert_eq!(symbol.market, Market::AShare);

        let symbol = parse_symbol("600000").unwrap();
        assert_eq!(symbol.tencent_symbols, vec!["sh600000"]);

        let symbol = parse_symbol("000001").unwrap();
        assert_eq!(symbol.tencent_symbols, vec!["sz000001"]);
        assert_eq!(symbol.eastmoney_secids, vec!["0.000001"]);

        let symbol = parse_symbol("bj430047").unwrap();
        assert_eq!(symbol.tencent_symbols, vec!["bj430047"]);
        assert_eq!(symbol.eastmoney_secids, vec!["0.430047"]);

        let symbol = parse_symbol("430047").unwrap();
        assert_eq!(symbol.tencent_symbols, vec!["bj430047"]);

        let symbol = parse_symbol("920001").unwrap();
        assert_eq!(symbol.tencent_symbols, vec!["bj920001"]);
        assert_eq!(symbol.eastmoney_secids, vec!["0.920001"]);
    }

    #[test]
    fn parses_hk_and_us_symbols() {
        let symbol = parse_symbol("hk00700").unwrap();
        assert_eq!(symbol.tencent_symbols, vec!["hk00700"]);
        assert_eq!(symbol.eastmoney_secids, vec!["116.00700"]);
        assert_eq!(symbol.market, Market::HongKong);

        let symbol = parse_symbol("hk700").unwrap();
        assert_eq!(symbol.tencent_symbols, vec!["hk00700"]);

        let symbol = parse_symbol("usAAPL").unwrap();
        assert_eq!(
            symbol.tencent_symbols,
            vec!["usAAPL.OQ", "usAAPL.N", "usAAPL.A"]
        );
        assert_eq!(
            symbol.eastmoney_secids,
            vec!["105.AAPL", "106.AAPL", "107.AAPL"]
        );
        assert_eq!(symbol.market, Market::Us);

        let symbol = parse_symbol("usBABA.N").unwrap();
        assert_eq!(symbol.tencent_symbols, vec!["usBABA.N"]);
        assert_eq!(symbol.eastmoney_secids, vec!["106.BABA"]);
    }

    #[test]
    fn canonicalizes_symbols() {
        assert_eq!(canonical_symbol("600000").unwrap(), "sh600000");
        assert_eq!(canonical_symbol("SZ000001").unwrap(), "sz000001");
        assert_eq!(canonical_symbol("159206").unwrap(), "sz159206");
        assert_eq!(canonical_symbol("920001").unwrap(), "bj920001");
        assert_eq!(canonical_symbol("hk700").unwrap(), "hk00700");
        assert_eq!(canonical_symbol("usaapl").unwrap(), "usAAPL");
        assert_eq!(canonical_symbol("usBABA.N").unwrap(), "usBABA.N");
        assert!(canonical_symbol("TEST").is_err());
    }

    #[test]
    fn rejects_invalid_symbols() {
        assert!(parse_symbol("").is_err());
        assert!(parse_symbol("sh123").is_err());
        assert!(parse_symbol("hkabc").is_err());
        assert!(parse_symbol("us").is_err());
        assert!(parse_symbol("AAPL").is_err());
        assert!(parse_symbol("股票").is_err());
    }

    #[test]
    fn parses_ths_symbols() {
        assert_eq!(
            parse_symbol("sh600000").unwrap().ths_symbols,
            vec!["hs_600000"]
        );
        assert_eq!(
            parse_symbol("000001").unwrap().ths_symbols,
            vec!["hs_000001"]
        );
        assert_eq!(
            parse_symbol("920001").unwrap().ths_symbols,
            vec!["hs_920001"]
        );
        assert_eq!(
            parse_symbol("hk700").unwrap().ths_symbols,
            vec!["hk_00700"]
        );
        assert_eq!(
            parse_symbol("usAAPL").unwrap().ths_symbols,
            vec!["us_AAPL"]
        );
        assert_eq!(
            parse_symbol("usBABA.N").unwrap().ths_symbols,
            vec!["us_BABA"]
        );
    }
}
