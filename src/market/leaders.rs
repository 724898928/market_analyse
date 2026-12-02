use chrono::{Duration as ChronoDuration, Utc};
use serde_json::Value;

use crate::market::util::{fetch_url, value_as_f64, value_as_string};
use crate::model::{IndustryStat, LeaderBoard, LeaderStock};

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
        let all = fetch_all_leaders_for_date(http, &date_text).await?;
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
        });
    }

    Ok(empty_board.expect("至少尝试过一个日期"))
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
}
