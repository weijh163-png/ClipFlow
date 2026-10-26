//! 打包历史案例库（V6.8 §3.5 / §6）—— 真实加载、分级使用、可审计。
//!
//! 来源：`GreatXiaoRY/LearnFromHistory-skill` 的 `data/historical_cases.json`，
//! 已在 `resources/skills/SOURCES.md` 记录仓库地址、Commit SHA 与许可证，
//! 并在构建期由 `build.rs` 编译进二进制（不是运行时从 GitHub 下载）。
//!
//! ## 正典边界（硬约束）
//! 口令 §3.5：**只有来源符合且可以核验的案例，才可作为《史记》《资治通鉴》
//! 的已核验材料；其他案例可以作为独立扩展候选，但默认不进入指定两书的正式
//! 史料证据。**
//!
//! 因此本模块做三件事：
//! 1. 按 `source_note` **重算** canon 范围（不信任打包时写死的值，二者必须一致）；
//! 2. `canon_scope = shiji_tongjian` 的案例才允许标为「两书史料候选」；
//! 3. `extended` 案例只能以「扩展候选（非两书史料）」身份出现，
//!    **绝不允许**冒充两书史料。
//!
//! ## 核验状态（诚实约束）
//! 有 `source_note` 不等于已逐字核验。本模块**一律**把 `quote_verification_state`
//! 置为 `PENDING`，只有当 `verify` 模块真实抓取并逐字比对成功后才允许升级。
//! 这里不写原文、不编造篇卷、不伪造链接。

use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::OnceLock;

use super::VERIFY_PENDING;

/// 打包案例库的相对路径（与 `build.rs` 扫描出的键一致）。
pub const LIB_PATH: &str = "history/learn/data/historical_cases.json";

/// 正典范围：来源指向《史记》或《资治通鉴》。
pub const CANON_SHIJI_TONGJIAN: &str = "shiji_tongjian";
/// 正典范围：其他朝代/其他史料，作为扩展候选。
pub const CANON_EXTENDED: &str = "extended";

#[derive(Debug, Clone, Deserialize)]
pub struct Case {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub dynasty: String,
    #[serde(default)]
    pub era: String,
    #[serde(default)]
    pub year_range: String,
    #[serde(default)]
    pub main_figures: Vec<String>,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub situation_tags: Vec<String>,
    #[serde(default)]
    pub decision_maker: String,
    #[serde(default)]
    pub objective: String,
    #[serde(default)]
    pub visible_information: Vec<String>,
    #[serde(default)]
    pub hidden_constraints: Vec<String>,
    #[serde(default)]
    pub options_available: Vec<String>,
    #[serde(default)]
    pub chosen_action: String,
    #[serde(default)]
    pub short_term_outcome: String,
    #[serde(default)]
    pub long_term_outcome: String,
    #[serde(default)]
    pub success_or_failure: String,
    #[serde(default)]
    pub key_reasons: Vec<String>,
    #[serde(default)]
    pub transferable_principles: Vec<String>,
    #[serde(default)]
    pub non_transferable_factors: Vec<String>,
    #[serde(default)]
    pub modern_analogy_keywords: Vec<String>,
    #[serde(default)]
    pub source_note: String,
    #[serde(default)]
    pub canon_scope: String,
}

impl Case {
    /// **重算**正典范围：只认《史记》/《资治通鉴》来源。
    ///
    /// 不信任 JSON 里写死的 `canon_scope`，由来源说明独立推导，
    /// 便于在测试中断言两者必须一致（防止打包时被随意抬升）。
    pub fn derived_scope(&self) -> &'static str {
        let note = &self.source_note;
        if note.contains("史记") || note.contains("资治通鉴") {
            CANON_SHIJI_TONGJIAN
        } else {
            CANON_EXTENDED
        }
    }

    /// 打包值与实际来源是否一致。不一致即为数据缺陷，必须暴露。
    pub fn scope_consistent(&self) -> bool {
        self.canon_scope == self.derived_scope()
    }

    pub fn is_canon(&self) -> bool {
        self.derived_scope() == CANON_SHIJI_TONGJIAN
    }

    /// 事件时期：优先精确年段，其次时代，最后朝代。
    pub fn period(&self) -> String {
        for s in [&self.year_range, &self.era, &self.dynasty] {
            if !s.trim().is_empty() {
                return s.trim().to_string();
            }
        }
        String::new()
    }

    /// 用于与议题匹配的全部关键词。
    pub fn keywords(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        out.extend(self.modern_analogy_keywords.iter().map(|s| s.as_str()));
        out.extend(self.situation_tags.iter().map(|s| s.as_str()));
        out.push(self.title.as_str());
        out
    }
}

static LIB: OnceLock<Vec<Case>> = OnceLock::new();

/// 真实读取打包进二进制的案例库。**读不到就返回空，不伪造。**
pub fn bundled() -> &'static [Case] {
    LIB.get_or_init(|| {
        let Some(text) = crate::decision_council::skill_adapter::loader::get(LIB_PATH) else {
            return Vec::new();
        };
        match serde_json::from_str::<Vec<Case>>(text) {
            Ok(v) => v,
            Err(e) => {
                // 打包资产损坏时宁可空 library，也不能让运行时崩掉或编造内容。
                eprintln!("[history_lens::library] 案例库解析失败：{e}");
                Vec::new()
            }
        }
    })
    .as_slice()
}

/// 仅正典（两书）案例。
pub fn canon_cases() -> Vec<&'static Case> {
    bundled().iter().filter(|c| c.is_canon()).collect()
}

/// 仅扩展候选（非两书史料）。
pub fn extended_cases() -> Vec<&'static Case> {
    bundled().iter().filter(|c| !c.is_canon()).collect()
}

/// 与议题最相关的案例。
///
/// 打分纯本地完成（零网络零额度）：依次看现代类比词、情境标签、标题、
/// 摘要是否出现在议题里。全部 0 分时返回正典优先的前 `limit` 条，
/// 保证「有案例可用」而不是空手进入提示词。
pub fn select(issue: &str, limit: usize) -> Vec<&'static Case> {
    let limit = limit.clamp(1, 8);
    let mut scored: Vec<(&'static Case, usize)> = bundled()
        .iter()
        .map(|c| {
            let mut hits = 0usize;
            for kw in c.keywords() {
                if kw.len() >= 2 && issue.contains(kw) {
                    hits += 1;
                }
            }
            // 关键词较长时权重更高（"奖惩机制"比"改革"更具体）。
            let weight = c
                .keywords()
                .iter()
                .filter(|kw| kw.len() >= 2 && issue.contains(*kw))
                .map(|kw| kw.len())
                .sum::<usize>();
            (c, hits + weight / 4)
        })
        .collect();
    scored.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| b.0.is_canon().cmp(&a.0.is_canon()))
            .then_with(|| a.0.id.cmp(&b.0.id))
    });
    scored.into_iter().take(limit).map(|(c, _)| c).collect()
}

/// 把打包案例转成标准案例卡（供 `schema` 落库与提示词渲染）。
///
/// **诚实约束**：不写原文、不写链接、核验状态恒为 `PENDING`。
pub fn to_card(c: &Case, session_id: &str) -> Value {
    let outcome = if c.long_term_outcome.trim().is_empty() {
        c.short_term_outcome.clone()
    } else if c.short_term_outcome.trim().is_empty() {
        c.long_term_outcome.clone()
    } else {
        format!("短期：{}；长期：{}", c.short_term_outcome, c.long_term_outcome)
    };
    let raw = json!({
        "case_id": format!("lib:{}", c.id),
        "title": c.title,
        "work_title": c.source_note,
        "volume_or_chapter": "",
        "characters": c.main_figures.join("、"),
        "event_period": c.period(),
        "source_url": "",
        "edition_note": format!("{}｜{}", c.dynasty, c.era).trim_matches('｜').to_string(),
        "exact_quote": "",
        "quote_location": c.source_note,
        "historical_context": c.summary,
        "information_available_at_decision_time": c.visible_information.join("；"),
        "objectives": c.objective,
        "options_documented": c.options_available.join("；"),
        "options_inferred": "",
        "actual_choice": c.chosen_action,
        "stated_reasons": c.key_reasons.join("；"),
        "observed_outcome": outcome,
        "explicit_costs": "",
        "inferred_hidden_costs": c.hidden_constraints.join("；"),
        "alternative_counterfactuals": c.options_available.join("；"),
        "mechanism_similarity": "",
        "material_differences": c.non_transferable_factors.join("；"),
        "transferable_lessons": c.transferable_principles.join("；"),
        "warnings": if c.success_or_failure == "failure" { "该案例的结局是失败，重点看代价与触发条件" } else { "" },
        "confidence_notes": format!("结局判定：{}（来源：{}）", c.success_or_failure, c.source_note),
        "references": [],
    });
    let mut card = super::schema::normalize(session_id, &raw);
    card["canon_scope"] = json!(c.derived_scope());
    card["library_id"] = json!(c.id);
    card
}

/// 落库并写入 `canon_scope`。幂等：同 `case_id` 覆盖后补列。
pub fn seed(conn: &Connection, session_id: &str, cases: &[&Case]) -> Result<usize, String> {
    let mut n = 0usize;
    for c in cases {
        let card = to_card(c, session_id);
        super::schema::save(conn, &card)?;
        conn.execute(
            "UPDATE dc_hist_cases SET canon_scope=?2 WHERE case_id=?1",
            rusqlite::params![format!("lib:{}", c.id), c.derived_scope()],
        )
        .map_err(|e| format!("写入 canon_scope 失败：{e}"))?;
        n += 1;
    }
    Ok(n)
}

/// 提示词简报。**必须**区分两书史料与扩展候选，不得混为一谈。
pub fn brief(cases: &[&Case], max_chars: usize) -> String {
    if cases.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "以下是随软件打包的历史案例库条目。请注意正典边界：\n\
         - 标注【两书史料候选】的条目，来源指向《史记》或《资治通鉴》，\
         但**原文尚未逐字核验**，引用时必须说明「待核验」；\n\
         - 标注【扩展候选】的条目来自其他朝代/其他史料，\
         **不得**说成是《史记》或《资治通鉴》的内容。\n\n",
    );
    for c in cases {
        let tag = if c.is_canon() {
            "【两书史料候选】"
        } else {
            "【扩展候选】"
        };
        let block = format!(
            "{tag}《{title}》（{period}｜{source}）\n\
             局面：{summary}\n\
             当时可见：{visible}\n\
             被忽略的约束：{hidden}\n\
             可选方案：{options}\n\
             实际选择：{choice}\n\
             结果：短期{short}；长期{long}\n\
             可迁移：{principles}\n\
             不可迁移：{nontransfer}\n\n",
            title = c.title,
            period = c.period(),
            source = if c.source_note.is_empty() { "来源未标注" } else { &c.source_note },
            summary = c.summary,
            visible = join_or(&c.visible_information, "未记录"),
            hidden = join_or(&c.hidden_constraints, "未记录"),
            options = join_or(&c.options_available, "未记录"),
            choice = or_default(&c.chosen_action, "未记录"),
            short = or_default(&c.short_term_outcome, "未记录"),
            long = or_default(&c.long_term_outcome, "未记录"),
            principles = join_or(&c.transferable_principles, "未记录"),
            nontransfer = join_or(&c.non_transferable_factors, "未记录"),
        );
        if out.len() + block.len() > max_chars && out.len() > 120 {
            out.push_str("（其余案例因长度限制省略，可在报告中查看）\n");
            break;
        }
        out.push_str(&block);
    }
    out
}

fn join_or(v: &[String], fallback: &str) -> String {
    if v.is_empty() {
        fallback.to_string()
    } else {
        v.join("；")
    }
}

fn or_default(s: &str, fallback: &str) -> String {
    if s.trim().is_empty() {
        fallback.to_string()
    } else {
        s.trim().to_string()
    }
}

/// 库中所有案例的核验状态常量（保持与 `schema` 一致，避免误用 `VERIFIED`）。
pub fn pending_state() -> &'static str {
    VERIFY_PENDING
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_library_is_really_loaded() {
        let all = bundled();
        assert_eq!(all.len(), 40, "打包案例库必须是 40 条");
        assert!(all.iter().all(|c| !c.id.is_empty() && !c.title.is_empty()));
    }

    #[test]
    fn canon_scope_matches_real_source_note() {
        let all = bundled();
        assert!(
            all.iter().all(|c| c.scope_consistent()),
            "打包时的 canon_scope 必须能由 source_note 重算出来，不允许抬升"
        );
        let canon = canon_cases();
        assert!(!canon.is_empty(), "至少要有两书史料候选");
        assert!(canon.len() < all.len(), "不能所有案例都算两书史料");
        for c in &canon {
            assert!(
                c.source_note.contains("史记") || c.source_note.contains("资治通鉴"),
                "正典案例的来源必须真的指向两书：{}",
                c.source_note
            );
        }
    }

    #[test]
    fn extended_cases_are_never_marked_as_canon() {
        for c in extended_cases() {
            assert_eq!(c.derived_scope(), CANON_EXTENDED);
            assert!(!c.source_note.contains("史记"));
            assert!(!c.source_note.contains("资治通鉴"));
        }
    }

    #[test]
    fn selection_reacts_to_issue_text() {
        let reform = select("公司要不要做组织改革和制度重构", 3);
        assert!(!reform.is_empty());
        assert!(
            reform.iter().any(|c| c.id.contains("shang-yang") || c.title.contains("变法")),
            "改革议题必须命中变法类案例，实际：{:?}",
            reform.iter().map(|c| &c.title).collect::<Vec<_>>()
        );
    }

    #[test]
    fn selection_never_returns_empty_for_any_issue() {
        for issue in ["要不要换工作", "xyzzy 无意义输入", "税负测算"] {
            assert!(!select(issue, 3).is_empty(), "议题「{issue}」必须有兜底案例");
        }
    }

    #[test]
    fn card_never_claims_verified_and_never_invents_quote() {
        let c = canon_cases().into_iter().next().unwrap();
        let card = to_card(c, "sess-test");
        assert_eq!(card["quote_verification_state"], json!(VERIFY_PENDING));
        assert_eq!(card["exact_quote"], json!(""));
        assert_eq!(card["source_url"], json!(""));
        assert_eq!(card["canon_scope"], json!(CANON_SHIJI_TONGJIAN));
    }

    #[test]
    fn brief_labels_two_scopes_differently() {
        let mut cases: Vec<&Case> = canon_cases().into_iter().take(1).collect();
        cases.extend(extended_cases().into_iter().take(1));
        let text = brief(&cases, 20_000);
        assert!(text.contains("【两书史料候选】"));
        assert!(text.contains("【扩展候选】"));
        assert!(text.contains("不得"), "简报必须写明扩展候选不得冒充两书");
        assert!(text.contains("待核验"));
    }

    #[test]
    fn seed_persists_canon_scope_in_db() {
        let conn = Connection::open_in_memory().unwrap();
        super::super::store::migrate(&conn).unwrap();
        crate::decision_council::dual_lens::migrate(&conn).unwrap();
        let picked = select("组织改革", 4);
        let n = seed(&conn, "sess-seed", &picked).unwrap();
        assert_eq!(n, picked.len());
        for c in &picked {
            let got: String = conn
                .query_row(
                    "SELECT canon_scope FROM dc_hist_cases WHERE case_id=?1",
                    [format!("lib:{}", c.id)],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(got, c.derived_scope());
        }
    }
}
