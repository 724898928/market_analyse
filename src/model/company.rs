use serde::{Deserialize, Serialize};

use super::DataVerification;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CompanyProfile {
    pub code: String,
    pub name: String,
    pub full_name: String,
    pub name_en: String,
    pub former_name: String,
    pub security_type: String,
    pub trade_market: String,
    pub industry: String,
    pub industry_csrc: String,
    pub province: String,
    pub address: String,
    pub reg_address: String,
    pub website: String,
    pub email: String,
    pub tel: String,
    pub fax: String,
    pub postcode: String,
    pub reg_num: String,
    pub chairman: String,
    pub president: String,
    pub secretary: String,
    pub legal_person: String,
    pub reg_capital: Option<f64>,
    pub emp_num: Option<f64>,
    pub found_date: String,
    pub listing_date: String,
    pub issue_price: Option<f64>,
    pub total_issue_num: Option<f64>,
    pub net_raise_funds: Option<f64>,
    pub law_firm: String,
    pub account_firm: String,
    pub org_profile: String,
    pub business_scope: String,
    pub main_business: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FinancialIndicator {
    pub report_date: String,
    pub report_name: String,
    pub report_type: String,
    pub notice_date: String,
    pub org_type: String,
    pub eps: Option<f64>,
    pub bps: Option<f64>,
    pub revenue: Option<f64>,
    pub revenue_yoy: Option<f64>,
    pub net_profit: Option<f64>,
    pub net_profit_yoy: Option<f64>,
    pub deducted_net_profit: Option<f64>,
    pub deducted_net_profit_yoy: Option<f64>,
    pub roe: Option<f64>,
    pub roe_deducted: Option<f64>,
    pub gross_margin: Option<f64>,
    pub net_margin: Option<f64>,
    pub debt_ratio: Option<f64>,
    pub operating_cashflow_per_share: Option<f64>,
    pub operating_cashflow_ps_yoy: Option<f64>,
    pub roic: Option<f64>,
    pub current_ratio: Option<f64>,
    pub quick_ratio: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StatementRow {
    pub key: String,
    pub label: String,
    pub value: Option<f64>,
    pub yoy: Option<f64>,
    pub highlight: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StatementReport {
    pub kind: String,
    pub title: String,
    pub report_date: String,
    pub report_name: String,
    pub notice_date: String,
    pub currency: String,
    pub org_type: String,
    pub rows: Vec<StatementRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BusinessItem {
    pub name: String,
    pub income: Option<f64>,
    pub ratio: Option<f64>,
    pub cost: Option<f64>,
    pub profit: Option<f64>,
    pub gross_margin: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BusinessSegment {
    pub kind: String,
    pub kind_label: String,
    pub report_date: String,
    pub items: Vec<BusinessItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BusinessReview {
    pub report_date: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CompanyDimension {
    pub key: String,
    pub label: String,
    pub score: u8,
    pub level: String,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CompanyFinding {
    pub key: String,
    pub severity: String,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CompanyTechnicalView {
    pub available: bool,
    pub score: u8,
    pub summary: String,
    pub close: Option<f64>,
    pub ma20: Option<f64>,
    pub ma60: Option<f64>,
    pub change_20d: Option<f64>,
    pub change_60d: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CompanyStockOutlook {
    pub direction: String,
    pub level: String,
    pub score: u8,
    pub horizon: String,
    pub summary: String,
    pub reasons: Vec<String>,
    pub risks: Vec<String>,
    pub technical: Option<CompanyTechnicalView>,
    pub disclaimer: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CompanyAnalysis {
    pub as_of: String,
    pub score: u8,
    pub health: String,
    pub health_level: String,
    pub trend: String,
    pub trend_level: String,
    pub summary: String,
    pub dimensions: Vec<CompanyDimension>,
    pub issues: Vec<CompanyFinding>,
    pub positives: Vec<CompanyFinding>,
    pub notes: Vec<String>,
    pub stock_view: CompanyStockOutlook,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PersonCompany {
    pub symbol: String,
    pub code: String,
    pub name: String,
    pub position: String,
    pub incumbent_time: String,
    pub is_current: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PersonShareChange {
    pub date: String,
    pub holder_name: String,
    pub relation: String,
    pub change_num: Option<f64>,
    pub avg_price: Option<f64>,
    pub after_hold_num: Option<f64>,
    pub trade_way: String,
    pub position: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CompanyPerson {
    pub name: String,
    pub person_code: String,
    pub sex: String,
    pub age: Option<i64>,
    pub birth_year: Option<i64>,
    pub education: String,
    pub nationality: String,
    pub positions: Vec<String>,
    pub incumbent_time: String,
    pub incumbent_date: String,
    pub report_date: String,
    pub salary: Option<f64>,
    pub hold_num: Option<f64>,
    pub hold_ratio: Option<f64>,
    pub resume: String,
    pub related_companies: Vec<PersonCompany>,
    pub share_changes: Vec<PersonShareChange>,
    pub warnings: Vec<String>,
    pub source: String,
    pub fetched_at: String,
    #[serde(default)]
    pub verification: Option<DataVerification>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CompanyOverview {
    pub symbol: String,
    pub code: String,
    pub fetched_at: String,
    pub source: String,
    pub company_kind: String,
    pub profile: CompanyProfile,
    pub indicators: Vec<FinancialIndicator>,
    pub statements: Vec<StatementReport>,
    pub business_segments: Vec<BusinessSegment>,
    pub business_review: Option<BusinessReview>,
    pub warnings: Vec<String>,
    #[serde(default)]
    pub analysis: Option<CompanyAnalysis>,
    #[serde(default)]
    pub verification: Option<DataVerification>,
}
