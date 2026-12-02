use std::collections::BTreeMap;

use rusqlite::params;
use serde::Serialize;

use super::db::open_db;

#[derive(Serialize)]
pub struct PredictionHistory {
    pub total: usize,
    pub evaluated: usize,
    pub successes: usize,
    pub success_rate: Option<f64>,
    pub mae: Option<f64>,
    pub rmse: Option<f64>,
    pub by_series: Vec<GroupStat>,
    pub by_horizon: Vec<GroupStat>,
    pub points: Vec<HistoryPoint>,
}

#[derive(Serialize)]
pub struct GroupStat {
    pub name: String,
    pub evaluated: usize,
    pub successes: usize,
    pub success_rate: Option<f64>,
    pub mae: Option<f64>,
}

#[derive(Serialize)]
pub struct HistoryPoint {
    pub time_ms: i64,
    pub date: String,
    pub ma5_pred: Option<f64>,
    pub ma5_actual: Option<f64>,
    pub ma10_pred: Option<f64>,
    pub ma10_actual: Option<f64>,
    pub ma20_pred: Option<f64>,
    pub ma20_actual: Option<f64>,
}

struct RowData {
    series: String,
    horizon: i64,
    predicted: f64,
    actual: f64,
    abs_error: f64,
    success: Option<i64>,
    time_ms: i64,
    date: String,
}

fn mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let mut count = 0usize;
    let mut sum = 0.0;
    for value in values {
        sum += value;
        count += 1;
    }
    (count > 0).then_some(sum / count as f64)
}

fn stat_from(name: String, rows: &[&RowData]) -> GroupStat {
    let evaluated = rows.len();
    let successes = rows.iter().filter(|row| row.success == Some(1)).count();
    GroupStat {
        name,
        evaluated,
        successes,
        success_rate: (evaluated > 0).then_some(successes as f64 / evaluated as f64 * 100.0),
        mae: mean(rows.iter().map(|row| row.abs_error)),
    }
}

pub fn history(
    symbol: &str,
    period: Option<&str>,
    source: Option<&str>,
    mode: Option<&str>,
    limit: usize,
) -> Result<PredictionHistory, String> {
    let conn = open_db()?;
    let mut statement = conn
        .prepare(
            "SELECT series, horizon, predicted, actual, absolute_error,
                    success, target_time_ms, target_date
             FROM predictions
             WHERE symbol=?1
               AND (?2 IS NULL OR period=?2)
               AND (?3 IS NULL OR source=?3)
               AND (?4 IS NULL OR mode=?4)
               AND actual IS NOT NULL
             ORDER BY target_time_ms, series, horizon",
        )
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map(params![symbol, period, source, mode], |row| {
            Ok(RowData {
                series: row.get(0)?,
                horizon: row.get(1)?,
                predicted: row.get(2)?,
                actual: row.get(3)?,
                abs_error: row.get(4)?,
                success: row.get(5)?,
                time_ms: row.get(6)?,
                date: row.get(7)?,
            })
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;

    let row_refs: Vec<&RowData> = rows.iter().collect();
    let evaluated = rows.len();
    let successes = row_refs.iter().filter(|row| row.success == Some(1)).count();
    let mae = mean(rows.iter().map(|row| row.abs_error));
    let rmse = mean(rows.iter().map(|row| row.abs_error * row.abs_error)).map(|value| value.sqrt());

    let mut by_series: BTreeMap<String, Vec<&RowData>> = BTreeMap::new();
    let mut by_horizon: BTreeMap<i64, Vec<&RowData>> = BTreeMap::new();
    for row in &row_refs {
        by_series.entry(row.series.clone()).or_default().push(row);
        by_horizon.entry(row.horizon).or_default().push(row);
    }
    let by_series = by_series
        .into_iter()
        .map(|(name, rows)| stat_from(name, &rows))
        .collect();
    let by_horizon = by_horizon
        .into_iter()
        .map(|(horizon, rows)| stat_from(format!("未来{horizon}根"), &rows))
        .collect();

    let mut grouped: BTreeMap<i64, BTreeMap<String, &RowData>> = BTreeMap::new();
    for row in &row_refs {
        if row.horizon != 1 {
            continue;
        }
        grouped
            .entry(row.time_ms)
            .or_default()
            .entry(row.series.clone())
            .or_insert(row);
    }
    let mut points: Vec<HistoryPoint> = grouped
        .into_iter()
        .map(|(time_ms, by_series)| {
            let date = by_series
                .values()
                .next()
                .map(|row| row.date.clone())
                .unwrap_or_default();
            let mut point = HistoryPoint {
                time_ms,
                date,
                ma5_pred: None,
                ma5_actual: None,
                ma10_pred: None,
                ma10_actual: None,
                ma20_pred: None,
                ma20_actual: None,
            };
            for (name, row) in by_series {
                match name.as_str() {
                    "ma5" => {
                        point.ma5_pred = Some(row.predicted);
                        point.ma5_actual = Some(row.actual);
                    }
                    "ma10" => {
                        point.ma10_pred = Some(row.predicted);
                        point.ma10_actual = Some(row.actual);
                    }
                    "ma20" => {
                        point.ma20_pred = Some(row.predicted);
                        point.ma20_actual = Some(row.actual);
                    }
                    _ => {}
                }
            }
            point
        })
        .collect();
    let skip = points.len().saturating_sub(limit);
    points = points.into_iter().skip(skip).collect();

    let mut total_statement = conn
        .prepare(
            "SELECT COUNT(*) FROM predictions WHERE symbol=?1 AND (?2 IS NULL OR period=?2) AND (?3 IS NULL OR source=?3) AND (?4 IS NULL OR mode=?4)",
        )
        .map_err(|error| error.to_string())?;
    let total = total_statement
        .query_row(params![symbol, period, source, mode], |row| {
            row.get::<_, i64>(0)
        })
        .map_err(|error| error.to_string())? as usize;

    Ok(PredictionHistory {
        total,
        evaluated,
        successes,
        success_rate: (evaluated > 0).then_some(successes as f64 / evaluated as f64 * 100.0),
        mae,
        rmse,
        by_series,
        by_horizon,
        points,
    })
}
