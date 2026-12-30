use chrono::NaiveDateTime;
use serde_json::{Map, Value};

use crate::market::util::{value_as_f64, value_as_string};
use crate::model::{KlineBar, Market, Period, Quote, QuoteLevel};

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
}
