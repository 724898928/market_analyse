use chrono::Utc;
use rusqlite::params;

use super::db::open_db;
use crate::control::deriv::moving_average;
use crate::model::KlineBar;

const MAX_BARS: usize = 120;
const MOMENTUM_DECAY: f64 = 0.85;

pub type SeriesInput<'a> = (&'a str, usize);

pub(crate) fn direction(value: f64) -> i8 {
    if value > 1e-9 {
        1
    } else if value < -1e-9 {
        -1
    } else {
        0
    }
}

pub(crate) fn success_of(base: f64, predicted: f64, actual: f64) -> i64 {
    if direction(predicted - base) == direction(actual - base) {
        1
    } else {
        0
    }
}

pub(crate) fn causal_change(
    bars: &[KlineBar],
    ma: &[Option<f64>],
    index: usize,
    horizon: f64,
) -> Option<f64> {
    if index == 0 {
        return None;
    }
    let current = ma[index]?;
    let previous = ma[index - 1]?;
    if !current.is_finite() || !previous.is_finite() {
        return None;
    }
    let ma_change = current - previous;
    let close_change = bars[index].close - bars[index - 1].close;
    let damping = if ma_change * close_change > 0.0 {
        1.0
    } else {
        0.3
    };
    Some(ma_change * horizon * MOMENTUM_DECAY * damping)
}

pub fn record_predictions(
    symbol: &str,
    period: &str,
    source: &str,
    mode: &str,
    bars: &[KlineBar],
    series: &[SeriesInput<'_>],
) -> Result<(), String> {
    if bars.len() < 3 || series.is_empty() {
        return Ok(());
    }

    let mut conn = open_db()?;
    let transaction = conn.transaction().map_err(|error| error.to_string())?;
    let closes: Vec<f64> = bars.iter().map(|bar| bar.close).collect();
    let mas: Vec<Vec<Option<f64>>> = series
        .iter()
        .map(|(_, window)| moving_average(&closes, *window))
        .collect();
    let created_at = Utc::now().to_rfc3339();
    let start = bars.len().saturating_sub(MAX_BARS);

    {
        let mut statement = transaction
            .prepare(
                "INSERT INTO predictions (
                     symbol, period, source, mode, series, base_time_ms, base_date,
                     base_value, horizon, delta, predicted, target_time_ms, target_date,
                     actual, absolute_error, success, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
                 ON CONFLICT(symbol, period, source, mode, series, base_time_ms, horizon, target_time_ms)
                 DO UPDATE SET
                     base_value=excluded.base_value, delta=excluded.delta,
                     predicted=excluded.predicted, target_date=excluded.target_date,
                     actual=excluded.actual, absolute_error=excluded.absolute_error,
                     success=excluded.success, created_at=excluded.created_at",
            )
            .map_err(|error| error.to_string())?;

        for index in start..bars.len() {
            for (series_index, (name, _)) in series.iter().enumerate() {
                let Some(base_value) = mas[series_index][index].filter(|value| value.is_finite())
                else {
                    continue;
                };
                for horizon in 1..=3i64 {
                    let target_index = index + horizon as usize;
                    if target_index >= bars.len() {
                        continue;
                    }
                    let delta = horizon as f64;
                    let actual = match mas[series_index][target_index] {
                        Some(value) if value.is_finite() => value,
                        _ => continue,
                    };
                    let change = match causal_change(bars, &mas[series_index], index, delta) {
                        Some(value) => value,
                        None => continue,
                    };
                    let predicted = base_value + change;
                    if !predicted.is_finite() {
                        continue;
                    }
                    let absolute_error = (predicted - actual).abs();
                    let success = success_of(base_value, predicted, actual);

                    statement
                        .execute(params![
                            symbol,
                            period,
                            source,
                            mode,
                            name,
                            bars[index].time_ms,
                            bars[index].label.as_str(),
                            base_value,
                            horizon,
                            delta,
                            predicted,
                            bars[target_index].time_ms,
                            bars[target_index].label.as_str(),
                            actual,
                            absolute_error,
                            success,
                            created_at,
                        ])
                        .map_err(|error| error.to_string())?;
                }
            }
        }
    }

    transaction.commit().map_err(|error| error.to_string())
}
