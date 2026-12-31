use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    Min1,
    Min5,
    Min15,
    Min30,
    Min60,
    Day,
    Week,
    Month,
}

impl Period {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "1" | "1m" | "min1" | "minute" => Ok(Self::Min1),
            "5" | "5m" | "min5" => Ok(Self::Min5),
            "15" | "15m" | "min15" => Ok(Self::Min15),
            "30" | "30m" | "min30" => Ok(Self::Min30),
            "60" | "60m" | "min60" => Ok(Self::Min60),
            "101" | "d" | "day" | "daily" => Ok(Self::Day),
            "102" | "w" | "week" | "weekly" => Ok(Self::Week),
            "103" | "mo" | "month" | "monthly" => Ok(Self::Month),
            _ => Err(format!("不支持的K线周期: {value}")),
        }
    }

    pub fn klt(self) -> &'static str {
        match self {
            Self::Min1 => "1",
            Self::Min5 => "5",
            Self::Min15 => "15",
            Self::Min30 => "30",
            Self::Min60 => "60",
            Self::Day => "101",
            Self::Week => "102",
            Self::Month => "103",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Min1 => "1分钟",
            Self::Min5 => "5分钟",
            Self::Min15 => "15分钟",
            Self::Min30 => "30分钟",
            Self::Min60 => "60分钟",
            Self::Day => "日K",
            Self::Week => "周K",
            Self::Month => "月K",
        }
    }

    pub fn is_intraday(self) -> bool {
        matches!(
            self,
            Self::Min1 | Self::Min5 | Self::Min15 | Self::Min30 | Self::Min60
        )
    }

    pub fn time_unit(self) -> &'static str {
        if self.is_intraday() { "分钟" } else { "天" }
    }

    pub fn time_divisor(self) -> f64 {
        if self.is_intraday() { 60.0 } else { 86_400.0 }
    }

    pub fn minutes(self) -> u32 {
        match self {
            Self::Min1 => 1,
            Self::Min5 => 5,
            Self::Min15 => 15,
            Self::Min30 => 30,
            Self::Min60 => 60,
            Self::Day | Self::Week | Self::Month => 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Market {
    AShare,
    HongKong,
    Us,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DataSource {
    Auto,
    Tonghuashun,
    Tencent,
    Eastmoney,
    Sina,
}

impl DataSource {
    pub fn parse(value: Option<&str>) -> Result<Self, String> {
        match value.map(str::trim).unwrap_or_default() {
            "" => Ok(Self::Eastmoney),
            "auto" => Ok(Self::Auto),
            "ths" => Ok(Self::Tonghuashun),
            "tencent" => Ok(Self::Tencent),
            "eastmoney" => Ok(Self::Eastmoney),
            "sina" => Ok(Self::Sina),
            other => Err(format!(
                "不支持的数据源: {other}（可选 auto、ths、tencent、eastmoney、sina）"
            )),
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动",
            Self::Tonghuashun => "同花顺",
            Self::Tencent => "腾讯行情",
            Self::Eastmoney => "东方财富备用通道",
            Self::Sina => "新浪财经",
        }
    }
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct QuoteLevel {
    pub price: Option<f64>,
    pub volume: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Quote {
    pub name: String,
    pub code: String,
    pub price: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub open: Option<f64>,
    pub prev_close: Option<f64>,
    pub change: Option<f64>,
    pub change_pct: Option<f64>,
    pub volume: Option<f64>,
    pub amount: Option<f64>,
    pub time: Option<String>,
    pub delayed: bool,
    pub volume_unit: Option<String>,
    pub avg_price: Option<f64>,
    pub turnover_rate: Option<f64>,
    pub amplitude: Option<f64>,
    pub volume_ratio: Option<f64>,
    pub pe_dynamic: Option<f64>,
    pub pe_static: Option<f64>,
    pub pe_ttm: Option<f64>,
    pub pb: Option<f64>,
    pub total_market_cap: Option<f64>,
    pub float_market_cap: Option<f64>,
    pub total_shares: Option<f64>,
    pub float_shares: Option<f64>,
    pub limit_up: Option<f64>,
    pub limit_down: Option<f64>,
    pub outer_volume: Option<f64>,
    pub inner_volume: Option<f64>,
    pub week52_high: Option<f64>,
    pub week52_low: Option<f64>,
    pub history_high: Option<f64>,
    pub history_low: Option<f64>,
    pub dividend_ttm: Option<f64>,
    pub dividend_yield_ttm: Option<f64>,
    pub beta: Option<f64>,
    pub lot_size: Option<f64>,
    pub after_hours_volume: Option<f64>,
    pub after_hours_amount: Option<f64>,
    pub commission_ratio: Option<f64>,
    pub commission_diff: Option<f64>,
    pub bids: Vec<QuoteLevel>,
    pub asks: Vec<QuoteLevel>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_periods() {
        assert_eq!(Period::parse("101").unwrap(), Period::Day);
        assert_eq!(Period::parse("day").unwrap(), Period::Day);
        assert_eq!(Period::parse("60").unwrap(), Period::Min60);
        assert_eq!(Period::parse("week").unwrap(), Period::Week);
        assert!(Period::parse("999").is_err());
        assert_eq!(Period::Day.time_unit(), "天");
        assert_eq!(Period::Min5.time_unit(), "分钟");
        assert_eq!(Period::Min5.minutes(), 5);
        assert_eq!(Period::Day.minutes(), 0);
    }

    #[test]
    fn parses_data_sources() {
        assert_eq!(DataSource::parse(None).unwrap(), DataSource::Eastmoney);
        assert_eq!(DataSource::parse(Some("")).unwrap(), DataSource::Eastmoney);
        assert_eq!(DataSource::parse(Some(" auto ")).unwrap(), DataSource::Auto);
        assert_eq!(DataSource::parse(Some("ths")).unwrap(), DataSource::Tonghuashun);
        assert_eq!(
            DataSource::parse(Some("tencent")).unwrap(),
            DataSource::Tencent
        );
        assert_eq!(
            DataSource::parse(Some("eastmoney")).unwrap(),
            DataSource::Eastmoney
        );
        assert_eq!(DataSource::parse(Some("sina")).unwrap(), DataSource::Sina);
    }
}
