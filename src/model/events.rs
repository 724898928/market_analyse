use serde::Serialize;

#[derive(Debug, Clone)]
pub struct RawEvent {
    pub source: &'static str,
    pub title: String,
    pub summary: String,
    pub event_date: String,
    pub url: String,
    pub event_key: String,
}

#[derive(Debug, Clone, Default)]
pub struct FetchedEventData {
    pub events: Vec<RawEvent>,
    pub errors: Vec<String>,
    pub resolved_name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CompanyEvent {
    pub source: String,
    pub title: String,
    pub summary: String,
    pub event_date: String,
    pub url: String,
    pub event_type: String,
    pub impact: String,
    pub score: f64,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct EventAnalysis {
    pub symbol: String,
    pub name: String,
    pub bias: String,
    pub score: f64,
    pub confidence: f64,
    pub summary: String,
    pub event_count: usize,
    pub positive_count: usize,
    pub negative_count: usize,
    pub neutral_count: usize,
    pub latest_event_date: String,
    pub analyzed_at: String,
    pub last_error: String,
    pub events: Vec<CompanyEvent>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EventBoard {
    pub poll_secs: u64,
    pub running: bool,
    pub items: Vec<EventAnalysis>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct EventRunSummary {
    pub analyzed: usize,
    pub failed: usize,
    pub skipped: bool,
    pub errors: Vec<String>,
}
