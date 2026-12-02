use chrono::{NaiveDate, NaiveDateTime};

pub fn parse_time_ms(value: &str) -> Option<i64> {
    let value = value.trim();
    for format in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M"] {
        if let Ok(datetime) = NaiveDateTime::parse_from_str(value, format) {
            return Some(datetime.and_utc().timestamp_millis());
        }
    }
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .ok()
        .and_then(|date| date.and_hms_opt(0, 0, 0))
        .map(|datetime| datetime.and_utc().timestamp_millis())
}

pub(crate) fn parse_tencent_time(raw: &str) -> Option<(i64, String)> {
    if let Ok(datetime) = NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S") {
        return Some((datetime.and_utc().timestamp_millis(), raw.to_string()));
    }
    if let Ok(datetime) = NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M") {
        return Some((datetime.and_utc().timestamp_millis(), raw.to_string()));
    }
    if let Ok(datetime) = NaiveDateTime::parse_from_str(raw, "%Y%m%d%H%M%S") {
        return Some((
            datetime.and_utc().timestamp_millis(),
            datetime.format("%Y-%m-%d %H:%M:%S").to_string(),
        ));
    }
    if let Ok(datetime) = NaiveDateTime::parse_from_str(raw, "%Y%m%d%H%M") {
        return Some((
            datetime.and_utc().timestamp_millis(),
            datetime.format("%Y-%m-%d %H:%M").to_string(),
        ));
    }
    if let Ok(date) = NaiveDate::parse_from_str(raw, "%Y-%m-%d") {
        return Some((
            date.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis(),
            raw.to_string(),
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_times() {
        assert_eq!(parse_time_ms("2026-11-25"), Some(1_795_564_800_000));
        assert_eq!(parse_time_ms("2026-11-25 09:35"), Some(1_795_599_300_000));
        assert!(parse_time_ms("not-a-date").is_none());

        let (time_ms, label) = parse_tencent_time("202611251325").unwrap();
        assert_eq!(time_ms, 1_795_613_100_000);
        assert_eq!(label, "2026-11-25 13:25");

        let (time_ms, label) = parse_tencent_time("2026-11-25").unwrap();
        assert_eq!(time_ms, 1_795_564_800_000);
        assert_eq!(label, "2026-11-25");
    }
}
