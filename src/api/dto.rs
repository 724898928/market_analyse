use serde::{Deserialize, Serialize};

use crate::control::chip::ChipDistribution;
use crate::model::{DataVerification, HolderInfo, Quote};

#[derive(Debug, Deserialize)]
pub struct KlineQuery {
    pub symbol: Option<String>,
    pub period: Option<String>,
    pub limit: Option<usize>,
    pub adjust: Option<u8>,
    pub smooth: Option<usize>,
    pub mode: Option<String>,
    pub source: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct IntradayQuery {
    pub symbol: Option<String>,
    pub source: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct NoteQuery {
    pub symbol: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct QuoteQuery {
    pub symbol: Option<String>,
    pub source: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct HolderQuery {
    pub symbol: Option<String>,
    pub refresh: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CompanyQuery {
    pub symbol: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CompanyPersonQuery {
    pub symbol: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct LeadersQuery {
    pub page: Option<usize>,
    pub page_size: Option<usize>,
    pub industry: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PredictionQuery {
    pub symbol: Option<String>,
    pub period: Option<String>,
    pub source: Option<String>,
    pub mode: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct WatchQuery {
    pub symbol: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct WatchBatchRemove {
    pub symbols: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct WatchPinQuery {
    pub symbol: Option<String>,
    pub pinned: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct WatchRefreshQuery {
    pub refresh: Option<String>,
    pub symbol: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PinLimitInput {
    pub pin_limit: Option<usize>,
}

#[derive(Serialize)]
pub struct KlineResponse {
    pub symbol: String,
    pub name: String,
    pub fetched_at: String,
    pub period: String,
    pub period_label: String,
    pub adjust: u8,
    pub adjust_requested: u8,
    pub adjust_note: Option<String>,
    pub smooth: usize,
    pub mode: String,
    pub unit: String,
    pub unit2: String,
    pub source: String,
    pub bars: Vec<BarOut>,
    pub deriv: DerivOut,
    pub chip: Option<ChipDistribution>,
    pub quote: Option<Quote>,
    pub holder: Option<HolderInfo>,
    pub verification: Option<DataVerification>,
}

#[derive(Serialize)]
pub struct IntradayResponse {
    pub symbol: String,
    pub name: String,
    pub fetched_at: String,
    pub source: String,
    pub prev_close: Option<f64>,
    pub bars: Vec<BarOut>,
    pub quote: Option<Quote>,
}

#[derive(Serialize)]
pub struct BarOut {
    pub t: i64,
    pub date: String,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

#[derive(Serialize)]
pub struct SeriesOut {
    pub d1: Vec<Option<f64>>,
    pub d2: Vec<Option<f64>>,
}

#[derive(Serialize)]
pub struct DerivOut {
    pub ma5: SeriesOut,
    pub ma10: SeriesOut,
    pub ma20: SeriesOut,
}
