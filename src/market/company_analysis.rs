use crate::model::{
    BusinessItem, BusinessSegment, CompanyAnalysis, CompanyDimension, CompanyFinding,
    CompanyOverview, CompanyStockOutlook, CompanyTechnicalView, FinancialIndicator, KlineBar,
    Quote,
};

const DISCLAIMER: &str = "以上为基于公开财务指标与历史行情数据的规则化分析，仅供研究参考，不构成任何投资建议。";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sector {
    General,
    Bank,
    Insurance,
    Securities,
}

impl Sector {
    fn from_kind(kind: &str) -> Self {
        match kind.trim() {
            "银行" => Self::Bank,
            "保险" => Self::Insurance,
            "证券" => Self::Securities,
            _ => Self::General,
        }
    }

    fn is_financial(self) -> bool {
        !matches!(self, Self::General)
    }
}

struct DimensionResult {
    score: f64,
    summary: String,
}

struct TrendResult {
    dimension: DimensionResult,
    improve_count: usize,
    worsen_count: usize,
    has_comparison: bool,
}

struct TechnicalResult {
    view: CompanyTechnicalView,
    bearish_note: Option<String>,
}

struct Findings {
    issues: Vec<CompanyFinding>,
    positives: Vec<CompanyFinding>,
}

impl Findings {
    fn new() -> Self {
        Self {
            issues: Vec::new(),
            positives: Vec::new(),
        }
    }

    fn issue(&mut self, key: &str, severity: &str, title: &str, detail: impl Into<String>) {
        self.issues.push(CompanyFinding {
            key: key.to_string(),
            severity: severity.to_string(),
            title: title.to_string(),
            detail: detail.into(),
        });
    }

    fn positive(&mut self, key: &str, title: &str, detail: impl Into<String>) {
        self.positives.push(CompanyFinding {
            key: key.to_string(),
            severity: "positive".to_string(),
            title: title.to_string(),
            detail: detail.into(),
        });
    }

    fn has_issue(&self, key: &str) -> bool {
        self.issues.iter().any(|item| item.key == key)
    }

    fn has_positive(&self, key: &str) -> bool {
        self.positives.iter().any(|item| item.key == key)
    }
}

fn finite(value: Option<f64>) -> Option<f64> {
    value.filter(|value| value.is_finite())
}

fn clamp(value: f64, low: f64, high: f64) -> f64 {
    value.clamp(low, high)
}

fn round_score(value: f64) -> u8 {
    value.round().clamp(0.0, 100.0) as u8
}

fn fmt_signed_pct(value: f64) -> String {
    if value > 0.0 {
        format!("{value:+.2}%")
    } else {
        format!("{value:.2}%")
    }
}

fn fmt_amount(value: f64) -> String {
    let abs = value.abs();
    if abs >= 1e8 {
        format!("{:.2}亿元", value / 1e8)
    } else if abs >= 1e4 {
        format!("{:.2}万元", value / 1e4)
    } else {
        format!("{value:.2}元")
    }
}

fn change_phrase(diff: f64) -> String {
    if diff > 0.5 {
        format!("加快 {:.2} 个百分点", diff)
    } else if diff < -0.5 {
        format!("放缓 {:.2} 个百分点", diff.abs())
    } else {
        "基本持平".to_string()
    }
}

fn annualize_factor(report_date: &str) -> f64 {
    report_date
        .get(5..7)
        .and_then(|month| month.parse::<u32>().ok())
        .filter(|month| (1..=12).contains(month))
        .map(|month| 12.0 / month as f64)
        .unwrap_or(1.0)
}

fn latest_indicator(indicators: &[FinancialIndicator]) -> Option<&FinancialIndicator> {
    indicators
        .iter()
        .filter(|item| !item.report_date.is_empty())
        .max_by(|a, b| a.report_date.cmp(&b.report_date))
}

fn same_period_previous<'a>(
    latest: &FinancialIndicator,
    indicators: &'a [FinancialIndicator],
) -> Option<&'a FinancialIndicator> {
    let year = latest.report_date.get(0..4)?.parse::<i32>().ok()?;
    let rest = latest.report_date.get(4..)?;
    let target = format!("{:04}{rest}", year.saturating_sub(1));
    indicators.iter().find(|item| item.report_date == target)
}

fn statement_report<'a>(
    overview: &'a CompanyOverview,
    kind: &str,
) -> Option<&'a crate::model::StatementReport> {
    overview.statements.iter().find(|report| report.kind == kind)
}

fn statement_value(overview: &CompanyOverview, kind: &str, key: &str) -> Option<f64> {
    statement_report(overview, kind)
        .and_then(|report| report.rows.iter().find(|row| row.key == key))
        .and_then(|row| finite(row.value))
}

fn statement_period(overview: &CompanyOverview) -> String {
    for kind in ["balance", "income", "cashflow"] {
        if let Some(report) = statement_report(overview, kind)
            && !report.report_date.is_empty()
        {
            return report.report_date.clone();
        }
    }
    String::new()
}

fn analyze_growth(
    latest: &FinancialIndicator,
    previous: Option<&FinancialIndicator>,
    findings: &mut Findings,
) -> DimensionResult {
    let mut score: f64 = 50.0;
    let revenue_yoy = finite(latest.revenue_yoy);
    let profit_yoy = finite(latest.net_profit_yoy);
    let deducted_yoy = finite(latest.deducted_net_profit_yoy);
    let net_profit = finite(latest.net_profit);
    let deducted = finite(latest.deducted_net_profit);
    let revenue_prev = previous.and_then(|item| finite(item.revenue_yoy));
    let profit_prev = previous.and_then(|item| finite(item.net_profit_yoy));
    let deducted_prev = previous.and_then(|item| finite(item.deducted_net_profit_yoy));

    if let Some(value) = revenue_yoy {
        score += match value {
            v if v >= 30.0 => 16.0,
            v if v >= 15.0 => 10.0,
            v if v >= 5.0 => 4.0,
            v if v >= 0.0 => 0.0,
            v if v >= -10.0 => -8.0,
            v if v >= -25.0 => -15.0,
            _ => -22.0,
        };
        if value <= -20.0 {
            findings.issue(
                "growth_revenue_decline",
                "risk",
                "营业收入大幅下滑",
                format!("最新报告期营业收入同比 {}，主营业务需求或经营环境承压。", fmt_signed_pct(value)),
            );
        } else if value <= -8.0 {
            findings.issue(
                "growth_revenue_decline",
                "watch",
                "营业收入下滑",
                format!("最新报告期营业收入同比 {}，需关注收入端压力。", fmt_signed_pct(value)),
            );
        } else if value >= 20.0 {
            findings.positive(
                "growth_revenue",
                "营业收入较快增长",
                format!("最新报告期营业收入同比 {}，收入端表现较好。", fmt_signed_pct(value)),
            );
        } else if value >= 8.0 {
            findings.positive(
                "growth_revenue",
                "营业收入稳步增长",
                format!("最新报告期营业收入同比 {}。", fmt_signed_pct(value)),
            );
        }
    }

    if let Some(value) = profit_yoy {
        score += match value {
            v if v >= 50.0 => 18.0,
            v if v >= 20.0 => 12.0,
            v if v >= 5.0 => 5.0,
            v if v >= 0.0 => 0.0,
            v if v >= -10.0 => -8.0,
            v if v >= -25.0 => -16.0,
            v if v >= -50.0 => -24.0,
            _ => -30.0,
        };
        if net_profit.is_some_and(|value| value < 0.0) {
            findings.issue(
                "growth_loss",
                "risk",
                "归母净利润亏损",
                format!(
                    "最新报告期归母净利润 {}（同比 {}），盈利能力承压。",
                    fmt_amount(net_profit.unwrap_or_default()),
                    fmt_signed_pct(value)
                ),
            );
        } else if value <= -30.0 {
            findings.issue(
                "growth_profit_decline",
                "risk",
                "归母净利润大幅下滑",
                format!("最新报告期归母净利润同比 {}，盈利下滑明显。", fmt_signed_pct(value)),
            );
        } else if value <= -10.0 {
            findings.issue(
                "growth_profit_decline",
                "watch",
                "归母净利润下滑",
                format!("最新报告期归母净利润同比 {}，需关注盈利端压力。", fmt_signed_pct(value)),
            );
        } else if value >= 20.0 {
            let title = if profit_prev.is_some_and(|prev| prev < 0.0) {
                "归母净利润恢复增长"
            } else {
                "归母净利润较快增长"
            };
            findings.positive(
                "growth_profit",
                title,
                format!("最新报告期归母净利润同比 {}。", fmt_signed_pct(value)),
            );
        } else if value >= 8.0 {
            findings.positive(
                "growth_profit",
                "归母净利润增长",
                format!("最新报告期归母净利润同比 {}。", fmt_signed_pct(value)),
            );
        }
    }

    if let Some(value) = deducted_yoy
        && let (Some(net), Some(ded)) = (net_profit, deducted)
    {
        if net > 0.0 && ded < 0.0 {
            findings.issue(
                "growth_deducted_loss",
                "watch",
                "扣非净利润亏损",
                format!(
                    "归母净利润为 {}，但扣非净利润为 {}，盈利依赖非经常性损益。",
                    fmt_amount(net),
                    fmt_amount(ded)
                ),
            );
        } else if net > 0.0 && ded > 0.0 {
            let ratio = ded / net * 100.0;
            if ratio < 60.0 {
                findings.issue(
                    "growth_deducted_ratio",
                    "watch",
                    "非经常性损益占比较高",
                    format!("扣非净利润占归母净利润 {:.2}%，利润质量需关注。", ratio),
                );
            }
        }
        let recovered = deducted_prev.is_some_and(|prev| prev < 0.0) && value >= 10.0 && net > 0.0;
        if recovered {
            findings.positive(
                "growth_deducted_recover",
                "扣非净利润恢复增长",
                format!(
                    "扣非净利润同比 {}（上年同期 {}）。",
                    fmt_signed_pct(value),
                    fmt_signed_pct(deducted_prev.unwrap_or_default())
                ),
            );
        } else if profit_yoy.is_some_and(|prev| prev < 0.0) && value >= 10.0 {
            findings.positive(
                "growth_deducted_core",
                "主营业务盈利改善",
                format!(
                    "归母净利润同比 {}，但扣非净利润同比 {}，主业盈利好于账面利润。",
                    fmt_signed_pct(profit_yoy.unwrap_or_default()),
                    fmt_signed_pct(value)
                ),
            );
        }
    }

    let mut comparisons = Vec::new();
    let mut slowing = Vec::new();
    if let (Some(cur), Some(prev)) = (revenue_yoy, revenue_prev) {
        let diff = cur - prev;
        score += if diff >= 10.0 {
            6.0
        } else if diff >= 3.0 {
            3.0
        } else if diff <= -10.0 {
            -6.0
        } else if diff <= -3.0 {
            -3.0
        } else {
            0.0
        };
        comparisons.push(format!(
            "营收增速较上年同期{}（上年同期 {}）",
            change_phrase(diff),
            fmt_signed_pct(prev)
        ));
        if cur > 0.0 && diff <= -15.0 {
            slowing.push(format!("营收增速较上年同期放缓 {:.2} 个百分点", diff.abs()));
        }
    }
    if let (Some(cur), Some(prev)) = (profit_yoy, profit_prev) {
        let diff = cur - prev;
        score += if diff >= 10.0 {
            6.0
        } else if diff >= 3.0 {
            3.0
        } else if diff <= -10.0 {
            -6.0
        } else if diff <= -3.0 {
            -3.0
        } else {
            0.0
        };
        comparisons.push(format!(
            "归母净利增速较上年同期{}（上年同期 {}）",
            change_phrase(diff),
            fmt_signed_pct(prev)
        ));
        if cur > 0.0 && diff <= -15.0 {
            slowing.push(format!("归母净利增速较上年同期放缓 {:.2} 个百分点", diff.abs()));
        }
    }
    if let (Some(cur), Some(prev)) = (deducted_yoy, deducted_prev) {
        let diff = cur - prev;
        score += if diff >= 10.0 {
            4.0
        } else if diff <= -10.0 {
            -4.0
        } else {
            0.0
        };
        comparisons.push(format!(
            "扣非增速较上年同期{}（上年同期 {}）",
            change_phrase(diff),
            fmt_signed_pct(prev)
        ));
    }
    if !slowing.is_empty() {
        findings.issue(
            "growth_slowing",
            "watch",
            "增长动能放缓",
            format!("{}，需关注后续增长持续性。", slowing.join("，")),
        );
    }

    let mut parts = Vec::new();
    if let Some(value) = revenue_yoy {
        parts.push(format!("营收同比 {}", fmt_signed_pct(value)));
    }
    if let Some(value) = profit_yoy {
        parts.push(format!("归母净利同比 {}", fmt_signed_pct(value)));
    }
    if let Some(value) = deducted_yoy {
        parts.push(format!("扣非同比 {}", fmt_signed_pct(value)));
    }
    let mut summary = if parts.is_empty() {
        "缺少营收与利润同比数据".to_string()
    } else {
        parts.join("，")
    };
    if !comparisons.is_empty() {
        summary.push('；');
        summary.push_str(&comparisons.join("；"));
    } else if previous.is_none() {
        summary.push_str("；缺少上年同期可比数据");
    }

    if net_profit.is_some_and(|value| value < 0.0) {
        score = score.min(30.0);
    }
    if revenue_yoy.is_some_and(|value| value < 0.0)
        && profit_yoy.is_some_and(|value| value < 0.0)
    {
        score = score.min(25.0);
    }
    DimensionResult {
        score: clamp(score, 0.0, 100.0),
        summary,
    }
}

fn analyze_profitability(
    latest: &FinancialIndicator,
    previous: Option<&FinancialIndicator>,
    sector: Sector,
    findings: &mut Findings,
) -> DimensionResult {
    let mut score: f64 = 50.0;
    let net_profit = finite(latest.net_profit);
    let ann_roe = finite(latest.roe).map(|value| value * annualize_factor(&latest.report_date));
    let prev_ann_roe = previous.and_then(|item| {
        finite(item.roe).map(|value| value * annualize_factor(&item.report_date))
    });
    let gross = finite(latest.gross_margin);
    let prev_gross = previous.and_then(|item| finite(item.gross_margin));
    let net_margin = finite(latest.net_margin);
    let prev_net_margin = previous.and_then(|item| finite(item.net_margin));
    let net_loss = net_profit.is_some_and(|value| value < 0.0);

    if let Some(value) = ann_roe {
        score += match value {
            v if v >= 20.0 => 22.0,
            v if v >= 15.0 => 16.0,
            v if v >= 10.0 => 9.0,
            v if v >= 5.0 => 2.0,
            v if v >= 0.0 => -4.0,
            _ => -20.0,
        };
        let low_line = if sector.is_financial() { 6.0 } else { 5.0 };
        if value < 0.0 && !net_loss {
            findings.issue(
                "profit_roe_negative",
                "risk",
                "净资产收益率为负",
                format!("年化ROE约 {:.2}%，资本回报为负。", value),
            );
        } else if value >= 0.0 && value < low_line {
            findings.issue(
                "profit_roe_low",
                "watch",
                "净资产收益率偏低",
                format!("年化ROE约 {:.2}%（按报告期折算），资本回报能力偏弱。", value),
            );
        } else if value >= 15.0 && !net_loss {
            findings.positive(
                "profit_roe_strong",
                "资本回报能力较强",
                format!("年化ROE约 {:.2}%（按报告期折算）。", value),
            );
        }
    }

    let mut margin_improvements = Vec::new();
    let mut margin_declines = Vec::new();
    if sector == Sector::General
        && let Some(value) = gross
    {
        score += match value {
            v if v >= 50.0 => 8.0,
            v if v >= 30.0 => 4.0,
            v if v >= 15.0 => 0.0,
            v if v >= 5.0 => -5.0,
            v if v >= 0.0 => -8.0,
            _ => -12.0,
        };
        if value < 0.0 {
            findings.issue(
                "profit_gross_negative",
                "risk",
                "毛利率为负",
                format!("毛利率 {:.2}%，主营业务成本压力较大。", value),
            );
        } else if value < 10.0 {
            findings.issue(
                "profit_gross_low",
                "watch",
                "毛利率偏低",
                format!("毛利率 {:.2}%，产品盈利空间有限。", value),
            );
        } else if value >= 50.0 && !findings.has_positive("profit_roe_strong") && !net_loss {
            findings.positive(
                "profit_gross_high",
                "毛利率较高",
                format!("毛利率 {:.2}%，产品盈利能力较强。", value),
            );
        }
        if let Some(prev) = prev_gross {
            let diff = value - prev;
            if diff >= 5.0 {
                score += 4.0;
                margin_improvements.push(format!("毛利率提升 {:.2} 个百分点", diff));
            } else if diff <= -5.0 {
                score -= 6.0;
                margin_declines.push(format!("毛利率下降 {:.2} 个百分点", diff.abs()));
            }
        }
    }

    if let Some(value) = net_margin {
        score += match value {
            v if v >= 20.0 => 12.0,
            v if v >= 10.0 => 7.0,
            v if v >= 5.0 => 3.0,
            v if v >= 0.0 => -3.0,
            _ => -12.0,
        };
        if value < 0.0 && !net_loss {
            findings.issue(
                "profit_net_margin_negative",
                "watch",
                "销售净利率为负",
                format!("销售净利率 {:.2}%，盈利质量偏弱。", value),
            );
        }
        if let Some(prev) = prev_net_margin {
            let diff = value - prev;
            if diff >= 3.0 {
                score += 3.0;
                margin_improvements.push(format!("销售净利率提升 {:.2} 个百分点", diff));
            } else if diff <= -3.0 {
                score -= 5.0;
                margin_declines.push(format!("销售净利率下降 {:.2} 个百分点", diff.abs()));
            }
        }
    }

    if !margin_improvements.is_empty() && !net_loss {
        findings.positive(
            "profit_margin_improve",
            "盈利能力改善",
            format!("{}。", margin_improvements.join("，")),
        );
    }
    if !margin_declines.is_empty() {
        findings.issue(
            "profit_margin_decline",
            "watch",
            "盈利能力指标下滑",
            format!("{}。", margin_declines.join("，")),
        );
    }
    if let (Some(cur), Some(prev)) = (ann_roe, prev_ann_roe) {
        let diff = cur - prev;
        if diff >= 2.0 {
            score += 5.0;
        } else if diff <= -2.0 {
            score -= 5.0;
        }
    }

    let mut parts = Vec::new();
    if let Some(value) = ann_roe {
        parts.push(format!("年化ROE约 {:.2}%（按报告期折算）", value));
    }
    if sector == Sector::General
        && let Some(value) = gross
    {
        parts.push(format!("毛利率 {:.2}%", value));
    }
    if let Some(value) = net_margin {
        parts.push(format!("销售净利率 {:.2}%", value));
    }
    let mut summary = if parts.is_empty() {
        "缺少盈利能力指标".to_string()
    } else {
        parts.join("，")
    };
    if let (Some(cur), Some(prev)) = (ann_roe, prev_ann_roe) {
        let diff = cur - prev;
        if diff.abs() >= 0.5 {
            summary.push_str(&format!(
                "；年化ROE较上年同期{} {:.2} 个百分点",
                if diff > 0.0 { "上升" } else { "下降" },
                diff.abs()
            ));
        }
    }
    if net_loss {
        score = score.min(35.0);
    }
    if ann_roe.is_some_and(|value| value < 0.0) {
        score = score.min(30.0);
    }
    DimensionResult {
        score: clamp(score, 0.0, 100.0),
        summary,
    }
}

fn analyze_cash_quality(
    latest: &FinancialIndicator,
    overview: &CompanyOverview,
    sector: Sector,
    findings: &mut Findings,
) -> DimensionResult {
    let flow = statement_value(overview, "cashflow", "NETCASH_OPERATE");
    let statement_profit = statement_value(overview, "income", "PARENT_NETPROFIT");
    let net_profit = finite(latest.net_profit).or(statement_profit);
    let ocf_ps = finite(latest.operating_cashflow_per_share);
    let ocf_ps_yoy = finite(latest.operating_cashflow_ps_yoy);
    let mut score: f64 = 50.0;
    let mut parts = Vec::new();

    if sector.is_financial() {
        if let Some(value) = flow {
            parts.push(format!("经营活动现金流净额 {}", fmt_amount(value)));
            if value < 0.0 {
                score -= 5.0;
            } else {
                score += 3.0;
            }
        }
        if let Some(value) = ocf_ps {
            parts.push(format!("每股经营现金流 {:.2} 元", value));
            if value < 0.0 {
                score -= 5.0;
            } else {
                score += 5.0;
            }
        }
        if let Some(value) = ocf_ps_yoy {
            parts.push(format!("每股经营现金流同比 {}", fmt_signed_pct(value)));
            if value <= -30.0 {
                score -= 8.0;
                findings.issue(
                    "cash_ps_decline",
                    "watch",
                    "每股经营现金流下滑",
                    format!(
                        "每股经营现金流同比 {}，金融企业现金流波动较大，需结合业务结构判断。",
                        fmt_signed_pct(value)
                    ),
                );
            } else if value >= 30.0 {
                score += 8.0;
                if ocf_ps.is_none_or(|item| item >= 0.0) {
                    findings.positive(
                        "cash_improve",
                        "经营现金流改善",
                        format!("每股经营现金流同比 {}。", fmt_signed_pct(value)),
                    );
                }
            }
        }
        let summary = if parts.is_empty() {
            "金融企业现金流口径特殊，且缺少可用现金流指标，不套用普通企业转化率阈值".to_string()
        } else {
            format!(
                "金融企业现金流口径特殊，不套用普通企业现金流/净利润转化率阈值；{}",
                parts.join("，")
            )
        };
        return DimensionResult {
            score: clamp(score, 0.0, 100.0),
            summary,
        };
    }

    if let Some(value) = flow {
        parts.push(format!("经营活动现金流净额 {}", fmt_amount(value)));
        if value < 0.0 {
            score -= 25.0;
            let severity = if net_profit.is_some_and(|profit| profit >= 0.0) {
                "risk"
            } else {
                "watch"
            };
            let detail = match net_profit {
                Some(profit) if profit >= 0.0 => format!(
                    "经营活动现金流净额 {}，而归母净利润 {}，利润现金含量不足。",
                    fmt_amount(value),
                    fmt_amount(profit)
                ),
                _ => format!("经营活动现金流净额 {}，现金流出压力较大。", fmt_amount(value)),
            };
            findings.issue("cash_ocf_negative", severity, "经营现金流为负", detail);
        } else if let Some(profit) = net_profit {
            if profit > 0.0 {
                let ratio = value / profit * 100.0;
                parts.push(format!("经营现金流/归母净利润 {:.2}%", ratio));
                if ratio >= 100.0 {
                    score += 20.0;
                    findings.positive(
                        "cash_cover",
                        "经营现金流覆盖利润",
                        format!("经营现金流/归母净利润 {:.2}%，利润现金含量较好。", ratio),
                    );
                } else if ratio >= 70.0 {
                    score += 10.0;
                    findings.positive(
                        "cash_cover",
                        "现金流与利润基本匹配",
                        format!("经营现金流/归母净利润 {:.2}%。", ratio),
                    );
                } else if ratio < 50.0 {
                    score -= 12.0;
                    findings.issue(
                        "cash_conversion_weak",
                        "watch",
                        "经营现金流转化偏弱",
                        format!("经营现金流/归母净利润 {:.2}%，利润现金含量偏低。", ratio),
                    );
                }
            } else {
                score += 8.0;
                parts.push(format!(
                    "归母净利润为负但经营现金流为正（{}）",
                    fmt_amount(value)
                ));
            }
        }
    } else if let Some(value) = ocf_ps {
        parts.push(format!("每股经营现金流 {:.2} 元", value));
        if value < 0.0 {
            score -= 15.0;
            findings.issue(
                "cash_ocf_negative",
                "watch",
                "每股经营现金流为负",
                format!("每股经营现金流 {:.2} 元，现金回收承压。", value),
            );
        } else {
            score += 4.0;
        }
    } else {
        parts.push("缺少经营现金流数据".to_string());
    }

    if let Some(value) = ocf_ps_yoy {
        parts.push(format!("每股经营现金流同比 {}", fmt_signed_pct(value)));
        if value <= -30.0 {
            score -= 8.0;
            if !findings.has_issue("cash_ocf_negative") {
                findings.issue(
                    "cash_ps_decline",
                    "watch",
                    "每股经营现金流下滑",
                    format!(
                        "每股经营现金流同比 {}，需关注回款与营运资金变化。",
                        fmt_signed_pct(value)
                    ),
                );
            }
        } else if value >= 30.0 {
            score += 6.0;
            if !findings.has_issue("cash_ocf_negative") && ocf_ps.is_none_or(|item| item >= 0.0) {
                findings.positive(
                    "cash_improve",
                    "经营现金流改善",
                    format!("每股经营现金流同比 {}。", fmt_signed_pct(value)),
                );
            }
        }
    }

    DimensionResult {
        score: clamp(score, 0.0, 100.0),
        summary: parts.join("，"),
    }
}

fn analyze_balance(
    latest: &FinancialIndicator,
    previous: Option<&FinancialIndicator>,
    sector: Sector,
    overview: &CompanyOverview,
    findings: &mut Findings,
) -> DimensionResult {
    let mut score: f64 = if sector.is_financial() { 55.0 } else { 50.0 };
    let equity = statement_value(overview, "balance", "TOTAL_EQUITY")
        .or_else(|| statement_value(overview, "balance", "TOTAL_PARENT_EQUITY"));
    if let Some(value) = equity
        && value < 0.0
    {
        score -= 40.0;
        findings.issue(
            "balance_negative_equity",
            "risk",
            "净资产为负",
            format!("所有者权益为 {}，存在资不抵债风险。", fmt_amount(value)),
        );
    }

    if sector.is_financial() {
        if let Some(value) = finite(latest.net_profit_yoy) {
            if value >= 15.0 {
                score += 8.0;
            } else if value >= 5.0 {
                score += 4.0;
            } else if value <= -20.0 {
                score -= 10.0;
            } else if value <= -10.0 {
                score -= 6.0;
            }
        }
        if finite(latest.net_profit).is_some_and(|value| value < 0.0) {
            score -= 10.0;
        }
        let kind = if overview.company_kind.trim().is_empty() {
            "金融"
        } else {
            overview.company_kind.trim()
        };
        let profit_text = finite(latest.net_profit_yoy)
            .map(|value| format!("；归母净利润同比 {}", fmt_signed_pct(value)))
            .unwrap_or_default();
        return DimensionResult {
            score: clamp(score, 0.0, 100.0),
            summary: format!(
                "金融企业（{}）不套用普通企业资产负债率与流动比率阈值，按盈利与资本回报稳定性辅助判断{}",
                kind, profit_text
            ),
        };
    }

    let assets = statement_value(overview, "balance", "TOTAL_ASSETS");
    let liabilities = statement_value(overview, "balance", "TOTAL_LIABILITIES");
    let computed_debt = match (assets, liabilities) {
        (Some(assets), Some(liabilities)) if assets > 0.0 => {
            Some(liabilities / assets * 100.0)
        }
        _ => None,
    };
    let debt = finite(latest.debt_ratio).or(computed_debt);
    let prev_debt = previous.and_then(|item| finite(item.debt_ratio));
    let mut parts = Vec::new();
    if let Some(value) = debt {
        score += match value {
            v if v >= 85.0 => -32.0,
            v if v >= 80.0 => -28.0,
            v if v >= 65.0 => -18.0,
            v if v >= 50.0 => -5.0,
            v if v <= 25.0 => 12.0,
            v if v <= 40.0 => 6.0,
            _ => 0.0,
        };
        let trend_note = prev_debt
            .map(|prev| {
                let diff = value - prev;
                if diff >= 8.0 {
                    score -= 6.0;
                    findings.issue(
                        "balance_debt_up",
                        "watch",
                        "资产负债率上升",
                        format!(
                            "资产负债率 {:.2}%，较上年同期上升 {:.2} 个百分点。",
                            value, diff
                        ),
                    );
                    format!("（较上年同期上升 {:.2} 个百分点）", diff)
                } else if diff <= -5.0 {
                    score += 4.0;
                    findings.positive(
                        "balance_debt_down",
                        "资产负债率下降",
                        format!(
                            "资产负债率 {:.2}%，较上年同期下降 {:.2} 个百分点。",
                            value,
                            diff.abs()
                        ),
                    );
                    format!("（较上年同期下降 {:.2} 个百分点）", diff.abs())
                } else {
                    String::new()
                }
            })
            .unwrap_or_default();
        parts.push(format!("资产负债率 {:.2}%{}", value, trend_note));
        if value >= 80.0 {
            findings.issue(
                "balance_debt_high",
                "risk",
                "资产负债率偏高",
                format!("资产负债率 {:.2}%，偿债压力较大。", value),
            );
        } else if value >= 65.0 {
            findings.issue(
                "balance_debt_high",
                "watch",
                "资产负债率偏高",
                format!("资产负债率 {:.2}%，需关注偿债压力。", value),
            );
        } else if value <= 40.0 {
            findings.positive(
                "balance_debt_low",
                "资产负债率较低",
                format!("资产负债率 {:.2}%，财务杠杆相对稳健。", value),
            );
        }
    } else {
        parts.push("缺少资产负债率数据".to_string());
    }

    let current = finite(latest.current_ratio);
    if let Some(value) = current {
        if value < 1.0 {
            score -= 12.0;
            findings.issue(
                "balance_current_low",
                "watch",
                "流动比率低于1",
                format!("流动比率 {:.2}，短期偿债能力偏弱。", value),
            );
        } else if value >= 2.0 {
            score += 6.0;
        } else if value >= 1.5 {
            score += 3.0;
        }
        parts.push(format!("流动比率 {:.2}", value));
    }

    let quick = finite(latest.quick_ratio);
    if let Some(value) = quick {
        if value < 0.5 {
            score -= 5.0;
            if current.is_none_or(|current| current >= 1.0) {
                findings.issue(
                    "balance_quick_low",
                    "watch",
                    "速动比率偏低",
                    format!("速动比率 {:.2}，短期变现能力需关注。", value),
                );
            }
        } else if value >= 1.0 {
            score += 3.0;
        }
        parts.push(format!("速动比率 {:.2}", value));
    }

    if let Some(goodwill) = statement_value(overview, "balance", "GOODWILL")
        && let Some(assets) = assets
        && assets > 0.0
        && goodwill > 0.0
    {
        let ratio = goodwill / assets * 100.0;
        parts.push(format!("商誉/总资产 {:.2}%", ratio));
        if ratio >= 30.0 {
            score -= 18.0;
            findings.issue(
                "balance_goodwill_high",
                "risk",
                "商誉占比较高",
                format!("商誉/总资产 {:.2}%，需关注商誉减值风险。", ratio),
            );
        } else if ratio >= 10.0 {
            score -= 8.0;
            findings.issue(
                "balance_goodwill_watch",
                "watch",
                "商誉规模较大",
                format!("商誉/总资产 {:.2}%，需关注减值风险。", ratio),
            );
        }
    }

    DimensionResult {
        score: clamp(score, 0.0, 100.0),
        summary: parts.join("，"),
    }
}

struct TrendTracker {
    score: f64,
    comparisons: usize,
    improve_count: usize,
    worsen_count: usize,
    improvements: Vec<String>,
    worsening: Vec<String>,
}

impl TrendTracker {
    fn new() -> Self {
        Self {
            score: 50.0,
            comparisons: 0,
            improve_count: 0,
            worsen_count: 0,
            improvements: Vec::new(),
            worsening: Vec::new(),
        }
    }

    fn compare(
        &mut self,
        label: &str,
        current: Option<f64>,
        previous: Option<f64>,
        higher_is_better: bool,
        threshold: f64,
        weight: f64,
    ) {
        let (Some(current), Some(previous)) = (current, previous) else {
            return;
        };
        self.comparisons += 1;
        let diff = current - previous;
        let effective = if higher_is_better { diff } else { -diff };
        if effective >= threshold {
            self.score += weight;
            self.improve_count += 1;
            self.improvements.push(if higher_is_better {
                format!("{}较上年同期提升 {:.2} 个百分点", label, diff.abs())
            } else {
                format!("{}较上年同期下降 {:.2} 个百分点", label, diff.abs())
            });
        } else if effective <= -threshold {
            self.score -= weight;
            self.worsen_count += 1;
            self.worsening.push(if higher_is_better {
                format!("{}较上年同期下降 {:.2} 个百分点", label, diff.abs())
            } else {
                format!("{}较上年同期上升 {:.2} 个百分点", label, diff.abs())
            });
        }
    }
}

fn analyze_trend(
    latest: &FinancialIndicator,
    previous: Option<&FinancialIndicator>,
    sector: Sector,
) -> TrendResult {
    let Some(previous) = previous else {
        return TrendResult {
            dimension: DimensionResult {
                score: 50.0,
                summary: "缺少上年同期可比报告期数据，暂无法判断经营趋势变化。".to_string(),
            },
            improve_count: 0,
            worsen_count: 0,
            has_comparison: false,
        };
    };
    let mut tracker = TrendTracker::new();
    tracker.compare(
        "营收增速",
        finite(latest.revenue_yoy),
        finite(previous.revenue_yoy),
        true,
        5.0,
        7.0,
    );
    tracker.compare(
        "归母净利增速",
        finite(latest.net_profit_yoy),
        finite(previous.net_profit_yoy),
        true,
        10.0,
        10.0,
    );
    tracker.compare(
        "扣非净利增速",
        finite(latest.deducted_net_profit_yoy),
        finite(previous.deducted_net_profit_yoy),
        true,
        10.0,
        8.0,
    );
    let latest_roe =
        finite(latest.roe).map(|value| value * annualize_factor(&latest.report_date));
    let previous_roe =
        finite(previous.roe).map(|value| value * annualize_factor(&previous.report_date));
    tracker.compare("年化ROE", latest_roe, previous_roe, true, 1.5, 6.0);
    tracker.compare(
        "销售净利率",
        finite(latest.net_margin),
        finite(previous.net_margin),
        true,
        1.5,
        5.0,
    );
    if sector == Sector::General {
        tracker.compare(
            "毛利率",
            finite(latest.gross_margin),
            finite(previous.gross_margin),
            true,
            2.0,
            4.0,
        );
        tracker.compare(
            "资产负债率",
            finite(latest.debt_ratio),
            finite(previous.debt_ratio),
            false,
            5.0,
            5.0,
        );
    }
    let has_comparison = tracker.comparisons > 0;
    let score = clamp(tracker.score, 0.0, 100.0);
    let summary = if !has_comparison {
        "上年同期可比指标数据不足，暂无法判断经营趋势变化。".to_string()
    } else if tracker.improve_count + tracker.worsen_count == 0 {
        "主要指标较上年同期变动幅度较小，经营趋势总体平稳。".to_string()
    } else {
        let mut sections = Vec::new();
        if !tracker.improvements.is_empty() {
            sections.push(format!("改善：{}", tracker.improvements.join("、")));
        }
        if !tracker.worsening.is_empty() {
            sections.push(format!("走弱：{}", tracker.worsening.join("、")));
        }
        format!(
            "{}；改善 {} 项、走弱 {} 项。",
            sections.join("；"),
            tracker.improve_count,
            tracker.worsen_count
        )
    };
    TrendResult {
        dimension: DimensionResult { score, summary },
        improve_count: tracker.improve_count,
        worsen_count: tracker.worsen_count,
        has_comparison,
    }
}

fn classify_trend(trend: &TrendResult, latest: &FinancialIndicator) -> (&'static str, &'static str) {
    if !trend.has_comparison {
        return ("无法判断", "neutral");
    }
    let net_loss = finite(latest.net_profit).is_some_and(|value| value < 0.0);
    let profit_yoy = finite(latest.net_profit_yoy);
    if net_loss {
        return if profit_yoy.is_some_and(|value| value > 0.0)
            && trend.dimension.score >= 45.0
        {
            ("边际改善", "flat")
        } else {
            ("承压", "down")
        };
    }
    if trend.dimension.score >= 62.0 && trend.improve_count > trend.worsen_count {
        ("向好", "up")
    } else if trend.dimension.score <= 38.0
        || trend.worsen_count >= trend.improve_count + 2
    {
        ("承压", "down")
    } else {
        ("平稳", "flat")
    }
}

fn top_business_item(segment: &BusinessSegment) -> Option<(&BusinessItem, f64)> {
    if let Some((item, ratio)) = segment
        .items
        .iter()
        .filter_map(|item| finite(item.ratio).map(|ratio| (item, ratio)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
    {
        return Some((item, ratio));
    }
    let total: f64 = segment
        .items
        .iter()
        .filter_map(|item| finite(item.income))
        .filter(|income| *income > 0.0)
        .sum();
    if total <= 0.0 {
        return None;
    }
    segment
        .items
        .iter()
        .filter_map(|item| {
            finite(item.income)
                .filter(|income| *income > 0.0)
                .map(|income| (item, income / total * 100.0))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

fn analyze_business_concentration(
    overview: &CompanyOverview,
    findings: &mut Findings,
) -> f64 {
    let preferred = overview
        .business_segments
        .iter()
        .filter(|segment| matches!(segment.kind.as_str(), "1" | "2") && !segment.items.is_empty())
        .max_by(|a, b| {
            a.report_date.cmp(&b.report_date).then_with(|| {
                let a_rank = if a.kind == "2" { 1u8 } else { 0u8 };
                let b_rank = if b.kind == "2" { 1u8 } else { 0u8 };
                a_rank.cmp(&b_rank)
            })
        });
    let Some(segment) = preferred.or_else(|| {
        overview
            .business_segments
            .iter()
            .filter(|segment| !segment.items.is_empty())
            .max_by(|a, b| a.report_date.cmp(&b.report_date))
    }) else {
        return 0.0;
    };
    let Some((top_item, top_ratio)) = top_business_item(segment) else {
        return 0.0;
    };
    let ratio = clamp(top_ratio, 0.0, 100.0);
    let scope = match segment.kind.as_str() {
        "1" => "按行业",
        "2" => "按产品",
        "3" => "按地区",
        _ => "主营业务",
    };
    let mut delta = 0.0;
    if ratio >= 80.0 {
        delta -= 5.0;
        let title = match segment.kind.as_str() {
            "1" => "行业集中度较高",
            "2" => "产品集中度较高",
            "3" => "区域集中度较高",
            _ => "主营业务集中度较高",
        };
        findings.issue(
            "business_concentration",
            "watch",
            title,
            format!(
                "{}口径下第一大项「{}」收入占比 {:.2}%，对单一业务/领域依赖较高，需关注需求或价格波动。",
                scope, top_item.name, ratio
            ),
        );
    } else if ratio <= 40.0 && segment.items.len() >= 3 {
        delta += 3.0;
        findings.positive(
            "business_diversified",
            "收入结构较为分散",
            format!(
                "{}口径下第一大项「{}」收入占比 {:.2}%，收入来源相对多元。",
                scope, top_item.name, ratio
            ),
        );
    }
    if let Some(gross_margin) = finite(top_item.gross_margin)
        && gross_margin < 0.0
    {
        delta -= 3.0;
        findings.issue(
            "business_top_loss",
            "watch",
            "核心业务盈利承压",
            format!(
                "{}口径下第一大项「{}」毛利率 {:.2}%（为负），需关注核心业务盈利能力。",
                scope, top_item.name, gross_margin
            ),
        );
    } else if let Some(profit) = finite(top_item.profit)
        && profit < 0.0
        && ratio >= 50.0
    {
        delta -= 2.0;
        findings.issue(
            "business_top_loss",
            "watch",
            "核心业务盈利承压",
            format!(
                "{}口径下第一大项「{}」利润为 {}，需关注核心业务盈利能力。",
                scope,
                top_item.name,
                fmt_amount(profit)
            ),
        );
    }
    delta
}

fn change_over(closes: &[f64], days: usize) -> Option<f64> {
    if closes.len() <= days {
        return None;
    }
    let current = *closes.last()?;
    let base = closes[closes.len() - 1 - days];
    if base > 0.0 && current.is_finite() && base.is_finite() {
        Some((current / base - 1.0) * 100.0)
    } else {
        None
    }
}

fn analyze_technical(bars: &[KlineBar], quote: Option<&Quote>) -> TechnicalResult {
    let mut ordered: Vec<(i64, f64)> = bars
        .iter()
        .filter(|bar| bar.close.is_finite() && bar.close > 0.0)
        .map(|bar| (bar.time_ms, bar.close))
        .collect();
    ordered.sort_by_key(|item| item.0);
    let mut closes: Vec<f64> = Vec::with_capacity(ordered.len());
    let mut last_time: Option<i64> = None;
    for (time, close) in ordered {
        if last_time == Some(time) {
            if let Some(last) = closes.last_mut() {
                *last = close;
            }
        } else {
            closes.push(close);
            last_time = Some(time);
        }
    }
    let quote_price = quote
        .and_then(|item| finite(item.price))
        .filter(|price| *price > 0.0);
    let close = quote_price.or_else(|| closes.last().copied());
    let ma20 = (closes.len() >= 20)
        .then(|| closes[closes.len() - 20..].iter().sum::<f64>() / 20.0);
    let ma60 = (closes.len() >= 60)
        .then(|| closes[closes.len() - 60..].iter().sum::<f64>() / 60.0);
    let change_20d = change_over(&closes, 20);
    let change_60d = change_over(&closes, 60);
    let mut valuation_parts = Vec::new();
    if let Some(quote) = quote {
        if let Some(value) = finite(quote.pe_ttm).filter(|value| *value > 0.0) {
            valuation_parts.push(format!("PE(TTM) {:.2}倍", value));
        }
        if let Some(value) = finite(quote.pb).filter(|value| *value > 0.0) {
            valuation_parts.push(format!("PB {:.2}倍", value));
        }
        if let (Some(low), Some(high), Some(price)) =
            (finite(quote.week52_low), finite(quote.week52_high), close)
            && high > low
            && price > 0.0
        {
            let position = ((price - low) / (high - low) * 100.0).clamp(0.0, 100.0);
            valuation_parts.push(format!("52周区间位置 {:.1}%", position));
        }
    }
    let valuation_note = (!valuation_parts.is_empty()).then(|| valuation_parts.join("，"));
    let available = closes.len() >= 20 && close.is_some() && ma20.is_some();
    if !available {
        let summary = match valuation_note {
            Some(note) => format!("日K样本不足20个交易日，未纳入技术面评分；{}", note),
            None => "缺少足够的日K行情与估值数据，未纳入技术面评分".to_string(),
        };
        return TechnicalResult {
            view: CompanyTechnicalView {
                available: false,
                score: 50,
                summary,
                close,
                ma20,
                ma60,
                change_20d,
                change_60d,
            },
            bearish_note: None,
        };
    }
    let price = close.unwrap_or(0.0);
    let ma20_value = ma20.unwrap_or(0.0);
    let mut score: f64 = 50.0;
    score += if price >= ma20_value { 10.0 } else { -10.0 };
    if let Some(ma60_value) = ma60 {
        score += if price >= ma60_value { 8.0 } else { -8.0 };
        score += if ma20_value >= ma60_value { 8.0 } else { -8.0 };
    }
    if let Some(value) = change_20d {
        score += (value * 0.8).clamp(-12.0, 12.0);
    }
    if let Some(value) = change_60d {
        score += (value * 0.4).clamp(-10.0, 10.0);
    }
    let mut summary_parts = vec![format!(
        "收盘价 {:.2} 元，位于20日均线（{:.2}）{}",
        price,
        ma20_value,
        if price >= ma20_value { "上方" } else { "下方" }
    )];
    if let Some(ma60_value) = ma60 {
        summary_parts.push(format!(
            "20日均线{}60日均线（{:.2}）",
            if ma20_value >= ma60_value { "高于" } else { "低于" },
            ma60_value
        ));
    }
    if let Some(value) = change_20d {
        summary_parts.push(format!("近20日 {}", fmt_signed_pct(value)));
    }
    if let Some(value) = change_60d {
        summary_parts.push(format!("近60日 {}", fmt_signed_pct(value)));
    }
    if let Some(note) = &valuation_note {
        summary_parts.push(note.clone());
    }
    let mut bearish_parts = Vec::new();
    if price < ma20_value {
        bearish_parts.push("收盘价低于20日均线".to_string());
    }
    if let Some(ma60_value) = ma60
        && ma20_value < ma60_value
    {
        bearish_parts.push("20日均线低于60日均线".to_string());
    }
    if change_20d.is_some_and(|value| value <= -8.0) {
        bearish_parts.push(format!(
            "近20日下跌 {:.2}%",
            change_20d.unwrap_or(0.0).abs()
        ));
    }
    let bearish_note = (!bearish_parts.is_empty())
        .then(|| format!("技术面偏弱：{}。", bearish_parts.join("、")));
    TechnicalResult {
        view: CompanyTechnicalView {
            available: true,
            score: round_score(score),
            summary: summary_parts.join("；"),
            close,
            ma20,
            ma60,
            change_20d,
            change_60d,
        },
        bearish_note,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_stock_outlook(
    latest: &FinancialIndicator,
    overall_score: u8,
    health: &str,
    trend_label: &str,
    trend_level: &str,
    dimensions: &[CompanyDimension],
    findings: &Findings,
    technical: &TechnicalResult,
    quote: Option<&Quote>,
) -> CompanyStockOutlook {
    let tech = &technical.view;
    let mut stock_score = if tech.available {
        overall_score as f64 * 0.68 + tech.score as f64 * 0.32
    } else {
        overall_score as f64
    };
    let net_profit = finite(latest.net_profit);
    let profit_yoy = finite(latest.net_profit_yoy);
    let revenue_yoy = finite(latest.revenue_yoy);
    let net_loss = net_profit.is_some_and(|value| value < 0.0);
    if net_loss {
        stock_score = stock_score.min(50.0);
    }
    if net_loss && profit_yoy.is_some_and(|value| value < 0.0) {
        stock_score = stock_score.min(42.0);
    }
    if revenue_yoy.is_some_and(|value| value < 0.0)
        && profit_yoy.is_some_and(|value| value <= -15.0)
    {
        stock_score = stock_score.min(42.0);
    }
    let risk_count = findings
        .issues
        .iter()
        .filter(|item| item.severity == "risk")
        .count();
    if risk_count >= 2 {
        stock_score = stock_score.min(48.0);
    } else if risk_count == 1 {
        stock_score = stock_score.min(58.0);
    }
    if trend_level == "down" {
        stock_score = stock_score.min(60.0);
    }
    let stock_score = round_score(stock_score);
    let (direction, level) = match stock_score {
        78..=100 => ("偏强", "strong"),
        64..=77 => ("震荡偏强", "positive"),
        44..=63 => ("震荡", "neutral"),
        32..=43 => ("震荡偏弱", "negative"),
        _ => ("偏弱", "weak"),
    };

    let mut reasons = Vec::new();
    let dimension_text = dimensions
        .iter()
        .map(|item| format!("{} {}分", item.label, item.score))
        .collect::<Vec<_>>()
        .join("、");
    reasons.push(format!(
        "基本面评分 {}/100：经营状态「{}」，发展趋势「{}」；维度评分：{}。",
        overall_score, health, trend_label, dimension_text
    ));
    let mut metrics = Vec::new();
    if let Some(value) = revenue_yoy {
        metrics.push(format!("营收同比 {}", fmt_signed_pct(value)));
    }
    if let Some(value) = profit_yoy {
        metrics.push(format!("归母净利同比 {}", fmt_signed_pct(value)));
    }
    if let Some(value) = finite(latest.deducted_net_profit_yoy) {
        metrics.push(format!("扣非同比 {}", fmt_signed_pct(value)));
    }
    if let Some(value) = finite(latest.roe) {
        metrics.push(format!("ROE {:.2}%（累计，未年化）", value));
    }
    if !metrics.is_empty() {
        let date = if latest.report_date.is_empty() {
            latest.report_name.as_str()
        } else {
            latest.report_date.as_str()
        };
        reasons.push(format!("最新报告期（{}）{}。", date, metrics.join("，")));
    }
    if !findings.positives.is_empty() {
        let titles = findings
            .positives
            .iter()
            .take(3)
            .map(|item| item.title.as_str())
            .collect::<Vec<_>>()
            .join("、");
        reasons.push(format!("主要支撑：{}。", titles));
    }
    if tech.available {
        reasons.push(format!("技术面：{}。", tech.summary));
    } else {
        reasons.push(format!("行情与估值：{}。", tech.summary));
    }

    let mut risks: Vec<String> = findings
        .issues
        .iter()
        .take(4)
        .map(|item| {
            let tag = if item.severity == "risk" {
                "风险"
            } else {
                "关注"
            };
            format!("[{}] {}：{}", tag, item.title, item.detail)
        })
        .collect();
    if findings.issues.len() > 4 {
        risks.push(format!(
            "另有 {} 项经营关注点，详见经营问题列表。",
            findings.issues.len() - 4
        ));
    }
    if let Some(note) = &technical.bearish_note {
        risks.push(note.clone());
    }
    if let Some(quote) = quote
        && let Some(pe) = finite(quote.pe_ttm).filter(|value| *value > 0.0)
    {
        if pe > 100.0 {
            risks.push(format!(
                "PE(TTM) {:.2}倍，估值处于较高水平，若业绩不及预期可能面临估值回落压力。",
                pe
            ));
        } else if pe > 50.0 && profit_yoy.is_some_and(|value| value < 10.0) {
            risks.push(format!(
                "PE(TTM) {:.2}倍而盈利增速有限，估值消化依赖未来业绩改善。",
                pe
            ));
        }
    }
    if risks.is_empty() {
        risks.push(
            "暂未识别到突出的基本面或技术面风险，仍需关注行业景气、政策变化与市场波动。"
                .to_string(),
        );
    }

    let summary = if tech.available {
        format!(
            "综合基本面评分 {}/100（{}、趋势「{}」）与技术面评分 {}/100，规则模型对未来1-3个月走势判断为「{}」，综合评分 {}/100。该判断仅基于已披露财务与历史价格，需结合行业和市场环境动态观察。",
            overall_score, health, trend_label, tech.score, direction, stock_score
        )
    } else {
        format!(
            "基本面评分 {}/100（{}、趋势「{}」）；由于日K样本不足，未纳入技术面评分。规则模型对未来1-3个月走势判断为「{}」，综合评分 {}/100，置信度低于技术面完整时，需结合行业和市场环境动态观察。",
            overall_score, health, trend_label, direction, stock_score
        )
    };

    CompanyStockOutlook {
        direction: direction.to_string(),
        level: level.to_string(),
        score: stock_score,
        horizon: "未来1-3个月".to_string(),
        summary,
        reasons,
        risks,
        technical: Some(tech.clone()),
        disclaimer: DISCLAIMER.to_string(),
    }
}

fn make_dimension(key: &str, label: &str, score: u8, summary: &str) -> CompanyDimension {
    CompanyDimension {
        key: key.to_string(),
        label: label.to_string(),
        score,
        level: match score {
            75..=100 => "较强",
            60..=74 => "稳健",
            45..=59 => "一般",
            30..=44 => "偏弱",
            _ => "较弱",
        }
        .to_string(),
        summary: summary.to_string(),
    }
}

fn empty_analysis(overview: &CompanyOverview) -> CompanyAnalysis {
    let name = if overview.profile.name.trim().is_empty() {
        overview.symbol.as_str()
    } else {
        overview.profile.name.trim()
    };
    let stock_view = CompanyStockOutlook {
        direction: "暂无判断".to_string(),
        level: "neutral".to_string(),
        score: 50,
        horizon: "未来1-3个月".to_string(),
        summary: "缺少可用财务指标与行情数据，暂无法形成有效判断。".to_string(),
        reasons: Vec::new(),
        risks: vec!["公司财务数据不足，暂无法评估经营问题与走势，请稍后重试。".to_string()],
        technical: None,
        disclaimer: DISCLAIMER.to_string(),
    };
    CompanyAnalysis {
        as_of: String::new(),
        score: 50,
        health: "数据不足".to_string(),
        health_level: "neutral".to_string(),
        trend: "无法判断".to_string(),
        trend_level: "neutral".to_string(),
        summary: format!("未获取到 {} 的可用财务指标数据，暂无法生成公司现状分析。", name),
        dimensions: Vec::new(),
        issues: Vec::new(),
        positives: Vec::new(),
        notes: vec!["请检查数据源是否可用，或稍后刷新重试。".to_string()],
        stock_view,
    }
}

pub(crate) fn build_company_analysis(
    overview: &CompanyOverview,
    quote: Option<&Quote>,
    bars: &[KlineBar],
) -> CompanyAnalysis {
    let sector = Sector::from_kind(&overview.company_kind);
    let Some(latest) = latest_indicator(&overview.indicators) else {
        return empty_analysis(overview);
    };
    let previous = same_period_previous(latest, &overview.indicators);
    let mut findings = Findings::new();
    let growth = analyze_growth(latest, previous, &mut findings);
    let profitability = analyze_profitability(latest, previous, sector, &mut findings);
    let cash = analyze_cash_quality(latest, overview, sector, &mut findings);
    let balance = analyze_balance(latest, previous, sector, overview, &mut findings);
    let trend = analyze_trend(latest, previous, sector);
    let (trend_label, trend_level) = classify_trend(&trend, latest);
    match trend_label {
        "向好" => findings.positive(
            "trend_improve",
            "经营趋势向好",
            trend.dimension.summary.clone(),
        ),
        "承压" => findings.issue(
            "trend_weak",
            "watch",
            "经营趋势承压",
            trend.dimension.summary.clone(),
        ),
        "边际改善" => findings.positive(
            "trend_recover",
            "经营边际改善",
            format!("{}仍处亏损，需观察改善持续性。", trend.dimension.summary),
        ),
        _ => {}
    }
    let concentration_delta = analyze_business_concentration(overview, &mut findings);
    findings
        .issues
        .sort_by_key(|item| if item.severity == "risk" { 0 } else { 1 });
    let risk_count = findings
        .issues
        .iter()
        .filter(|item| item.severity == "risk")
        .count();
    let watch_count = findings.issues.len().saturating_sub(risk_count);

    let growth_score = round_score(growth.score);
    let profit_score = round_score(profitability.score);
    let cash_score = round_score(cash.score);
    let balance_score = round_score(balance.score);
    let trend_score = round_score(trend.dimension.score);
    let mut overall = growth_score as f64 * 0.30
        + profit_score as f64 * 0.25
        + cash_score as f64 * 0.20
        + balance_score as f64 * 0.15
        + trend_score as f64 * 0.10
        + concentration_delta;
    let net_profit = finite(latest.net_profit);
    let profit_yoy = finite(latest.net_profit_yoy);
    let revenue_yoy = finite(latest.revenue_yoy);
    let net_loss = net_profit.is_some_and(|value| value < 0.0);
    if net_loss {
        overall = overall.min(58.0);
    }
    if net_loss && profit_yoy.is_some_and(|value| value <= -30.0) {
        overall = overall.min(48.0);
    }
    if revenue_yoy.is_some_and(|value| value <= -20.0)
        && profit_yoy.is_some_and(|value| value <= -30.0)
    {
        overall = overall.min(42.0);
    }
    if risk_count >= 2 {
        overall = overall.min(58.0);
    }
    if risk_count >= 3 {
        overall = overall.min(50.0);
    }
    let overall_score = round_score(overall);
    let (health, health_level) = if risk_count >= 2 || overall_score < 40 {
        ("风险较高", "risk")
    } else if risk_count >= 1 || overall_score < 60 || watch_count >= 4 {
        ("需关注", "watch")
    } else if overall_score >= 78 {
        ("经营健康", "good")
    } else {
        ("基本健康", "good")
    };

    let dimensions = vec![
        make_dimension("growth", "成长性", growth_score, &growth.summary),
        make_dimension("profitability", "盈利能力", profit_score, &profitability.summary),
        make_dimension("cash", "现金质量", cash_score, &cash.summary),
        make_dimension("balance", "偿债与资产安全", balance_score, &balance.summary),
        make_dimension("trend", "趋势改善", trend_score, &trend.dimension.summary),
    ];
    let as_of = if latest.report_date.is_empty() {
        latest.report_name.clone()
    } else {
        latest.report_date.clone()
    };
    let top_positive = findings
        .positives
        .first()
        .map(|item| item.title.as_str())
        .unwrap_or("暂无明显亮点");
    let top_issue = findings
        .issues
        .first()
        .map(|item| item.title.as_str())
        .unwrap_or("暂无明显风险");
    let summary = format!(
        "截至 {} 报告期，综合评分 {}/100，经营状态「{}」，发展趋势「{}」。维度评分：成长性 {}、盈利能力 {}、现金质量 {}、资产安全 {}、趋势改善 {}；主要亮点：{}；主要关注：{}。",
        if as_of.is_empty() { "最新" } else { as_of.as_str() },
        overall_score,
        health,
        trend_label,
        growth_score,
        profit_score,
        cash_score,
        balance_score,
        trend_score,
        top_positive,
        top_issue
    );

    let technical = analyze_technical(bars, quote);
    let stock_view = build_stock_outlook(
        latest,
        overall_score,
        health,
        trend_label,
        trend_level,
        &dimensions,
        &findings,
        &technical,
        quote,
    );

    let mut notes = vec![format!(
        "分析基于 {} 财务数据及上年同期可比指标；财务指标为累计口径，年化ROE按报告期月份近似折算。",
        if as_of.is_empty() { "最新报告期" } else { as_of.as_str() }
    )];
    if previous.is_none() {
        notes.push("未找到上年同期报告期指标，趋势改善及增速变化判断按中性处理。".to_string());
    }
    if sector.is_financial() {
        notes.push(format!(
            "公司类型为{}，已按金融企业口径跳过普通企业的资产负债率、流动比率及经营现金流/净利润转化率阈值。",
            if overview.company_kind.trim().is_empty() {
                "金融"
            } else {
                overview.company_kind.trim()
            }
        ));
    }
    let statement_period = statement_period(overview);
    if overview.statements.is_empty() {
        notes.push("缺少最新财务报表科目，现金流与资产安全判断部分依赖指标摘要。".to_string());
    } else if !latest.report_date.is_empty()
        && !statement_period.is_empty()
        && statement_period != latest.report_date
    {
        notes.push(format!(
            "财务报表报告期为 {}，与最新指标报告期 {} 不一致，相关科目分析可能存在时点差异。",
            statement_period, latest.report_date
        ));
    }
    if technical.view.available {
        notes.push("股市走向为基本面评分（68%）与技术面评分（32%）的规则化加权结果，不构成投资建议。".to_string());
    } else {
        notes.push("未纳入技术面评分：日K样本不足20个交易日或行情不可用，股市走向仅依据基本面。".to_string());
    }

    CompanyAnalysis {
        as_of,
        score: overall_score,
        health: health.to_string(),
        health_level: health_level.to_string(),
        trend: trend_label.to_string(),
        trend_level: trend_level.to_string(),
        summary,
        dimensions,
        issues: findings.issues,
        positives: findings.positives,
        notes,
        stock_view,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{StatementReport, StatementRow};

    #[allow(clippy::too_many_arguments)]
    fn make_indicator(
        date: &str,
        revenue_yoy: f64,
        profit_yoy: f64,
        deducted_yoy: f64,
        net_profit: f64,
        deducted: f64,
        roe: f64,
        gross_margin: Option<f64>,
        net_margin: f64,
        debt_ratio: Option<f64>,
        current_ratio: Option<f64>,
        quick_ratio: Option<f64>,
        ocf_ps: f64,
        ocf_ps_yoy: f64,
    ) -> FinancialIndicator {
        FinancialIndicator {
            report_date: date.to_string(),
            report_name: format!("{date} 报告"),
            revenue_yoy: Some(revenue_yoy),
            net_profit_yoy: Some(profit_yoy),
            deducted_net_profit_yoy: Some(deducted_yoy),
            net_profit: Some(net_profit),
            deducted_net_profit: Some(deducted),
            roe: Some(roe),
            gross_margin,
            net_margin: Some(net_margin),
            debt_ratio,
            current_ratio,
            quick_ratio,
            operating_cashflow_per_share: Some(ocf_ps),
            operating_cashflow_ps_yoy: Some(ocf_ps_yoy),
            ..Default::default()
        }
    }

    fn statement(kind: &str, date: &str, rows: &[(&str, f64)]) -> StatementReport {
        StatementReport {
            kind: kind.to_string(),
            report_date: date.to_string(),
            rows: rows
                .iter()
                .map(|(key, value)| StatementRow {
                    key: (*key).to_string(),
                    value: Some(*value),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    fn segment(kind: &str, date: &str, items: &[(&str, f64)]) -> BusinessSegment {
        BusinessSegment {
            kind: kind.to_string(),
            kind_label: match kind {
                "1" => "按行业",
                "2" => "按产品",
                _ => "按地区",
            }
            .to_string(),
            report_date: date.to_string(),
            items: items
                .iter()
                .map(|(name, ratio)| BusinessItem {
                    name: (*name).to_string(),
                    ratio: Some(*ratio),
                    ..Default::default()
                })
                .collect(),
        }
    }

    fn bars(start: f64, step: f64, count: usize) -> Vec<KlineBar> {
        (0..count)
            .map(|index| {
                let close = start + step * index as f64;
                KlineBar {
                    time_ms: index as i64 * 86_400_000,
                    label: format!("{}", index + 1),
                    open: close,
                    high: close,
                    low: close,
                    close,
                    volume: 1000.0,
                    amount: 10_000.0,
                }
            })
            .collect()
    }

    fn quote(price: f64, pe_ttm: f64, pb: f64) -> Quote {
        Quote {
            price: Some(price),
            pe_ttm: Some(pe_ttm),
            pb: Some(pb),
            week52_low: Some(price * 0.5),
            week52_high: Some(price * 1.2),
            ..Default::default()
        }
    }

    #[test]
    fn identifies_healthy_improving_company() {
        let previous = make_indicator(
            "2025-09-30",
            10.0,
            12.0,
            12.0,
            0.9e9,
            0.87e9,
            10.0,
            Some(42.0),
            18.0,
            Some(38.0),
            Some(1.8),
            Some(1.4),
            1.8,
            10.0,
        );
        let unrelated = FinancialIndicator {
            report_date: "2026-06-30".to_string(),
            revenue_yoy: Some(-50.0),
            net_profit_yoy: Some(-60.0),
            ..Default::default()
        };
        let current = make_indicator(
            "2026-09-30",
            25.0,
            35.0,
            33.0,
            1.2e9,
            1.15e9,
            12.0,
            Some(45.0),
            20.0,
            Some(30.0),
            Some(2.0),
            Some(1.5),
            2.5,
            25.0,
        );
        let overview = CompanyOverview {
            company_kind: "通用".to_string(),
            indicators: vec![previous, unrelated, current],
            statements: vec![
                statement(
                    "balance",
                    "2026-09-30",
                    &[
                        ("TOTAL_ASSETS", 10.0e9),
                        ("TOTAL_LIABILITIES", 3.0e9),
                        ("TOTAL_EQUITY", 7.0e9),
                        ("GOODWILL", 5.0e8),
                    ],
                ),
                statement("income", "2026-09-30", &[("PARENT_NETPROFIT", 1.2e9)]),
                statement("cashflow", "2026-09-30", &[("NETCASH_OPERATE", 1.5e9)]),
            ],
            business_segments: vec![segment(
                "2",
                "2026-09-30",
                &[("产品A", 55.0), ("产品B", 30.0), ("产品C", 15.0)],
            )],
            ..Default::default()
        };

        let analysis = build_company_analysis(
            &overview,
            Some(&quote(20.35, 20.0, 3.0)),
            &bars(10.0, 0.15, 70),
        );

        assert_eq!(analysis.as_of, "2026-09-30");
        assert_eq!(analysis.health_level, "good");
        assert_eq!(analysis.trend, "向好");
        assert!(analysis.score >= 70, "score={}", analysis.score);
        assert!(analysis.issues.is_empty(), "issues={:?}", analysis.issues);
        assert!(!analysis.positives.is_empty());
        assert_eq!(analysis.dimensions.len(), 5);
        assert!(
            matches!(analysis.stock_view.level.as_str(), "strong" | "positive"),
            "level={}",
            analysis.stock_view.level
        );
        assert!(analysis.stock_view.score >= 64);
        assert!(
            analysis
                .stock_view
                .technical
                .as_ref()
                .is_some_and(|tech| tech.available)
        );
    }

    #[test]
    fn flags_distressed_company_and_weak_outlook() {
        let previous = make_indicator(
            "2025-09-30",
            -5.0,
            10.0,
            8.0,
            2.0e8,
            1.9e8,
            5.0,
            Some(20.0),
            5.0,
            Some(75.0),
            Some(1.2),
            Some(0.8),
            0.5,
            5.0,
        );
        let current = make_indicator(
            "2026-09-30",
            -25.0,
            -45.0,
            -50.0,
            -2.0e8,
            -2.1e8,
            -8.0,
            Some(5.0),
            -15.0,
            Some(88.0),
            Some(0.8),
            Some(0.4),
            -1.2,
            -60.0,
        );
        let overview = CompanyOverview {
            company_kind: "通用".to_string(),
            indicators: vec![previous, current],
            statements: vec![
                statement(
                    "balance",
                    "2026-09-30",
                    &[
                        ("TOTAL_ASSETS", 5.0e9),
                        ("TOTAL_LIABILITIES", 4.4e9),
                        ("TOTAL_EQUITY", 6.0e8),
                        ("GOODWILL", 1.2e9),
                    ],
                ),
                statement("income", "2026-09-30", &[("PARENT_NETPROFIT", -2.0e8)]),
                statement("cashflow", "2026-09-30", &[("NETCASH_OPERATE", -3.0e8)]),
            ],
            business_segments: vec![segment(
                "2",
                "2026-09-30",
                &[("产品A", 90.0), ("产品B", 10.0)],
            )],
            ..Default::default()
        };

        let analysis =
            build_company_analysis(&overview, Some(&quote(9.65, 80.0, 1.2)), &bars(20.0, -0.15, 70));

        assert_eq!(analysis.health_level, "risk");
        assert_eq!(analysis.trend, "承压");
        assert!(analysis.score < 50, "score={}", analysis.score);
        assert!(analysis.issues.iter().any(|item| item.severity == "risk"));
        for key in [
            "growth_revenue_decline",
            "growth_loss",
            "balance_debt_high",
            "cash_ocf_negative",
            "business_concentration",
        ] {
            assert!(
                analysis.issues.iter().any(|item| item.key == key),
                "missing issue {key}: {:?}",
                analysis.issues
            );
        }
        assert!(
            matches!(analysis.stock_view.level.as_str(), "weak" | "negative"),
            "level={}",
            analysis.stock_view.level
        );
        assert!(analysis.stock_view.score <= 43);
        assert!(analysis.stock_view.risks.iter().any(|risk| risk.contains("技术面偏弱")));
    }

    #[test]
    fn applies_financial_sector_rules_for_banks() {
        let previous = make_indicator(
            "2025-09-30",
            3.0,
            2.0,
            0.5,
            45.0e9,
            43.0e9,
            9.5,
            None,
            33.0,
            Some(91.5),
            None,
            None,
            4.2,
            2.0,
        );
        let current = make_indicator(
            "2026-09-30",
            8.7,
            5.8,
            4.0,
            50.0e9,
            48.0e9,
            9.0,
            None,
            30.0,
            Some(92.0),
            None,
            None,
            4.0,
            -5.0,
        );
        let overview = CompanyOverview {
            company_kind: "银行".to_string(),
            indicators: vec![previous, current],
            statements: vec![
                statement(
                    "balance",
                    "2026-09-30",
                    &[
                        ("TOTAL_ASSETS", 1.0e12),
                        ("TOTAL_LIABILITIES", 9.2e11),
                        ("TOTAL_EQUITY", 8.0e10),
                    ],
                ),
                statement("income", "2026-09-30", &[("PARENT_NETPROFIT", 50.0e9)]),
                statement("cashflow", "2026-09-30", &[("NETCASH_OPERATE", -2.0e9)]),
            ],
            ..Default::default()
        };

        let analysis = build_company_analysis(&overview, None, &[]);

        assert_eq!(analysis.health_level, "good");
        assert!(
            analysis
                .issues
                .iter()
                .all(|item| item.key != "balance_debt_high")
        );
        assert!(analysis.issues.iter().all(|item| !item.detail.contains("偿债压力")));
        assert!(analysis.issues.iter().all(|item| item.key != "cash_conversion_weak"));
        assert!(analysis.notes.iter().any(|note| note.contains("金融企业")));
        assert!(
            analysis
                .dimensions
                .iter()
                .any(|dimension| dimension.key == "balance" && dimension.summary.contains("金融企业"))
        );
        assert!(
            analysis
                .stock_view
                .technical
                .as_ref()
                .is_some_and(|tech| !tech.available)
        );
    }

    #[test]
    fn handles_missing_indicators_gracefully() {
        let overview = CompanyOverview {
            symbol: "sh600000".to_string(),
            ..Default::default()
        };
        let analysis = build_company_analysis(&overview, None, &[]);

        assert_eq!(analysis.health, "数据不足");
        assert_eq!(analysis.trend, "无法判断");
        assert_eq!(analysis.stock_view.direction, "暂无判断");
        assert!(analysis.dimensions.is_empty());
        assert!(!analysis.notes.is_empty());
        assert!(analysis.summary.contains("sh600000"));
    }

    #[test]
    fn reports_stable_trend_when_changes_are_small() {
        let previous = make_indicator(
            "2025-09-30",
            8.0,
            10.0,
            10.0,
            0.9e9,
            0.87e9,
            10.0,
            Some(42.0),
            18.0,
            Some(38.0),
            Some(1.8),
            Some(1.4),
            1.8,
            10.0,
        );
        let current = make_indicator(
            "2026-09-30",
            8.5,
            10.5,
            10.5,
            1.0e9,
            0.96e9,
            10.2,
            Some(42.5),
            18.2,
            Some(38.2),
            Some(1.8),
            Some(1.4),
            1.9,
            10.5,
        );
        let overview = CompanyOverview {
            company_kind: "通用".to_string(),
            indicators: vec![previous, current],
            ..Default::default()
        };

        let analysis = build_company_analysis(&overview, None, &[]);

        assert_eq!(analysis.trend, "平稳");
        assert_eq!(analysis.trend_level, "flat");
        assert!(analysis.notes.iter().all(|note| !note.contains("缺少上年同期")));
        assert!(
            analysis
                .dimensions
                .iter()
                .any(|dimension| dimension.key == "trend" && dimension.summary.contains("变动幅度较小"))
        );
    }
}
