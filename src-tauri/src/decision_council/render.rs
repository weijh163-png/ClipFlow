//! 报告装配与 Markdown 导出。
//!
//! 报告是"双层"的：首屏只讲推荐做什么、为什么、怎么做、什么情况会改变建议；
//! 展开后才是证据编号、反方意见、计算依据与完整讨论（V6.0 §1.5 / §4.9）。

use serde_json::{json, Value};

use super::{evidence, history_lens, prompt, store};

pub fn report_payload(
    conn: &rusqlite::Connection,
    session_id: &str,
    synth: &Value,
    evidence_rows: &[Value],
) -> Result<Value, String> {
    let session = store::one(conn, "SELECT * FROM dc_sessions WHERE id=?1", &[&session_id])
        .ok_or_else(|| "会话不存在".to_string())?;
    let contract = store::one(
        conn,
        "SELECT * FROM dc_contracts WHERE session_id=?1 ORDER BY version DESC LIMIT 1",
        &[&session_id],
    )
    .unwrap_or_else(|| json!({}));
    let plans = store::query_json(
        conn,
        "SELECT p.plan_key,p.version,p.title,p.summary,p.angle,p.change_reason,p.role_id
         FROM dc_plans p WHERE p.session_id=?1 AND p.version=(
            SELECT MAX(x.version) FROM dc_plans x WHERE x.session_id=p.session_id AND x.plan_key=p.plan_key
         ) ORDER BY p.plan_key",
        &[&session_id],
    )?;
    let reviews = store::query_json(
        conn,
        "SELECT reviewer_name,target_id,verdict,severity,content FROM dc_reviews WHERE session_id=?1 ORDER BY created_at",
        &[&session_id],
    )?;
    let disputes = store::query_json(
        conn,
        "SELECT topic,plan_key,status,resolution,offense FROM dc_disputes WHERE session_id=?1 ORDER BY created_at",
        &[&session_id],
    )?;
    let approvals = store::query_json(
        conn,
        "SELECT action,comment,created_at FROM dc_approvals WHERE session_id=?1 ORDER BY created_at",
        &[&session_id],
    )?;
    // 历史抉择镜鉴：读取该会话已落库的历史案例卡（口径 §3「报告里显示单独的章节」）。
    // 表可能因旧库尚未迁移而不存在，这里降级为空数组，不得让报告渲染整体失败。
    let history_cases = history_lens::schema::list_for_session(conn, session_id).unwrap_or_default();
    let history_enabled = history_lens::intent::session_state(conn, session_id)
        .map(|s| {
            s.get("enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
                || s.get("mode")
                    .and_then(|v| v.as_str())
                    .map(|m| m == history_lens::MODE_ON)
                    .unwrap_or(false)
        })
        .unwrap_or(false);
    let evidence_items: Vec<Value> = evidence_rows
        .iter()
        .map(|e| {
            json!({
                "id": e["id"], "title": e["title"], "kind": e["kind"],
                "status": e["status"],
                "status_label": evidence::status_label(e["status"].as_str().unwrap_or(evidence::UNVERIFIED)),
                "source": e["source"], "source_date": e["source_date"],
                "limitations": e["limitations"], "hash": e["hash"]
            })
        })
        .collect();

    Ok(json!({
        "issue": session["issue_text"],
        "triage": session["triage"],
        "contract": {
            "goal": contract["goal"], "scope": contract["scope"],
            "known_facts": contract["known_facts"], "success_criteria": contract["success_criteria"],
            "resources": contract["resources"], "hard_constraints": contract["hard_constraints"],
            "missing_info": contract["missing_info"],
            "version": contract["version"], "edited_by": contract["edited_by"]
        },
        "recommendation": synth["recommended"],
        "action_flow": synth["action_flow"].clone(),
        "lens": synth["lens"],
        "alternatives": synth["alternatives"].clone(),
        "dissent": synth["strongest_dissent"].clone(),
        "unverified": synth["unverified"].clone(),
        "risks": synth["risks"].clone(),
        "failure_conditions": synth["failure_conditions"].clone(),
        "pilot": synth["pilot"].clone(),
        "most_worth_verifying": synth["most_worth_verifying"].clone(),
        "open_questions": synth["open_questions"].clone(),
        "evidence": {
            "summary": evidence::summary(evidence_rows),
            "items": evidence_items,
        },
        "plans": plans,
        "reviews": reviews,
        "disputes": disputes,
        "approvals": approvals,
        "history_lens": {
            "enabled": history_enabled,
            "case_count": history_cases.len(),
            "cases": history_cases,
        },
        "status": "DRAFT_PENDING_HUMAN_REVIEW",
        "generated_at": chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
    }))
}

fn lines_or(items: &Value, empty: &str) -> String {
    match items {
        Value::Array(values) if !values.is_empty() => values
            .iter()
            .map(|v| match v {
                Value::String(text) => format!("- {text}"),
                other => format!("- {}", prompt::s(other, "text")),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Value::String(text) if !text.trim().is_empty() => text.clone(),
        _ => empty.to_string(),
    }
}

/// 只输出 Markdown 文本，绝不输出可执行 HTML/CSS/JS（§1.7）。
pub fn markdown(payload: &Value) -> String {
    let rec = &payload["recommendation"];
    let contract = &payload["contract"];
    let mut out = String::new();

    out.push_str(&format!("# 决策建议：{}\n\n", nz(&prompt::s(rec, "title"), "未命名方案")));
    // 第十一章：报告生成即交付，不再挂在"等待审批"上。
    out.push_str(&format!(
        "> 状态：已生成 · {} · 生成于 {}\n\n",
        if payload["status"].as_str().unwrap_or("").contains("FLAGGED") {
            "有标旗项，请重点看风险部分"
        } else {
            "AI 辅助结论，最终决定仍在你"
        },
        payload["generated_at"].as_str().unwrap_or("")
    ));
    // 第十二章：第一屏就给用户能直接行动的四个答案。
    out.push_str(&first_screen(payload));

    out.push_str("## 一、推荐做什么\n\n");
    out.push_str(&format!("{}\n\n", nz(&prompt::s(rec, "summary"), "（模型未给出摘要）")));
    out.push_str(&format!(
        "**置信度**：{}。这是模型自己说的把握程度，不是客观概率，请结合下方证据状态一起看。\n\n",
        nz(&prompt::s(rec, "confidence"), "未标注")
    ));

    out.push_str("## 二、为什么是它\n\n");
    out.push_str(&format!("{}\n\n", nz(&prompt::s(rec, "why_this"), "（未说明）")));
    let why_not = prompt::arr(rec, "why_not_others");
    if !why_not.is_empty() {
        out.push_str("### 为什么不选其他方案\n\n");
        for item in why_not {
            out.push_str(&format!("- **{}**：{}\n", prompt::s(&item, "plan"), prompt::s(&item, "reason")));
        }
        out.push('\n');
    }

    out.push_str("## 三、怎么做\n\n");
    let steps = prompt::arr(rec, "steps");
    if steps.is_empty() {
        out.push_str("（未给出可执行步骤）\n\n");
    } else {
        out.push_str("| 步骤 | 动作 | 责任 | 完成判据 |\n|---|---|---|---|\n");
        for (index, step) in steps.iter().enumerate() {
            let number = step["step"].as_i64().unwrap_or(index as i64 + 1);
            out.push_str(&format!(
                "| {} | {} | {} | {} |\n",
                number,
                escape(&prompt::s(step, "action")),
                escape(&prompt::s(step, "owner")),
                escape(&prompt::s(step, "checkpoint"))
            ));
        }
        out.push('\n');
    }

    out.push_str("## 四、什么情况会改变这个建议\n\n");
    out.push_str(&format!(
        "这个建议在下面的前提下才成立：\n\n{}\n\n",
        lines_or(&rec["conditions"], "（未声明前提，建议视为未定条件）")
    ));
    out.push_str(&format!(
        "一旦出现下面这些变化，就要重新评估：\n\n{}\n\n",
        lines_or(&rec["warning_thresholds"], "（未设定）")
    ));
    out.push_str(&format!(
        "最需要盯住的是这几种情形：\n\n{}\n\n",
        lines_or(&payload["failure_conditions"], "（未列出）")
    ));

    out.push_str("## 五、最强反对意见\n\n");
    let dissent = &payload["dissent"];
    if prompt::s(dissent, "text").is_empty() {
        out.push_str("（本轮未保留实质反对意见，这本身值得警惕）\n\n");
    } else {
        out.push_str(&format!(
            "> {}\n>\n> —— {}{}\n\n",
            prompt::s(dissent, "text"),
            nz(&prompt::s(dissent, "held_by"), "未标注提出者"),
            if prompt::s(dissent, "valid_when").is_empty() {
                String::new()
            } else {
                format!("；成立条件：{}", prompt::s(dissent, "valid_when"))
            }
        ));
    }

    out.push_str("## 六、还没核实的事\n\n");
    out.push_str(&format!("{}\n\n", lines_or(&payload["unverified"], "（模型未列出未核实项，不等于全部已核实）")));
    let verify = &payload["most_worth_verifying"];
    if !prompt::s(verify, "fact").is_empty() {
        out.push_str(&format!(
            "最值得先验证的是{}。怎么验：{}；如果验下来不是这样，{}\n\n",
            prompt::s(verify, "fact"),
            nz(&prompt::s(verify, "method"), "未说明"),
            nz(&prompt::s(verify, "impact"), "未说明")
        ));
    }
    let pilot = &payload["pilot"];
    if !prompt::s(pilot, "action").is_empty() {
        out.push_str(&format!(
            "如果要做一个最小验证实验：{}。看{}；{}\n\n",
            prompt::s(pilot, "action"),
            nz(&prompt::s(pilot, "metric"), "未说明"),
            nz(&prompt::s(pilot, "decision_rule"), "未说明")
        ));
    }

    out.push_str("## 七、备选方案\n\n");
    let alternatives = prompt::arr(payload, "alternatives");
    if alternatives.is_empty() {
        out.push_str("（无）\n\n");
    } else {
        for item in alternatives {
            out.push_str(&format!(
                "- **{}**：什么时候改选它 —— {}；主要风险 —— {}\n",
                prompt::s(&item, "title"),
                nz(&prompt::s(&item, "when_to_choose"), "未说明"),
                nz(&prompt::s(&item, "main_risk"), "未说明")
            ));
        }
        out.push('\n');
    }

    out.push_str("---\n\n## 八、证据与依据（展开）\n\n");
    let evidence_summary = &payload["evidence"]["summary"];
    out.push_str(&format!(
        "共 {} 条证据：已核验 {} 条，未核验 {} 条，冲突 {} 条。{}\n\n",
        evidence_summary["total"], evidence_summary["verified"],
        evidence_summary["unverified"], evidence_summary["conflicted"],
        "本模块未配置联网检索，外部事实均未联网核验。"
    ));
    if let Some(items) = payload["evidence"]["items"].as_array() {
        if items.is_empty() {
            out.push_str("（本场没有登记任何证据，所有结论都应视为假设与推论）\n\n");
        } else {
            out.push_str("| 编号 | 内容 | 状态 | 来源 | 日期 | 局限 |\n|---|---|---|---|---|---|\n");
            for item in items {
                out.push_str(&format!(
                    "| {} | {} | {} | {} | {} | {} |\n",
                    item["id"].as_str().unwrap_or(""),
                    escape(item["title"].as_str().unwrap_or("")),
                    escape(item["status_label"].as_str().unwrap_or("")),
                    escape(item["source"].as_str().unwrap_or("未标注")),
                    escape(item["source_date"].as_str().unwrap_or("未标注")),
                    escape(item["limitations"].as_str().unwrap_or("无"))
                ));
            }
            out.push('\n');
        }
    }

    // ── 历史抉择镜鉴（口径 §3：报告里显示单独章节）──────────────────
    // 只在该会话确实产生了历史案例时插入章节，避免空标题。
    let history = &payload["history_lens"];
    let history_cases = history["cases"].as_array().cloned().unwrap_or_default();
    if !history_cases.is_empty() {
        out.push_str(&history_lens::report::render_markdown(&history_cases));
    }

    // ── 双镜鉴（V6.8 §12）────────────────────────────────────────
    // 只在真的跑过镜鉴时才出现，避免出现空章节。
    let lens = &payload["lens"];
    if lens.is_object() && !lens.as_object().map(|m| m.is_empty()).unwrap_or(true) {
        out.push_str(&render_lens(lens));
    }

    out.push_str("## 十一、讨论与审查记录（展开）\n\n");
    if let Some(plans) = payload["plans"].as_array() {
        out.push_str("### 候选方案\n\n");
        for plan in plans {
            out.push_str(&format!(
                "- **{}**（v{}，{}）：{}\n",
                plan["plan_key"].as_str().unwrap_or("?"),
                plan["version"],
                plan["title"].as_str().unwrap_or(""),
                plan["summary"].as_str().unwrap_or("")
            ));
            if let Some(reason) = plan["change_reason"].as_str() {
                if !reason.trim().is_empty() {
                    out.push_str(&format!("  - 修订原因：{}\n", reason.replace('\n', "；")));
                }
            }
        }
        out.push('\n');
    }
    if let Some(reviews) = payload["reviews"].as_array() {
        if !reviews.is_empty() {
            out.push_str("### 审查意见\n\n");
            for review in reviews {
                out.push_str(&format!(
                    "- **{}** 针对 `{}` 判定 {}（{}）：{}\n",
                    review["reviewer_name"].as_str().unwrap_or(""),
                    review["target_id"].as_str().unwrap_or(""),
                    review["verdict"].as_str().unwrap_or(""),
                    review["severity"].as_str().unwrap_or(""),
                    review["content"].as_str().unwrap_or("").replace('\n', " / ")
                ));
            }
            out.push('\n');
        }
    }
    if let Some(disputes) = payload["disputes"].as_array() {
        if !disputes.is_empty() {
            out.push_str("### 争议与裁决\n\n");
            for dispute in disputes {
                out.push_str(&format!(
                    "- **{}**（状态：{}）{}\n",
                    dispute["topic"].as_str().unwrap_or(""),
                    dispute["status"].as_str().unwrap_or(""),
                    dispute["resolution"].as_str().unwrap_or("尚未裁决")
                ));
            }
            out.push('\n');
        }
    }

    out.push_str("## 十二、审批\n\n");
    let approvals = payload["approvals"].as_array().cloned().unwrap_or_default();
    if approvals.is_empty() {
        // 第十一章：报告自动生成即交付，不要求先审批。
        // 用户仍可随时补一条审批记录，流程不卡在这里。
        out.push_str("报告已自动生成并交付，无需先审批即可查看。你随时可以补一条审批或备注。\n\n");
    } else {
        for approval in approvals {
            out.push_str(&format!(
                "- {}：{}{}\n",
                approval["created_at"],
                approval["action"].as_str().unwrap_or(""),
                approval["comment"].as_str().map(|c| format!("（{c}）")).unwrap_or_default()
            ));
        }
        out.push('\n');
    }

    out.push_str(&format!(
        "**原始问题（不可篡改）**：{}\n\n**真实目标**：{}\n",
        payload["issue"].as_str().unwrap_or(""),
        nz(&prompt::s(contract, "goal"), "（未填写）")
    ));
    out
}

fn nz(text: &str, fallback: &str) -> String {
    if text.trim().is_empty() {
        fallback.to_string()
    } else {
        text.trim().to_string()
    }
}

fn escape(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn seed() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        store::migrate(&conn).unwrap();
        conn.execute(
            "INSERT INTO dc_sessions(id,title,status,stage,issue_text,entry_mode,created_at,updated_at)
             VALUES('s1','账期决策','AWAIT_HUMAN','AWAIT_HUMAN','客户要账期从30天延到90天','COUNCIL',1,1)",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO dc_contracts(id,session_id,version,immutable_original,goal,scope,edited_by,created_at)
             VALUES('c1','s1',2,'原始问题','给出可执行的接单条件','2027财年','orchestrator',1)",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO dc_plans(id,session_id,plan_key,version,title,summary,body,role_id,created_at)
             VALUES('p1','s1','P1',2,'有条件接单','在附加担保前提下接单','{}','planner_a',1)",
            [],
        ).unwrap();
        conn
    }

    fn synth() -> Value {
        serde_json::json!({
            "recommended": {
                "title": "有条件接单",
                "summary": "接受 90 天账期，但要求客户提供担保并分两次发货。",
                "steps": [
                    {"step": 1, "action": "签发补充协议要求担保", "owner": "销售", "checkpoint": "担保函盖章"},
                    {"step": 2, "action": "首批只发 50%", "owner": "仓储", "checkpoint": "回款到账"}
                ],
                "why_this": "与成功标准一致且现金可承受",
                "why_not_others": [{"plan": "全额接单", "reason": "占用资金超过现有现金"}],
                "conditions": ["客户提供连带担保"],
                "warning_thresholds": ["应收超过月均销售额 2 倍"],
                "confidence": "MEDIUM"
            },
            "alternatives": [{"title": "分单", "when_to_choose": "客户拒绝担保", "main_risk": "失去订单"}],
            "strongest_dissent": {"text": "现金只能撑两个月", "held_by": "监察官", "valid_when": "无新增融资"},
            "unverified": ["客户去年真实回款天数"],
            "risks": ["坏账"],
            "failure_conditions": ["担保失效"],
            "pilot": {"action": "先做一单小额", "metric": "回款天数", "decision_rule": "超过60天即停止"},
            "most_worth_verifying": {"fact": "客户回款记录", "method": "调银行流水", "impact": "若为95天则拒绝"},
            "open_questions": ["是否接受担保"]
        })
    }

    #[test]
    fn report_has_both_layers_and_never_claims_approval() {
        let conn = seed();
        let evidence = vec![serde_json::json!({
            "id": "ev_1", "title": "银行流水", "kind": "file", "status": "USER_ASSERTED",
            "source": "用户", "source_date": "2026-10-20", "limitations": "未核验", "hash": "abc"
        })];
        let payload = report_payload(&conn, "s1", &synth(), &evidence).unwrap();
        let markdown = markdown(&payload);

        // 首屏四问必须齐全
        for heading in ["推荐做什么", "为什么是它", "怎么做", "什么情况会改变这个建议"] {
            assert!(markdown.contains(heading), "missing section: {heading}");
        }
        // 必须保留反对意见与未核实项
        assert!(markdown.contains("现金只能撑两个月"));
        assert!(markdown.contains("客户去年真实回款天数"));
        // 第十一章：报告自动生成即交付，不再挂在"待人工审批"状态上。
        // 但底线不变 —— 报告仍不得声称已经被批准。
        assert!(markdown.contains("无需先审批即可查看"));
        assert!(!markdown.contains("DRAFT_PENDING_HUMAN_REVIEW"));
        assert!(!markdown.contains("已批准"));
        // 无联网时必须显式说明
        assert!(markdown.contains("未联网核验"));
        // 只输出 Markdown，不得夹带可执行脚本
        assert!(!markdown.contains("<script"));
    }

    #[test]
    fn empty_evidence_is_reported_as_unverified_not_as_verified() {
        let conn = seed();
        let payload = report_payload(&conn, "s1", &synth(), &[]).unwrap();
        assert_eq!(payload["evidence"]["summary"]["total"], 0);
        let markdown = markdown(&payload);
        assert!(markdown.contains("没有登记任何证据"));
    }

    /// 插一张已核验的历史案例卡。
    fn seed_history(conn: &rusqlite::Connection, state: &str) {
        conn.execute(
            "INSERT INTO dc_hist_cases(
                case_id,session_id,title,work_title,volume_or_chapter,characters,event_period,
                source_url,exact_quote,quote_location,retrieval_time,quote_verification_state,
                historical_context,info_at_decision,actual_choice,
                observed_outcome,mechanism_similarity,material_differences,transferable_lessons,
                warnings,created_at,updated_at)
             VALUES('h1','s1','商鞅与甘龙论法','史记','卷068','商鞅、甘龙','战国',
                'https://zh.wikisource.org/wiki/史記/卷068',
                '治世不一道，便國不法古。','n7618','2026-10-25 09:20',?1,
                '秦孝公问是否变法','当时只知旧法积弊，不知新法成效','商鞅主张变法','秦强',
                '旧法在位者利益深厚，新法须一次性替换执行者','现代股东可依法退出，古代无退出机制',
                '先换执行者再谈方案','不可套用古代刑名与现代劳动法',1,1)",
            [state],
        )
        .unwrap();
    }

    #[test]
    fn history_cases_render_as_their_own_chapter() {
        let conn = seed();
        seed_history(&conn, "VERIFIED");
        let payload = report_payload(&conn, "s1", &synth(), &[]).unwrap();
        let md = markdown(&payload);

        // 口径 §3：报告里必须有单独的「历史抉择镜鉴」章节。
        assert!(md.contains("历史抉择镜鉴"));
        assert!(md.contains("治世不一道，便國不法古。"));
        assert!(md.contains("已核验原文"));
        assert!(md.contains("相似机制"));
        assert!(md.contains("关键差异"));
        // 历史视角不得被表述成现代事实验证。
        assert!(md.contains("不是现代事实验证"));
        // 章节编号必须顺延，不能出现两个「九、」。
        assert!(md.contains("## 九、历史抉择镜鉴"));
        assert!(md.contains("## 十一、讨论与审查记录"));
        assert!(md.contains("## 十二、审批"));
        assert!(!md.contains("## 九、讨论与审查记录"));
    }

    #[test]
    fn pending_history_case_is_never_dressed_up_as_verified() {
        let conn = seed();
        seed_history(&conn, "PENDING");
        let payload = report_payload(&conn, "s1", &synth(), &[]).unwrap();
        let md = markdown(&payload);
        assert!(md.contains("历史抉择镜鉴"));
        assert!(md.contains("待核验"));
        assert!(!md.contains("已核验原文"));
    }

    #[test]
    fn report_without_history_cases_has_no_empty_chapter() {
        let conn = seed();
        let payload = report_payload(&conn, "s1", &synth(), &[]).unwrap();
        let md = markdown(&payload);
        assert!(!md.contains("历史抉择镜鉴"));
        assert_eq!(payload["history_lens"]["case_count"], 0);
    }

    #[test]
    fn history_chapter_never_overrides_modern_evidence_status() {
        // 历史章节存在时，现代证据的状态与措辞不得被改写。
        let conn = seed();
        seed_history(&conn, "VERIFIED");
        let evidence = vec![serde_json::json!({
            "id": "ev_1", "title": "客户回款流水", "kind": "file", "status": "USER_ASSERTED",
            "source": "用户", "source_date": "2026-10-20", "limitations": "未核验", "hash": "abc"
        })];
        let payload = report_payload(&conn, "s1", &synth(), &evidence).unwrap();
        let md = markdown(&payload);
        // 现代证据仍是"未核验"，不能因为有已核验的历史案例就变成已核验。
        assert!(md.contains("未核验 1 条"));
        // 历史案例已核验，也不得把现代证据的核验状态一并抬上去
        assert!(!md.contains("已核验 1 条"));
    }

    /// 第十二章：报告第一屏必须直接给出四个能行动的答案。
    #[test]
    fn first_screen_gives_four_actionable_answers() {
        let payload = json!({
            "recommendation": {
                "title": "先稳现金流",
                "summary": "先接这一单，但把付款拆成两笔。",
                "why_this": "账期从 30 天拖到 90 天，一次性铺货撑不住。",
                "confidence": "HIGH",
                "steps": []
            },
            "top_risk": "客户回款再拖就会断现金流",
            "next_step": "先让法务确认保函文本",
            "status": "PUBLISHED_AUTO",
            "generated_at": "2026-10-26",
        });
        let md = markdown(&payload);
        assert!(md.contains("先看结论"), "缺少第一屏结论区");
        assert!(md.contains("现在建议怎么做"));
        assert!(md.contains("为什么这样建议"));
        assert!(md.contains("最主要的风险"));
        assert!(md.contains("下一步先做什么"));
        let first = md.find("先看结论").unwrap();
        let detail = md.find("## 一、推荐做什么").unwrap();
        assert!(first < detail, "结论必须排在详细章节之前");
    }

    #[test]
    fn lens_only_payload_keeps_mode_and_rounds() {
        let conn = seed();
        let mut result = synth();
        result["lens"] = json!({
            "mode": "DUAL_LENS_ONLY",
            "partial": false,
            "rounds": [{"role": "practice_strategy_advisor", "round": "独立初稿",
                "parse_state": "PROSE_KEPT", "skills": ["maodun-fenxi"]}]
        });
        let payload = report_payload(&conn, "s1", &result, &[]).unwrap();
        assert_eq!(payload["lens"]["mode"], "DUAL_LENS_ONLY");
        assert_eq!(payload["lens"]["rounds"].as_array().unwrap().len(), 1);
        assert!(markdown(&payload).contains("双镜鉴复议记录"));
    }

    /// 双镜鉴章节：列出本次真正用到的 Skill，不罗列全部 25 个。
    #[test]
    fn lens_chapter_lists_only_skills_actually_used() {
        let md = markdown(&lens_payload(false, &[]));
        assert!(md.contains("双镜鉴复议记录"));
        assert!(md.contains("矛盾分析法"), "应列出本次用到的方法中文名");
        assert!(md.contains("maodun-fenxi"));
        assert!(!md.contains("十六字诀"), "只列本次用到的，不该出现未使用的方法");
    }

    /// 部分完成必须如实标出，不能伪装成完整结果。
    #[test]
    fn partial_lens_result_is_marked_honestly() {
        let md = markdown(&lens_payload(true, &["历史角色第二轮超时"]));
        assert!(md.contains("部分完成"));
        assert!(md.contains("历史角色第二轮超时"));
    }

    /// 解析状态如实展示：散文保留不能被粉饰成结构化成功。
    #[test]
    fn parse_states_are_shown_not_sugarcoated() {
        let mut p = lens_payload(false, &[]);
        p["lens"]["rounds"][0]["parse_state"] = json!("PROSE_KEPT");
        let md = markdown(&p);
        assert!(md.contains("保留原文（非 JSON）"), "散文保留必须如实标注");
        assert!(!md.contains("结构化成功"));
    }

    /// 模式 B 必须有「复议后的最终建议」和「与原方案的差异」。
    #[test]
    fn lens_review_shows_final_recommendation_and_diff() {
        let mut p = lens_payload(false, &[]);
        p["lens"]["final_recommendation"] = json!("先小批量试单，三个月后再决定是否加产线。");
        p["lens"]["changed"] = json!(true);
        p["lens"]["expert_original_summary"] = json!("先接这一单，但把付款拆成两笔。");
        let md = markdown(&p);
        assert!(md.contains("复议后的最终建议"));
        assert!(md.contains("先小批量试单"));
        assert!(md.contains("与原专家方案的差异"));
        assert!(md.contains("先接这一单"), "原专家方案必须保留可见");
    }

    /// 没有实质修改时允许维持原方案，但必须写明理由，不能假装改过。
    #[test]
    fn lens_review_may_keep_original_with_reason() {
        let mut p = lens_payload(false, &[]);
        p["lens"]["changed"] = json!(false);
        p["lens"]["keep_reason"] = json!("复议没有带来实质性修改，维持原专家方案");
        let md = markdown(&p);
        assert!(md.contains("维持原方案"));
        assert!(md.contains("复议没有带来实质性修改"));
    }

    fn lens_payload(partial: bool, failures: &[&str]) -> Value {
        json!({
            "recommendation": {
                "title": "先稳现金流", "summary": "先接这一单，但把付款拆成两笔。",
                "confidence": "HIGH", "steps": []
            },
            "status": "PUBLISHED_AUTO", "generated_at": "2026-10-26",
            "lens": {
                "mode": "EXPERT_PLUS_DUAL_REVIEW",
                "partial": partial,
                "failures": failures,
                "rounds": [
                    {"role": "practice_strategy_advisor", "round": "独立初稿",
                     "parse_state": "STRUCTURED", "skills": ["maodun-fenxi"], "routed_by_model": true},
                    {"role": "historical_decision_researcher", "round": "独立初稿",
                     "parse_state": "PROSE_KEPT", "skills": ["shiji-tongjian-decisions"], "routed_by_model": false}
                ]
            }
        })
    }
}


/// 第一屏：用户打开报告最先看到的四个答案。
///
/// 第十二章要求：先说现在建议怎么做、为什么、最主要的风险、下一步做什么，
/// 依据、分歧、证据全都往后放。**专业性保留在判断里，不堆在措辞里。**
fn first_screen(payload: &Value) -> String {
    let rec = &payload["recommendation"];
    let mut out = String::new();
    out.push_str("### 先看结论\n\n");

    let what = super::lenient::pick_str(rec, &["summary", "conclusion", "title"]);
    let why = super::lenient::pick_str(rec, &["why_this", "reason", "basis"]);
    let risk = {
        let direct = super::lenient::pick_str(payload, &["top_risk", "risk", "main_risk"]);
        if !direct.is_empty() {
            direct
        } else {
            // 退到失效条件里最要紧的一条
            super::lenient::pick_list(payload, &["failure_conditions"])
                .first()
                .cloned()
                .unwrap_or_default()
        }
    };
    let next = {
        let direct = super::lenient::pick_str(payload, &["next_step", "first_action"]);
        if !direct.is_empty() {
            direct
        } else {
            let v = &payload["most_worth_verifying"];
            super::lenient::pick_str(v, &["fact"])
        }
    };

    out.push_str(&format!("**现在建议怎么做**：{}\n\n", nz(&what, "（模型未给出建议）")));
    if !why.is_empty() {
        out.push_str(&format!("**为什么这样建议**：{}\n\n", why));
    }
    if !risk.is_empty() {
        out.push_str(&format!("**最主要的风险**：{}\n\n", risk));
    }
    if !next.is_empty() {
        out.push_str(&format!("**下一步先做什么**：{}\n\n", next));
    }
    out.push_str("---\n\n");
    out
}

/// 双镜鉴章节：用了哪些方法、案例，双方分歧在哪，原方案改了什么。
fn render_lens(lens: &Value) -> String {
    let mut out = String::new();
    let mode = lens["mode"].as_str().unwrap_or("");
    let mode_name = super::dual_lens::modes::display_name(mode);
    out.push_str("## 十、双镜鉴复议记录（展开）\n\n");
    out.push_str(&format!("本次模式：{}。\n\n", if mode_name.is_empty() { mode } else { mode_name }));

    if lens["partial"].as_bool().unwrap_or(false) {
        out.push_str(
            "> 本次有辅助环节没跑完，下面是**部分完成**的结果；             已经拿到的部分照常可用，未跑完的部分在下面如实列出。\n\n",
        );
    }

    // 复议后的最终统一建议（第八章：修订 → 与原方案对比 → 综合 → 自动展示）
    let final_rec = lens["final_recommendation"].as_str().unwrap_or("").trim();
    if !final_rec.is_empty() {
        out.push_str("**复议后的最终建议**\n\n");
        out.push_str(final_rec);
        out.push_str("\n\n");
    }
    // 原方案是否被改动：允许「维持原方案」，但必须写明理由。
    if lens.get("changed").map(|v| v.is_boolean()).unwrap_or(false) {
        if lens["changed"].as_bool().unwrap_or(false) {
            out.push_str("**与原专家方案的差异**：有实质修改。\n\n");
            let orig = lens["expert_original_summary"].as_str().unwrap_or("").trim();
            if !orig.is_empty() {
                out.push_str(&format!("原专家方案：{}\n\n", orig));
            }
        } else {
            let reason = lens["keep_reason"].as_str().unwrap_or("").trim();
            out.push_str(&format!(
                "**与原专家方案的差异**：本次维持原方案{}。\n\n",
                if reason.is_empty() {
                    String::new()
                } else {
                    format!("（{reason}）")
                }
            ));
        }
    }

    // 毛选侧：实际加载的方法（不罗列 25 个，只列本次用到的）
    let rounds = lens["rounds"].as_array().cloned().unwrap_or_default();
    let mao_skills: Vec<String> = rounds
        .iter()
        .filter(|r| r["role"].as_str() == Some("practice_strategy_advisor"))
        .filter_map(|r| r["skills"].as_array())
        .flatten()
        .filter_map(|s| s.as_str())
        .map(|s| s.to_string())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    if !mao_skills.is_empty() {
        out.push_str("**毛选方法论视角本次用到的方法**\n\n");
        for s in &mao_skills {
            let name = super::skill_adapter::registry::find(s)
                .map(|m| m.display_name)
                .unwrap_or_default();
            out.push_str(&format!("- {}（{}）\n", name, s));
        }
        out.push('\n');
    }

    // 历史侧：本次用到的 Skill
    let hist_skills: Vec<String> = rounds
        .iter()
        .filter(|r| r["role"].as_str() == Some("historical_decision_researcher"))
        .filter_map(|r| r["skills"].as_array())
        .flatten()
        .filter_map(|s| s.as_str())
        .map(|s| s.to_string())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    if !hist_skills.is_empty() {
        out.push_str("**历史抉择视角本次用到的方法**\n\n");
        for s in &hist_skills {
            let m = super::skill_adapter::registry::find(s);
            out.push_str(&format!(
                "- {}\n",
                m.as_ref().map(|x| x.display_name.clone()).unwrap_or_else(|| s.clone())
            ));
        }
        out.push('\n');
    }

    // 各轮次的解析状态：如实标出哪些是散文保留、哪些失败
    if !rounds.is_empty() {
        out.push_str("**各轮次执行情况**\n\n");
        out.push_str("| 角色 | 轮次 | 解析状态 | 路由 |\n|---|---|---|---|\n");
        for r in &rounds {
            let role = match r["role"].as_str().unwrap_or("") {
                "practice_strategy_advisor" => "毛选方法论",
                "historical_decision_researcher" => "历史抉择",
                other => other,
            };
            let state = match r["parse_state"].as_str().unwrap_or("") {
                "STRUCTURED" => "结构化成功",
                "REPAIRED" => "整理后可用",
                "PROSE_KEPT" => "保留原文（非 JSON）",
                "FAILED" => "失败",
                other => other,
            };
            out.push_str(&format!(
                "| {} | {} | {} | {} |\n",
                role,
                r["round"].as_str().unwrap_or(""),
                state,
                if r["routed_by_model"].as_bool().unwrap_or(false) { "模型选择" } else { "本地规则" }
            ));
        }
        out.push('\n');
    }

    let failures = lens["failures"].as_array().cloned().unwrap_or_default();
    if !failures.is_empty() {
        out.push_str("**未跑完的环节**\n\n");
        for f in failures {
            out.push_str(&format!("- {}\n", f.as_str().unwrap_or("")));
        }
        out.push('\n');
    }
    out
}
