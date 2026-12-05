//! V7.2 follow-up meetings. A run is appended to a topic; the original
//! session's completed report remains the effective answer until a new run
//! has actually produced a report.

use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter};
use crate::deepseek_client::AIConfig;

use super::{dual_lens, engine, evidence, lenient, prompt, quality_gate, render, roles, skill_adapter, store};

const HISTORY: &str = "historical_decision_researcher";
const PRACTICE: &str = "practice_strategy_advisor";

fn event(app: &AppHandle, session_id: &str, message: &str, status: &str) {
    let _ = app.emit("dc-progress", json!({
        "session_id": session_id, "stage": "DISCUSSION", "status": status, "message": message
    }));
}

fn latest_report(conn: &Connection, session_id: &str) -> Result<Value, String> {
    store::one(conn, "SELECT * FROM dc_reports WHERE session_id=?1 ORDER BY version DESC LIMIT 1", &[&session_id])
        .ok_or_else(|| "请先完成首轮讨论并生成报告".to_string())
}

fn inherited_context(conn: &Connection, session_id: &str, report: &Value, focus: &str) -> Result<Value, String> {
    let session = store::one(conn, "SELECT issue_text,entry_mode FROM dc_sessions WHERE id=?1", &[&session_id])
        .ok_or_else(|| "议题不存在".to_string())?;
    let contract = store::one(conn, "SELECT * FROM dc_contracts WHERE session_id=?1 ORDER BY version DESC LIMIT 1", &[&session_id]);
    let evidence = store::query_json(conn,
        "SELECT id,kind,title,substr(content,1,900) AS content_excerpt,source,source_date,status,limitations,created_by,created_at FROM dc_evidence WHERE session_id=?1 ORDER BY created_at DESC LIMIT 12",
        &[&session_id])?;
    let disputes = store::query_json(conn, "SELECT topic,offense,defense,status,resolution FROM dc_disputes WHERE session_id=?1 ORDER BY created_at", &[&session_id])?;
    let messages = store::query_json(conn,
        "SELECT id,role_id,kind,substr(content,1,1200) AS content_excerpt,meta FROM dc_messages WHERE session_id=?1 AND kind IN ('synthesis','challenge','revision','discussion_turn') ORDER BY seq DESC LIMIT 12",
        &[&session_id])?;
    let user_additions = store::query_json(conn,
        "SELECT id,content,created_at FROM dc_messages WHERE session_id=?1 AND role_id='user' ORDER BY seq",
        &[&session_id])?;
    let versions = store::query_json(conn,
        "SELECT id,version,status,created_at FROM dc_reports WHERE session_id=?1 ORDER BY version", &[&session_id])?;
    let latest_plans = store::query_json(conn,
        "SELECT p.plan_key,p.version,p.title,p.summary,p.body,p.change_reason FROM dc_plans p WHERE p.session_id=?1 AND p.version=(SELECT MAX(x.version) FROM dc_plans x WHERE x.session_id=p.session_id AND x.plan_key=p.plan_key) ORDER BY p.plan_key LIMIT 4",
        &[&session_id])?;
    let current = &report["content"];
    let report_brief = json!({
        "recommendation":current["recommendation"], "alternatives":current["alternatives"],
        "plans":current["plans"], "expert_plan_details":latest_plans,
        "reviews":current["reviews"],
        "dissent":current["dissent"], "risks":current["risks"],
        "unverified":current["unverified"], "failure_conditions":current["failure_conditions"],
        "most_worth_verifying":current["most_worth_verifying"],
        "open_questions":current["open_questions"]
    });
    Ok(json!({
        "original_issue": session["issue_text"], "initial_mode": session["entry_mode"],
        "goal_and_constraints": contract, "evidence_with_source_status": evidence,
        "disputes_and_dissent": disputes, "current_report": report_brief,
        "current_report_version": report["version"], "prior_report_versions": versions,
        "recent_original_messages_newest_first": messages,
        "all_user_additions": user_additions,
        "user_request_this_run": focus,
        "evidence_rule": "模型生成的旧摘要不是已核实事实；只按证据状态和来源判断。长原文保存在本地，可按消息或证据 ID 查看；本轮只发送节选以限制 token。"
    }))
}

fn active_invited_roles(conn: &Connection, session_id: &str) -> Vec<String> {
    store::query_json(conn,
        "SELECT role_id FROM dc_discussion_participants WHERE session_id=?1 AND active=1 ORDER BY joined_at,role_id",
        &[&session_id]).unwrap_or_default().iter()
        .filter_map(|r| r["role_id"].as_str().map(str::to_string)).collect()
}

fn expert_roles(conn: &Connection, session_id: &str) -> Vec<String> {
    let mut ids: Vec<String> = store::query_json(conn,
        "SELECT DISTINCT role_id FROM dc_plans WHERE session_id=?1 AND role_id IS NOT NULL ORDER BY created_at LIMIT 2",
        &[&session_id]).unwrap_or_default().iter()
        .filter_map(|r| r["role_id"].as_str().map(str::to_string))
        .filter(|s| !s.is_empty()).collect();
    for row in store::query_json(conn,
        "SELECT DISTINCT m.role_id FROM dc_messages m JOIN dc_roles r ON r.id=m.role_id
         WHERE m.session_id=?1 AND r.enabled=1 AND m.role_id NOT IN ('leader','orchestrator','reporter','evidence_reviewer')
         ORDER BY m.seq DESC LIMIT 6", &[&session_id]).unwrap_or_default() {
        if let Some(id) = row["role_id"].as_str() {
            if !ids.iter().any(|known| known == id) { ids.push(id.to_string()); }
        }
    }
    for row in store::query_json(conn,
        "SELECT id FROM dc_roles WHERE enabled=1 AND kind IN ('domain','thinking_expert') ORDER BY kind,id",
        &[]).unwrap_or_default() {
        if ids.len() >= 10 { break; }
        if let Some(id) = row["id"].as_str() {
            if !ids.iter().any(|known| known == id) { ids.push(id.to_string()); }
        }
    }
    if ids.is_empty() { ids.push("planner_a".into()); ids.push("planner_b".into()); }
    ids
}

fn roster(conn: &Connection, session_id: &str, kind: &str) -> Vec<String> {
    if kind == "LENS_HANDOFF" { return vec![HISTORY.into(), PRACTICE.into()]; }
    let mut out = expert_roles(conn, session_id);
    if kind == "JOINT_GROUP" {
        for id in [PRACTICE, HISTORY] {
            if !out.iter().any(|item| item == id) { out.push(id.into()); }
        }
    } else {
        for id in active_invited_roles(conn, session_id) {
            if !out.contains(&id) { out.push(id); }
        }
    }
    out
}

#[derive(Clone)]
struct SpeakerChoice {
    role: String,
    reply_to: Option<String>,
    reason: String,
}

fn role_aliases(role_id: &str) -> &'static [&'static str] {
    match role_id {
        "finance_tax" => &["财务", "税务", "会计"],
        "business" => &["销售", "商业", "经营", "客户"],
        "legal" => &["法务", "法律", "合规"],
        "tech_arch" => &["技术", "架构"],
        "cost_benefit" => &["成本", "收益"],
        "supply_market" => &["供应链", "市场"],
        "auditor" => &["监察官", "监察"],
        "devil" => &["质疑官", "质疑"],
        "first_principles_analyst" => &["第一性原理分析师", "第一性原理"],
        "steelman_debate_expert" => &["双向钢人辩论专家", "钢人辩论"],
        "minimum_experiment_designer" => &["最小实验设计师", "实验设计"],
        "cross_domain_innovation_advisor" => &["跨领域创新顾问", "跨领域"],
        "practice_strategy_advisor" => &["实践与战略决策顾问", "战略顾问", "实践顾问"],
        "historical_decision_researcher" => &["历史决策研究员", "历史研究员"],
        _ => &[],
    }
}

fn local_direct_target(conn: &Connection, text: &str, roster: &[String]) -> Option<String> {
    let question_cues = ["请", "你", "能否", "是否", "有没有", "怎么看", "回答", "解释", "评估", "说说", "告诉", "？", "?"];
    let mut matches = Vec::new();
    for role in roster {
        let name: String = conn.query_row("SELECT name FROM dc_roles WHERE id=?1", [role], |row| row.get(0))
            .unwrap_or_else(|_| role.clone());
        let aliases = std::iter::once(name.as_str()).chain(role_aliases(role).iter().copied());
        for alias in aliases {
            let Some(start) = text.find(alias) else { continue };
            let tail = &text[start + alias.len()..];
            let clause = tail.split(|c| matches!(c, '。' | '；' | '\n')).next().unwrap_or(tail);
            if question_cues.iter().any(|cue| clause.contains(cue)) {
                matches.push((start, role.clone()));
                break;
            }
        }
    }
    matches.sort_by_key(|(position, _)| *position);
    matches.last().map(|(_, role)| role.clone())
}

fn run_messages(conn: &Connection, session_id: &str, run_id: &str) -> Vec<Value> {
    store::query_json(conn,
        "SELECT id,seq,role_id,role_name,kind,content,meta FROM dc_messages WHERE session_id=?1 ORDER BY seq",
        &[&session_id]).unwrap_or_default().into_iter().filter(|row|
            row["meta"]["run_id"].as_str() == Some(run_id)).collect()
}

fn discussion_context(conn: &Connection, session_id: &str, role: &str,
                      reply_to: Option<&str>, inherited: &Value) -> Value {
    let recent = store::query_json(conn,
        "SELECT id,role_id,role_name,kind,substr(content,1,900) AS content,meta FROM dc_messages
         WHERE session_id=?1 AND role_id!='system' ORDER BY seq DESC LIMIT 12", &[&session_id]).unwrap_or_default();
    let own = store::query_json(conn,
        "SELECT id,kind,substr(content,1,900) AS content,meta FROM dc_messages
         WHERE session_id=?1 AND role_id=?2 ORDER BY seq DESC LIMIT 3", &[&session_id,&role]).unwrap_or_default();
    let source = reply_to.and_then(|id| store::one(conn,
        "SELECT id,role_id,role_name,kind,content,meta FROM dc_messages WHERE session_id=?1 AND id=?2",
        &[&session_id,&id])).unwrap_or(Value::Null);
    json!({
        "original_issue":inherited["original_issue"],
        "goal_and_constraints":inherited["goal_and_constraints"],
        "evidence_with_source_status":inherited["evidence_with_source_status"],
        "current_report":inherited["current_report"],
        "user_request_this_run":inherited["user_request_this_run"],
        "message_being_answered_full_text":source,
        "recent_shared_messages_newest_first":recent,
        "this_expert_prior_judgments_newest_first":own,
        "fact_rule":"用户或证据没有确认的客户意愿、报价、账期、金额和外部事实都保持待确认。其他专家的赞同不能把假设升级为事实。"
    })
}

async fn choose_speaker(sink: &engine::Sink, config: &AIConfig, conn: &Connection,
                        session_id: &str, run_id: &str, roster: &[String], inherited: &Value,
                        turn: usize, previous_id: Option<&str>, spoken: &[String]) -> Result<Option<SpeakerChoice>, String> {
    // 本轮新补充优先交给被明确追问的专家，当前专家任务完成前不再选下一位。
    if let Some(message)=run_messages(conn,session_id,run_id).into_iter().rev().find(|row|row["role_id"].as_str()==Some("user")&&row["meta"]["handling_status"].as_str()==Some("PENDING_IN_RUN")){
        let message_id=message["id"].as_str().map(str::to_string);let content=message["content"].as_str().unwrap_or("");
        let targeted=message["meta"]["target_role_id"].as_str().filter(|role|roster.iter().any(|known|known==role)).map(str::to_string).or_else(||local_direct_target(conn,content,roster));
        if let (Some(role),Some(reply_to))=(targeted,message_id){return Ok(Some(SpeakerChoice{role,reply_to:Some(reply_to),reason:"用户在本轮讨论中追加了明确追问".into()}));}
    }
    // 当前专家已经完整落库后，若他明确向另一角色追问，就本地直接交棒，
    // 不再为“该由谁回答”额外消耗一次免费模型请求。这里绝不猜测：没有
    // 明确问句或没有角色归属，仍交由主持模型判断。
    if let Some(previous)=previous_id {
        if let Some(message)=store::one(conn,"SELECT content FROM dc_messages WHERE session_id=?1 AND id=?2",&[&session_id,&previous]) {
            if let Some(role)=local_direct_target(conn,message["content"].as_str().unwrap_or(""),roster) {
                return Ok(Some(SpeakerChoice{role,reply_to:Some(previous.to_string()),reason:"上一位专家明确追问该角色，本地直接交棒".into()}));
            }
        }
    }
    if turn == 0 {
        if let Some(role) = inherited["target_role"]["id"].as_str().filter(|id| roster.iter().any(|item| item == id)) {
            let reply_to = inherited["reply_to_message"]["id"].as_str().map(str::to_string).or_else(||
                run_messages(conn, session_id, run_id).into_iter().rev()
                    .find(|row| row["role_id"].as_str() == Some("user"))
                    .and_then(|row| row["id"].as_str().map(str::to_string)));
            return Ok(Some(SpeakerChoice { role: role.to_string(),
                reply_to,
                reason: "用户明确指定了回答者".into() }));
        }
        if let Some(role) = local_direct_target(conn, inherited["user_request_this_run"].as_str().unwrap_or(""), roster) {
            let latest_user = run_messages(conn, session_id, run_id).into_iter().rev()
                .find(|row| row["role_id"].as_str() == Some("user"))
                .and_then(|row| row["id"].as_str().map(str::to_string));
            return Ok(Some(SpeakerChoice { role, reply_to: latest_user, reason: "本地识别到明确追问对象".into() }));
        }
    }
    let roles_text = roster.iter().filter_map(|id| store::one(conn,
        "SELECT id,name,duty,capability FROM dc_roles WHERE id=?1", &[id]))
        .map(|row| format!("{}｜{}｜职责={}｜擅长={}", row["id"].as_str().unwrap_or(""),
            row["name"].as_str().unwrap_or(""), row["duty"].as_str().unwrap_or(""),
            row["capability"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n");
    let saved_messages = run_messages(conn, session_id, run_id);
    let pending_user=saved_messages.iter().any(|row|row["role_id"].as_str()==Some("user")&&row["meta"]["handling_status"].as_str()==Some("PENDING_IN_RUN"));
    let transcript = saved_messages.iter().rev().take(14).rev()
        .map(|row| format!("[{}] {}：{}", row["id"].as_str().unwrap_or(""),
            row["role_name"].as_str().unwrap_or(""), row["content"].as_str().unwrap_or("")))
        .collect::<Vec<_>>().join("\n\n");
    let user = format!("【原议题】\n{}\n\n【本轮用户要求】\n{}\n\n【可选发言人】\n{}\n\n【本轮已保存发言】\n{}\n\n【已经发言的角色】{}\n\n选择下一位真正能减少决策不确定性的专家。明确追问优先；可以让已发言者再次回答。{}若剩余内容只能由用户/客户确认，或继续发言不会改变建议，decision 写 FINISH。不要为了轮流表态而选人。只输出 JSON：{{\"decision\":\"SPEAK|FINISH\",\"role_id\":\"\",\"reply_to_message_id\":\"\",\"reason\":\"\"}}。reply_to_message_id 必须来自上述记录。",
        inherited["original_issue"].as_str().unwrap_or(""), inherited["user_request_this_run"].as_str().unwrap_or(""),
        roles_text, transcript, spoken.join("、"),if pending_user{"本轮有尚未回应的用户补充，必须先选择能回应它的专家，不得 FINISH。"}else{""});
    let selector_system = "你是会议主持人，只负责判断下一位应该回答谁的问题，不替专家作答。提到某人不等于向他发问；以疑问和职责是否匹配为准。";
    let (parsed, _, _) = engine::ask_for_lens(sink, config, session_id, "DISCUSSION_SELECT", "orchestrator",
        selector_system, &user, 420).await?;
    if parsed["decision"].as_str() == Some("FINISH") && turn > 0 && !pending_user { return Ok(None); }
    let role = parsed["role_id"].as_str().filter(|id| roster.iter().any(|item| item == id))
        .map(str::to_string).or_else(|| roster.iter().find(|id| !spoken.contains(id)).cloned())
        .or_else(|| roster.first().cloned()).ok_or_else(|| "本轮没有可用专家".to_string())?;
    let pending_id=saved_messages.iter().rev().find(|row|row["role_id"].as_str()==Some("user")&&row["meta"]["handling_status"].as_str()==Some("PENDING_IN_RUN")).and_then(|row|row["id"].as_str()).map(str::to_string);
    let reply_to = parsed["reply_to_message_id"].as_str().filter(|id| store::one(conn,
        "SELECT id FROM dc_messages WHERE session_id=?1 AND id=?2", &[&session_id,id]).is_some())
        .map(str::to_string).or_else(||pending_id).or_else(|| previous_id.map(str::to_string));
    Ok(Some(SpeakerChoice { role, reply_to,
        reason: parsed["reason"].as_str().unwrap_or("主持人根据当前未决问题选择").to_string() }))
}

pub fn start(app: AppHandle, session_id: String, kind: String, focus: String, rounds: i64,
             reply_to_message_id: Option<String>, target_role_id: Option<String>) -> Result<String, String> {
    if !["EXPERT_CONTINUE", "LENS_HANDOFF", "JOINT_GROUP"].contains(&kind.as_str()) {
        return Err("不支持的讨论方式".into());
    }
    if !(1..=3).contains(&rounds) { return Err("讨论轮数只能是 1 至 3".into()); }
    let mut conn = store::open()?;
    roles::seed(&conn)?;
    let rt = engine::runtime(&session_id);
    // Reserve the in-process engine before touching SQLite. The partial unique
    // index below also protects against duplicate clicks from another window.
    if rt.running.swap(true, Ordering::SeqCst) { return Err("当前议题已有讨论在进行".into()); }
    let setup = (|| -> Result<(String, Value), String> {
        let (session_status, _) = store::session_status(&conn, &session_id)?;
        if session_status == "RUNNING" || session_status == "PAUSED" {
            return Err("首轮会议仍在进行，请等它完成后再续议".into());
        }
        let report = latest_report(&conn, &session_id)?;
        let reply_to = reply_to_message_id.as_deref().and_then(|id| store::one(&conn,
            "SELECT id,role_id,role_name,content FROM dc_messages WHERE session_id=?1 AND id=?2",
            &[&session_id,&id]));
        let target_role = target_role_id.as_deref().and_then(|id| store::one(&conn,
            "SELECT id,name,duty,capability FROM dc_roles WHERE id=?1 AND enabled=1", &[&id]));
        let mut context = inherited_context(&conn, &session_id, &report, &focus)?;
        context["reply_to_message"] = reply_to.clone().unwrap_or(Value::Null);
        context["target_role"] = target_role.clone().unwrap_or(Value::Null);
        let run_id = store::uid("run");
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute("UPDATE dc_discussion_runs SET status='INTERRUPTED',error='应用上次关闭时讨论未完成',finished_at=?2 WHERE session_id=?1 AND status='RUNNING'",
            params![session_id,store::now()]).map_err(|e| e.to_string())?;
        tx.execute("INSERT INTO dc_discussion_runs(id,session_id,kind,status,rounds,input_context,source_report_id,source_version,started_at)
                    VALUES(?1,?2,?3,'RUNNING',?4,?5,?6,?7,?8)",
            params![run_id,session_id,kind,rounds,context.to_string(),report["id"].as_str().unwrap_or(""),report["version"].as_i64().unwrap_or(1),store::now()])
            .map_err(|e| format!("已有进行中的讨论或保存轮次失败：{e}"))?;
        if kind == "JOINT_GROUP" {
            for role in [HISTORY, PRACTICE] {
                tx.execute("INSERT INTO dc_discussion_participants(session_id,role_id,active,joined_at,left_at)
                            VALUES(?1,?2,1,?3,NULL) ON CONFLICT(session_id,role_id) DO UPDATE SET active=1,left_at=NULL",
                    params![session_id,role,store::now()]).map_err(|e| e.to_string())?;
            }
            engine::add_message(&tx, &session_id, "system", "系统", "DISCUSSION", "participant_event",
                "历史决策研究员、实践与战略决策顾问已加入本轮讨论。", "", json!({"run_id":run_id}))?;
        }
        let mut participants = roster(&tx, &session_id, &kind);
        if let Some(id) = target_role.as_ref().and_then(|role| role["id"].as_str()) {
            if !participants.iter().any(|known| known == id) { participants.insert(0, id.to_string()); }
        }
        for role in participants {
            tx.execute("INSERT INTO dc_discussion_run_participants(run_id,role_id,status,updated_at) VALUES(?1,?2,'WAITING',?3)",
                params![run_id,role,store::now()]).map_err(|e| e.to_string())?;
        }
        tx.execute("INSERT INTO dc_discussion_run_participants(run_id,role_id,status,updated_at)
                    VALUES(?1,'leader','WAITING',?2) ON CONFLICT(run_id,role_id) DO NOTHING",
            params![run_id,store::now()]).map_err(|e| e.to_string())?;
        if !focus.trim().is_empty() {
            engine::add_message(&tx, &session_id, "user", "你", "DISCUSSION", "user_message",
                focus.trim(), "", json!({"run_id":run_id,
                    "reply_to_message_id":reply_to.as_ref().and_then(|row| row["id"].as_str()),
                    "target_role_id":target_role.as_ref().and_then(|row| row["id"].as_str()),
                    "handling_status":"PROCESSING"}))?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok((run_id, context))
    })();
    let (run_id, context) = match setup {
        Ok(ok) => ok,
        Err(error) => { rt.running.store(false, Ordering::SeqCst); return Err(error); }
    };
    rt.cancelled.store(false, Ordering::SeqCst);
    rt.paused.store(false, Ordering::SeqCst);
    let launched_id = run_id.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let result = tokio::runtime::Builder::new_current_thread().enable_all().build()
            .map_err(|e| e.to_string()).and_then(|runtime| runtime.block_on(execute(&app, &session_id, &run_id, &kind, rounds, &context, &rt)));
        if let Err(error) = result {
            if let Ok(conn) = store::open() {
                let status = if error == "CANCELLED" { "CANCELLED" } else { "FAILED" };
                let _ = conn.execute("UPDATE dc_discussion_runs SET status=?2,error=?3,finished_at=?4 WHERE id=?1",
                    params![run_id,status,error,store::now()]);
                let _ = engine::add_message(&conn, &session_id, "system", "系统", "DISCUSSION", "error",
                    &format!("本轮未形成新版报告：{error}；上一版结论仍然有效。"), "", json!({"run_id":run_id}));
                event(&app, &session_id, &format!("本轮未完成：{error}"), status);
            }
        }
        rt.running.store(false, Ordering::SeqCst);
        engine::forget(&session_id);
    });
    Ok(launched_id)
}

pub fn invite_role(session_id: String, role_id: String) -> Result<(), String> {
    if ![HISTORY, PRACTICE].contains(&role_id.as_str()) && !roles::is_thinking_role(&role_id) {
        return Err("只能邀请双镜鉴角色或已注册的思维专家".into());
    }
    let conn = store::open()?;
    let status: String = conn.query_row("SELECT status FROM dc_sessions WHERE id=?1", [&session_id], |r| r.get(0))
        .map_err(|_| "议题不存在".to_string())?;
    if status == "RUNNING" || engine::runtime(&session_id).running.load(Ordering::SeqCst) {
        return Err("本轮已经在运行；请等待结束后邀请角色进入下一轮，避免伪造中途发言".into());
    }
    let enabled: i64 = conn.query_row("SELECT enabled FROM dc_roles WHERE id=?1", [&role_id], |r| r.get(0))
        .map_err(|_| "角色未注册".to_string())?;
    if enabled != 1 { return Err("该角色已关闭，请先在角色设置中启用".into()); }
    let already_active: Option<i64> = conn.query_row(
        "SELECT active FROM dc_discussion_participants WHERE session_id=?1 AND role_id=?2",
        params![session_id, role_id],
        |r| r.get(0),
    ).ok();
    conn.execute(
        "INSERT INTO dc_discussion_participants(session_id,role_id,active,joined_at,left_at)
         VALUES(?1,?2,1,?3,NULL)
         ON CONFLICT(session_id,role_id) DO UPDATE SET active=1,left_at=NULL",
        params![session_id,role_id,store::now()],
    ).map_err(|e| e.to_string())?;
    if already_active != Some(1) {
        let name: String = conn.query_row("SELECT name FROM dc_roles WHERE id=?1", [&role_id], |r| r.get(0))
            .unwrap_or(role_id.clone());
        engine::add_message(&conn, &session_id, "system", "系统", "DISCUSSION", "participant_event",
            &format!("{name} 已受邀加入下一轮讨论。"), "", json!({"role_id":role_id,"state":"INVITED"}))?;
    }
    Ok(())
}

pub fn remove_participant(session_id: String, role_id: String) -> Result<(), String> {
    if ![HISTORY, PRACTICE].contains(&role_id.as_str()) && !roles::is_thinking_role(&role_id) {
        return Err("只能移出临时邀请的镜鉴角色或思维专家".into());
    }
    let conn = store::open()?;
    conn.execute("UPDATE dc_discussion_participants SET active=0,left_at=?3 WHERE session_id=?1 AND role_id=?2",
        params![session_id,role_id,store::now()]).map_err(|e| e.to_string())?;
    engine::add_message(&conn, &session_id, "system", "系统", "DISCUSSION", "participant_event",
        &format!("{}已退出后续讨论，历史发言仍保留。", store::one(&conn, "SELECT name FROM dc_roles WHERE id=?1", &[&role_id])
            .and_then(|row| row["name"].as_str().map(str::to_string)).unwrap_or(role_id.clone())),
        "", json!({"role_id":role_id}))?;
    Ok(())
}

pub fn cancel(session_id: String) -> Result<(), String> {
    let conn = store::open()?;
    let active: i64 = conn.query_row("SELECT COUNT(*) FROM dc_discussion_runs WHERE session_id=?1 AND status='RUNNING'", [&session_id], |r| r.get(0)).unwrap_or(0);
    if active == 0 { return Err("当前没有进行中的续议".into()); }
    engine::runtime(&session_id).cancelled.store(true, Ordering::SeqCst);
    Ok(())
}

fn save_turn(conn: &Connection, session_id: &str, run_id: &str, turn: i64, role: &str,
             name: &str, text: &str, model: &str, reply_to: Option<&str>, state: &str,
             evidence_refs: &[String], selection_reason: &str) -> Result<String, String> {
    let id = store::uid("msg");
    let seq: i64 = conn.query_row("SELECT COALESCE(MAX(seq),0)+1 FROM dc_messages WHERE session_id=?1", [session_id], |r| r.get(0)).unwrap_or(1);
    let reply_to_role = reply_to.and_then(|message_id| conn.query_row(
        "SELECT role_id FROM dc_messages WHERE session_id=?1 AND id=?2",
        params![session_id,message_id], |row| row.get::<_,String>(0)).ok());
    let meta = json!({"run_id":run_id,"discussion_turn":turn,"discussion_round":turn,
        "reply_to_message_id":reply_to,"reply_to_role_id":reply_to_role,
        "revision_status":state,"evidence_references":evidence_refs,
        "selection_reason":selection_reason});
    conn.execute("INSERT INTO dc_messages(id,session_id,seq,role_id,role_name,phase,kind,content,model,meta,created_at)
                  VALUES(?1,?2,?3,?4,?5,'DISCUSSION','discussion_turn',?6,?7,?8,?9)",
        params![id,session_id,seq,role,name,text,model,meta.to_string(),store::now()])
        .map_err(|e| e.to_string())?;
    Ok(id)
}

fn participant_status(conn: &Connection, run_id: &str, role: &str, status: &str, error: Option<&str>) {
    let _ = conn.execute("UPDATE dc_discussion_run_participants SET status=?3,last_error=?4,updated_at=?5 WHERE run_id=?1 AND role_id=?2",
        params![run_id,role,status,error,store::now()]);
}
fn mark_user_message_applied(conn:&Connection,message_id:&str,run_id:&str){
    let Some(row)=store::one(conn,"SELECT role_id,meta FROM dc_messages WHERE id=?1",&[&message_id]) else{return};
    if row["role_id"].as_str()!=Some("user")||row["meta"]["run_id"].as_str()!=Some(run_id){return;}
    let mut meta=row["meta"].clone();meta["handling_status"]=json!("APPLIED");let _=conn.execute("UPDATE dc_messages SET meta=?2 WHERE id=?1",params![message_id,meta.to_string()]);
}

fn apply_followup_answer(content: &mut Value, answer: &Value, summary: &str, keep: bool) {
    if keep { return; }
    if !content["recommendation"].is_object() { content["recommendation"] = json!({}); }
    content["recommendation"]["summary"] = json!(summary);
    for key in ["title","why_this","steps","warning_thresholds"] {
        if !answer[key].is_null() { content["recommendation"][key] = answer[key].clone(); }
    }
    // An old graph or steps must never be shown alongside revised wording.
    if answer["steps"].is_null() { content["recommendation"]["steps"] = json!([]); }
    content["action_flow"] = answer["action_flow"].clone();
    if !answer["unverified"].is_null() { content["unverified"] = answer["unverified"].clone(); }
    if !answer["dissent"].is_null() { content["dissent"] = answer["dissent"].clone(); }
    for key in ["risks","failure_conditions","open_questions","alternatives","decision_sources"] {
        if !answer[key].is_null() { content[key] = answer[key].clone(); }
    }
}

fn sanitize_message_references(conn: &Connection, session_id: &str, answer: &mut Value) {
    let valid: HashSet<String> = store::query_json(conn,
        "SELECT id FROM dc_messages WHERE session_id=?1", &[&session_id]).unwrap_or_default()
        .into_iter().filter_map(|row| row["id"].as_str().map(str::to_string)).collect();
    let retain = |value: &mut Value| {
        if let Some(items) = value.as_array_mut() {
            items.retain(|item| item.as_str().is_some_and(|id| valid.contains(id)));
        } else if !value.is_null() {
            *value = json!([]);
        }
    };
    retain(&mut answer["decision_sources"]);
    if let Some(nodes) = answer["action_flow"]["nodes"].as_array_mut() {
        for node in nodes { retain(&mut node["source_message_ids"]); }
    }
}

async fn execute(app: &AppHandle, session_id: &str, run_id: &str, kind: &str, rounds: i64,
                 context: &Value, rt: &engine::Runtime) -> Result<(), String> {
    let sink = engine::Sink::App(app.clone());
    let config = engine::load_free_config_for_lens()?;
    let conn = store::open()?;
    let mut errors = Vec::<String>::new();
    let mut response: Value;
    let synthesis: String;
    let mut roster = roster(&conn, session_id, kind);
    if let Some(target) = context["target_role"]["id"].as_str() {
        if !roster.iter().any(|role| role == target) { roster.insert(0, target.to_string()); }
    }
    let issue = context["original_issue"].as_str().unwrap_or("");
    event(app, session_id, "新一轮讨论已开始，上一版报告仍可查看", "RUNNING");

    if kind == "LENS_HANDOFF" {
        for role in [HISTORY, PRACTICE] { participant_status(&conn, run_id, role, "ANALYZING", None); }
        let output = dual_lens::orchestrator::run_dual_lens(&sink, &config, session_id, issue,
            dual_lens::modes::EXPERT_PLUS_DUAL_REVIEW, Some(context), Some(rt)).await?;
        for role in [HISTORY, PRACTICE] {
            let own = output.rounds.iter().filter(|item| item.role == role).collect::<Vec<_>>();
            participant_status(&conn, run_id, role,
                if own.iter().any(|item| item.usable()) { "SPOKE" } else { "FAILED" },
                own.iter().find_map(|item| item.error.as_deref()));
        }
        if !output.rounds.iter().any(|r| r.round == "独立初稿" && r.usable()) {
            return Err("两位镜鉴均未形成可用意见".into());
        }
        errors.extend(output.failures);
        synthesis = output.synthesis;
        response = output.rounds.last().map(|r| r.parsed.clone()).unwrap_or(Value::Null);
    } else {
        // rounds 表示讨论深度；正常结束由主持人 FINISH 决定。此保护只限制成功
        // 发言的无意义重复，单个专家的候补/退避不消耗它。
        let max_turns = (rounds as usize * 8).clamp(8, 24);
        let mut previous_id = context["reply_to_message"]["id"].as_str().map(str::to_string);
        let mut spoken = Vec::<String>::new();
        let mut turn_ids = Vec::<String>::new();
        for turn_index in 0..max_turns {
            engine::gate(rt, &sink, session_id, "DISCUSSION").await?;
            let choice = match choose_speaker(&sink, &config, &conn, session_id, run_id,
                &roster, context, turn_index, previous_id.as_deref(), &spoken).await {
                Ok(choice) => choice,
                Err(error) => {
                    errors.push(format!("选择下一位发言人失败：{error}"));
                    roster.iter().find(|role| !spoken.contains(role)).cloned()
                        .or_else(|| roster.first().cloned())
                        .map(|role| SpeakerChoice { role, reply_to: previous_id.clone(),
                            reason: "主持能力不可用，按本轮尚未发言的专家继续".into() })
                }
            };
            let Some(choice) = choice else { break };
            let role = choice.role;
            participant_status(&conn, run_id, &role, "ANALYZING", None);
            let row = store::one(&conn, "SELECT name,system_prompt,duty,capability FROM dc_roles WHERE id=?1", &[&role]);
            let name = row.as_ref().and_then(|v| v["name"].as_str()).unwrap_or(&role).to_string();
            let system = if role == HISTORY || role == PRACTICE {
                skill_adapter::prepare(&role, issue,
                    "参与专家群聊。先回答被问的具体问题；引用现实材料，未知事实保持待确认。", None).system
            } else {
                let base = row.as_ref().and_then(|v| v["system_prompt"].as_str()).unwrap_or("你是严谨的决策专家。");
                let duty = row.as_ref().and_then(|v| v["duty"].as_str()).unwrap_or("");
                let capability = row.as_ref().and_then(|v| v["capability"].as_str()).unwrap_or("");
                prompt::with_plain_language_rule(&format!("{base}\n你的职责：{duty}\n你擅长判断：{capability}\n超出边界的问题明确留待其他人或用户确认。"))
            };
            let speaker_context = discussion_context(&conn, session_id, &role, choice.reply_to.as_deref(), context);
            let user = format!("【本次只给你的一份上下文】\n{}\n\n请只生成你这一位专家的一条发言。有人问你，先直接回答那件事；可以赞成、追问、坚持或修改判断，把理由说清楚即可。不要复述所有背景，不要寒暄，不必每次总结或以问题结尾。引用方案时必须写“专家名的《方案标题》”，不要写 P1、P2、编号或内部代号。未知的客户意愿、报价、账期、金额等事实明确写为待确认，不能由别的专家替用户补齐。\n\n可返回 JSON：{{\"text\":\"自然中文发言\",\"evidence_refs\":[],\"revision_status\":\"INITIAL|RESPONDED|REVISED|MAINTAINED\",\"unresolved\":[]}}；解析失败时保留可读正文。证据 ID 只能使用上下文已有 ID。", speaker_context);
            match engine::ask_for_lens(&sink, &config, session_id, "DISCUSSION", &role, &system, &user, 1800).await {
                Ok((parsed, model, raw)) if !raw.trim().is_empty() => {
                    let display = lenient::parse_lenient(&raw).display_text();
                    let state = if turn_index == 0 { "INITIAL" } else { "RESPONDED" };
                    let allowed: Vec<String> = context["evidence_with_source_status"].as_array().into_iter().flatten()
                        .filter_map(|row| row["id"].as_str().map(str::to_string)).collect();
                    let refs: Vec<String> = parsed["evidence_refs"].as_array().into_iter().flatten()
                        .filter_map(Value::as_str).filter(|id| allowed.iter().any(|known| known == id))
                        .map(str::to_string).collect();
                    let revision = parsed["revision_status"].as_str().filter(|value| !value.trim().is_empty()).unwrap_or(state);
                    let id = save_turn(&conn, session_id, run_id, (turn_index + 1) as i64, &role, &name,
                        &display, &model, choice.reply_to.as_deref(), revision, &refs, &choice.reason)?;
                    previous_id = Some(id.clone());
                    turn_ids.push(id);
                    spoken.push(role.clone());
                    if let Some(reply_to)=choice.reply_to.as_deref(){mark_user_message_applied(&conn,reply_to,run_id);}
                    participant_status(&conn, run_id, &role, "SPOKE", None);
                    event(app, session_id, &format!("{name} 已回应当前问题"), "RUNNING");
                }
                Ok(_) => {
                    errors.push(format!("{name} 返回空内容"));
                    participant_status(&conn, run_id, &role, "FAILED", Some("返回空内容"));
                }
                Err(error) => {
                    errors.push(format!("{name} 发言失败：{error}"));
                    participant_status(&conn, run_id, &role, "FAILED", Some(&error));
                }
            }
        }
        if turn_ids.is_empty() { return Err(format!("没有专家形成可用意见：{}", errors.join("；"))); }

        engine::gate(rt, &sink, session_id, "DISCUSSION").await?;
        participant_status(&conn, run_id, "leader", "ANALYZING", None);
        let chair_system = store::one(&conn, "SELECT system_prompt FROM dc_roles WHERE id='leader'", &[])
            .and_then(|v| v["system_prompt"].as_str().map(str::to_string)).unwrap_or_else(|| "你是决策委员会的综合角色。".into());
        let saved_turns = run_messages(&conn, session_id, run_id).into_iter()
            .filter(|row| row["kind"].as_str() == Some("discussion_turn") && row["role_id"].as_str() != Some("leader"))
            .collect::<Vec<_>>();
        let transcript = saved_turns.iter().map(|row| format!("[消息 {}] {}：{}",
            row["id"].as_str().unwrap_or(""), row["role_name"].as_str().unwrap_or("专家"),
            row["content"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n\n");
        let chair_prompt = format!("【原议题与继承上下文】\n{context}\n\n【从数据库重新读取的本轮真实发言】\n{transcript}\n\n请基于本场实际保存的发言形成新版报告，不得补造未出现的共识。重要异议改变建议时，写明改变原因；仍有分歧时，写明哪个待确认条件会改变选择。若剩余问题只能由用户或客户回答，按已知材料给出下一步并结束。\n\n只输出 JSON：{{\"title\":\"\",\"summary\":\"\",\"why_this\":\"\",\"steps\":[],\"risks\":[],\"failure_conditions\":[],\"open_questions\":[],\"action_flow\":{{\"nodes\":[{{\"id\":\"\",\"title\":\"\",\"type\":\"action|decision|continue|pause|adjust|stop\",\"action\":\"\",\"source_message_ids\":[]}}],\"edges\":[{{\"from\":\"\",\"to\":\"\",\"condition\":\"\"}}]}},\"decision_sources\":[],\"warning_thresholds\":[],\"unverified\":[],\"dissent\":{{\"text\":\"\"}},\"keep_original\":false,\"change_reason\":\"\"}}。source_message_ids 与 decision_sources 只能填写上面方括号中的真实消息 ID；不确定的行动路线留空。" );
        let (_, model, raw) = engine::ask_for_lens(&sink, &config, session_id, "DISCUSSION", "leader",
            &prompt::with_plain_language_rule(&chair_system), &chair_prompt, 2600).await?;
        if raw.trim().is_empty() { return Err("综合角色未返回结论，已保存专家发言".into()); }
        let parsed = lenient::parse_lenient(&raw);
        synthesis = parsed.as_value().and_then(|value| value["summary"].as_str())
            .filter(|value| !value.trim().is_empty()).map(str::to_string).unwrap_or_else(|| parsed.display_text());
        response = parsed.as_value().cloned().unwrap_or(Value::Null);
        let leader_id = save_turn(&conn, session_id, run_id, (turn_ids.len() + 1) as i64, "leader", "议长",
            &synthesis, &model, previous_id.as_deref(), "SYNTHESIZED", &[], "综合本轮已保存的真实发言")?;
        turn_ids.push(leader_id);
        participant_status(&conn, run_id, "leader", "SPOKE", None);
        response["turn_message_ids"] = json!(turn_ids);
    }

    if synthesis.trim().is_empty() { return Err("本轮没有可用的综合结论".into()); }
    sanitize_message_references(&conn, session_id, &mut response);
    let source_id: String = conn.query_row("SELECT source_report_id FROM dc_discussion_runs WHERE id=?1", [run_id], |row| row.get(0))
        .map_err(|e| format!("读取续议来源失败：{e}"))?;
    let source = store::one(&conn, "SELECT * FROM dc_reports WHERE id=?1", &[&source_id])
        .ok_or_else(|| "原方案版本已被删除".to_string())?;
    let mut content = source["content"].clone();
    let old = content["recommendation"].clone();
    let keep = response["keep_original"].as_bool().unwrap_or(false)
        || synthesis.trim() == old["summary"].as_str().unwrap_or("").trim();
    apply_followup_answer(&mut content, &response, &synthesis, keep);
    if !keep {
        // This run has not passed the original report's independent review.
        // Never reuse an old confidence claim for a changed recommendation.
        let evidence_rows = context["evidence_with_source_status"].as_array().cloned().unwrap_or_default();
        let self_confidence = response["confidence"].as_str().unwrap_or("LOW");
        content["recommendation"]["confidence"] = json!(quality_gate::stricter(
            self_confidence, quality_gate::evidence_confidence(&evidence_rows)));
    }
    let evidence_rows = context["evidence_with_source_status"].as_array().cloned().unwrap_or_default();
    content["evidence"] = json!({
        "summary": evidence::summary(&evidence_rows),
        "items": evidence_rows.iter().map(|row| json!({
            "id":row["id"],"title":row["title"],"kind":row["kind"],"status":row["status"],
            "source":row["source"],"source_date":row["source_date"],"limitations":row["limitations"]
        })).collect::<Vec<_>>()
    });
    content["previous_recommendation"] = old;
    content["discussion_run"] = json!({"id":run_id,"kind":kind,"source_version":source["version"],
        "participants":roster,"rounds":rounds,"kept_original":keep,"change_reason":response["change_reason"],
        "turn_message_ids":response["turn_message_ids"],
        "partial":!errors.is_empty(),"errors":errors,"review_state":"NOT_INDEPENDENTLY_REVIEWED"});
    if kind == "LENS_HANDOFF" {
        content["lens"] = json!({"mode":"EXPERT_PLUS_DUAL_REVIEW","changed":!keep,
            "source_version":source["version"],"final_recommendation":synthesis,
            "keep_reason":response["change_reason"],"partial":!errors.is_empty(),"failures":errors});
    } else {
        content["lens"] = Value::Null; // Older lens reviews remain in their own report versions.
    }
    let version: i64 = conn.query_row("SELECT COALESCE(MAX(version),0)+1 FROM dc_reports WHERE session_id=?1",
        [session_id], |row| row.get(0)).map_err(|e| e.to_string())?;
    let report_id = store::uid("rpt");
    let status = "PUBLISHED_AUTO_FLAGGED"; // Follow-up synthesis has no independent audit stage.
    content["status"] = json!(status);
    let markdown = render::markdown(&content);
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute("INSERT INTO dc_reports(id,session_id,version,content,review_id,status,markdown,created_at)
                VALUES(?1,?2,?3,?4,NULL,?5,?6,?7)",
        params![report_id,session_id,version,content.to_string(),status,markdown,store::now()])
        .map_err(|e| e.to_string())?;
    tx.execute("UPDATE dc_discussion_runs SET status=?2,output_report_id=?3,output_version=?4,finished_at=?5 WHERE id=?1",
        params![run_id,if errors.is_empty(){"COMPLETED"}else{"PARTIAL"},report_id,version,store::now()])
        .map_err(|e| e.to_string())?;
    tx.execute("UPDATE dc_discussion_run_participants SET status='DONE',updated_at=?2 WHERE run_id=?1 AND status IN ('SPOKE','WAITING')",
        params![run_id,store::now()]).map_err(|e| e.to_string())?;
    let user_messages = store::query_json(&tx,
        "SELECT id,meta FROM dc_messages WHERE session_id=?1 AND role_id='user' ORDER BY seq", &[&session_id])?;
    for row in user_messages.into_iter().filter(|row| row["meta"]["run_id"].as_str() == Some(run_id)
        && row["meta"]["handling_status"].as_str()==Some("PROCESSING")) {
        let mut meta = row["meta"].clone();
        meta["handling_status"] = json!("APPLIED");
        tx.execute("UPDATE dc_messages SET meta=?2 WHERE id=?1",
            params![row["id"].as_str().unwrap_or(""),meta.to_string()]).map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    event(app, session_id, &format!("第 {version} 版报告已生成"), "COMPLETED");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_roster_and_version_storage() {
        let conn = Connection::open_in_memory().unwrap();
        store::migrate(&conn).unwrap();
        conn.execute("INSERT INTO dc_sessions(id,title,status,stage,issue_text,created_at,updated_at) VALUES('s','t','COMPLETED','DONE','x',1,1)", []).unwrap();
        conn.execute("INSERT INTO dc_reports(id,session_id,version,content,status,created_at) VALUES('r','s',1,'{}','PUBLISHED_AUTO',1)", []).unwrap();
        assert_eq!(latest_report(&conn,"s").unwrap()["version"],1);
        assert!(!roster(&conn,"s","EXPERT_CONTINUE").contains(&HISTORY.to_string()));
        conn.execute("INSERT INTO dc_discussion_participants(session_id,role_id,active,joined_at) VALUES('s',?1,1,1)",[HISTORY]).unwrap();
        assert!(roster(&conn,"s","EXPERT_CONTINUE").contains(&HISTORY.to_string()));
        assert_eq!(roster(&conn,"s","JOINT_GROUP").iter().filter(|r| r.as_str()==HISTORY).count(),1);
        conn.execute("INSERT INTO dc_discussion_participants(session_id,role_id,active,joined_at) VALUES('s','first_principles_analyst',1,2)",[]).unwrap();
        let invited = roster(&conn,"s","EXPERT_CONTINUE");
        assert!(invited.contains(&"first_principles_analyst".to_string()));
        assert_eq!(invited.iter().filter(|role| role.as_str() == "first_principles_analyst").count(), 1);
    }

    #[test]
    fn inherited_context_and_reply_links_are_local_and_stable() {
        let conn = Connection::open_in_memory().unwrap();
        store::migrate(&conn).unwrap();
        conn.execute("INSERT INTO dc_sessions(id,title,status,stage,issue_text,created_at,updated_at) VALUES('s','t','COMPLETED','DONE','是否扩张',1,1)", []).unwrap();
        conn.execute("INSERT INTO dc_contracts(id,session_id,version,immutable_original,goal,hard_constraints,edited_by,created_at) VALUES('c','s',1,'原文','稳健增长','预算有限','user',1)", []).unwrap();
        conn.execute("INSERT INTO dc_evidence(id,session_id,kind,title,status,created_by,created_at) VALUES('e','s','USER','融资已落实','UNVERIFIED','user',1)", []).unwrap();
        conn.execute("INSERT INTO dc_reports(id,session_id,version,content,status,created_at) VALUES('r','s',1,'{\"recommendation\":{\"summary\":\"暂缓扩张\"}}','PUBLISHED_AUTO',1)", []).unwrap();
        let report = latest_report(&conn,"s").unwrap();
        let inherited = inherited_context(&conn,"s",&report,"若融资到账呢").unwrap();
        assert_eq!(inherited["original_issue"], "是否扩张");
        assert_eq!(inherited["goal_and_constraints"]["goal"], "稳健增长");
        assert_eq!(inherited["evidence_with_source_status"][0]["status"], "UNVERIFIED");
        assert_eq!(inherited["current_report"]["recommendation"]["summary"], "暂缓扩张");
        assert_eq!(inherited["user_request_this_run"], "若融资到账呢");
        let first = save_turn(&conn,"s","run1",1,"planner_a","专家A","暂缓","local",None,"INITIAL",&[],"开场选择").unwrap();
        let second = save_turn(&conn,"s","run1",2,PRACTICE,"实践顾问","若到账可试点","local",Some(&first),"RESPONDED",&["e".into()],"回应专家A").unwrap();
        let rows = store::query_json(&conn,"SELECT id,meta FROM dc_messages WHERE session_id='s' ORDER BY seq",&[]).unwrap();
        assert_eq!(rows[0]["id"], first);
        assert_eq!(rows[1]["id"], second);
        assert_eq!(rows[1]["meta"]["reply_to_message_id"], first);
        assert_eq!(rows[1]["meta"]["discussion_turn"], 2);
        assert_eq!(rows[1]["meta"]["evidence_references"][0], "e");
        assert_eq!(latest_report(&conn,"s").unwrap()["version"],1);
        conn.execute("INSERT INTO dc_discussion_runs(id,session_id,kind,status,rounds,input_context,source_report_id,source_version,started_at) VALUES('a','s','EXPERT_CONTINUE','RUNNING',1,'{}','r',1,1)",[]).unwrap();
        assert!(conn.execute("INSERT INTO dc_discussion_runs(id,session_id,kind,status,rounds,input_context,source_report_id,source_version,started_at) VALUES('b','s','EXPERT_CONTINUE','RUNNING',1,'{}','r',1,2)",[]).is_err());
    }

    #[test]
    fn fixed_answer_keeps_or_replaces_only_matching_roadmap() {
        let old = json!({"recommendation":{"summary":"旧建议","steps":[{"action":"旧步骤"}]},
            "action_flow":{"nodes":[{"id":"old","title":"旧路线"}]}});
        let mut kept = old.clone();
        apply_followup_answer(&mut kept, &json!({"summary":"只是换句话说"}), "只是换句话说", true);
        assert_eq!(kept, old);
        let mut changed = old;
        apply_followup_answer(&mut changed, &json!({"steps":[{"action":"新步骤"}],
            "action_flow":{"nodes":[{"id":"new","title":"新路线"}]} }), "新建议", false);
        assert_eq!(changed["recommendation"]["summary"], "新建议");
        assert_eq!(changed["recommendation"]["steps"][0]["action"], "新步骤");
        assert_eq!(changed["action_flow"]["nodes"][0]["id"], "new");
        let mut prose = changed;
        apply_followup_answer(&mut prose, &Value::Null, "仅有文字的新建议", false);
        assert!(prose["recommendation"]["steps"].as_array().unwrap().is_empty());
        assert!(prose["action_flow"].is_null());
    }

    #[test]
    fn direct_question_wins_over_a_plain_mention() {
        let conn = Connection::open_in_memory().unwrap();
        store::migrate(&conn).unwrap();
        roles::seed(&conn).unwrap();
        let available = vec!["finance_tax".to_string(), "business".to_string()];
        assert_eq!(local_direct_target(&conn, "财务已经提到风险。销售，请回答客户为什么会接受？", &available),
            Some("business".to_string()));
    }
}
