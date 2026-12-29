use super::{DataVerification, Quote};

#[derive(Debug, Clone)]
pub struct SymbolInfo {
    pub tencent_symbols: Vec<String>,
    pub eastmoney_secids: Vec<String>,
    pub ths_symbols: Vec<String>,
    pub market: super::Market,
}

#[derive(Debug, Clone)]
pub struct KlineBar {
    pub time_ms: i64,
    pub label: String,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
    pub amount: f64,
}

#[derive(Debug, Clone)]
pub struct KlineData {
    pub name: String,
    pub bars: Vec<KlineBar>,
}

#[derive(Debug, Clone)]
pub struct MarketData {
    pub name: String,
    pub bars: Vec<KlineBar>,
    pub quote: Option<Quote>,
    pub source: &'static str,
    pub verification: Option<DataVerification>,
}
