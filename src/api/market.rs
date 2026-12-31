use axum::Json;
use axum::extract::{Query, State};

use super::dto::{
    BarOut, DerivOut, KlineQuery, KlineResponse, LeadersQuery, QuoteQuery, SeriesOut,
};
use super::holders::load_holder_info;
use super::{ApiError, AppState, resolve_symbol_query};
use crate::control::chip::{DEFAULT_BINS, chip_distribution};
use crate::control::deriv::{derivatives_sparse, moving_average as moving_average_series};
use crate::market::{
    fetch_daily_leaders, fetch_market_data, fetch_quote, parse_symbol,
};
use crate::model::{DataSource, HolderInfo, KlineBar, Market, Period, Quote};
use crate::prediction;

pub async fn api_kline(
    State(state): State<AppState>,
    Query(query): Query<KlineQuery>,
) -> Result<Json<KlineResponse>, ApiError> {
    let symbol = query
        .symbol
        .unwrap_or_else(|| "sh600000".to_string())
        .trim()
        .to_string();
    if symbol.is_empty() {
        return Err(ApiError::BadRequest("请输入股票名称或代码".to_string()));
    }
    let symbol = resolve_symbol_query(&state, &symbol).await?.symbol;
    let source = DataSource::parse(query.source.as_deref()).map_err(ApiError::BadRequest)?;

    let period =
        Period::parse(query.period.as_deref().unwrap_or("101")).map_err(ApiError::BadRequest)?;
    let limit = query.limit.unwrap_or(300).clamp(3, 2000);
    let adjust = query.adjust.unwrap_or(1);
    if adjust > 2 {
        return Err(ApiError::BadRequest("复权参数只能是 0、1 或 2".to_string()));
    }
    let smooth = query.smooth.unwrap_or(1).clamp(1, 60);
    let mode = query.mode.unwrap_or_else(|| "time".to_string());
    if mode != "time" && mode != "index" && mode != "trading" {
        return Err(ApiError::BadRequest(
            "mode 只能是 time、trading 或 index".to_string(),
        ));
    }

    let symbol_info = parse_symbol(&symbol).map_err(ApiError::BadRequest)?;
    let (adjust_applied, adjust_note) = effective_adjust(symbol_info.market, period, adjust, source);
    let holder_task = {
        let http = state.http.clone();
        let symbol_info = symbol_info.clone();
        let symbol_key = symbol.clone();
        tokio::spawn(async move {
            load_holder_info(
                &http,
                &symbol_info,
                &symbol_key,
                false,
                std::time::Duration::from_secs(5 * 60),
            )
            .await
        })
    };
    let holder_future = async {
        match tokio::time::timeout(
            std::time::Duration::from_millis(1000),
            holder_task,
        )
        .await
        {
            Ok(Ok(info)) => info,
            _ => None,
        }
    };
    let (data, holder) = tokio::join!(
        fetch_market_data(
            &state.http,
            &symbol_info,
            period,
            limit,
            adjust_applied,
            source,
        ),
        holder_future,
    );
    let data = data.map_err(ApiError::Upstream)?;

    build_response(
        symbol,
        data.name,
        data.source,
        period,
        adjust_applied,
        adjust,
        adjust_note,
        smooth,
        &mode,
        data.bars,
        data.quote,
        holder,
        data.verification,
    )
    .map(Json)
}

fn effective_adjust(
    market: Market,
    period: Period,
    requested: u8,
    source: DataSource,
) -> (u8, Option<String>) {
    if requested == 0 {
        return (0, None);
    }
    if market == Market::AShare && !period.is_intraday() {
        if source == DataSource::Sina {
            return (
                0,
                Some("新浪财经仅提供不复权数据，已按不复权处理".to_string()),
            );
        }
        return (requested, None);
    }
    if period.is_intraday() {
        (0, Some("分钟K线仅提供不复权数据".to_string()))
    } else {
        (0, Some("港股/美股仅提供不复权数据".to_string()))
    }
}

pub async fn api_quote(
    State(state): State<AppState>,
    Query(query): Query<QuoteQuery>,
) -> Result<Json<Quote>, ApiError> {
    let symbol = query
        .symbol
        .unwrap_or_else(|| "sh600000".to_string())
        .trim()
        .to_string();
    if symbol.is_empty() {
        return Err(ApiError::BadRequest("请输入股票名称或代码".to_string()));
    }
    let symbol = resolve_symbol_query(&state, &symbol).await?.symbol;
    let source = DataSource::parse(query.source.as_deref()).map_err(ApiError::BadRequest)?;
    let symbol_info = parse_symbol(&symbol).map_err(ApiError::BadRequest)?;
    fetch_quote(&state.http, &symbol_info, source)
        .await
        .map(Json)
        .map_err(ApiError::Upstream)
}

pub async fn api_leaders(
    State(state): State<AppState>,
    Query(query): Query<LeadersQuery>,
) -> Result<Json<crate::model::LeaderBoard>, ApiError> {
    let page = query.page.unwrap_or(1).max(1);
    let page_size = query.page_size.unwrap_or(10).clamp(1, 50);
    fetch_daily_leaders(&state.http, page, page_size, query.industry.as_deref())
        .await
        .map(Json)
        .map_err(ApiError::Upstream)
}

#[allow(clippy::too_many_arguments)]
fn build_response(
    symbol: String,
    name: String,
    source: &str,
    period: Period,
    adjust: u8,
    adjust_requested: u8,
    adjust_note: Option<String>,
    smooth: usize,
    mode: &str,
    bars: Vec<KlineBar>,
    quote: Option<Quote>,
    holder: Option<HolderInfo>,
    verification: Option<crate::model::DataVerification>,
) -> Result<KlineResponse, ApiError> {
    if bars.len() < 3 {
        return Err(ApiError::Upstream(
            "有效K线数量不足，至少需要3根".to_string(),
        ));
    }
    let _ = prediction::record_analysis(&symbol, &name);
    let (unit, x_axis) = match mode {
        "index" => (
            "根".to_string(),
            (0..bars.len())
                .map(|index| index as f64)
                .collect::<Vec<_>>(),
        ),
        "trading" => {
            let (unit, step) = if period.is_intraday() {
                ("分钟".to_string(), period.minutes() as f64)
            } else {
                let unit = match period {
                    Period::Day => "交易日",
                    Period::Week => "周",
                    Period::Month => "月",
                    _ => unreachable!(),
                };
                (unit.to_string(), 1.0)
            };
            (
                unit,
                (0..bars.len())
                    .map(|index| index as f64 * step)
                    .collect::<Vec<_>>(),
            )
        }
        _ => {
            let divisor = period.time_divisor();
            (
                period.time_unit().to_string(),
                bars.iter()
                    .map(|bar| bar.time_ms as f64 / 1000.0 / divisor)
                    .collect::<Vec<_>>(),
            )
        }
    };

    let closes: Vec<f64> = bars.iter().map(|bar| bar.close).collect();
    let series = |window: usize| -> Result<SeriesOut, ApiError> {
        let values = moving_average_series(&closes, window);
        let pairs = derivatives_sparse(&x_axis, &values, smooth).map_err(ApiError::BadRequest)?;
        Ok(SeriesOut {
            d1: pairs
                .iter()
                .map(|pair| (*pair).map(|value| value.first))
                .collect(),
            d2: pairs
                .iter()
                .map(|pair| (*pair).map(|value| value.second))
                .collect(),
        })
    };

    let deriv = DerivOut {
        ma5: series(5)?,
        ma10: series(10)?,
        ma20: series(20)?,
    };

    let series_data = [("ma5", 5usize), ("ma10", 10usize), ("ma20", 20usize)];
    let _ = prediction::record_predictions(
        &symbol,
        period.klt(),
        source,
        mode,
        &bars,
        &series_data,
    );

    let chip = chip_distribution(&bars, DEFAULT_BINS);

    let out_bars = bars
        .into_iter()
        .map(|bar| BarOut {
            t: bar.time_ms,
            date: bar.label,
            open: bar.open,
            high: bar.high,
            low: bar.low,
            close: bar.close,
            volume: bar.volume,
        })
        .collect();

    Ok(KlineResponse {
        symbol,
        name,
        fetched_at: chrono::Local::now()
            .format("%Y-%m-%d %H:%M:%S")
            .to_string(),
        period: period.klt().to_string(),
        period_label: period.label().to_string(),
        adjust,
        adjust_requested,
        adjust_note,
        smooth,
        mode: mode.to_string(),
        unit2: format!("{unit}²"),
        unit,
        source: source.to_string(),
        bars: out_bars,
        deriv,
        chip,
        quote,
        holder,
        verification,
    })
}
