use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{Local, NaiveDate, NaiveDateTime, Utc};
use rusqlite::{OptionalExtension, params};

use super::db::open_db;
use crate::market::{fetch_company_events, parse_symbol};
use crate::model::{
    CompanyEvent, EventAnalysis, EventBoard, EventRunSummary, RawEvent,
};

pub const EVENT_POLL_SECS_MIN: u64 = 30;
pub const EVENT_POLL_SECS_MAX: u64 = 86_400;
pub const EVENT_POLL_SECS_DEFAULT: u64 = 600;
const EVENT_POLL_SECS_KEY: &str = "event_poll_secs";
const IMPACT_THRESHOLD: i32 = 15;
const BIAS_THRESHOLD: f64 = 12.0;
const MAX_EVENTS: usize = 12;
const MAX_ERROR_CHARS: usize = 500;
const WORKER_CONCURRENCY: usize = 4;

struct Rule {
    label: &'static str,
    score: i32,
    keywords: &'static [&'static str],
    excludes: &'static [&'static str],
}

const RULES: &[Rule] = &[
    Rule {
        label: "股份回购",
        score: 35,
        keywords: &["回购"],
        excludes: &[
            "终止回购",
            "停止回购",
            "取消回购",
            "不回购",
            "回购失败",
            "无法实施回购",
            "未实施回购",
            "未回购",
            "终止实施回购",
            "回购期限届满",
            "限制性股票",
            "前十名股东",
            "前十大股东",
            "前十大无限售条件股东",
        ],
    },
    Rule {
        label: "股东增持",
        score: 30,
        keywords: &["增持", "举牌"],
        excludes: &[
            "终止增持",
            "放弃增持",
            "取消增持",
            "停止增持",
            "不增持",
            "未增持",
            "终止实施增持",
            "增持计划期限届满",
        ],
    },
    Rule {
        label: "业绩预增/扭亏",
        score: 30,
        keywords: &[
            "业绩预增",
            "预增",
            "扭亏",
            "净利润增长",
            "业绩增长",
            "业绩大幅增长",
            "业绩高增长",
            "盈利增长",
        ],
        excludes: &[],
    },
    Rule {
        label: "业绩改善/减亏",
        score: 15,
        keywords: &[
            "减亏",
            "亏损收窄",
            "亏损减少",
            "毛利率提升",
            "业绩改善",
            "经营改善",
        ],
        excludes: &[],
    },
    Rule {
        label: "中标/重大合同",
        score: 25,
        keywords: &[
            "中标",
            "重大合同",
            "签订合同",
            "签署合同",
            "战略合作",
            "框架协议",
            "重大订单",
            "大额订单",
            "供货协议",
        ],
        excludes: &[
            "终止合同",
            "终止合作",
            "解除合同",
            "取消合同",
            "合同终止",
            "合作终止",
            "终止协议",
            "取消订单",
            "未中标",
            "失去订单",
            "终止战略合作",
            "终止框架协议",
        ],
    },
    Rule {
        label: "分红/送转",
        score: 20,
        keywords: &[
            "分红",
            "派息",
            "现金红利",
            "利润分配",
            "权益分派",
            "高送转",
            "转增",
        ],
        excludes: &[
            "不分红",
            "不派息",
            "不进行利润分配",
            "取消分红",
            "不进行权益分派",
            "不转增",
            "不分配",
        ],
    },
    Rule {
        label: "并购重组/控制权变更",
        score: 25,
        keywords: &[
            "重大资产重组",
            "资产重组",
            "并购",
            "收购",
            "资产注入",
            "借壳",
            "控制权变更",
            "实际控制人变更",
            "实控人变更",
            "要约收购",
        ],
        excludes: &[
            "终止重组",
            "终止收购",
            "重组失败",
            "收购终止",
            "取消收购",
            "终止资产重组",
            "终止重大资产重组",
            "终止并购",
            "终止要约收购",
        ],
    },
    Rule {
        label: "获批/研发进展",
        score: 20,
        keywords: &[
            "获批",
            "获得批文",
            "注册证",
            "临床",
            "新产品",
            "通过审批",
            "通过评审",
            "获得认证",
            "发明专利",
            "专利",
        ],
        excludes: &[
            "未获批",
            "被否",
            "驳回",
            "临床失败",
            "终止研发",
            "终止临床",
        ],
    },
    Rule {
        label: "股权激励/员工持股",
        score: 20,
        keywords: &["股权激励", "员工持股", "激励计划"],
        excludes: &[
            "终止股权激励",
            "取消股权激励",
            "终止员工持股",
            "终止激励计划",
            "取消激励计划",
            "回购股份用于",
            "用于员工持股",
            "用于股权激励",
        ],
    },
    Rule {
        label: "政府补助/退税",
        score: 15,
        keywords: &[
            "政府补助",
            "财政补贴",
            "补助",
            "补贴",
            "退税",
            "税收优惠",
            "财政奖励",
        ],
        excludes: &[
            "补助退回",
            "退回补助",
            "补贴退回",
            "取消补贴",
            "退还补助",
        ],
    },
    Rule {
        label: "产品涨价",
        score: 20,
        keywords: &["涨价", "提价", "价格上调", "上调价格", "产品调价", "调价函"],
        excludes: &["降价", "价格下调", "下调价格"],
    },
    Rule {
        label: "回购贷款/信贷支持",
        score: 10,
        keywords: &[
            "专项贷款",
            "贷款承诺函",
            "股票回购增持贷款",
            "信贷支持",
        ],
        excludes: &["贷款逾期", "贷款违约"],
    },
    Rule {
        label: "解除质押/解冻",
        score: 10,
        keywords: &[
            "解除质押",
            "质押解除",
            "解押",
            "解除冻结",
            "冻结解除",
            "解冻",
        ],
        excludes: &["再质押", "补充质押"],
    },
    Rule {
        label: "终止减持/延长锁定",
        score: 15,
        keywords: &[
            "终止减持",
            "不减持",
            "承诺不减持",
            "放弃减持",
            "停止减持",
            "提前终止减持",
            "减持计划终止",
            "延长锁定期",
            "追加锁定",
            "锁定延长",
        ],
        excludes: &[],
    },
    Rule {
        label: "诉讼胜诉/和解",
        score: 15,
        keywords: &["撤诉", "和解", "胜诉", "驳回原告诉讼"],
        excludes: &["和解失败", "未达成和解"],
    },
    Rule {
        label: "摘帽/撤销风险警示",
        score: 35,
        keywords: &[
            "撤销退市风险警示",
            "撤销退市",
            "摘帽",
            "撤销其他风险警示",
            "撤销风险警示",
            "撤销ST",
            "撤销*ST",
        ],
        excludes: &[
            "申请撤销",
            "被实施",
            "实施退市风险警示",
            "实施其他风险警示",
        ],
    },
    Rule {
        label: "复产/恢复生产",
        score: 15,
        keywords: &["复产", "恢复生产", "复工复产"],
        excludes: &[],
    },
    Rule {
        label: "解除留置",
        score: 20,
        keywords: &["解除留置", "留置解除"],
        excludes: &[],
    },
    Rule {
        label: "重整成功",
        score: 25,
        keywords: &["重整成功", "重整计划执行完毕", "重整计划执行完成"],
        excludes: &[],
    },
    Rule {
        label: "股东减持",
        score: -30,
        keywords: &["减持"],
        excludes: &[
            "终止减持",
            "不减持",
            "放弃减持",
            "停止减持",
            "提前终止减持",
            "未减持",
            "无需减持",
            "承诺不减持",
            "不存在减持",
            "减持计划终止",
            "终止实施减持",
        ],
    },
    Rule {
        label: "股权质押/冻结",
        score: -25,
        keywords: &[
            "质押",
            "司法冻结",
            "轮候冻结",
            "股份冻结",
            "财产冻结",
            "冻结",
        ],
        excludes: &[
            "解除质押",
            "质押解除",
            "解押",
            "解除冻结",
            "冻结解除",
            "解冻",
            "无质押",
            "不存在质押",
            "未质押",
        ],
    },
    Rule {
        label: "立案调查/留置",
        score: -45,
        keywords: &[
            "立案",
            "被调查",
            "立案调查",
            "留置",
            "监察调查",
            "涉嫌犯罪",
            "刑事拘留",
            "逮捕",
        ],
        excludes: &[
            "解除留置",
            "留置解除",
            "撤销立案",
            "结案",
            "不存在立案",
            "未被调查",
            "未被立案",
        ],
    },
    Rule {
        label: "行政处罚/违规",
        score: -35,
        keywords: &[
            "行政处罚",
            "处罚决定",
            "罚款",
            "没收违法所得",
            "市场禁入",
            "纪律处分",
            "监管措施",
        ],
        excludes: &[
            "不存在处罚",
            "未受到处罚",
            "撤销处罚",
            "免于处罚",
            "不予处罚",
        ],
    },
    Rule {
        label: "退市风险",
        score: -50,
        keywords: &[
            "退市风险警示",
            "终止上市",
            "强制退市",
            "面值退市",
            "退市整理",
            "退市",
            "实施其他风险警示",
            "被ST",
            "*ST",
        ],
        excludes: &[
            "撤销退市风险警示",
            "申请撤销退市风险警示",
            "撤销退市",
            "申请撤销退市",
            "摘帽",
            "撤销其他风险警示",
            "撤销风险警示",
            "撤销ST",
            "撤销*ST",
            "不存在退市风险",
            "不触及退市",
            "未触及退市",
            "无退市风险",
        ],
    },
    Rule {
        label: "业绩预亏/预减",
        score: -35,
        keywords: &[
            "业绩预亏",
            "预亏",
            "预减",
            "业绩预减",
            "首亏",
            "续亏",
            "亏损",
            "净利润下降",
            "业绩下滑",
            "业绩下降",
            "盈利下降",
            "由盈转亏",
            "大幅下降",
            "业绩变脸",
        ],
        excludes: &[
            "扭亏",
            "减亏",
            "亏损收窄",
            "亏损减少",
            "未亏损",
            "不存在亏损",
            "亏损为0",
        ],
    },
    Rule {
        label: "诉讼/仲裁",
        score: -20,
        keywords: &["诉讼", "仲裁", "起诉", "纠纷"],
        excludes: &["撤诉", "和解", "胜诉", "驳回原告诉讼", "诉讼终结", "已解决"],
    },
    Rule {
        label: "被执行/失信",
        score: -30,
        keywords: &[
            "被执行人",
            "失信被执行人",
            "限制消费",
            "限制高消费",
        ],
        excludes: &["解除", "移出", "已履行"],
    },
    Rule {
        label: "债务违约/逾期",
        score: -40,
        keywords: &[
            "债务违约",
            "债券违约",
            "逾期",
            "无法偿还",
            "无力偿还",
            "资金链断裂",
            "兑付困难",
            "逾期债务",
        ],
        excludes: &[
            "不存在逾期",
            "未发生逾期",
            "无逾期",
            "按期兑付",
            "正常兑付",
            "已偿还",
            "完成兑付",
            "不存在违约",
            "未发生违约",
        ],
    },
    Rule {
        label: "限售解禁",
        score: -20,
        keywords: &["解禁", "限售股上市流通", "限售上市流通", "解除限售"],
        excludes: &["不解除限售", "延长锁定期", "追加锁定"],
    },
    Rule {
        label: "计提减值",
        score: -20,
        keywords: &[
            "计提减值",
            "计提资产减值",
            "资产减值",
            "商誉减值",
            "减值准备",
            "坏账准备",
            "跌价准备",
        ],
        excludes: &["转回减值", "减值转回", "不计提减值", "不计提"],
    },
    Rule {
        label: "终止事项",
        score: -25,
        keywords: &[
            "终止回购",
            "停止回购",
            "取消回购",
            "回购失败",
            "终止增持",
            "放弃增持",
            "取消增持",
            "终止合作",
            "终止合同",
            "解除合同",
            "解除协议",
            "合同终止",
            "合作终止",
            "终止协议",
            "取消订单",
            "终止重组",
            "终止重大资产重组",
            "终止收购",
            "收购终止",
            "重组失败",
            "终止并购",
            "终止定增",
            "终止非公开发行",
            "终止激励计划",
            "终止股权激励",
            "终止员工持股",
            "终止战略合作",
            "终止框架协议",
        ],
        excludes: &["终止减持"],
    },
    Rule {
        label: "高管辞职",
        score: -15,
        keywords: &["辞职", "离职", "离任"],
        excludes: &[],
    },
    Rule {
        label: "问询函/监管函",
        score: -15,
        keywords: &[
            "问询函",
            "关注函",
            "监管函",
            "警示函",
            "监管工作函",
            "通报批评",
        ],
        excludes: &["回复", "已回复"],
    },
    Rule {
        label: "停产/安全事故",
        score: -35,
        keywords: &["停产", "安全事故", "爆炸", "火灾", "泄漏", "召回", "重大事故"],
        excludes: &["复产", "恢复生产", "复工复产", "事故调查完成"],
    },
    Rule {
        label: "资金占用/违规担保",
        score: -30,
        keywords: &[
            "资金占用",
            "违规担保",
            "违规占用",
            "内幕交易",
            "操纵市场",
            "短线交易",
            "信息披露违规",
            "财务造假",
            "虚假陈述",
            "欺诈发行",
        ],
        excludes: &[
            "不存在资金占用",
            "未发生资金占用",
            "已归还占用资金",
            "解除违规担保",
            "不存在违规担保",
        ],
    },
    Rule {
        label: "定增摊薄",
        score: -8,
        keywords: &["定增", "非公开发行", "向特定对象发行", "配股", "可转债"],
        excludes: &["终止定增", "终止非公开发行", "定增获批", "可转债赎回", "可转债摘牌"],
    },
    Rule {
        label: "研发/临床失败",
        score: -30,
        keywords: &[
            "临床失败",
            "未获批",
            "被否",
            "驳回",
            "终止研发",
            "试验失败",
            "注册申请被拒",
        ],
        excludes: &[],
    },
    Rule {
        label: "产品降价",
        score: -15,
        keywords: &["降价", "价格下调", "下调价格", "产品降价"],
        excludes: &[],
    },
    Rule {
        label: "取消分红",
        score: -15,
        keywords: &[
            "不分红",
            "不派息",
            "取消分红",
            "取消利润分配",
            "不进行利润分配",
            "不进行权益分派",
            "不分配",
        ],
        excludes: &[],
    },
    Rule {
        label: "补助退回",
        score: -15,
        keywords: &["补助退回", "退回补助", "补贴退回", "退还补助", "取消补贴"],
        excludes: &[],
    },
    Rule {
        label: "破产风险",
        score: -45,
        keywords: &["破产清算", "破产申请", "被申请破产", "破产"],
        excludes: &["破产重整计划执行完毕", "重整成功"],
    },
    Rule {
        label: "非标审计意见",
        score: -35,
        keywords: &["无法表示意见", "保留意见", "否定意见", "非标审计意见"],
        excludes: &["无保留意见", "标准无保留意见", "标准意见"],
    },
];

static EVENT_RUNNING: AtomicBool = AtomicBool::new(false);

struct RunningGuard;

impl Drop for RunningGuard {
    fn drop(&mut self) {
        EVENT_RUNNING.store(false, Ordering::Release);
    }
}

pub fn event_running() -> bool {
    EVENT_RUNNING.load(Ordering::Acquire)
}

pub fn clamp_event_poll_secs(secs: u64) -> u64 {
    secs.clamp(EVENT_POLL_SECS_MIN, EVENT_POLL_SECS_MAX)
}

pub fn get_event_poll_secs(default_secs: u64) -> u64 {
    let default_secs = clamp_event_poll_secs(default_secs);
    let Ok(conn) = open_db() else {
        return default_secs;
    };
    conn.query_row(
        "SELECT value FROM settings WHERE key=?1",
        params![EVENT_POLL_SECS_KEY],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .ok()
    .flatten()
    .and_then(|value| value.trim().parse::<u64>().ok())
    .map(clamp_event_poll_secs)
    .unwrap_or(default_secs)
}

pub fn save_event_poll_secs(secs: u64) -> Result<u64, String> {
    let secs = clamp_event_poll_secs(secs);
    let conn = open_db()?;
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![EVENT_POLL_SECS_KEY, secs.to_string()],
    )
    .map_err(|error| error.to_string())?;
    Ok(secs)
}

pub fn watchlist_targets() -> Result<Vec<(String, String)>, String> {
    let conn = open_db()?;
    let mut statement = conn
        .prepare(
            "SELECT symbol, name FROM watchlist
             ORDER BY pinned DESC, pin_order ASC, analyzed_at DESC, created_at DESC, rowid ASC",
        )
        .map_err(|error| error.to_string())?;
    statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())
}

pub fn list_event_board(poll_secs: u64, running: bool) -> Result<EventBoard, String> {
    let conn = open_db()?;
    let watch_items = watchlist_targets()?;

    let analysis_rows = {
        let mut analysis_statement = conn
            .prepare(
                "SELECT symbol, name, bias, score, confidence, summary, event_count,
                        positive_count, negative_count, neutral_count, latest_event_date,
                        analyzed_at, last_error
                 FROM company_event_analysis",
            )
            .map_err(|error| error.to_string())?;
        analysis_statement
            .query_map([], |row| {
                Ok(EventAnalysis {
                    symbol: row.get(0)?,
                    name: row.get(1)?,
                    bias: row.get(2)?,
                    score: row.get(3)?,
                    confidence: row.get(4)?,
                    summary: row.get(5)?,
                    event_count: row.get::<_, i64>(6)? as usize,
                    positive_count: row.get::<_, i64>(7)? as usize,
                    negative_count: row.get::<_, i64>(8)? as usize,
                    neutral_count: row.get::<_, i64>(9)? as usize,
                    latest_event_date: row.get(10)?,
                    analyzed_at: row.get(11)?,
                    last_error: row.get(12)?,
                    events: Vec::new(),
                })
            })
            .map_err(|error| error.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?
    };
    let mut analyses: HashMap<String, EventAnalysis> = analysis_rows
        .into_iter()
        .map(|analysis| (analysis.symbol.clone(), analysis))
        .collect();

    let mut events_by_symbol: HashMap<String, Vec<CompanyEvent>> = HashMap::new();
    {
        let mut event_statement = conn
            .prepare(
                "SELECT symbol, source, title, summary, event_date, event_type, url, impact,
                        score, reason
                 FROM company_events
                 ORDER BY symbol ASC, event_date DESC, id DESC",
            )
            .map_err(|error| error.to_string())?;
        let rows = event_statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    CompanyEvent {
                        source: row.get(1)?,
                        title: row.get(2)?,
                        summary: row.get(3)?,
                        event_date: row.get(4)?,
                        event_type: row.get(5)?,
                        url: row.get(6)?,
                        impact: row.get(7)?,
                        score: row.get(8)?,
                        reason: row.get(9)?,
                    },
                ))
            })
            .map_err(|error| error.to_string())?;
        for row in rows {
            let (symbol, event) = row.map_err(|error| error.to_string())?;
            events_by_symbol.entry(symbol).or_default().push(event);
        }
    }

    let mut items = Vec::with_capacity(watch_items.len());
    for (symbol, watch_name) in watch_items {
        let watch_meaningful = meaningful_name(&watch_name, &symbol).map(str::to_string);
        let mut analysis = match analyses.remove(&symbol) {
            Some(analysis) => analysis,
            None => pending_analysis(&symbol, watch_meaningful.as_deref()),
        };
        if let Some(name) = &watch_meaningful {
            analysis.name = name.clone();
        } else {
            let stored = analysis.name.trim();
            if stored.is_empty() || stored == symbol {
                analysis.name = symbol.clone();
            }
        }
        analysis.events = events_by_symbol.remove(&symbol).unwrap_or_default();
        items.push(analysis);
    }

    Ok(EventBoard {
        poll_secs,
        running,
        items,
    })
}

fn pending_analysis(symbol: &str, watch_name: Option<&str>) -> EventAnalysis {
    EventAnalysis {
        symbol: symbol.to_string(),
        name: watch_name
            .filter(|name| !name.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| symbol.to_string()),
        bias: "pending".to_string(),
        score: 0.0,
        confidence: 0.0,
        summary: "等待首次分析".to_string(),
        event_count: 0,
        positive_count: 0,
        negative_count: 0,
        neutral_count: 0,
        latest_event_date: String::new(),
        analyzed_at: String::new(),
        last_error: String::new(),
        events: Vec::new(),
    }
}

pub async fn run_event_analysis(
    http: &reqwest::Client,
    target: Option<(String, String)>,
) -> EventRunSummary {
    if EVENT_RUNNING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return EventRunSummary {
            skipped: true,
            ..EventRunSummary::default()
        };
    }
    let _guard = RunningGuard;

    let targets = match target {
        Some(target) => vec![target],
        None => match watchlist_targets() {
            Ok(targets) => targets,
            Err(error) => {
                return EventRunSummary {
                    failed: 1,
                    errors: vec![format!("读取自选股失败: {error}")],
                    ..EventRunSummary::default()
                };
            }
        },
    };

    let mut summary = EventRunSummary::default();
    for chunk in targets.chunks(WORKER_CONCURRENCY) {
        let mut join_set = tokio::task::JoinSet::new();
        for (symbol, name) in chunk {
            let http = http.clone();
            let symbol = symbol.clone();
            let name = name.clone();
            join_set.spawn(async move {
                let result = analyze_symbol(&http, &symbol, &name).await;
                (symbol, result)
            });
        }
        while let Some(joined) = join_set.join_next().await {
            match joined {
                Ok((_symbol, Ok(_analysis))) => summary.analyzed += 1,
                Ok((symbol, Err(error))) => {
                    summary.failed += 1;
                    summary.errors.push(format!("{symbol}: {error}"));
                }
                Err(error) => {
                    summary.failed += 1;
                    summary.errors.push(format!("分析任务异常: {error}"));
                }
            }
        }
    }
    summary
}

async fn analyze_symbol(
    http: &reqwest::Client,
    symbol: &str,
    name: &str,
) -> Result<EventAnalysis, String> {
    let symbol_info = parse_symbol(symbol)?;
    let watch_meaningful = meaningful_name(name, symbol);
    let fetched =
        fetch_company_events(http, &symbol_info, symbol, watch_meaningful).await;
    let display_name = watch_meaningful
        .map(str::to_string)
        .or_else(|| fetched.resolved_name.clone())
        .unwrap_or_else(|| symbol.to_string());

    if fetched.events.is_empty() && !fetched.errors.is_empty() {
        let error = truncate_chars(&fetched.errors.join("；"), MAX_ERROR_CHARS);
        record_event_error(symbol, &display_name, &error)?;
        return Err(error);
    }

    let mut analysis = analyze_events(symbol, &display_name, fetched.events);
    if !fetched.errors.is_empty() {
        analysis.last_error = truncate_chars(&fetched.errors.join("；"), MAX_ERROR_CHARS);
    }
    save_event_analysis(&analysis)?;
    Ok(analysis)
}

pub fn save_event_analysis(analysis: &EventAnalysis) -> Result<(), String> {
    let mut conn = open_db()?;
    let transaction = conn.transaction().map_err(|error| error.to_string())?;
    transaction
        .execute(
            "DELETE FROM company_events WHERE symbol=?1",
            params![analysis.symbol],
        )
        .map_err(|error| error.to_string())?;
    {
        let mut statement = transaction
            .prepare(
                "INSERT OR REPLACE INTO company_events
                 (symbol, event_key, source, title, summary, event_date, event_type,
                  url, impact, score, reason)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )
            .map_err(|error| error.to_string())?;
        for (index, event) in analysis.events.iter().enumerate() {
            let event_key = format!("{}:{}:{}", analysis.symbol, index, event.title);
            statement
                .execute(params![
                    analysis.symbol,
                    event_key,
                    event.source,
                    event.title,
                    event.summary,
                    event.event_date,
                    event.event_type,
                    event.url,
                    event.impact,
                    event.score,
                    event.reason
                ])
                .map_err(|error| error.to_string())?;
        }
    }
    transaction
        .execute(
            "INSERT INTO company_event_analysis
             (symbol, name, bias, score, confidence, summary, event_count,
              positive_count, negative_count, neutral_count, latest_event_date,
              analyzed_at, last_error)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(symbol) DO UPDATE SET
                 name=excluded.name,
                 bias=excluded.bias,
                 score=excluded.score,
                 confidence=excluded.confidence,
                 summary=excluded.summary,
                 event_count=excluded.event_count,
                 positive_count=excluded.positive_count,
                 negative_count=excluded.negative_count,
                 neutral_count=excluded.neutral_count,
                 latest_event_date=excluded.latest_event_date,
                 analyzed_at=excluded.analyzed_at,
                 last_error=excluded.last_error",
            params![
                analysis.symbol,
                analysis.name,
                analysis.bias,
                analysis.score,
                analysis.confidence,
                analysis.summary,
                analysis.event_count as i64,
                analysis.positive_count as i64,
                analysis.negative_count as i64,
                analysis.neutral_count as i64,
                analysis.latest_event_date,
                analysis.analyzed_at,
                analysis.last_error
            ],
        )
        .map_err(|error| error.to_string())?;
    transaction.commit().map_err(|error| error.to_string())
}

pub fn record_event_error(symbol: &str, name: &str, error: &str) -> Result<(), String> {
    let conn = open_db()?;
    let error = truncate_chars(error, MAX_ERROR_CHARS);
    conn.execute(
        "INSERT INTO company_event_analysis
             (symbol, name, bias, summary, last_error)
         VALUES (?1, ?2, 'pending', '等待首次分析', ?3)
         ON CONFLICT(symbol) DO UPDATE SET
             last_error=excluded.last_error,
             name=CASE
                 WHEN trim(company_event_analysis.name)=''
                      OR company_event_analysis.name=company_event_analysis.symbol
                      OR company_event_analysis.name=?1
                 THEN excluded.name
                 ELSE company_event_analysis.name
             END",
        params![symbol, name.trim(), error],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

fn meaningful_name<'a>(name: &'a str, symbol: &str) -> Option<&'a str> {
    let trimmed = name.trim();
    if trimmed.is_empty() || is_placeholder_name(trimmed, symbol) {
        None
    } else {
        Some(trimmed)
    }
}

fn is_placeholder_name(name: &str, symbol: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.eq_ignore_ascii_case(symbol) {
        return true;
    }
    let bare = symbol
        .trim_start_matches("sh")
        .trim_start_matches("sz")
        .trim_start_matches("bj")
        .trim_start_matches("hk")
        .trim_start_matches("us");
    !bare.is_empty() && trimmed.eq_ignore_ascii_case(bare)
}

fn analyze_events(symbol: &str, name: &str, raw_events: Vec<RawEvent>) -> EventAnalysis {
    analyze_events_at(symbol, name, raw_events, Local::now().naive_local())
}

fn analyze_events_at(
    symbol: &str,
    name: &str,
    mut raw_events: Vec<RawEvent>,
    now: NaiveDateTime,
) -> EventAnalysis {
    raw_events.sort_by(|left, right| right.event_date.cmp(&left.event_date));

    let mut seen_keys: HashSet<String> = HashSet::new();
    let mut seen_news_types: HashSet<(String, String)> = HashSet::new();
    let mut events: Vec<CompanyEvent> = Vec::new();
    for raw in raw_events {
        if !seen_keys.insert(raw.event_key.clone()) {
            continue;
        }
        let (event, matched) = evaluate_event(&raw);
        if raw.source == "资讯" && !matched {
            continue;
        }
        if raw.source == "资讯" {
            let day = raw.event_date.get(0..10).unwrap_or("").to_string();
            if !seen_news_types.insert((day, event.event_type.clone())) {
                continue;
            }
        }
        events.push(event);
        if events.len() >= MAX_EVENTS {
            break;
        }
    }

    let mut weighted_sum = 0.0;
    let mut weight_total = 0.0;
    let mut positive_count = 0usize;
    let mut negative_count = 0usize;
    let mut neutral_count = 0usize;
    let mut positive_types: HashMap<String, usize> = HashMap::new();
    let mut negative_types: HashMap<String, usize> = HashMap::new();
    let mut signal_types: HashSet<String> = HashSet::new();

    for event in &events {
        match event.impact.as_str() {
            "bullish" => positive_count += 1,
            "bearish" => negative_count += 1,
            _ => neutral_count += 1,
        }
        if event.score > 0.0 {
            *positive_types.entry(event.event_type.clone()).or_insert(0) += 1;
        } else if event.score < 0.0 {
            *negative_types.entry(event.event_type.clone()).or_insert(0) += 1;
        }
        if event.score.abs() > 0.000_001 {
            let days = parse_event_datetime(&event.event_date)
                .map(|datetime| (now - datetime).num_days())
                .unwrap_or(31);
            let recency = recency_weight(days);
            let source = if event.source == "公告" || event.source == "巨潮公告" {
                1.2
            } else {
                1.0
            };
            let weight = recency * source;
            weighted_sum += event.score * weight;
            weight_total += weight;
            signal_types.insert(event.event_type.clone());
        }
    }

    let raw_score = if weight_total > 0.0 {
        weighted_sum / weight_total
    } else {
        0.0
    };
    let score = round1(raw_score);
    let bias = if score >= BIAS_THRESHOLD {
        "bullish"
    } else if score <= -BIAS_THRESHOLD {
        "bearish"
    } else {
        "neutral"
    };
    let strength = (score.abs() / 100.0).min(1.0);
    let breadth = (signal_types.len() as f64 / 3.0).min(1.0);
    let direction_factor = (score.abs() / BIAS_THRESHOLD).min(1.0);
    let confidence = round1((strength * 0.6 + breadth * 0.4) * direction_factor * 100.0);
    let summary = build_summary(bias, &events, &positive_types, &negative_types);
    let latest_event_date = events
        .first()
        .map(|event| event.event_date.clone())
        .unwrap_or_default();

    EventAnalysis {
        symbol: symbol.to_string(),
        name: name.to_string(),
        bias: bias.to_string(),
        score,
        confidence,
        summary,
        event_count: events.len(),
        positive_count,
        negative_count,
        neutral_count,
        latest_event_date,
        analyzed_at: Utc::now().to_rfc3339(),
        last_error: String::new(),
        events,
    }
}

fn evaluate_event(raw: &RawEvent) -> (CompanyEvent, bool) {
    let text = format!("{} {}", raw.title, raw.summary);
    let mut hits: Vec<&Rule> = RULES
        .iter()
        .filter(|rule| rule_matches(rule, &text))
        .collect();
    hits.sort_by_key(|rule| std::cmp::Reverse(rule.score.abs()));
    let matched = !hits.is_empty();
    let total: i32 = hits.iter().map(|rule| rule.score).sum();
    let clamped = total.clamp(-100, 100);
    let score = clamped as f64;
    let impact = if clamped >= IMPACT_THRESHOLD {
        "bullish"
    } else if clamped <= -IMPACT_THRESHOLD {
        "bearish"
    } else {
        "neutral"
    };
    let event_type = hits
        .first()
        .map(|rule| rule.label.to_string())
        .unwrap_or_else(|| "其他".to_string());
    let reason = if hits.is_empty() {
        "未匹配到明确利多/利空规则".to_string()
    } else {
        hits.iter()
            .map(|rule| format!("{}({})", rule.label, signed_int(rule.score)))
            .collect::<Vec<_>>()
            .join("、")
    };

    (
        CompanyEvent {
            source: raw.source.to_string(),
            title: raw.title.clone(),
            summary: raw.summary.clone(),
            event_date: raw.event_date.clone(),
            url: raw.url.clone(),
            event_type,
            impact: impact.to_string(),
            score,
            reason,
        },
        matched,
    )
}

fn rule_matches(rule: &Rule, text: &str) -> bool {
    rule.keywords.iter().any(|keyword| text.contains(keyword))
        && !rule.excludes.iter().any(|exclude| text.contains(exclude))
}

fn signed_int(value: i32) -> String {
    if value > 0 {
        format!("+{value}")
    } else {
        value.to_string()
    }
}

fn parse_event_datetime(date: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(date, "%Y-%m-%d %H:%M:%S")
        .ok()
        .or_else(|| {
            NaiveDate::parse_from_str(date, "%Y-%m-%d")
                .ok()
                .and_then(|date| date.and_hms_opt(0, 0, 0))
        })
}

fn recency_weight(days: i64) -> f64 {
    if days <= 2 {
        1.0
    } else if days <= 7 {
        0.8
    } else if days <= 30 {
        0.5
    } else {
        0.25
    }
}

fn build_summary(
    bias: &str,
    events: &[CompanyEvent],
    positive_types: &HashMap<String, usize>,
    negative_types: &HashMap<String, usize>,
) -> String {
    if events.is_empty() {
        return "近期未获取到公司公告或相关资讯".to_string();
    }
    if positive_types.is_empty() && negative_types.is_empty() {
        return format!("近期 {} 条事件未见明确做多或做空信号", events.len());
    }
    let prefix = match bias {
        "bullish" => "整体偏多",
        "bearish" => "整体偏空",
        _ => "多空信号接近",
    };
    let positive = top_labels(positive_types)
        .map(|labels| format!("做多：{labels}"))
        .unwrap_or_else(|| "未见明确做多信号".to_string());
    let negative = top_labels(negative_types)
        .map(|labels| format!("做空：{labels}"))
        .unwrap_or_else(|| "未见明确做空信号".to_string());
    format!("{prefix} · {positive} · {negative}")
}

fn top_labels(counts: &HashMap<String, usize>) -> Option<String> {
    if counts.is_empty() {
        return None;
    }
    let mut items: Vec<(&String, &usize)> = counts.iter().collect();
    items.sort_by(|left, right| {
        right
            .1
            .cmp(left.1)
            .then_with(|| left.0.cmp(right.0))
    });
    Some(
        items
            .into_iter()
            .take(2)
            .map(|(label, count)| format!("{label}×{count}"))
            .collect::<Vec<_>>()
            .join("、"),
    )
}

fn round1(value: f64) -> f64 {
    if value.abs() < 0.05 {
        0.0
    } else {
        (value * 10.0).round() / 10.0
    }
}

fn truncate_chars(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let mut result: String = text.chars().take(limit).collect();
    result.push('…');
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw_event(
        source: &'static str,
        title: &str,
        summary: &str,
        date: &str,
        key: &str,
    ) -> RawEvent {
        RawEvent {
            source,
            title: title.to_string(),
            summary: summary.to_string(),
            event_date: date.to_string(),
            url: String::new(),
            event_key: key.to_string(),
        }
    }

    fn now() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 25)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap()
    }

    #[test]
    fn classifies_buyback_and_bad_news() {
        let (event, matched) = evaluate_event(&raw_event(
            "公告",
            "正川股份:关于以集中竞价交易方式首次回购公司股份的公告",
            "回购实施公告",
            "2026-12-15 00:00:00",
            "ann:1",
        ));
        assert!(matched);
        assert_eq!(event.event_type, "股份回购");
        assert_eq!(event.impact, "bullish");
        assert_eq!(event.score, 35.0);
        assert!(event.reason.contains("股份回购(+35)"));

        let (event, matched) = evaluate_event(&raw_event(
            "公告",
            "某公司:关于公司股票被实施退市风险警示的公告",
            "风险提示",
            "2026-12-15 00:00:00",
            "ann:2",
        ));
        assert!(matched);
        assert_eq!(event.impact, "bearish");
        assert_eq!(event.event_type, "退市风险");
        assert!(event.score <= -50.0);
    }

    #[test]
    fn handles_negated_and_composite_rules() {
        let (event, matched) = evaluate_event(&raw_event(
            "公告",
            "关于控股股东提前终止减持计划的公告",
            "股东减持",
            "2026-12-15 00:00:00",
            "ann:3",
        ));
        assert!(matched);
        assert_eq!(event.event_type, "终止减持/延长锁定");
        assert_eq!(event.impact, "bullish");
        assert_eq!(event.score, 15.0);

        let (event, matched) = evaluate_event(&raw_event(
            "公告",
            "关于终止回购公司股份的公告",
            "回购",
            "2026-12-15 00:00:00",
            "ann:4",
        ));
        assert!(matched);
        assert_eq!(event.event_type, "终止事项");
        assert_eq!(event.impact, "bearish");
        assert_eq!(event.score, -25.0);

        let (event, _) = evaluate_event(&raw_event(
            "公告",
            "关于取得金融机构股票回购专项贷款承诺函的公告",
            "回购贷款",
            "2026-12-08 00:00:00",
            "ann:5",
        ));
        assert_eq!(event.event_type, "股份回购");
        assert_eq!(event.score, 45.0);
        assert!(event.reason.contains("回购贷款/信贷支持(+10)"));

        let (event, matched) = evaluate_event(&raw_event(
            "公告",
            "关于回购股份事项前十大股东持股情况的公告",
            "回购进展情况",
            "2026-12-08 00:00:00",
            "ann:6",
        ));
        assert!(!matched);
        assert_eq!(event.impact, "neutral");
        assert_eq!(event.event_type, "其他");
    }

    #[test]
    fn filters_noise_news_and_dedupes_same_day_type() {
        let events = vec![
            raw_event(
                "公告",
                "某公司:关于回购股份方案的公告",
                "回购预案",
                "2026-12-04 00:00:00",
                "ann:1",
            ),
            raw_event(
                "资讯",
                "某公司拟回购股份",
                "公司公告回购方案",
                "2026-12-04 16:00:00",
                "news:1",
            ),
            raw_event(
                "资讯",
                "某公司拟回购股份，金额至多1亿元",
                "公司公告回购方案，期限一年",
                "2026-12-04 17:00:00",
                "news:2",
            ),
            raw_event(
                "资讯",
                "早间发声，AI板块大涨",
                "某公司涨停，带动板块走强",
                "2026-12-24 12:31:00",
                "news:3",
            ),
        ];
        let analysis = analyze_events_at("sh600000", "某公司", events, now());
        assert_eq!(analysis.event_count, 2);
        assert_eq!(analysis.bias, "bullish");
        assert!(analysis.score > 0.0);
        assert!(analysis.summary.contains("股份回购"));
        assert_eq!(analysis.events[0].event_date, "2026-12-04 17:00:00");
        assert!(analysis.events.iter().all(|event| event.title != "早间发声，AI板块大涨"));
    }

    #[test]
    fn aggregates_mixed_and_old_events() {
        let events = vec![
            raw_event(
                "公告",
                "关于计提资产减值准备的公告",
                "计提减值",
                "2026-11-01 00:00:00",
                "ann:1",
            ),
            raw_event(
                "公告",
                "关于首次回购公司股份的公告",
                "回购实施公告",
                "2026-12-20 00:00:00",
                "ann:2",
            ),
            raw_event(
                "公告",
                "关于股东减持股份的公告",
                "股东减持",
                "2026-12-14 00:00:00",
                "ann:3",
            ),
        ];
        let analysis = analyze_events_at("sh600000", "某公司", events, now());
        assert_eq!(analysis.event_count, 3);
        assert_eq!(analysis.positive_count, 1);
        assert_eq!(analysis.negative_count, 2);
        assert_eq!(analysis.neutral_count, 0);
        assert!(analysis.score > 0.0 && analysis.score < 20.0);
        assert_eq!(analysis.latest_event_date, "2026-12-20 00:00:00");
        assert!(analysis.summary.contains("做多：股份回购×1"));
        assert!(analysis.summary.contains("做空：股东减持×1"));
    }

    #[test]
    fn recency_and_threshold_boundaries() {
        assert_eq!(recency_weight(0), 1.0);
        assert_eq!(recency_weight(2), 1.0);
        assert_eq!(recency_weight(3), 0.8);
        assert_eq!(recency_weight(7), 0.8);
        assert_eq!(recency_weight(8), 0.5);
        assert_eq!(recency_weight(30), 0.5);
        assert_eq!(recency_weight(31), 0.25);
        assert_eq!(round1(-0.04), 0.0);
        assert_eq!(round1(12.345), 12.3);
    }

    #[test]
    fn identifies_placeholder_names() {
        assert!(is_placeholder_name("sh603976", "sh603976"));
        assert!(is_placeholder_name("603976", "sh603976"));
        assert!(!is_placeholder_name("正川股份", "sh603976"));
        assert!(is_placeholder_name("00700", "hk00700"));
        assert!(!is_placeholder_name("腾讯控股", "hk00700"));
    }
}
