use serde::Serialize;

use super::DataVerification;

#[derive(Debug, Clone, Serialize)]
pub struct LeaderStock {
    pub code: String,
    pub symbol: String,
    pub name: String,
    pub price: Option<f64>,
    pub change_pct: Option<f64>,
    pub boards: Option<i64>,
    pub first_limit_time: Option<String>,
    pub last_limit_time: Option<String>,
    pub seal_amount: Option<f64>,
    pub break_count: Option<i64>,
    pub turnover_rate: Option<f64>,
    pub amount: Option<f64>,
    pub float_market_cap: Option<f64>,
    pub total_market_cap: Option<f64>,
    pub industry: Option<String>,
    pub stat_days: Option<i64>,
    pub stat_count: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct IndustryStat {
    pub industry: String,
    pub count: usize,
    pub ratio: f64,
    pub max_boards: i64,
    pub total_boards: i64,
    pub seal_amount: f64,
    pub amount: f64,
    pub avg_turnover: f64,
    pub top_stock: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LeaderBoard {
    pub date: String,
    pub total: usize,
    pub page: usize,
    pub page_size: usize,
    pub pages: usize,
    pub industry: Option<String>,
    pub industries: Vec<IndustryStat>,
    pub items: Vec<LeaderStock>,
    pub verification: Option<DataVerification>,
}
