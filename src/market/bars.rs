use chrono::{Datelike, NaiveDate, NaiveDateTime};
use serde_json::{Map, Value};

use crate::market::util::{value_as_f64, value_as_string};
use crate::model::{KlineBar, Market, Period, Quote, QuoteLevel};

pub(crate) fn append_quote_bar(
    bars: &mut Vec<KlineBar>,
    quote: &Quote,
    market: Market,
    period: Period,
    adjust: u8,
    source: &str,
    limit: usize,
) -> bool {
    if period != Period::Day || bars.is_empty() {
        return false;
    }
    let Some(datetime) = quote.time.as_deref().and_then(parse_quote_datetime) else {
        return false;
    };
    let quote_date = datetime.date();
    let Some(last_date) = bars.last().and_then(bar_date) else {
        return false;
    };
    if quote_date <= last_date {
        return false;
    }

    let positive = |value: Option<f64>| value.filter(|value| value.is_finite() && *value > 0.0);
    let (Some(close), Some(open), Some(high), Some(low)) = (
        positive(quote.price),
        positive(quote.open),
        positive(quote.high),
        positive(quote.low),
    ) else {
        return false;
    };
    let Some(volume) = positive(quote.volume) else {
        return false;
    };
    let volume = if source == "ths" && quote.volume_unit.as_deref() != Some("股") {
        volume * 100.0
    } else {
        volume
    };

    let factor = if adjust == 0 || market != Market::AShare {
        1.0
    } else {
        let last_close = bars.last().map(|bar| bar.close).unwrap_or_default();
        let prev_close = quote.prev_close.unwrap_or_default();
        if last_close.is_finite()
            && prev_close.is_finite()
            && last_close > 0.0
            && prev_close > 0.0
        {
            last_close / prev_close
        } else {
            1.0
        }
    };
    if !factor.is_finite() || factor <= 0.0 {
        return false;
    }
    let open = open * factor;
    let close = close * factor;
    let high = (high * factor).max(open).max(close);
    let low = (low * factor).min(open).min(close);

    let Some(midnight) = quote_date
        .and_hms_opt(0, 0, 0)
        .map(|value| value.and_utc().timestamp_millis())
    else {
        return false;
    };
    let close_minutes = match market {
        Market::AShare => 15 * 60,
        Market::HongKong | Market::Us => 16 * 60,
    };
    let time_ms = datetime
        .and_utc()
        .timestamp_millis()
        .clamp(midnight, midnight + close_minutes * 60_000);
    let amount = quote
        .amount
        .filter(|value| value.is_finite() && *value >= 0.0)
        .unwrap_or(0.0);

    bars.push(KlineBar {
        time_ms,
        label: quote_date.format("%Y-%m-%d").to_string(),
        open,
        high,
        low,
        close,
        volume,
        amount,
    });
    if limit > 0 && bars.len() > limit {
        let excess = bars.len() - limit;
        bars.drain(..excess);
    }
    true
}

fn period_group(period: Period, date: NaiveDate) -> Option<(i32, u32)> {
    match period {
        Period::Week => {
            let week = date.iso_week();
            Some((week.year(), week.week()))
        }
        Period::Month => Some((date.year(), date.month())),
        _ => None,
    }
}

fn stale_period_date(period: Period, bars: &[KlineBar], quote: &Quote) -> Option<NaiveDate> {
    if bars.is_empty() {
        return None;
    }
    let quote_date = quote
        .time
        .as_deref()
        .and_then(parse_quote_datetime)
        .map(|datetime| datetime.date())?;
    let last_date = bars.last().and_then(bar_date)?;
    let quote_group = period_group(period, quote_date)?;
    let last_group = period_group(period, last_date)?;
    (quote_date > last_date && quote_group >= last_group).then_some(quote_date)
}

pub(crate) fn needs_period_bar(bars: &[KlineBar], quote: Option<&Quote>, period: Period) -> bool {
    quote
        .and_then(|quote| stale_period_date(period, bars, quote))
        .is_some()
}

fn aggregate_period_bars(
    daily: &[KlineBar],
    period: Period,
    quote_date: NaiveDate,
) -> Option<KlineBar> {
    let target = period_group(period, quote_date)?;
    let matching: Vec<&KlineBar> = daily
        .iter()
        .filter(|bar| {
            bar_date(bar).is_some_and(|date| {
                date <= quote_date && period_group(period, date) == Some(target)
            })
        })
        .collect();
    let first = matching.first()?;
    let last = matching.last()?;
    if bar_date(last) != Some(quote_date) {
        return None;
    }
    Some(KlineBar {
        time_ms: last.time_ms,
        label: last.label.clone(),
        open: first.open,
        high: matching
            .iter()
            .map(|bar| bar.high)
            .fold(f64::NEG_INFINITY, f64::max),
        low: matching
            .iter()
            .map(|bar| bar.low)
            .fold(f64::INFINITY, f64::min),
        close: last.close,
        volume: matching.iter().map(|bar| bar.volume).sum(),
        amount: matching.iter().map(|bar| bar.amount).sum(),
    })
}

pub(crate) fn append_period_bar_from_daily(
    bars: &mut Vec<KlineBar>,
    daily: &[KlineBar],
    quote: &Quote,
    period: Period,
    limit: usize,
) -> bool {
    let Some(quote_date) = stale_period_date(period, bars, quote) else {
        return false;
    };
    let Some(aggregated) = aggregate_period_bars(daily, period, quote_date) else {
        return false;
    };
    let quote_group = period_group(period, quote_date);
    let last_group = bars
        .last()
        .and_then(bar_date)
        .and_then(|date| period_group(period, date));
    if quote_group == last_group
        && let Some(last) = bars.last_mut()
    {
        *last = aggregated;
        return true;
    }
    bars.push(aggregated);
    if limit > 0 && bars.len() > limit {
        let excess = bars.len() - limit;
        bars.drain(..excess);
    }
    true
}

fn bar_date(bar: &KlineBar) -> Option<NaiveDate> {
    bar.label
        .get(..10)
        .and_then(|label| NaiveDate::parse_from_str(label, "%Y-%m-%d").ok())
        .or_else(|| {
            chrono::DateTime::from_timestamp_millis(bar.time_ms).map(|datetime| datetime.date_naive())
        })
}

pub(crate) fn align_bar_times(
    bars: &mut [KlineBar],
    market: Market,
    period: Period,
    quote: Option<&Quote>,
) {
    if period.is_intraday() || bars.is_empty() {
        return;
    }

    let close_minutes = match market {
        Market::AShare => 15 * 60,
        Market::HongKong | Market::Us => 16 * 60,
    };
    let close_offset_ms = close_minutes as i64 * 60_000;
    let bar_date = |time_ms: i64| {
        chrono::DateTime::from_timestamp_millis(time_ms).map(|datetime| datetime.date_naive())
    };
    let last_date = bar_date(bars[bars.len() - 1].time_ms);
    let last_quote_ms = quote
        .and_then(|quote| quote.time.as_deref())
        .and_then(parse_quote_datetime)
        .filter(|datetime| Some(datetime.date()) == last_date)
        .and_then(|datetime| {
            let midnight = datetime
                .date()
                .and_hms_opt(0, 0, 0)?
                .and_utc()
                .timestamp_millis();
            Some(
                datetime
                    .and_utc()
                    .timestamp_millis()
                    .clamp(midnight, midnight + close_offset_ms),
            )
        });

    let last = bars.len() - 1;
    for (index, bar) in bars.iter_mut().enumerate() {
        let midnight = bar_date(bar.time_ms)
            .and_then(|date| date.and_hms_opt(0, 0, 0))
            .map(|datetime| datetime.and_utc().timestamp_millis())
            .unwrap_or(bar.time_ms);
        let close_ms = midnight + close_offset_ms;
        bar.time_ms = if index == last {
            last_quote_ms.unwrap_or(close_ms)
        } else {
            close_ms
        };
    }
}

fn parse_quote_datetime(value: &str) -> Option<NaiveDateTime> {
    let value = value.trim();
    for format in [
        "%Y%m%d%H%M%S",
        "%Y-%m-%d %H:%M:%S",
        "%Y/%m/%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(datetime) = NaiveDateTime::parse_from_str(value, format) {
            return Some(datetime);
        }
    }
    None
}

pub(crate) fn clean_bars(mut bars: Vec<KlineBar>, limit: usize) -> Vec<KlineBar> {
    bars.retain(|bar| {
        let prices = [bar.open, bar.high, bar.low, bar.close];
        prices.iter().all(|value| value.is_finite() && *value > 0.0)
            && bar.high >= bar.open.max(bar.close)
            && bar.low <= bar.open.min(bar.close)
            && bar.high >= bar.low
            && bar.volume.is_finite()
            && bar.volume >= 0.0
    });

    bars.sort_by_key(|bar| bar.time_ms);

    let mut deduped: Vec<KlineBar> = Vec::with_capacity(bars.len());
    for bar in bars {
        match deduped.last_mut() {
            Some(last) if last.time_ms == bar.time_ms => *last = bar,
            _ => deduped.push(bar),
        }
    }

    if deduped.len() > limit {
        deduped.split_off(deduped.len() - limit)
    } else {
        deduped
    }
}

pub(crate) fn parse_tencent_quote(
    node: &Map<String, Value>,
    symbol: &str,
    market: Market,
) -> Option<Quote> {
    let qt = node.get("qt")?.as_object()?;
    let quote_array = qt.get(symbol).and_then(Value::as_array).or_else(|| {
        qt.values()
            .find_map(|value| value.as_array().filter(|items| items.len() > 34))
    })?;
    let delayed = quote_array
        .first()
        .and_then(Value::as_str)
        .is_some_and(|status| status.to_ascii_lowercase().contains("delay"));
    let name = quote_array.get(1).and_then(Value::as_str)?.to_string();
    let code = quote_array
        .get(2)
        .and_then(value_as_string)
        .unwrap_or_default();
    let price = quote_array.get(3).and_then(value_as_f64)?;
    let prev_close = quote_array.get(4).and_then(value_as_f64);
    let open = quote_array.get(5).and_then(value_as_f64);
    let star_market = market == Market::AShare
        && (symbol.starts_with("sh688") || symbol.starts_with("sh689"));
    let volume_divisor = if star_market { 100.0 } else { 1.0 };
    let volume_at = |index: usize| {
        quote_array
            .get(index)
            .and_then(value_as_f64)
            .map(|value| value / volume_divisor)
    };
    let value_at = |index: usize| quote_array.get(index).and_then(value_as_f64);
    let positive_at = |index: usize| value_at(index).filter(|value| *value > 0.0);
    let volume = volume_at(6);
    let change = value_at(31);
    let change_pct = value_at(32);
    let high = value_at(33);
    let low = value_at(34);
    let mut amount = value_at(37);
    if market == Market::AShare {
        amount = amount.map(|value| value * 10_000.0);
    }
    let time = quote_array.get(30).and_then(value_as_string);
    let levels = |start: usize| -> Vec<QuoteLevel> {
        (0..5)
            .filter_map(|offset| {
                let level_price = value_at(start + offset * 2);
                let level_volume = value_at(start + offset * 2 + 1);
                if level_price.is_none() && level_volume.is_none() {
                    None
                } else {
                    Some(QuoteLevel {
                        price: level_price,
                        volume: level_volume,
                    })
                }
            })
            .collect()
    };

    Some(Quote {
        name,
        code,
        price: Some(price),
        high,
        low,
        open,
        prev_close,
        change,
        change_pct,
        volume,
        amount,
        time,
        delayed,
        volume_unit: Some(
            if market == Market::AShare {
                "手"
            } else {
                "股"
            }
            .to_string(),
        ),
        avg_price: positive_at(51),
        turnover_rate: value_at(38),
        amplitude: value_at(43),
        volume_ratio: value_at(49),
        pe_dynamic: value_at(52),
        pe_static: value_at(53),
        pe_ttm: value_at(39),
        pb: value_at(46),
        total_market_cap: value_at(45).map(|value| value * 100_000_000.0),
        float_market_cap: value_at(44).map(|value| value * 100_000_000.0),
        total_shares: positive_at(73),
        float_shares: positive_at(72),
        limit_up: positive_at(47),
        limit_down: positive_at(48),
        outer_volume: volume_at(7),
        inner_volume: volume_at(8),
        week52_high: positive_at(67),
        week52_low: positive_at(68),
        history_high: None,
        history_low: None,
        dividend_ttm: None,
        dividend_yield_ttm: None,
        beta: None,
        lot_size: if market == Market::AShare && !star_market {
            Some(100.0)
        } else {
            None
        },
        after_hours_volume: volume_at(59),
        after_hours_amount: value_at(58).map(|value| value * 10_000.0),
        commission_ratio: value_at(74),
        commission_diff: value_at(50),
        bids: levels(9),
        asks: levels(19),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligns_daily_bars_to_market_close() {
        let bar = |time_ms: i64| KlineBar {
            time_ms,
            label: String::new(),
            open: 1.0,
            high: 1.0,
            low: 1.0,
            close: 1.0,
            volume: 0.0,
            amount: 0.0,
        };
        let day1 = 1_795_564_800_000;
        let day2 = 1_795_651_200_000;

        let mut bars = vec![bar(day1), bar(day2)];
        let quote = Quote {
            time: Some("20261126103000".to_string()),
            ..Quote::default()
        };
        align_bar_times(&mut bars, Market::AShare, Period::Day, Some(&quote));
        assert_eq!(bars[0].time_ms, day1 + 15 * 3_600_000);
        assert_eq!(bars[1].time_ms, day2 + (10 * 60 + 30) * 60_000);

        let mut bars = vec![bar(day2)];
        let quote = Quote {
            time: Some("20261126161450".to_string()),
            ..Quote::default()
        };
        align_bar_times(&mut bars, Market::AShare, Period::Day, Some(&quote));
        assert_eq!(bars[0].time_ms, day2 + 15 * 3_600_000);

        let mut bars = vec![bar(day1)];
        let quote = Quote {
            time: Some("2026-11-25 16:00:02".to_string()),
            ..Quote::default()
        };
        align_bar_times(&mut bars, Market::Us, Period::Day, Some(&quote));
        assert_eq!(bars[0].time_ms, day1 + 16 * 3_600_000);

        let minute = 1_795_599_300_000;
        let mut bars = vec![bar(minute)];
        align_bar_times(&mut bars, Market::AShare, Period::Min5, Some(&quote));
        assert_eq!(bars[0].time_ms, minute);
    }

    #[test]
    fn cleans_invalid_and_duplicate_bars() {
        let bar = |time_ms: i64, open: f64, high: f64, low: f64, close: f64| KlineBar {
            time_ms,
            label: time_ms.to_string(),
            open,
            high,
            low,
            close,
            volume: 100.0,
            amount: 0.0,
        };

        let bars = vec![
            bar(2, 10.0, 10.5, 9.5, 10.2),
            bar(1, 9.0, 9.5, 8.5, 9.2),
            bar(1, 9.1, 9.6, 8.6, 9.3),
            bar(3, 9.5, 10.0, 9.0, 9.8),
            bar(4, 0.0, 1.0, 0.0, 0.5),
        ];

        let cleaned = clean_bars(bars, 10);
        assert_eq!(cleaned.len(), 3);
        assert_eq!(cleaned[0].time_ms, 1);
        assert_eq!(cleaned[0].close, 9.3);
        assert_eq!(cleaned[1].time_ms, 2);
        assert_eq!(cleaned[2].time_ms, 3);

        let limited = clean_bars(
            vec![
                bar(1, 1.0, 1.2, 0.8, 1.0),
                bar(2, 2.0, 2.2, 1.8, 2.0),
                bar(3, 3.0, 3.2, 2.8, 3.0),
            ],
            2,
        );
        assert_eq!(limited.len(), 2);
        assert_eq!(limited[0].time_ms, 2);
        assert_eq!(limited[1].time_ms, 3);
    }

    fn previous_day_bar() -> KlineBar {
        KlineBar {
            time_ms: 1_798_700_000_000,
            label: "2026-12-30".to_string(),
            open: 11.5,
            high: 11.9,
            low: 11.4,
            close: 11.75,
            volume: 900_000.0,
            amount: 1_000_000_000.0,
        }
    }

    fn quote_with_time(time: &str) -> Quote {
        Quote {
            price: Some(11.51),
            open: Some(11.78),
            high: Some(11.8),
            low: Some(11.43),
            prev_close: Some(11.75),
            volume: Some(657_663.0),
            amount: Some(761_980_000.0),
            time: Some(time.to_string()),
            volume_unit: Some("手".to_string()),
            ..Quote::default()
        }
    }

    #[test]
    fn appends_missing_today_bar_from_quote() {
        let mut bars = vec![previous_day_bar()];
        let quote = quote_with_time("20261231135053");
        let appended = append_quote_bar(
            &mut bars,
            &quote,
            Market::AShare,
            Period::Day,
            1,
            "eastmoney",
            300,
        );
        assert!(appended);
        assert_eq!(bars.len(), 2);
        let bar = bars.last().unwrap();
        assert_eq!(bar.label, "2026-12-31");
        assert_eq!(bar.open, 11.78);
        assert_eq!(bar.high, 11.8);
        assert_eq!(bar.low, 11.43);
        assert_eq!(bar.close, 11.51);
        assert_eq!(bar.volume, 657_663.0);
        assert_eq!(bar.amount, 761_980_000.0);
        let expected_ms = NaiveDate::from_ymd_opt(2026, 12, 31)
            .unwrap()
            .and_hms_opt(13, 50, 53)
            .unwrap()
            .and_utc()
            .timestamp_millis();
        assert_eq!(bar.time_ms, expected_ms);
    }

    #[test]
    fn skips_append_when_today_bar_exists_or_quote_invalid() {
        let mut bars = vec![previous_day_bar()];
        let mut existing = previous_day_bar();
        existing.label = "2026-12-31".to_string();
        bars.push(existing);
        let quote = quote_with_time("20261231135053");
        assert!(!append_quote_bar(
            &mut bars,
            &quote,
            Market::AShare,
            Period::Day,
            1,
            "tencent",
            300,
        ));
        assert_eq!(bars.len(), 2);

        let mut bars = vec![previous_day_bar()];
        let mut pre_open = quote_with_time("20261231092500");
        pre_open.open = Some(0.0);
        pre_open.volume = Some(0.0);
        assert!(!append_quote_bar(
            &mut bars,
            &pre_open,
            Market::AShare,
            Period::Day,
            1,
            "tencent",
            300,
        ));
        assert_eq!(bars.len(), 1);
    }

    #[test]
    fn scales_missing_bar_for_adjusted_daily_kline() {
        let mut last = previous_day_bar();
        last.close = 21.5;
        last.open = 21.0;
        last.high = 21.8;
        last.low = 20.9;
        let mut bars = vec![last];
        let quote = quote_with_time("20261231135053");
        assert!(append_quote_bar(
            &mut bars,
            &quote,
            Market::AShare,
            Period::Day,
            2,
            "eastmoney",
            300,
        ));
        let bar = bars.last().unwrap();
        let factor = 21.5 / 11.75;
        assert!((bar.open - 11.78 * factor).abs() < 1e-9);
        assert!((bar.high - 11.8 * factor).abs() < 1e-9);
        assert!((bar.low - 11.43 * factor).abs() < 1e-9);
        assert!((bar.close - 11.51 * factor).abs() < 1e-9);
    }

    #[test]
    fn converts_ths_quote_volume_and_trims_limit() {
        let mut bars = vec![previous_day_bar()];
        let quote = quote_with_time("20261231135053");
        assert!(append_quote_bar(
            &mut bars,
            &quote,
            Market::AShare,
            Period::Day,
            0,
            "ths",
            1,
        ));
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].label, "2026-12-31");
        assert_eq!(bars[0].volume, 65_766_300.0);
    }

    fn dated_bar(
        label: &str,
        open: f64,
        high: f64,
        low: f64,
        close: f64,
        volume: f64,
    ) -> KlineBar {
        KlineBar {
            time_ms: 0,
            label: label.to_string(),
            open,
            high,
            low,
            close,
            volume,
            amount: volume * close,
        }
    }

    fn sample_daily_bars() -> Vec<KlineBar> {
        vec![
            dated_bar("2026-11-30", 1.0, 99.0, 1.0, 1.0, 9_000.0),
            dated_bar("2026-12-01", 10.5, 10.7, 10.4, 10.6, 50.0),
            dated_bar("2026-12-25", 10.6, 10.9, 10.5, 10.9, 75.0),
            dated_bar("2026-12-28", 11.0, 11.2, 10.8, 11.1, 100.0),
            dated_bar("2026-12-29", 11.1, 11.6, 11.0, 11.4, 200.0),
            dated_bar("2026-12-30", 11.4, 11.9, 11.3, 11.75, 300.0),
            dated_bar("2026-12-31", 11.78, 12.0, 11.43, 11.51, 400.0),
        ]
    }

    #[test]
    fn aggregates_missing_week_and_month_bars_from_daily() {
        let quote = quote_with_time("20261231135053");
        let daily = sample_daily_bars();

        let mut weekly = vec![dated_bar("2026-12-25", 10.6, 10.9, 10.5, 10.9, 75.0)];
        assert!(needs_period_bar(&weekly, Some(&quote), Period::Week));
        assert!(append_period_bar_from_daily(
            &mut weekly,
            &daily,
            &quote,
            Period::Week,
            300
        ));
        let week = weekly.last().unwrap();
        assert_eq!(week.label, "2026-12-31");
        assert_eq!(week.open, 11.0);
        assert_eq!(week.high, 12.0);
        assert_eq!(week.low, 10.8);
        assert_eq!(week.close, 11.51);
        assert_eq!(week.volume, 1_000.0);
        assert!((week.amount - 11_519.0).abs() < 1e-9);

        let mut monthly = vec![dated_bar("2026-11-30", 9.8, 10.2, 9.7, 10.1, 500.0)];
        assert!(needs_period_bar(&monthly, Some(&quote), Period::Month));
        assert!(append_period_bar_from_daily(
            &mut monthly,
            &daily,
            &quote,
            Period::Month,
            300
        ));
        let month = monthly.last().unwrap();
        assert_eq!(month.label, "2026-12-31");
        assert_eq!(month.open, 10.5);
        assert_eq!(month.high, 12.0);
        assert_eq!(month.low, 10.4);
        assert_eq!(month.close, 11.51);
        assert_eq!(month.volume, 1_125.0);

        let mut partial = vec![dated_bar("2026-12-30", 10.2, 10.8, 10.0, 10.5, 80.0)];
        assert!(needs_period_bar(&partial, Some(&quote), Period::Month));
        assert!(append_period_bar_from_daily(
            &mut partial,
            &daily,
            &quote,
            Period::Month,
            1
        ));
        assert_eq!(partial.len(), 1);
        assert_eq!(partial[0].label, "2026-12-31");
        assert_eq!(partial[0].open, 10.5);
        assert_eq!(partial[0].high, 12.0);
        assert_eq!(partial[0].low, 10.4);
        assert_eq!(partial[0].close, 11.51);
        assert_eq!(partial[0].volume, 1_125.0);
    }

    #[test]
    fn skips_period_bar_when_current_period_exists_or_daily_is_incomplete() {
        let quote = quote_with_time("20261231135053");
        let daily = sample_daily_bars();

        let mut weekly = vec![dated_bar("2026-12-31", 10.6, 10.9, 10.5, 10.9, 75.0)];
        assert!(!needs_period_bar(&weekly, Some(&quote), Period::Week));
        assert!(!append_period_bar_from_daily(
            &mut weekly,
            &daily,
            &quote,
            Period::Week,
            300
        ));
        assert_eq!(weekly.len(), 1);

        let mut stale = vec![dated_bar("2026-12-25", 10.6, 10.9, 10.5, 10.9, 75.0)];
        let incomplete: Vec<KlineBar> = daily
            .into_iter()
            .filter(|bar| bar.label != "2026-12-31")
            .collect();
        assert!(!append_period_bar_from_daily(
            &mut stale,
            &incomplete,
            &quote,
            Period::Week,
            300
        ));
        assert_eq!(stale.len(), 1);
        assert!(!needs_period_bar(&stale, Some(&quote), Period::Day));
    }
}
