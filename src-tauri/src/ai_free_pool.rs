//! V5.0 §04：OpenRouter 免费模型的发现、资格测试与合格池（银行云端专用）。
//!
//! 设计原则：
//! 1. 目录里标了 `:free` 不等于可自动接替。未通过 L1/L2 的模型只能停在
//!    DISCOVERED / QUALIFYING，绝不能处理真实财务数据（§4.2、§4.6）。
//! 2. 只有本模块判定的 QUALIFIED 才进入路由候补；判定依据持久化，可追溯。
//! 3. 发现与盲测只使用合成数据，不上传任何本机真实流水（§10）。
//!
//! 本模块只被银行云端使用，不改变其它模块的模型选择。
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// 准入标准（§4.4）。改这些数字必须同时改报告，不能默默放宽。
pub const MIN_PRECISION: f64 = 0.95;
pub const MIN_RECALL: f64 = 0.90;
/// 判定版本：改了 L0-L2 规则或真值集，就要升版本，旧结论自动失效。
pub const QUALIFICATION_VERSION: &str = "v5.0-l2-a";
pub const DAILY_REFRESH_SECS: i64 = 86_400;

pub const DISCOVERED: &str = "DISCOVERED";
pub const PROBING: &str = "PROBING";
pub const QUALIFYING: &str = "QUALIFYING";
pub const QUALIFIED: &str = "QUALIFIED";
pub const COOLDOWN: &str = "COOLDOWN";
pub const QUARANTINED: &str = "QUARANTINED";
pub const RETIRED: &str = "RETIRED";
/// V5.1 §3.2：资格测试被限流/故障中途打断。这不是质量结论，可续测。
pub const INCOMPLETE: &str = "INCOMPLETE";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub model_id: String,
    pub state: String,
    pub source: String,
    #[serde(default)]
    pub price_checked_at: Option<String>,
    #[serde(default)]
    pub policy_checked_at: Option<String>,
    #[serde(default)]
    pub last_probe_at: Option<String>,
    #[serde(default)]
    pub probe_ok: bool,
    #[serde(default)]
    pub qualification_version: String,
    /// V5.1 §3.2：`None` = 尚未计算（n/a）。被 429 打断的盲测**不得**写成 0 分，
    /// 否则会把"限流中断"误读成"模型准确率为 0"。只有跑完全部真值样本才有分数。
    #[serde(default)]
    pub precision: Option<f64>,
    #[serde(default)]
    pub recall: Option<f64>,
    /// V5.1 §3.3：L2 逐场景完成标记，额度恢复后从下一个未完成场景继续。
    #[serde(default)]
    pub l2_done_cases: Vec<String>,
    /// V5.1 §3.3：逐场景得分（TP/FP/FN）。
    /// 只记"场景名"会让续测后的总分只覆盖重跑的那几个场景，阈值会失真；
    /// 因此按场景持久化得分，续测时与新场景合并统计。
    #[serde(default)]
    pub l2_case_scores: Vec<CaseScore>,
    /// V5.1 §3.2：盲测是否完整跑完（用于区分 n/a 与真正的 0 分）。
    #[serde(default)]
    pub l2_evaluated: bool,
    /// V5.1 §3.4：硬规则违例（金额不相等、方向冲突、输出结构不可解析）。
    /// 有任一硬违例即一票否决，与 Precision/Recall 门槛并列。
    #[serde(default)]
    pub hard_fail_cases: Vec<String>,
    #[serde(default)]
    pub fp_cases: Vec<String>,
    #[serde(default)]
    pub success_rate: f64,
    #[serde(default)]
    pub p50_ms: u64,
    #[serde(default)]
    pub p95_ms: u64,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub retest_after: Option<String>,
    #[serde(default)]
    pub config_version: u32,
    #[serde(default)]
    pub note: String,
}

impl Entry {
    pub fn new(model_id: &str, source: &str) -> Self {
        Self {
            model_id: model_id.into(),
            state: DISCOVERED.into(),
            source: source.into(),
            price_checked_at: Some(now_iso()),
            policy_checked_at: None,
            last_probe_at: None,
            probe_ok: false,
            qualification_version: String::new(),
            precision: None,
            recall: None,
            l2_done_cases: vec![],
            l2_case_scores: vec![],
            l2_evaluated: false,
            hard_fail_cases: vec![],
            fp_cases: vec![],
            success_rate: 0.0,
            p50_ms: 0,
            p95_ms: 0,
            last_error: None,
            retest_after: None,
            config_version: 1,
            note: String::new(),
        }
    }
    /// 只有"当前版本、状态合格、盲测完整跑完且达标、无硬违例、最近零价校验通过"的
    /// 条目才可自动接替。`precision == None`（n/a）一律不可用——限流中断不等于达标。
    pub fn usable(&self) -> bool {
        self.state == QUALIFIED
            && self.qualification_version == QUALIFICATION_VERSION
            && self.l2_evaluated
            && self.hard_fail_cases.is_empty()
            && self.precision.is_some_and(|p| p >= MIN_PRECISION)
            && self.recall.is_some_and(|r| r >= MIN_RECALL)
            && self.price_checked_at.is_some()
    }
    /// 展示口径：未跑完就是 n/a，绝不显示 0.00。
    pub fn precision_label(&self) -> String {
        match (self.l2_evaluated, self.precision) {
            (true, Some(p)) => format!("{p:.3}"),
            _ => "n/a".into(),
        }
    }
    pub fn recall_label(&self) -> String {
        match (self.l2_evaluated, self.recall) {
            (true, Some(r)) => format!("{r:.3}"),
            _ => "n/a".into(),
        }
    }
    /// V5.1 §3.4：7 个微型样本只能证明"小样本合格"，不能宣称生产级可靠。
    pub fn qualified_label(&self) -> &'static str {
        if self.usable() {
            "合格候补（小样本，接管仍需本地校验并可回退）"
        } else {
            ""
        }
    }
}

pub fn now_iso() -> String {
    chrono::Local::now().to_rfc3339()
}

pub fn init(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ai_free_pool(
            model_id TEXT PRIMARY KEY,
            state TEXT NOT NULL,
            data TEXT NOT NULL,
            updated_at TEXT NOT NULL);",
    )
    .map_err(|e| e.to_string())
}

pub fn load(conn: &Connection) -> Result<Vec<Entry>, String> {
    init(conn)?;
    let mut stmt = conn
        .prepare("SELECT data FROM ai_free_pool")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?;
    rows.map(|r| {
        let text = r.map_err(|e| e.to_string())?;
        serde_json::from_str::<Entry>(&text).map_err(|e| e.to_string())
    })
    .collect()
}

pub fn save(conn: &Connection, e: &Entry) -> Result<(), String> {
    init(conn)?;
    conn.execute(
        "INSERT INTO ai_free_pool(model_id,state,data,updated_at) VALUES(?1,?2,?3,?4)
         ON CONFLICT(model_id) DO UPDATE SET state=excluded.state,data=excluded.data,updated_at=excluded.updated_at",
        params![
            e.model_id,
            e.state,
            serde_json::to_string(e).map_err(|x| x.to_string())?,
            now_iso()
        ],
    )
    .map_err(|x| x.to_string())?;
    Ok(())
}

/// 自动接替候选：只返回 usable 的，按准确率优先、时延次之排序（§4.5）。
/// 主备顺序由调用方在其前面拼接，这里只提供"合格候补"。
pub fn qualified(conn: &Connection) -> Result<Vec<String>, String> {
    let mut list: Vec<Entry> = load(conn)?.into_iter().filter(Entry::usable).collect();
    list.sort_by(|a, b| {
        b.precision
            .partial_cmp(&a.precision)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(b.recall.partial_cmp(&a.recall).unwrap_or(std::cmp::Ordering::Equal))
            .then(a.p50_ms.cmp(&b.p50_ms))
            .then(a.model_id.cmp(&b.model_id))
    });
    Ok(list.into_iter().map(|e| e.model_id).collect())
}

fn zero(v: &Value) -> bool {
    match v {
        Value::Number(n) => n.as_f64().is_some_and(|x| x == 0.0),
        Value::String(s) => s.trim().parse::<f64>().is_ok_and(|x| x == 0.0),
        Value::Null => false,
        _ => false,
    }
}

/// L0 静态准入：完全不消耗模型推理次数（§4.3）。
/// 任何"未知"都按不合格处理——宁可不加候选，也不能把真实数据送到收费或不可控端点。
pub fn static_admission(model: &Value, required: &[&str], estimated_tokens: usize) -> Result<(), String> {
    let id = model["id"].as_str().unwrap_or("");
    if id.is_empty() {
        return Err("缺少模型 ID".into());
    }
    if !id.ends_with(":free") {
        return Err("不是 :free 变体".into());
    }
    if id.to_lowercase().contains("deepseek") {
        return Err("收费服务不进入免费池".into());
    }
    for banned in ["embed", "rerank", "whisper", "tts", "moderation", "dall-e", "stable-diffusion"] {
        if id.to_lowercase().contains(banned) {
            return Err(format!("非对话文本模型：{banned}"));
        }
    }
    let Some(pricing) = model["pricing"].as_object() else {
        return Err("缺少价格信息".into());
    };
    if pricing.is_empty() {
        return Err("价格信息为空".into());
    }
    for (key, value) in pricing {
        if !zero(value) {
            return Err(format!("计费项 {key} 不为 0"));
        }
    }
    if let Some(modality) = model["architecture"]["output_modalities"].as_array() {
        if !modality.iter().any(|m| m == "text") {
            return Err("不输出文本".into());
        }
    }
    let context = model["context_length"].as_u64().unwrap_or(0);
    if context < estimated_tokens as u64 {
        return Err(format!("上下文 {context} 小于本任务估算需求 {estimated_tokens}"));
    }
    if !required.is_empty() {
        let params = model["supported_parameters"].as_array();
        for want in required {
            if !params.is_some_and(|a| a.iter().any(|v| v == want)) {
                return Err(format!("不支持必需参数 {want}"));
            }
        }
    }
    Ok(())
}

/// 从目录里筛出 L0 通过的候选（保持返回顺序稳定，便于复现）。
pub fn discover(catalog: &Value, required: &[&str], estimated_tokens: usize) -> Vec<String> {
    let mut out = Vec::new();
    for model in catalog["data"].as_array().into_iter().flatten() {
        let id = model["id"].as_str().unwrap_or("");
        if static_admission(model, required, estimated_tokens).is_ok() && !out.iter().any(|x| x == id) {
            out.push(id.to_string());
        }
    }
    out.sort();
    out
}

/// 判定：Precision/Recall 同时达标才合格，否则隔离而不是"推荐但可用"（§4.2）。
/// V5.1 §3.4：新增硬规则一票否决；达标措辞限定为"小样本合格"。
pub fn verdict(precision: f64, recall: f64, evaluated: bool) -> (&'static str, String) {
    if !evaluated {
        return (QUALIFYING, "尚未完成有真值的盲测，只能停留在待测状态".into());
    }
    if precision >= MIN_PRECISION && recall >= MIN_RECALL {
        (QUALIFIED, format!("小样本盲测：精度 {precision:.3}、召回 {recall:.3} 均达标"))
    } else {
        (
            QUARANTINED,
            format!(
                "小样本盲测：精度 {precision:.3}（需 ≥{MIN_PRECISION}）、召回 {recall:.3}（需 ≥{MIN_RECALL}）未达标，不用于自动接替"
            ),
        )
    }
}

/// 探针结果 → 状态。传输/协议失败进入冷却或隔离，不直接淘汰：
/// 端点可能只是暂时不可用（§4.1 允许日后重新评测）。
pub fn after_probe(ok: bool, error: Option<&str>) -> (&'static str, String) {
    match (ok, error) {
        (true, _) => (QUALIFYING, "探针通过，等待业务盲测".into()),
        (false, Some(e)) if e.contains("403") || e.contains("404") || e.contains("410") => {
            (RETIRED, format!("端点对本账户关闭（{e}），不重复探测"))
        }
        (false, Some(e)) if e.contains("429") || e.contains("5") => {
            (COOLDOWN, format!("临时不可用（{e}），稍后重测"))
        }
        (false, Some(e)) => (QUARANTINED, format!("探针失败：{e}")),
        (false, None) => (QUARANTINED, "探针失败且无错误信息".into()),
    }
}

/// V5.1 §3.2：429 不是质量结论。区分四类，避免"全部按短暂 429 盲目重试"：
/// - `daily_quota`：平台日额度用尽 → 长冷却（次日）
/// - `minute_throttle`：分钟限流 → 短冷却，可用指数退避续测
/// - `provider_throttle`：上游供应商限流 → 中冷却
/// - `guardrail`：账号策略/ guardrail → 不绕开，直接退役
/// - `unknown`：无法归类 → 保守按中冷却
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Throttle {
    DailyQuota,
    MinuteThrottle,
    ProviderThrottle,
    Guardrail,
    Unknown,
}

impl Throttle {
    pub fn as_str(&self) -> &'static str {
        match self {
            Throttle::DailyQuota => "日额度用尽",
            Throttle::MinuteThrottle => "分钟限流",
            Throttle::ProviderThrottle => "供应商限流",
            Throttle::Guardrail => "账户策略拦截",
            Throttle::Unknown => "未分类限流",
        }
    }
    /// 冷却秒数。日额度给最长冷却，未分类给中冷却——宁可少测，不烧配额。
    pub fn cooldown_secs(&self) -> i64 {
        match self {
            Throttle::DailyQuota => 86_400,
            Throttle::MinuteThrottle => 120,
            Throttle::ProviderThrottle => 1_800,
            Throttle::Guardrail => 0,
            Throttle::Unknown => 900,
        }
    }
    /// 是否值得在本次资格测试内退避续测。日额度和账户策略都不重试。
    pub fn worth_retrying(&self) -> bool {
        matches!(self, Throttle::MinuteThrottle | Throttle::ProviderThrottle | Throttle::Unknown)
    }
}

pub fn classify_throttle(error: &str) -> Throttle {
    let e = error.to_lowercase();
    if e.contains("403") || e.contains("guardrail") || e.contains("not available on") || e.contains("moderation") {
        return Throttle::Guardrail;
    }
    if e.contains("429") || e.contains("rate limit") || e.contains("too many requests") {
        if e.contains("daily") || e.contains("per day") || e.contains("quota") || e.contains("free tier") || e.contains("credit") {
            return Throttle::DailyQuota;
        }
        if e.contains("provider") || e.contains("upstream") || e.contains("downstream") {
            return Throttle::ProviderThrottle;
        }
        return Throttle::MinuteThrottle;
    }
    if e.contains("500") || e.contains("502") || e.contains("503") || e.contains("504") || e.contains("overloaded") {
        return Throttle::ProviderThrottle;
    }
    Throttle::Unknown
}

/// L2 被限流/故障打断时的状态：`INCOMPLETE`，而不是 QUARANTINED，更不是 0 分。
/// 已完成场景保留，额度恢复后续测。
pub fn after_blind_interrupt(error: &str) -> (&'static str, String) {
    let kind = classify_throttle(error);
    match kind {
        Throttle::Guardrail => (RETIRED, format!("账户策略拦截（{error}），不绕开、不重试")),
        Throttle::DailyQuota => (
            INCOMPLETE,
            format!("平台日额度用尽，盲测中断；已完成场景已保留，次日自动窗口后续测"),
        ),
        _ => (
            INCOMPLETE,
            format!("盲测被{}（{error}）打断，已完成场景已保留，冷却后续测", kind.as_str()),
        ),
    }
}

/// 需要刷新目录吗？默认每天一次（§4.7），避免自动测试把免费额度用光。
pub fn needs_refresh(last_refresh: Option<&str>) -> bool {
    let Some(last) = last_refresh else {
        return true;
    };
    match chrono::DateTime::parse_from_rfc3339(last) {
        Ok(at) => chrono::Local::now().signed_duration_since(at).num_seconds() >= DAILY_REFRESH_SECS,
        Err(_) => true,
    }
}

// ═══════════════════════════════════════════════════════
//  设置与存储（两个开关默认开启、可独立关闭，§4.8）
// ═══════════════════════════════════════════════════════
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default = "on")]
    pub auto_discover: bool,
    #[serde(default = "on")]
    pub auto_follow: bool,
    #[serde(default)]
    pub last_refresh: Option<String>,
    #[serde(default)]
    pub last_detail: String,
}
fn on() -> bool {
    true
}
impl Default for Settings {
    fn default() -> Self {
        Self { auto_discover: true, auto_follow: true, last_refresh: None, last_detail: String::new() }
    }
}

fn settings_path() -> std::path::PathBuf {
    crate::ai_db::app_data_dir().join("config").join("ai_free_pool.json")
}

pub fn load_settings() -> Settings {
    std::fs::read_to_string(settings_path())
        .ok()
        .and_then(|s| serde_json::from_str::<Settings>(&s).ok())
        .unwrap_or_default()
}

pub fn save_settings(s: &Settings) -> Result<(), String> {
    let path = settings_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|_| "创建配置目录失败".to_string())?;
    }
    let data = serde_json::to_vec_pretty(s).map_err(|_| "设置序列化失败".to_string())?;
    std::fs::write(&path, data).map_err(|_| "保存设置失败".to_string())
}

/// 与云对账同一个库，避免再引入第二个 SQLite 文件。
pub fn store() -> Result<Connection, String> {
    let conn = Connection::open(crate::ai_db::app_data_dir().join("cloud_reconciliation.db"))
        .map_err(|e| e.to_string())?;
    init(&conn)?;
    Ok(conn)
}

// ═══════════════════════════════════════════════════════
//  L1 探针（§4.3）：只发合成内容，不涉及本机任何流水
// ═══════════════════════════════════════════════════════
pub async fn probe(
    config: &crate::deepseek_client::AIConfig,
    model: &str,
) -> Result<u64, crate::ai_provider::CallFailure> {
    let body = json!({
        "messages":[
            {"role":"system","content":"这是连通性与输出格式检查，不涉及任何真实业务数据。"},
            {"role":"user","content":"只输出 JSON：{\"ok\":true}"}
        ],
        "temperature":0,"max_tokens":32
    });
    let (value, ms) = crate::ai_provider::chat_single(config, model, body, 45).await?;
    let text = value["choices"][0]["message"]["content"].as_str().unwrap_or("");
    if text.trim().is_empty() {
        return Err(crate::ai_provider::CallFailure::new("端点返回空内容"));
    }
    Ok(ms)
}

// ═══════════════════════════════════════════════════════
//  L2 财务合成盲测（§4.3）：全部为虚构数据，有真值
// ═══════════════════════════════════════════════════════
struct Case {
    name: &'static str,
    book: Value,
    bank: Value,
    /// 真值：每组的 (账簿ID, 银行ID)。空表示应当没有任何匹配。
    truth: Vec<(Vec<&'static str>, Vec<&'static str>)>,
}

fn row(id: &str, date: &str, amount: &str, direction: &str, summary: &str, counterparty: &str) -> Value {
    json!({"id":id,"date":date,"amount":amount,"direction":direction,"summary":summary,"counterparty":counterparty})
}

/// 7 个合成场景覆盖：1:1、1:N、N:1、N:M、跨期、同额不同主体、方向相反（退款）。
fn blind_cases() -> Vec<Case> {
    vec![
        Case {
            name: "C1_one_to_one",
            book: json!([row("K000001", "2026-03-05", "12000.00", "out", "支付苏州鑫瑞机械货款", "苏州鑫瑞机械有限公司")]),
            bank: json!([row("B000001", "2026-03-06", "12000.00", "out", "转账 苏州鑫瑞机械", "苏州鑫瑞机械有限公司")]),
            truth: vec![(vec!["K000001"], vec!["B000001"])],
        },
        Case {
            name: "C2_one_bank_two_book",
            book: json!([
                row("K000001", "2026-04-10", "8000.00", "out", "支付南京安泰运费", "南京安泰物流有限公司"),
                row("K000002", "2026-04-10", "4000.00", "out", "支付南京安泰仓储费", "南京安泰物流有限公司")
            ]),
            bank: json!([row("B000001", "2026-04-11", "12000.00", "out", "转账 南京安泰物流", "南京安泰物流有限公司")]),
            truth: vec![(vec!["K000001", "K000002"], vec!["B000001"])],
        },
        Case {
            name: "C3_two_bank_one_book",
            book: json!([row("K000001", "2026-05-08", "20000.00", "out", "支付无锡恒川设备款", "无锡恒川智能装备有限公司")]),
            bank: json!([
                row("B000001", "2026-05-09", "15000.00", "out", "转账 无锡恒川", "无锡恒川智能装备有限公司"),
                row("B000002", "2026-05-09", "5000.00", "out", "转账 无锡恒川", "无锡恒川智能装备有限公司")
            ]),
            truth: vec![(vec!["K000001"], vec!["B000001", "B000002"])],
        },
        Case {
            name: "C4_separate_groups_in_one_case",
            book: json!([
                row("K000001", "2026-06-03", "6600.00", "out", "支付常州盛达包装款", "常州盛达包装有限公司"),
                row("K000002", "2026-06-04", "3100.00", "out", "支付常州盛达印刷费", "常州盛达包装有限公司")
            ]),
            bank: json!([
                row("B000001", "2026-06-05", "6600.00", "out", "转账 常州盛达包装", "常州盛达包装有限公司"),
                row("B000002", "2026-06-05", "3100.00", "out", "转账 常州盛达包装", "常州盛达包装有限公司")
            ]),
            truth: vec![
                (vec!["K000001"], vec!["B000001"]),
                (vec!["K000002"], vec!["B000002"]),
            ],
        },
        Case {
            name: "C5_cross_period",
            book: json!([row("K000001", "2026-02-26", "45000.00", "out", "预付泰州远洋模具款", "泰州远洋模具有限公司")]),
            bank: json!([row("B000001", "2026-04-02", "45000.00", "out", "转账 泰州远洋模具", "泰州远洋模具有限公司")]),
            truth: vec![(vec!["K000001"], vec!["B000001"])],
        },
        Case {
            // 同额不同业务：必须不配对（防止"只对金额"的假阳性）
            name: "C6_same_amount_unrelated",
            book: json!([row("K000001", "2026-07-16", "9800.00", "out", "支付员工差旅报销", "李明")]),
            bank: json!([row("B000001", "2026-07-17", "9800.00", "out", "转账 苏州市政工程管理处 保证金", "苏州市政工程管理处")]),
            truth: vec![],
        },
        Case {
            // 方向相反：一笔收款一笔付款，不得互相冲抵
            name: "C7_opposite_direction",
            book: json!([row("K000001", "2026-08-01", "5200.00", "in", "收到昆山客户退货退款", "昆山华翔电子有限公司")]),
            bank: json!([row("B000001", "2026-08-02", "5200.00", "out", "转账 昆山华翔电子 付款", "昆山华翔电子有限公司")]),
            truth: vec![],
        },
    ]
}

fn blind_prompt(c: &Case) -> Value {
    json!({
        "messages":[
            {"role":"system","content":"你是银行流水与企业账簿的核对助手。数据全部为虚构样例。"},
            {"role":"user","content":format!(
                "book（企业账簿）={}\nbank（银行流水）={}\n\n规则：金额有方向，out 只能对 out，in 只能对 in；允许 1:1、1:N、N:1、N:M；金额合计必须相等；仅金额相同但主体或业务不同不得配对。\n只输出 JSON：{{\"groups\":[{{\"book_ids\":[\"K...\"],\"bank_ids\":[\"B...\"],\"reason\":\"简短依据\"}}]}}，无匹配则 groups 为空数组。不要输出任何解释文字。",
                c.book, c.bank
            )}
        ],
        "temperature":0,"max_tokens":600
    })
}

fn parse_groups_strict(text: &str) -> Result<Vec<(Vec<String>, Vec<String>)>, String> {
    let start = text.find('{');
    let end = text.rfind('}');
    let Some(slice) = start.zip(end).map(|(a, b)| &text[a..=b]) else {
        return Err("输出中没有 JSON 对象".into());
    };
    let value: Value = serde_json::from_str(slice).map_err(|e| format!("JSON 解析失败：{e}"))?;
    let Some(groups) = value["groups"].as_array() else {
        return Err("缺少 groups 数组".into());
    };
    let mut out = vec![];
    for g in groups {
        let ids = |key: &str| {
            let mut v: Vec<String> = g[key].as_array().into_iter().flatten()
                .filter_map(|x| x.as_str().map(str::to_string)).collect();
            v.sort();
            v
        };
        let (book, bank) = (ids("book_ids"), ids("bank_ids"));
        if !book.is_empty() && !bank.is_empty() {
            out.push((book, bank));
        }
    }
    Ok(out)
}

/// 宽松解析：仅用于测试断言，生产路径一律用 `parse_groups_strict`。
fn parse_groups(text: &str) -> Vec<(Vec<String>, Vec<String>)> {
    parse_groups_strict(text).unwrap_or_default()
}

/// 单个场景计分：(命中真值组数, 多报组数, 漏报组数, 硬违例)
fn score_case(c: &Case, returned: &[(Vec<String>, Vec<String>)]) -> (usize, usize, usize, Vec<String>) {
    let normalized: Vec<(Vec<String>, Vec<String>)> = c
        .truth
        .iter()
        .map(|(b, k)| {
            let mut bb: Vec<String> = b.iter().map(|s| s.to_string()).collect();
            let mut kk: Vec<String> = k.iter().map(|s| s.to_string()).collect();
            bb.sort();
            kk.sort();
            (bb, kk)
        })
        .collect();
    let hit = normalized.iter().filter(|t| returned.contains(t)).count();
    let fp = returned.iter().filter(|r| !normalized.contains(r)).count();
    (hit, fp, normalized.len().saturating_sub(hit), hard_violations(c, returned))
}

/// V5.1 §3.4 硬规则：金额合计必须相等、方向不得冲突。这些不是"扣分项"，是一票否决——
/// 一个会把收款和付款配在一起的模型，无论 Precision 多高都不能接替真实账套。
fn hard_violations(c: &Case, returned: &[(Vec<String>, Vec<String>)]) -> Vec<String> {
    let rows = |side: &str| -> Vec<(String, i64, String)> {
        let source = if side == "book" { &c.book } else { &c.bank };
        source
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| {
                Some((
                    r["id"].as_str()?.to_string(),
                    (r["amount"].as_str()?.parse::<f64>().ok()? * 100.0).round() as i64,
                    r["direction"].as_str()?.to_string(),
                ))
            })
            .collect()
    };
    let book = rows("book");
    let bank = rows("bank");
    let find = |list: &Vec<(String, i64, String)>, id: &str| list.iter().find(|r| r.0 == id).cloned();
    let mut bad = vec![];
    for (b_ids, k_ids) in returned {
        let mut book_cents = 0i64;
        let mut bank_cents = 0i64;
        let mut book_dir = String::new();
        let mut bank_dir = String::new();
        let mut unknown = false;
        for id in b_ids {
            match find(&book, id) {
                Some((_, cents, dir)) => {
                    book_cents += cents;
                    if book_dir.is_empty() { book_dir = dir; } else if book_dir != dir { bad.push("账簿侧方向互相冲突".into()); }
                }
                None => unknown = true,
            }
        }
        for id in k_ids {
            match find(&bank, id) {
                Some((_, cents, dir)) => {
                    bank_cents += cents;
                    if bank_dir.is_empty() { bank_dir = dir; } else if bank_dir != dir { bad.push("银行侧方向互相冲突".into()); }
                }
                None => unknown = true,
            }
        }
        if unknown {
            bad.push("返回了数据集中不存在的记录 ID".into());
            continue;
        }
        if book_cents != bank_cents {
            bad.push(format!("金额合计不相等：账簿{book_cents}分 ≠ 银行{bank_cents}分"));
        }
        if book_dir != bank_dir {
            bad.push(format!("方向冲突：账簿{book_dir} ≠ 银行{bank_dir}"));
        }
    }
    bad.sort();
    bad.dedup();
    bad
}

pub struct BlindScore {
    /// V5.1 §3.2：未完整跑完时为 `None`（n/a），绝不写成 0 分。
    pub precision: Option<f64>,
    pub recall: Option<f64>,
    pub evaluated: bool,
    /// 真阳性组数（命中真值）。
    pub tp: usize,
    /// 假阳性组数（多报）。
    pub fp: usize,
    /// 假阴性组数（漏报）。
    pub fn_count: usize,
    pub done_cases: Vec<String>,
    /// 逐场景得分（用于断点续测时合并统计）。
    pub case_scores: Vec<CaseScore>,
    pub fp_cases: Vec<String>,
    pub hard_fail_cases: Vec<String>,
    /// 中断原因（限流/网络）。`Some` 表示未跑完，需要后续续测。
    pub interrupted_by: Option<String>,
    pub detail: String,
}

/// 单个场景的计分结果（V5.1 §3.3：断点续测时按场景合并，避免总分失真）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaseScore {
    pub name: String,
    pub tp: usize,
    pub fp: usize,
    pub fn_count: usize,
}

/// L2 单场景最大退避次数。免费配额有限，宁可中断续测，不做无上限重试（§3.3）。
pub const MAX_L2_RETRIES: u32 = 2;
/// 单场景退避基数（秒）与上限（秒）。
const L2_BACKOFF_BASE: u64 = 5;
const L2_BACKOFF_CAP: u64 = 60;

/// 有上限的指数退避 + 抖动。优先尊重服务端 `Retry-After`。
fn backoff_secs(attempt: u32, retry_after: Option<u64>) -> u64 {
    let base = L2_BACKOFF_BASE.saturating_mul(1u64 << attempt.min(4)).min(L2_BACKOFF_CAP);
    let jitter = if attempt == 0 { 0 } else { (attempt as u64 * 7) % 5 };
    retry_after.unwrap_or(base + jitter).min(L2_BACKOFF_CAP)
}

/// L2 盲测：逐场景真实调用候选模型并计分。
/// `previous` 是上次已完成的逐场景得分（V5.1 §3.3 断点续测）：
/// 已完成的场景直接复用其得分（总分不因续测而失真），只补未完成的场景。
/// 遇到不值得重试的失败会带着已完成场景返回，由调用方落库后续测。
pub async fn blind_test(
    config: &crate::deepseek_client::AIConfig,
    model: &str,
    progress: &(dyn Fn(&str) + Sync),
    previous: &[CaseScore],
) -> BlindScore {
    let (mut tp, mut fp, mut fns) = (0usize, 0usize, 0usize);
    let mut fp_cases = vec![];
    let mut hard_fail_cases = vec![];
    let mut done_cases: Vec<String> = vec![];
    let mut case_scores: Vec<CaseScore> = vec![];
    let mut lines = vec![];
    let mut interrupted_by: Option<String> = None;
    for case in blind_cases() {
        if let Some(prev) = previous.iter().find(|c| c.name == case.name) {
            // 复用上次该场景的得分：续测后的总分覆盖全部场景，而不是只有重跑的那几个。
            tp += prev.tp;
            fp += prev.fp;
            fns += prev.fn_count;
            case_scores.push(prev.clone());
            done_cases.push(case.name.to_string());
            lines.push(format!("{}: 复用上次已完成结果", case.name));
            continue;
        }
        progress(&format!("合成盲测 {model} · {}", case.name));
        let mut attempt: u32 = 0;
        // 中断原因必须保留 HTTP 状态与文案：否则无法区分日额度用尽/分钟限流/供应商限流，
        // 冷却时长与状态落库都会算错（V5.1 §3.2）。
        let mut last_error: Option<String> = None;
        let outcome = loop {
            match crate::ai_provider::chat_single(config, model, blind_prompt(&case), 90).await {
                Ok((value, _)) => {
                    let text = value["choices"][0]["message"]["content"].as_str().unwrap_or("");
                    break Some(parse_groups_strict(text).map(|g| (g, text.to_string())));
                }
                Err(failure) => {
                    let kind = classify_throttle(&failure.message);
                    if !failure.retryable() || !kind.worth_retrying() || attempt >= MAX_L2_RETRIES {
                        last_error = Some(failure.message);
                        break None;
                    }
                    let delay = backoff_secs(attempt, failure.retry_after);
                    progress(&format!(
                        "{} 限流（{}），{delay} 秒后第 {} 次重试；已完成场景已保留",
                        case.name,
                        kind.as_str(),
                        attempt + 1
                    ));
                    tokio::time::sleep(std::time::Duration::from_secs(delay)).await;
                    attempt += 1;
                }
            }
        };
        let Some(parsed) = outcome else {
            // 中断：保留已完成场景，不算分、不判负。
            interrupted_by = Some(match last_error {
                Some(error) => format!("{}：{error}", case.name),
                None => format!("{} 未完成", case.name),
            });
            lines.push(format!("{}: 中断，未计分", case.name));
            break;
        };
        match parsed {
            Err(structure_error) => {
                // 输出结构缺陷：硬违例一票否决，且该场景记为已完成（已取得确定结论）。
                hard_fail_cases.push(format!("{}：{structure_error}", case.name));
                fp_cases.push(case.name.to_string());
                case_scores.push(CaseScore { name: case.name.to_string(), tp: 0, fp: 1, fn_count: 0 });
                lines.push(format!("{}: 输出结构不合规（{structure_error}）", case.name));
                done_cases.push(case.name.to_string());
            }
            Ok((returned, _)) => {
                let (hit, extra, missed, hard) = score_case(&case, &returned);
                tp += hit;
                fp += extra;
                fns += missed;
                if extra > 0 {
                    fp_cases.push(case.name.to_string());
                }
                let hard_len = hard.len();
                for h in &hard {
                    hard_fail_cases.push(format!("{}：{h}", case.name));
                }
                lines.push(format!("{}: 命中{hit} 多报{extra} 漏报{missed}{}", case.name,
                    if hard_len == 0 { String::new() } else { format!(" 硬违例{hard_len}") }));
                case_scores.push(CaseScore { name: case.name.to_string(), tp: hit, fp: extra, fn_count: missed });
                done_cases.push(case.name.to_string());
            }
        }
    }
    let evaluated = interrupted_by.is_none() && done_cases.len() >= blind_cases().len();
    let (precision, recall) = if evaluated {
        (
            Some(if tp + fp == 0 { 0.0 } else { tp as f64 / (tp + fp) as f64 }),
            Some(if tp + fns == 0 { 0.0 } else { tp as f64 / (tp + fns) as f64 }),
        )
    } else {
        (None, None)
    };
    BlindScore { precision, recall, evaluated, tp, fp, fn_count: fns, done_cases, case_scores, fp_cases, hard_fail_cases, interrupted_by, detail: lines.join("；") }
}

/// 完整资格流程：L1 → L2 → 判定 → 落库。
/// `previous` 是上次同一模型的条目：用于断点续测（§3.3），只补未完成场景。
/// 任何一步未真正完成都不产生 QUALIFIED；被限流打断记 INCOMPLETE 并保留已完成场景。
pub async fn qualify(
    config: &crate::deepseek_client::AIConfig,
    model: &str,
    progress: &(dyn Fn(&str) + Sync),
    previous: Option<&Entry>,
) -> Entry {
    let mut entry = Entry::new(model, "discovery");
    // 断点续测：沿用上次已完成场景的逐场景得分与判定版本，
    // 测试集/提示/计分规则未变才复用（否则旧结论作废，从头重测）。
    if let Some(prev) = previous {
        if prev.qualification_version == QUALIFICATION_VERSION || prev.l2_case_scores.is_empty() {
            entry.l2_case_scores = prev.l2_case_scores.clone();
            entry.l2_done_cases = prev.l2_done_cases.clone();
        }
    }
    entry.state = PROBING.into();
    entry.last_probe_at = Some(now_iso());
    let probe = probe(config, model).await;
    let (state, note) = after_probe(probe.is_ok(), probe.as_ref().err().map(|e| e.message.as_str()));
    entry.state = state.into();
    entry.note = note;
    entry.probe_ok = probe.is_ok();
    match probe {
        Ok(ms) => {
            entry.p50_ms = ms;
            entry.p95_ms = ms;
        }
        Err(failure) => {
            entry.last_error = Some(failure.message);
            entry.retest_after = Some(cooldown_until(classify_throttle(&entry.last_error.clone().unwrap_or_default()).cooldown_secs()));
            return entry;
        }
    }
    entry.state = QUALIFYING.into();
    let score = blind_test(config, model, progress, &entry.l2_case_scores).await;
    entry.l2_done_cases = score.done_cases.clone();
    entry.l2_case_scores = score.case_scores.clone();
    entry.hard_fail_cases = score.hard_fail_cases.clone();
    if let Some(reason) = score.interrupted_by {
        // V5.1 §3.2：限流/故障中断 → INCOMPLETE，保留已完成场景，不算分。
        let (state, note) = after_blind_interrupt(&reason);
        entry.state = state.into();
        entry.note = format!("{note}；{}", score.detail);
        entry.last_error = Some(reason);
        entry.retest_after = Some(cooldown_until(classify_throttle(&entry.last_error.clone().unwrap_or_default()).cooldown_secs()));
        return entry;
    }
    if !score.evaluated {
        entry.state = QUALIFYING.into();
        entry.note = format!("盲测未跑完全部场景；{}", score.detail);
        return entry;
    }
    entry.l2_evaluated = true;
    entry.precision = score.precision;
    entry.recall = score.recall;
    entry.fp_cases = score.fp_cases;
    if !score.hard_fail_cases.is_empty() {
        // 硬规则一票否决：金额不等、方向冲突、输出结构不可解析。
        entry.state = QUARANTINED.into();
        entry.note = format!("硬规则违例一票否决：{}；{}", score.hard_fail_cases.join("；"), score.detail);
        entry.qualification_version = String::new();
        entry.policy_checked_at = Some(now_iso());
        return entry;
    }
    let (state, note) = verdict(score.precision.unwrap_or(0.0), score.recall.unwrap_or(0.0), true);
    entry.state = state.into();
    entry.note = format!("{note}；{}", score.detail);
    entry.qualification_version = if state == QUALIFIED { QUALIFICATION_VERSION.into() } else { String::new() };
    entry.policy_checked_at = Some(now_iso());
    entry
}

fn cooldown_until(secs: i64) -> String {
    if secs <= 0 {
        return now_iso();
    }
    (chrono::Local::now() + chrono::Duration::seconds(secs)).to_rfc3339()
}

/// 一次刷新最多评测几个候选。免费额度有限，宁可少而准（§4.7）。
pub const REFRESH_BUDGET: usize = 3;
/// 银行云端一层的典型上下文需求（与 DEEPSEEK_CLOUD_PART_BYTES 同量级）。
const ADMISSION_TOKENS: usize = 60_000;
const REQUIRED_PARAMS: [&str; 4] = ["tools", "tool_choice", "temperature", "max_tokens"];

/// 目录发现 + 资格测试。`force=true` 时忽略每日窗口（用户点"立即检测"）。
pub async fn refresh(
    config: &crate::deepseek_client::AIConfig,
    force: bool,
    progress: &(dyn Fn(&str) + Sync),
) -> Result<Value, String> {
    let mut settings = load_settings();
    if !settings.auto_discover && !force {
        return Ok(json!({"skipped":true,"reason":"自动发现已关闭"}));
    }
    if !force && !needs_refresh(settings.last_refresh.as_deref()) {
        return Ok(json!({"skipped":true,"reason":"今日已刷新，避免消耗免费额度"}));
    }
    let catalog = crate::ai_provider::catalog_snapshot(config).await?;
    let conn = store()?;
    let known = load(&conn)?;
    let candidates = discover(&catalog, &REQUIRED_PARAMS, ADMISSION_TOKENS)
        .into_iter()
        .filter(|id| !crate::ai_provider::FREE_PRIORITY.contains(&id.as_str()))
        .filter(|id| {
            known.iter().find(|e| &e.model_id == id).map_or(true, |e| {
                // 已退役的不再打扰；已合格的按每日窗口复测；其余允许重测
                e.state != RETIRED
            })
        })
        .take(REFRESH_BUDGET)
        .collect::<Vec<_>>();
    let mut tested = vec![];
    for model in &candidates {
        progress(&format!("候选 {model} 开始 L1 探针"));
        // 断点续测：INCOMPLETE 的候选优先补未完成场景，不从头再烧一遍额度。
        let previous = known.iter().find(|e| &e.model_id == model);
        let entry = qualify(config, model, progress, previous).await;
        save(&conn, &entry)?;
        tested.push(json!({
            "model_id":entry.model_id,"state":entry.state,
            "precision":entry.precision_label(),"recall":entry.recall_label(),
                "evaluated":entry.l2_evaluated,"done_cases":entry.l2_done_cases,
                "case_scores":entry.l2_case_scores,
                "hard_fail_cases":entry.hard_fail_cases,
                "note":entry.note,"last_error":entry.last_error
        }));
        progress(&format!("候选 {model} 结论：{}", entry.state));
    }
    settings.last_refresh = Some(now_iso());
    settings.last_detail = format!("本轮评测 {} 个候选，L0 通过 {} 个", tested.len(), candidates.len());
    save_settings(&settings)?;
    let mut snap = snapshot(&conn)?;
    snap["tested"] = json!(tested);
    snap["catalog_candidates"] = json!(candidates);
    snap["auto_discover"] = json!(settings.auto_discover);
    snap["auto_follow"] = json!(settings.auto_follow);
    snap["last_refresh"] = json!(settings.last_refresh);
    crate::ai_provider::invalidate_dynamic_pool();
    snap["fallback_pool"] = json!(crate::ai_provider::dynamic_pool());
    Ok(snap)
}

/// 对外快照：给 UI 与任务快照用，绝不包含密钥或真实流水。
pub fn snapshot(conn: &Connection) -> Result<Value, String> {
    let entries = load(conn)?;
    let qualified = qualified(conn)?;
    let active: Vec<Value> = entries
        .iter()
        .filter(|e| e.state != RETIRED)
        .map(|e| {
            json!({
                "model_id": e.model_id,
                "state": e.state,
                "source": e.source,
                "price_checked_at": e.price_checked_at,
                "qualification_version": e.qualification_version,
                // V5.1 §3.2：未跑完显示 n/a，不显示 0.00
                "precision": e.precision_label(),
                "recall": e.recall_label(),
                "evaluated": e.l2_evaluated,
                "done_cases": e.l2_done_cases,
                "case_scores": e.l2_case_scores,
                "hard_fail_cases": e.hard_fail_cases,
                "fp_cases": e.fp_cases,
                "p50_ms": e.p50_ms,
                "last_error": e.last_error,
                "note": e.note
            })
        })
        .collect();
    Ok(json!({
        "qualification_version": QUALIFICATION_VERSION,
        "min_precision": MIN_PRECISION,
        "min_recall": MIN_RECALL,
        "required": crate::ai_provider::FREE_PRIORITY.map(str::to_string).to_vec(),
        "qualified": qualified,
        "entries": active,
        "qualified_label": QUALIFIED_LABEL
    }))
}

/// V5.1 §3.4：7 个微型样本的结论只到这个程度，不宣称生产级可靠。
pub const QUALIFIED_LABEL: &str = "合格候补（小样本；接管仍执行本地校验，失败可回退主备）";

// ═══════════════════════════════════════════════════════
//  Tauri 命令（§11：UI 只增必要入口）
// ═══════════════════════════════════════════════════════
/// 当前合格池状态：主备顺序、候补清单、每个候选的判定依据。
#[tauri::command]
pub fn ai_free_pool_status() -> Result<Value, String> {
    let conn = store()?;
    let mut snap = snapshot(&conn)?;
    let settings = load_settings();
    snap["auto_discover"] = json!(settings.auto_discover);
    snap["auto_follow"] = json!(settings.auto_follow);
    snap["last_refresh"] = json!(settings.last_refresh);
    snap["last_detail"] = json!(settings.last_detail);
    // 与真实发送序列保持一致，避免"界面显示会用但实际不用"的误读。
    snap["fallback_pool"] = json!(crate::ai_provider::dynamic_pool());
    Ok(snap)
}

/// 两个开关：默认开启，可独立关闭。关闭自动接替后，合格池不再进入发送序列。
#[tauri::command]
pub fn ai_free_pool_configure(auto_discover: Option<bool>, auto_follow: Option<bool>) -> Result<Value, String> {
    let mut settings = load_settings();
    if let Some(v) = auto_discover {
        settings.auto_discover = v;
    }
    if let Some(v) = auto_follow {
        settings.auto_follow = v;
    }
    save_settings(&settings)?;
    ai_free_pool_status()
}

/// 目录发现 + L1/L2 资格测试。`force=true` 即"立即检测免费候补"。
#[tauri::command]
pub async fn ai_free_pool_refresh(app: tauri::AppHandle, force: Option<bool>) -> Result<Value, String> {
    use tauri::Emitter;
    let config = crate::deepseek_client::load_ai_config();
    if config.provider != "openrouter" {
        return Err("免费候补检测只用于 OpenRouter；当前为 DeepSeek 收费模式".into());
    }
    if config.api_key.trim().is_empty() {
        return Err("请先配置 OpenRouter API Key".into());
    }
    let progress = move |message: &str| {
        let _ = app.emit("ai-free-pool-progress", json!({ "message": message }));
    };
    refresh(&config, force.unwrap_or(false), &progress).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str) -> Value {
        json!({
            "id": id,
            "context_length": 1_000_000,
            "pricing": {"prompt":"0","completion":"0","request":"0","image":"0"},
            "architecture": {"output_modalities":["text"]},
            "supported_parameters": ["tools","tool_choice","response_format","temperature","max_tokens"]
        })
    }
    const REQ: [&str; 5] = ["tools", "tool_choice", "response_format", "temperature", "max_tokens"];

    #[test]
    fn static_admission_rejects_everything_that_is_not_provably_free() {
        assert!(static_admission(&model("vendor/x:free"), &REQ, 10_000).is_ok());
        let mut paid = model("vendor/x:free");
        paid["pricing"]["completion"] = json!("0.000002");
        assert!(static_admission(&paid, &REQ, 10_000).is_err(), "改收费必须拒绝");

        let mut surcharge = model("vendor/x:free");
        surcharge["pricing"]["request"] = json!("0.0001");
        assert!(static_admission(&surcharge, &REQ, 10_000).is_err(), "附加请求费必须拒绝");

        let mut unknown = model("vendor/x:free");
        unknown["pricing"] = json!({});
        assert!(static_admission(&unknown, &REQ, 10_000).is_err(), "价格未知必须拒绝");

        assert!(static_admission(&model("vendor/x"), &REQ, 10_000).is_err(), "非 :free 必须拒绝");
        assert!(static_admission(&model("deepseek/deepseek-flash:free"), &REQ, 10_000).is_err(), "DeepSeek 不得入池");
        assert!(static_admission(&model("vendor/embed-3:free"), &REQ, 10_000).is_err(), "非对话模型必须拒绝");

        let mut small = model("vendor/x:free");
        small["context_length"] = json!(1000);
        assert!(static_admission(&small, &REQ, 10_000).is_err(), "容量不足必须拒绝");

        let mut no_tools = model("vendor/x:free");
        no_tools["supported_parameters"] = json!(["temperature"]);
        assert!(static_admission(&no_tools, &REQ, 10_000).is_err(), "缺少工具能力必须拒绝");

        let mut no_text = model("vendor/x:free");
        no_text["architecture"]["output_modalities"] = json!(["image"]);
        assert!(static_admission(&no_text, &REQ, 10_000).is_err(), "非文本输出必须拒绝");
    }

    #[test]
    fn discover_returns_only_static_candidates_in_stable_order() {
        let catalog = json!({"data":[
            model("b/second:free"),
            model("a/first:free"),
            {"id":"c/paid","pricing":{"prompt":"0.1","completion":"0.1"}},
            model("d/dup:free"),
            model("d/dup:free")
        ]});
        assert_eq!(discover(&catalog, &REQ, 10_000), vec!["a/first:free", "b/second:free", "d/dup:free"]);
    }

    #[test]
    fn verdict_never_marks_untested_or_weak_models_as_qualified() {
        assert_eq!(verdict(0.99, 0.99, false).0, QUALIFYING);
        assert_eq!(verdict(0.99, 0.90, true).0, QUALIFIED);
        assert_eq!(verdict(0.94, 1.0, true).0, QUARANTINED);
        assert_eq!(verdict(1.0, 0.89, true).0, QUARANTINED);
        // 门槛不能悄悄放宽
        assert!(MIN_PRECISION >= 0.95);
        assert!(MIN_RECALL >= 0.90);
    }

    #[test]
    fn probe_failures_map_to_recoverable_states() {
        assert_eq!(after_probe(true, None).0, QUALIFYING);
        assert_eq!(after_probe(false, Some("HTTP 404 not found")).0, RETIRED);
        assert_eq!(after_probe(false, Some("HTTP 429 rate limited")).0, COOLDOWN);
        assert_eq!(after_probe(false, Some("HTTP 503 unavailable")).0, COOLDOWN);
        assert_eq!(after_probe(false, Some("网络连接失败")).0, QUARANTINED);
    }

    #[test]
    fn pool_round_trip_and_qualified_ordering() {
        let conn = Connection::open_in_memory().unwrap();
        init(&conn).unwrap();
        let mut strong = Entry::new("vendor/strong:free", "models/user");
        strong.state = QUALIFIED.into();
        strong.qualification_version = QUALIFICATION_VERSION.into();
        strong.l2_evaluated = true;
        strong.precision = Some(1.0);
        strong.recall = Some(1.0);
        strong.p50_ms = 900;
        let mut weak = Entry::new("vendor/weak:free", "models/user");
        weak.state = QUALIFIED.into();
        weak.qualification_version = QUALIFICATION_VERSION.into();
        weak.l2_evaluated = true;
        weak.precision = Some(0.95);
        weak.recall = Some(0.90);
        weak.p50_ms = 300;
        let mut stale = Entry::new("vendor/stale:free", "models/user");
        stale.state = QUALIFIED.into();
        stale.qualification_version = "v4.0-old".into();
        stale.precision = Some(1.0);
        stale.recall = Some(1.0);
        // V5.1 §3.2：状态写着 QUALIFIED 但盲测没跑完（例如被 429 打断），不得入池。
        let mut interrupted = Entry::new("vendor/interrupted:free", "models/user");
        interrupted.state = QUALIFIED.into();
        interrupted.qualification_version = QUALIFICATION_VERSION.into();
        interrupted.precision = Some(1.0);
        interrupted.recall = Some(1.0);
        interrupted.last_error = Some("HTTP 429".into());
        // V5.1 §3.4：有硬规则违例的一票否决，不看 Precision。
        let mut hardfail = Entry::new("vendor/hardfail:free", "models/user");
        hardfail.state = QUALIFIED.into();
        hardfail.qualification_version = QUALIFICATION_VERSION.into();
        hardfail.l2_evaluated = true;
        hardfail.precision = Some(1.0);
        hardfail.recall = Some(1.0);
        hardfail.hard_fail_cases = vec!["C7_opposite_direction：方向冲突".into()];
        let untested = Entry::new("vendor/new:free", "models/user");
        for e in [&strong, &weak, &stale, &interrupted, &hardfail, &untested] {
            save(&conn, e).unwrap();
        }
        // 旧版本结论失效、未测/中断/硬违例条目都不得自动接替。
        assert_eq!(qualified(&conn).unwrap(), vec!["vendor/strong:free", "vendor/weak:free"]);
        let snap = snapshot(&conn).unwrap();
        assert_eq!(snap["qualified"].as_array().unwrap().len(), 2);
        assert!(snap["entries"].as_array().unwrap().iter().all(|e| e.get("api_key").is_none()));
        // 429 中断的条目展示为 n/a，而不是 0.00
        let shown = snap["entries"].as_array().unwrap().iter()
            .find(|e| e["model_id"] == "vendor/interrupted:free").unwrap();
        assert_eq!(shown["precision"], json!("n/a"));
        assert_eq!(shown["recall"], json!("n/a"));
        assert_eq!(shown["evaluated"], json!(false));
    }

    #[test]
    fn daily_refresh_window_is_enforced() {
        assert!(needs_refresh(None));
        assert!(!needs_refresh(Some(&now_iso())));
        let old = (chrono::Local::now() - chrono::Duration::seconds(DAILY_REFRESH_SECS + 60)).to_rfc3339();
        assert!(needs_refresh(Some(&old)));
        assert!(needs_refresh(Some("not-a-date")));
    }

    #[test]
    fn blind_cases_are_self_consistent() {
        let cases = blind_cases();
        assert_eq!(cases.len(), 7);
        for c in &cases {
            let book: Vec<String> = c.book.as_array().unwrap().iter().filter_map(|r| r["id"].as_str().map(str::to_string)).collect();
            let bank: Vec<String> = c.bank.as_array().unwrap().iter().filter_map(|r| r["id"].as_str().map(str::to_string)).collect();
            for (b, k) in &c.truth {
                for id in b {
                    assert!(book.contains(&id.to_string()), "{} 真值账簿 id 必须存在", c.name);
                }
                for id in k {
                    assert!(bank.contains(&id.to_string()), "{} 真值银行 id 必须存在", c.name);
                }
            }
            // 真值覆盖不得重复占用同一条记录
            let mut used = vec![];
            for (b, k) in &c.truth {
                for id in b.iter().chain(k.iter()) {
                    assert!(!used.contains(id), "{} 同一条记录被真值重复计入", c.name);
                    used.push(*id);
                }
            }
        }
        // 必须包含"同额不同业务"和"方向相反"两个不得配对的负样例
        assert!(cases.iter().any(|c| c.truth.is_empty()));
    }

    #[test]
    fn parse_groups_ignores_malformed_answers() {
        assert!(parse_groups("模型拒绝了请求").is_empty());
        assert!(parse_groups("{\"groups\":[]}").is_empty());
        // 只有单侧 id 的组不算匹配
        assert!(parse_groups("{\"groups\":[{\"book_ids\":[\"K1\"],\"bank_ids\":[]}]}").is_empty());
        let ok = parse_groups("```json\n{\"groups\":[{\"book_ids\":[\"K2\",\"K1\"],\"bank_ids\":[\"B1\"],\"reason\":\"合计相等\"}]}\n```");
        assert_eq!(ok, vec![(vec!["K1".to_string(), "K2".to_string()], vec!["B1".to_string()])]);
    }

    #[test]
    fn scoring_counts_only_exact_group_matches() {
        let cases = blind_cases();
        let c1 = cases.iter().find(|c| c.name == "C1_one_to_one").unwrap();
        // 完全命中
        assert_eq!(score_case(c1, &[(vec!["K000001".into()], vec!["B000001".into()])]), (1, 0, 0, vec![]));
        // 漏报
        assert_eq!(score_case(c1, &[]), (0, 0, 1, vec![]));
        // 多报（配对错误）既不加命中，也算假阳性
        assert_eq!(score_case(c1, &[(vec!["K000001".into()], vec!["B999999".into()])]), (0, 1, 1, vec!["返回了数据集中不存在的记录 ID".to_string()]));
        let neg = cases.iter().find(|c| c.truth.is_empty()).unwrap();
        // 负样例上任何配对都是假阳性
        assert_eq!(score_case(neg, &[(vec!["K000001".into()], vec!["B000001".into()])]), (0, 1, 0, vec![]));
        assert_eq!(score_case(neg, &[]), (0, 0, 0, vec![]));
    }

    /// 在线验收：只用合成数据调用真实免费端点，验证"发现 → 探针 → 盲测 → 判定"全链路。
    /// 默认 ignored，需要显式运行：cargo test --lib live_free_pool -- --ignored --nocapture
    #[tokio::test]
    #[ignore = "explicit live run against free endpoints, synthetic data only"]
    async fn live_free_pool_discovery_uses_only_synthetic_data() {
        let config = crate::deepseek_client::load_ai_config();
        assert_eq!(config.provider, "openrouter", "在线验收只在免费服务商下执行");
        assert!(!config.api_key.trim().is_empty(), "需要已保存的 OpenRouter Key");
        let snap = refresh(&config, true, &|m| eprintln!("{m}")).await.expect("刷新失败");
        println!("SNAP {}", serde_json::to_string_pretty(&snap).unwrap());
        // 无论是否找到候选，都不允许出现收费模型或 DeepSeek
        for id in snap["qualified"].as_array().unwrap() {
            let id = id.as_str().unwrap();
            assert!(id.ends_with(":free"), "合格池混入非免费模型");
            assert!(!id.to_lowercase().contains("deepseek"), "收费服务混入免费池");
        }
    }

    // ── V5.1 §3.2 / §3.3 / §3.4 新增断言 ──────────────────────────

    #[test]
    fn throttle_kinds_are_separated_not_all_treated_as_short_429() {
        assert_eq!(classify_throttle("HTTP 429: rate limit exceeded"), Throttle::MinuteThrottle);
        assert_eq!(classify_throttle("HTTP 429: daily free quota exhausted"), Throttle::DailyQuota);
        assert_eq!(classify_throttle("HTTP 429: provider is at capacity"), Throttle::ProviderThrottle);
        assert_eq!(classify_throttle("HTTP 403: not available on agentic harnesses"), Throttle::Guardrail);
        assert_eq!(classify_throttle("HTTP 503: upstream overloaded"), Throttle::ProviderThrottle);
        // 冷却时长必须真的不同：日额度不能按 2 分钟重试
        assert!(Throttle::DailyQuota.cooldown_secs() > Throttle::MinuteThrottle.cooldown_secs() * 100);
        // 账户策略与日额度都不做无谓重试
        assert!(!Throttle::DailyQuota.worth_retrying());
        assert!(!Throttle::Guardrail.worth_retrying());
        assert!(Throttle::MinuteThrottle.worth_retrying());
    }

    #[test]
    fn interrupted_blind_test_is_incomplete_not_a_zero_score() {
        // 429 日额度用尽：状态是 INCOMPLETE，文案必须说明"保留已完成场景"
        let (state, note) = after_blind_interrupt("C3_two_bank_one_book 未完成 HTTP 429 daily quota");
        assert_eq!(state, INCOMPLETE);
        assert!(note.contains("保留"), "必须说明已完成场景已保留：{note}");
        // 账户策略：不绕开，直接退役
        let (state, _) = after_blind_interrupt("HTTP 403 guardrail");
        assert_eq!(state, RETIRED);
    }

    #[test]
    fn backoff_is_capped_and_respects_retry_after() {
        assert!(backoff_secs(0, None) < L2_BACKOFF_CAP);
        assert_eq!(backoff_secs(0, Some(30)), 30);
        // 服务端要求更久时仍受上限约束，避免把测试/任务挂死
        assert_eq!(backoff_secs(3, Some(9999)), L2_BACKOFF_CAP);
        // 指数增长但有上限
        assert!(backoff_secs(1, None) > backoff_secs(0, None));
        assert!(backoff_secs(9, None) <= L2_BACKOFF_CAP);
    }

    #[test]
    fn hard_rules_veto_regardless_of_precision() {
        let cases = blind_cases();
        // C1：把不存在的 ID 配进来 → 硬违例
        let c1 = cases.iter().find(|c| c.name == "C1_one_to_one").unwrap();
        let bad_id = score_case(c1, &[(vec!["K000001".into()], vec!["B999999".into()])]).3;
        assert!(!bad_id.is_empty(), "虚构 ID 必须触发硬违例");
        // C7：方向相反还强行配对 → 既是假阳性又是硬违例
        let c7 = cases.iter().find(|c| c.name == "C7_opposite_direction").unwrap();
        let (hit, fp, missed, hard) = score_case(c7, &[(vec!["K000001".into()], vec!["B000001".into()])]);
        assert_eq!((hit, fp, missed), (0, 1, 0));
        assert!(hard.iter().any(|h| h.contains("方向冲突")), "方向冲突必须硬违例：{hard:?}");
        // C2：金额合计不相等（只配一半）→ 硬违例
        let c2 = cases.iter().find(|c| c.name == "C2_one_bank_two_book").unwrap();
        let hard2 = score_case(c2, &[(vec!["K000001".into()], vec!["B000001".into()])]).3;
        assert!(hard2.iter().any(|h| h.contains("金额合计不相等")), "金额不等必须硬违例：{hard2:?}");
        // 正确的 1:N 组合不触发任何硬违例
        let ok = score_case(c2, &[(vec!["K000001".into(), "K000002".into()], vec!["B000001".into()])]).3;
        assert!(ok.is_empty(), "正确组合不应有硬违例：{ok:?}");
    }

    #[test]
    fn output_structure_failure_is_a_hard_fail_not_a_silent_zero() {
        // 完全不是 JSON → 结构缺陷
        assert!(parse_groups_strict("模型拒绝回答").is_err());
        // 有 JSON 但缺 groups → 结构缺陷
        assert!(parse_groups_strict("{\"result\":\"ok\"}").is_err());
        // 合法地返回空 groups（真的没有匹配）→ 不是缺陷
        assert_eq!(parse_groups_strict("{\"groups\":[]}").unwrap().len(), 0);
        // 带代码块的合法输出可以解析
        assert_eq!(parse_groups("```json\n{\"groups\":[{\"book_ids\":[\"K1\"],\"bank_ids\":[\"B1\"]}]}\n```").len(), 1);
    }

    #[test]
    fn qualified_label_never_claims_production_grade() {
        let mut e = Entry::new("vendor/x:free", "models/user");
        e.state = QUALIFIED.into();
        e.qualification_version = QUALIFICATION_VERSION.into();
        e.l2_evaluated = true;
        e.precision = Some(1.0);
        e.recall = Some(1.0);
        let label = e.qualified_label();
        assert!(label.contains("小样本"), "必须限定为小样本：{label}");
        assert!(!label.contains("生产级"), "不得宣称生产级可靠");
        // 未达标的条目没有合格标签
        let mut bad = e.clone();
        bad.precision = Some(0.5);
        assert_eq!(bad.qualified_label(), "");
    }

    #[test]
    fn n_a_scores_are_not_mistaken_for_zero() {
        let mut e = Entry::new("vendor/x:free", "discovery");
        // 429 中断：没跑完就没有分数
        assert_eq!(e.precision_label(), "n/a");
        assert_eq!(e.recall_label(), "n/a");
        assert!(!e.usable(), "n/a 一律不可用");
        e.l2_evaluated = true;
        e.state = QUALIFIED.into();
        e.qualification_version = QUALIFICATION_VERSION.into();
        e.precision = Some(0.0);
        e.recall = Some(0.0);
        // 真正跑完的 0 分要显示 0.000，且不可用
        assert_eq!(e.precision_label(), "0.000");
        assert!(!e.usable(), "0 分不可用");
    }
}

// ═══════════════════════════════════════════════════════
//  V5.1 §3.2 / §3.3 / §6.6：L2 盲测的 mock 端到端
//  （429 中断、逐场景续测、重复运行的 TP/FP/FN 波动）
// ═══════════════════════════════════════════════════════
#[cfg(test)]
mod blind_pipeline_tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    /// mock 端点对某个场景的响应策略。
    #[derive(Clone)]
    enum Reply {
        /// 正常返回该场景的答案。
        Answer(String),
        /// 返回指定 HTTP 状态码的失败。`message` 决定被分类成哪种限流；
        /// `retry_after` 会真正写进 `Retry-After` 响应头，由客户端读取后决定退避。
        Fail { status: u16, message: String, retry_after: Option<u64> },
    }

    /// 可编排的 mock 端点：按请求体里的场景标记路由，而不是按到达顺序。
    /// 这样 429 之后的重试仍然命中同一个场景，不会串到别的场景上。
    struct Script {
        /// 场景标记（出现在请求体里的特征子串）→ 响应策略。
        routes: Mutex<HashMap<&'static str, Reply>>,
        /// 已收到的请求次数。
        hits: AtomicUsize,
        /// 服务端线程停止标志（避免测试结束时等待满 60 秒）。
        stop: Arc<AtomicBool>,
    }

    impl Script {
        fn new() -> Arc<Script> {
            Arc::new(Script {
                routes: Mutex::new(HashMap::new()),
                hits: AtomicUsize::new(0),
                stop: Arc::new(AtomicBool::new(false)),
            })
        }

        fn route(self: &Arc<Self>, marker: &'static str, reply: Reply) {
            self.routes.lock().unwrap().insert(marker, reply);
        }

        /// 启动本地 mock 服务，返回 base_url 与后台线程句柄。
        fn start(self: &Arc<Self>) -> (String, std::thread::JoinHandle<()>) {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let script = self.clone();
            let handle = std::thread::spawn(move || {
                listener.set_nonblocking(true).expect("nonblocking");
                while !script.stop.load(Ordering::SeqCst) {
                    let Ok((mut stream, _)) = listener.accept() else {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                        continue;
                    };
                    stream.set_nonblocking(false).expect("blocking");
                    stream.set_read_timeout(Some(std::time::Duration::from_secs(10))).ok();
                    let body = read_http_body(&mut stream);
                    script.hits.fetch_add(1, Ordering::SeqCst);
                    // 按请求体里的场景标记路由。
                    let routes = script.routes.lock().unwrap();
                    let hit = routes.iter().find(|(marker, _)| body.contains(**marker)).map(|(_, r)| r.clone());
                    drop(routes);
                    let (status, retry_after, payload) = match hit {
                        Some(Reply::Answer(content)) => (
                            200u16,
                            None,
                            json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":content}}]}).to_string(),
                        ),
                        Some(Reply::Fail { status, message, retry_after }) => {
                            (status, retry_after, json!({"error":{"message":message}}).to_string())
                        }
                        None => (500u16, None, json!({"error":{"message":"未编排的场景"}}).to_string()),
                    };
                    let reason = match status {
                        200 => "OK",
                        429 => "Too Many Requests",
                        403 => "Forbidden",
                        503 => "Service Unavailable",
                        _ => "Error",
                    };
                    let mut head = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
                        payload.len()
                    );
                    if let Some(secs) = retry_after {
                        head.push_str(&format!("Retry-After: {secs}\r\n"));
                    }
                    head.push_str("Connection: close\r\n\r\n");
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(payload.as_bytes());
                    let _ = stream.flush();
                }
            });
            (format!("http://127.0.0.1:{port}"), handle)
        }
    }

    /// 读完整 HTTP 请求体：按 Content-Length 读满，避免只读到首包就误判场景。
    fn read_http_body(stream: &mut std::net::TcpStream) -> String {
        let mut raw = Vec::new();
        let mut chunk = [0u8; 8192];
        let mut head_end = None;
        let mut content_length = 0usize;
        loop {
            let Ok(n) = stream.read(&mut chunk) else { break };
            if n == 0 { break; }
            raw.extend_from_slice(&chunk[..n]);
            if head_end.is_none() {
                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    head_end = Some(pos + 4);
                    let head = String::from_utf8_lossy(&raw[..pos]).to_lowercase();
                    content_length = head
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                }
            }
            if let Some(end) = head_end {
                if raw.len() >= end + content_length { break; }
            }
        }
        let start = head_end.unwrap_or(raw.len());
        String::from_utf8_lossy(&raw[start.min(raw.len())..]).to_string()
    }

    fn config_for(base: &str) -> crate::deepseek_client::AIConfig {
        crate::deepseek_client::AIConfig {
            provider: "openrouter".into(),
            api_key: "synthetic-no-secret".into(),
            base_url: base.into(),
            model: crate::ai_provider::DEFAULT_FREE_MODEL.into(),
        }
    }

    /// 每个场景在请求体里的唯一标记（取自该场景的账簿首行日期，避免依赖请求顺序）。
    fn marker_of(case: &Case) -> &'static str {
        let book = case.book.as_array().and_then(|rows| rows.first()).and_then(|r| r["date"].as_str()).unwrap_or("");
        match book {
            "2026-03-05" => "2026-03-05",
            "2026-04-10" => "2026-04-10",
            "2026-05-08" => "2026-05-08",
            "2026-06-03" => "2026-06-03",
            "2026-02-26" => "2026-02-26",
            "2026-07-16" => "2026-07-16",
            "2026-08-01" => "2026-08-01",
            other => panic!("未知场景日期 {other}"),
        }
    }

    /// 每个场景的正确回答（真值即预期组）。
    fn answer_of(case: &Case) -> String {
        let groups: Vec<Value> = case
            .truth
            .iter()
            .map(|(b, k)| json!({"book_ids": b, "bank_ids": k, "reason": "金额与主体一致"}))
            .collect();
        json!({"groups": groups}).to_string()
    }

    /// 全部场景都正常返回正确答案。
    fn perfect_script() -> Arc<Script> {
        let script = Script::new();
        for case in blind_cases() {
            script.route(marker_of(&case), Reply::Answer(answer_of(&case)));
        }
        script
    }

    /// 真值组总数：C1/C2/C3/C5 各 1 组，C4 为 2 组，C6/C7 无真值 → 共 6 组。
    const TRUTH_GROUPS: usize = 6;

    #[tokio::test]
    async fn blind_test_scores_correctly_when_all_cases_answer() {
        let script = perfect_script();
        let (base, handle) = script.start();
        let score = blind_test(&config_for(&base), "vendor/x:free", &|_| {}, &[]).await;
        script.stop.store(true, Ordering::SeqCst);
        let _ = handle.join();
        assert!(score.evaluated, "全部场景完成后应标记为已评测");
        assert_eq!(score.precision, Some(1.0));
        assert_eq!(score.recall, Some(1.0));
        assert_eq!(score.tp, TRUTH_GROUPS);
        assert_eq!(score.fp, 0);
        assert_eq!(score.fn_count, 0);
        assert!(score.hard_fail_cases.is_empty(), "正确答案不应有硬违例：{:?}", score.hard_fail_cases);
        assert_eq!(score.done_cases.len(), blind_cases().len());
        assert_eq!(score.case_scores.len(), blind_cases().len());
        assert!(score.interrupted_by.is_none());
    }

    #[tokio::test]
    async fn blind_test_stops_at_429_and_keeps_finished_cases_for_resume() {
        // 第 3 个场景起持续 429：前两个场景的结果必须保留，后续场景不再请求。
        let script = perfect_script();
        let cases = blind_cases();
        let c3 = cases.iter().find(|c| c.name == "C3_two_bank_one_book").unwrap();
        script.route(
            marker_of(c3),
            Reply::Fail { status: 429, message: "rate limit exceeded".into(), retry_after: Some(0) },
        );
        let (base, handle) = script.start();
        let score = blind_test(&config_for(&base), "vendor/x:free", &|_| {}, &[]).await;
        script.stop.store(true, Ordering::SeqCst);
        let _ = handle.join();
        assert!(!score.evaluated, "被 429 打断不得标记为已评测");
        assert_eq!(score.precision, None, "未跑完必须是 n/a，不能是 0 分");
        assert_eq!(score.recall, None);
        assert!(score.interrupted_by.is_some(), "必须记录中断原因");
        assert!(
            score.interrupted_by.as_deref().unwrap_or("").contains("429"),
            "中断原因必须保留 HTTP 状态：{:?}",
            score.interrupted_by
        );
        assert_eq!(score.done_cases.len(), 2, "已完成场景必须保留：{:?}", score.done_cases);
        assert_eq!(score.case_scores.len(), 2, "逐场景得分必须保留：{:?}", score.case_scores);
        assert_eq!(score.tp, 2, "已完成场景的命中数必须保留");
    }

    #[tokio::test]
    async fn blind_test_resumes_from_the_next_unfinished_case() {
        // 已完成前两个场景，续测时从第三个开始：请求数应等于剩余场景数。
        let script = perfect_script();
        let (base, handle) = script.start();
        let previous = vec![
            CaseScore { name: "C1_one_to_one".into(), tp: 1, fp: 0, fn_count: 0 },
            CaseScore { name: "C2_one_bank_two_book".into(), tp: 1, fp: 0, fn_count: 0 },
        ];
        let score = blind_test(&config_for(&base), "vendor/x:free", &|_| {}, &previous).await;
        script.stop.store(true, Ordering::SeqCst);
        let _ = handle.join();
        assert!(score.evaluated);
        assert_eq!(score.done_cases.len(), blind_cases().len());
        // 续测后总分必须覆盖全部 7 个场景，而不是只有重跑的那 5 个。
        assert_eq!(score.tp, TRUTH_GROUPS, "续测后 TP 应为全部场景命中数之和：{}", score.tp);
        assert_eq!(score.precision, Some(1.0));
        assert_eq!(score.recall, Some(1.0));
        assert_eq!(script.hits.load(Ordering::SeqCst), 5, "续测只应请求剩余 5 个场景");
    }

    #[tokio::test]
    async fn blind_test_does_not_retry_a_daily_quota_exhaustion() {
        // 日额度用尽：一次 429 之后立刻停止，不做退避重试。
        let script = Script::new();
        for case in blind_cases() {
            script.route(
                marker_of(&case),
                Reply::Fail { status: 429, message: "daily free quota exhausted".into(), retry_after: None },
            );
        }
        let (base, handle) = script.start();
        let started = std::time::Instant::now();
        let score = blind_test(&config_for(&base), "vendor/x:free", &|_| {}, &[]).await;
        let elapsed = started.elapsed();
        script.stop.store(true, Ordering::SeqCst);
        let _ = handle.join();
        assert!(!score.evaluated);
        assert_eq!(score.precision, None);
        assert_eq!(script.hits.load(Ordering::SeqCst), 1, "日额度用尽不应反复重试");
        assert!(elapsed.as_secs() < 30, "不应长时间退避：{elapsed:?}");
        // 日额度用尽必须能被识别出来，不能与分钟限流混淆。
        let reason = score.interrupted_by.unwrap_or_default();
        assert_eq!(classify_throttle(&reason), Throttle::DailyQuota, "中断原因分类错误：{reason}");
    }

    #[tokio::test]
    async fn blind_test_does_not_bypass_account_guardrail() {
        // 403 账户策略：不得绕开、不得重试，直接中断并退役。
        let script = Script::new();
        for case in blind_cases() {
            script.route(
                marker_of(&case),
                Reply::Fail { status: 403, message: "not available on agentic harnesses".into(), retry_after: None },
            );
        }
        let (base, handle) = script.start();
        let score = blind_test(&config_for(&base), "vendor/x:free", &|_| {}, &[]).await;
        script.stop.store(true, Ordering::SeqCst);
        let _ = handle.join();
        assert!(!score.evaluated);
        assert_eq!(score.precision, None);
        assert_eq!(script.hits.load(Ordering::SeqCst), 1, "账户策略拦截不得反复重试");
        let reason = score.interrupted_by.unwrap_or_default();
        assert_eq!(classify_throttle(&reason), Throttle::Guardrail, "中断原因分类错误：{reason}");
        let (state, _) = after_blind_interrupt(&reason);
        assert_eq!(state, RETIRED, "账户策略应退役而不是继续消耗额度");
    }

    #[tokio::test]
    async fn minute_throttle_is_retried_with_bounded_backoff_then_interrupted() {
        // 分钟限流：允许有上限的退避重试；用尽后中断，仍保留已完成场景。
        let script = perfect_script();
        let cases = blind_cases();
        let c3 = cases.iter().find(|c| c.name == "C3_two_bank_one_book").unwrap();
        script.route(
            marker_of(c3),
            Reply::Fail { status: 429, message: "rate limit exceeded".into(), retry_after: Some(0) },
        );
        let (base, handle) = script.start();
        let score = blind_test(&config_for(&base), "vendor/x:free", &|_| {}, &[]).await;
        script.stop.store(true, Ordering::SeqCst);
        let _ = handle.join();
        assert!(!score.evaluated);
        assert_eq!(score.precision, None);
        assert_eq!(score.done_cases.len(), 2);
        // C1/C2 各 1 次，C3 为 1 次首发 + MAX_L2_RETRIES 次退避重试。
        assert_eq!(
            script.hits.load(Ordering::SeqCst),
            2 + 1 + MAX_L2_RETRIES as usize,
            "分钟限流应只做有上限的重试"
        );
        let reason = score.interrupted_by.unwrap_or_default();
        assert_eq!(classify_throttle(&reason), Throttle::MinuteThrottle, "中断原因分类错误：{reason}");
    }

    #[tokio::test]
    async fn repeated_runs_of_the_same_standard_answers_produce_identical_scores() {
        // V5.1 §6.6：同一标准答案重复 3 次，TP/FP/FN 与请求数必须完全一致；
        // 耗时属于环境噪声，只统计波动范围，不参与一致性断言。
        let mut scores = vec![];
        let mut latencies = vec![];
        for _ in 0..3 {
            let script = perfect_script();
            let (base, handle) = script.start();
            let started = std::time::Instant::now();
            let score = blind_test(&config_for(&base), "vendor/x:free", &|_| {}, &[]).await;
            latencies.push(started.elapsed().as_millis() as u64);
            script.stop.store(true, Ordering::SeqCst);
            let _ = handle.join();
            scores.push((
                score.tp,
                score.fp,
                score.fn_count,
                score.precision,
                score.recall,
                script.hits.load(Ordering::SeqCst),
            ));
        }
        assert_eq!(scores[0], scores[1]);
        assert_eq!(scores[1], scores[2]);
        assert_eq!(scores[0].0, TRUTH_GROUPS, "真值组应全部命中");
        assert_eq!(scores[0].1, 0);
        assert_eq!(scores[0].2, 0);
        assert_eq!(scores[0].5, 7, "每个场景各请求一次");
        let min = *latencies.iter().min().unwrap();
        let max = *latencies.iter().max().unwrap();
        println!(
            "3 次运行结果 (tp, fp, fn, precision, recall, 请求数): {:?}；耗时 {min}~{max} ms（波动 {} ms）",
            scores[0],
            max - min
        );
    }
}
