use std::cmp::Ordering;

use axum::Json;
use axum::extract::State;
use serde::Serialize;
use tokio::task::JoinSet;

use super::{ApiError, AppState};
use crate::control::deriv::{derivatives_sparse, moving_average};
use crate::market::{fetch_daily_leaders, fetch_market_bars, parse_symbol};
use crate::model::{DataSource, KlineBar, Period};

const NEAR_ZERO_RATIO: f64 = 0.001;

#[derive(Serialize)]
pub struct TaskSignal {
    current: f64,
    predicted: f64,
    direction: String,
    d1: f64,
    previous_d1: Option<f64>,
    neg_to_zero: bool,
}

#[derive(Serialize)]
pub struct TaskStock {
    code: String,
    symbol: String,
    name: String,
    price: Option<f64>,
    change_pct: Option<f64>,
    boards: Option<i64>,
    industry: Option<String>,
    ma5: TaskSignal,
    ma10: TaskSignal,
    ma20: TaskSignal,
}

#[derive(Serialize)]
pub struct TaskBoard {
    date: String,
    total: usize,
    matched: usize,
    items: Vec<TaskStock>,
}

fn task_signal(bars: &[KlineBar], window: usize) -> Option<TaskSignal> {
    if bars.len() <= window {
        return None;
    }
    let closes: Vec<f64> = bars.iter().map(|bar| bar.close).collect();
    let ma = moving_average(&closes, window);
    let day_ms = Period::Day.time_divisor() * 1000.0;
    let x_axis: Vec<f64> = bars.iter().map(|bar| bar.time_ms as f64 / day_ms).collect();
    let pairs = derivatives_sparse(&x_axis, &ma, 1).ok()?;
    let last = ma.len() - 1;
    let current = ma[last]?;
    let previous = ma[last - 1]?;
    if !current.is_finite() || !previous.is_finite() {
        return None;
    }
    let d1 = pairs[last]?.first;
    if !d1.is_finite() {
        return None;
    }
    let previous_d1 = pairs[last - 1]
        .map(|pair| pair.first)
        .filter(|value| value.is_finite());
    let change = current - previous;
    let close_change = closes[last] - closes[last - 1];
    let damping = if change * close_change > 0.0 {
        1.0
    } else {
        0.3
    };
    let direction = if change > 1e-9 {
        "上行"
    } else if change < -1e-9 {
        "下行"
    } else {
        "持平"
    };
    let near_zero_tolerance = NEAR_ZERO_RATIO * current.abs();
    let neg_to_zero = previous_d1
        .is_some_and(|value| value < -near_zero_tolerance)
        && d1.abs() <= near_zero_tolerance;
    Some(TaskSignal {
        current,
        predicted: current + change * damping,
        direction: direction.to_string(),
        d1,
        previous_d1,
        neg_to_zero,
    })
}

pub async fn api_task(State(state): State<AppState>) -> Result<Json<TaskBoard>, ApiError> {
    let board = fetch_daily_leaders(&state.http, 1, 100, None)
        .await
        .map_err(ApiError::Upstream)?;
    let client = state.http.clone();
    let mut matched = Vec::new();

    for chunk in board.items.chunks(25) {
        let mut tasks = JoinSet::new();
        for leader in chunk {
            let symbol = leader.symbol.clone();
            let info = match parse_symbol(&symbol) {
                Ok(info) => info,
                Err(_) => continue,
            };
            let client = client.clone();
            let leader = leader.clone();
            tasks.spawn(async move {
                let data =
                    fetch_market_bars(&client, &info, Period::Day, 30, 1, DataSource::Auto)
                        .await
                        .ok()?;
                let ma5 = task_signal(&data.bars, 5)?;
                let ma10 = task_signal(&data.bars, 10)?;
                let ma20 = task_signal(&data.bars, 20)?;
                Some(TaskStock {
                    code: leader.code,
                    symbol: leader.symbol,
                    name: leader.name,
                    price: leader.price,
                    change_pct: leader.change_pct,
                    boards: leader.boards,
                    industry: leader.industry,
                    ma5,
                    ma10,
                    ma20,
                })
            });
        }
        while let Some(result) = tasks.join_next().await {
            if let Ok(Some(item)) = result {
                matched.push(item);
            }
        }
    }

    matched.sort_by(|a, b| {
        b.boards
            .unwrap_or(0)
            .cmp(&a.boards.unwrap_or(0))
            .then_with(|| {
                b.change_pct
                    .unwrap_or(0.0)
                    .partial_cmp(&a.change_pct.unwrap_or(0.0))
                    .unwrap_or(Ordering::Equal)
            })
    });

    Ok(Json(TaskBoard {
        date: board.date,
        total: board.total,
        matched: matched.len(),
        items: matched,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY_MS: i64 = 86_400_000;

    fn bars_from_closes(closes: &[f64]) -> Vec<KlineBar> {
        let days: Vec<i64> = (0..closes.len()).map(|index| index as i64).collect();
        bars_from_closes_with_days(closes, &days)
    }

    fn bars_from_closes_with_days(closes: &[f64], days: &[i64]) -> Vec<KlineBar> {
        closes
            .iter()
            .zip(days.iter())
            .map(|(&close, &day)| KlineBar {
                time_ms: day * DAY_MS,
                label: day.to_string(),
                open: close,
                high: close,
                low: close,
                close,
                volume: 0.0,
                amount: 0.0,
            })
            .collect()
    }

    #[test]
    fn detects_d1_from_negative_to_near_zero() {
        let signal = task_signal(
            &bars_from_closes(&[10.0, 10.0, 10.0, 10.0, 10.0, 9.0, 8.0, 10.02]),
            5,
        )
        .unwrap();
        assert!((signal.d1 - 0.004).abs() < 1e-9);
        assert!((signal.previous_d1.unwrap() + 0.198).abs() < 1e-9);
        assert!(signal.neg_to_zero);
        assert_eq!(signal.direction, "上行");
    }

    #[test]
    fn uses_calendar_time_for_derivative_across_multi_day_gap() {
        let signal = task_signal(
            &bars_from_closes_with_days(
                &[10.0, 10.0, 10.0, 10.0, 10.0, 9.0, 8.0, 10.1],
                &[0, 1, 2, 3, 4, 5, 6, 9],
            ),
            5,
        )
        .unwrap();
        assert!((signal.d1 - 0.02 / 3.0).abs() < 1e-9);
        assert!(signal.previous_d1.unwrap() < -0.1);
        assert!(signal.neg_to_zero);
    }

    #[test]
    fn rejects_negative_d1_that_is_not_near_zero() {
        let signal = task_signal(
            &bars_from_closes(&[10.0, 10.0, 10.0, 10.0, 10.0, 9.0, 8.0, 7.0]),
            5,
        )
        .unwrap();
        assert!(!signal.neg_to_zero);
    }

    #[test]
    fn rejects_near_zero_that_did_not_come_from_negative_d1() {
        let signal = task_signal(
            &bars_from_closes(&[10.0, 10.0, 10.0, 10.0, 10.0, 11.0, 12.0, 10.0]),
            5,
        )
        .unwrap();
        assert!(signal.d1.abs() < 1e-9);
        assert!(signal.previous_d1.unwrap() > 0.0);
        assert!(!signal.neg_to_zero);
    }

    #[test]
    fn rejects_previous_d1_already_inside_near_zero_band() {
        let signal = task_signal(
            &bars_from_closes(&[10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 9.99, 10.0]),
            5,
        )
        .unwrap();
        assert!(signal.previous_d1.unwrap() < 0.0);
        assert!(signal.d1.abs() < 1e-9);
        assert!(!signal.neg_to_zero);
    }
}
