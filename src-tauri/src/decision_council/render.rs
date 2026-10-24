//! 报告装配与 Markdown 导出。
//!
//! 报告是"双层"的：首屏只讲推荐做什么、为什么、怎么做、什么情况会改变建议；
//! 展开后才是证据编号、反方意见、计算依据与完整讨论（V6.0 §1.5 / §4.9）。

use serde_json::{json, Value};

use super::{evidence, prompt, store};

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
    out.push_str(&format!("> 状态：草稿，等待你本人审批 · 生成于 {}\n\n", payload["generated_at"].as_str().unwrap_or("")));

    out.push_str("## 一、推荐做什么\n\n");
    out.push_str(&format!("{}\n\n", nz(&prompt::s(rec, "summary"), "（模型未给出摘要）")));
    out.push_str(&format!("**置信度**：{}（须结合下方证据状态阅读，不等于事实验证）\n\n", nz(&prompt::s(rec, "confidence"), "未标注")));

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
    out.push_str(&format!("{}\n\n", lines_or(&rec["conditions"], "（未声明前提，建议视为未定条件）")));
    out.push_str("**预警阈值**\n\n");
    out.push_str(&format!("{}\n\n", lines_or(&rec["warning_thresholds"], "（未设定）")));
    out.push_str("**决定性失效条件**\n\n");
    out.push_str(&format!("{}\n\n", lines_or(&payload["failure_conditions"], "（未列出）")));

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
            "**最值得先验证的一项事实**：{}\n- 怎么验：{}\n- 若被推翻：{}\n\n",
            prompt::s(verify, "fact"),
            nz(&prompt::s(verify, "method"), "未说明"),
            nz(&prompt::s(verify, "impact"), "未说明")
        ));
    }
    let pilot = &payload["pilot"];
    if !prompt::s(pilot, "action").is_empty() {
        out.push_str(&format!(
            "**最小验证实验**：{}\n- 看什么指标：{}\n- 继续/停止规则：{}\n\n",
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

    out.push_str("## 九、讨论与审查记录（展开）\n\n");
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

    out.push_str("## 十、审批\n\n");
    let approvals = payload["approvals"].as_array().cloned().unwrap_or_default();
    if approvals.is_empty() {
        out.push_str("尚未审批。本报告为 `DRAFT_PENDING_HUMAN_REVIEW`，AI 不会自行批准。\n\n");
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
        // 未经人工审批前不能出现任何"已批准"的表述
        assert!(markdown.contains("DRAFT_PENDING_HUMAN_REVIEW"));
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
}
