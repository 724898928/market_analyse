use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SourceStatus {
    pub name: String,
    pub role: String,
    pub ok: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FieldCheck {
    pub field: String,
    pub label: String,
    pub primary: String,
    pub secondary: String,
    pub status: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DataVerification {
    pub status: String,
    pub label: String,
    pub primary_source: String,
    pub secondary_source: String,
    pub sources: Vec<SourceStatus>,
    pub checks: Vec<FieldCheck>,
    pub notes: Vec<String>,
}

impl DataVerification {
    #[allow(dead_code)]
    pub fn mismatch_count(&self) -> usize {
        self.checks.iter().filter(|c| c.status == "mismatch").count()
    }
}

pub struct VerificationBuilder {
    primary_name: String,
    secondary_name: String,
    official_primary: bool,
    primary_ok: bool,
    secondary_ok: bool,
    fallback: bool,
    sources: Vec<SourceStatus>,
    checks: Vec<FieldCheck>,
    notes: Vec<String>,
}

impl VerificationBuilder {
    pub fn new(primary_name: &str, secondary_name: &str, official_primary: bool) -> Self {
        Self {
            primary_name: primary_name.to_string(),
            secondary_name: secondary_name.to_string(),
            official_primary,
            primary_ok: false,
            secondary_ok: false,
            fallback: false,
            sources: Vec::new(),
            checks: Vec::new(),
            notes: Vec::new(),
        }
    }

    pub fn primary(mut self, ok: bool, message: impl Into<String>) -> Self {
        let role = if self.official_primary { "官方主源" } else { "主源" };
        self.primary_ok = ok;
        self.sources.push(SourceStatus {
            name: self.primary_name.clone(),
            role: role.to_string(),
            ok,
            message: message.into(),
        });
        self
    }

    pub fn secondary(
        mut self,
        ok: bool,
        role: &str,
        message: impl Into<String>,
    ) -> Self {
        self.secondary_ok = ok;
        self.sources.push(SourceStatus {
            name: self.secondary_name.clone(),
            role: role.to_string(),
            ok,
            message: message.into(),
        });
        self
    }

    pub fn note(mut self, message: impl Into<String>) -> Self {
        let message = message.into();
        if !message.trim().is_empty() {
            self.notes.push(message);
        }
        self
    }

    pub fn fallback(mut self, message: impl Into<String>) -> Self {
        self.fallback = true;
        self = self.note(message);
        self
    }

    pub fn check_text(
        mut self,
        field: &str,
        label: &str,
        primary: &str,
        secondary: &str,
        allow_contains: bool,
    ) -> Self {
        let p = primary.trim();
        let s = secondary.trim();
        let status = if p.is_empty() || s.is_empty() {
            "only_primary"
        } else if texts_match(p, s, allow_contains) {
            "match"
        } else {
            "mismatch"
        };
        self.checks.push(FieldCheck {
            field: field.to_string(),
            label: label.to_string(),
            primary: p.to_string(),
            secondary: s.to_string(),
            status: status.to_string(),
            detail: String::new(),
        });
        self
    }

    pub fn check_url(mut self, field: &str, label: &str, primary: &str, secondary: &str) -> Self {
        let p = primary.trim();
        let s = secondary.trim();
        let status = if p.is_empty() || s.is_empty() {
            "only_primary"
        } else if normalize_url(p) == normalize_url(s) {
            "match"
        } else {
            "mismatch"
        };
        self.checks.push(FieldCheck {
            field: field.to_string(),
            label: label.to_string(),
            primary: p.to_string(),
            secondary: s.to_string(),
            status: status.to_string(),
            detail: String::new(),
        });
        self
    }

    pub fn check_date(mut self, field: &str, label: &str, primary: &str, secondary: &str) -> Self {
        let p = primary.trim();
        let s = secondary.trim();
        let status = if p.is_empty() || s.is_empty() {
            "only_primary"
        } else if normalize_date(p) == normalize_date(s) {
            "match"
        } else {
            "mismatch"
        };
        self.checks.push(FieldCheck {
            field: field.to_string(),
            label: label.to_string(),
            primary: p.to_string(),
            secondary: s.to_string(),
            status: status.to_string(),
            detail: String::new(),
        });
        self
    }

    pub fn check_number(
        mut self,
        field: &str,
        label: &str,
        primary: Option<f64>,
        secondary: Option<f64>,
        rel_tolerance: f64,
        abs_tolerance: f64,
    ) -> Self {
        let detail = format!(
            "容差: 相对 {:.2}% / 绝对 {:.2}",
            rel_tolerance * 100.0,
            abs_tolerance
        );
        let (status, primary_text, secondary_text) = match (primary, secondary) {
            (Some(p), Some(s)) => {
                let ok = numbers_match(p, s, rel_tolerance, abs_tolerance);
                (
                    if ok { "match" } else { "mismatch" },
                    format_number(p),
                    format_number(s),
                )
            }
            (Some(p), None) => ("only_primary", format_number(p), String::new()),
            (None, Some(s)) => ("only_secondary", String::new(), format_number(s)),
            (None, None) => ("skip", String::new(), String::new()),
        };
        if status != "skip" {
            self.checks.push(FieldCheck {
                field: field.to_string(),
                label: label.to_string(),
                primary: primary_text,
                secondary: secondary_text,
                status: status.to_string(),
                detail,
            });
        }
        self
    }

    pub fn add_check(mut self, check: FieldCheck) -> Self {
        if check.status != "skip" {
            self.checks.push(check);
        }
        self
    }

    pub fn finish(self) -> DataVerification {
        let mismatches = self
            .checks
            .iter()
            .filter(|c| c.status == "mismatch")
            .count();
        let matches = self.checks.iter().filter(|c| c.status == "match").count();
        let (status, label) = if self.fallback {
            (
                "fallback",
                format!("原主源不可用 · 已降级至{}", self.primary_name),
            )
        } else if !self.primary_ok {
            ("unavailable", "暂无可用数据源".to_string())
        } else if !self.secondary_ok {
            if self.official_primary {
                (
                    "official_only",
                    format!("{} · 官方主源（校验源不可用）", self.primary_name),
                )
            } else {
                ("single_source", "单一来源 · 校验源不可用".to_string())
            }
        } else if mismatches > 0 {
            (
                "mismatch",
                format!("来源间存在差异（{mismatches} 项不一致）"),
            )
        } else if matches == 0 {
            if self.official_primary {
                (
                    "official_only",
                    format!("{} · 官方主源（无重叠校验项）", self.primary_name),
                )
            } else {
                ("single_source", "单一来源 · 无重叠校验项".to_string())
            }
        } else if self.official_primary {
            (
                "verified",
                format!("官方主源 · 交叉校验一致（{matches} 项）"),
            )
        } else {
            ("verified", format!("多源交叉校验一致（{matches} 项）"))
        };

        DataVerification {
            status: status.to_string(),
            label,
            primary_source: self.primary_name,
            secondary_source: if self.secondary_ok {
                self.secondary_name
            } else {
                String::new()
            },
            sources: self.sources,
            checks: self.checks,
            notes: self.notes,
        }
    }
}

pub fn normalize_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        let ch = if ('\u{FF01}'..='\u{FF5E}').contains(&ch) {
            char::from_u32(ch as u32 - 0xFEE0).unwrap_or(ch)
        } else if ch == '\u{3000}' {
            ' '
        } else {
            ch
        };
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
        }
    }
    out
}

pub fn normalize_url(value: &str) -> String {
    let trimmed = value.trim().to_ascii_lowercase();
    let trimmed = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(&trimmed);
    let trimmed = trimmed.strip_prefix("www.").unwrap_or(trimmed);
    trimmed.trim_end_matches('/').to_string()
}

pub fn normalize_date(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.len() >= 10
        && trimmed.as_bytes().get(4) == Some(&b'-')
        && trimmed.as_bytes().get(7) == Some(&b'-')
    {
        return trimmed[..10].to_string();
    }
    if trimmed.len() == 8 && trimmed.chars().all(|c| c.is_ascii_digit()) {
        return format!("{}-{}-{}", &trimmed[..4], &trimmed[4..6], &trimmed[6..8]);
    }
    trimmed.to_string()
}

pub fn texts_match(primary: &str, secondary: &str, allow_contains: bool) -> bool {
    let p = normalize_text(primary);
    let s = normalize_text(secondary);
    if p.is_empty() || s.is_empty() {
        return p == s;
    }
    if p == s {
        return true;
    }
    allow_contains
        && p.chars().count().min(s.chars().count()) >= 2
        && (p.contains(&s) || s.contains(&p))
}

pub fn numbers_match(primary: f64, secondary: f64, rel_tolerance: f64, abs_tolerance: f64) -> bool {
    if !primary.is_finite() || !secondary.is_finite() {
        return false;
    }
    let diff = (primary - secondary).abs();
    diff <= abs_tolerance.max(rel_tolerance * primary.abs().max(secondary.abs()))
}

fn format_number(value: f64) -> String {
    if value.fract().abs() < 1e-9 {
        format!("{value:.0}")
    } else {
        let text = format!("{value:.4}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_text_and_url() {
        assert_eq!(normalize_text("贵州茅台（ＫＷＥＩＣＨＯＷ）"), "贵州茅台kweichow");
        assert_eq!(normalize_url("https://www.moutaichina.com/"), "moutaichina.com");
        assert_eq!(normalize_url("http://moutaichina.com"), "moutaichina.com");
        assert_eq!(normalize_date("2026-09-30 00:00:00"), "2026-09-30");
        assert_eq!(normalize_date("20260930"), "2026-09-30");
    }

    #[test]
    fn compares_numbers_with_tolerance() {
        assert!(numbers_match(1.0, 1.004, 0.005, 0.02));
        assert!(!numbers_match(1.0, 1.02, 0.005, 0.02));
        assert!(numbers_match(13328365.25, 133283652508.95 / 10000.0, 0.005, 0.02));
    }

    #[test]
    fn builds_verified_and_mismatch_status() {
        let verified = VerificationBuilder::new("巨潮资讯", "东方财富", true)
            .primary(true, "ok")
            .secondary(true, "交叉校验", "ok")
            .check_text("name", "名称", "贵州茅台", "贵州茅台", false)
            .finish();
        assert_eq!(verified.status, "verified");
        assert!(verified.label.contains("官方主源"));

        let mismatch = VerificationBuilder::new("巨潮资讯", "东方财富", true)
            .primary(true, "ok")
            .secondary(true, "交叉校验", "ok")
            .check_number("eps", "EPS", Some(1.0), Some(2.0), 0.005, 0.02)
            .finish();
        assert_eq!(mismatch.status, "mismatch");
        assert_eq!(mismatch.mismatch_count(), 1);
    }

    #[test]
    fn builds_single_source_and_fallback_status() {
        let single = VerificationBuilder::new("东方财富", "新浪财经", false)
            .primary(true, "ok")
            .secondary(false, "交叉校验", "timeout")
            .finish();
        assert_eq!(single.status, "single_source");

        let fallback = VerificationBuilder::new("新浪财经", "原主源", false)
            .primary(true, "ok")
            .secondary(false, "原主源", "failed")
            .fallback("fallback")
            .finish();
        assert_eq!(fallback.status, "fallback");
        assert!(fallback.label.contains("新浪财经"));
    }
}
