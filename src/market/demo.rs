use chrono::{Datelike, Duration as ChronoDuration, NaiveDate};

use crate::model::{KlineBar, KlineData, Quote};

pub fn demo_kline(count: usize) -> KlineData {
    let count = count.max(3);
    let mut rng = Lcg::new(0x9E37_79B9_7F4A_7C15);
    let mut date = NaiveDate::from_ymd_opt(2025, 1, 2).expect("valid demo date");
    let mut prev_close = 48.0;
    let mut bars = Vec::with_capacity(count);

    while bars.len() < count {
        if date.weekday().num_days_from_monday() < 5 {
            let i = bars.len() as f64;
            let trend = (i * 0.07).sin() * 0.42 + (i * 0.015).cos() * 0.18 + 0.02;
            let open = (prev_close + rng.normal() * 0.25).max(1.0);
            let close = (open + trend + rng.normal() * 0.75).max(1.0);
            let high = open.max(close) + rng.unit() * 0.6;
            let low = (open.min(close) - rng.unit() * 0.6).max(0.5);
            let volume = 200_000.0 + rng.unit() * 1_800_000.0;
            let amount = volume * (open + close) / 2.0;
            let time_ms = date
                .and_hms_opt(0, 0, 0)
                .expect("valid demo time")
                .and_utc()
                .timestamp_millis();

            bars.push(KlineBar {
                time_ms,
                label: date.format("%Y-%m-%d").to_string(),
                open,
                high,
                low,
                close,
                volume,
                amount,
            });
            prev_close = close;
        }
        date += ChronoDuration::days(1);
    }

    KlineData {
        name: "模拟行情".to_string(),
        bars,
    }
}

pub fn demo_quote(data: &KlineData) -> Quote {
    let last = data.bars.last().expect("demo data is not empty");
    let prev_close = data
        .bars
        .get(data.bars.len().saturating_sub(2))
        .map(|bar| bar.close)
        .unwrap_or(last.open);
    let change = last.close - prev_close;
    let change_pct = if prev_close.abs() > f64::EPSILON {
        change / prev_close * 100.0
    } else {
        0.0
    };

    Quote {
        name: data.name.clone(),
        code: "DEMO".to_string(),
        price: Some(last.close),
        high: Some(last.high),
        low: Some(last.low),
        open: Some(last.open),
        prev_close: Some(prev_close),
        change: Some(change),
        change_pct: Some(change_pct),
        volume: Some(last.volume),
        amount: Some(last.amount),
        time: Some(last.label.clone()),
        delayed: false,
    }
}

struct Lcg(u64);

impl Lcg {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn unit(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 11) as f64) / 9_007_199_254_740_992.0
    }

    fn normal(&mut self) -> f64 {
        let u1 = self.unit().max(1e-12);
        let u2 = self.unit();
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_data_is_consistent() {
        let data = demo_kline(80);
        assert_eq!(data.bars.len(), 80);
        for window in data.bars.windows(2) {
            assert!(window[1].time_ms > window[0].time_ms);
        }
        for bar in &data.bars {
            assert!(bar.low <= bar.open.min(bar.close));
            assert!(bar.high >= bar.open.max(bar.close));
            assert!(bar.volume > 0.0);
        }
    }

    #[test]
    fn demo_quote_matches_last_bar() {
        let data = demo_kline(10);
        let quote = demo_quote(&data);
        let last = data.bars.last().unwrap();
        assert_eq!(quote.price, Some(last.close));
        assert_eq!(quote.code, "DEMO");
        assert_eq!(quote.time.as_deref(), Some(last.label.as_str()));
    }
}
