//! 历史案例卡结构化 Schema（口令 §4）。
//!
//! 字段清单严格对齐口令 §4 的 30 项。设计要点：
//!
//! 1. **四类信息必须物理分开**，不能只靠提示词约束：
//!    - `SOURCE_TEXT`      文献可定位的直接史料与记载（需真实抓取核验）
//!    - `INTERPRETATION`   从记载作出的解释/推论
//!    - `COUNTERFACTUAL`   反事实假设（历史上没有发生）
//!    - `MODERN_ADVICE`    现代建议（只在现代事实条件下适用）
//!    每个自由文本字段都带 `kind` 标记，前端按 kind 着色，避免读者把推论当史料。
//!
//! 2. **核验状态只能由真实抓取写入**。模型产出的 `quote_verification_state`
//!    一律被强制降级为 `PENDING`（见 `normalize`）。
//!
//! 3. **相似度不得伪造百分比**。`mechanism_similarity` 存的是文字说明，
//!    不是数字打分；任何模型给出的 `similarity_score` 都会被丢弃。

use rusqlite::Connection;
use serde_json::{json, Value};

use super::store::now;
use super::{VERIFY_DEGRADED, VERIFY_NOT_FOUND, VERIFY_PENDING, VERIFY_VERIFIED};

/// 四类信息的种类标记。
pub const KIND_SOURCE: &str = "SOURCE_TEXT";
pub const KIND_INTERPRETATION: &str = "INTERPRETATION";
pub const KIND_COUNTERFACTUAL: &str = "COUNTERFACTUAL";
pub const KIND_MODERN_ADVICE: &str = "MODERN_ADVICE";

/// 口令 §4 全部字段名（顺序与口令一致，用于校验与落库）。
pub const FIELDS: &[&str] = &[
    "case_id",
    "modern_issue_id",
    "title",
    "work_title",
    "volume_or_chapter",
    "characters",
    "event_period",
    "source_url",
    "edition_note",
    "exact_quote",
    "quote_location",
    "retrieval_time",
    "quote_verification_state",
    "historical_context",
    "information_available_at_decision_time",
    "objectives",
    "options_documented",
    "options_inferred",
    "actual_choice",
    "stated_reasons",
    "observed_outcome",
    "explicit_costs",
    "inferred_hidden_costs",
    "alternative_counterfactuals",
    "mechanism_similarity",
    "material_differences",
    "transferable_lessons",
    "warnings",
    "confidence_notes",
    "references",
];

/// 分析性字段 → 信息种类映射。
///
/// 这些字段都是"人写的解释"，不是史料本身，必须与 `exact_quote` 视觉区分。
pub fn field_kind(field: &str) -> &'static str {
    match field {
        "exact_quote" | "historical_context" | "stated_reasons" | "observed_outcome"
        | "explicit_costs" | "volume_or_chapter" | "characters" | "event_period"
        | "information_available_at_decision_time" | "edition_note" => KIND_SOURCE,
        "objectives" | "options_documented" | "options_inferred" | "actual_choice"
        | "inferred_hidden_costs" | "mechanism_similarity" | "material_differences"
        | "transferable_lessons" => KIND_INTERPRETATION,
        "alternative_counterfactuals" => KIND_COUNTERFACTUAL,
        "warnings" | "confidence_notes" => KIND_MODERN_ADVICE,
        _ => KIND_INTERPRETATION,
    }
}

/// 从模型产出构造一张规范化案例卡。
///
/// **强制降级规则**（口令 §3A/§3C）：
/// - 模型声称的核验状态一律丢弃，改为 `PENDING`；
/// - 模型给出的相似度百分比一律丢弃（口径 §4「不能以虚构的相似度百分比冒充实测准确度」）；
/// - `retrieval_time` 为空（还没抓取过）。
pub fn normalize(session_id: &str, raw: &Value) -> Value {
    let mut card = json!({});
    for field in FIELDS {
        let value = raw.get(*field).cloned().unwrap_or(Value::Null);
        let text = match value {
            Value::String(s) => s.trim().to_string(),
            Value::Null => String::new(),
            other => other.to_string(),
        };
        card[*field] = json!(text);
    }
    card["modern_issue_id"] = json!(session_id);
    card["quote_verification_state"] = json!(VERIFY_PENDING);
    card["retrieval_time"] = json!("");
    // 清掉任何模型塞进来的伪相似度字段。
    for bogus in ["similarity_score", "similarity_percent", "match_percent", "confidence_score"] {
        if raw.get(bogus).is_some() {
            card[bogus] = json!(null);
        }
    }
    // 逐字段标注信息种类，供前端区分史料/推论/反事实/建议。
    // 注意：`serde_json::Map` 的 `IndexMut<&str>` 在键不存在时会 panic，
    // 必须用 `insert` 显式写入。
    let mut kinds = serde_json::Map::new();
    for field in FIELDS {
        kinds.insert((*field).to_string(), json!(field_kind(field)));
    }
    card["_field_kinds"] = json!(kinds);
    card
}

/// 校验一张案例卡是否具备"可展示"的最低要求。
///
/// 不满足时返回缺失字段列表 —— 用于把候选标为"待核验"而非直接展示。
pub fn missing_required(card: &Value) -> Vec<&'static str> {
    let mut missing = Vec::new();
    // 展示一张历史卡至少需要：标题、作品、人物/时期、可定位线索。
    for (field, required) in [
        ("title", true),
        ("work_title", true),
        ("characters", false),
        ("event_period", false),
        ("historical_context", false),
        ("objectives", false),
        ("actual_choice", false),
        ("observed_outcome", false),
        ("mechanism_similarity", false),
        ("material_differences", false),
        ("transferable_lessons", false),
    ] {
        let empty = card
            .get(field)
            .and_then(|v| v.as_str())
            .map(|s| s.trim().is_empty())
            .unwrap_or(true);
        if required && empty {
            missing.push(field);
        }
    }
    missing
}

/// 从模型给出的"候选线索"里抽出去检索用的查询串。
///
/// 候选不是证据（口径 §3A）。这里只提取**历史侧**关键词，
/// 绝不能带上用户原始财务/隐私资料（口径 §6「检索查询应默认只包含
/// 历史事件/人物/书名等非敏感词」）。
pub fn search_terms(card: &Value) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    let mut push = |s: &str| {
        let t = s.trim();
        if t.is_empty() || t.len() > 40 {
            return;
        }
        if !terms.iter().any(|x| x == t) {
            terms.push(t.to_string());
        }
    };
    for field in ["work_title", "title", "characters", "volume_or_chapter"] {
        if let Some(s) = card.get(field).and_then(|v| v.as_str()) {
            push(s);
        }
    }
    terms.truncate(6);
    terms
}

// ── 落库 / 读取 ─────────────────────────────────────────────────

/// 保存一张案例卡（幂等：同 case_id 覆盖）。
pub fn save(conn: &Connection, card: &Value) -> Result<(), String> {
    let case_id = card.get("case_id").and_then(|v| v.as_str()).unwrap_or("");
    if case_id.is_empty() {
        return Err("历史案例缺少 case_id".into());
    }
    let get = |k: &str| card.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    conn.execute(
        "INSERT INTO dc_hist_cases(
            case_id, session_id, title, work_title, volume_or_chapter, characters,
            event_period, source_url, edition_note, exact_quote, quote_location,
            retrieval_time, quote_verification_state, historical_context,
            info_at_decision, objectives, options_documented, options_inferred,
            actual_choice, stated_reasons, observed_outcome, explicit_costs,
            inferred_hidden_costs, alternative_counterfactuals, mechanism_similarity,
            material_differences, transferable_lessons, warnings, confidence_notes,
            references_json, field_kinds, payload, created_at, updated_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,
                ?20,?21,?22,?23,?24,?25,?26,?27,?28,?29,?30,?31,?32,?33,?34)
         ON CONFLICT(case_id) DO UPDATE SET
            title=excluded.title, work_title=excluded.work_title,
            volume_or_chapter=excluded.volume_or_chapter, characters=excluded.characters,
            event_period=excluded.event_period, source_url=excluded.source_url,
            edition_note=excluded.edition_note, exact_quote=excluded.exact_quote,
            quote_location=excluded.quote_location, retrieval_time=excluded.retrieval_time,
            quote_verification_state=excluded.quote_verification_state,
            historical_context=excluded.historical_context, info_at_decision=excluded.info_at_decision,
            objectives=excluded.objectives, options_documented=excluded.options_documented,
            options_inferred=excluded.options_inferred, actual_choice=excluded.actual_choice,
            stated_reasons=excluded.stated_reasons, observed_outcome=excluded.observed_outcome,
            explicit_costs=excluded.explicit_costs, inferred_hidden_costs=excluded.inferred_hidden_costs,
            alternative_counterfactuals=excluded.alternative_counterfactuals,
            mechanism_similarity=excluded.mechanism_similarity,
            material_differences=excluded.material_differences,
            transferable_lessons=excluded.transferable_lessons, warnings=excluded.warnings,
            confidence_notes=excluded.confidence_notes, references_json=excluded.references_json,
            field_kinds=excluded.field_kinds, payload=excluded.payload,
            updated_at=excluded.updated_at",
        rusqlite::params![
            case_id,
            get("modern_issue_id"),
            get("title"),
            get("work_title"),
            get("volume_or_chapter"),
            get("characters"),
            get("event_period"),
            get("source_url"),
            get("edition_note"),
            get("exact_quote"),
            get("quote_location"),
            get("retrieval_time"),
            get("quote_verification_state"),
            get("historical_context"),
            get("information_available_at_decision_time"),
            get("objectives"),
            get("options_documented"),
            get("options_inferred"),
            get("actual_choice"),
            get("stated_reasons"),
            get("observed_outcome"),
            get("explicit_costs"),
            get("inferred_hidden_costs"),
            get("alternative_counterfactuals"),
            get("mechanism_similarity"),
            get("material_differences"),
            get("transferable_lessons"),
            get("warnings"),
            get("confidence_notes"),
            serde_json::to_string(&card.get("references").cloned().unwrap_or(json!([])))
                .unwrap_or_else(|_| "[]".into()),
            serde_json::to_string(&card.get("_field_kinds").cloned().unwrap_or(json!({})))
                .unwrap_or_else(|_| "{}".into()),
            serde_json::to_string(card).unwrap_or_else(|_| "{}".into()),
            now(),
            now(),
        ],
    )
    .map_err(|e| format!("保存历史案例失败：{e}"))?;
    Ok(())
}

/// 更新某案例的核验结果（由真实抓取流程调用）。
pub fn update_verification(
    conn: &Connection,
    case_id: &str,
    state: &str,
    source_url: &str,
    quote_location: &str,
    exact_quote: &str,
    retrieval_time: &str,
    edition_note: &str,
) -> Result<(), String> {
    if !matches!(
        state,
        VERIFY_VERIFIED | VERIFY_PENDING | VERIFY_NOT_FOUND | VERIFY_DEGRADED
    ) {
        return Err(format!("非法核验状态：{state}"));
    }
    conn.execute(
        "UPDATE dc_hist_cases SET
            quote_verification_state=?2, source_url=COALESCE(NULLIF(?3,''),source_url),
            quote_location=COALESCE(NULLIF(?4,''),quote_location),
            exact_quote=COALESCE(NULLIF(?5,''),exact_quote),
            retrieval_time=COALESCE(NULLIF(?6,''),retrieval_time),
            edition_note=COALESCE(NULLIF(?7,''),edition_note),
            updated_at=?8
         WHERE case_id=?1",
        rusqlite::params![case_id, state, source_url, quote_location, exact_quote,
                         retrieval_time, edition_note, now()],
    )
    .map_err(|e| format!("更新核验状态失败：{e}"))?;
    Ok(())
}

/// 更新某案例的核验来源信息：两源冲突说明 + 实际命中来源数。
///
/// 冲突说明必须落库 —— 口径 §8 要求"古籍两来源说法冲突"能被检出与追溯，
/// 冲突不能只停留在内存里。
pub fn update_sources(
    conn: &Connection,
    case_id: &str,
    conflict_note: &str,
    sources_count: i64,
) -> Result<(), String> {
    conn.execute(
        "UPDATE dc_hist_cases SET
            conflict_note=COALESCE(NULLIF(?2,''),conflict_note),
            sources_count=?3,
            updated_at=?4
         WHERE case_id=?1",
        rusqlite::params![case_id, conflict_note, sources_count, now()],
    )
    .map_err(|e| format!("更新核验来源信息失败：{e}"))?;
    Ok(())
}

/// 写入委员会审查意见（监察官 / 质疑官 / 议长的结论）。
///
/// **这一列只存审查意见，绝不触碰现代证据的核验状态**（口径 §5：
/// 历史角色不得授予直接修改 `SOURCE_CHECKED` / `CALC_VERIFIED` 的权限）。
pub fn update_review(conn: &Connection, case_id: &str, review_note: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE dc_hist_cases SET review_note=?2, updated_at=?3 WHERE case_id=?1",
        rusqlite::params![case_id, review_note, now()],
    )
    .map_err(|e| format!("写入历史案例审查意见失败：{e}"))?;
    Ok(())
}

/// 列出某会话的全部案例卡。
pub fn list_for_session(conn: &Connection, session_id: &str) -> Result<Vec<Value>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT case_id,title,work_title,volume_or_chapter,characters,event_period,
                    source_url,edition_note,exact_quote,quote_location,retrieval_time,
                    quote_verification_state,historical_context,info_at_decision,objectives,
                    options_documented,options_inferred,actual_choice,stated_reasons,
                    observed_outcome,explicit_costs,inferred_hidden_costs,
                    alternative_counterfactuals,mechanism_similarity,material_differences,
                    transferable_lessons,warnings,confidence_notes,references_json,field_kinds,
                    conflict_note,sources_count,review_note,canon_scope
             FROM dc_hist_cases WHERE session_id=?1 ORDER BY created_at ASC",
        )
        .map_err(|e| format!("读取历史案例失败：{e}"))?;
    let rows = stmt
        .query_map(params![session_id], |r| {
            Ok(json!({
                "case_id": r.get::<_, String>(0)?,
                "title": r.get::<_, String>(1)?,
                "work_title": r.get::<_, String>(2)?,
                "volume_or_chapter": r.get::<_, String>(3)?,
                "characters": r.get::<_, String>(4)?,
                "event_period": r.get::<_, String>(5)?,
                "source_url": r.get::<_, String>(6)?,
                "edition_note": r.get::<_, String>(7)?,
                "exact_quote": r.get::<_, String>(8)?,
                "quote_location": r.get::<_, String>(9)?,
                "retrieval_time": r.get::<_, String>(10)?,
                "quote_verification_state": r.get::<_, String>(11)?,
                "historical_context": r.get::<_, String>(12)?,
                "information_available_at_decision_time": r.get::<_, String>(13)?,
                "objectives": r.get::<_, String>(14)?,
                "options_documented": r.get::<_, String>(15)?,
                "options_inferred": r.get::<_, String>(16)?,
                "actual_choice": r.get::<_, String>(17)?,
                "stated_reasons": r.get::<_, String>(18)?,
                "observed_outcome": r.get::<_, String>(19)?,
                "explicit_costs": r.get::<_, String>(20)?,
                "inferred_hidden_costs": r.get::<_, String>(21)?,
                "alternative_counterfactuals": r.get::<_, String>(22)?,
                "mechanism_similarity": r.get::<_, String>(23)?,
                "material_differences": r.get::<_, String>(24)?,
                "transferable_lessons": r.get::<_, String>(25)?,
                "warnings": r.get::<_, String>(26)?,
                "confidence_notes": r.get::<_, String>(27)?,
                "references": serde_json::from_str::<Value>(&r.get::<_, String>(28)?)
                    .unwrap_or(json!([])),
                "_field_kinds": serde_json::from_str::<Value>(&r.get::<_, String>(29)?)
                    .unwrap_or(json!({})),
                // 审查阶段回填的三列：两源冲突说明、参与核验来源数、委员会审查意见。
                "conflict_note": r.get::<_, String>(30)?,
                "sources_count": r.get::<_, i64>(31)?,
                "review_note": r.get::<_, String>(32)?,
                // V6.8 正典范围：shiji_tongjian（两书史料候选）/ extended（扩展候选）。
                // 旧库里没有该列时按空串处理，前端回退为「未标注」。
                "canon_scope": r.get::<_, Option<String>>(33)?.unwrap_or_default(),
            }))
        })
        .map_err(|e| format!("读取历史案例失败：{e}"))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| format!("读取历史案例失败：{e}"))?);
    }
    Ok(out)
}

use rusqlite::params;

#[cfg(test)]
mod tests {
    use super::*;

    fn raw() -> Value {
        json!({
            "case_id": "hc_1",
            "title": "商鞅变法",
            "work_title": "史记",
            "characters": "商鞅、秦孝公",
            "exact_quote": "治世不一道，便国不法古",
            "quote_verification_state": "VERIFIED",
            "similarity_score": 0.93,
            "objectives": "富国强兵",
            "warnings": "不可照搬法治逻辑",
        })
    }

    #[test]
    fn model_claimed_verification_is_downgraded_to_pending() {
        let card = normalize("sess", &raw());
        assert_eq!(
            card["quote_verification_state"].as_str().unwrap(),
            VERIFY_PENDING,
            "模型自称已核验不得保留"
        );
    }

    #[test]
    fn fabricated_similarity_score_is_dropped() {
        let card = normalize("sess", &raw());
        assert!(
            card.get("similarity_score").is_none() || card["similarity_score"].is_null(),
            "伪造的相似度百分比必须丢弃"
        );
    }

    #[test]
    fn field_kinds_separate_source_from_inference() {
        let card = normalize("sess", &raw());
        let kinds = &card["_field_kinds"];
        assert_eq!(kinds["exact_quote"].as_str().unwrap(), KIND_SOURCE);
        assert_eq!(kinds["mechanism_similarity"].as_str().unwrap(), KIND_INTERPRETATION);
        assert_eq!(kinds["alternative_counterfactuals"].as_str().unwrap(), KIND_COUNTERFACTUAL);
        assert_eq!(kinds["warnings"].as_str().unwrap(), KIND_MODERN_ADVICE);
    }

    #[test]
    fn missing_title_and_work_are_reported() {
        let card = normalize("sess", &json!({ "case_id": "hc_2" }));
        let missing = missing_required(&card);
        assert!(missing.contains(&"title"));
        assert!(missing.contains(&"work_title"));
    }

    #[test]
    fn search_terms_are_history_side_only() {
        let card = normalize("sess", &raw());
        let terms = search_terms(&card);
        assert!(terms.iter().any(|t| t.contains("史记")));
        assert!(!terms.is_empty());
    }
}
