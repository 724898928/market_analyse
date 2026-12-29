use std::collections::HashMap;

use chrono::{Duration as ChronoDuration, Utc};
use reqwest::header::{REFERER, USER_AGENT};
use serde_json::Value;

use crate::market::util::{fetch_url, value_as_f64, value_as_string};
use crate::model::verification::{normalize_text, numbers_match};
use crate::model::{
    DataVerification, FieldCheck, IndustryStat, LeaderBoard, LeaderStock, VerificationBuilder,
};

const THS_LIMIT_UP_URL: &str = "https://data.10jqka.com.cn/dataapi/limit_up/limit_up_pool";
const THS_FIELDS: &str =
    "199112,10,9001,330323,330324,330325,9002,330329,133971,133970,1968584,3475914,9003,9004";
const THS_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub async fn fetch_daily_leaders(
    http: &reqwest::Client,
    page: usize,
    page_size: usize,
    industry: Option<&str>,
) -> Result<LeaderBoard, String> {
    let page = page.max(1);
    let page_size = page_size.clamp(1, 100);
    let today = Utc::now().with_timezone(&chrono_tz::Asia::Shanghai);
    let industry = industry.map(str::trim).filter(|value| !value.is_empty());

    let mut empty_board: Option<LeaderBoard> = None;
    for offset in 0..=7 {
        let date = today - ChronoDuration::days(offset);
        let date_text = date.format("%Y%m%d").to_string();
        let (eastmoney_res, ths_res) = tokio::join!(
            fetch_all_leaders_for_date(http, &date_text),
            fetch_ths_leaders_for_date(http, &date_text),
        );
        let (all, verification) = resolve_leaders_for_date(&date_text, eastmoney_res, ths_res)?;
        if all.is_empty() {
            if empty_board.is_none() {
                empty_board = Some(LeaderBoard {
                    date: format_leader_date(&date_text),
                    total: 0,
                    page,
                    page_size,
                    pages: 0,
                    industry: industry.map(str::to_string),
                    industries: Vec::new(),
                    items: Vec::new(),
                    verification,
                });
            }
            continue;
        }

        let industries = build_industry_stats(&all);
        let filtered: Vec<LeaderStock> = match industry {
            Some(selected) => all
                .into_iter()
                .filter(|item| item.industry.as_deref() == Some(selected))
                .collect(),
            None => all,
        };
        let total = filtered.len();
        let pages = total.div_ceil(page_size);
        let start = (page - 1).saturating_mul(page_size);
        let items = if start >= total {
            Vec::new()
        } else {
            filtered.into_iter().skip(start).take(page_size).collect()
        };

        return Ok(LeaderBoard {
            date: format_leader_date(&date_text),
            total,
            page,
            page_size,
            pages,
            industry: industry.map(str::to_string),
            industries,
            items,
            verification,
        });
    }

    Ok(empty_board.expect("至少尝试过一个日期"))
}

fn resolve_leaders_for_date(
    date_text: &str,
    eastmoney_res: Result<Vec<LeaderStock>, String>,
    ths_res: Result<Vec<LeaderStock>, String>,
) -> Result<(Vec<LeaderStock>, Option<DataVerification>), String> {
    match (eastmoney_res, ths_res) {
        (Ok(eastmoney), Ok(ths)) => {
            if eastmoney.is_empty() && ths.is_empty() {
                return Ok((Vec::new(), None));
            }
            if eastmoney.is_empty() {
                let builder = VerificationBuilder::new("同花顺涨停池", "东方财富涨停池", false)
                    .primary(true, "已返回涨停池数据")
                    .secondary(false, "原主源", "东方财富涨停池未返回涨停股票")
                    .fallback("东方财富涨停池未返回数据，已降级至同花顺涨停池")
                    .note("同花顺未提供行业分类、成交额与炸板次数，相关字段留空；连板口径与东财不完全一致");
                return Ok((ths, Some(builder.finish())));
            }
            let mut builder = VerificationBuilder::new("东方财富涨停池", "同花顺涨停池", false)
                .primary(true, "已返回涨停池数据");
            if ths.is_empty() {
                builder = builder
                    .secondary(false, "交叉校验", "同花顺涨停池未返回数据")
                    .note("同花顺涨停池为空，未能交叉校验");
            } else {
                builder = builder
                    .secondary(true, "交叉校验", "已返回涨停池数据");
                builder = apply_leader_checks(builder, &eastmoney, &ths, date_text);
            }
            Ok((eastmoney, Some(builder.finish())))
        }
        (Ok(eastmoney), Err(ths_error)) => {
            if eastmoney.is_empty() {
                return Ok((Vec::new(), None));
            }
            let builder = VerificationBuilder::new("东方财富涨停池", "同花顺涨停池", false)
                .primary(true, "已返回涨停池数据")
                .secondary(false, "交叉校验", ths_error)
                .note("同花顺涨停池不可用，未能交叉校验");
            Ok((eastmoney, Some(builder.finish())))
        }
        (Err(eastmoney_error), Ok(ths)) => {
            if ths.is_empty() {
                return Err(format!(
                    "东方财富涨停池：{eastmoney_error}；同花顺涨停池未返回数据"
                ));
            }
            let builder = VerificationBuilder::new("同花顺涨停池", "东方财富涨停池", false)
                .primary(true, "已返回涨停池数据")
                .secondary(false, "原主源", eastmoney_error)
                .fallback("东方财富涨停池不可用，已降级至同花顺涨停池")
                .note("同花顺未提供行业分类、成交额与炸板次数，相关字段留空；连板口径与东财不完全一致");
            Ok((ths, Some(builder.finish())))
        }
        (Err(eastmoney_error), Err(ths_error)) => Err(format!(
            "东方财富涨停池：{eastmoney_error}；同花顺涨停池：{ths_error}"
        )),
    }
}

fn apply_leader_checks(
    mut builder: VerificationBuilder,
    eastmoney: &[LeaderStock],
    ths: &[LeaderStock],
    date_text: &str,
) -> VerificationBuilder {
    builder = builder.check_number(
        "leaders.count",
        &format!("{date_text} 涨停池家数"),
        Some(eastmoney.len() as f64),
        Some(ths.len() as f64),
        0.0,
        0.0,
    );
    let ths_by_code: HashMap<&str, &LeaderStock> = ths
        .iter()
        .map(|item| (item.code.as_str(), item))
        .collect();
    let em_by_code: HashMap<&str, &LeaderStock> = eastmoney
        .iter()
        .map(|item| (item.code.as_str(), item))
        .collect();
    let common: Vec<(&LeaderStock, &LeaderStock)> = eastmoney
        .iter()
        .filter_map(|item| {
            ths_by_code
                .get(item.code.as_str())
                .map(|other| (item, *other))
        })
        .collect();
    let em_only: Vec<&LeaderStock> = eastmoney
        .iter()
        .filter(|item| !ths_by_code.contains_key(item.code.as_str()))
        .collect();
    let ths_only: Vec<&LeaderStock> = ths
        .iter()
        .filter(|item| !em_by_code.contains_key(item.code.as_str()))
        .collect();
    if !ths_only.is_empty() {
        builder = builder.note(format!(
            "同花顺独有 {} 只未参与逐项比对: {}",
            ths_only.len(),
            ths_only
                .iter()
                .take(5)
                .map(|item| format!("{}({})", item.name, item.code))
                .collect::<Vec<_>>()
                .join("、")
        ));
    }
    if !em_only.is_empty() {
        builder = builder.note(format!(
            "东方财富独有 {} 只未参与逐项比对: {}",
            em_only.len(),
            em_only
                .iter()
                .take(5)
                .map(|item| format!("{}({})", item.name, item.code))
                .collect::<Vec<_>>()
                .join("、")
        ));
    }
    if common.is_empty() {
        return builder.note("两源无共同涨停股票，仅核对涨停池家数");
    }

    let name_mismatches: Vec<String> = common
        .iter()
        .filter(|(em, ths)| normalize_text(&em.name) != normalize_text(&ths.name))
        .map(|(em, ths)| format!("{}({}/{})", em.code, em.name, ths.name))
        .collect();
    builder = builder.add_check(FieldCheck {
        field: "leaders.names".to_string(),
        label: "股票名称".to_string(),
        primary: format!("共同 {} 只", common.len()),
        secondary: format!("{} 只一致", common.len() - name_mismatches.len()),
        status: if name_mismatches.is_empty() {
            "match"
        } else {
            "mismatch"
        }
        .to_string(),
        detail: if name_mismatches.is_empty() {
            "两源共同股票名称一致".to_string()
        } else {
            format!(
                "名称差异: {}",
                name_mismatches.iter().take(3).cloned().collect::<Vec<_>>().join("；")
            )
        },
    });

    let metrics: [(&str, &str, f64, f64, fn(&LeaderStock) -> Option<f64>); 4] = [
        ("leaders.price", "最新价", 0.002, 0.02, |item| item.price),
        (
            "leaders.change_pct",
            "涨跌幅",
            0.005,
            0.05,
            |item| item.change_pct,
        ),
        (
            "leaders.turnover_rate",
            "换手率",
            0.005,
            0.05,
            |item| item.turnover_rate,
        ),
        (
            "leaders.float_market_cap",
            "流通市值",
            0.002,
            10_000.0,
            |item| item.float_market_cap,
        ),
    ];
    for (field, label, rel_tolerance, abs_tolerance, getter) in metrics {
        let mut compared = 0usize;
        let mut mismatches = Vec::new();
        for (em, ths) in &common {
            if let (Some(primary), Some(secondary)) = (getter(em), getter(ths)) {
                compared += 1;
                if !numbers_match(primary, secondary, rel_tolerance, abs_tolerance) {
                    mismatches.push(format!("{}: {:.4}/{:.4}", em.code, primary, secondary));
                }
            }
        }
        if compared == 0 {
            continue;
        }
        builder = builder.add_check(FieldCheck {
            field: field.to_string(),
            label: label.to_string(),
            primary: format!("共同 {compared} 只"),
            secondary: format!("{} 只一致", compared - mismatches.len()),
            status: if mismatches.is_empty() {
                "match"
            } else {
                "mismatch"
            }
            .to_string(),
            detail: if mismatches.is_empty() {
                format!(
                    "{compared} 只共同股票一致，容差 相对{:.2}%/绝对{}",
                    rel_tolerance * 100.0,
                    abs_tolerance
                )
            } else {
                format!(
                    "{compared} 只中 {} 只不一致: {}",
                    mismatches.len(),
                    mismatches.iter().take(3).cloned().collect::<Vec<_>>().join("；")
                )
            },
        });
    }
    builder.note(
        "同花顺未提供行业分类与成交额，相关字段保留东方财富数据；两源封单金额统计时点与连板(高连板)口径不同，未直接比对",
    )
}

async fn fetch_ths_leaders_for_date(
    http: &reqwest::Client,
    date: &str,
) -> Result<Vec<LeaderStock>, String> {
    let url = format!(
        "{THS_LIMIT_UP_URL}?page=1&limit=200&field={THS_FIELDS}\
         &filter=HS,GEM2STAR&order_field=330324&order_type=0&date={date}"
    );
    let response = http
        .get(&url)
        .header(USER_AGENT, THS_USER_AGENT)
        .header(REFERER, "https://data.10jqka.com.cn/")
        .send()
        .await
        .map_err(|error| format!("请求失败: {error}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("返回 HTTP {status}"));
    }
    let text = response
        .text()
        .await
        .map_err(|error| format!("读取响应失败: {error}"))?;
    let value: Value =
        serde_json::from_str(&text).map_err(|error| format!("解析同花顺涨停池失败: {error}"))?;
    parse_ths_leader_items(&value)
}

fn parse_ths_leader_items(value: &Value) -> Result<Vec<LeaderStock>, String> {
    let status = value
        .get("status_code")
        .and_then(Value::as_i64)
        .unwrap_or(-1);
    if status != 0 {
        let message = value
            .get("status_msg")
            .and_then(Value::as_str)
            .unwrap_or("未知错误");
        return Err(format!("同花顺涨停池接口提示 status_code={status}: {message}"));
    }
    Ok(value
        .pointer("/data/info")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(parse_ths_leader_stock).collect())
        .unwrap_or_default())
}

fn parse_ths_leader_stock(item: &Value) -> Option<LeaderStock> {
    let code = item.get("code").and_then(value_as_string)?.trim().to_string();
    if code.is_empty() {
        return None;
    }
    let market = if code.starts_with('6') { 1 } else { 0 };
    let high_days = item
        .get("high_days")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let first_limit_time = item
        .get("first_limit_up_time")
        .and_then(value_as_f64)
        .map(|value| value as i64)
        .and_then(format_unix_time);
    let last_limit_time = item
        .get("last_limit_up_time")
        .and_then(value_as_f64)
        .map(|value| value as i64)
        .and_then(format_unix_time);
    Some(LeaderStock {
        symbol: leader_symbol(&code, market),
        code,
        name: item
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string(),
        price: item.get("latest").and_then(value_as_f64),
        change_pct: item.get("change_rate").and_then(value_as_f64),
        boards: ths_boards(high_days),
        first_limit_time,
        last_limit_time,
        seal_amount: item.get("order_amount").and_then(value_as_f64),
        break_count: None,
        turnover_rate: item.get("turnover_rate").and_then(value_as_f64),
        amount: None,
        float_market_cap: item.get("currency_value").and_then(value_as_f64),
        total_market_cap: None,
        industry: None,
        stat_days: None,
        stat_count: None,
    })
}

fn ths_boards(high_days: &str) -> Option<i64> {
    let text = high_days.trim();
    if text == "首板" {
        return Some(1);
    }
    if let Some(rest) = text.strip_suffix("连板") {
        return rest.trim().parse::<i64>().ok();
    }
    None
}

fn format_unix_time(seconds: i64) -> Option<String> {
    if seconds <= 0 {
        return None;
    }
    chrono::DateTime::from_timestamp(seconds, 0)
        .map(|datetime| {
            datetime
                .with_timezone(&chrono_tz::Asia::Shanghai)
                .format("%H:%M:%S")
                .to_string()
        })
}

async fn fetch_all_leaders_for_date(
    http: &reqwest::Client,
    date: &str,
) -> Result<Vec<LeaderStock>, String> {
    let url = format!(
        "https://push2ex.eastmoney.com/getTopicZTPool?ut=7eea3edcaed734bea9cbfc24409ed989&dpt=wz.ztzt&Pageindex=0&pagesize=500&sort=lbc%3Adesc&date={date}"
    );
    let bytes = fetch_url(http, &url).await?;
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|error| format!("解析龙头股数据失败: {error}"))?;
    parse_leader_items(&value)
}

fn parse_leader_items(value: &Value) -> Result<Vec<LeaderStock>, String> {
    let rc = value.get("rc").and_then(Value::as_i64).unwrap_or(-1);
    if rc != 0 {
        return Err(format!("东方财富涨停板接口提示 rc={rc}"));
    }

    Ok(value
        .get("data")
        .filter(|data| !data.is_null())
        .and_then(|data| data.get("pool"))
        .and_then(Value::as_array)
        .map(|pool| pool.iter().filter_map(parse_leader_stock).collect())
        .unwrap_or_default())
}

fn build_industry_stats(items: &[LeaderStock]) -> Vec<IndustryStat> {
    use std::collections::BTreeMap;

    let mut groups: BTreeMap<String, Vec<&LeaderStock>> = BTreeMap::new();
    for item in items {
        let name = item
            .industry
            .clone()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "其他".to_string());
        groups.entry(name).or_default().push(item);
    }

    let total = items.len().max(1) as f64;
    let mut stats: Vec<IndustryStat> = groups
        .into_iter()
        .map(|(industry, group)| {
            let turnover: Vec<f64> = group.iter().filter_map(|item| item.turnover_rate).collect();
            let avg_turnover = if turnover.is_empty() {
                0.0
            } else {
                turnover.iter().sum::<f64>() / turnover.len() as f64
            };
            let top_stock = group
                .iter()
                .max_by_key(|item| item.boards.unwrap_or(0))
                .map(|item| item.name.clone())
                .unwrap_or_default();

            IndustryStat {
                industry,
                count: group.len(),
                ratio: group.len() as f64 / total * 100.0,
                max_boards: group
                    .iter()
                    .filter_map(|item| item.boards)
                    .max()
                    .unwrap_or(0),
                total_boards: group.iter().filter_map(|item| item.boards).sum(),
                seal_amount: group.iter().filter_map(|item| item.seal_amount).sum(),
                amount: group.iter().filter_map(|item| item.amount).sum(),
                avg_turnover,
                top_stock,
            }
        })
        .collect();

    stats.sort_by(|left, right| {
        right
            .count
            .cmp(&left.count)
            .then_with(|| right.max_boards.cmp(&left.max_boards))
            .then_with(|| left.industry.cmp(&right.industry))
    });
    stats
}

fn parse_leader_stock(item: &Value) -> Option<LeaderStock> {
    let code = item.get("c").and_then(value_as_string)?;
    let market = item.get("m").and_then(Value::as_i64).unwrap_or(0);
    let statistics = item.get("zttj");

    Some(LeaderStock {
        symbol: leader_symbol(&code, market),
        code,
        name: item
            .get("n")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string(),
        price: item
            .get("p")
            .and_then(value_as_f64)
            .map(|value| value / 1000.0),
        change_pct: item.get("zdp").and_then(value_as_f64),
        boards: item.get("lbc").and_then(Value::as_i64),
        first_limit_time: item
            .get("fbt")
            .and_then(Value::as_i64)
            .and_then(format_board_time),
        last_limit_time: item
            .get("lbt")
            .and_then(Value::as_i64)
            .and_then(format_board_time),
        seal_amount: item.get("fund").and_then(value_as_f64),
        break_count: item.get("zbc").and_then(Value::as_i64),
        turnover_rate: item.get("hs").and_then(value_as_f64),
        amount: item.get("amount").and_then(value_as_f64),
        float_market_cap: item.get("ltsz").and_then(value_as_f64),
        total_market_cap: item.get("tshare").and_then(value_as_f64),
        industry: item
            .get("hybk")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string),
        stat_days: statistics
            .and_then(|value| value.get("days"))
            .and_then(Value::as_i64),
        stat_count: statistics
            .and_then(|value| value.get("ct"))
            .and_then(Value::as_i64),
    })
}

fn leader_symbol(code: &str, market: i64) -> String {
    if market == 1 {
        format!("sh{code}")
    } else if code.starts_with('4') || code.starts_with('8') || code.starts_with("920") {
        format!("bj{code}")
    } else {
        format!("sz{code}")
    }
}

fn format_board_time(value: i64) -> Option<String> {
    if value <= 0 || value > 235_959 {
        return None;
    }
    let text = format!("{value:06}");
    Some(format!("{}:{}:{}", &text[0..2], &text[2..4], &text[4..6]))
}

fn format_leader_date(value: &str) -> String {
    if value.len() == 8 && value.chars().all(|character| character.is_ascii_digit()) {
        format!("{}-{}-{}", &value[0..4], &value[4..6], &value[6..8])
    } else {
        value.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_leader_items() {
        let value = json!({
            "rc": 0,
            "data": {
                "tc": 51,
                "qdate": 20990101,
                "pool": [{
                    "c": "002548",
                    "m": 0,
                    "n": "金新农",
                    "p": 5010,
                    "zdp": 10.10988998413086,
                    "amount": 875234384,
                    "ltsz": 4030402174.9,
                    "tshare": 4149150056.64,
                    "hs": 22.573965,
                    "lbc": 4,
                    "fbt": 92500,
                    "lbt": 95724,
                    "fund": 101571432,
                    "zbc": 2,
                    "hybk": "饲料",
                    "zttj": { "days": 9, "ct": 6 }
                }]
            }
        });

        let items = parse_leader_items(&value).unwrap();
        assert_eq!(items.len(), 1);

        let item = &items[0];
        assert_eq!(item.symbol, "sz002548");
        assert_eq!(item.name, "金新农");
        assert!((item.price.unwrap() - 5.01).abs() < 1e-9);
        assert_eq!(item.boards, Some(4));
        assert_eq!(item.first_limit_time.as_deref(), Some("09:25:00"));
        assert_eq!(item.last_limit_time.as_deref(), Some("09:57:24"));
        assert_eq!(item.stat_days, Some(9));
        assert_eq!(item.stat_count, Some(6));
        assert_eq!(item.industry.as_deref(), Some("饲料"));
    }

    #[test]
    fn parses_empty_leader_items() {
        assert!(
            parse_leader_items(&json!({ "rc": 0, "data": null }))
                .unwrap()
                .is_empty()
        );
        assert!(parse_leader_items(&json!({ "rc": 102 })).is_err());
    }

    #[test]
    fn builds_industry_stats() {
        let value = json!({
            "rc": 0,
            "data": {
                "pool": [
                    { "c": "002548", "m": 0, "n": "金新农", "p": 5010, "lbc": 4,
                      "fund": 100.0, "amount": 1000.0, "hs": 20.0, "hybk": "饲料" },
                    { "c": "002001", "m": 0, "n": "饲料二", "p": 1000, "lbc": 2,
                      "fund": 50.0, "amount": 500.0, "hs": 10.0, "hybk": "饲料" },
                    { "c": "002579", "m": 0, "n": "中京电子", "p": 1782, "lbc": 6,
                      "fund": 200.0, "amount": 2000.0, "hs": 30.0, "hybk": "元件" }
                ]
            }
        });
        let items = parse_leader_items(&value).unwrap();
        let stats = build_industry_stats(&items);

        assert_eq!(stats.len(), 2);
        assert_eq!(stats[0].industry, "饲料");
        assert_eq!(stats[0].count, 2);
        assert!((stats[0].ratio - 200.0 / 3.0).abs() < 1e-9);
        assert_eq!(stats[0].max_boards, 4);
        assert_eq!(stats[0].total_boards, 6);
        assert_eq!(stats[0].seal_amount, 150.0);
        assert_eq!(stats[0].amount, 1500.0);
        assert!((stats[0].avg_turnover - 15.0).abs() < 1e-9);
        assert_eq!(stats[0].top_stock, "金新农");

        assert_eq!(stats[1].industry, "元件");
        assert_eq!(stats[1].count, 1);
        assert_eq!(stats[1].max_boards, 6);
        assert_eq!(stats[1].top_stock, "中京电子");
    }

    #[test]
    fn groups_missing_industry_as_other() {
        let value = json!({
            "rc": 0,
            "data": { "pool": [{ "c": "000001", "m": 0, "n": "测试", "hybk": "" }] }
        });
        let items = parse_leader_items(&value).unwrap();
        let stats = build_industry_stats(&items);
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].industry, "其他");
        assert_eq!(stats[0].count, 1);
        assert_eq!(stats[0].max_boards, 0);
        assert_eq!(stats[0].avg_turnover, 0.0);
    }

    #[test]
    fn formats_leader_symbols_and_times() {
        assert_eq!(leader_symbol("600000", 1), "sh600000");
        assert_eq!(leader_symbol("000001", 0), "sz000001");
        assert_eq!(leader_symbol("920001", 0), "bj920001");
        assert_eq!(leader_symbol("430047", 0), "bj430047");

        assert_eq!(format_board_time(92500).as_deref(), Some("09:25:00"));
        assert_eq!(format_board_time(141141).as_deref(), Some("14:11:41"));
        assert_eq!(format_board_time(0), None);
        assert_eq!(format_board_time(240000), None);

        assert_eq!(format_leader_date("20261126"), "2026-11-26");
        assert_eq!(format_leader_date("unknown"), "unknown");
    }

    #[test]
    fn parses_ths_limit_up_items() {
        let value = json!({
            "status_code": 0,
            "data": {
                "info": [
                    {
                        "code": "603976",
                        "name": "正川股份",
                        "latest": 22.0,
                        "change_rate": 10.0,
                        "turnover_rate": 6.1329,
                        "currency_value": 3775519600.0,
                        "order_amount": 1661000.0,
                        "high_days": "3天2板",
                        "first_limit_up_time": "1798439175",
                        "last_limit_up_time": "1798439175"
                    },
                    {
                        "code": "301190",
                        "name": "善水科技",
                        "latest": 30.68,
                        "change_rate": 19.9844,
                        "turnover_rate": 16.0709,
                        "currency_value": 5579280700.0,
                        "order_amount": 1800916.0,
                        "high_days": "首板",
                        "first_limit_up_time": "1798440489",
                        "last_limit_up_time": "1798440489"
                    }
                ]
            }
        });
        let items = parse_ths_leader_items(&value).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].symbol, "sh603976");
        assert_eq!(items[0].name, "正川股份");
        assert_eq!(items[0].price, Some(22.0));
        assert_eq!(items[0].boards, None);
        assert_eq!(items[0].float_market_cap, Some(3775519600.0));
        assert!(items[0].first_limit_time.is_some());
        assert_eq!(items[1].symbol, "sz301190");
        assert_eq!(items[1].boards, Some(1));
    }

    #[test]
    fn falls_back_to_ths_when_eastmoney_is_unavailable() {
        let ths = parse_ths_leader_items(&json!({
            "status_code": 0,
            "data": { "info": [{
                "code": "603976",
                "name": "正川股份",
                "latest": 22.0,
                "change_rate": 10.0,
                "turnover_rate": 6.1329,
                "currency_value": 3775519600.0,
                "high_days": "首板"
            }] }
        }))
        .unwrap();
        let (items, verification) =
            resolve_leaders_for_date("20261228", Err("东财不可用".to_string()), Ok(ths)).unwrap();
        assert_eq!(items.len(), 1);
        let verification = verification.unwrap();
        assert_eq!(verification.status, "fallback");
        assert_eq!(verification.primary_source, "同花顺涨停池");
    }

    #[test]
    fn cross_checks_eastmoney_and_ths_leader_fields() {
        let eastmoney = parse_leader_items(&json!({
            "rc": 0,
            "data": { "pool": [{
                "c": "603976", "m": 0, "n": "正川股份", "p": 22000,
                "zdp": 10.0, "hs": 6.1329, "ltsz": 3775519638.0, "lbc": 1
            }] }
        }))
        .unwrap();
        let ths = parse_ths_leader_items(&json!({
            "status_code": 0,
            "data": { "info": [{
                "code": "603976", "name": "正川股份", "latest": 22.0,
                "change_rate": 10.0, "turnover_rate": 6.1329,
                "currency_value": 3775519600.0, "high_days": "3天2板"
            }] }
        }))
        .unwrap();
        let (items, verification) =
            resolve_leaders_for_date("20261228", Ok(eastmoney), Ok(ths)).unwrap();
        assert_eq!(items.len(), 1);
        let verification = verification.unwrap();
        assert_eq!(verification.status, "verified");
        assert!(verification.checks.iter().all(|check| check.status != "mismatch"));
    }
}
