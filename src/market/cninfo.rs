use std::collections::BTreeMap;

use serde_json::Value;

use crate::market::holders::eastmoney_secucode;
use crate::market::util::{value_as_f64, value_as_string};
use crate::model::SymbolInfo;

const DATA20_URL: &str = "https://www.cninfo.com.cn/data20";
const CNINFO_DISCLOSURE_REFERER: &str =
    "https://www.cninfo.com.cn/new/disclosure/stock?tabName=data&stockCode=600519";

#[derive(Debug, Clone, Default)]
pub(crate) struct CninfoIntro {
    pub code: String,
    pub name: String,
    pub full_name: String,
    pub name_en: String,
    pub former_name: String,
    pub trade_market: String,
    pub industry_csrc: String,
    pub address: String,
    pub reg_address: String,
    pub website: String,
    pub email: String,
    pub tel: String,
    pub fax: String,
    pub postcode: String,
    pub chairman: String,
    pub legal_person: String,
    pub secretary: String,
    pub found_date: String,
    pub listing_date: String,
    pub org_profile: String,
    pub business_scope: String,
    pub main_business: String,
    pub issue_price: Option<f64>,
    pub net_raise_funds: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CninfoIndicator {
    pub report_date: String,
    pub report_name: String,
    pub report_type: String,
    pub eps: Option<f64>,
    pub bps: Option<f64>,
    pub roe: Option<f64>,
    pub gross_margin: Option<f64>,
    pub debt_ratio: Option<f64>,
    pub current_ratio: Option<f64>,
    pub quick_ratio: Option<f64>,
    pub net_profit_yoy: Option<f64>,
    pub revenue: Option<f64>,
    pub net_profit: Option<f64>,
    pub revenue_yoy: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CninfoIncome {
    pub total_operating_revenue: Option<f64>,
    pub total_operating_cost: Option<f64>,
    pub operating_profit: Option<f64>,
    pub total_profit: Option<f64>,
    pub income_tax: Option<f64>,
    pub parent_net_profit: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CninfoBalance {
    pub monetary_funds: Option<f64>,
    pub current_assets: Option<f64>,
    pub non_current_assets: Option<f64>,
    pub total_assets: Option<f64>,
    pub current_liabilities: Option<f64>,
    pub long_loan: Option<f64>,
    pub non_current_liabilities: Option<f64>,
    pub total_liabilities: Option<f64>,
    pub share_capital: Option<f64>,
    pub undistributed_profit: Option<f64>,
    pub total_equity: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CninfoCashflow {
    pub net_operate: Option<f64>,
    pub net_invest: Option<f64>,
    pub net_finance: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CninfoFinancials {
    pub indicators: Vec<CninfoIndicator>,
    pub income: BTreeMap<String, CninfoIncome>,
    pub balance: BTreeMap<String, CninfoBalance>,
    pub cashflow: BTreeMap<String, CninfoCashflow>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CninfoExecutive {
    pub name: String,
    pub sex: String,
    pub birth_year: Option<i64>,
    pub education: String,
    pub positions: Vec<String>,
    pub hold_num: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CninfoHolderRow {
    pub rank: i64,
    pub name: String,
    pub shares: Option<f64>,
    pub ratio: Option<f64>,
    pub holder_type: String,
    pub change: String,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CninfoHolderReport {
    pub report_date: String,
    pub holder_count: Option<f64>,
    pub holder_count_change: Option<f64>,
    pub rows: Vec<CninfoHolderRow>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CninfoAnnouncement {
    pub id: String,
    pub title: String,
    pub time_ms: i64,
    pub url: String,
    pub summary: String,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CninfoAnnouncements {
    pub resolved_name: Option<String>,
    pub items: Vec<CninfoAnnouncement>,
}

fn security_code(symbol_info: &SymbolInfo) -> Option<(String, String)> {
    let (_, secucode) = eastmoney_secucode(symbol_info)?;
    let (code, exchange) = secucode.split_once('.')?;
    Some((code.to_string(), exchange.to_string()))
}

fn clean_text(value: Option<&Value>) -> String {
    value
        .and_then(value_as_string)
        .map(|text| text.trim().to_string())
        .unwrap_or_default()
}

fn text_field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(|text| text.trim().to_string())
        .unwrap_or_default()
}

fn number_field(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(value_as_f64)
}

fn short_date(value: Option<&Value>) -> String {
    value
        .and_then(value_as_string)
        .map(|text| text.trim().chars().take(10).collect())
        .unwrap_or_default()
}

fn collapse_ws(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clean_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
        .trim()
        .to_string()
}

async fn get_cninfo_json(
    http: &reqwest::Client,
    url: &str,
    referer: &str,
) -> Result<Value, String> {
    let response = http
        .get(url)
        .header(reqwest::header::REFERER, referer)
        .header(reqwest::header::ACCEPT_ENCODING, "identity")
        .send()
        .await
        .map_err(|error| format!("请求失败: {error}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("接口返回 HTTP {status}"));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|error| format!("读取响应失败: {error}"))?;
    let text = std::str::from_utf8(&bytes).unwrap_or("");
    if text.trim().is_empty() {
        return Err("巨潮返回空响应".to_string());
    }
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|error| format!("解析巨潮数据失败: {error}"))
}

async fn post_cninfo_form(
    http: &reqwest::Client,
    url: &str,
    form: &[(&str, String)],
) -> Result<Value, String> {
    let response = http
        .post(url)
        .header(reqwest::header::REFERER, CNINFO_DISCLOSURE_REFERER)
        .header("X-Requested-With", "XMLHttpRequest")
        .header(reqwest::header::ORIGIN, "https://www.cninfo.com.cn")
        .header(reqwest::header::ACCEPT_ENCODING, "identity")
        .form(form)
        .send()
        .await
        .map_err(|error| format!("请求失败: {error}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("接口返回 HTTP {status}"));
    }
    let text = response
        .text()
        .await
        .map_err(|error| format!("读取响应失败: {error}"))?;
    let trimmed = text.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() {
        return Err("巨潮公告接口返回空响应".to_string());
    }
    serde_json::from_str(trimmed).map_err(|error| format!("解析巨潮公告数据失败: {error}"))
}

fn data20_records(value: &Value) -> Result<&Vec<Value>, String> {
    let code = value.get("code").and_then(value_as_f64).unwrap_or(200.0);
    if code != 200.0 {
        let message = value
            .pointer("/data/resultMsg")
            .and_then(Value::as_str)
            .or_else(|| value.get("msg").and_then(Value::as_str))
            .unwrap_or("接口返回异常");
        return Err(message.to_string());
    }
    value
        .pointer("/data/records")
        .and_then(Value::as_array)
        .ok_or_else(|| "巨潮接口未返回 records".to_string())
}

pub(crate) async fn fetch_cninfo_intro(
    http: &reqwest::Client,
    symbol_info: &SymbolInfo,
) -> Result<CninfoIntro, String> {
    let (code, _) = security_code(symbol_info).ok_or_else(|| "无法解析股票代码".to_string())?;
    let url = format!("{DATA20_URL}/companyOverview/getCompanyIntroduction?scode={code}");
    let value = get_cninfo_json(http, &url, CNINFO_DISCLOSURE_REFERER).await?;
    let records = data20_records(&value)?;
    let record = records
        .first()
        .ok_or_else(|| "巨潮未返回公司简介".to_string())?;
    let null = Value::Null;
    let basic = record
        .get("basicInformation")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .unwrap_or(&null);
    let listing = record
        .get("listingInformation")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .unwrap_or(&null);
    let chairman = clean_text(basic.get("F003V"));
    Ok(CninfoIntro {
        code: clean_text(basic.get("ASECCODE")),
        name: clean_text(basic.get("ASECNAME")),
        full_name: clean_text(basic.get("ORGNAME")),
        name_en: clean_text(basic.get("F001V")),
        former_name: clean_text(basic.get("F002V")),
        trade_market: clean_text(basic.get("MARKET")),
        industry_csrc: clean_text(basic.get("F032V")),
        address: clean_text(basic.get("F004V")),
        reg_address: clean_text(basic.get("F005V")),
        website: clean_text(basic.get("F011V")),
        email: clean_text(basic.get("F012V")),
        tel: clean_text(basic.get("F013V")),
        fax: clean_text(basic.get("F014V")),
        postcode: clean_text(basic.get("F006V")),
        chairman: chairman.clone(),
        legal_person: chairman,
        secretary: clean_text(basic.get("F018V")),
        found_date: clean_text(basic.get("F010D")),
        listing_date: clean_text(basic.get("F006D")),
        org_profile: collapse_ws(&clean_text(basic.get("F017V"))),
        business_scope: clean_text(basic.get("F016V")),
        main_business: clean_text(basic.get("F015V")),
        issue_price: number_field(listing, "F008N"),
        net_raise_funds: number_field(listing, "F028N").map(|value| value * 10_000.0),
    })
}

pub(crate) async fn fetch_cninfo_financials(
    http: &reqwest::Client,
    symbol_info: &SymbolInfo,
) -> Result<CninfoFinancials, String> {
    let (code, _) = security_code(symbol_info).ok_or_else(|| "无法解析股票代码".to_string())?;
    let info_url = format!("{DATA20_URL}/companyOverview/getCompanyInfo?scode={code}");
    let info = get_cninfo_json(http, &info_url, CNINFO_DISCLOSURE_REFERER).await?;
    let sign = data20_records(&info)
        .ok()
        .and_then(|records| records.first())
        .and_then(|record| record.get("F002N"))
        .and_then(value_as_string);
    let query = match sign {
        Some(sign) => format!("scode={code}&sign={sign}"),
        None => format!("scode={code}"),
    };
    let indicator_url = format!("{DATA20_URL}/financialData/getMainIndicators?{query}");
    let income_url = format!("{DATA20_URL}/financialData/getIncomeStatement?{query}");
    let balance_url = format!("{DATA20_URL}/financialData/getBalanceSheets?{query}");
    let cashflow_url = format!("{DATA20_URL}/financialData/getCashFlowStatement?{query}");
    let (indicator_res, income_res, balance_res, cashflow_res) = tokio::join!(
        get_cninfo_json(http, &indicator_url, CNINFO_DISCLOSURE_REFERER),
        get_cninfo_json(http, &income_url, CNINFO_DISCLOSURE_REFERER),
        get_cninfo_json(http, &balance_url, CNINFO_DISCLOSURE_REFERER),
        get_cninfo_json(http, &cashflow_url, CNINFO_DISCLOSURE_REFERER),
    );

    let mut warnings = Vec::new();
    let mut indicators = match indicator_res {
        Ok(value) => parse_cninfo_indicators(&value),
        Err(error) => {
            warnings.push(format!("主要指标: {error}"));
            Vec::new()
        }
    };
    let income = match income_res {
        Ok(value) => parse_cninfo_income(&value),
        Err(error) => {
            warnings.push(format!("利润表: {error}"));
            BTreeMap::new()
        }
    };
    let balance = match balance_res {
        Ok(value) => parse_cninfo_balance(&value),
        Err(error) => {
            warnings.push(format!("资产负债表: {error}"));
            BTreeMap::new()
        }
    };
    let cashflow = match cashflow_res {
        Ok(value) => parse_cninfo_cashflow(&value),
        Err(error) => {
            warnings.push(format!("现金流量表: {error}"));
            BTreeMap::new()
        }
    };

    for indicator in &mut indicators {
        if let Some(income) = income.get(&indicator.report_date) {
            indicator.revenue = income.total_operating_revenue;
            indicator.net_profit = income.parent_net_profit;
        }
        let prior_date = prior_year_date(&indicator.report_date);
        if let (Some(prior), Some(revenue)) = (
            prior_date.and_then(|date| income.get(&date)),
            indicator.revenue,
        ) {
            if let Some(prior_revenue) = prior.total_operating_revenue
                && prior_revenue > 0.0
            {
                indicator.revenue_yoy =
                    Some((revenue - prior_revenue) / prior_revenue * 100.0);
            }
        }
    }
    indicators.sort_by(|a, b| b.report_date.cmp(&a.report_date));
    indicators.dedup_by(|a, b| a.report_date == b.report_date);

    if indicators.is_empty()
        && income.is_empty()
        && balance.is_empty()
        && cashflow.is_empty()
    {
        return Err(if warnings.is_empty() {
            "巨潮未返回财务数据".to_string()
        } else {
            warnings.join("；")
        });
    }

    Ok(CninfoFinancials {
        indicators,
        income,
        balance,
        cashflow,
        warnings,
    })
}

fn prior_year_date(date: &str) -> Option<String> {
    if date.len() < 10 {
        return None;
    }
    let year = date[..4].parse::<i32>().ok()?;
    Some(format!("{}{}", year - 1, &date[4..10]))
}

fn report_type_from_date(date: &str) -> (&'static str, &'static str) {
    match date.get(5..10) {
        Some("03-31") => ("一季报", "一季报"),
        Some("06-30") => ("中报", "中报"),
        Some("09-30") => ("三季报", "三季报"),
        Some("12-31") => ("年报", "年报"),
        _ => ("报告", "报告"),
    }
}

fn parse_cninfo_indicators(value: &Value) -> Vec<CninfoIndicator> {
    let Ok(records) = data20_records(value) else {
        return Vec::new();
    };
    let Some(record) = records.first() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for group in ["year", "middle", "one", "three"] {
        let Some(items) = record.get(group).and_then(Value::as_array) else {
            continue;
        };
        for item in items {
            let report_date = short_date(item.get("ENDDATE"));
            if report_date.len() < 10 {
                continue;
            }
            let (report_type, suffix) = report_type_from_date(&report_date);
            let report_name = format!("{}年{}", &report_date[..4], suffix);
            out.push(CninfoIndicator {
                report_date,
                report_name,
                report_type: report_type.to_string(),
                eps: number_field(item, "F004N"),
                bps: number_field(item, "F008N"),
                roe: number_field(item, "F067N"),
                gross_margin: number_field(item, "F078N"),
                debt_ratio: number_field(item, "F041N"),
                current_ratio: number_field(item, "F042N"),
                quick_ratio: number_field(item, "F043N"),
                net_profit_yoy: number_field(item, "F053N"),
                revenue: None,
                net_profit: None,
                revenue_yoy: None,
            });
        }
    }
    out
}

fn parse_cninfo_income(value: &Value) -> BTreeMap<String, CninfoIncome> {
    let Ok(records) = data20_records(value) else {
        return BTreeMap::new();
    };
    let Some(record) = records.first() else {
        return BTreeMap::new();
    };
    let mut map: BTreeMap<String, CninfoIncome> = BTreeMap::new();
    for group in ["year", "middle", "one", "three"] {
        let Some(items) = record.get(group).and_then(Value::as_array) else {
            continue;
        };
        let suffix = match group {
            "year" => "12-31",
            "middle" => "06-30",
            "one" => "03-31",
            "three" => "09-30",
            _ => continue,
        };
        for item in items {
            let label = text_field(item, "index");
            let Some(object) = item.as_object() else {
                continue;
            };
            for (year, raw) in object {
                if year.len() != 4 || !year.chars().all(|ch| ch.is_ascii_digit()) {
                    continue;
                }
                let Some(amount) = value_as_f64(raw) else {
                    continue;
                };
                let date = format!("{year}-{suffix}");
                let entry = map.entry(date).or_default();
                let amount = amount * 10_000.0;
                match label.as_str() {
                    "营业总收入" => entry.total_operating_revenue = Some(amount),
                    "营业总成本" => entry.total_operating_cost = Some(amount),
                    "营业利润" => entry.operating_profit = Some(amount),
                    "利润总额" => entry.total_profit = Some(amount),
                    "所得税" | "所得税费用" => entry.income_tax = Some(amount),
                    "归属母公司净利润" | "归属于母公司股东的净利润" => {
                        entry.parent_net_profit = Some(amount)
                    }
                    _ => {}
                }
            }
        }
    }
    map
}

fn parse_cninfo_balance(value: &Value) -> BTreeMap<String, CninfoBalance> {
    let Ok(records) = data20_records(value) else {
        return BTreeMap::new();
    };
    let Some(record) = records.first() else {
        return BTreeMap::new();
    };
    let mut map: BTreeMap<String, CninfoBalance> = BTreeMap::new();
    for group in ["year", "middle", "one", "three"] {
        let Some(items) = record.get(group).and_then(Value::as_array) else {
            continue;
        };
        let suffix = match group {
            "year" => "12-31",
            "middle" => "06-30",
            "one" => "03-31",
            "three" => "09-30",
            _ => continue,
        };
        for item in items {
            let label = text_field(item, "index");
            let Some(object) = item.as_object() else {
                continue;
            };
            for (year, raw) in object {
                if year.len() != 4 || !year.chars().all(|ch| ch.is_ascii_digit()) {
                    continue;
                }
                let Some(amount) = value_as_f64(raw) else {
                    continue;
                };
                let date = format!("{year}-{suffix}");
                let entry = map.entry(date).or_default();
                let amount = amount * 10_000.0;
                match label.as_str() {
                    "货币资金" => entry.monetary_funds = Some(amount),
                    "流动资产" | "流动资产合计" => entry.current_assets = Some(amount),
                    "非流动资产" | "非流动资产合计" => entry.non_current_assets = Some(amount),
                    "总资产" | "资产总计" => entry.total_assets = Some(amount),
                    "流动负债" | "流动负债合计" => entry.current_liabilities = Some(amount),
                    "长期借款" => entry.long_loan = Some(amount),
                    "非流动负债" | "非流动负债合计" => {
                        entry.non_current_liabilities = Some(amount)
                    }
                    "总负债" | "负债合计" => entry.total_liabilities = Some(amount),
                    "实收资本（或股本）" | "实收资本(或股本)" | "股本" => {
                        entry.share_capital = Some(amount)
                    }
                    "未分配利润" => entry.undistributed_profit = Some(amount),
                    "所有者权益" | "所有者权益合计" | "股东权益合计" => {
                        entry.total_equity = Some(amount)
                    }
                    _ => {}
                }
            }
        }
    }
    map
}

fn parse_cninfo_cashflow(value: &Value) -> BTreeMap<String, CninfoCashflow> {
    let Ok(records) = data20_records(value) else {
        return BTreeMap::new();
    };
    let Some(record) = records.first() else {
        return BTreeMap::new();
    };
    let mut map: BTreeMap<String, CninfoCashflow> = BTreeMap::new();
    for group in ["year", "middle", "one", "three"] {
        let Some(items) = record.get(group).and_then(Value::as_array) else {
            continue;
        };
        let suffix = match group {
            "year" => "12-31",
            "middle" => "06-30",
            "one" => "03-31",
            "three" => "09-30",
            _ => continue,
        };
        for item in items {
            let label = text_field(item, "index");
            let Some(object) = item.as_object() else {
                continue;
            };
            for (year, raw) in object {
                if year.len() != 4 || !year.chars().all(|ch| ch.is_ascii_digit()) {
                    continue;
                }
                let Some(amount) = value_as_f64(raw) else {
                    continue;
                };
                let date = format!("{year}-{suffix}");
                let entry = map.entry(date).or_default();
                let amount = amount * 10_000.0;
                match label.as_str() {
                    "经营活动产生的现金流量净额" => entry.net_operate = Some(amount),
                    "投资活动产生的现金流量净额" => entry.net_invest = Some(amount),
                    "筹资活动产生的现金流量净额" => entry.net_finance = Some(amount),
                    _ => {}
                }
            }
        }
    }
    map
}

pub(crate) async fn fetch_cninfo_executives(
    http: &reqwest::Client,
    symbol_info: &SymbolInfo,
) -> Result<Vec<CninfoExecutive>, String> {
    let (code, _) = security_code(symbol_info).ok_or_else(|| "无法解析股票代码".to_string())?;
    let url = format!("{DATA20_URL}/companyOverview/getCompanyExecutives?scode={code}");
    let value = get_cninfo_json(http, &url, CNINFO_DISCLOSURE_REFERER).await?;
    let records = data20_records(&value)?;
    let mut executives = Vec::new();
    for record in records {
        let name = text_field(record, "F002V");
        if name.is_empty() {
            continue;
        }
        let positions = text_field(record, "F009V")
            .split([',', '，', '、', ';', '；'])
            .map(|part| part.trim().to_string())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        executives.push(CninfoExecutive {
            name,
            sex: text_field(record, "F010V"),
            birth_year: number_field(record, "F012V").map(|value| value.round() as i64),
            education: text_field(record, "F017V"),
            positions,
            hold_num: number_field(record, "F005N"),
        });
    }
    if executives.is_empty() {
        return Err("巨潮未返回高管名录".to_string());
    }
    Ok(executives)
}

fn parse_holder_rows(value: &Value) -> Vec<(String, Vec<CninfoHolderRow>)> {
    let Ok(records) = data20_records(value) else {
        return Vec::new();
    };
    let mut grouped: BTreeMap<String, Vec<CninfoHolderRow>> = BTreeMap::new();
    for record in records {
        let date = short_date(record.get("F001D"));
        if date.len() < 10 {
            continue;
        }
        let name = text_field(record, "F002V");
        if name.is_empty() {
            continue;
        }
        let shares = number_field(record, "F003N").map(|value| value * 10_000.0);
        let ratio = number_field(record, "F004N");
        let rank = number_field(record, "F005N").unwrap_or(0.0) as i64;
        let holder_type = text_field(record, "F006V");
        let change = text_field(record, "F007V");
        grouped.entry(date).or_default().push(CninfoHolderRow {
            rank,
            name,
            shares,
            ratio,
            holder_type,
            change,
        });
    }
    grouped
        .into_iter()
        .map(|(date, mut rows)| {
            rows.sort_by_key(|row| row.rank);
            rows.truncate(10);
            (date, rows)
        })
        .collect()
}

pub(crate) async fn fetch_cninfo_holder_reports(
    http: &reqwest::Client,
    symbol_info: &SymbolInfo,
) -> Result<Vec<CninfoHolderReport>, String> {
    let (code, _) = security_code(symbol_info).ok_or_else(|| "无法解析股票代码".to_string())?;
    let circulating_url = format!(
        "{DATA20_URL}/stockholderCapital/getTopTenCirculatingStockholders?scode={code}"
    );
    let top_url = format!("{DATA20_URL}/stockholderCapital/getTopTenStockholders?scode={code}");
    let num_url = format!("{DATA20_URL}/stockholderCapital/getStockholderNum?scode={code}");
    let (circulating_res, top_res, num_res) = tokio::join!(
        get_cninfo_json(http, &circulating_url, CNINFO_DISCLOSURE_REFERER),
        get_cninfo_json(http, &top_url, CNINFO_DISCLOSURE_REFERER),
        get_cninfo_json(http, &num_url, CNINFO_DISCLOSURE_REFERER),
    );

    let mut rows = match circulating_res {
        Ok(value) => parse_holder_rows(&value),
        Err(_) => Vec::new(),
    };
    if rows.is_empty() {
        if let Ok(value) = top_res {
            rows = parse_holder_rows(&value);
        }
    }
    if rows.is_empty() {
        return Err("巨潮未返回十大股东数据".to_string());
    }

    let mut counts: BTreeMap<String, (Option<f64>, Option<f64>)> = BTreeMap::new();
    if let Ok(value) = num_res
        && let Ok(records) = data20_records(&value)
    {
        for record in records {
            let date = short_date(record.get("ENDDATE"));
            if date.len() < 10 {
                continue;
            }
            counts.insert(
                date,
                (
                    number_field(record, "F001N"),
                    number_field(record, "F009N"),
                ),
            );
        }
    }

    let mut reports: Vec<CninfoHolderReport> = rows
        .into_iter()
        .map(|(report_date, rows)| {
            let (holder_count, holder_count_change) =
                counts.get(&report_date).cloned().unwrap_or((None, None));
            CninfoHolderReport {
                report_date,
                holder_count,
                holder_count_change,
                rows,
            }
        })
        .collect();
    reports.sort_by(|a, b| b.report_date.cmp(&a.report_date));
    Ok(reports)
}

async fn find_cninfo_security(
    http: &reqwest::Client,
    code: &str,
) -> Result<(String, Option<String>), String> {
    let url = "https://www.cninfo.com.cn/new/information/topSearch/query";
    let value = post_cninfo_form(
        http,
        url,
        &[("keyWord", code.to_string()), ("maxNum", "10".to_string())],
    )
    .await?;
    let items = value.as_array().cloned().unwrap_or_default();
    let found = items
        .iter()
        .find(|item| text_field(item, "code") == code)
        .or_else(|| items.first())
        .ok_or_else(|| "巨潮未找到该证券代码".to_string())?;
    let org_id = text_field(found, "orgId");
    if org_id.is_empty() {
        return Err("巨潮未返回 orgId".to_string());
    }
    let name = ["zwjc", "category", "pinyin"]
        .iter()
        .find_map(|key| {
            let value = text_field(found, key);
            (!value.is_empty() && *key == "zwjc").then_some(value)
        });
    Ok((org_id, name))
}

pub(crate) async fn fetch_cninfo_announcements(
    http: &reqwest::Client,
    symbol_info: &SymbolInfo,
    page_size: usize,
) -> Result<CninfoAnnouncements, String> {
    let (code, exchange) =
        security_code(symbol_info).ok_or_else(|| "无法解析股票代码".to_string())?;
    let (org_id, resolved_name) = find_cninfo_security(http, &code).await?;
    let column = match exchange.as_str() {
        "SH" => "sse",
        "SZ" => "szse",
        "BJ" => "bj",
        _ => return Err("不支持的交易市场".to_string()),
    };
    let url = "https://www.cninfo.com.cn/new/hisAnnouncement/query";
    let page_size = page_size.max(1).to_string();
    let value = post_cninfo_form(
        http,
        url,
        &[
            ("pageNum", "1".to_string()),
            ("pageSize", page_size),
            ("column", column.to_string()),
            ("tabName", "fulltext".to_string()),
            ("plate", String::new()),
            ("stock", format!("{code},{org_id}")),
            ("searchkey", String::new()),
            ("secDate", String::new()),
            ("tdate", String::new()),
            ("type", String::new()),
            ("trade", String::new()),
            ("seDate", String::new()),
            ("sortName", String::new()),
            ("sortType", String::new()),
            ("isHLtitle", "true".to_string()),
        ],
    )
    .await?;

    let mut items = Vec::new();
    let mut resolved = resolved_name;
    let list = value
        .get("announcements")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for item in list {
        let title = clean_html(&text_field(&item, "announcementTitle"));
        if title.is_empty() {
            continue;
        }
        let id = text_field(&item, "announcementId");
        if id.is_empty() {
            continue;
        }
        let time_ms = item
            .get("announcementTime")
            .and_then(value_as_f64)
            .map(|value| value as i64)
            .unwrap_or(0);
        let adjunct = text_field(&item, "adjunctUrl")
            .trim_start_matches('/')
            .replace(' ', "%20");
        let url = if adjunct.is_empty() {
            String::new()
        } else if adjunct.starts_with("http") {
            adjunct
        } else {
            format!("https://static.cninfo.com.cn/{adjunct}")
        };
        let mut summary = clean_html(&text_field(&item, "announcementTypeName"));
        if summary.is_empty() {
            summary = "巨潮资讯官方公告".to_string();
        }
        if resolved.is_none() {
            let sec_name = text_field(&item, "secName");
            if !sec_name.is_empty() {
                resolved = Some(sec_name);
            }
        }
        items.push(CninfoAnnouncement {
            id,
            title,
            time_ms,
            url,
            summary,
        });
    }
    Ok(CninfoAnnouncements {
        resolved_name: resolved,
        items,
    })
}

pub(crate) fn announcement_time_text(time_ms: i64) -> String {
    if time_ms <= 0 {
        return String::new();
    }
    let shanghai = chrono_tz::Asia::Shanghai;
    match chrono::DateTime::from_timestamp_millis(time_ms) {
        Some(datetime) => datetime
            .with_timezone(&shanghai)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_announcement_time() {
        assert_eq!(
            announcement_time_text(1_797_004_800_000),
            "2026-12-12 00:00:00"
        );
        assert_eq!(
            announcement_time_text(1_797_033_600_000),
            "2026-12-12 08:00:00"
        );
        assert_eq!(announcement_time_text(0), "");
    }

    #[test]
    fn cleans_highlighted_titles() {
        assert_eq!(
            clean_html("<em>贵州茅台</em>：2025年年度报告 &amp; 摘要"),
            "贵州茅台：2025年年度报告 & 摘要"
        );
    }

    #[test]
    fn computes_prior_year_date() {
        assert_eq!(prior_year_date("2026-09-30").as_deref(), Some("2025-09-30"));
        assert_eq!(prior_year_date("2026-03-31").as_deref(), Some("2025-03-31"));
    }
}
