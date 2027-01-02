use std::collections::HashSet;
use std::io::Read;
use std::time::Duration;

use chrono::Local;
use flate2::read::GzDecoder;
use reqwest::header::{ACCEPT_ENCODING, REFERER};
use serde_json::{Map, Value};

use crate::market::cninfo::{
    self, CninfoBalance, CninfoCashflow, CninfoFinancials, CninfoIncome, CninfoIntro,
};
use crate::market::company_analysis::build_company_analysis;
use crate::market::eastmoney::decode_eastmoney_text;
use crate::market::holders::eastmoney_secucode;
use crate::market::util::{value_as_f64, value_as_string};
use crate::model::verification::normalize_text;
use crate::model::{
    BusinessItem, BusinessReview, BusinessSegment, CompanyOverview, CompanyPerson, CompanyProfile,
    DataVerification, FieldCheck, FinancialIndicator, Market, PersonCompany, PersonShareChange,
    StatementReport, StatementRow, SymbolInfo, VerificationBuilder,
};

const EMWEB_REFERER: &str = "https://emweb.securities.eastmoney.com/";
const SURVEY_URL: &str =
    "https://emweb.securities.eastmoney.com/PC_HSF10/CompanySurvey/PageAjax";
const COMPANY_TYPE_URL: &str =
    "https://emweb.securities.eastmoney.com/PC_HSF10/NewFinanceAnalysis/GetCompanyType";
const INDICATOR_URL: &str =
    "https://emweb.securities.eastmoney.com/PC_HSF10/NewFinanceAnalysis/ZYZBAjaxNew";
const BUSINESS_URL: &str =
    "https://emweb.securities.eastmoney.com/PC_HSF10/BusinessAnalysis/PageAjax";
const FINANCE_URL: &str =
    "https://emweb.securities.eastmoney.com/PC_HSF10/NewFinanceAnalysis";
const MANAGEMENT_URL: &str =
    "https://emweb.securities.eastmoney.com/PC_HSF10/CompanyManagement/PageAjax";
const MANAINTRO_URL: &str = "https://datacenter.eastmoney.com/securities/api/data/v1/get";

#[derive(Clone, Copy, PartialEq, Eq)]
enum CompanyKind {
    Securities,
    Insurance,
    Bank,
    General,
}

impl CompanyKind {
    fn from_type(code: i64) -> Self {
        match code {
            1 => Self::Securities,
            2 => Self::Insurance,
            3 => Self::Bank,
            _ => Self::General,
        }
    }

    fn from_org_type(org_type: &str) -> Option<Self> {
        match org_type.trim() {
            "证券" => Some(Self::Securities),
            "保险" => Some(Self::Insurance),
            "银行" => Some(Self::Bank),
            "通用" => Some(Self::General),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Securities => "证券",
            Self::Insurance => "保险",
            Self::Bank => "银行",
            Self::General => "通用",
        }
    }

    fn api_code(self) -> i64 {
        match self {
            Self::Securities => 1,
            Self::Insurance => 2,
            Self::Bank => 3,
            Self::General => 4,
        }
    }
}

#[derive(Clone, Copy)]
enum StatementKind {
    Balance,
    Income,
    Cashflow,
}

impl StatementKind {
    fn key(self) -> &'static str {
        match self {
            Self::Balance => "balance",
            Self::Income => "income",
            Self::Cashflow => "cashflow",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Balance => "资产负债表",
            Self::Income => "利润表",
            Self::Cashflow => "现金流量表",
        }
    }

    fn endpoint(self) -> &'static str {
        match self {
            Self::Balance => "zcfzb",
            Self::Income => "lrb",
            Self::Cashflow => "xjllb",
        }
    }
}

struct ParsedBusiness {
    scope: String,
    segments: Vec<BusinessSegment>,
    review: Option<BusinessReview>,
}

struct StatementBatch {
    date: String,
    reports: Vec<StatementReport>,
    errors: Vec<String>,
}

struct EastmoneyFinData {
    company_kind: CompanyKind,
    indicators_em: Result<Vec<FinancialIndicator>, String>,
    statement_batches: Vec<StatementBatch>,
}

async fn fetch_statement_batch(
    http: &reqwest::Client,
    em_code: &str,
    company_kind: CompanyKind,
    date: &str,
) -> StatementBatch {
    let (balance, income, cashflow) = tokio::join!(
        fetch_statement(http, StatementKind::Balance, em_code, company_kind, date),
        fetch_statement(http, StatementKind::Income, em_code, company_kind, date),
        fetch_statement(http, StatementKind::Cashflow, em_code, company_kind, date),
    );
    let mut reports = Vec::new();
    let mut errors = Vec::new();
    for result in [balance, income, cashflow] {
        match result {
            Ok(report) => reports.push(report),
            Err(error) => errors.push(error),
        }
    }
    StatementBatch {
        date: date.to_string(),
        reports,
        errors,
    }
}

async fn fetch_statement_batches(
    http: &reqwest::Client,
    em_code: &str,
    company_kind: CompanyKind,
    dates: &[String],
) -> Vec<StatementBatch> {
    match dates {
        [] => Vec::new(),
        [first] => vec![fetch_statement_batch(http, em_code, company_kind, first).await],
        [first, second, ..] => {
            let (first_batch, second_batch) = tokio::join!(
                fetch_statement_batch(http, em_code, company_kind, first),
                fetch_statement_batch(http, em_code, company_kind, second),
            );
            vec![first_batch, second_batch]
        }
    }
}

fn company_kind_from_type_value(value: &Value) -> Option<CompanyKind> {
    value
        .get("companyType")
        .and_then(|value| {
            value
                .as_i64()
                .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
        })
        .map(CompanyKind::from_type)
}

async fn fetch_eastmoney_fin_bundle(
    http: &reqwest::Client,
    company_type_url: &str,
    indicator_url: &str,
    em_code: &str,
) -> EastmoneyFinData {
    let (company_type_res, indicator_res) = tokio::join!(
        fetch_json(http, company_type_url),
        fetch_json(http, indicator_url),
    );
    let indicators_em = indicator_res.map(|value| parse_indicators(&value));
    let company_kind = company_type_res
        .ok()
        .and_then(|value| company_kind_from_type_value(&value))
        .or_else(|| {
            indicators_em
                .as_ref()
                .ok()
                .and_then(|items| items.first())
                .and_then(|item| CompanyKind::from_org_type(&item.org_type))
        })
        .unwrap_or(CompanyKind::General);
    let mut candidate_dates: Vec<String> = indicators_em
        .as_ref()
        .map(|items| {
            items
                .iter()
                .map(|item| item.report_date.clone())
                .filter(|date| !date.is_empty())
                .collect()
        })
        .unwrap_or_default();
    candidate_dates.sort_by(|a, b| b.cmp(a));
    candidate_dates.dedup();
    candidate_dates.truncate(2);
    let statement_batches =
        fetch_statement_batches(http, em_code, company_kind, &candidate_dates).await;
    EastmoneyFinData {
        company_kind,
        indicators_em,
        statement_batches,
    }
}

pub async fn fetch_company_overview(
    http: &reqwest::Client,
    symbol_info: &SymbolInfo,
    symbol: &str,
) -> Result<CompanyOverview, String> {
    if symbol_info.market != Market::AShare {
        return Err("公司情况目前仅支持A股（sh / sz / bj）".to_string());
    }
    let Some((_, secucode)) = eastmoney_secucode(symbol_info) else {
        return Err("无法解析该股票的东方财富代码".to_string());
    };
    let Some((code_part, market_part)) = secucode.split_once('.') else {
        return Err("无法解析该股票的东方财富代码".to_string());
    };
    let em_code = format!("{market_part}{code_part}");

    let survey_url = format!("{SURVEY_URL}?code={em_code}");
    let company_type_url = format!("{COMPANY_TYPE_URL}?code={em_code}");
    let indicator_url = format!("{INDICATOR_URL}?type=0&code={em_code}");
    let business_url = format!("{BUSINESS_URL}?code={em_code}");

    let survey_task = {
        let http = http.clone();
        let survey_url = survey_url.clone();
        tokio::spawn(async move { fetch_json(&http, &survey_url).await })
    };
    let business_task = {
        let http = http.clone();
        let business_url = business_url.clone();
        tokio::spawn(async move { fetch_json(&http, &business_url).await })
    };
    let cninfo_intro_task = {
        let http = http.clone();
        let symbol_info = symbol_info.clone();
        tokio::spawn(async move { cninfo::fetch_cninfo_intro(&http, &symbol_info).await })
    };
    let cninfo_fin_task = {
        let http = http.clone();
        let symbol_info = symbol_info.clone();
        tokio::spawn(async move { cninfo::fetch_cninfo_financials(&http, &symbol_info).await })
    };
    let eastmoney_fin_task = {
        let http = http.clone();
        let company_type_url = company_type_url.clone();
        let indicator_url = indicator_url.clone();
        let em_code = em_code.clone();
        tokio::spawn(async move {
            fetch_eastmoney_fin_bundle(&http, &company_type_url, &indicator_url, &em_code).await
        })
    };
    let market_task = {
        let http = http.clone();
        let symbol_info = symbol_info.clone();
        tokio::spawn(async move {
            tokio::time::timeout(
                Duration::from_secs(5),
                super::fetch_company_market_snapshot(&http, &symbol_info),
            )
            .await
        })
    };
    let (
        survey_handle,
        business_handle,
        cninfo_intro_handle,
        cninfo_fin_handle,
        eastmoney_fin_handle,
        market_handle,
    ) = tokio::join!(
        survey_task,
        business_task,
        cninfo_intro_task,
        cninfo_fin_task,
        eastmoney_fin_task,
        market_task,
    );
    let survey_res = match survey_handle {
        Ok(result) => result,
        Err(error) => Err(format!("查询任务异常: {error}")),
    };
    let business_res = match business_handle {
        Ok(result) => result,
        Err(error) => Err(format!("查询任务异常: {error}")),
    };
    let cninfo_intro_res = match cninfo_intro_handle {
        Ok(result) => result,
        Err(error) => Err(format!("查询任务异常: {error}")),
    };
    let cninfo_fin_res = match cninfo_fin_handle {
        Ok(result) => result,
        Err(error) => Err(format!("查询任务异常: {error}")),
    };
    let eastmoney_fin = match eastmoney_fin_handle {
        Ok(data) => data,
        Err(error) => EastmoneyFinData {
            company_kind: CompanyKind::General,
            indicators_em: Err(format!("查询任务异常: {error}")),
            statement_batches: Vec::new(),
        },
    };
    let EastmoneyFinData {
        company_kind,
        indicators_em: indicator_result,
        statement_batches,
    } = eastmoney_fin;
    let market_data = market_handle
        .ok()
        .and_then(|result| result.ok())
        .and_then(|result| result.ok());

    let mut warnings = Vec::new();
    let mut official_errors = Vec::new();
    let cninfo_intro = match cninfo_intro_res {
        Ok(intro) => Some(intro),
        Err(error) => {
            official_errors.push(format!("公司简介: {error}"));
            warnings.push(format!("巨潮公司简介获取失败：{error}"));
            None
        }
    };
    let cninfo_fin = match cninfo_fin_res {
        Ok(fin) => {
            for warning in &fin.warnings {
                warnings.push(format!("巨潮财务：{warning}"));
            }
            Some(fin)
        }
        Err(error) => {
            official_errors.push(format!("财务数据: {error}"));
            warnings.push(format!("巨潮财务数据获取失败：{error}"));
            None
        }
    };
    let survey = match survey_res {
        Ok(value) => Some(value),
        Err(error) => {
            warnings.push(format!("东方财富公司概况获取失败：{error}"));
            None
        }
    };
    if survey.is_none() && cninfo_intro.is_none() {
        return Err(format!(
            "公司概况获取失败：东方财富及巨潮资讯均不可用（{}）",
            if official_errors.is_empty() {
                "无可用返回".to_string()
            } else {
                official_errors.join("；")
            }
        ));
    }

    let indicators_em = match indicator_result {
        Ok(indicators) => indicators,
        Err(error) => {
            warnings.push(format!("主要财务指标获取失败：{error}"));
            Vec::new()
        }
    };
    let mut indicators = indicators_em.clone();
    if indicators.is_empty()
        && cninfo_fin.as_ref().is_none_or(|fin| fin.indicators.is_empty())
        && !warnings
            .iter()
            .any(|warning| warning.starts_with("主要财务指标"))
    {
        warnings.push("主要财务指标暂不可用".to_string());
    }

    let parsed_business = match business_res {
        Ok(value) => Some(parse_business(&value)),
        Err(error) => {
            warnings.push(format!("经营情况数据获取失败：{error}"));
            None
        }
    };
    let has_business = parsed_business
        .as_ref()
        .is_some_and(|business| !business.segments.is_empty() || business.review.is_some());

    let main_business = parsed_business
        .as_ref()
        .map(|business| business.scope.clone())
        .unwrap_or_default();
    let business_segments = parsed_business
        .as_ref()
        .map(|business| business.segments.clone())
        .unwrap_or_default();
    let business_review = parsed_business.and_then(|business| business.review);

    let null_survey = Value::Null;
    let mut profile = parse_profile(
        survey.as_ref().unwrap_or(&null_survey),
        &em_code,
        symbol,
        &main_business,
    );

    let mut candidate_dates: Vec<String> = indicators_em
        .iter()
        .map(|item| item.report_date.clone())
        .filter(|date| !date.is_empty())
        .collect();
    if let Some(fin) = &cninfo_fin {
        candidate_dates.extend(
            fin.indicators
                .iter()
                .map(|item| item.report_date.clone())
                .filter(|date| !date.is_empty()),
        );
    }
    if candidate_dates.is_empty()
        && let Some(review) = &business_review
        && !review.report_date.is_empty()
    {
        candidate_dates.push(review.report_date.clone());
    }
    candidate_dates.sort_by(|a, b| b.cmp(a));
    candidate_dates.dedup();

    let mut statements = Vec::new();
    let mut last_statement_errors = Vec::new();
    let mut statement_batches = statement_batches;
    for date in candidate_dates.iter().take(2) {
        let batch = if let Some(index) = statement_batches
            .iter()
            .position(|batch| batch.date == *date)
        {
            statement_batches.remove(index)
        } else {
            fetch_statement_batch(http, &em_code, company_kind, date).await
        };
        if !batch.reports.is_empty() {
            statements = batch.reports;
            warnings.extend(
                batch
                    .errors
                    .into_iter()
                    .map(|error| format!("财务报表：{error}")),
            );
            last_statement_errors.clear();
            break;
        }
        last_statement_errors = batch.errors;
    }
    let eastmoney_statements_available = !statements.is_empty();
    let mut statements_synthesized = false;
    if statements.is_empty() && let Some(fin) = &cninfo_fin {
        let synthesized = synthesize_cninfo_statements(fin);
        if !synthesized.is_empty() {
            statements = synthesized;
            statements_synthesized = true;
            warnings.push("财务报表已降级为巨潮资讯官方摘要".to_string());
        }
    }
    if statements.is_empty() && !last_statement_errors.is_empty() {
        warnings.push(format!("财务报表获取失败：{}", last_statement_errors.join("；")));
    }

    let eastmoney_profile = profile.clone();
    let eastmoney_statements = if statements_synthesized {
        Vec::new()
    } else {
        statements.clone()
    };

    let official_available = cninfo_intro.is_some() || cninfo_fin.is_some();
    let verification: Option<DataVerification>;
    let source = if official_available {
        let mut primary_parts = Vec::new();
        if cninfo_intro.is_some() {
            primary_parts.push("公司概况");
        }
        if cninfo_fin.is_some() {
            primary_parts.push("财务数据");
        }
        let em_partial = survey.is_some()
            || !indicators_em.is_empty()
            || eastmoney_statements_available;
        let primary_msg = format!("已返回{}", primary_parts.join("与"));
        let secondary_msg = if survey.is_some() {
            "已返回公司概况与财务，用于交叉校验"
        } else if em_partial {
            "部分东方财富数据可用，用于交叉校验"
        } else {
            "东方财富数据不可用"
        };
        let mut builder = VerificationBuilder::new("巨潮资讯 F10", "东方财富 F10", true)
            .primary(true, primary_msg)
            .secondary(em_partial, "交叉校验", secondary_msg);

        if let Some(intro) = &cninfo_intro {
            builder = apply_profile_merge(&mut profile, intro, &eastmoney_profile, builder);
            if survey.is_none() {
                builder = builder.note("东方财富公司概况不可用，官方字段优先展示");
            }
        }
        if let Some(fin) = &cninfo_fin {
            builder = apply_indicators_merge(&mut indicators, fin, &indicators_em, builder);
            let (next_builder, merged) = apply_statements_merge(
                &mut statements,
                fin,
                &eastmoney_statements,
                builder,
                statements_synthesized,
            );
            builder = next_builder;
            if !merged
                && eastmoney_statements_available
                && !statements_synthesized
            {
                builder = builder
                    .note("巨潮与东方财富报表无共同报告期，未做报表逐项比对");
            }
            if !statements.is_empty() {
                builder = builder
                    .note("巨潮主要指标与报表为摘要，详细财务科目保留东方财富披露");
            }
            builder = builder.note(
                "F017N 净利润率口径与东财不同，未直接比对并保留东财口径；F052N 未直接用于营业总收入同比，改由利润表同比计算",
            );
        }
        if has_business {
            builder = builder.note("主营业务构成与经营评述仅东方财富提供，未做多源校验");
        }
        if !official_errors.is_empty() {
            builder = builder.note(format!(
                "巨潮部分官方接口不可用: {}",
                official_errors.join("；")
            ));
        }
        verification = Some(builder.finish());
        match (cninfo_intro.is_some(), cninfo_fin.is_some()) {
            (true, true) => "巨潮资讯 F10（官方）+ 东方财富 F10".to_string(),
            _ => "巨潮资讯 F10（部分官方）+ 东方财富 F10".to_string(),
        }
    } else {
        let builder = VerificationBuilder::new("东方财富 F10", "巨潮资讯 F10", false)
            .primary(true, "已返回公司概况与财务")
            .secondary(
                false,
                "官方校验",
                if official_errors.is_empty() {
                    "巨潮官方数据不可用".to_string()
                } else {
                    official_errors.join("；")
                },
            );
        verification = Some(builder.finish());
        "东方财富 F10".to_string()
    };

    let mut overview = CompanyOverview {
        symbol: symbol.to_string(),
        code: profile.code.clone(),
        fetched_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        source,
        company_kind: company_kind.label().to_string(),
        profile,
        indicators,
        statements,
        business_segments,
        business_review,
        warnings,
        analysis: None,
        verification,
    };
    let quote = market_data.as_ref().and_then(|data| data.quote.as_ref());
    let bars = market_data
        .as_ref()
        .map(|data| data.bars.as_slice())
        .unwrap_or(&[]);
    let analysis = build_company_analysis(&overview, quote, bars);
    overview.analysis = Some(analysis);
    Ok(overview)
}

fn apply_official_text(target: &mut String, value: &str) {
    let trimmed = value.trim();
    if !trimmed.is_empty() {
        *target = trimmed.to_string();
    }
}

fn canonical_market_label(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let normalized = normalize_text(trimmed);
    if normalized.contains("上交所") || normalized.contains("上海证券交易所") {
        "上海证券交易所".to_string()
    } else if normalized.contains("深交所") || normalized.contains("深圳证券交易所") {
        "深圳证券交易所".to_string()
    } else if normalized.contains("北交所") || normalized.contains("北京证券交易所") {
        "北京证券交易所".to_string()
    } else {
        trimmed.to_string()
    }
}

fn apply_profile_merge(
    profile: &mut CompanyProfile,
    intro: &CninfoIntro,
    eastmoney: &CompanyProfile,
    mut builder: VerificationBuilder,
) -> VerificationBuilder {
    if !intro.name.is_empty() {
        builder = builder.check_text(
            "profile.name",
            "证券简称",
            &intro.name,
            &eastmoney.name,
            false,
        );
    }
    if !intro.full_name.is_empty() {
        builder = builder.check_text(
            "profile.full_name",
            "公司全称",
            &intro.full_name,
            &eastmoney.full_name,
            false,
        );
    }
    if !intro.name_en.is_empty() {
        builder = builder.check_text(
            "profile.name_en",
            "英文名称",
            &intro.name_en,
            &eastmoney.name_en,
            false,
        );
    }
    if !intro.former_name.is_empty() {
        builder = builder.check_text(
            "profile.former_name",
            "曾用名",
            &intro.former_name,
            &eastmoney.former_name,
            true,
        );
    }
    if !intro.trade_market.is_empty() {
        builder = builder.check_text(
            "profile.trade_market",
            "上市市场",
            &canonical_market_label(&intro.trade_market),
            &canonical_market_label(&eastmoney.trade_market),
            true,
        );
    }
    if !intro.industry_csrc.is_empty() {
        builder = builder.check_text(
            "profile.industry_csrc",
            "证监会行业",
            &intro.industry_csrc,
            &eastmoney.industry_csrc,
            true,
        );
    }
    for (field, label, primary, secondary) in [
        ("profile.address", "注册地址/办公地址", intro.address.as_str(), eastmoney.address.as_str()),
        ("profile.reg_address", "注册地址", intro.reg_address.as_str(), eastmoney.reg_address.as_str()),
        ("profile.email", "电子邮箱", intro.email.as_str(), eastmoney.email.as_str()),
        ("profile.tel", "联系电话", intro.tel.as_str(), eastmoney.tel.as_str()),
        ("profile.fax", "传真", intro.fax.as_str(), eastmoney.fax.as_str()),
        ("profile.postcode", "邮政编码", intro.postcode.as_str(), eastmoney.postcode.as_str()),
        ("profile.chairman", "董事长", intro.chairman.as_str(), eastmoney.chairman.as_str()),
        ("profile.legal_person", "法定代表人", intro.legal_person.as_str(), eastmoney.legal_person.as_str()),
        ("profile.secretary", "董事会秘书", intro.secretary.as_str(), eastmoney.secretary.as_str()),
    ] {
        if !primary.is_empty() {
            builder = builder.check_text(field, label, primary, secondary, false);
        }
    }
    if !intro.website.is_empty() {
        builder = builder.check_url(
            "profile.website",
            "公司网址",
            &intro.website,
            &eastmoney.website,
        );
    }
    builder = builder
        .check_date(
            "profile.found_date",
            "成立日期",
            &intro.found_date,
            &eastmoney.found_date,
        )
        .check_date(
            "profile.listing_date",
            "上市日期",
            &intro.listing_date,
            &eastmoney.listing_date,
        )
        .check_number(
            "profile.issue_price",
            "发行价",
            intro.issue_price,
            eastmoney.issue_price,
            0.001,
            0.01,
        )
        .check_number(
            "profile.net_raise_funds",
            "募集资金净额",
            intro.net_raise_funds,
            eastmoney.net_raise_funds,
            0.001,
            10_000.0,
        );

    apply_official_text(&mut profile.code, &intro.code);
    apply_official_text(&mut profile.name, &intro.name);
    apply_official_text(&mut profile.full_name, &intro.full_name);
    apply_official_text(&mut profile.name_en, &intro.name_en);
    apply_official_text(&mut profile.former_name, &intro.former_name);
    apply_official_text(&mut profile.trade_market, &intro.trade_market);
    apply_official_text(&mut profile.industry_csrc, &intro.industry_csrc);
    apply_official_text(&mut profile.address, &intro.address);
    apply_official_text(&mut profile.reg_address, &intro.reg_address);
    apply_official_text(&mut profile.website, &intro.website);
    apply_official_text(&mut profile.email, &intro.email);
    apply_official_text(&mut profile.tel, &intro.tel);
    apply_official_text(&mut profile.fax, &intro.fax);
    apply_official_text(&mut profile.postcode, &intro.postcode);
    apply_official_text(&mut profile.chairman, &intro.chairman);
    apply_official_text(&mut profile.legal_person, &intro.legal_person);
    apply_official_text(&mut profile.secretary, &intro.secretary);
    apply_official_text(&mut profile.found_date, &intro.found_date);
    apply_official_text(&mut profile.listing_date, &intro.listing_date);
    apply_official_text(&mut profile.org_profile, &intro.org_profile);
    apply_official_text(&mut profile.business_scope, &intro.business_scope);
    apply_official_text(&mut profile.main_business, &intro.main_business);
    if intro.issue_price.is_some() {
        profile.issue_price = intro.issue_price;
    }
    if intro.net_raise_funds.is_some() {
        profile.net_raise_funds = intro.net_raise_funds;
    }
    builder
}

fn apply_indicators_merge(
    indicators: &mut Vec<FinancialIndicator>,
    fin: &CninfoFinancials,
    eastmoney_indicators: &[FinancialIndicator],
    mut builder: VerificationBuilder,
) -> VerificationBuilder {
    let common = eastmoney_indicators
        .iter()
        .filter_map(|eastmoney| {
            fin.indicators
                .iter()
                .find(|official| official.report_date == eastmoney.report_date)
                .map(|official| (eastmoney, official))
        })
        .max_by(|a, b| a.0.report_date.cmp(&b.0.report_date));
    if let Some((em, official)) = common {
        builder = builder
            .note(format!(
                "主要指标校验期: {}（巨潮官方 vs 东方财富）",
                official.report_date
            ))
            .check_number(
                "indicator.eps",
                "基本每股收益",
                official.eps,
                em.eps,
                0.005,
                0.05,
            )
            .check_number(
                "indicator.bps",
                "每股净资产",
                official.bps,
                em.bps,
                0.005,
                0.05,
            )
            .check_number(
                "indicator.roe",
                "加权净资产收益率",
                official.roe,
                em.roe,
                0.005,
                0.05,
            )
            .check_number(
                "indicator.gross_margin",
                "毛利率",
                official.gross_margin,
                em.gross_margin,
                0.005,
                0.05,
            )
            .check_number(
                "indicator.debt_ratio",
                "资产负债率",
                official.debt_ratio,
                em.debt_ratio,
                0.005,
                0.05,
            )
            .check_number(
                "indicator.current_ratio",
                "流动比率",
                official.current_ratio,
                em.current_ratio,
                0.005,
                0.05,
            )
            .check_number(
                "indicator.quick_ratio",
                "速动比率",
                official.quick_ratio,
                em.quick_ratio,
                0.005,
                0.05,
            )
            .check_number(
                "indicator.net_profit_yoy",
                "净利润同比增长率",
                official.net_profit_yoy,
                em.net_profit_yoy,
                0.005,
                0.05,
            )
            .check_number(
                "indicator.revenue",
                "营业总收入",
                official.revenue,
                em.revenue,
                0.001,
                10_000.0,
            )
            .check_number(
                "indicator.net_profit",
                "归母净利润",
                official.net_profit,
                em.net_profit,
                0.001,
                10_000.0,
            )
            .check_number(
                "indicator.revenue_yoy",
                "营业总收入同比增长率（按利润表计算）",
                official.revenue_yoy,
                em.revenue_yoy,
                0.005,
                0.05,
            )
            .note("净利润率（F017N）口径与东财不同，未直接比对；东财净利润率口径予以保留");
    } else {
        builder = builder.note("巨潮与东方财富主要指标无共同报告期，未做逐项比对");
    }

    for indicator in indicators.iter_mut() {
        let Some(official) = fin
            .indicators
            .iter()
            .find(|item| item.report_date == indicator.report_date)
        else {
            continue;
        };
        if official.eps.is_some() {
            indicator.eps = official.eps;
        }
        if official.bps.is_some() {
            indicator.bps = official.bps;
        }
        if official.roe.is_some() {
            indicator.roe = official.roe;
        }
        if official.gross_margin.is_some() {
            indicator.gross_margin = official.gross_margin;
        }
        if official.debt_ratio.is_some() {
            indicator.debt_ratio = official.debt_ratio;
        }
        if official.current_ratio.is_some() {
            indicator.current_ratio = official.current_ratio;
        }
        if official.quick_ratio.is_some() {
            indicator.quick_ratio = official.quick_ratio;
        }
        if official.net_profit_yoy.is_some() {
            indicator.net_profit_yoy = official.net_profit_yoy;
        }
        if official.revenue.is_some() {
            indicator.revenue = official.revenue;
        }
        if official.net_profit.is_some() {
            indicator.net_profit = official.net_profit;
        }
        if official.revenue_yoy.is_some() {
            indicator.revenue_yoy = official.revenue_yoy;
        }
        if indicator.report_name.is_empty() {
            indicator.report_name = official.report_name.clone();
        }
        if indicator.report_type.is_empty() {
            indicator.report_type = official.report_type.clone();
        }
    }
    for official in &fin.indicators {
        if indicators
            .iter()
            .any(|item| item.report_date == official.report_date)
        {
            continue;
        }
        indicators.push(FinancialIndicator {
            report_date: official.report_date.clone(),
            report_name: official.report_name.clone(),
            report_type: official.report_type.clone(),
            eps: official.eps,
            bps: official.bps,
            revenue: official.revenue,
            revenue_yoy: official.revenue_yoy,
            net_profit: official.net_profit,
            net_profit_yoy: official.net_profit_yoy,
            roe: official.roe,
            gross_margin: official.gross_margin,
            debt_ratio: official.debt_ratio,
            current_ratio: official.current_ratio,
            quick_ratio: official.quick_ratio,
            ..Default::default()
        });
    }
    indicators.sort_by(|a, b| b.report_date.cmp(&a.report_date));
    indicators.dedup_by(|a, b| a.report_date == b.report_date);
    indicators.truncate(8);
    builder
}

fn statement_values(
    kind: &str,
    fin: &CninfoFinancials,
    date: &str,
) -> Vec<(&'static str, &'static str, Option<f64>, bool)> {
    match kind {
        "income" => fin
            .income
            .get(date)
            .map(|row| income_values(row))
            .unwrap_or_default(),
        "balance" => fin
            .balance
            .get(date)
            .map(|row| balance_values(row))
            .unwrap_or_default(),
        "cashflow" => fin
            .cashflow
            .get(date)
            .map(|row| cashflow_values(row))
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn income_values(row: &CninfoIncome) -> Vec<(&'static str, &'static str, Option<f64>, bool)> {
    vec![
        ("TOTAL_OPERATE_INCOME", "营业总收入", row.total_operating_revenue, true),
        ("TOTAL_OPERATE_COST", "营业总成本", row.total_operating_cost, true),
        ("OPERATE_PROFIT", "营业利润", row.operating_profit, true),
        ("TOTAL_PROFIT", "利润总额", row.total_profit, false),
        ("INCOME_TAX", "所得税费用", row.income_tax, false),
        ("PARENT_NETPROFIT", "归属于母公司股东的净利润", row.parent_net_profit, true),
    ]
}

fn balance_values(row: &CninfoBalance) -> Vec<(&'static str, &'static str, Option<f64>, bool)> {
    vec![
        ("MONETARYFUNDS", "货币资金", row.monetary_funds, false),
        ("TOTAL_CURRENT_ASSETS", "流动资产合计", row.current_assets, true),
        ("TOTAL_NONCURRENT_ASSETS", "非流动资产合计", row.non_current_assets, false),
        ("TOTAL_ASSETS", "资产总计", row.total_assets, true),
        ("TOTAL_CURRENT_LIAB", "流动负债合计", row.current_liabilities, true),
        ("LONG_LOAN", "长期借款", row.long_loan, false),
        ("TOTAL_NONCURRENT_LIAB", "非流动负债合计", row.non_current_liabilities, false),
        ("TOTAL_LIABILITIES", "负债合计", row.total_liabilities, true),
        ("TOTAL_EQUITY", "所有者权益合计", row.total_equity, true),
    ]
}

fn cashflow_values(row: &CninfoCashflow) -> Vec<(&'static str, &'static str, Option<f64>, bool)> {
    vec![
        ("NETCASH_OPERATE", "经营活动产生的现金流量净额", row.net_operate, true),
        ("NETCASH_INVEST", "投资活动产生的现金流量净额", row.net_invest, true),
        ("NETCASH_FINANCE", "筹资活动产生的现金流量净额", row.net_finance, true),
    ]
}

fn apply_statements_merge(
    statements: &mut [StatementReport],
    fin: &CninfoFinancials,
    eastmoney_statements: &[StatementReport],
    mut builder: VerificationBuilder,
    synthesized: bool,
) -> (VerificationBuilder, bool) {
    if synthesized {
        builder = builder.note("财务报表为巨潮资讯官方摘要（东财明细不可用），未做逐项比对");
        return (builder, false);
    }
    if eastmoney_statements.is_empty() {
        return (builder, false);
    }
    let mut merged = false;
    for report in statements.iter_mut() {
        let Some(eastmoney_report) = eastmoney_statements.iter().find(|item| {
            item.kind == report.kind && item.report_date == report.report_date
        }) else {
            continue;
        };
        let values = statement_values(&report.kind, fin, &report.report_date);
        for (key, label, official_value, _) in values {
            let Some(official_value) = official_value else {
                continue;
            };
            if let Some(em_row) = eastmoney_report.rows.iter().find(|row| row.key == key) {
                builder = builder.check_number(
                    &format!("statement.{}.{}", report.kind, key),
                    &format!("{}·{}", report.title, label),
                    Some(official_value),
                    em_row.value,
                    0.001,
                    10_000.0,
                );
                merged = true;
            }
            if let Some(row) = report.rows.iter_mut().find(|row| row.key == key) {
                row.value = Some(official_value);
            }
        }
    }
    if merged {
        builder = builder.note("已使用巨潮官方财务报表摘要值覆盖对应科目");
    }
    (builder, merged)
}

fn report_name_for_date(date: &str) -> String {
    let suffix = match date.get(5..10) {
        Some("03-31") => "一季报",
        Some("06-30") => "中报",
        Some("09-30") => "三季报",
        Some("12-31") => "年报",
        _ => "报告",
    };
    format!("{}{}", &date[..4.min(date.len())], suffix)
}

fn synthesize_cninfo_statements(fin: &CninfoFinancials) -> Vec<StatementReport> {
    let mut reports = Vec::new();
    if let Some((date, row)) = fin.balance.iter().next_back() {
        let rows = build_synthetic_rows(balance_values(row));
        if !rows.is_empty() {
            reports.push(StatementReport {
                kind: "balance".to_string(),
                title: "资产负债表".to_string(),
                report_date: date.clone(),
                report_name: report_name_for_date(date),
                notice_date: String::new(),
                currency: "CNY".to_string(),
                org_type: String::new(),
                rows,
            });
        }
    }
    if let Some((date, row)) = fin.income.iter().next_back() {
        let rows = build_synthetic_rows(income_values(row));
        if !rows.is_empty() {
            reports.push(StatementReport {
                kind: "income".to_string(),
                title: "利润表".to_string(),
                report_date: date.clone(),
                report_name: report_name_for_date(date),
                notice_date: String::new(),
                currency: "CNY".to_string(),
                org_type: String::new(),
                rows,
            });
        }
    }
    if let Some((date, row)) = fin.cashflow.iter().next_back() {
        let rows = build_synthetic_rows(cashflow_values(row));
        if !rows.is_empty() {
            reports.push(StatementReport {
                kind: "cashflow".to_string(),
                title: "现金流量表".to_string(),
                report_date: date.clone(),
                report_name: report_name_for_date(date),
                notice_date: String::new(),
                currency: "CNY".to_string(),
                org_type: String::new(),
                rows,
            });
        }
    }
    reports
}

fn build_synthetic_rows(
    values: Vec<(&'static str, &'static str, Option<f64>, bool)>,
) -> Vec<StatementRow> {
    values
        .into_iter()
        .filter_map(|(key, label, value, highlight)| {
            value.map(|value| StatementRow {
                key: key.to_string(),
                label: label.to_string(),
                value: Some(value),
                yoy: None,
                highlight,
            })
        })
        .collect()
}

pub async fn fetch_company_person(
    http: &reqwest::Client,
    symbol_info: &SymbolInfo,
    symbol: &str,
    name: &str,
) -> Result<CompanyPerson, String> {
    if symbol_info.market != Market::AShare {
        return Err("公司情况目前仅支持A股（sh / sz / bj）".to_string());
    }
    let name = name.trim();
    if name.is_empty() {
        return Err("缺少人员姓名".to_string());
    }
    let Some((_, secucode)) = eastmoney_secucode(symbol_info) else {
        return Err("无法解析该股票的东方财富代码".to_string());
    };
    let Some((code_part, market_part)) = secucode.split_once('.') else {
        return Err("无法解析该股票的东方财富代码".to_string());
    };
    let em_code = format!("{market_part}{code_part}");

    let management_url = format!("{MANAGEMENT_URL}?code={em_code}");
    let current_filter = format!("(SECUCODE=\"{secucode}\")");
    let mana_current_url = datacenter_mana_url(&current_filter, 50);
    let (management_res, mana_current_res, cninfo_exec_res) = tokio::join!(
        fetch_json(http, &management_url),
        fetch_json(http, &mana_current_url),
        cninfo::fetch_cninfo_executives(http, symbol_info),
    );
    let mut warnings = Vec::new();
    let (cninfo_execs, cninfo_exec_error) = match cninfo_exec_res {
        Ok(list) => (list, None),
        Err(error) => {
            warnings.push(format!("巨潮高管名录获取失败：{error}"));
            (Vec::new(), Some(error))
        }
    };
    let mut management_error = None;
    let management = match management_res {
        Ok(value) => value,
        Err(error) => {
            management_error = Some(error);
            Value::Null
        }
    };
    let mana_rows = match mana_current_res {
        Ok(value) => match datacenter_rows(&value) {
            Ok(rows) => rows,
            Err(error) => {
                warnings.push(format!("高管详细资料获取失败：{error}"));
                Vec::new()
            }
        },
        Err(error) => {
            warnings.push(format!("高管详细资料获取失败：{error}"));
            Vec::new()
        }
    };

    let gglb_rows = management
        .get("gglb")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let person_row = find_person_row(&gglb_rows, name);
    let mana_row = find_person_row(&mana_rows, name);
    let target_base = person_base_name(name);
    let cninfo_person = cninfo_execs
        .iter()
        .find(|item| names_match(&item.name, name, &target_base));
    if person_row.is_none() && mana_row.is_none() && cninfo_person.is_none() {
        if let Some(error) = management_error {
            return Err(format!("高管信息获取失败：{error}"));
        }
        return Err(format!("未找到 {name} 的任职信息"));
    }
    let person_code = first_text(&[person_row, mana_row], "PERSON_CODE");

    let mut related = Vec::new();
    if !person_code.is_empty() {
        let related_filter = format!("(PERSON_CODE=\"{person_code}\")");
        let related_url = datacenter_mana_url(&related_filter, 100);
        match fetch_json(http, &related_url).await {
            Ok(value) => match datacenter_rows(&value) {
                Ok(rows) => related = parse_related_companies(&rows, &person_code, symbol),
                Err(error) => warnings.push(format!("关联公司获取失败：{error}")),
            },
            Err(error) => warnings.push(format!("关联公司获取失败：{error}")),
        }
    }

    let em_positions = split_person_positions(&first_text(&[person_row, mana_row], "POSITION"));
    let em_sex = first_text(&[person_row, mana_row], "SEX");
    let em_birth_year = first_i64(&[mana_row, person_row], "BIRTH_YEAR");
    let em_education = first_text(&[person_row, mana_row], "HIGH_DEGREE");
    let em_hold_num = first_f64(&[person_row, mana_row], "HOLD_NUM");

    let official_positions = cninfo_person
        .map(|item| item.positions.clone())
        .unwrap_or_default();
    let positions = if official_positions.is_empty() {
        em_positions.clone()
    } else {
        official_positions.clone()
    };
    let incumbent_time = first_text(&[person_row, mana_row], "INCUMBENT_TIME");
    if !related.iter().any(|item| item.is_current) {
        let mut current_name = first_text(&[mana_row, person_row], "SECURITY_NAME_ABBR");
        if current_name.is_empty() {
            current_name = symbol.to_string();
        }
        related.insert(
            0,
            PersonCompany {
                symbol: symbol.to_string(),
                code: code_part.to_string(),
                name: current_name,
                position: positions.join("、"),
                incumbent_time: incumbent_time.clone(),
                is_current: true,
            },
        );
    }

    let mut incumbent_date: String = first_text(&[mana_row], "INCUMBENT_DATE")
        .chars()
        .take(10)
        .collect();
    if incumbent_date.is_empty() {
        let prefix: String = incumbent_time.chars().take(10).collect();
        if prefix.len() == 10 && prefix.as_bytes().get(4) == Some(&b'-') {
            incumbent_date = prefix;
        }
    }
    let report_date: String = first_text(&[mana_row], "REPORT_DATE")
        .chars()
        .take(10)
        .collect();
    let resume = collapse_ws(&first_text(&[person_row, mana_row], "RESUME"));
    let em_has_person = person_row.is_some() || mana_row.is_some();
    let (source, verification) = if let Some(official) = cninfo_person {
        let mut builder = VerificationBuilder::new("巨潮资讯（官方高管名录）", "东方财富 F10", true)
            .primary(true, "已返回现任高管名录")
            .secondary(
                em_has_person,
                "交叉校验",
                if em_has_person {
                    "已返回高管资料"
                } else {
                    "东方财富高管资料不可用"
                },
            );
        if em_has_person {
            if !official.sex.is_empty() {
                builder = builder.check_text(
                    "person.sex",
                    "性别",
                    &official.sex,
                    &em_sex,
                    false,
                );
            }
            if let Some(birth_year) = official.birth_year {
                builder = builder.check_number(
                    "person.birth_year",
                    "出生年份",
                    Some(birth_year as f64),
                    em_birth_year.map(|value| value as f64),
                    0.0,
                    0.0,
                );
            }
            if !official.education.is_empty() {
                builder = builder.check_text(
                    "person.education",
                    "学历",
                    &official.education,
                    &em_education,
                    true,
                );
            }
            if !official_positions.is_empty() && !em_positions.is_empty() {
                let shared: Vec<String> = official_positions
                    .iter()
                    .filter(|position| {
                        let normalized = normalize_text(position);
                        em_positions.iter().any(|other| {
                            let other_normalized = normalize_text(other);
                            !normalized.is_empty()
                                && (normalized == other_normalized
                                    || normalized.contains(&other_normalized)
                                    || other_normalized.contains(&normalized))
                        })
                    })
                    .cloned()
                    .collect();
                let overlap = !shared.is_empty();
                builder = builder.add_check(FieldCheck {
                    field: "person.positions".to_string(),
                    label: "职务".to_string(),
                    primary: official_positions.join("、"),
                    secondary: em_positions.join("、"),
                    status: if overlap { "match" } else { "mismatch" }.to_string(),
                    detail: if overlap {
                        format!("共同职务: {}", shared.join("、"))
                    } else {
                        "两源职务名称无重叠，可能为披露口径差异".to_string()
                    },
                });
            }
        }
        if !em_has_person {
            builder = builder.fallback("东方财富高管资料不可用，已降级至巨潮资讯高管名录");
        }
        let source = if em_has_person {
            "巨潮资讯（高管名录）+ 东方财富 F10".to_string()
        } else {
            "巨潮资讯（高管名录）".to_string()
        };
        (source, Some(builder.finish()))
    } else {
        let message = match cninfo_exec_error {
            Some(error) => error,
            None => "官方高管名录未匹配到该人员".to_string(),
        };
        let builder = VerificationBuilder::new("东方财富 F10", "巨潮资讯（官方高管名录）", false)
            .primary(true, "已返回高管资料")
            .secondary(false, "官方校验", message);
        ("东方财富 F10".to_string(), Some(builder.finish()))
    };

    let official_sex = cninfo_person
        .map(|item| item.sex.clone())
        .filter(|value| !value.is_empty());
    let official_birth_year = cninfo_person.and_then(|item| item.birth_year);
    let official_education = cninfo_person
        .map(|item| item.education.clone())
        .filter(|value| !value.is_empty());
    let official_hold_num = cninfo_person.and_then(|item| item.hold_num);

    Ok(CompanyPerson {
        name: or_text(
            cninfo_person
                .map(|item| item.name.clone())
                .unwrap_or_default(),
            &or_text(first_text(&[person_row, mana_row], "PERSON_NAME"), name),
        ),
        person_code,
        sex: official_sex.unwrap_or(em_sex),
        age: first_i64(&[person_row, mana_row], "AGE"),
        birth_year: official_birth_year.or(em_birth_year),
        education: official_education.unwrap_or(em_education),
        nationality: first_text(&[mana_row, person_row], "NATIONALITY"),
        positions,
        incumbent_time,
        incumbent_date,
        report_date,
        salary: first_f64(&[person_row, mana_row], "SALARY"),
        hold_num: official_hold_num.or(em_hold_num),
        hold_ratio: first_f64(&[mana_row, person_row], "HOLD_RATIO"),
        resume,
        related_companies: related,
        share_changes: parse_person_share_changes(&management, name),
        warnings,
        source,
        fetched_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        verification,
    })
}

fn datacenter_mana_url(filter: &str, page_size: usize) -> String {
    format!(
        "{MANAINTRO_URL}?reportName=RPT_F10_ORGINFO_MANAINTRO&columns=ALL&quoteColumns=&filter={}&pageNumber=1&pageSize={page_size}&sortTypes=&sortColumns=&source=HSF10&client=PC",
        url_encode_component(filter)
    )
}

fn datacenter_rows(value: &Value) -> Result<Vec<Value>, String> {
    if value.get("success").and_then(Value::as_bool) == Some(false) {
        return Err(value
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("数据中心接口返回失败")
            .to_string());
    }
    Ok(value
        .get("result")
        .and_then(|result| result.get("data"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

fn url_encode_component(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len() * 3);
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char)
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

fn scalar_text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(value_as_string)
        .map(|text| text.trim().to_string())
        .unwrap_or_default()
}

fn first_text(rows: &[Option<&Value>], key: &str) -> String {
    for row in rows.iter().filter_map(|row| *row) {
        let text = scalar_text(row, key);
        if !text.is_empty() {
            return text;
        }
    }
    String::new()
}

fn first_f64(rows: &[Option<&Value>], key: &str) -> Option<f64> {
    rows.iter()
        .filter_map(|row| *row)
        .find_map(|row| row.get(key).and_then(value_as_f64))
}

fn first_i64(rows: &[Option<&Value>], key: &str) -> Option<i64> {
    rows.iter()
        .filter_map(|row| *row)
        .find_map(|row| row.get(key).and_then(value_as_i64))
}

fn value_as_i64(value: &Value) -> Option<i64> {
    value_as_f64(value).map(|number| number.round() as i64)
}

fn person_base_name(name: &str) -> String {
    let mut base = String::new();
    let mut depth = 0usize;
    for ch in name.trim().chars() {
        match ch {
            '(' | '（' => depth += 1,
            ')' | '）' => depth = depth.saturating_sub(1),
            _ if depth == 0 => base.push(ch),
            _ => {}
        }
    }
    base.split_whitespace().collect::<String>()
}

fn names_match(candidate: &str, target: &str, target_base: &str) -> bool {
    let candidate = candidate.trim();
    if candidate.is_empty() {
        return false;
    }
    if candidate == target.trim() {
        return true;
    }
    !target_base.is_empty() && person_base_name(candidate) == target_base
}

fn find_person_row<'a>(rows: &'a [Value], name: &str) -> Option<&'a Value> {
    let target = name.trim();
    let target_base = person_base_name(target);
    rows.iter()
        .find(|row| names_match(&scalar_text(row, "PERSON_NAME"), target, &target_base))
}

fn split_person_positions(raw: &str) -> Vec<String> {
    raw.split([',', '，', '、', ';', '；'])
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .map(ToString::to_string)
        .collect()
}

fn secucode_to_symbol(secucode: &str) -> Option<String> {
    let (code, market) = secucode.trim().split_once('.')?;
    if code.len() != 6 || !code.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    let prefix = match market.trim().to_ascii_uppercase().as_str() {
        "SH" => "sh",
        "SZ" => "sz",
        "BJ" => "bj",
        _ => return None,
    };
    Some(format!("{prefix}{code}"))
}

fn parse_related_companies(
    rows: &[Value],
    person_code: &str,
    current_symbol: &str,
) -> Vec<PersonCompany> {
    let mut seen = HashSet::new();
    let mut companies = Vec::new();
    for row in rows {
        let code = scalar_text(row, "PERSON_CODE");
        if !person_code.is_empty() && !code.is_empty() && code != person_code {
            continue;
        }
        let secucode = scalar_text(row, "SECUCODE");
        let Some(symbol) = secucode_to_symbol(&secucode) else {
            continue;
        };
        if !seen.insert(symbol.clone()) {
            continue;
        }
        let raw_code = secucode.split('.').next().unwrap_or_default().to_string();
        let mut company_name = scalar_text(row, "SECURITY_NAME_ABBR");
        if company_name.is_empty() {
            company_name = raw_code.clone();
        }
        companies.push(PersonCompany {
            is_current: symbol == current_symbol,
            symbol,
            code: raw_code,
            name: company_name,
            position: scalar_text(row, "POSITION"),
            incumbent_time: scalar_text(row, "INCUMBENT_TIME"),
        });
    }
    companies.sort_by(|a, b| {
        b.is_current
            .cmp(&a.is_current)
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
    companies
}

fn parse_person_share_changes(management: &Value, name: &str) -> Vec<PersonShareChange> {
    let target = name.trim();
    let target_base = person_base_name(target);
    let mut changes: Vec<PersonShareChange> = management
        .get("cgbd")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|row| {
                    let executive_name = scalar_text(row, "EXECUTIVE_NAME");
                    let holder_name = scalar_text(row, "HOLDER_NAME");
                    let exec_matches = names_match(&executive_name, target, &target_base);
                    let holder_matches = names_match(&holder_name, target, &target_base);
                    if !exec_matches && !holder_matches {
                        return None;
                    }
                    let relation = scalar_text(row, "EXECUTIVE_RELATION");
                    Some(PersonShareChange {
                        date: short_date(row.get("END_DATE")),
                        holder_name: if holder_name.is_empty() {
                            executive_name
                        } else {
                            holder_name
                        },
                        relation: if relation.is_empty() && exec_matches {
                            "本人".to_string()
                        } else {
                            relation
                        },
                        change_num: row.get("CHANGE_NUM").and_then(value_as_f64),
                        avg_price: row.get("AVERAGE_PRICE").and_then(value_as_f64),
                        after_hold_num: row.get("CHANGE_AFTER_HOLDNUM").and_then(value_as_f64),
                        trade_way: scalar_text(row, "TRADE_WAY"),
                        position: scalar_text(row, "POSITION"),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    changes.sort_by(|a, b| b.date.cmp(&a.date));
    changes
}

async fn fetch_json(http: &reqwest::Client, url: &str) -> Result<Value, String> {
    let response = http
        .get(url)
        .header(REFERER, EMWEB_REFERER)
        .header(ACCEPT_ENCODING, "gzip, identity")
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
    let decoded = if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut decoder = GzDecoder::new(bytes.as_ref());
        let mut output = Vec::new();
        decoder
            .read_to_end(&mut output)
            .map_err(|error| format!("解压响应失败: {error}"))?;
        output
    } else {
        bytes.to_vec()
    };
    let text = decode_eastmoney_text(&decoded);
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|error| format!("解析数据失败: {error}"))
}

async fn fetch_statement(
    http: &reqwest::Client,
    kind: StatementKind,
    em_code: &str,
    company_kind: CompanyKind,
    date: &str,
) -> Result<StatementReport, String> {
    let url = format!(
        "{FINANCE_URL}/{}AjaxNew?companyType={}&reportDateType=0&reportType=1&dates={date}&code={em_code}",
        kind.endpoint(),
        company_kind.api_code()
    );
    let value = fetch_json(http, &url)
        .await
        .map_err(|error| format!("{}：{error}", kind.title()))?;
    parse_statement(kind, &value, company_kind)
}

fn parse_profile(
    survey: &Value,
    em_code: &str,
    symbol: &str,
    main_business: &str,
) -> CompanyProfile {
    let null = Value::Null;
    let basic = survey
        .get("jbzl")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .unwrap_or(&null);
    let issue = survey
        .get("fxxg")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .unwrap_or(&null);
    let fallback_code: String = em_code
        .trim_start_matches(|character: char| character.is_ascii_alphabetic())
        .to_string();
    let business_scope = text_field(basic, "BUSINESS_SCOPE");
    let resolved_main = if main_business.trim().is_empty() {
        business_scope.clone()
    } else {
        main_business.trim().to_string()
    };
    CompanyProfile {
        code: or_text(text_field(basic, "SECURITY_CODE"), &fallback_code),
        name: or_text(text_field(basic, "SECURITY_NAME_ABBR"), symbol),
        full_name: text_field(basic, "ORG_NAME"),
        name_en: text_field(basic, "ORG_NAME_EN"),
        former_name: text_field(basic, "FORMERNAME"),
        security_type: text_field(basic, "SECURITY_TYPE"),
        trade_market: text_field(basic, "TRADE_MARKET"),
        industry: text_field(basic, "EM2016"),
        industry_csrc: text_field(basic, "INDUSTRYCSRC1"),
        province: text_field(basic, "PROVINCE"),
        address: text_field(basic, "ADDRESS"),
        reg_address: text_field(basic, "REG_ADDRESS"),
        website: text_field(basic, "ORG_WEB"),
        email: text_field(basic, "ORG_EMAIL"),
        tel: text_field(basic, "ORG_TEL"),
        fax: text_field(basic, "ORG_FAX"),
        postcode: text_field(basic, "ADDRESS_POSTCODE"),
        reg_num: text_field(basic, "REG_NUM"),
        chairman: text_field(basic, "CHAIRMAN"),
        president: text_field(basic, "PRESIDENT"),
        secretary: text_field(basic, "SECRETARY"),
        legal_person: text_field(basic, "LEGAL_PERSON"),
        reg_capital: basic.get("REG_CAPITAL").and_then(value_as_f64),
        emp_num: basic.get("EMP_NUM").and_then(value_as_f64),
        found_date: short_date(issue.get("FOUND_DATE")),
        listing_date: short_date(issue.get("LISTING_DATE")),
        issue_price: issue.get("ISSUE_PRICE").and_then(value_as_f64),
        total_issue_num: issue.get("TOTAL_ISSUE_NUM").and_then(value_as_f64),
        net_raise_funds: issue.get("NET_RAISE_FUNDS").and_then(value_as_f64),
        law_firm: text_field(basic, "LAW_FIRM"),
        account_firm: text_field(basic, "ACCOUNTFIRM_NAME"),
        org_profile: collapse_ws(&text_field(basic, "ORG_PROFILE")),
        business_scope,
        main_business: resolved_main,
    }
}

fn parse_indicators(value: &Value) -> Vec<FinancialIndicator> {
    let Some(items) = value.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut result: Vec<FinancialIndicator> = items
        .iter()
        .map(parse_indicator)
        .filter(|item| !item.report_date.is_empty())
        .collect();
    result.sort_by(|a, b| b.report_date.cmp(&a.report_date));
    result.dedup_by(|a, b| a.report_date == b.report_date);
    result.truncate(8);
    result
}

fn parse_indicator(item: &Value) -> FinancialIndicator {
    let number = |key: &str| item.get(key).and_then(value_as_f64);
    FinancialIndicator {
        report_date: short_date(item.get("REPORT_DATE")),
        report_name: text_field(item, "REPORT_DATE_NAME"),
        report_type: text_field(item, "REPORT_TYPE"),
        notice_date: short_date(item.get("NOTICE_DATE")),
        org_type: text_field(item, "ORG_TYPE"),
        eps: number("EPSJB"),
        bps: number("BPS"),
        revenue: number("TOTALOPERATEREVE"),
        revenue_yoy: number("TOTALOPERATEREVETZ"),
        net_profit: number("PARENTNETPROFIT"),
        net_profit_yoy: number("PARENTNETPROFITTZ"),
        deducted_net_profit: number("KCFJCXSYJLR"),
        deducted_net_profit_yoy: number("KCFJCXSYJLRTZ"),
        roe: number("ROEJQ"),
        roe_deducted: number("ROEKCJQ"),
        gross_margin: number("XSMLL"),
        net_margin: number("XSJLL"),
        debt_ratio: number("ZCFZL"),
        operating_cashflow_per_share: number("MGJYXJJE"),
        operating_cashflow_ps_yoy: number("MGJYXJJETZ"),
        roic: number("ROIC"),
        current_ratio: number("LD"),
        quick_ratio: number("SD"),
    }
}

fn parse_business(value: &Value) -> ParsedBusiness {
    let scope = value
        .get("zyfw")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .map(|item| collapse_ws(&text_field(item, "BUSINESS_SCOPE")))
        .unwrap_or_default();

    let mut segments = Vec::new();
    if let Some(items) = value.get("zygcfx").and_then(Value::as_array) {
        let latest_date = items
            .iter()
            .filter_map(|item| {
                item.get("REPORT_DATE")
                    .and_then(Value::as_str)
                    .map(short_date_str)
            })
            .filter(|date| !date.is_empty())
            .max()
            .unwrap_or_default();
        if !latest_date.is_empty() {
            let mut grouped: Vec<(String, Vec<BusinessItem>)> = Vec::new();
            for item in items {
                let item_date = item
                    .get("REPORT_DATE")
                    .and_then(Value::as_str)
                    .map(short_date_str)
                    .unwrap_or_default();
                if item_date != latest_date {
                    continue;
                }
                let name = text_field(item, "ITEM_NAME");
                if name.is_empty() {
                    continue;
                }
                let kind = text_field(item, "MAINOP_TYPE");
                let entry = BusinessItem {
                    name,
                    income: item.get("MAIN_BUSINESS_INCOME").and_then(value_as_f64),
                    ratio: item
                        .get("MBI_RATIO")
                        .and_then(value_as_f64)
                        .map(|value| value * 100.0),
                    cost: item.get("MAIN_BUSINESS_COST").and_then(value_as_f64),
                    profit: item.get("MAIN_BUSINESS_RPOFIT").and_then(value_as_f64),
                    gross_margin: item
                        .get("GROSS_RPOFIT_RATIO")
                        .and_then(value_as_f64)
                        .map(|value| value * 100.0),
                };
                match grouped.iter_mut().find(|(key, _)| *key == kind) {
                    Some((_, list)) => list.push(entry),
                    None => grouped.push((kind, vec![entry])),
                }
            }
            grouped.sort_by(|a, b| business_kind_order(&a.0).cmp(&business_kind_order(&b.0)));
            for (kind, mut list) in grouped {
                list.sort_by(|a, b| {
                    b.ratio
                        .partial_cmp(&a.ratio)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| {
                            b.income
                                .partial_cmp(&a.income)
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                });
                list.truncate(12);
                if list.is_empty() {
                    continue;
                }
                segments.push(BusinessSegment {
                    kind_label: business_kind_label(&kind).to_string(),
                    kind,
                    report_date: latest_date.clone(),
                    items: list,
                });
            }
        }
    }

    let review = value
        .get("jyps")
        .and_then(Value::as_array)
        .and_then(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let content = collapse_ws(&text_field(item, "BUSINESS_REVIEW"));
                    if content.is_empty() {
                        return None;
                    }
                    let report_date = short_date(item.get("REPORT_DATE"));
                    Some(BusinessReview {
                        report_date,
                        content,
                    })
                })
                .max_by(|a, b| a.report_date.cmp(&b.report_date))
        });

    ParsedBusiness {
        scope,
        segments,
        review,
    }
}

fn parse_statement(
    kind: StatementKind,
    value: &Value,
    company_kind: CompanyKind,
) -> Result<StatementReport, String> {
    let row = value
        .get("data")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .ok_or_else(|| format!("{}：接口未返回报表数据", kind.title()))?;
    let object = row
        .as_object()
        .ok_or_else(|| format!("{}：报表数据格式异常", kind.title()))?;
    let rows = build_statement_rows(kind, company_kind, object);
    if rows.is_empty() {
        return Err(format!("{}：暂无可用报表项目", kind.title()));
    }
    Ok(StatementReport {
        kind: kind.key().to_string(),
        title: kind.title().to_string(),
        report_date: short_date(row.get("REPORT_DATE")),
        report_name: text_field(row, "REPORT_DATE_NAME"),
        notice_date: short_date(row.get("NOTICE_DATE")),
        currency: text_field(row, "CURRENCY"),
        org_type: text_field(row, "ORG_TYPE"),
        rows,
    })
}

fn build_statement_rows(
    kind: StatementKind,
    company_kind: CompanyKind,
    row: &Map<String, Value>,
) -> Vec<StatementRow> {
    let defs = statement_defs(kind, company_kind);
    let mut rows = Vec::new();
    for (key, label, highlight) in defs {
        if let Some(value) = row.get(*key).and_then(value_as_f64) {
            rows.push(StatementRow {
                key: (*key).to_string(),
                label: (*label).to_string(),
                value: Some(value),
                yoy: row
                    .get(&format!("{key}_YOY"))
                    .and_then(value_as_f64),
                highlight: *highlight,
            });
        }
    }
    if rows.is_empty() {
        for (key, value) in row {
            if key.ends_with("_YOY")
                || key.ends_with("_BALANCE")
                || matches!(
                    key.as_str(),
                    "SECUCODE"
                        | "SECURITY_CODE"
                        | "SECURITY_NAME_ABBR"
                        | "ORG_CODE"
                        | "ORG_TYPE"
                        | "REPORT_DATE"
                        | "REPORT_TYPE"
                        | "REPORT_DATE_NAME"
                        | "SECURITY_TYPE_CODE"
                        | "NOTICE_DATE"
                        | "UPDATE_DATE"
                        | "CURRENCY"
                        | "OPINION_TYPE"
                        | "OSOPINION_TYPE"
                        | "LISTING_STATE"
                )
            {
                continue;
            }
            if let Some(number) = value_as_f64(value) {
                rows.push(StatementRow {
                    key: key.clone(),
                    label: key.clone(),
                    value: Some(number),
                    yoy: row
                        .get(&format!("{key}_YOY"))
                        .and_then(value_as_f64),
                    highlight: false,
                });
            }
            if rows.len() >= 40 {
                break;
            }
        }
    }
    rows
}

const GENERAL_BALANCE: &[(&str, &str, bool)] = &[
    ("MONETARYFUNDS", "货币资金", false),
    ("ACCOUNTS_RECE", "应收账款", false),
    ("INVENTORY", "存货", false),
    ("TOTAL_CURRENT_ASSETS", "流动资产合计", true),
    ("FIXED_ASSET", "固定资产", false),
    ("CIP", "在建工程", false),
    ("INTANGIBLE_ASSET", "无形资产", false),
    ("GOODWILL", "商誉", true),
    ("TOTAL_NONCURRENT_ASSETS", "非流动资产合计", false),
    ("TOTAL_ASSETS", "资产总计", true),
    ("SHORT_LOAN", "短期借款", false),
    ("ACCOUNTS_PAYABLE", "应付账款", false),
    ("CONTRACT_LIAB", "合同负债", false),
    ("TOTAL_CURRENT_LIAB", "流动负债合计", true),
    ("LONG_LOAN", "长期借款", false),
    ("BOND_PAYABLE", "应付债券", false),
    ("TOTAL_NONCURRENT_LIAB", "非流动负债合计", false),
    ("TOTAL_LIABILITIES", "负债合计", true),
    ("TOTAL_PARENT_EQUITY", "归属于母公司股东权益合计", true),
    ("TOTAL_EQUITY", "所有者权益合计", true),
];

const GENERAL_INCOME: &[(&str, &str, bool)] = &[
    ("TOTAL_OPERATE_INCOME", "营业总收入", true),
    ("OPERATE_INCOME", "营业收入", false),
    ("OPERATE_COST", "营业成本", false),
    ("TOTAL_OPERATE_COST", "营业总成本", true),
    ("SALE_EXPENSE", "销售费用", false),
    ("MANAGE_EXPENSE", "管理费用", false),
    ("RESEARCH_EXPENSE", "研发费用", false),
    ("FINANCE_EXPENSE", "财务费用", false),
    ("OPERATE_PROFIT", "营业利润", true),
    ("TOTAL_PROFIT", "利润总额", false),
    ("INCOME_TAX", "所得税费用", false),
    ("NETPROFIT", "净利润", true),
    ("PARENT_NETPROFIT", "归属于母公司股东的净利润", true),
    ("DEDUCT_PARENT_NETPROFIT", "扣除非经常性损益后的净利润", true),
    ("BASIC_EPS", "基本每股收益（元）", false),
];

const GENERAL_CASHFLOW: &[(&str, &str, bool)] = &[
    ("SALES_SERVICES", "销售商品、提供劳务收到的现金", true),
    ("TOTAL_OPERATE_INFLOW", "经营活动现金流入小计", false),
    ("TOTAL_OPERATE_OUTFLOW", "经营活动现金流出小计", false),
    ("NETCASH_OPERATE", "经营活动产生的现金流量净额", true),
    ("TOTAL_INVEST_INFLOW", "投资活动现金流入小计", false),
    ("TOTAL_INVEST_OUTFLOW", "投资活动现金流出小计", false),
    ("NETCASH_INVEST", "投资活动产生的现金流量净额", true),
    ("TOTAL_FINANCE_INFLOW", "筹资活动现金流入小计", false),
    ("TOTAL_FINANCE_OUTFLOW", "筹资活动现金流出小计", false),
    ("NETCASH_FINANCE", "筹资活动产生的现金流量净额", true),
    ("CCE_ADD", "现金及现金等价物净增加额", true),
    ("END_CCE", "期末现金及现金等价物余额", false),
];

const BANK_BALANCE: &[(&str, &str, bool)] = &[
    ("CASH_DEPOSIT_PBC", "现金及存放中央银行款项", false),
    ("DEPOSIT_INTERBANK", "存放同业款项", false),
    ("LOAN_ADVANCE", "发放贷款和垫款", true),
    ("CREDITOR_INVEST", "债权投资", false),
    ("TRADE_FINASSET_NOTFVTPL", "交易性金融资产", false),
    ("TOTAL_ASSETS", "资产总计", true),
    ("ACCEPT_DEPOSIT", "吸收存款", true),
    ("BORROW_FUND", "向中央银行借款", false),
    ("IOFI_DEPOSIT", "同业及其他金融机构存放款项", false),
    ("BOND_PAYABLE", "应付债券", false),
    ("TOTAL_LIABILITIES", "负债合计", true),
    ("TOTAL_PARENT_EQUITY", "归属于母公司股东权益合计", true),
    ("TOTAL_EQUITY", "所有者权益合计", true),
];

const BANK_INCOME: &[(&str, &str, bool)] = &[
    ("OPERATE_INCOME", "营业收入", true),
    ("INTEREST_NI", "利息净收入", true),
    ("INTEREST_INCOME", "利息收入", false),
    ("INTEREST_EXPENSE", "利息支出", false),
    ("FEE_COMMISSION_NI", "手续费及佣金净收入", true),
    ("FEE_COMMISSION_INCOME", "手续费及佣金收入", false),
    ("INVEST_INCOME", "投资收益", false),
    ("FAIRVALUE_CHANGE_INCOME", "公允价值变动收益", false),
    ("OPERATE_EXPENSE", "营业支出", true),
    ("BUSINESS_MANAGE_EXPENSE", "业务及管理费", false),
    ("CREDIT_IMPAIRMENT_LOSS", "信用减值损失", true),
    ("OPERATE_PROFIT", "营业利润", true),
    ("TOTAL_PROFIT", "利润总额", false),
    ("INCOME_TAX", "所得税费用", false),
    ("NETPROFIT", "净利润", true),
    ("PARENT_NETPROFIT", "归属于母公司股东的净利润", true),
    ("DEDUCT_PARENT_NETPROFIT", "扣除非经常性损益后的净利润", true),
    ("BASIC_EPS", "基本每股收益（元）", false),
];

const BANK_CASHFLOW: &[(&str, &str, bool)] = &[
    ("DEPOSIT_IOFI_OTHER", "客户存款和同业存放款项净增加额", false),
    ("LOAN_ADVANCE_ADD", "发放贷款和垫款净增加额", false),
    ("RECEIVE_INTEREST_COMMISSION", "收取利息、手续费及佣金的现金", true),
    ("TOTAL_OPERATE_INFLOW", "经营活动现金流入小计", false),
    ("TOTAL_OPERATE_OUTFLOW", "经营活动现金流出小计", false),
    ("NETCASH_OPERATE", "经营活动产生的现金流量净额", true),
    ("TOTAL_INVEST_INFLOW", "投资活动现金流入小计", false),
    ("TOTAL_INVEST_OUTFLOW", "投资活动现金流出小计", false),
    ("NETCASH_INVEST", "投资活动产生的现金流量净额", true),
    ("ISSUE_BOND", "发行债券收到的现金", false),
    ("TOTAL_FINANCE_INFLOW", "筹资活动现金流入小计", false),
    ("TOTAL_FINANCE_OUTFLOW", "筹资活动现金流出小计", false),
    ("NETCASH_FINANCE", "筹资活动产生的现金流量净额", true),
    ("CCE_ADD", "现金及现金等价物净增加额", true),
    ("END_CCE", "期末现金及现金等价物余额", false),
];

const INSURANCE_BALANCE: &[(&str, &str, bool)] = &[
    ("MONETARYFUNDS", "货币资金", false),
    ("FVTPL_FINASSET", "交易性金融资产", false),
    ("CREDITOR_INVEST", "债权投资", false),
    ("LOAN_ADVANCE", "发放贷款和垫款", false),
    ("TOTAL_ASSETS", "资产总计", true),
    ("ACCEPT_DEPOSIT", "吸收存款", false),
    ("BOND_PAYABLE", "应付债券", false),
    ("TOTAL_LIABILITIES", "负债合计", true),
    ("TOTAL_PARENT_EQUITY", "归属于母公司股东权益合计", true),
    ("TOTAL_EQUITY", "所有者权益合计", true),
];

const INSURANCE_INCOME: &[(&str, &str, bool)] = &[
    ("OPERATE_INCOME", "营业收入", true),
    ("EARNED_PREMIUM", "已赚保费", true),
    ("INSURANCE_INCOME", "保险业务收入", false),
    ("BANK_INTEREST_NI", "银行利息净收入", false),
    ("INVEST_INCOME", "投资收益", false),
    ("FAIRVALUE_CHANGE", "公允价值变动收益", false),
    ("OPERATE_EXPENSE", "营业支出", true),
    ("BUSINESS_MANAGE_EXPENSE", "业务及管理费", false),
    ("OPERATE_PROFIT", "营业利润", true),
    ("TOTAL_PROFIT", "利润总额", false),
    ("INCOME_TAX", "所得税费用", false),
    ("NETPROFIT", "净利润", true),
    ("PARENT_NETPROFIT", "归属于母公司股东的净利润", true),
    ("DEDUCT_PARENT_NETPROFIT", "扣除非经常性损益后的净利润", true),
    ("BASIC_EPS", "基本每股收益（元）", false),
];

const INSURANCE_CASHFLOW: &[(&str, &str, bool)] = &[
    ("RECEIVE_INTEREST_COMMISSION", "收到利息、手续费及佣金的现金", true),
    ("TOTAL_OPERATE_INFLOW", "经营活动现金流入小计", false),
    ("TOTAL_OPERATE_OUTFLOW", "经营活动现金流出小计", false),
    ("NETCASH_OPERATE", "经营活动产生的现金流量净额", true),
    ("WITHDRAW_INVEST", "收回投资收到的现金", false),
    ("TOTAL_INVEST_INFLOW", "投资活动现金流入小计", false),
    ("TOTAL_INVEST_OUTFLOW", "投资活动现金流出小计", false),
    ("NETCASH_INVEST", "投资活动产生的现金流量净额", true),
    ("TOTAL_FINANCE_INFLOW", "筹资活动现金流入小计", false),
    ("TOTAL_FINANCE_OUTFLOW", "筹资活动现金流出小计", false),
    ("NETCASH_FINANCE", "筹资活动产生的现金流量净额", true),
    ("CCE_ADD", "现金及现金等价物净增加额", true),
    ("END_CCE", "期末现金及现金等价物余额", false),
];

const SECURITIES_BALANCE: &[(&str, &str, bool)] = &[
    ("MONETARYFUNDS", "货币资金", false),
    ("CUSTOMER_DEPOSIT", "客户资金存款", false),
    ("FVTPL_FINASSET", "交易性金融资产", false),
    ("BUY_RESALE_FINASSET", "买入返售金融资产", false),
    ("TOTAL_ASSETS", "资产总计", true),
    ("SHORT_LOAN", "短期借款", false),
    ("SELL_REPO_FINASSET", "卖出回购金融资产款", false),
    ("ACCOUNTS_PAYABLE", "应付账款", false),
    ("BOND_PAYABLE", "应付债券", false),
    ("TOTAL_LIABILITIES", "负债合计", true),
    ("TOTAL_PARENT_EQUITY", "归属于母公司股东权益合计", true),
    ("TOTAL_EQUITY", "所有者权益合计", true),
];

const SECURITIES_INCOME: &[(&str, &str, bool)] = &[
    ("OPERATE_INCOME", "营业收入", true),
    ("FEE_COMMISSION_NI", "手续费及佣金净收入", true),
    ("AGENT_SECURITY_NI", "经纪业务手续费净收入", false),
    ("SECURITY_UNDERWRITE_NI", "证券承销业务净收入", false),
    ("ASSET_MANAGE_NI", "受托客户资产管理业务净收入", false),
    ("INTEREST_NI", "利息净收入", false),
    ("INVEST_INCOME", "投资收益", true),
    ("FAIRVALUE_CHANGE_INCOME", "公允价值变动收益", false),
    ("OPERATE_EXPENSE", "营业支出", true),
    ("BUSINESS_MANAGE_EXPENSE", "业务及管理费", false),
    ("OPERATE_PROFIT", "营业利润", true),
    ("TOTAL_PROFIT", "利润总额", false),
    ("INCOME_TAX", "所得税费用", false),
    ("NETPROFIT", "净利润", true),
    ("PARENT_NETPROFIT", "归属于母公司股东的净利润", true),
    ("DEDUCT_PARENT_NETPROFIT", "扣除非经常性损益后的净利润", true),
    ("BASIC_EPS", "基本每股收益（元）", false),
];

const SECURITIES_CASHFLOW: &[(&str, &str, bool)] = &[
    ("RECEIVE_INTEREST_COMMISSION", "收取利息、手续费及佣金的现金", true),
    ("TOTAL_OPERATE_INFLOW", "经营活动现金流入小计", false),
    ("TOTAL_OPERATE_OUTFLOW", "经营活动现金流出小计", false),
    ("NETCASH_OPERATE", "经营活动产生的现金流量净额", true),
    ("TOTAL_INVEST_INFLOW", "投资活动现金流入小计", false),
    ("TOTAL_INVEST_OUTFLOW", "投资活动现金流出小计", false),
    ("NETCASH_INVEST", "投资活动产生的现金流量净额", true),
    ("TOTAL_FINANCE_INFLOW", "筹资活动现金流入小计", false),
    ("TOTAL_FINANCE_OUTFLOW", "筹资活动现金流出小计", false),
    ("NETCASH_FINANCE", "筹资活动产生的现金流量净额", true),
    ("CCE_ADD", "现金及现金等价物净增加额", true),
    ("END_CCE", "期末现金及现金等价物余额", false),
];

fn statement_defs(
    kind: StatementKind,
    company_kind: CompanyKind,
) -> &'static [(&'static str, &'static str, bool)] {
    match (company_kind, kind) {
        (CompanyKind::General, StatementKind::Balance) => GENERAL_BALANCE,
        (CompanyKind::General, StatementKind::Income) => GENERAL_INCOME,
        (CompanyKind::General, StatementKind::Cashflow) => GENERAL_CASHFLOW,
        (CompanyKind::Bank, StatementKind::Balance) => BANK_BALANCE,
        (CompanyKind::Bank, StatementKind::Income) => BANK_INCOME,
        (CompanyKind::Bank, StatementKind::Cashflow) => BANK_CASHFLOW,
        (CompanyKind::Insurance, StatementKind::Balance) => INSURANCE_BALANCE,
        (CompanyKind::Insurance, StatementKind::Income) => INSURANCE_INCOME,
        (CompanyKind::Insurance, StatementKind::Cashflow) => INSURANCE_CASHFLOW,
        (CompanyKind::Securities, StatementKind::Balance) => SECURITIES_BALANCE,
        (CompanyKind::Securities, StatementKind::Income) => SECURITIES_INCOME,
        (CompanyKind::Securities, StatementKind::Cashflow) => SECURITIES_CASHFLOW,
    }
}

fn business_kind_order(kind: &str) -> u8 {
    match kind {
        "1" => 1,
        "2" => 2,
        "3" => 3,
        _ => 9,
    }
}

fn business_kind_label(kind: &str) -> &'static str {
    match kind {
        "1" => "按行业",
        "2" => "按产品",
        "3" => "按地区",
        _ => "主营业务",
    }
}

fn text_field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(|text| text.trim().to_string())
        .unwrap_or_default()
}

fn or_text(primary: String, fallback: &str) -> String {
    if primary.trim().is_empty() {
        fallback.to_string()
    } else {
        primary
    }
}

fn short_date_str(raw: &str) -> String {
    raw.trim().chars().take(10).collect()
}

fn short_date(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_str)
        .map(short_date_str)
        .unwrap_or_default()
}

fn collapse_ws(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_person_detail_and_related_companies() {
        let management = json!({
            "gglb": [
                {
                    "PERSON_NAME": "陈华",
                    "PERSON_CODE": "30858300",
                    "POSITION": "董事长,法定代表人,董事",
                    "SEX": "男",
                    "AGE": "54",
                    "HIGH_DEGREE": "硕士",
                    "INCUMBENT_TIME": "2025-11-28至今",
                    "RESUME": "  陈华简历  ",
                    "SALARY": null,
                    "HOLD_NUM": null
                },
                {
                    "PERSON_NAME": "王莉",
                    "PERSON_CODE": "30030059",
                    "POSITION": "代理总经理,董事"
                }
            ],
            "cgbd": [
                {
                    "END_DATE": "2018-09-26 00:00:00",
                    "EXECUTIVE_NAME": "万波",
                    "HOLDER_NAME": "万波",
                    "CHANGE_NUM": -700,
                    "AVERAGE_PRICE": 725.92,
                    "CHANGE_AFTER_HOLDNUM": 0,
                    "TRADE_WAY": "二级市场买卖",
                    "POSITION": "高级管理人员",
                    "EXECUTIVE_RELATION": "本人"
                }
            ]
        });
        let mana_rows = vec![json!({
            "SECUCODE": "600519.SH",
            "SECURITY_NAME_ABBR": "贵州茅台",
            "PERSON_NAME": "陈华",
            "PERSON_CODE": "30858300",
            "SEX": "男",
            "AGE": 54,
            "BIRTH_YEAR": 1972,
            "HIGH_DEGREE": "硕士",
            "NATIONALITY": "中国",
            "POSITION": "董事长,法定代表人,董事",
            "INCUMBENT_TIME": "2025-11-28至今",
            "INCUMBENT_DATE": "2025-11-28 00:00:00",
            "REPORT_DATE": "2025-12-31 00:00:00",
            "SALARY": 100000,
            "HOLD_NUM": 1000,
            "HOLD_RATIO": 0.01,
            "RESUME": "陈华简历全文"
        })];
        let related_rows = vec![
            json!({
                "SECUCODE": "603693.SH",
                "SECURITY_NAME_ABBR": "江苏新能",
                "PERSON_NAME": "陈华",
                "PERSON_CODE": "30741320",
                "POSITION": "董事长",
                "INCUMBENT_TIME": "2024-09-05至今"
            }),
            json!({
                "SECUCODE": "600519.SH",
                "SECURITY_NAME_ABBR": "贵州茅台",
                "PERSON_NAME": "陈华",
                "PERSON_CODE": "30858300",
                "POSITION": "董事长,法定代表人,董事",
                "INCUMBENT_TIME": "2025-11-28至今"
            }),
        ];

        let gglb = management
            .get("gglb")
            .and_then(Value::as_array)
            .expect("gglb");
        let person_row = find_person_row(gglb, "陈华(英文名)");
        assert!(person_row.is_some());
        let mana_row = find_person_row(&mana_rows, "陈华");
        assert!(mana_row.is_some());
        let person_code = first_text(&[person_row, mana_row], "PERSON_CODE");
        assert_eq!(person_code, "30858300");

        let related = parse_related_companies(&related_rows, &person_code, "sh600519");
        assert_eq!(related.len(), 1);
        assert!(related[0].is_current);
        assert_eq!(related[0].symbol, "sh600519");
        assert_eq!(related[0].name, "贵州茅台");

        assert_eq!(first_i64(&[person_row, mana_row], "AGE"), Some(54));
        assert_eq!(first_i64(&[mana_row], "BIRTH_YEAR"), Some(1972));
        assert_eq!(
            first_text(&[mana_row], "INCUMBENT_DATE")
                .chars()
                .take(10)
                .collect::<String>(),
            "2025-11-28"
        );
        assert_eq!(
            split_person_positions(&first_text(&[person_row, mana_row], "POSITION")),
            vec!["董事长", "法定代表人", "董事"]
        );
        assert!(parse_person_share_changes(&management, "陈华").is_empty());
        let changes = parse_person_share_changes(&management, "万波");
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].change_num, Some(-700.0));
        assert_eq!(changes[0].after_hold_num, Some(0.0));
    }

    #[test]
    fn matches_person_variants_and_converts_secucodes() {
        assert_eq!(secucode_to_symbol("600519.SH").as_deref(), Some("sh600519"));
        assert_eq!(secucode_to_symbol("000001.SZ").as_deref(), Some("sz000001"));
        assert_eq!(secucode_to_symbol("920001.BJ").as_deref(), Some("bj920001"));
        assert_eq!(secucode_to_symbol("00700.HK"), None);
        assert_eq!(person_base_name("蔡方方(Fangfang CAI)"), "蔡方方");
        assert!(names_match("蔡方方(Fangfang CAI)", "蔡方方", "蔡方方"));
        assert!(!names_match("陈华明", "陈华", "陈华"));
        assert_eq!(
            url_encode_component("(SECUCODE=\"600519.SH\")"),
            "%28SECUCODE%3D%22600519.SH%22%29"
        );
    }

    #[test]
    fn sorts_and_maps_indicators() {
        let raw = json!({
            "data": [
                {
                    "REPORT_DATE": "2025-09-30 00:00:00",
                    "REPORT_DATE_NAME": "2025三季报",
                    "ORG_TYPE": "通用",
                    "TOTALOPERATEREVE": 100.0,
                    "PARENTNETPROFIT": 10.0,
                    "ROEJQ": 5.0
                },
                {
                    "REPORT_DATE": "2026-09-30 00:00:00",
                    "REPORT_DATE_NAME": "2026三季报",
                    "NOTICE_DATE": "2026-10-31 00:00:00",
                    "ORG_TYPE": "通用",
                    "EPSJB": 1.17,
                    "BPS": 22.8,
                    "TOTALOPERATEREVE": 138133000000.0,
                    "TOTALOPERATEREVETZ": 4.42,
                    "PARENTNETPROFIT": 40572000000.0,
                    "PARENTNETPROFITTZ": 4.51,
                    "KCFJCXSYJLR": 40679000000.0,
                    "KCFJCXSYJLRTZ": 4.57,
                    "ROEJQ": 5.2,
                    "XSMLL": 30.0,
                    "XSJLL": 29.7,
                    "ZCFZL": 91.9,
                    "MGJYXJJE": 8.06
                }
            ]
        });
        let indicators = parse_indicators(&raw);
        assert_eq!(indicators.len(), 2);
        assert_eq!(indicators[0].report_date, "2026-09-30");
        assert_eq!(indicators[0].report_name, "2026三季报");
        assert_eq!(indicators[0].revenue_yoy, Some(4.42));
        assert_eq!(indicators[0].roe, Some(5.2));
        assert_eq!(indicators[0].debt_ratio, Some(91.9));
        assert_eq!(indicators[1].report_date, "2025-09-30");
    }

    #[test]
    fn parses_business_segments_and_review() {
        let raw = json!({
            "zyfw": [{"BUSINESS_SCOPE": " 茅台酒及系列酒的生产与销售 "}],
            "zygcfx": [
                {
                    "REPORT_DATE": "2026-09-30 00:00:00",
                    "MAINOP_TYPE": "2",
                    "ITEM_NAME": "茅台酒",
                    "MAIN_BUSINESS_INCOME": 112925452300.0,
                    "MBI_RATIO": 0.862219,
                    "GROSS_RPOFIT_RATIO": 0.92
                },
                {
                    "REPORT_DATE": "2026-09-30 00:00:00",
                    "MAINOP_TYPE": "2",
                    "ITEM_NAME": "系列酒",
                    "MAIN_BUSINESS_INCOME": 17968542700.0,
                    "MBI_RATIO": 0.137195
                },
                {
                    "REPORT_DATE": "2026-09-30 00:00:00",
                    "MAINOP_TYPE": "3",
                    "ITEM_NAME": "国内",
                    "MAIN_BUSINESS_INCOME": 129252586100.0,
                    "MBI_RATIO": 0.986881
                },
                {
                    "REPORT_DATE": "2026-06-30 00:00:00",
                    "MAINOP_TYPE": "2",
                    "ITEM_NAME": "旧数据",
                    "MAIN_BUSINESS_INCOME": 1.0,
                    "MBI_RATIO": 1.0
                }
            ],
            "jyps": [
                {"REPORT_DATE": "2026-03-31 00:00:00", "BUSINESS_REVIEW": "旧评述"},
                {"REPORT_DATE": "2026-06-30 00:00:00", "BUSINESS_REVIEW": "  上半年  经营稳健  "}
            ]
        });
        let parsed = parse_business(&raw);
        assert_eq!(parsed.scope, "茅台酒及系列酒的生产与销售");
        assert_eq!(parsed.segments.len(), 2);
        assert_eq!(parsed.segments[0].kind_label, "按产品");
        assert_eq!(parsed.segments[0].report_date, "2026-09-30");
        assert_eq!(parsed.segments[0].items.len(), 2);
        assert_eq!(parsed.segments[0].items[0].name, "茅台酒");
        assert!((parsed.segments[0].items[0].ratio.unwrap() - 86.2219).abs() < 1e-3);
        assert!((parsed.segments[0].items[0].gross_margin.unwrap() - 92.0).abs() < 1e-3);
        assert_eq!(parsed.segments[1].kind_label, "按地区");
        let review = parsed.review.unwrap();
        assert_eq!(review.report_date, "2026-06-30");
        assert_eq!(review.content, "上半年 经营稳健");
    }

    #[test]
    fn parses_profile_with_issue_fields() {
        let raw = json!({
            "jbzl": [{
                "SECURITY_CODE": "600000",
                "SECURITY_NAME_ABBR": "浦发银行",
                "ORG_NAME": "上海浦东发展银行股份有限公司",
                "EM2016": "金融-银行-股份制与城商行",
                "REG_CAPITAL": 3330583.83,
                "EMP_NUM": 62204,
                "ORG_PROFILE": "  一家银行  ",
                "BUSINESS_SCOPE": "吸收公众存款"
            }],
            "fxxg": [{
                "FOUND_DATE": "1992-10-19 00:00:00",
                "LISTING_DATE": "1999-11-10 00:00:00",
                "ISSUE_PRICE": 10.0,
                "NET_RAISE_FUNDS": 3955036400.0
            }]
        });
        let profile = parse_profile(&raw, "SH600000", "sh600000", "");
        assert_eq!(profile.code, "600000");
        assert_eq!(profile.name, "浦发银行");
        assert_eq!(profile.full_name, "上海浦东发展银行股份有限公司");
        assert_eq!(profile.industry, "金融-银行-股份制与城商行");
        assert_eq!(profile.reg_capital, Some(3330583.83));
        assert_eq!(profile.found_date, "1992-10-19");
        assert_eq!(profile.listing_date, "1999-11-10");
        assert_eq!(profile.org_profile, "一家银行");
        assert_eq!(profile.main_business, "吸收公众存款");
    }

    #[test]
    fn maps_statement_rows_and_yoy() {
        let raw = json!({
            "data": [{
                "REPORT_DATE": "2026-09-30 00:00:00",
                "REPORT_DATE_NAME": "2026三季报",
                "CURRENCY": "CNY",
                "TOTAL_ASSETS": 318304891882.72,
                "TOTAL_ASSETS_YOY": 5.5,
                "TOTAL_LIABILITIES": 37883274859.87,
                "TOTAL_EQUITY": 280421617022.85,
                "GOODWILL": 100.0
            }]
        });
        let report =
            parse_statement(StatementKind::Balance, &raw, CompanyKind::General).unwrap();
        assert_eq!(report.kind, "balance");
        assert_eq!(report.title, "资产负债表");
        assert_eq!(report.report_date, "2026-09-30");
        assert_eq!(report.report_name, "2026三季报");
        let assets = report
            .rows
            .iter()
            .find(|row| row.key == "TOTAL_ASSETS")
            .unwrap();
        assert_eq!(assets.label, "资产总计");
        assert!(assets.highlight);
        assert_eq!(assets.yoy, Some(5.5));
    }

    #[test]
    fn maps_company_kinds() {
        assert_eq!(CompanyKind::from_type(1).label(), "证券");
        assert_eq!(CompanyKind::from_type(2).label(), "保险");
        assert_eq!(CompanyKind::from_type(3).label(), "银行");
        assert_eq!(CompanyKind::from_type(4).label(), "通用");
        assert_eq!(CompanyKind::from_type(3).api_code(), 3);
        assert_eq!(
            CompanyKind::from_org_type("银行").map(CompanyKind::label),
            Some("银行")
        );
        assert_eq!(
            company_kind_from_type_value(&json!({"companyType": 3})).map(CompanyKind::label),
            Some("银行")
        );
        assert_eq!(
            company_kind_from_type_value(&json!({"companyType": "2"})).map(CompanyKind::label),
            Some("保险")
        );
        assert!(company_kind_from_type_value(&json!({"companyType": null})).is_none());
    }
}
