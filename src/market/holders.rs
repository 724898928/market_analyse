use chrono::Local;
use serde_json::Value;

use crate::market::cninfo::{self, CninfoHolderReport};
use crate::market::eastmoney::decode_eastmoney_text;
use crate::market::util::{fetch_url, value_as_f64, value_as_string};
use crate::model::verification::normalize_text;
use crate::model::{
    HolderInfo, HolderPoint, HolderReport, HolderRow, SymbolInfo, VerificationBuilder,
};

const HOLDERS_URL: &str = "https://datacenter-web.eastmoney.com/api/data/v1/get";
const HOLDERS_ALT_URL: &str = "https://datacenter.eastmoney.com/securities/api/data/v1/get";
const HOLDERNUM_URL: &str = "https://datacenter-web.eastmoney.com/api/data/v1/get";
const FFLOW_URL: &str = "https://push2.eastmoney.com/api/qt/stock/fflow/daykline/get";

const INSTITUTION_TYPES: &[&str] = &[
    "基金", "保险", "社保", "券商", "证券", "信托", "银行", "QFII", "阳光私募", "私募", "养老金",
    "年金", "财务公司", "外资", "机构",
];
const INSTITUTION_NAME_KEYS: &[&str] = &[
    "基金", "保险", "社保", "证券", "信托", "银行", "资产管理", "QFII", "香港中央结算", "养老金",
    "年金", "私募", "投资管理",
];

struct ReportSnapshot {
    report_date: String,
    notice_date: Option<String>,
    holding_ratio: Option<f64>,
    float_shares: Option<f64>,
    top_holder_ratio: Option<f64>,
    institution_ratio: Option<f64>,
    top_holder_type: String,
    holders: Vec<HolderRow>,
}

pub(crate) fn eastmoney_secucode(symbol: &SymbolInfo) -> Option<(String, String)> {
    let secid = symbol.eastmoney_secids.first()?;
    let (market, code) = secid.split_once('.')?;
    let suffix = match market {
        "1" => "SH",
        "0" if code.starts_with("4")
            || code.starts_with("8")
            || code.starts_with("920") =>
        {
            "BJ"
        }
        "0" => "SZ",
        _ => return None,
    };
    Some((secid.to_string(), format!("{code}.{suffix}")))
}

pub(crate) async fn fetch_eastmoney_holders(
    http: &reqwest::Client,
    symbol: &SymbolInfo,
) -> Result<Option<HolderInfo>, String> {
    let Some((secid, secucode)) = eastmoney_secucode(symbol) else {
        return Ok(None);
    };

    let holders_query = format!(
        "sortColumns=END_DATE,HOLDER_RANK&sortTypes=-1,1&pageSize=120&pageNumber=1\
         &reportName=RPT_F10_EH_FREEHOLDERS&columns=ALL&source=HSF10&client=PC\
         &filter=(SECUCODE=\"{secucode}\")"
    );
    let holdernum_query = format!(
        "sortColumns=END_DATE&sortTypes=-1&pageSize=32&pageNumber=1\
         &reportName=RPT_HOLDERNUM_DET&columns=ALL&source=WEB&client=WEB\
         &filter=(SECUCODE=\"{secucode}\")"
    );
    let fflow_query = format!(
        "lmt=240&klt=101&secid={secid}&fields1=f1,f2,f3,f7\
         &fields2=f51,f52,f53,f54,f55,f56,f57,f58,f59,f60,f61,f62,f63,f64,f65"
    );

    let code = secucode.split_once('.').map(|(_, code)| code).unwrap_or("");
    let holders_url = format!("{HOLDERS_URL}?{holders_query}");
    let holdernum_url = format!("{HOLDERNUM_URL}?{holdernum_query}");
    let fflow_url = format!("{FFLOW_URL}?{fflow_query}");
    let (holders_res, holdernum_res, fflow_res, cninfo_res) = tokio::join!(
        fetch_eastmoney_data(http, &holders_url),
        fetch_eastmoney_data(http, &holdernum_url),
        fetch_eastmoney_data(http, &fflow_url),
        cninfo::fetch_cninfo_holder_reports(http, symbol),
    );
    let (cninfo_reports, cninfo_error) = match cninfo_res {
        Ok(reports) => (reports, None),
        Err(error) => (Vec::new(), Some(error)),
    };

    let mut rows = rows_of(holders_res.unwrap_or(None));
    if rows.is_empty() {
        let alt_base = format!(
            "{HOLDERS_ALT_URL}?sortColumns=END_DATE,HOLDER_RANK&sortTypes=-1,1\
             &pageSize=120&pageNumber=1&columns=ALL&source=HSF10&client=PC\
             &filter=(SECURITY_CODE=\"{code}\")"
        );
        for report in ["RPT_F10_EH_FREEHOLDERS", "RPT_F10_EH_HOLDERS"] {
            let url = format!("{alt_base}&reportName={report}");
            if let Ok(data) = fetch_eastmoney_data(http, &url).await {
                rows = rows_of(data);
                if !rows.is_empty() {
                    break;
                }
            }
        }
    }
    if rows.is_empty() {
        if let Some(info) = build_cninfo_fallback_holders(&cninfo_reports) {
            return Ok(Some(info));
        }
        return Err("未获取到十大流通股东数据".to_string());
    }
    let holdernum_rows = holdernum_res.unwrap_or(None);

    let mut reports = build_reports(rows);
    reports.sort_by(|a, b| b.report_date.cmp(&a.report_date));
    if reports.is_empty() {
        if let Some(info) = build_cninfo_fallback_holders(&cninfo_reports) {
            return Ok(Some(info));
        }
        return Err("未获取到十大流通股东数据".to_string());
    }

    let mut builder = if cninfo_reports.is_empty() {
        let message = cninfo_error
            .as_deref()
            .unwrap_or("巨潮官方股东数据不可用")
            .to_string();
        VerificationBuilder::new("东方财富 F10", "巨潮资讯（官方股东数据）", false)
            .primary(true, "已返回十大流通股东与股东户数")
            .secondary(false, "官方校验", message)
    } else {
        VerificationBuilder::new("巨潮资讯（官方股东数据）", "东方财富 F10", true)
            .primary(true, "已返回十大流通股东与股东户数")
            .secondary(true, "交叉校验", "已返回十大流通股东与股东户数")
    };
    if !cninfo_reports.is_empty() {
        builder = apply_cninfo_holder_reports(&mut reports, &cninfo_reports, builder);
        reports.sort_by(|a, b| b.report_date.cmp(&a.report_date));
    }
    recompute_holder_changes(&mut reports);

    let mut holdernums: Vec<(String, f64, Option<f64>)> = rows_of(holdernum_rows)
        .into_iter()
        .filter_map(|row| {
            let notice = field_str(&row, "HOLD_NOTICE_DATE")
                .and_then(short_date)
                .or_else(|| field_str(&row, "END_DATE").and_then(short_date))?;
            let count = field_f64(&row, "HOLDER_NUM")?;
            Some((notice, count, field_f64(&row, "HOLDER_NUM_RATIO")))
        })
        .collect();
    holdernums.sort_by(|a, b| b.0.cmp(&a.0));

    let mut report_details = Vec::with_capacity(reports.len());
    for (index, report) in reports.iter().enumerate() {
        let holdernum = holdernum_at(&holdernums, effective_date(report));
        let prev_ratio = reports
            .get(index + 1)
            .and_then(|older| older.holding_ratio);
        let ratio_change = match (report.holding_ratio, prev_ratio) {
            (Some(now), Some(prev)) => Some(now - prev),
            _ => None,
        };
        let prev_float_shares = reports
            .get(index + 1)
            .and_then(|older| older.float_shares);
        let float_shares_change = match (report.float_shares, prev_float_shares) {
            (Some(now), Some(prev)) => Some(now - prev),
            _ => None,
        };
        let mut holder_count = holdernum.map(|item| item.1);
        let mut holder_count_change = holdernum.and_then(|item| item.2);
        if let Some(official) = cninfo_reports
            .iter()
            .find(|item| item.report_date == report.report_date)
        {
            if let Some(count) = official.holder_count {
                let field = format!("holders.count.{}", report.report_date);
                let label = format!("{} 股东户数", report.report_date);
                builder = builder.check_number(
                    &field,
                    &label,
                    Some(count),
                    holder_count,
                    0.001,
                    1.0,
                );
                holder_count = Some(count);
            }
            if let Some(change) = official.holder_count_change {
                let field = format!("holders.count_change.{}", report.report_date);
                let label = format!("{} 股东户数环比(%)", report.report_date);
                builder = builder.check_number(
                    &field,
                    &label,
                    Some(change),
                    holder_count_change,
                    0.005,
                    0.05,
                );
                holder_count_change = Some(change);
            }
        }
        report_details.push(HolderReport {
            report_date: report.report_date.clone(),
            notice_date: report.notice_date.clone(),
            holding_ratio: report.holding_ratio,
            holding_ratio_change: ratio_change,
            float_shares: report.float_shares,
            float_shares_change,
            top_holder_ratio: report.top_holder_ratio,
            institution_ratio: report.institution_ratio,
            top_holder_type: report.top_holder_type.clone(),
            holder_count,
            holder_count_change,
            holders: report.holders.clone(),
        });
    }

    let mut flows: Vec<(String, f64, f64)> = fflow_res
        .ok()
        .flatten()
        .and_then(|data| {
            data.get("klines")
                .and_then(Value::as_array)
                .map(|lines| {
                    lines
                        .iter()
                        .filter_map(|value| value.as_str())
                        .filter_map(|line| {
                            let parts: Vec<&str> = line.split(',').collect();
                            if parts.len() < 7 {
                                return None;
                            }
                            Some((
                                parts[0].trim().to_string(),
                                parts[1].trim().parse::<f64>().ok()?,
                                parts[6].trim().parse::<f64>().ok()?,
                            ))
                        })
                        .collect::<Vec<_>>()
                })
        })
        .unwrap_or_default();
    flows.sort_by(|a, b| a.0.cmp(&b.0));

    let mut timeline = Vec::new();
    if !flows.is_empty() {
        for index in 0..flows.len() {
            let (date, _, _) = &flows[index];
            if report_at(&reports, date).is_none() {
                continue;
            }
            let start = index.saturating_sub(4);
            let window = &flows[start..=index];
            let main5 = window.iter().map(|item| item.2).sum::<f64>() / window.len() as f64;
            let inflow5 = window.iter().map(|item| item.1).sum::<f64>();
            let report = report_at(&reports, date);
            let ratio_change = report
                .and_then(|item| ratio_change_for(&item.report_date, &reports));
            let float_shares_change = report
                .and_then(|item| float_shares_change_for(&item.report_date, &reports));
            timeline.push(make_point(
                date.clone(),
                report,
                holdernum_at(&holdernums, date),
                Some(inflow5),
                Some(main5),
                ratio_change,
                float_shares_change,
            ));
        }
    } else {
        let mut dates: Vec<String> = reports
            .iter()
            .map(|report| effective_date(report).to_string())
            .collect();
        dates.sort();
        dates.dedup();
        for date in dates {
            let report = report_at(&reports, &date);
            let ratio_change = report
                .and_then(|item| ratio_change_for(&item.report_date, &reports));
            let float_shares_change = report
                .and_then(|item| float_shares_change_for(&item.report_date, &reports));
            timeline.push(make_point(
                date.clone(),
                report,
                holdernum_at(&holdernums, &date),
                None,
                None,
                ratio_change,
                float_shares_change,
            ));
        }
    }

    for point in &mut timeline {
        if let Some(date) = point.report_date.as_deref()
            && let Some(official) = cninfo_reports
                .iter()
                .find(|item| item.report_date == date)
        {
            if let Some(count) = official.holder_count {
                point.holder_count = Some(count);
            }
            if let Some(change) = official.holder_count_change {
                point.holder_count_change = Some(change);
            }
        }
    }
    ensure_report_timeline_points(&mut timeline, &report_details);

    let latest = timeline.last().cloned().unwrap_or_default();
    let latest_report = &reports[0];
    let latest_holder_count = report_details[0].holder_count;
    let latest_holder_count_change = report_details[0].holder_count_change;
    let latest_float_shares_change = report_details[0].float_shares_change;
    let (main_net_inflow, main_net_ratio) = flows
        .last()
        .map(|(_, inflow, ratio)| (Some(*inflow), Some(*ratio)))
        .unwrap_or((latest.main_net_inflow, latest.main_net_ratio));
    let source = if cninfo_reports.is_empty() {
        "eastmoney".to_string()
    } else {
        "巨潮资讯（官方股东数据）+ 东方财富 F10".to_string()
    };

    Ok(Some(HolderInfo {
        dealer_type: latest.dealer_type,
        dealer_basis: latest.dealer_basis,
        timeline,
        reports: report_details,
        holding_ratio: latest_report.holding_ratio.or(latest.holding_ratio),
        float_shares: latest_report.float_shares.or(latest.float_shares),
        float_shares_change: latest_float_shares_change.or(latest.float_shares_change),
        top_holder_ratio: latest_report
            .top_holder_ratio
            .or(latest.top_holder_ratio),
        institution_ratio: latest_report
            .institution_ratio
            .or(latest.institution_ratio),
        top_holder_type: latest_report.top_holder_type.clone(),
        holder_count: latest_holder_count.or(latest.holder_count),
        holder_count_change: latest_holder_count_change.or(latest.holder_count_change),
        main_net_inflow,
        main_net_ratio,
        report_date: Some(latest_report.report_date.clone()),
        notice_date: latest_report.notice_date.clone(),
        fetched_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        source,
        holders: latest_report.holders.clone(),
        verification: Some(builder.finish()),
    }))
}

fn apply_cninfo_holder_reports(
    reports: &mut Vec<ReportSnapshot>,
    official_reports: &[CninfoHolderReport],
    mut builder: VerificationBuilder,
) -> VerificationBuilder {
    let mut matched_dates = 0usize;
    let mut official_only_dates = 0usize;
    let mut detailed_done = false;
    for official in official_reports {
        let official_rows = official_rows_from(official);
        if official_rows.is_empty() {
            continue;
        }
        if let Some(index) = reports
            .iter()
            .position(|report| report.report_date == official.report_date)
        {
            matched_dates += 1;
            let detail_report = !detailed_done;
            detailed_done = true;
            let em_rows = reports[index].holders.clone();
            let em_holding_ratio = reports[index].holding_ratio;
            let em_float_shares = reports[index].float_shares;
            let em_top_holder_ratio = reports[index].top_holder_ratio;
            if detail_report {
                for (position, official_row) in official_rows.iter().enumerate() {
                    let rank = if official_row.rank > 0 {
                        official_row.rank
                    } else {
                        (position + 1) as i64
                    };
                    let em_row = em_rows
                        .iter()
                        .find(|row| row.rank == rank)
                        .or_else(|| {
                            let official_name = normalize_text(&official_row.name);
                            em_rows
                                .iter()
                                .find(|row| normalize_text(&row.name) == official_name)
                        });
                    let prefix = format!("{} 第{}大股东", official.report_date, rank);
                    let name_field = format!("holders.name.{}.{}", official.report_date, rank);
                    if let Some(em_row) = em_row {
                        builder = builder.check_text(
                            &name_field,
                            &format!("{prefix}名称"),
                            &official_row.name,
                            &em_row.name,
                            false,
                        );
                        if let Some(shares) = official_row.shares {
                            let field = format!("holders.shares.{}.{}", official.report_date, rank);
                            builder = builder.check_number(
                                &field,
                                &format!("{prefix}持股数"),
                                Some(shares),
                                em_row.shares,
                                0.001,
                                100.0,
                            );
                        }
                        if let Some(ratio) = official_row.ratio {
                            let field = format!("holders.ratio.{}.{}", official.report_date, rank);
                            builder = builder.check_number(
                                &field,
                                &format!("{prefix}持股比例"),
                                Some(ratio),
                                em_row.ratio,
                                0.005,
                                0.05,
                            );
                        }
                    } else {
                        builder = builder.check_text(
                            &name_field,
                            &format!("{prefix}名称"),
                            &official_row.name,
                            "",
                            false,
                        );
                        if let Some(shares) = official_row.shares {
                            let field = format!("holders.shares.{}.{}", official.report_date, rank);
                            builder = builder.check_number(
                                &field,
                                &format!("{prefix}持股数"),
                                Some(shares),
                                None,
                                0.001,
                                100.0,
                            );
                        }
                        if let Some(ratio) = official_row.ratio {
                            let field = format!("holders.ratio.{}.{}", official.report_date, rank);
                            builder = builder.check_number(
                                &field,
                                &format!("{prefix}持股比例"),
                                Some(ratio),
                                None,
                                0.005,
                                0.05,
                            );
                        }
                    }
                }
                let official_holding_ratio = sum_ratios(&official_rows);
                if official_holding_ratio.is_some() {
                    let field = format!("holders.holding_ratio.{}", official.report_date);
                    builder = builder.check_number(
                        &field,
                        &format!("{} 十大流通股东合计持股比例", official.report_date),
                        official_holding_ratio,
                        em_holding_ratio,
                        0.005,
                        0.05,
                    );
                }
                if let Some(top_ratio) = official_rows.first().and_then(|row| row.ratio) {
                    let field = format!("holders.top_ratio.{}", official.report_date);
                    builder = builder.check_number(
                        &field,
                        &format!("{} 第一大流通股东持股比例", official.report_date),
                        Some(top_ratio),
                        em_top_holder_ratio,
                        0.005,
                        0.05,
                    );
                }
            }
            let merged_rows = merge_holder_rows(&official_rows, &em_rows);
            reports[index].holders = merged_rows;
            recompute_snapshot(&mut reports[index]);
            if em_float_shares.is_some() {
                reports[index].float_shares = em_float_shares;
            }
        } else {
            official_only_dates += 1;
            let mut snapshot = ReportSnapshot {
                report_date: official.report_date.clone(),
                notice_date: None,
                holding_ratio: None,
                float_shares: None,
                top_holder_ratio: None,
                institution_ratio: None,
                top_holder_type: String::new(),
                holders: official_rows,
            };
            recompute_snapshot(&mut snapshot);
            reports.push(snapshot);
        }
    }
    reports.sort_by(|a, b| b.report_date.cmp(&a.report_date));
    if matched_dates == 0 {
        builder = builder.note("巨潮与东方财富无共同报告期，已补充官方披露报告期");
    } else {
        builder = builder.note(format!(
            "已使用巨潮官方披露覆盖 {matched_dates} 个共同报告期的十大流通股东明细"
        ));
        if official_only_dates > 0 {
            builder = builder.note(format!("另补充 {official_only_dates} 个巨潮独有报告期"));
        }
    }
    builder
}

fn canonical_change_status(value: &str) -> Option<&'static str> {
    match value.trim() {
        "不变" | "未变" | "持平" => Some("不变"),
        "新进" => Some("新进"),
        "退出" => Some("退出"),
        _ => None,
    }
}

fn format_share_change(diff: f64) -> String {
    if diff.abs() < 1.0 {
        "不变".to_string()
    } else {
        format!("{diff:.0}")
    }
}

fn normalize_eastmoney_change(value: &str) -> Option<String> {
    let text = value.trim();
    if text.is_empty() {
        return None;
    }
    if let Some(status) = canonical_change_status(text) {
        return Some(status.to_string());
    }
    let number = text.replace(',', "").parse::<f64>().ok()?;
    number
        .is_finite()
        .then(|| format_share_change(number))
}

fn normalize_official_change(value: &str) -> Option<String> {
    canonical_change_status(value).map(str::to_string)
}

fn apply_share_changes(holders: &mut [HolderRow], previous: Option<&[HolderRow]>) {
    for holder in holders {
        let previous_row = previous.and_then(|rows| {
            let name = normalize_text(&holder.name);
            rows.iter().find(|row| normalize_text(&row.name) == name)
        });
        if let Some(previous_row) = previous_row {
            if let (Some(current_shares), Some(previous_shares)) =
                (holder.shares, previous_row.shares)
            {
                holder.change = Some(format_share_change(current_shares - previous_shares));
            }
            continue;
        }
        if previous.is_some() {
            holder.change = Some("新进".to_string());
        } else if let Some(status) = holder
            .change
            .as_deref()
            .and_then(canonical_change_status)
        {
            holder.change = Some(status.to_string());
        }
    }
}

fn recompute_holder_changes(reports: &mut [ReportSnapshot]) {
    for index in 0..reports.len() {
        let (head, tail) = reports.split_at_mut(index + 1);
        let report = &mut head[index];
        let previous = tail.first().map(|item| item.holders.as_slice());
        apply_share_changes(&mut report.holders, previous);
    }
}

pub(crate) fn normalize_holder_info_changes(info: &mut HolderInfo) {
    for index in 0..info.reports.len() {
        let (head, tail) = info.reports.split_at_mut(index + 1);
        let report = &mut head[index];
        let previous = tail.first().map(|item| item.holders.as_slice());
        apply_share_changes(&mut report.holders, previous);
    }
    let float_values: Vec<Option<f64>> = info
        .reports
        .iter()
        .map(|report| {
            report
                .float_shares
                .or_else(|| implied_float_shares(&report.holders))
        })
        .collect();
    for (index, report) in info.reports.iter_mut().enumerate() {
        let float_shares = float_values[index];
        report.float_shares = float_shares;
        report.float_shares_change = match (
            float_shares,
            float_values.get(index + 1).copied().flatten(),
        ) {
            (Some(now), Some(prev)) => Some(now - prev),
            _ => None,
        };
    }
    for point in &mut info.timeline {
        if let Some(report) = point
            .report_date
            .as_deref()
            .and_then(|date| info.reports.iter().find(|report| report.report_date == date))
        {
            point.float_shares = report.float_shares;
            point.float_shares_change = report.float_shares_change;
        }
    }
    ensure_report_timeline_points(&mut info.timeline, &info.reports);
    if let Some(latest) = info.reports.first() {
        info.holders = latest.holders.clone();
        info.float_shares = latest.float_shares;
        info.float_shares_change = latest.float_shares_change;
    }
}

fn official_rows_from(report: &CninfoHolderReport) -> Vec<HolderRow> {
    report
        .rows
        .iter()
        .map(|row| HolderRow {
            rank: row.rank,
            name: row.name.clone(),
            holder_type: row.holder_type.clone(),
            ratio: row.ratio,
            shares: row.shares,
            change: normalize_official_change(&row.change),
        })
        .collect()
}

fn merge_holder_rows(official: &[HolderRow], eastmoney: &[HolderRow]) -> Vec<HolderRow> {
    official
        .iter()
        .map(|official_row| {
            let em_row = eastmoney
                .iter()
                .find(|row| row.rank == official_row.rank)
                .or_else(|| {
                    let official_name = normalize_text(&official_row.name);
                    eastmoney
                        .iter()
                        .find(|row| normalize_text(&row.name) == official_name)
                });
            HolderRow {
                rank: official_row.rank,
                name: official_row.name.clone(),
                holder_type: em_row
                    .map(|row| row.holder_type.clone())
                    .filter(|holder_type| !holder_type.trim().is_empty())
                    .unwrap_or_else(|| official_row.holder_type.clone()),
                ratio: official_row.ratio.or_else(|| em_row.and_then(|row| row.ratio)),
                shares: official_row
                    .shares
                    .or_else(|| em_row.and_then(|row| row.shares)),
                change: em_row
                    .and_then(|row| row.change.clone())
                    .or_else(|| official_row.change.clone()),
            }
        })
        .collect()
}

fn recompute_snapshot(report: &mut ReportSnapshot) {
    report.holders.sort_by_key(|row| row.rank);
    report.holders.truncate(10);
    report.holding_ratio = sum_ratios(&report.holders);
    report.float_shares = implied_float_shares(&report.holders);
    report.top_holder_ratio = report.holders.first().and_then(|row| row.ratio);
    report.institution_ratio = sum_ratios(
        &report
            .holders
            .iter()
            .filter(|row| is_institution(&row.holder_type, &row.name))
            .cloned()
            .collect::<Vec<_>>(),
    );
    report.top_holder_type = report
        .holders
        .first()
        .map(|row| row.holder_type.clone())
        .unwrap_or_default();
}

fn build_cninfo_fallback_holders(
    official_reports: &[CninfoHolderReport],
) -> Option<HolderInfo> {
    let mut snapshots: Vec<ReportSnapshot> = official_reports
        .iter()
        .filter(|report| !report.rows.is_empty())
        .map(|report| {
            let mut snapshot = ReportSnapshot {
                report_date: report.report_date.clone(),
                notice_date: None,
                holding_ratio: None,
                float_shares: None,
                top_holder_ratio: None,
                institution_ratio: None,
                top_holder_type: String::new(),
                holders: official_rows_from(report),
            };
            recompute_snapshot(&mut snapshot);
            snapshot
        })
        .collect();
    snapshots.sort_by(|a, b| b.report_date.cmp(&a.report_date));
    if snapshots.is_empty() {
        return None;
    }
    recompute_holder_changes(&mut snapshots);

    let mut details = Vec::with_capacity(snapshots.len());
    for (index, report) in snapshots.iter().enumerate() {
        let official = official_reports
            .iter()
            .find(|item| item.report_date == report.report_date);
        let prev_ratio = snapshots
            .get(index + 1)
            .and_then(|older| older.holding_ratio);
        let ratio_change = match (report.holding_ratio, prev_ratio) {
            (Some(now), Some(prev)) => Some(now - prev),
            _ => None,
        };
        let prev_float_shares = snapshots
            .get(index + 1)
            .and_then(|older| older.float_shares);
        let float_shares_change = match (report.float_shares, prev_float_shares) {
            (Some(now), Some(prev)) => Some(now - prev),
            _ => None,
        };
        details.push(HolderReport {
            report_date: report.report_date.clone(),
            notice_date: None,
            holding_ratio: report.holding_ratio,
            holding_ratio_change: ratio_change,
            float_shares: report.float_shares,
            float_shares_change,
            top_holder_ratio: report.top_holder_ratio,
            institution_ratio: report.institution_ratio,
            top_holder_type: report.top_holder_type.clone(),
            holder_count: official.and_then(|item| item.holder_count),
            holder_count_change: official.and_then(|item| item.holder_count_change),
            holders: report.holders.clone(),
        });
    }

    let mut timeline = Vec::with_capacity(snapshots.len());
    for report in snapshots.iter().rev() {
        let official = official_reports
            .iter()
            .find(|item| item.report_date == report.report_date);
        let holdernum = official.and_then(|item| {
            item.holder_count
                .map(|count| (report.report_date.clone(), count, item.holder_count_change))
        });
        let ratio_change = ratio_change_for(&report.report_date, &snapshots);
        let float_shares_change = float_shares_change_for(&report.report_date, &snapshots);
        timeline.push(make_point(
            report.report_date.clone(),
            Some(report),
            holdernum.as_ref(),
            None,
            None,
            ratio_change,
            float_shares_change,
        ));
    }
    let latest = timeline.last().cloned().unwrap_or_default();
    let latest_report = &snapshots[0];
    let latest_holder_count = details[0].holder_count;
    let latest_holder_count_change = details[0].holder_count_change;
    let builder = VerificationBuilder::new("巨潮资讯（官方股东数据）", "东方财富 F10", true)
        .primary(true, "已返回十大流通股东与股东户数")
        .secondary(false, "交叉校验", "东方财富股东数据不可用")
        .fallback("东方财富股东数据不可用，已降级至巨潮资讯官方股东数据");

    Some(HolderInfo {
        dealer_type: latest.dealer_type,
        dealer_basis: latest.dealer_basis,
        timeline,
        reports: details,
        holding_ratio: latest_report.holding_ratio,
        float_shares: latest_report.float_shares.or(latest.float_shares),
        float_shares_change: latest.float_shares_change,
        top_holder_ratio: latest_report.top_holder_ratio,
        institution_ratio: latest_report.institution_ratio,
        top_holder_type: latest_report.top_holder_type.clone(),
        holder_count: latest_holder_count,
        holder_count_change: latest_holder_count_change,
        main_net_inflow: None,
        main_net_ratio: None,
        report_date: Some(latest_report.report_date.clone()),
        notice_date: None,
        fetched_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        source: "巨潮资讯（官方股东数据）".to_string(),
        holders: latest_report.holders.clone(),
        verification: Some(builder.finish()),
    })
}

fn short_date(value: String) -> Option<String> {
    let len = value.len().min(10);
    (len >= 10).then(|| value[..len].to_string())
}

fn build_reports(rows: Vec<Value>) -> Vec<ReportSnapshot> {
    let mut grouped: std::collections::BTreeMap<String, (Option<String>, Vec<HolderRow>)> =
        std::collections::BTreeMap::new();
    for row in rows {
        let Some(date) = field_str(&row, "END_DATE").and_then(short_date) else {
            continue;
        };
        let notice = field_str(&row, "UPDATE_DATE")
            .or_else(|| field_str(&row, "NOTICE_DATE"))
            .and_then(short_date);
        let holder = HolderRow {
            rank: field_f64(&row, "HOLDER_RANK").unwrap_or(0.0) as i64,
            name: field_str(&row, "HOLDER_NAME").unwrap_or_default(),
            holder_type: field_str(&row, "HOLDER_NEWTYPE")
                .or_else(|| field_str(&row, "HOLDER_TYPE"))
                .unwrap_or_default(),
            ratio: field_f64(&row, "FREE_HOLDNUM_RATIO")
                .or_else(|| field_f64(&row, "HOLD_NUM_RATIO"))
                .or_else(|| field_f64(&row, "HOLD_RATIO")),
            shares: field_f64(&row, "HOLD_NUM"),
            change: field_str(&row, "HOLD_NUM_CHANGE")
                .and_then(|value| normalize_eastmoney_change(&value))
                .or_else(|| {
                    field_str(&row, "HOLDNUM_CHANGE_NAME")
                        .and_then(|value| normalize_eastmoney_change(&value))
                }),
        };
        let entry = grouped.entry(date).or_insert_with(|| (None, Vec::new()));
        if notice.is_some() && (entry.0.is_none() || notice > entry.0) {
            entry.0 = notice;
        }
        entry.1.push(holder);
    }
    let mut reports: Vec<ReportSnapshot> = grouped
        .into_iter()
        .map(|(report_date, (notice_date, mut holders))| {
            holders.sort_by_key(|row| row.rank);
            holders.truncate(10);
            let institution_ratio = sum_ratios(
                &holders
                    .iter()
                    .filter(|row| is_institution(&row.holder_type, &row.name))
                    .cloned()
                    .collect::<Vec<_>>(),
            );
            let float_shares = implied_float_shares(&holders);
            ReportSnapshot {
                notice_date,
                holding_ratio: sum_ratios(&holders),
                float_shares,
                top_holder_ratio: holders.first().and_then(|row| row.ratio),
                institution_ratio,
                top_holder_type: holders
                    .first()
                    .map(|row| row.holder_type.clone())
                    .unwrap_or_default(),
                report_date,
                holders,
            }
        })
        .collect();
    reports.sort_by(|a, b| b.report_date.cmp(&a.report_date));
    reports
}

fn ensure_report_timeline_points(timeline: &mut Vec<HolderPoint>, reports: &[HolderReport]) {
    for report in reports {
        let date = report
            .notice_date
            .clone()
            .unwrap_or_else(|| report.report_date.clone());
        let covered = timeline
            .iter()
            .any(|point| point.report_date.as_deref() == Some(report.report_date.as_str()));
        if covered || timeline.iter().any(|point| point.date == date) {
            continue;
        }
        let (dealer_type, dealer_basis) = classify_dealer(
            report.holding_ratio,
            report.institution_ratio,
            report.top_holder_ratio,
            &report.top_holder_type,
            report.holder_count,
            report.holder_count_change,
            None,
            Some(report.report_date.as_str()),
            report.notice_date.as_deref(),
        );
        timeline.push(HolderPoint {
            date,
            dealer_type,
            dealer_basis,
            holding_ratio: report.holding_ratio,
            holding_ratio_change: report.holding_ratio_change,
            float_shares: report.float_shares,
            float_shares_change: report.float_shares_change,
            top_holder_ratio: report.top_holder_ratio,
            institution_ratio: report.institution_ratio,
            top_holder_type: report.top_holder_type.clone(),
            holder_count: report.holder_count,
            holder_count_change: report.holder_count_change,
            main_net_inflow: None,
            main_net_ratio: None,
            report_date: Some(report.report_date.clone()),
            notice_date: report.notice_date.clone(),
        });
    }
    timeline.sort_by(|a, b| a.date.cmp(&b.date));
}

fn effective_date(report: &ReportSnapshot) -> &str {
    report.notice_date.as_deref().unwrap_or(&report.report_date)
}

fn report_at<'a>(reports: &'a [ReportSnapshot], date: &str) -> Option<&'a ReportSnapshot> {
    reports
        .iter()
        .find(|report| effective_date(report) <= date)
}

fn holdernum_at<'a>(
    holdernums: &'a [(String, f64, Option<f64>)],
    date: &str,
) -> Option<&'a (String, f64, Option<f64>)> {
    holdernums.iter().find(|item| item.0.as_str() <= date)
}

fn ratio_change_for(report_date: &str, reports: &[ReportSnapshot]) -> Option<f64> {
    let index = reports.iter().position(|item| item.report_date == report_date)?;
    let now = reports[index].holding_ratio?;
    let prev = reports.get(index + 1)?.holding_ratio?;
    Some(now - prev)
}

fn float_shares_change_for(report_date: &str, reports: &[ReportSnapshot]) -> Option<f64> {
    let index = reports.iter().position(|item| item.report_date == report_date)?;
    let now = reports[index].float_shares?;
    let prev = reports.get(index + 1)?.float_shares?;
    Some(now - prev)
}

#[allow(clippy::too_many_arguments)]
fn make_point(
    date: String,
    report: Option<&ReportSnapshot>,
    holdernum: Option<&(String, f64, Option<f64>)>,
    main_net_inflow: Option<f64>,
    main_net_ratio: Option<f64>,
    holding_ratio_change: Option<f64>,
    float_shares_change: Option<f64>,
) -> HolderPoint {
    let (dealer_type, dealer_basis) = classify_dealer(
        report.and_then(|item| item.holding_ratio),
        report.and_then(|item| item.institution_ratio),
        report.and_then(|item| item.top_holder_ratio),
        report.map(|item| item.top_holder_type.as_str()).unwrap_or(""),
        holdernum.map(|item| item.1),
        holdernum.and_then(|item| item.2),
        main_net_ratio,
        report.map(|item| item.report_date.as_str()),
        report.and_then(|item| item.notice_date.as_deref()),
    );
    HolderPoint {
        date,
        dealer_type,
        dealer_basis,
        holding_ratio: report.and_then(|item| item.holding_ratio),
        holding_ratio_change,
        float_shares: report.and_then(|item| item.float_shares),
        float_shares_change,
        top_holder_ratio: report.and_then(|item| item.top_holder_ratio),
        institution_ratio: report.and_then(|item| item.institution_ratio),
        top_holder_type: report.map(|item| item.top_holder_type.clone()).unwrap_or_default(),
        holder_count: holdernum.map(|item| item.1),
        holder_count_change: holdernum.and_then(|item| item.2),
        main_net_inflow,
        main_net_ratio,
        report_date: report.map(|item| item.report_date.clone()),
        notice_date: report.and_then(|item| item.notice_date.clone()),
    }
}

async fn fetch_eastmoney_data(http: &reqwest::Client, url: &str) -> Result<Option<Value>, String> {
    let bytes = fetch_url(http, url).await?;
    let text = decode_eastmoney_text(&bytes);
    let response: Value =
        serde_json::from_str(&text).map_err(|error| format!("解析东方财富数据失败: {error}"))?;
    if response.get("success").and_then(Value::as_bool) == Some(false) {
        return Ok(None);
    }
    if response
        .get("code")
        .and_then(Value::as_i64)
        .is_some_and(|code| code != 0)
    {
        return Ok(None);
    }
    if let Some(result) = response.get("result") {
        return Ok(result.get("data").cloned());
    }
    Ok(response.get("data").cloned())
}

fn rows_of(data: Option<Value>) -> Vec<Value> {
    data.and_then(|value| value.as_array().cloned())
        .unwrap_or_default()
}

fn field_f64(row: &Value, key: &str) -> Option<f64> {
    row.get(key).and_then(value_as_f64)
}

fn field_str(row: &Value, key: &str) -> Option<String> {
    row.get(key).and_then(value_as_string)
}

fn sum_ratios(rows: &[HolderRow]) -> Option<f64> {
    let sum: f64 = rows.iter().filter_map(|row| row.ratio).sum();
    if rows.iter().any(|row| row.ratio.is_some()) {
        Some(sum)
    } else {
        None
    }
}

fn implied_float_shares(rows: &[HolderRow]) -> Option<f64> {
    let mut share_sum = 0.0;
    let mut ratio_sum = 0.0;
    let mut counted = 0usize;
    for row in rows {
        if let (Some(shares), Some(ratio)) = (row.shares, row.ratio)
            && shares > 0.0
            && ratio > 0.0
        {
            share_sum += shares;
            ratio_sum += ratio;
            counted += 1;
        }
    }
    (counted > 0 && ratio_sum > 0.0)
        .then(|| share_sum / ratio_sum * 100.0)
        .filter(|value| value.is_finite() && *value > 0.0)
}

fn is_institution(holder_type: &str, name: &str) -> bool {
    INSTITUTION_TYPES
        .iter()
        .any(|key| holder_type.contains(key))
        || INSTITUTION_NAME_KEYS.iter().any(|key| name.contains(key))
}

#[allow(clippy::too_many_arguments)]
fn classify_dealer(
    holding_ratio: Option<f64>,
    institution_ratio: Option<f64>,
    top_holder_ratio: Option<f64>,
    top_holder_type: &str,
    holder_count: Option<f64>,
    holder_count_change: Option<f64>,
    main_net_ratio: Option<f64>,
    report_date: Option<&str>,
    notice_date: Option<&str>,
) -> (String, String) {
    let top10 = holding_ratio.unwrap_or(0.0);
    let inst = institution_ratio.unwrap_or(0.0);
    let top = top_holder_ratio.unwrap_or(0.0);
    let inst_share = if top10 > 0.0 {
        (inst / top10).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let main = main_net_ratio.unwrap_or(0.0);
    let holder_delta = holder_count_change.unwrap_or(0.0);

    let dealer_type = if top10 <= 0.0 {
        "暂无数据"
    } else if main >= 8.0 || (holder_delta <= -8.0 && main > 1.0) {
        "主力进场"
    } else if main <= -8.0 {
        "主力撤离"
    } else if top10 >= 40.0 && inst_share >= 0.45 {
        "机构控盘"
    } else if top10 >= 35.0 && top >= 20.0 && !is_institution(top_holder_type, "") {
        "大股东控股"
    } else if inst_share >= 0.40 {
        "机构主导"
    } else if main.abs() >= 4.0 {
        "主力活跃"
    } else if inst_share >= 0.15 {
        "机构参与"
    } else if holder_count.unwrap_or(0.0) > 0.0 && top10 < 20.0 {
        "散户主导"
    } else {
        "股权分散"
    };

    let mut parts = Vec::new();
    if let Some(report) = report_date {
        let notice = notice_date
            .map(|date| format!("（{date} 公告）"))
            .unwrap_or_default();
        parts.push(format!("{report} 报告期{notice}"));
    }
    parts.push(format!("十大流通股东持股 {top10:.1}%"));
    if let Some(top) = top_holder_ratio {
        parts.push(format!("第一大股东 {top:.1}%"));
    }
    parts.push(format!("机构类 {inst:.1}%"));
    if let Some(count) = holder_count {
        let count_text = if count >= 10000.0 {
            format!("{:.1} 万户", count / 10000.0)
        } else {
            format!("{count:.0} 户")
        };
        let delta = holder_count_change
            .map(|value| format!("（环比 {:+.1}%）", value))
            .unwrap_or_default();
        parts.push(format!("股东户数 {count_text}{delta}"));
    }
    if let Some(main) = main_net_ratio {
        parts.push(format!("近5日主力净占比 {:+.1}%", main));
    }
    let basis = format!("{}；庄家类型由公开股东与资金数据推断", parts.join("，"));
    (dealer_type.to_string(), basis)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_institution_control() {
        let (kind, _) = classify_dealer(
            Some(65.0),
            Some(40.0),
            Some(21.0),
            "保险",
            Some(120000.0),
            Some(-5.0),
            Some(1.0),
            Some("2026-09-30"),
            Some("2026-10-31"),
        );
        assert_eq!(kind, "机构控盘");
    }

    #[test]
    fn classifies_major_shareholder_control() {
        let (kind, _) = classify_dealer(
            Some(55.0),
            Some(2.0),
            Some(40.0),
            "其他",
            Some(80000.0),
            Some(-1.0),
            Some(0.0),
            Some("2026-09-30"),
            Some("2026-10-31"),
        );
        assert_eq!(kind, "大股东控股");
    }

    #[test]
    fn classifies_retail_dominated() {
        let (kind, _) = classify_dealer(
            Some(12.0),
            Some(0.5),
            Some(2.0),
            "个人",
            Some(180000.0),
            Some(3.0),
            Some(-0.2),
            Some("2026-09-30"),
            Some("2026-10-31"),
        );
        assert_eq!(kind, "散户主导");
    }

    #[test]
    fn classifies_short_term_main_flow() {
        let (kind, _) = classify_dealer(
            Some(55.0),
            Some(10.0),
            Some(25.0),
            "其他",
            Some(80000.0),
            Some(-2.0),
            Some(9.5),
            Some("2026-09-30"),
            Some("2026-10-31"),
        );
        assert_eq!(kind, "主力进场");
        let (kind, _) = classify_dealer(
            Some(55.0),
            Some(10.0),
            Some(25.0),
            "其他",
            Some(80000.0),
            Some(-2.0),
            Some(-9.5),
            Some("2026-09-30"),
            Some("2026-10-31"),
        );
        assert_eq!(kind, "主力撤离");
    }

    #[test]
    fn picks_point_in_time_report() {
        let reports = build_reports(vec![
            serde_json::json!({
                "END_DATE": "2026-09-30 00:00:00",
                "UPDATE_DATE": "2026-10-31 00:00:00",
                "HOLDER_RANK": 1,
                "HOLDER_NAME": "甲公司",
                "HOLDER_NEWTYPE": "保险",
                "FREE_HOLDNUM_RATIO": 30.0,
                "HOLD_NUM": 1000.0,
                "HOLD_NUM_CHANGE": "不变"
            }),
            serde_json::json!({
                "END_DATE": "2026-06-30 00:00:00",
                "UPDATE_DATE": "2026-07-31 00:00:00",
                "HOLDER_RANK": 1,
                "HOLDER_NAME": "自然人",
                "HOLDER_NEWTYPE": "个人",
                "FREE_HOLDNUM_RATIO": 5.0,
                "HOLD_NUM": 200.0,
                "HOLD_NUM_CHANGE": "不变"
            }),
        ]);
        let old = report_at(&reports, "2026-08-15").unwrap();
        let new = report_at(&reports, "2026-11-15").unwrap();
        assert_eq!(old.holding_ratio, Some(5.0));
        assert_eq!(new.holding_ratio, Some(30.0));
    }

    #[test]
    fn fills_timeline_report_points_when_flow_data_is_sparse() {
        let reports = vec![
            HolderReport {
                report_date: "2026-09-30".to_string(),
                notice_date: Some("2026-10-31".to_string()),
                holding_ratio: Some(70.0),
                holder_count: Some(150_000.0),
                ..Default::default()
            },
            HolderReport {
                report_date: "2026-06-30".to_string(),
                notice_date: Some("2026-08-28".to_string()),
                holding_ratio: Some(71.0),
                holder_count: Some(160_000.0),
                ..Default::default()
            },
            HolderReport {
                report_date: "2026-03-31".to_string(),
                notice_date: Some("2026-04-30".to_string()),
                holding_ratio: Some(72.0),
                ..Default::default()
            },
        ];
        let mut timeline = vec![HolderPoint {
            date: "2026-12-31".to_string(),
            dealer_type: "主力进场".to_string(),
            holding_ratio: Some(70.0),
            main_net_inflow: Some(10.0),
            main_net_ratio: Some(5.0),
            report_date: Some("2026-09-30".to_string()),
            notice_date: Some("2026-10-31".to_string()),
            ..Default::default()
        }];
        ensure_report_timeline_points(&mut timeline, &reports);
        assert_eq!(timeline.len(), 3);
        assert_eq!(
            timeline.iter().map(|point| point.date.as_str()).collect::<Vec<_>>(),
            vec!["2026-04-30", "2026-08-28", "2026-12-31"]
        );
        let latest_flow = timeline.last().expect("latest flow point");
        assert_eq!(latest_flow.report_date.as_deref(), Some("2026-09-30"));
        assert_eq!(latest_flow.main_net_ratio, Some(5.0));
        let older = timeline
            .iter()
            .find(|point| point.report_date.as_deref() == Some("2026-06-30"))
            .expect("older report point");
        assert_eq!(older.notice_date.as_deref(), Some("2026-08-28"));
        assert_eq!(older.holder_count, Some(160_000.0));
        assert_eq!(older.holding_ratio, Some(71.0));
    }

    #[test]
    fn normalizes_sparse_cached_timeline_from_reports() {
        let mut info = HolderInfo {
            reports: vec![
                HolderReport {
                    report_date: "2026-09-30".to_string(),
                    notice_date: Some("2026-10-31".to_string()),
                    float_shares: Some(1000.0),
                    ..Default::default()
                },
                HolderReport {
                    report_date: "2026-06-30".to_string(),
                    notice_date: Some("2026-08-28".to_string()),
                    float_shares: Some(900.0),
                    ..Default::default()
                },
            ],
            timeline: vec![HolderPoint {
                date: "2026-12-31".to_string(),
                report_date: Some("2026-09-30".to_string()),
                notice_date: Some("2026-10-31".to_string()),
                ..Default::default()
            }],
            ..Default::default()
        };
        normalize_holder_info_changes(&mut info);
        assert_eq!(info.timeline.len(), 2);
        assert_eq!(
            info.timeline.iter().map(|point| point.date.as_str()).collect::<Vec<_>>(),
            vec!["2026-08-28", "2026-12-31"]
        );
        let older = info
            .timeline
            .iter()
            .find(|point| point.report_date.as_deref() == Some("2026-06-30"))
            .expect("older report point");
        assert_eq!(older.float_shares, Some(900.0));
        assert_eq!(older.notice_date.as_deref(), Some("2026-08-28"));
    }

    #[test]
    fn prefers_cninfo_holder_rows_and_compares_metrics() {
        let mut reports = build_reports(vec![serde_json::json!({
            "END_DATE": "2026-09-30 00:00:00",
            "UPDATE_DATE": "2026-10-31 00:00:00",
            "HOLDER_RANK": 1,
            "HOLDER_NAME": "东方财富口径股东",
            "HOLDER_NEWTYPE": "其他",
            "FREE_HOLDNUM_RATIO": 30.0,
            "HOLD_NUM": 1000.0,
            "HOLD_NUM_CHANGE": "不变"
        })]);
        let official = vec![CninfoHolderReport {
            report_date: "2026-09-30".to_string(),
            holder_count: Some(100000.0),
            holder_count_change: Some(-5.0),
            rows: vec![crate::market::cninfo::CninfoHolderRow {
                rank: 1,
                name: "官方口径股东".to_string(),
                shares: Some(2000.0),
                ratio: Some(40.0),
                holder_type: "流通A股".to_string(),
                change: "未变".to_string(),
            }],
        }];
        let builder = VerificationBuilder::new("巨潮资讯（官方股东数据）", "东方财富 F10", true);
        let _builder = apply_cninfo_holder_reports(&mut reports, &official, builder);
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].holders[0].name, "官方口径股东");
        assert_eq!(reports[0].holders[0].holder_type, "其他");
        assert_eq!(reports[0].holders[0].ratio, Some(40.0));
        assert_eq!(reports[0].holding_ratio, Some(40.0));
        let float_shares = reports[0].float_shares.expect("float shares");
        assert!((float_shares - 1000.0 / 30.0 * 100.0).abs() < 1e-6);

        let verification = _builder.finish();
        assert!(
            verification
                .checks
                .iter()
                .any(|check| check.field == "holders.name.2026-09-30.1"
                    && check.status == "mismatch")
        );
        assert!(
            verification
                .checks
                .iter()
                .any(|check| check.field == "holders.shares.2026-09-30.1"
                    && check.status == "mismatch")
        );
    }

    #[test]
    fn holder_change_uses_share_delta_instead_of_cninfo_ratio_change() {
        let mut reports = build_reports(vec![
            serde_json::json!({
                "END_DATE": "2026-09-30 00:00:00",
                "UPDATE_DATE": "2026-10-31 00:00:00",
                "HOLDER_RANK": 10,
                "HOLDER_NAME": "某保险产品",
                "HOLDER_NEWTYPE": "保险",
                "FREE_HOLDNUM_RATIO": 2.29,
                "HOLD_NUM": 762617186.0,
                "HOLD_NUM_CHANGE": "-62566154"
            }),
            serde_json::json!({
                "END_DATE": "2026-06-30 00:00:00",
                "UPDATE_DATE": "2026-07-31 00:00:00",
                "HOLDER_RANK": 10,
                "HOLDER_NAME": "某保险产品",
                "HOLDER_NEWTYPE": "保险",
                "FREE_HOLDNUM_RATIO": 2.4776,
                "HOLD_NUM": 825183340.0,
                "HOLD_NUM_CHANGE": "不变"
            }),
        ]);
        reports[0].holders[0].change = Some("-0.187".to_string());
        recompute_holder_changes(&mut reports);
        assert_eq!(reports[0].holders[0].change.as_deref(), Some("-62566154"));
        assert_eq!(reports[0].holders[0].ratio, Some(2.29));
        assert_eq!(reports[1].holders[0].change.as_deref(), Some("不变"));
    }

    #[test]
    fn holder_change_marks_new_position_and_ignores_cninfo_ratio_number() {
        assert_eq!(normalize_official_change("-0.187"), None);
        assert_eq!(normalize_official_change("未变").as_deref(), Some("不变"));
        assert_eq!(
            normalize_eastmoney_change("-62566154").as_deref(),
            Some("-62566154")
        );
        let mut reports = build_reports(vec![serde_json::json!({
            "END_DATE": "2026-09-30 00:00:00",
            "UPDATE_DATE": "2026-10-31 00:00:00",
            "HOLDER_RANK": 1,
            "HOLDER_NAME": "新进股东",
            "HOLDER_NEWTYPE": "其他",
            "FREE_HOLDNUM_RATIO": 1.2,
            "HOLD_NUM": 12000000.0,
            "HOLD_NUM_CHANGE": "新进"
        })]);
        reports.insert(
            1,
            ReportSnapshot {
                report_date: "2026-06-30".to_string(),
                notice_date: None,
                holding_ratio: Some(1.0),
                float_shares: None,
                top_holder_ratio: Some(1.0),
                institution_ratio: None,
                top_holder_type: String::new(),
                holders: vec![HolderRow {
                    rank: 1,
                    name: "另一股东".to_string(),
                    holder_type: "其他".to_string(),
                    ratio: Some(1.0),
                    shares: Some(10_000_000.0),
                    change: None,
                }],
            },
        );
        reports[0].holders[0].change = Some("-0.187".to_string());
        recompute_holder_changes(&mut reports);
        assert_eq!(reports[0].holders[0].change.as_deref(), Some("新进"));
    }

    #[test]
    fn normalizes_cached_holder_info_changes() {
        let mut info = build_cninfo_fallback_holders(&[CninfoHolderReport {
            report_date: "2026-09-30".to_string(),
            holder_count: Some(100000.0),
            holder_count_change: Some(-5.0),
            rows: vec![crate::market::cninfo::CninfoHolderRow {
                rank: 1,
                name: "某股东".to_string(),
                shares: Some(850.0),
                ratio: Some(1.7),
                holder_type: "流通A股".to_string(),
                change: "-0.15".to_string(),
            }],
        }])
        .expect("fallback info");
        info.reports.push(HolderReport {
            report_date: "2026-06-30".to_string(),
            notice_date: None,
            holding_ratio: Some(2.0),
            holding_ratio_change: None,
            float_shares: None,
            float_shares_change: None,
            top_holder_ratio: Some(2.0),
            institution_ratio: Some(2.0),
            top_holder_type: "流通A股".to_string(),
            holder_count: Some(110000.0),
            holder_count_change: None,
            holders: vec![HolderRow {
                rank: 1,
                name: "某股东".to_string(),
                holder_type: "流通A股".to_string(),
                ratio: Some(2.0),
                shares: Some(1000.0),
                change: None,
            }],
        });
        info.holders = info.reports[0].holders.clone();
        info.holders[0].change = Some("-0.15".to_string());
        info.reports[0].float_shares = None;
        info.reports[0].float_shares_change = None;
        info.timeline[0].float_shares = None;
        info.timeline[0].float_shares_change = None;
        info.float_shares = None;
        info.float_shares_change = None;
        normalize_holder_info_changes(&mut info);
        assert_eq!(info.reports[0].holders[0].change.as_deref(), Some("-150"));
        assert_eq!(info.holders[0].change.as_deref(), Some("-150"));
        let latest_float = info.reports[0].float_shares.expect("latest float shares");
        assert!((latest_float - 50_000.0).abs() < 1e-6);
        assert!(info.reports[0]
            .float_shares_change
            .is_some_and(|value| value.abs() < 1e-6));
        let latest_point = info
            .timeline
            .iter()
            .find(|point| point.report_date.as_deref() == Some("2026-09-30"))
            .expect("latest point");
        let point_float = latest_point.float_shares.expect("point float shares");
        assert!((point_float - 50_000.0).abs() < 1e-6);
        assert!(latest_point
            .float_shares_change
            .is_some_and(|value| value.abs() < 1e-6));
        assert!(
            info.timeline
                .iter()
                .any(|point| point.report_date.as_deref() == Some("2026-06-30"))
        );
        assert!(info
            .float_shares
            .is_some_and(|value| (value - 50_000.0).abs() < 1e-6));
        assert!(info
            .float_shares_change
            .is_some_and(|value| value.abs() < 1e-6));
    }

    #[test]
    fn derives_float_shares_total_change_from_holder_ratios() {
        let reports = build_reports(vec![
            serde_json::json!({
                "END_DATE": "2026-09-30 00:00:00",
                "UPDATE_DATE": "2026-10-31 00:00:00",
                "HOLDER_RANK": 1,
                "HOLDER_NAME": "甲公司",
                "HOLDER_NEWTYPE": "其他",
                "FREE_HOLDNUM_RATIO": 20.0,
                "HOLD_NUM": 600.0,
                "HOLD_NUM_CHANGE": "不变"
            }),
            serde_json::json!({
                "END_DATE": "2026-09-30 00:00:00",
                "UPDATE_DATE": "2026-10-31 00:00:00",
                "HOLDER_RANK": 2,
                "HOLDER_NAME": "乙公司",
                "HOLDER_NEWTYPE": "其他",
                "FREE_HOLDNUM_RATIO": 10.0,
                "HOLD_NUM": 300.0,
                "HOLD_NUM_CHANGE": "不变"
            }),
            serde_json::json!({
                "END_DATE": "2026-09-30 00:00:00",
                "UPDATE_DATE": "2026-10-31 00:00:00",
                "HOLDER_RANK": 3,
                "HOLDER_NAME": "无持股数股东",
                "HOLDER_NEWTYPE": "其他",
                "FREE_HOLDNUM_RATIO": 5.0,
                "HOLD_NUM_CHANGE": "不变"
            }),
            serde_json::json!({
                "END_DATE": "2026-06-30 00:00:00",
                "UPDATE_DATE": "2026-07-31 00:00:00",
                "HOLDER_RANK": 1,
                "HOLDER_NAME": "甲公司",
                "HOLDER_NEWTYPE": "其他",
                "FREE_HOLDNUM_RATIO": 25.0,
                "HOLD_NUM": 500.0,
                "HOLD_NUM_CHANGE": "不变"
            }),
        ]);
        assert_eq!(reports.len(), 2);
        let latest = reports[0].float_shares.expect("latest float shares");
        let older = reports[1].float_shares.expect("older float shares");
        assert!((latest - 3000.0).abs() < 1e-6);
        assert!((older - 2000.0).abs() < 1e-6);
        let change = float_shares_change_for("2026-09-30", &reports).expect("float change");
        assert!((change - 1000.0).abs() < 1e-6);
        assert_eq!(float_shares_change_for("2026-06-30", &reports), None);
    }

    #[test]
    fn builds_cninfo_fallback_when_eastmoney_is_unavailable() {
        let official = vec![CninfoHolderReport {
            report_date: "2026-09-30".to_string(),
            holder_count: Some(100000.0),
            holder_count_change: Some(-5.0),
            rows: vec![crate::market::cninfo::CninfoHolderRow {
                rank: 1,
                name: "中国贵州茅台酒厂(集团)有限责任公司".to_string(),
                shares: Some(681_282_900.0),
                ratio: Some(54.5),
                holder_type: "流通A股".to_string(),
                change: "未变".to_string(),
            }],
        }];
        let info = build_cninfo_fallback_holders(&official).expect("fallback info");
        assert_eq!(info.source, "巨潮资讯（官方股东数据）");
        assert_eq!(info.holder_count, Some(100000.0));
        assert_eq!(info.top_holder_ratio, Some(54.5));
        assert_eq!(info.reports.len(), 1);
        assert_eq!(info.timeline.len(), 1);
        let verification = info.verification.expect("verification");
        assert_eq!(verification.status, "fallback");
    }
}
