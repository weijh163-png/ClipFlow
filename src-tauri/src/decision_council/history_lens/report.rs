//! 历史抉择镜鉴的报告章节渲染。
//!
//! 口径 §3 要求：「报告里显示单独的『历史抉择镜鉴』章节」。
//! 本模块只负责把已落库的案例卡渲染成 Markdown 片段，**不参与判定**：
//! - 核验状态完全取自落库字段，渲染层不推断、不升级；
//! - 待核验案例照样展示，但**必须**带上「待核验」字样，不得伪装成史料；
//! - 每张卡强制展示「相似机制 / 关键差异 / 可迁移启发 / 不可套用之处」，
//!   缺一项就显式标注缺项，避免读者把类比当成结论。
//!
//! 本模块与 `runtime` 分开，是为了让报告装配层（`decision_council::render`）
//! 依赖一个**纯函数**模块，不必牵动引擎与网络栈。

use serde_json::Value;

use super::{VERIFY_DEGRADED, VERIFY_NOT_FOUND, VERIFY_VERIFIED};

/// 核验状态 → 人话标签。**降级态必须显式可见**。
pub fn state_label(state: &str) -> &'static str {
    match state {
        VERIFY_VERIFIED => "已核验原文",
        VERIFY_NOT_FOUND => "待核验（未定位到原文）",
        VERIFY_DEGRADED => "未完成原文核对（无联网或来源不可达）",
        _ => "待核验",
    }
}

/// 卡片上逐项展示的字段（标签 → 字段名）。
///
/// 顺序即阅读顺序：定位 → 原文 → 处境 → 机制 → 差异 → 启发 → 警示。
const SHOW_FIELDS: &[(&str, &str)] = &[
    ("原文", "exact_quote"),
    ("出处定位", "quote_location"),
    ("底本说明", "edition_note"),
    ("当时处境", "historical_context"),
    ("当时可知信息", "information_available_at_decision_time"),
    ("当事人目标", "objectives"),
    ("史载选项", "options_documented"),
    ("实际选择", "actual_choice"),
    ("史载理由", "stated_reasons"),
    ("后续结果", "observed_outcome"),
    ("明示代价", "explicit_costs"),
    ("相似机制", "mechanism_similarity"),
    ("关键差异", "material_differences"),
    ("可迁移启发", "transferable_lessons"),
    ("风险与不可套用之处", "warnings"),
    ("置信说明", "confidence_notes"),
];

/// 生成「历史抉择镜鉴」章节的 Markdown 片段。
///
/// 无案例时返回空串 —— 调用方据此**不生成该章节**，避免报告里出现空标题。
pub fn render_markdown(cases: &[Value]) -> String {
    if cases.is_empty() {
        return String::new();
    }
    let mut out = String::from("## 九、历史抉择镜鉴（展开）\n\n");
    out.push_str(
        "> 本节为**历史视角补充**，不是现代事实验证。历史类比不改变任何现代证据的核验状态；\
         以现代事实与可执行约束为准，最终由用户审批。\n\n",
    );

    let mut verified = 0usize;
    let mut pending = 0usize;
    for c in cases {
        match c["quote_verification_state"].as_str().unwrap_or("") {
            VERIFY_VERIFIED => verified += 1,
            _ => pending += 1,
        }
    }
    out.push_str(&format!(
        "共 {} 个历史案例：其中 {} 个已完成逐字核验，{} 个未完成原文核对。\
         **未完成核对的案例只能当作思考线索，不能当作史实证据。**\n\n",
        cases.len(),
        verified,
        pending
    ));

    for (i, c) in cases.iter().enumerate() {
        let title = nonempty(c["title"].as_str().unwrap_or(""), "（未命名案例）");
        let work = nonempty(c["work_title"].as_str().unwrap_or(""), "作品未定位");
        let chapter = nonempty(c["volume_or_chapter"].as_str().unwrap_or(""), "篇卷待定位");
        out.push_str(&format!("### {}. {}（{work}·{chapter}）\n\n", i + 1, title));

        let state = c["quote_verification_state"].as_str().unwrap_or("");
        out.push_str(&format!("- 核验状态：**{}**\n", state_label(state)));
        if let Some(url) = c["source_url"].as_str() {
            if !url.trim().is_empty() {
                out.push_str(&format!("- 来源：<{url}>\n"));
            }
        }
        let period = nonempty(c["event_period"].as_str().unwrap_or(""), "");
        if !period.is_empty() {
            out.push_str(&format!("- 时期：{period}\n"));
        }
        let people = nonempty(c["characters"].as_str().unwrap_or(""), "");
        if !people.is_empty() {
            out.push_str(&format!("- 人物：{people}\n"));
        }
        let retrieved = nonempty(c["retrieval_time"].as_str().unwrap_or(""), "");
        if !retrieved.is_empty() {
            out.push_str(&format!("- 访问时间：{retrieved}\n"));
        }

        for (label, key) in SHOW_FIELDS {
            if *label == "出处定位" || *label == "底本说明" {
                // 这两项已在上面单独输出，避免重复。
                continue;
            }
            let v = c[*key].as_str().unwrap_or("").trim();
            if v.is_empty() {
                if matches!(*label, "相似机制" | "关键差异" | "可迁移启发" | "风险与不可套用之处") {
                    out.push_str(&format!("- **{label}**：（缺失 —— 该案例不满足展示要求）\n"));
                }
                continue;
            }
            out.push_str(&format!("- **{label}**：{v}\n"));
        }

        // 两源冲突说明：必须在报告里显式呈现，不能默默择一。
        let conflict = c["conflict_note"].as_str().unwrap_or("").trim();
        if !conflict.is_empty() {
            out.push_str(&format!("- **两源冲突**：{conflict}\n"));
        }
        // 委员会审查意见（监察官/质疑官/议长）。
        let review = c["review_note"].as_str().unwrap_or("").trim();
        if !review.is_empty() {
            out.push_str(&format!("- **委员会审查**：{review}\n"));
        }
        out.push('\n');
    }
    out
}

fn nonempty(text: &str, fallback: &str) -> String {
    let t = text.trim();
    if t.is_empty() {
        fallback.to_string()
    } else {
        t.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn case() -> Value {
        json!({
            "title": "商鞅与甘龙论法",
            "work_title": "史记",
            "volume_or_chapter": "卷068",
            "characters": "商鞅、甘龙",
            "event_period": "战国",
            "source_url": "https://zh.wikisource.org/wiki/史記/卷068",
            "exact_quote": "治世不一道，便國不法古。",
            "quote_location": "n7618",
            "edition_note": "维基文库（CC BY-SA）",
            "retrieval_time": "2026-10-25 09:20",
            "quote_verification_state": "VERIFIED",
            "historical_context": "秦孝公问是否变法",
            "information_available_at_decision_time": "当时只知旧法积弊，不知新法成效",
            "actual_choice": "商鞅主张变法",
            "observed_outcome": "秦强",
            "mechanism_similarity": "旧法在位者利益深厚，新法须一次性替换执行者",
            "material_differences": "现代股东可依法退出，古代无退出机制",
            "transferable_lessons": "先换执行者再谈方案",
            "warnings": "不可套用古代刑名与现代劳动法",
            "confidence_notes": "引文已逐字核对"
        })
    }

    #[test]
    fn empty_cases_render_nothing() {
        assert_eq!(render_markdown(&[]), "");
    }

    #[test]
    fn verified_case_shows_quote_and_source() {
        let md = render_markdown(&[case()]);
        assert!(md.contains("历史抉择镜鉴"));
        assert!(md.contains("已核验原文"));
        assert!(md.contains("治世不一道，便國不法古。"));
        assert!(md.contains("https://zh.wikisource.org/wiki/史記/卷068"));
        assert!(md.contains("相似机制"));
        assert!(md.contains("关键差异"));
        assert!(md.contains("不可套用"));
    }

    #[test]
    fn pending_case_is_not_dressed_up_as_verified() {
        let mut c = case();
        c["quote_verification_state"] = json!("PENDING");
        c["source_url"] = json!("");
        let md = render_markdown(&[c]);
        assert!(md.contains("待核验"));
        assert!(!md.contains("已核验原文"));
        // 计数里也要体现未核验数量。
        assert!(md.contains("已完成逐字核验，1 个未完成原文核对"));
    }

    #[test]
    fn missing_core_fields_are_explicitly_flagged() {
        let mut c = case();
        c["mechanism_similarity"] = json!("");
        c["material_differences"] = json!("");
        c["transferable_lessons"] = json!("");
        c["warnings"] = json!("");
        let md = render_markdown(&[c]);
        assert!(md.contains("相似机制**：（缺失"));
        assert!(md.contains("关键差异**：（缺失"));
        assert!(md.contains("可迁移启发**：（缺失"));
        assert!(md.contains("风险与不可套用之处**：（缺失"));
    }

    #[test]
    fn degraded_state_is_distinguishable_from_pending_not_found() {
        let mut c = case();
        c["quote_verification_state"] = json!("DEGRADED");
        let md = render_markdown(&[c]);
        assert!(md.contains("未完成原文核对"));
        assert!(!md.contains("已核验原文"));
    }
}
