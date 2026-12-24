use chrono::Local;
use serde_json::Value;

use crate::market::eastmoney::decode_eastmoney_text;
use crate::market::util::{fetch_url, value_as_f64, value_as_string};
use crate::model::{HolderInfo, HolderPoint, HolderReport, HolderRow, SymbolInfo};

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
    let (holders_res, holdernum_res, fflow_res) = tokio::join!(
        fetch_eastmoney_data(http, &holders_url),
        fetch_eastmoney_data(http, &holdernum_url),
        fetch_eastmoney_data(http, &fflow_url),
    );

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
        return Err("未获取到十大流通股东数据".to_string());
    }
    let holdernum_rows = holdernum_res.unwrap_or(None);

    let mut reports = build_reports(rows);
    reports.sort_by(|a, b| b.report_date.cmp(&a.report_date));
    if reports.is_empty() {
        return Err("未获取到十大流通股东数据".to_string());
    }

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
        report_details.push(HolderReport {
            report_date: report.report_date.clone(),
            notice_date: report.notice_date.clone(),
            holding_ratio: report.holding_ratio,
            holding_ratio_change: ratio_change,
            top_holder_ratio: report.top_holder_ratio,
            institution_ratio: report.institution_ratio,
            top_holder_type: report.top_holder_type.clone(),
            holder_count: holdernum.map(|item| item.1),
            holder_count_change: holdernum.and_then(|item| item.2),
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
            timeline.push(make_point(
                date.clone(),
                report,
                holdernum_at(&holdernums, date),
                Some(inflow5),
                Some(main5),
                ratio_change,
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
            timeline.push(make_point(
                date.clone(),
                report,
                holdernum_at(&holdernums, &date),
                None,
                None,
                ratio_change,
            ));
        }
    }

    let latest = timeline.last().cloned().unwrap_or_default();
    let latest_report = &reports[0];
    let (main_net_inflow, main_net_ratio) = flows
        .last()
        .map(|(_, inflow, ratio)| (Some(*inflow), Some(*ratio)))
        .unwrap_or((latest.main_net_inflow, latest.main_net_ratio));

    Ok(Some(HolderInfo {
        dealer_type: latest.dealer_type,
        dealer_basis: latest.dealer_basis,
        timeline,
        reports: report_details,
        holding_ratio: latest.holding_ratio,
        top_holder_ratio: latest.top_holder_ratio,
        institution_ratio: latest.institution_ratio,
        top_holder_type: latest.top_holder_type,
        holder_count: latest.holder_count,
        holder_count_change: latest.holder_count_change,
        main_net_inflow,
        main_net_ratio,
        report_date: Some(latest_report.report_date.clone()),
        notice_date: latest_report.notice_date.clone(),
        fetched_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        source: "eastmoney".to_string(),
        holders: latest_report.holders.clone(),
    }))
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
                .or_else(|| field_str(&row, "HOLDNUM_CHANGE_NAME")),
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
            ReportSnapshot {
                notice_date,
                holding_ratio: sum_ratios(&holders),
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

#[allow(clippy::too_many_arguments)]
fn make_point(
    date: String,
    report: Option<&ReportSnapshot>,
    holdernum: Option<&(String, f64, Option<f64>)>,
    main_net_inflow: Option<f64>,
    main_net_ratio: Option<f64>,
    holding_ratio_change: Option<f64>,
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
}
