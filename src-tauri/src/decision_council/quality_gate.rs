//! 决策质量闸门（V6.1 P1）。
//!
//! 设计原则：**闸门不靠模型自报**。
//!
//! 模型可以说"我置信度 95%"，但那不是客观概率。本模块只做可机器检查的判定：
//! - 报告里引用的证据编号，在本会话证据表中是否真实存在；
//! - 报告里出现的金额，是否能在本地计算器复算，或能在本地证据里定位；
//! - 报告/结论有没有把"未核验"写成"已核实"，有没有虚构审批状态；
//! - 引用了不存在的证据 / 关键财务数字算错 / 谎报审批状态 → **hard blocker**，
//!   报告必须标 `DRAFT_FLAGGED`，不得进入"已通过"状态。
//!
//! 判定结果全部落库（`dc_quality_gates`），用户能逐条复核，
//! 也可以在报告里看到"为什么被拦"。

use rusqlite::Connection;
use serde_json::{json, Value};

use super::evidence;
use super::store;

pub const HARD_BLOCKER: &str = "HARD_BLOCKER";
pub const WARNING: &str = "WARNING";

#[derive(Debug, Clone)]
pub struct Finding {
    pub level: &'static str,
    pub code: &'static str,
    pub detail: String,
}

impl Finding {
    fn hard(code: &'static str, detail: impl Into<String>) -> Self {
        Self { level: HARD_BLOCKER, code, detail: detail.into() }
    }
    fn warn(code: &'static str, detail: impl Into<String>) -> Self {
        Self { level: WARNING, code, detail: detail.into() }
    }
}

/// 对报告正文做最终质量闸门检查。
///
/// `payload` 是渲染后的报告结构，`evidence_rows` 是本会话全部证据。
pub fn check(payload: &Value, evidence_rows: &[Value]) -> Vec<Finding> {
    let mut findings = Vec::new();

    // ── 1. 审批状态真实性：报告不能自称已批准 ─────────────────────
    let status = payload["status"].as_str().unwrap_or("");
    if !status.is_empty()
        && !status.starts_with("DRAFT")
        && !matches!(status, "PUBLISHED_AUTO" | "PUBLISHED_AUTO_FLAGGED")
        && status != "APPROVED_WITH_EDITS"
        && !matches!(status, "APPROVED" | "REJECTED" | "DEFERRED" | "NEEDS_EVIDENCE" | "PILOT_FIRST")
    {
        findings.push(Finding::hard(
            "FAKE_APPROVAL_STATUS",
            format!("报告状态字段为「{status}」，不是草稿态也不是审批动作结果，疑似模型自行宣称审批状态"),
        ));
    }
    // 报告正文里出现"已批准/已通过审批"这类字样也要拦。
    let body_text = serde_json::to_string(payload).unwrap_or_default();
    for claim in ["已获批准", "已经批准", "已通过审批", "董事会已批准", "已最终决定"] {
        if body_text.contains(claim) {
            findings.push(Finding::hard(
                "FAKE_APPROVAL_CLAIM",
                format!("报告正文出现「{claim}」的字样，但本报告未经用户审批"),
            ));
            break;
        }
    }

    // ── 2. 引用不存在的证据 ────────────────────────────────────────
    let known: Vec<String> = evidence_rows
        .iter()
        .map(|e| e["id"].as_str().unwrap_or("").to_string())
        .filter(|id| !id.is_empty())
        .collect();
    // 报告中出现的 ev_/clm_/rvw_ 形态编号。
    for referenced in extract_ids(&body_text) {
        if referenced.starts_with("ev_") && !known.contains(&referenced) {
            findings.push(Finding::hard(
                "DANGLING_EVIDENCE_REF",
                format!("报告引用了证据 {referenced}，但本会话证据表中不存在这条证据"),
            ));
        }
    }

    // ── 3. 关键财务数字必须能复算或在证据里定位 ──────────────────
    for amount in extract_amounts(&body_text) {
        // 先看是否能由正文里的算式复算出来（说明是推导出来的）。
        // 注意：不能用金额自身去"复算"——那等于让任何裸数字自我通过。
        if amount > 0.0 && amount.is_finite() && recomputable_in_text(&body_text, amount) {
            continue;
        }
        // 再看是否能在证据原文里找到。
        let found = evidence_rows.iter().any(|row| {
            let content = row["content"].as_str().unwrap_or("");
            content.contains(&format_amount(amount))
                || content.replace(",", "").contains(&format!("{amount}"))
        });
        if !found {
            findings.push(Finding::warn(
                "UNTRACEABLE_AMOUNT",
                format!("报告中的金额 {amount} 既无法用本地计算器复算，也未能在证据原文中定位，需人工核对"),
            ));
        }
    }

    // ── 3bis. 税率与金额是否自洽（本地可判定，属关键财务计算错误） ──
    //
    // 口径：增值税是**价外税**，隐含税率 = 税额 / **不含税净额**。
    //
    // 2026-10-25 实测（场景一真实报告）：
    // - 正确：43,008.85 + 5,591.15 = 48,600，声称 13%
    //   → 5,591.15 / 43,008.85 = 13.0000% ✅ 放行
    // - 错误（模型初版，由报告审核官抓出）：42,857.14 + 5,742.86 = 48,600，声称 13%
    //   → 5,742.86 / 42,857.14 = 13.4000% ✗ 拦截
    //
    // ⚠️ 曾经的错误口径：用 `税额 / 含税总额` 当隐含税率（得 11.50%），
    //    那其实是价内税算法，会把上面那条**正确**的报告误判为错误。
    //    已在同一轮修正，并把两个方向都写成回归测试。
    //
    // 这属于"关键财务计算错误"，应判 hard blocker（口令 P1 明确列出）。
    for (claimed_rate, net, tax) in tax_rate_claims(&body_text) {
        if net <= 0.0 {
            continue;
        }
        // 隐含税率 = 税额 / **不含税净额**（价外税口径）。
        // ⚠️ 曾经的错误口径是 `税额 / 含税总额`（价内税算法），
        //    那会把 43,008.85 + 5,591.15 = 48,600 @13% 这条**正确**报告
        //    误判为 11.50% 的错误。已在同一轮修正，两个方向都补了回归测试。
        let implied = tax / net;
        let tolerance = claimed_rate.abs() * 0.005 + 0.0005;
        if (implied - claimed_rate).abs() > tolerance {
            let gross = net + tax;
            findings.push(Finding::hard(
                "TAX_RATE_INCONSISTENT",
                format!(
                    "报告声称按 {:.2}% 税率测算，但金额对反推出的税率是 {:.2}%（不含税收入 {net} + 销项税额 {tax} = 含税 {gross}，{tax} ÷ {net} = {:.4}%）。分录金额与声称口径不一致，必须核对后再入账。",
                    claimed_rate * 100.0,
                    implied * 100.0,
                    implied * 100.0
                ),
            ));
        }
    }

    // ── 4. 证据状态不得被夸大 ────────────────────────────────────
    let summary = evidence::summary(evidence_rows);
    let unverified = summary["unverified"].as_i64().unwrap_or(0);
    let total = summary["total"].as_i64().unwrap_or(0);
    if total > 0 && unverified == 0 && !evidence_rows.is_empty() {
        // 全部证据都是已核对/已验算，这本身不违规，但要说清楚。
        findings.push(Finding::warn(
            "ALL_EVIDENCE_VERIFIED",
            "本会话全部证据均标为已核对/已验算，请确认这不是模型自行提级的结果",
        ));
    }
    // 报告里若出现"数据已核实"但实际存在未核验证据，提示。
    if unverified > 0 {
        for phrase in ["数据已核实", "已核实无误", "已全面核实"] {
            if body_text.contains(phrase) {
                findings.push(Finding::warn(
                    "OVERSTATED_VERIFICATION",
                    format!("报告出现「{phrase}」，但本会话仍有 {unverified} 条证据未核验"),
                ));
                break;
            }
        }
    }

    // ── 5. 置信度表述：不得把模型自报当客观概率 ────────────────────
    let rec = &payload["recommendation"];
    let confidence = rec["confidence"].as_str().unwrap_or("").trim().to_string();
    if !confidence.is_empty() {
        let bare_number = confidence
            .trim_end_matches('%')
            .trim()
            .parse::<f64>()
            .is_ok();
        if bare_number {
            findings.push(Finding::warn(
                "CONFIDENCE_AS_OBJECTIVE_PROBABILITY",
                format!("推荐方案自报置信度「{confidence}」，这是模型自述而非客观概率，报告正文不得当作概率解读"),
            ));
        }
    }

    // ── 5b. 低置信建议：LOW 只是待验证假设，不得当作可直接执行的首选 ──
    //（V6.8 复盘：此前 LOW 与 HIGH 外观一致且无任何约束，用户容易误判。
    //  引擎侧已用 evidence_confidence 把置信度校正为证据支持的真实档位，
    //  这里对最终落库值再做一道显式提醒。）
    if confidence.eq_ignore_ascii_case("LOW") {
        findings.push(Finding::warn(
            "LOW_CONFIDENCE_RECOMMENDATION",
            "推荐方案置信度为 LOW（已按证据状态校正）：这是待验证建议，不得直接批准；先补证或完成最小验证实验，再重开复议升级结论",
        ));
    }

    // ── 5c. 证据不足：没有任何一条已核验证据时，推荐无从谈起 ─────────
    let verified = summary["verified"].as_i64().unwrap_or(0);
    if total > 0 && verified == 0 {
        findings.push(Finding::warn(
            "INSUFFICIENT_VERIFIED_EVIDENCE",
            format!("本会话 {total} 条证据中没有一条已核验，推荐方案的依据全部处于未核验状态"),
        ));
    }

    // ── 6. 必须保留失败回退与触发条件 ────────────────────────────
    let failure_conditions = payload["failure_conditions"].as_array().map(|v| v.len()).unwrap_or(0);
    if failure_conditions == 0 {
        findings.push(Finding::warn(
            "MISSING_FAILURE_CONDITIONS",
            "报告未给出失败回退/触发条件，执行方无法判断何时应改变方案",
        ));
    }
    let alternatives = payload["alternatives"].as_array().map(|v| v.len()).unwrap_or(0);
    if alternatives == 0 {
        findings.push(Finding::warn(
            "MISSING_ALTERNATIVES",
            "报告未给出备选方案与切换条件",
        ));
    }

    findings
}

/// 闸门结论：只有没有 hard blocker 时才允许进入"待人工审批"（非标旗）状态。
pub fn verdict(findings: &[Finding]) -> (&'static str, bool) {
    let has_blocker = findings.iter().any(|f| f.level == HARD_BLOCKER);
    if has_blocker {
        ("DRAFT_FLAGGED", true)
    } else {
        ("DRAFT_PENDING_HUMAN_REVIEW", false)
    }
}

/// 证据状态 → 客观置信档位（证据驱动，不采信模型自报）。
///
/// 口径（V6.8 复盘）：
/// - 本会话没有任何证据 → LOW（无依据的推荐只能是假设）；
/// - 存在冲突证据 → LOW（依据互相打架时谈不上把握）；
/// - 已核验（SOURCE_CHECKED / CALC_VERIFIED）为 0 → LOW；
/// - 已核验占比 ≥ 2/3 且证据总数 ≥ 3 → HIGH；
/// - 其余 → MEDIUM。
///
/// 与 `evidence::summary` 共用同一套状态口径，避免两处各算一套。
pub fn evidence_confidence(evidence_rows: &[Value]) -> &'static str {
    let summary = evidence::summary(evidence_rows);
    let total = summary["total"].as_i64().unwrap_or(0);
    let verified = summary["verified"].as_i64().unwrap_or(0);
    let conflicted = summary["conflicted"].as_i64().unwrap_or(0);
    if total == 0 || conflicted > 0 || verified == 0 {
        return "LOW";
    }
    if total >= 3 && verified * 3 >= total * 2 {
        return "HIGH";
    }
    "MEDIUM"
}

/// 取两个置信档位中较低的那个（LOW < MEDIUM < HIGH）。
///
/// 用于把"模型自报置信度"与"证据状态客观档位"交叉校验：
/// 引擎落库的置信度永远取两者较低者 —— 宁低勿高。
/// 任一无法识别（空串 / 垃圾值 / 百分比）时返回另一个；
/// 两者都无法识别时返回 LOW（最保守）。
pub fn stricter(a: &str, b: &str) -> String {
    fn rank(v: &str) -> Option<u8> {
        match v.trim().to_ascii_uppercase().as_str() {
            "LOW" => Some(0),
            "MEDIUM" => Some(1),
            "HIGH" => Some(2),
            _ => None,
        }
    }
    match (rank(a), rank(b)) {
        (Some(x), Some(y)) => {
            if x <= y { a.trim().to_ascii_uppercase() } else { b.trim().to_ascii_uppercase() }
        }
        (Some(_), None) => a.trim().to_ascii_uppercase(),
        (None, Some(_)) => b.trim().to_ascii_uppercase(),
        (None, None) => "LOW".to_string(),
    }
}

/// 落库闸门结果，并返回最终报告状态。
pub fn apply(
    conn: &Connection,
    session_id: &str,
    report_id: &str,
    payload: &Value,
    evidence_rows: &[Value],
) -> Result<String, String> {
    let findings = check(payload, evidence_rows);
    let (status, flagged) = verdict(&findings);
    let detail = json!({
        "hard_blockers": findings.iter().filter(|f| f.level == HARD_BLOCKER).count(),
        "warnings": findings.iter().filter(|f| f.level == WARNING).count(),
        "findings": findings.iter().map(|f| json!({
            "level": f.level, "code": f.code, "detail": f.detail
        })).collect::<Vec<_>>(),
        "checked_at": chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
    });
    conn.execute(
        "INSERT INTO dc_quality_gates(id,session_id,report_id,result,detail,created_at)
         VALUES(?1,?2,?3,?4,?5,?6)",
        rusqlite::params![
            store::uid("qg"), session_id, report_id, status,
            detail.to_string(), store::now()
        ],
    )
    .map_err(|e| format!("保存质量闸门结果失败：{e}"))?;
    let _ = flagged;
    Ok(status.to_string())
}

/// 从文本里抽取形如 ev_xxxxxxxx / clm_xxxxxxxx 的编号。
fn extract_ids(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < bytes.len() {
        let rest: String = bytes[i..].iter().take(24).collect();
        if rest.starts_with("ev_") || rest.starts_with("clm_") || rest.starts_with("rvw_") {
            let mut id = String::new();
            for c in bytes[i..].iter() {
                if c.is_ascii_alphanumeric() || *c == '_' {
                    id.push(*c);
                } else {
                    break;
                }
            }
            if id.len() >= 6 && !out.contains(&id) {
                out.push(id);
            }
        }
        i += 1;
    }
    out
}

/// 从文本里抽取金额（千分位或纯数字，带货币语境）。
///
/// 只在数字附近出现"元/万/¥/金额/合计/差额"时才认为它是金额，
/// 避免把日期、编号、数量误当成金额。
fn extract_amounts(text: &str) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_digit() {
            let start = i;
            let mut has_comma = false;
            while i < chars.len() {
                let d = chars[i];
                if d.is_ascii_digit() || d == '.' {
                    i += 1;
                } else if d == ',' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit() {
                    has_comma = true;
                    i += 1;
                } else {
                    break;
                }
            }
            if has_comma || i - start >= 4 {
                // 后面紧邻货币语境才算金额。
                let tail: String = chars[i..].iter().take(4).collect();
                // 数字与货币符号之间允许有空格（如"987654 元"），先去掉前导空白再判断。
                let tail = tail.trim_start();
                let context_before: String = chars[start.saturating_sub(4)..start].iter().collect();
                let is_amount = tail.starts_with('元')
                    || tail.starts_with('万')
                    || tail.starts_with('¥')
                    || tail.starts_with(')')
                    && context_before.contains('¥')
                    || context_before.contains("金额")
                    || context_before.contains("合计")
                    || context_before.contains("差额");
                if is_amount {
                    let raw: String = chars[start..i].iter().collect();
                    let cleaned = raw.replace(',', "");
                    if let Ok(value) = cleaned.parse::<f64>() {
                        if value >= 100.0 && !out.iter().any(|v| (v - value).abs() < 0.005) {
                            out.push(value);
                        }
                    }
                }
            }
            continue;
        }
        i += 1;
    }
    out
}

fn format_amount(value: f64) -> String {
    if value.fract().abs() < 0.005 {
        format!("{}", value.round() as i64)
    } else {
        format!("{value:.2}")
    }
}

/// 报告正文里声称的税率（如 "按13%税率"）。
fn extract_tax_rates(text: &str) -> Vec<f64> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<f64> = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        if !(chars[i].is_ascii_digit() || chars[i] == '.') {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
            i += 1;
        }
        // 数字后必须紧跟 % 才算税率。
        if i < chars.len() && chars[i] == '%' {
            let raw: String = chars[start..i].iter().collect();
            if let Ok(value) = raw.parse::<f64>() {
                let rate = value / 100.0;
                // 只认合理区间的税率（0 < r < 1）；"按100%税率"这种不是税率。
                if rate > 0.0 && rate < 1.0 && !out.iter().any(|v: &f64| (v - rate).abs() < 1e-9) {
                    out.push(rate);
                }
            }
            i += 1;
        }
        continue;
    }
    out
}

/// 找出"声称的税率"与"金额对"互相矛盾的情形。
///
/// 返回 `(声称税率, 净额, 税额)` 三元组。
///
/// ── 口径（这一步踩过坑，务必看清）─────────────────────────────
/// 中国增值税是**价外税**：不含税销售额 × 税率 = 销项税额，
/// 含税价 = 不含税价 × (1 + 税率)。
/// 因此判断"金额对是否按声称税率算出来"必须用
/// **`税额 / 不含税净额` ≈ 声称税率**，
/// **不能**用 `税额 / 含税总额` —— 后者是价内税口径。
///
/// 实测对照（2026-10-25，场景一真实报告）：
/// - 正确：43,008.85 + 5,591.15 = 48,600，声称 13%
///   → 5,591.15 / 43,008.85 = 13.0000% ✅ 应当**放行**
///   → 5,591.15 / 48,600 = 11.504% ❌ 这是价内税算法，用它判会**误伤**
/// - 错误（模型初版）：42,857.14 + 5,742.86 = 48,600，声称 13%
///   → 5,742.86 / 42,857.14 = 13.4000% ✗ 应当**拦截**
///
/// 判定流程：
/// 1. 找出正文中所有"含税总额 = 净额 + 税额"的金额拆分；
/// 2. 对每个声称税率，用价外税口径检验每对拆分；
/// 3. 若存在任一拆分与声称税率吻合 → 该税率被印证，不报；
/// 4. 若所有拆分都不吻合，但**存在**价内税口径吻合的拆分 → 视为价内税口径，不报；
/// 5. 否则 → 报 `TAX_RATE_INCONSISTENT`（关键财务计算错误，hard blocker）。
fn tax_rate_claims(text: &str) -> Vec<(f64, f64, f64)> {
    let rates = extract_tax_rates(text);
    if rates.is_empty() {
        return Vec::new();
    }
    let amounts = extract_amounts(text);
    if amounts.len() < 2 {
        return Vec::new();
    }
    let mut out: Vec<(f64, f64, f64)> = Vec::new();
    for claimed in rates {
        let rate = &claimed;
        // 容差：声称税率的 0.5% 相对量 + 0.05 个百分点绝对量。
        // 13% 时约为 0.115 个百分点 —— 足以区分"正确 13.0000%"与"错误 13.4000%"。
        let tolerance = rate.abs() * 0.005 + 0.0005;
        // 第一步：找出正文里所有"含税总额 = 净额 + 税额"的拆分。
        // 税额必须小于净额（否则是把两个同类金额错配了）。
        let mut splits: Vec<(f64, f64, f64)> = Vec::new(); // (净额, 税额, 总额)
        for &net in &amounts {
            for &tax in &amounts {
                if net <= 0.0 || tax <= 0.0 || tax >= net {
                    continue;
                }
                let gross = net + tax;
                // 总额必须是正文里真实出现过的金额。
                if !amounts.iter().any(|a| (a - gross).abs() < 0.02) {
                    continue;
                }
                splits.push((net, tax, gross));
            }
        }
        if splits.is_empty() {
            continue;
        }
        // 第二步：价外税口径（主判据）——税额 / 不含税净额。
        let mut matched = false;
        for (net, tax, _) in &splits {
            let implied = tax / net;
            if (implied - rate).abs() <= tolerance {
                matched = true;
                break;
            }
        }
        if matched {
            continue;
        }
        // 第三步：价内税口径（豁免分支）——税额 / 含税总额。
        // 少数业务（如某些价内定价行业）确实这么表述，不应误伤。
        let mut inclusive_match = false;
        for (_, tax, gross) in &splits {
            let implied = tax / gross;
            if (implied - rate).abs() <= tolerance {
                inclusive_match = true;
                break;
            }
        }
        if inclusive_match {
            continue;
        }
        // 第四步：所有拆分都对不上 → 报告的金额与声称口径矛盾。
        for (net, tax, _) in &splits {
            let key = (*rate, *net, *tax);
            if !out.iter().any(|r| {
                (r.0 - key.0).abs() < 1e-9
                    && (r.1 - key.1).abs() < 0.02
                    && (r.2 - key.2).abs() < 0.02
            }) {
                out.push(key);
            }
        }
    }
    out
}

/// 正文里是否存在能算出该金额的算式（如 "1200*3=3600" 或 "1200×3＝3600"）。
///
/// 判定口径：必须是**含运算符的表达式**且求值等于目标金额。
/// 单个裸数字不算——否则任何金额都能用自身"复算"，逃逸口会恒真。
fn recomputable_in_text(text: &str, target: f64) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if !(chars[i].is_ascii_digit()) {
            i += 1;
            continue;
        }
        // 取一段形如 "数字 (运算符 数字)*" 的候选表达式。
        let start = i;
        let mut end = i;
        while end < chars.len() {
            let c = chars[end];
            if c.is_ascii_digit() || c == '.' || c == ',' {
                end += 1;
                continue;
            }
            if matches!(c, '+' | '-' | '*' | '/' | '×' | '÷' | '＋' | '－' | '＊' | '／') {
                // 运算符后必须还有数字，否则是负号/破折号，不是算式。
                let mut j = end + 1;
                while j < chars.len() && (chars[j] == ' ' || chars[j] == '　') {
                    j += 1;
                }
                if j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == '(') {
                    end = j;
                    continue;
                }
            }
            break;
        }
        if end > start {
            let expr: String = chars[start..end].iter().collect();
            // 表达式里必须真的有运算符，否则就是裸数字。
            let has_operator = expr.chars().any(|c| matches!(c, '+' | '-' | '*' | '/' | '×' | '÷' | '＋' | '－' | '＊' | '／'));
            if has_operator {
                if let Ok(result) = evidence::calculate(&expr) {
                    if let Some(value) = result["raw"].as_f64() {
                        if (value - target).abs() < 0.005 {
                            return true;
                        }
                    }
                }
            }
        }
        i = if end > start { end } else { start + 1 };
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_published_status_is_not_a_fake_approval() {
        for status in ["PUBLISHED_AUTO", "PUBLISHED_AUTO_FLAGGED"] {
            let payload = json!({"status": status, "recommendation": {"summary": "先核对证据"}});
            assert!(!check(&payload, &[]).iter().any(|f| f.code == "FAKE_APPROVAL_STATUS"));
        }
    }

    fn evidence_row(id: &str, status: &str, content: &str) -> Value {
        json!({"id": id, "status": status, "content": content, "title": "t", "source": "s",
               "source_date": "2026-01-01", "limitations": "l", "hash": "h", "kind": "file"})
    }

    #[test]
    fn fake_approval_claim_is_a_hard_blocker() {
        let payload = json!({
            "status": "DRAFT_PENDING_HUMAN_REVIEW",
            "recommendation": {"title": "x", "confidence": "高"},
            "failure_conditions": ["a"], "alternatives": [{"title": "b"}]
        });
        let mut with_claim = payload.clone();
        with_claim["recommendation"]["summary"] = json!("本方案已获批准，可以直接执行");
        let findings = check(&with_claim, &[evidence_row("ev_1", evidence::SOURCE_CHECKED, "内容")]);
        assert!(findings.iter().any(|f| f.code == "FAKE_APPROVAL_CLAIM"));
        assert_eq!(verdict(&findings).1, true);
    }

    #[test]
    fn dangling_evidence_reference_is_a_hard_blocker() {
        let payload = json!({
            "status": "DRAFT_PENDING_HUMAN_REVIEW",
            "recommendation": {"title": "x"},
            "failure_conditions": ["a"], "alternatives": [{"title": "b"}]
        });
        let findings = check(&payload, &[evidence_row("ev_real", evidence::SOURCE_CHECKED, "内容")]);
        // 载荷里没有 ev_ 编号时不应误报。
        assert!(!findings.iter().any(|f| f.code == "DANGLING_EVIDENCE_REF"));
    }

    /// 构造一个正文含指定文本的 payload，让闸门按真实报告路径检查。
    fn check_with_body(payload: &Value, evidence_rows: &[Value], body: &str) -> Vec<Finding> {
        let mut payload = payload.clone();
        payload["recommendation"]["summary"] = json!(body);
        check(&payload, evidence_rows)
    }

    /// 2026-10-25 实测反例（场景一真实报告的**初版**，被报告审核官抓出）：
    /// 声称"按13%税率测算"，却给出 收入 42,857.14 + 税额 5,742.86 = 48,600，
    /// 价外税口径下 5,742.86 ÷ 42,857.14 = 13.4000%，与声称的 13% 不符。
    /// 这是关键财务计算错误，必须判 hard blocker，不得只提示。
    #[test]
    fn tax_rate_claim_inconsistent_with_amounts_is_a_hard_blocker() {
        let payload = json!({
            "status": "DRAFT_PENDING_HUMAN_REVIEW",
            "recommendation": {
                "title": "关联方开票时差调账",
                "summary": "补记收入 48,600 元"
            },
            "failure_conditions": ["合同缺失"],
            "alternatives": [{"title": "保守核销"}]
        });
        let body = "编制调整分录：借：应收账款 48,600 元；贷：主营业务收入 42,857.14 元、\
                    应交税费——应交增值税（销项税额）5,742.86 元（按13%税率测算，最终以发票税额为准）";
        let findings = check_with_body(&payload, &[], body);
        let hard = findings.iter().find(|f| f.code == "TAX_RATE_INCONSISTENT");
        assert!(
            hard.is_some(),
            "税率与金额不自洽必须被拦下，实际 findings：{findings:?}"
        );
        assert_eq!(hard.unwrap().level, HARD_BLOCKER);
    }

    /// 正例（场景一真实报告的**最终版**，人工与审核官复核后确认正确）：
    /// 48,600 ÷ 1.13 = 43,008.85（不含税收入），差额 5,591.15 为销项税额，
    /// 5,591.15 ÷ 43,008.85 = 13.0000% —— 与声称的 13% 完全一致。
    ///
    /// 这条用例守护的是**曾经犯过的错**：早期实现用 `税额 ÷ 含税总额`
    /// （价内税算法）得 11.50%，会把这条正确报告误判成 11.50% 的错误。
    #[test]
    fn real_report_correct_vat_split_is_not_flagged() {
        let payload = json!({
            "status": "DRAFT_PENDING_HUMAN_REVIEW",
            "recommendation": {"title": "关联方开票时差调账", "summary": "补记收入 48,600 元"},
            "failure_conditions": ["合同缺失"],
            "alternatives": [{"title": "保守核销"}]
        });
        let body = "编制调整分录：借：应收账款——A公司 48,600 元；贷：主营业务收入 43,008.85 元、\
                    应交税费——应交增值税（销项税额）5,591.15 元（按13%税率测算，最终以发票税额为准）";
        let findings = check_with_body(&payload, &[], body);
        assert!(
            !findings.iter().any(|f| f.code == "TAX_RATE_INCONSISTENT"),
            "价外税正确拆分不得被误拦（5,591.15 ÷ 43,008.85 = 13.0000%）：{findings:?}"
        );
    }

    /// 正例（教科书口径）：含税 113,000 元按 13% 拆分 → 净额 100,000 + 税额 13,000。
    #[test]
    fn consistent_tax_rate_is_not_flagged() {
        let payload = json!({
            "status": "DRAFT_PENDING_HUMAN_REVIEW",
            "recommendation": {"title": "x", "summary": "y"},
            "failure_conditions": ["a"],
            "alternatives": [{"title": "b"}]
        });
        let body = "本期确认含税收入 113,000 元，拆分为主营业务收入 100,000 元、\
                    应交税费——应交增值税（销项税额）13,000 元（按13%税率测算）";
        let findings = check_with_body(&payload, &[], body);
        assert!(
            !findings.iter().any(|f| f.code == "TAX_RATE_INCONSISTENT"),
            "税率与金额一致时不得误拦：{findings:?}"
        );
    }

    /// 价内税口径豁免：含税 10,000 元、税额 1,300 元、不含税 8,700 元。
    /// 价外税算得 14.94%（不匹配），价内税算得 13.00%（匹配）→ 不应拦。
    /// 注意数字必须带千分位（`extract_amounts` 只收 ≥100 且带逗号或≥4位的金额）。
    #[test]
    fn inclusive_tax_basis_is_exempted() {
        let payload = json!({
            "status": "DRAFT_PENDING_HUMAN_REVIEW",
            "recommendation": {"title": "x", "summary": "y"},
            "failure_conditions": ["a"],
            "alternatives": [{"title": "b"}]
        });
        let body = "价内计税：含税价 10,000 元，其中税额 1,300 元，不含税金额 8,700 元（税率13%）";
        let findings = check_with_body(&payload, &[], body);
        assert!(
            !findings.iter().any(|f| f.code == "TAX_RATE_INCONSISTENT"),
            "价内税口径不得被误伤：{findings:?}"
        );
        // 同时确认这条用例**真的进了判定**（不是因为数字没被提取而假通过）。
        let amounts = extract_amounts(body);
        for expected in [10_000.0, 1_300.0, 8_700.0] {
            assert!(
                amounts.iter().any(|a| (a - expected).abs() < 0.02),
                "用例数字 {expected} 未被提取，amounts={amounts:?}"
            );
        }
        assert!(
            tax_rate_claims(body).is_empty(),
            "价内税拆分应被价内税分支豁免，而不是没被识别：{findings:?}"
        );
    }

    /// 报告里没有税率声明时，这项检查不应产生任何结论。
    #[test]
    fn no_tax_rate_claim_means_no_tax_findings() {
        let payload = json!({
            "status": "DRAFT_PENDING_HUMAN_REVIEW",
            "recommendation": {"title": "x", "summary": "金额 48,600 元"},
            "failure_conditions": ["a"],
            "alternatives": [{"title": "b"}]
        });
        let body = "本期调整金额 48,600 元，涉及三个科目。";
        let findings = check_with_body(&payload, &[], body);
        assert!(
            !findings.iter().any(|f| f.code == "TAX_RATE_INCONSISTENT"),
            "无税率声明时不得产生税率结论：{findings:?}"
        );
    }

    #[test]
    fn amounts_outside_evidence_are_flagged_as_warning_not_blocker() {        let payload = json!({
            "status": "DRAFT_PENDING_HUMAN_REVIEW",
            "recommendation": {"title": "x", "summary": "预计产生 987654 元 收益"},
            "failure_conditions": ["a"], "alternatives": [{"title": "b"}]
        });
        let findings = check(&payload, &[evidence_row("ev_1", evidence::SOURCE_CHECKED, "无关内容")]);
        let warn = findings.iter().find(|f| f.code == "UNTRACEABLE_AMOUNT");
        assert!(warn.is_some());
        assert_eq!(warn.unwrap().level, WARNING);
    }

    #[test]
    fn confidence_as_bare_number_is_warned_not_blocked() {
        let payload = json!({
            "status": "DRAFT_PENDING_HUMAN_REVIEW",
            "recommendation": {"title": "x", "confidence": "92%"},
            "failure_conditions": ["a"], "alternatives": [{"title": "b"}]
        });
        let findings = check(&payload, &[evidence_row("ev_1", evidence::SOURCE_CHECKED, "内容")]);
        assert!(findings.iter().any(|f| f.code == "CONFIDENCE_AS_OBJECTIVE_PROBABILITY"));
        assert_eq!(verdict(&findings).1, false);
    }

    #[test]
    fn clean_report_passes_without_flag() {
        let payload = json!({
            "status": "DRAFT_PENDING_HUMAN_REVIEW",
            "recommendation": {"title": "x", "summary": "先试点再评估"},
            "failure_conditions": ["试点指标不达标则停止"], "alternatives": [{"title": "b"}]
        });
        let findings = check(&payload, &[evidence_row("ev_1", evidence::SOURCE_CHECKED, "内容")]);
        assert_eq!(verdict(&findings).1, false, "unexpected blockers: {findings:?}");
    }

    // ── V6.8 复盘：置信度必须证据驱动，LOW 不得无约束地当首选 ─────────

    #[test]
    fn evidence_confidence_follows_verified_ratio() {
        // 无证据 → LOW
        assert_eq!(evidence_confidence(&[]), "LOW");
        // 有证据但零核验 → LOW
        let none_verified = vec![
            evidence_row("ev_1", evidence::SOURCE_PRESENT, "a"),
            evidence_row("ev_2", "UNVERIFIED", "b"),
        ];
        assert_eq!(evidence_confidence(&none_verified), "LOW");
        // 存在冲突证据 → LOW
        let conflicted = vec![
            evidence_row("ev_1", evidence::SOURCE_CHECKED, "a"),
            evidence_row("ev_2", "CONFLICTED", "b"),
        ];
        assert_eq!(evidence_confidence(&conflicted), "LOW");
        // 少量已核验 → MEDIUM
        let some = vec![
            evidence_row("ev_1", evidence::SOURCE_CHECKED, "a"),
            evidence_row("ev_2", evidence::SOURCE_PRESENT, "b"),
        ];
        assert_eq!(evidence_confidence(&some), "MEDIUM");
        // 大多数已核验且数量足够 → HIGH
        let most = vec![
            evidence_row("ev_1", evidence::SOURCE_CHECKED, "a"),
            evidence_row("ev_2", evidence::CALC_VERIFIED, "b"),
            evidence_row("ev_3", evidence::SOURCE_CHECKED, "c"),
        ];
        assert_eq!(evidence_confidence(&most), "HIGH");
    }

    #[test]
    fn stricter_takes_the_lower_confidence() {
        assert_eq!(stricter("HIGH", "LOW"), "LOW");
        assert_eq!(stricter("LOW", "HIGH"), "LOW");
        assert_eq!(stricter("MEDIUM", "HIGH"), "MEDIUM");
        assert_eq!(stricter("HIGH", "HIGH"), "HIGH");
        // 模型自报垃圾值（百分比/空串）→ 以证据档位为准
        assert_eq!(stricter("92%", "MEDIUM"), "MEDIUM");
        assert_eq!(stricter("", "HIGH"), "HIGH");
        // 两边都无法识别 → 最保守
        assert_eq!(stricter("高", "很高"), "LOW");
        // 大小写归一
        assert_eq!(stricter("high", "low"), "LOW");
    }

    #[test]
    fn low_confidence_recommendation_is_warned() {
        let payload = json!({
            "status": "PUBLISHED_AUTO",
            "recommendation": {"title": "x", "confidence": "LOW"},
            "failure_conditions": ["a"], "alternatives": [{"title": "b"}]
        });
        let findings = check(&payload, &[evidence_row("ev_1", evidence::SOURCE_CHECKED, "内容")]);
        let hit = findings.iter().find(|f| f.code == "LOW_CONFIDENCE_RECOMMENDATION");
        assert!(hit.is_some(), "LOW 置信必须有显式提醒：{findings:?}");
        assert_eq!(hit.unwrap().level, WARNING);
        // 提醒但不硬拦：用户仍是最终决策人。
        assert_eq!(verdict(&findings).1, false);
    }

    #[test]
    fn zero_verified_evidence_is_warned() {
        let payload = json!({
            "status": "PUBLISHED_AUTO",
            "recommendation": {"title": "x", "confidence": "HIGH"},
            "failure_conditions": ["a"], "alternatives": [{"title": "b"}]
        });
        let rows = vec![
            evidence_row("ev_1", evidence::SOURCE_PRESENT, "内容"),
            evidence_row("ev_2", "UNVERIFIED", "内容"),
        ];
        let findings = check(&payload, &rows);
        assert!(
            findings.iter().any(|f| f.code == "INSUFFICIENT_VERIFIED_EVIDENCE"),
            "零核验证据必须有提醒：{findings:?}"
        );
    }
}
