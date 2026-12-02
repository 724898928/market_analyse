use chrono::{DateTime, NaiveDate, TimeZone};
use chrono_tz::Tz;
use serde_json::Value;

use crate::market::util::value_as_f64;
use crate::model::{KlineBar, Market, Period};

pub(crate) fn futu_ktype(period: Period) -> u8 {
    match period {
        Period::Min1 => 1,
        Period::Min5 => 6,
        Period::Min15 => 7,
        Period::Min30 => 8,
        Period::Min60 => 9,
        Period::Day => 2,
        Period::Week => 3,
        Period::Month => 4,
    }
}

pub(crate) fn futu_autype(market: Market, period: Period, adjust: u8) -> u8 {
    if market == Market::AShare && !period.is_intraday() {
        match adjust {
            1 => 1,
            2 => 2,
            _ => 0,
        }
    } else {
        0
    }
}

fn futu_market_timezone(market: Market) -> Tz {
    match market {
        Market::AShare => chrono_tz::Asia::Shanghai,
        Market::HongKong => chrono_tz::Asia::Hong_Kong,
        Market::Us => chrono_tz::America::New_York,
    }
}

pub(crate) fn format_futu_time(time_ms: i64, market: Market, format: &str) -> Option<String> {
    let datetime = DateTime::from_timestamp_millis(time_ms)?;
    Some(
        datetime
            .with_timezone(&futu_market_timezone(market))
            .format(format)
            .to_string(),
    )
}

fn market_midnight_ms(date: NaiveDate, market: Market) -> Option<i64> {
    let naive = date.and_hms_opt(0, 0, 0)?;
    futu_market_timezone(market)
        .from_local_datetime(&naive)
        .earliest()
        .map(|datetime| datetime.timestamp_millis())
}

fn parse_futu_date_value(value: Option<&Value>, market: Market) -> Option<NaiveDate> {
    match value? {
        Value::Number(number) => {
            let number = number.as_i64()?;
            if (19_000_101..=21_001_231).contains(&number) {
                NaiveDate::from_ymd_opt(
                    (number / 10_000) as i32,
                    ((number / 100) % 100) as u32,
                    (number % 100) as u32,
                )
            } else {
                DateTime::from_timestamp_millis(number).map(|datetime| {
                    datetime
                        .with_timezone(&futu_market_timezone(market))
                        .date_naive()
                })
            }
        }
        Value::String(text) => {
            for format in ["%Y%m%d", "%Y-%m-%d"] {
                if let Ok(date) = NaiveDate::parse_from_str(text.trim(), format) {
                    return Some(date);
                }
            }
            None
        }
        _ => None,
    }
}

fn futu_date_label(item: &Value, time_ms: i64, market: Market) -> Option<String> {
    parse_futu_date_value(item.get("date"), market)
        .map(|date| date.format("%Y-%m-%d").to_string())
        .or_else(|| format_futu_time(time_ms, market, "%Y-%m-%d"))
}

pub(crate) fn parse_futu_bars(list: &[Value], market: Market, period: Period) -> Vec<KlineBar> {
    let mut bars = Vec::with_capacity(list.len());

    for item in list {
        let date_value = item.get("date");
        let time_ms = item
            .get("time_key")
            .and_then(Value::as_i64)
            .or_else(|| {
                date_value
                    .and_then(Value::as_i64)
                    .filter(|number| *number > 1_000_000_000_000)
            })
            .or_else(|| {
                parse_futu_date_value(date_value, market)
                    .and_then(|date| market_midnight_ms(date, market))
            });
        let Some(time_ms) = time_ms else {
            continue;
        };
        let (Some(open), Some(close), Some(high), Some(low), Some(volume)) = (
            item.get("open")
                .or_else(|| item.get("open_price"))
                .and_then(value_as_f64),
            item.get("close")
                .or_else(|| item.get("close_price"))
                .and_then(value_as_f64),
            item.get("high")
                .or_else(|| item.get("high_price"))
                .and_then(value_as_f64),
            item.get("low")
                .or_else(|| item.get("low_price"))
                .and_then(value_as_f64),
            item.get("volume").and_then(value_as_f64),
        ) else {
            continue;
        };
        let amount = item.get("turnover").and_then(value_as_f64).unwrap_or(0.0);
        let label = if period.is_intraday() {
            format_futu_time(time_ms, market, "%Y-%m-%d %H:%M")
                .or_else(|| futu_date_label(item, time_ms, market))
                .unwrap_or_default()
        } else {
            futu_date_label(item, time_ms, market).unwrap_or_default()
        };

        bars.push(KlineBar {
            time_ms,
            label,
            open,
            high,
            low,
            close,
            volume,
            amount,
        });
    }

    bars
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_futu_bars_and_periods() {
        let list = vec![
            json!({
                "time_key": 1_795_564_800_000_i64,
                "date": 20261125,
                "open": 10.0,
                "close": 10.5,
                "high": 10.8,
                "low": 9.9,
                "volume": 100,
                "turnover": 1000.0,
                "name": "测试",
            }),
            json!({
                "time_key": 1_795_651_200_000_i64,
                "date": 20261126,
                "open_price": 10.5,
                "close_price": 10.6,
                "high_price": 10.9,
                "low_price": 10.4,
                "volume": 200,
                "turnover": 2000.0,
            }),
        ];

        let bars = parse_futu_bars(&list, Market::AShare, Period::Day);
        assert_eq!(bars.len(), 2);
        assert_eq!(bars[0].label, "2026-11-25");
        assert_eq!(bars[0].open, 10.0);
        assert_eq!(bars[1].label, "2026-11-26");
        assert_eq!(bars[1].close, 10.6);
        assert_eq!(bars[1].amount, 2000.0);

        assert_eq!(futu_ktype(Period::Min5), 6);
        assert_eq!(futu_ktype(Period::Day), 2);
        assert_eq!(futu_autype(Market::AShare, Period::Day, 1), 1);
        assert_eq!(futu_autype(Market::Us, Period::Day, 1), 0);
    }
}
