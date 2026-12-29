use chrono::{DateTime, Local, NaiveDate, NaiveDateTime};
use reqwest::header::REFERER;
use serde_json::{Value, json};

use crate::market::cninfo::{self, CninfoAnnouncements};
use crate::market::eastmoney::decode_eastmoney_text;
use crate::model::verification::normalize_text;
use crate::model::{FetchedEventData, Market, RawEvent, SymbolInfo};

const ANNOUNCEMENT_URL: &str = "https://np-anotice-stock.eastmoney.com/api/security/ann";
const NEWS_SEARCH_URL: &str = "https://search-api-web.eastmoney.com/search/jsonp";
const ANNOUNCEMENT_PAGE_SIZE: usize = 20;
const NEWS_PAGE_SIZE: usize = 12;
const NEWS_SUMMARY_LIMIT: usize = 240;

#[derive(Debug, Default)]
struct AnnouncementFetch {
    events: Vec<RawEvent>,
    resolved_name: Option<String>,
}

pub async fn fetch_company_events(
    http: &reqwest::Client,
    symbol_info: &SymbolInfo,
    symbol: &str,
    watch_name: Option<&str>,
) -> FetchedEventData {
    let mut result = FetchedEventData::default();

    if symbol_info.market == Market::AShare {
        let (cninfo_res, eastmoney_res) = tokio::join!(
            cninfo::fetch_cninfo_announcements(http, symbol_info, ANNOUNCEMENT_PAGE_SIZE),
            fetch_announcements(http, symbol_info),
        );
        let mut cninfo_events = Vec::new();
        match cninfo_res {
            Ok(fetched) => {
                if fetched.resolved_name.is_some() {
                    result.resolved_name = fetched.resolved_name.clone();
                }
                cninfo_events = convert_cninfo_announcements(fetched);
            }
            Err(error) => result.errors.push(format!("巨潮公告：{error}")),
        }
        let mut eastmoney_events = Vec::new();
        let mut eastmoney_name = None;
        match eastmoney_res {
            Ok(fetched) => {
                eastmoney_name = fetched.resolved_name;
                eastmoney_events = fetched.events;
            }
            Err(error) => result.errors.push(format!("公告：{error}")),
        }
        let name_hint = result
            .resolved_name
            .clone()
            .or_else(|| eastmoney_name.clone())
            .or_else(|| {
                watch_name
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
            });
        if result.resolved_name.is_none() {
            result.resolved_name = eastmoney_name;
        }
        result.events.extend(merge_announcement_events(
            cninfo_events,
            eastmoney_events,
            name_hint.as_deref(),
        ));
    }

    let keyword = result
        .resolved_name
        .clone()
        .or_else(|| {
            watch_name
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| fallback_search_keyword(symbol_info, symbol));

    match fetch_news(http, &keyword).await {
        Ok(events) => result.events.extend(events),
        Err(error) => result.errors.push(format!("资讯：{error}")),
    }

    result
}

fn convert_cninfo_announcements(fetched: CninfoAnnouncements) -> Vec<RawEvent> {
    fetched
        .items
        .into_iter()
        .map(|item| RawEvent {
            source: "巨潮公告",
            title: item.title,
            summary: item.summary,
            event_date: cninfo::announcement_time_text(item.time_ms),
            url: item.url,
            event_key: format!("cninfo:{}", item.id),
        })
        .collect()
}

fn merge_announcement_events(
    cninfo_events: Vec<RawEvent>,
    eastmoney_events: Vec<RawEvent>,
    company_name: Option<&str>,
) -> Vec<RawEvent> {
    if cninfo_events.is_empty() {
        return eastmoney_events;
    }
    let mut keys: Vec<(String, String)> = cninfo_events
        .iter()
        .map(|event| announcement_match_key(event, company_name))
        .collect();
    let mut merged = cninfo_events;
    for event in eastmoney_events {
        let key = announcement_match_key(&event, company_name);
        if keys.contains(&key) {
            continue;
        }
        keys.push(key);
        merged.push(event);
    }
    merged
}

fn announcement_match_key(event: &RawEvent, company_name: Option<&str>) -> (String, String) {
    let date: String = event.event_date.chars().take(10).collect();
    let title = normalized_announcement_title(&event.title, company_name);
    (date, title)
}

fn normalized_announcement_title(title: &str, company_name: Option<&str>) -> String {
    let mut text = title.trim();
    if let Some(name) = company_name.map(str::trim).filter(|name| !name.is_empty()) {
        if let Some(rest) = text.strip_prefix(name) {
            let rest = rest.trim_start_matches(|character: char| {
                character.is_whitespace()
                    || matches!(character, ':' | '：' | '-' | '—' | '·')
            });
            if !rest.is_empty() {
                text = rest;
            }
        }
    }
    if let Some(index) = text
        .char_indices()
        .take_while(|(index, _)| *index <= 12)
        .find_map(|(index, character)| {
            matches!(character, ':' | '：').then_some(index)
        })
    {
        let prefix = &text[..index];
        if !prefix.contains("关于") {
            let rest = text[index..].trim_start_matches([':', '：', ' ', '\u{3000}']);
            if !rest.is_empty() {
                text = rest;
            }
        }
    }
    normalize_text(text)
}

fn fallback_search_keyword(symbol_info: &SymbolInfo, symbol: &str) -> String {
    if let Some((_, code)) = symbol_info
        .eastmoney_secids
        .first()
        .and_then(|secid| secid.split_once('.'))
        && !code.trim().is_empty()
    {
        return code.trim().to_string();
    }
    symbol.trim().to_string()
}

async fn fetch_announcements(
    http: &reqwest::Client,
    symbol_info: &SymbolInfo,
) -> Result<AnnouncementFetch, String> {
    let Some(code) = symbol_info
        .eastmoney_secids
        .first()
        .and_then(|secid| secid.split_once('.'))
        .map(|(_, code)| code.trim().to_string())
        .filter(|code| !code.is_empty())
    else {
        return Ok(AnnouncementFetch::default());
    };

    let response = http
        .get(ANNOUNCEMENT_URL)
        .header(REFERER, "https://data.eastmoney.com/")
        .query(&[
            ("sr", "-1".to_string()),
            ("page_size", ANNOUNCEMENT_PAGE_SIZE.to_string()),
            ("page_index", "1".to_string()),
            ("ann_type", "A".to_string()),
            ("client_source", "web".to_string()),
            ("stock_list", code.clone()),
        ])
        .send()
        .await
        .map_err(|error| format!("请求失败: {error}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("返回 HTTP {status}"));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|error| format!("读取响应失败: {error}"))?;
    let text = decode_eastmoney_text(&bytes);
    parse_announcements(&text, &code)
}

async fn fetch_news(http: &reqwest::Client, keyword: &str) -> Result<Vec<RawEvent>, String> {
    let keyword = keyword.trim();
    if keyword.is_empty() {
        return Err("缺少搜索关键词".to_string());
    }
    let param = json!({
        "uid": "",
        "keyword": keyword,
        "type": ["cmsArticleWebOld"],
        "client": "web",
        "clientType": "web",
        "clientVersion": "curr",
        "param": {
            "cmsArticleWebOld": {
                "searchScope": "default",
                "sort": "time",
                "pageIndex": 1,
                "pageSize": NEWS_PAGE_SIZE,
                "preTag": "<em>",
                "postTag": "</em>"
            }
        }
    })
    .to_string();

    let response = http
        .get(NEWS_SEARCH_URL)
        .header(REFERER, "https://so.eastmoney.com/")
        .query(&[("cb", "jQuery"), ("param", param.as_str())])
        .send()
        .await
        .map_err(|error| format!("请求失败: {error}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("返回 HTTP {status}"));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|error| format!("读取响应失败: {error}"))?;
    let text = decode_eastmoney_text(&bytes);
    parse_news_response(&text)
}

fn parse_announcements(text: &str, code: &str) -> Result<AnnouncementFetch, String> {
    let value: Value =
        serde_json::from_str(text.trim()).map_err(|error| format!("解析公告数据失败: {error}"))?;
    if value.get("success").and_then(Value::as_i64) == Some(0) {
        let message = value
            .get("error")
            .and_then(Value::as_str)
            .filter(|message| !message.trim().is_empty())
            .or_else(|| value.get("msg").and_then(Value::as_str))
            .unwrap_or("未知错误");
        return Err(format!("公告接口提示: {message}"));
    }

    let list = value
        .pointer("/data/list")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut fetched = AnnouncementFetch::default();
    for item in list {
        let title = ["title_ch", "title"]
            .iter()
            .find_map(|key| {
                item.get(*key)
                    .and_then(Value::as_str)
                    .map(clean_html)
                    .filter(|title| !title.is_empty())
            })
            .unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        let art_code = item
            .get("art_code")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let event_date = ["notice_date", "sort_date", "display_time"]
            .iter()
            .find_map(|key| {
                item.get(*key)
                    .and_then(Value::as_str)
                    .map(normalize_event_date)
                    .filter(|date| !date.is_empty())
            })
            .unwrap_or_default();
        let columns = item
            .get("columns")
            .and_then(Value::as_array)
            .map(|columns| {
                let mut names: Vec<String> = Vec::new();
                for column in columns {
                    let name = clean_html(
                        column
                            .get("column_name")
                            .and_then(Value::as_str)
                            .unwrap_or(""),
                    );
                    if !name.is_empty() && !names.contains(&name) {
                        names.push(name);
                    }
                }
                names.join(" / ")
            })
            .unwrap_or_default();
        let summary = if columns.is_empty() {
            "公告".to_string()
        } else {
            columns
        };
        if fetched.resolved_name.is_none() {
            fetched.resolved_name = item
                .get("codes")
                .and_then(Value::as_array)
                .and_then(|codes| {
                    codes.iter().find_map(|stock| {
                        stock
                            .get("short_name")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|name| !name.is_empty())
                            .map(str::to_string)
                    })
                });
        }
        let url = if art_code.is_empty() {
            String::new()
        } else {
            format!("https://data.eastmoney.com/notices/detail/{code}/{art_code}.html")
        };
        let event_key = if art_code.is_empty() {
            format!("ann:{event_date}:{title}")
        } else {
            format!("ann:{art_code}")
        };
        fetched.events.push(RawEvent {
            source: "公告",
            title,
            summary,
            event_date,
            url,
            event_key,
        });
    }
    Ok(fetched)
}

fn parse_news_response(text: &str) -> Result<Vec<RawEvent>, String> {
    let json_text = unwrap_jsonp(text);
    let value: Value =
        serde_json::from_str(json_text).map_err(|error| format!("解析资讯数据失败: {error}"))?;
    if let Some(code) = value.get("code").and_then(Value::as_i64)
        && code != 0
    {
        let message = value
            .get("msg")
            .and_then(Value::as_str)
            .unwrap_or("未知错误");
        return Err(format!("资讯接口提示: {message}"));
    }
    let result = value.get("result");
    let list = result
        .and_then(|result| result.get("cmsArticleWebOld"))
        .or_else(|| result.and_then(|result| result.get("cmsArticleWeb")))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut events = Vec::new();
    for item in list {
        let title = clean_html(item.get("title").and_then(Value::as_str).unwrap_or(""));
        if title.is_empty() {
            continue;
        }
        let summary = truncate_chars(
            &clean_html(item.get("content").and_then(Value::as_str).unwrap_or("")),
            NEWS_SUMMARY_LIMIT,
        );
        let event_date = normalize_event_date(
            item.get("date").and_then(Value::as_str).unwrap_or(""),
        );
        let code = item
            .get("code")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let url = item
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let event_key = if !code.is_empty() {
            format!("news:{code}")
        } else if !url.is_empty() {
            format!("news:{url}")
        } else {
            format!("news:{event_date}:{title}")
        };
        events.push(RawEvent {
            source: "资讯",
            title,
            summary,
            event_date,
            url,
            event_key,
        });
    }
    Ok(events)
}

fn unwrap_jsonp(text: &str) -> &str {
    let trimmed = text.trim().trim_start_matches('\u{feff}').trim();
    if let (Some(start), Some(end)) = (trimmed.find('('), trimmed.rfind(')'))
        && start < end
    {
        let inner = trimmed[start + 1..end].trim();
        if inner.starts_with('{') {
            return inner;
        }
    }
    trimmed
}

fn normalize_event_date(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let compact = trimmed.trim_end_matches('Z').replace('T', " ");
    let head: String = compact.chars().take(19).collect();
    for format in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M"] {
        if let Ok(datetime) = NaiveDateTime::parse_from_str(compact.as_str(), format) {
            return datetime.format("%Y-%m-%d %H:%M:%S").to_string();
        }
    }
    if let Ok(datetime) = NaiveDateTime::parse_from_str(head.as_str(), "%Y-%m-%d %H:%M:%S") {
        return datetime.format("%Y-%m-%d %H:%M:%S").to_string();
    }
    for format in ["%Y-%m-%d", "%Y/%m/%d"] {
        if let Ok(date) = NaiveDate::parse_from_str(trimmed, format) {
            return format!("{} 00:00:00", date.format("%Y-%m-%d"));
        }
    }
    if trimmed.chars().all(|character| character.is_ascii_digit())
        && let Ok(value) = trimmed.parse::<i64>()
    {
        let seconds = if value > 10_000_000_000 {
            value / 1000
        } else {
            value
        };
        if let Some(datetime) = DateTime::from_timestamp(seconds, 0) {
            return datetime
                .with_timezone(&Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string();
        }
    }
    String::new()
}

fn truncate_chars(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut result: String = text.chars().take(limit).collect();
    result.push('…');
    result
}

fn clean_html(input: &str) -> String {
    let mut without_tags = String::with_capacity(input.len());
    let mut in_tag = false;
    for character in input.chars() {
        match character {
            '<' => {
                in_tag = true;
                without_tags.push(' ');
            }
            '>' => in_tag = false,
            _ if !in_tag => without_tags.push(character),
            _ => {}
        }
    }
    let decoded = decode_entities(&without_tags);
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn decode_entities(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(index) = rest.find('&') {
        output.push_str(&rest[..index]);
        let after = &rest[index..];
        if let Some(end) = after.find(';')
            && let Some(character) = decode_entity(&after[1..end])
        {
            output.push(character);
            rest = &after[end + 1..];
            continue;
        }
        output.push('&');
        rest = &after[1..];
    }
    output.push_str(rest);
    output
}

fn decode_entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" | "ensp" | "emsp" | "thinsp" => Some(' '),
        "ldquo" => Some('“'),
        "rdquo" => Some('”'),
        "lsquo" => Some('‘'),
        "rsquo" => Some('’'),
        "middot" => Some('·'),
        "mdash" => Some('—'),
        "hellip" => Some('…'),
        _ => {
            if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                u32::from_str_radix(hex, 16)
                    .ok()
                    .and_then(char::from_u32)
            } else if let Some(decimal) = name.strip_prefix('#') {
                decimal.parse::<u32>().ok().and_then(char::from_u32)
            } else {
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_html_and_decodes_entities() {
        assert_eq!(
            clean_html("<em>正川股份</em>&nbsp;：拟5000万&amp;回购&#x80a1;份"),
            "正川股份 ：拟5000万&回购股份"
        );
        assert_eq!(
            clean_html("\u{3000}回购  股份 \n 公告"),
            "回购 股份 公告"
        );
    }

    #[test]
    fn normalizes_event_dates() {
        assert_eq!(
            normalize_event_date("2026-12-15 00:00:00"),
            "2026-12-15 00:00:00"
        );
        assert_eq!(normalize_event_date("2026-12-24"), "2026-12-24 00:00:00");
        assert_eq!(
            normalize_event_date("2026-12-14T16:46:13"),
            "2026-12-14 16:46:13"
        );
        assert_eq!(
            normalize_event_date("2026-12-14 16:46:13:504"),
            "2026-12-14 16:46:13"
        );
        assert!(normalize_event_date("不是日期").is_empty());
        assert!(normalize_event_date("").is_empty());
    }

    #[test]
    fn parses_announcements() {
        let raw = r#"{
            "success": 1,
            "data": {
                "list": [{
                    "art_code": "AN202612141832696048",
                    "codes": [{"short_name": "正川股份", "stock_code": "603976"}],
                    "columns": [{"column_name": "回购实施公告"}],
                    "notice_date": "2026-12-15 00:00:00",
                    "title": "正川股份:关于首次回购公司股份的公告",
                    "title_ch": ""
                }]
            }
        }"#;
        let fetched = parse_announcements(raw, "603976").unwrap();
        assert_eq!(fetched.resolved_name.as_deref(), Some("正川股份"));
        assert_eq!(fetched.events.len(), 1);
        let event = &fetched.events[0];
        assert_eq!(event.source, "公告");
        assert_eq!(event.title, "正川股份:关于首次回购公司股份的公告");
        assert_eq!(event.summary, "回购实施公告");
        assert_eq!(event.event_date, "2026-12-15 00:00:00");
        assert_eq!(
            event.url,
            "https://data.eastmoney.com/notices/detail/603976/AN202612141832696048.html"
        );
        assert_eq!(event.event_key, "ann:AN202612141832696048");
    }

    #[test]
    fn parses_news_jsonp() {
        let raw = r#"jQuery({"code":0,"result":{"cmsArticleWebOld":[{
            "date": "2026-12-14 18:33:54",
            "code": "202612143954820294",
            "title": "<em>正川股份</em>首次回购2万股公司股票",
            "content": "<em>正川股份</em>表示，后续将继续实施回购。&nbsp;",
            "url": "https://finance.eastmoney.com/a/202612143954820294.html"
        }]}});"#;
        let events = parse_news_response(raw).unwrap();
        assert_eq!(events.len(), 1);
        let event = &events[0];
        assert_eq!(event.source, "资讯");
        assert_eq!(event.title, "正川股份 首次回购2万股公司股票");
        assert_eq!(event.summary, "正川股份 表示，后续将继续实施回购。");
        assert_eq!(event.event_date, "2026-12-14 18:33:54");
        assert_eq!(event.event_key, "news:202612143954820294");
    }

    #[test]
    fn falls_back_to_symbol_code_for_search() {
        let symbol = crate::market::parse_symbol("603976").unwrap();
        assert_eq!(fallback_search_keyword(&symbol, "sh603976"), "603976");
        let symbol = crate::market::parse_symbol("hk00700").unwrap();
        assert_eq!(fallback_search_keyword(&symbol, "hk00700"), "00700");
        let symbol = crate::market::parse_symbol("usAAPL").unwrap();
        assert_eq!(fallback_search_keyword(&symbol, "usAAPL"), "AAPL");
    }

    #[test]
    fn merges_cninfo_primary_and_eastmoney_supplements() {
        let cninfo = vec![RawEvent {
            source: "巨潮公告",
            title: "贵州茅台2026年中期权益分派实施公告".to_string(),
            summary: "巨潮资讯官方公告".to_string(),
            event_date: "2026-12-12 08:00:00".to_string(),
            url: "https://static.cninfo.com.cn/finalpage/2026-12-12/1225720858.PDF".to_string(),
            event_key: "cninfo:1225720858".to_string(),
        }];
        let eastmoney = vec![
            RawEvent {
                source: "公告",
                title: "贵州茅台:2026年中期权益分派实施公告".to_string(),
                summary: "分红".to_string(),
                event_date: "2026-12-12 00:00:00".to_string(),
                url: "https://data.eastmoney.com/notices/detail/600519/AN1.html".to_string(),
                event_key: "ann:AN1".to_string(),
            },
            RawEvent {
                source: "公告",
                title: "贵州茅台:关于召开2026年第三季度业绩说明会的公告".to_string(),
                summary: "说明会".to_string(),
                event_date: "2026-11-03 00:00:00".to_string(),
                url: "https://data.eastmoney.com/notices/detail/600519/AN2.html".to_string(),
                event_key: "ann:AN2".to_string(),
            },
        ];
        let merged = merge_announcement_events(cninfo, eastmoney, Some("贵州茅台"));
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].source, "巨潮公告");
        assert_eq!(merged[1].source, "公告");
        assert!(merged[1].title.contains("业绩说明会"));
    }

    #[test]
    fn falls_back_to_eastmoney_when_cninfo_is_empty() {
        let eastmoney = vec![RawEvent {
            source: "公告",
            title: "某公司:回购公告".to_string(),
            summary: "回购".to_string(),
            event_date: "2026-12-12 00:00:00".to_string(),
            url: String::new(),
            event_key: "ann:1".to_string(),
        }];
        let merged = merge_announcement_events(Vec::new(), eastmoney, Some("某公司"));
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].source, "公告");
    }
}
