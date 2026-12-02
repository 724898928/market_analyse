use std::env;

use crate::model::KlineBar;

use super::db::{DB_ENV, open_db};
use super::history::history;
use super::record::{causal_change, direction, record_predictions, success_of};

#[test]
fn direction_classifies_signs() {
    assert_eq!(direction(0.5), 1);
    assert_eq!(direction(-0.5), -1);
    assert_eq!(direction(0.0), 0);
}

#[test]
fn success_matches_direction() {
    assert_eq!(success_of(10.0, 10.5, 11.0), 1);
    assert_eq!(success_of(10.0, 10.5, 9.0), 0);
    assert_eq!(success_of(10.0, 10.0, 10.0), 1);
}

#[test]
fn causal_change_uses_horizon_and_decay() {
    let bars: Vec<KlineBar> = (0..3)
        .map(|index| KlineBar {
            time_ms: index as i64 * 86_400_000,
            label: format!("2026-01-0{}", index + 1),
            open: 10.0,
            high: 12.0,
            low: 9.0,
            close: 10.0 + index as f64,
            volume: 1000.0,
            amount: 10_000.0,
        })
        .collect();
    let ma: Vec<Option<f64>> = vec![None, Some(10.0), Some(11.0)];
    let change = causal_change(&bars, &ma, 2, 2.0).unwrap();
    assert!((change - 1.7).abs() < 1e-9);
}

#[test]
fn history_points_use_single_horizon_prediction() {
    let db = std::env::temp_dir().join(format!(
        "market_analyse_pred_test_{}.db",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&db);
    unsafe {
        env::set_var(DB_ENV, db.to_str().unwrap());
    }

    let bars: Vec<KlineBar> = (0..40)
        .map(|index| KlineBar {
            time_ms: index as i64 * 86_400_000,
            label: format!("2026-01-{:02}", index + 1),
            open: 10.0,
            high: 11.0,
            low: 9.0,
            close: 10.0 + index as f64 * 0.1 + (index % 3) as f64 * 0.5,
            volume: 1000.0,
            amount: 10_000.0,
        })
        .collect();
    let series = [("ma5", 5usize), ("ma10", 10), ("ma20", 20)];
    record_predictions("TEST", "101", "test", "index", &bars, &series).unwrap();

    let target_time = bars[10].time_ms;
    let conn = open_db().unwrap();
    let mut statement = conn
        .prepare(
            "SELECT horizon, predicted FROM predictions
             WHERE symbol='TEST' AND series='ma5' AND target_time_ms=?1 ORDER BY horizon",
        )
        .unwrap();
    let rows: Vec<(i64, f64)> = statement
        .query_map([target_time], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(|row| row.unwrap())
        .collect();
    drop(statement);
    drop(conn);

    let history = history("TEST", Some("101"), Some("test"), Some("index"), 100).unwrap();
    assert_eq!(history.total, history.evaluated);
    assert_eq!(history.points.len(), 34);
    let point = history
        .points
        .iter()
        .find(|point| point.time_ms == target_time)
        .unwrap();
    let expected = rows.iter().find(|row| row.0 == 1).unwrap().1;
    assert_eq!(point.ma5_pred, Some(expected));
    assert!(rows.len() > 1);
    let _ = std::fs::remove_file(&db);
}
