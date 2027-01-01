use serde::{Deserialize, Serialize};

use super::DataVerification;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HolderRow {
    pub rank: i64,
    pub name: String,
    pub holder_type: String,
    pub ratio: Option<f64>,
    pub shares: Option<f64>,
    pub change: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HolderPoint {
    pub date: String,
    pub dealer_type: String,
    pub dealer_basis: String,
    pub holding_ratio: Option<f64>,
    pub holding_ratio_change: Option<f64>,
    #[serde(default)]
    pub float_shares: Option<f64>,
    #[serde(default)]
    pub float_shares_change: Option<f64>,
    pub top_holder_ratio: Option<f64>,
    pub institution_ratio: Option<f64>,
    pub top_holder_type: String,
    pub holder_count: Option<f64>,
    pub holder_count_change: Option<f64>,
    pub main_net_inflow: Option<f64>,
    pub main_net_ratio: Option<f64>,
    pub report_date: Option<String>,
    pub notice_date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HolderReport {
    pub report_date: String,
    pub notice_date: Option<String>,
    pub holding_ratio: Option<f64>,
    pub holding_ratio_change: Option<f64>,
    #[serde(default)]
    pub float_shares: Option<f64>,
    #[serde(default)]
    pub float_shares_change: Option<f64>,
    pub top_holder_ratio: Option<f64>,
    pub institution_ratio: Option<f64>,
    pub top_holder_type: String,
    pub holder_count: Option<f64>,
    pub holder_count_change: Option<f64>,
    pub holders: Vec<HolderRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HolderInfo {
    pub dealer_type: String,
    pub dealer_basis: String,
    pub timeline: Vec<HolderPoint>,
    pub reports: Vec<HolderReport>,
    pub holding_ratio: Option<f64>,
    #[serde(default)]
    pub float_shares: Option<f64>,
    #[serde(default)]
    pub float_shares_change: Option<f64>,
    pub top_holder_ratio: Option<f64>,
    pub institution_ratio: Option<f64>,
    pub top_holder_type: String,
    pub holder_count: Option<f64>,
    pub holder_count_change: Option<f64>,
    pub main_net_inflow: Option<f64>,
    pub main_net_ratio: Option<f64>,
    pub report_date: Option<String>,
    pub notice_date: Option<String>,
    pub fetched_at: String,
    pub source: String,
    pub holders: Vec<HolderRow>,
    #[serde(default)]
    pub verification: Option<DataVerification>,
}

impl HolderInfo {
    pub fn summary(&self) -> crate::model::HolderSummary {
        crate::model::HolderSummary {
            dealer_type: self.dealer_type.clone(),
            dealer_basis: self.dealer_basis.clone(),
            holding_ratio: self.holding_ratio,
            top_holder_ratio: self.top_holder_ratio,
            institution_ratio: self.institution_ratio,
            top_holder_type: self.top_holder_type.clone(),
            report_date: self.report_date.clone(),
            notice_date: self.notice_date.clone(),
            fetched_at: self.fetched_at.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HolderSummary {
    pub dealer_type: String,
    pub dealer_basis: String,
    pub holding_ratio: Option<f64>,
    pub top_holder_ratio: Option<f64>,
    pub institution_ratio: Option<f64>,
    pub top_holder_type: String,
    pub report_date: Option<String>,
    pub notice_date: Option<String>,
    pub fetched_at: String,
}
