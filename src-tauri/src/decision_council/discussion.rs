//! V7.2 follow-up meetings. A run is appended to a topic; the original
//! session's completed report remains the effective answer until a new run
//! has actually produced a report.

use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter};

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
        "SELECT id,kind,title,substr(content,1,1200) AS content_excerpt,source,source_date,status,limitations,created_by,created_at FROM dc_evidence WHERE session_id=?1 ORDER BY created_at",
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

fn turn_order(kind: &str, round: i64, roster: &[String], experts: &[String]) -> Vec<String> {
    if kind == "JOINT_GROUP" && round == 1 && !experts.is_empty() {
        let mut first = vec![experts[0].clone(), PRACTICE.into(), experts[0].clone(), HISTORY.into()];
        first.extend(experts.iter().skip(1).cloned());
        first
    } else {
        roster.to_vec()
    }
}

pub fn start(app: AppHandle, session_id: String, kind: String, focus: String, rounds: i64) -> Result<String, String> {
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
        let context = inherited_context(&conn, &session_id, &report, &focus)?;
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
        for role in roster(&tx, &session_id, &kind) {
            tx.execute("INSERT INTO dc_discussion_run_participants(run_id,role_id,status,updated_at) VALUES(?1,?2,'WAITING',?3)",
                params![run_id,role,store::now()]).map_err(|e| e.to_string())?;
        }
        if !focus.trim().is_empty() {
            engine::add_message(&tx, &session_id, "user", "你", "DISCUSSION", "user_message",
                focus.trim(), "", json!({"run_id":run_id}))?;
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

fn save_turn(conn: &Connection, session_id: &str, run_id: &str, round: i64, role: &str,
             name: &str, text: &str, model: &str, reply_to: Option<&str>, state: &str,
             evidence_refs: &[String]) -> Result<String, String> {
    let id = store::uid("msg");
    let seq: i64 = conn.query_row("SELECT COALESCE(MAX(seq),0)+1 FROM dc_messages WHERE session_id=?1", [session_id], |r| r.get(0)).unwrap_or(1);
    let meta = json!({"run_id":run_id,"discussion_round":round,"reply_to_message_id":reply_to,
        "revision_status":state,"evidence_references":evidence_refs});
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
}

async fn execute(app: &AppHandle, session_id: &str, run_id: &str, kind: &str, rounds: i64,
                 context: &Value, rt: &engine::Runtime) -> Result<(), String> {
    let sink = engine::Sink::App(app.clone());
    let config = engine::load_free_config_for_lens()?;
    let conn = store::open()?;
    let mut errors = Vec::<String>::new();
    let mut response = Value::Null;
    let mut synthesis = String::new();
    let roster = roster(&conn, session_id, kind);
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
        let experts = expert_roles(&conn, session_id);
        let mut previous: Option<(String, String, String)> = None;
        let mut all_turns: Vec<Value> = Vec::new();
        for round in 1..=rounds {
            let order = turn_order(kind, round, &roster, &experts);
            for role in order {
                engine::gate(rt, &sink, session_id, "DISCUSSION").await?;
                participant_status(&conn, run_id, &role, "ANALYZING", None);
                let row = store::one(&conn, "SELECT name,system_prompt FROM dc_roles WHERE id=?1", &[&role]);
                let name = row.as_ref().and_then(|v| v["name"].as_str()).unwrap_or(&role).to_string();
                let system = if role == HISTORY || role == PRACTICE {
                    skill_adapter::prepare(&role, issue, "参与专家群聊，针对实际发言回应；现实证据优先。", None).system
                } else {
                    prompt::with_plain_language_rule(row.as_ref().and_then(|v| v["system_prompt"].as_str()).unwrap_or("你是严谨的决策专家。"))
                };
                let prior = previous.as_ref().map(|(_, who, text)| format!("【紧接上一位 {who} 的真实发言】\n{text}")).unwrap_or_default();
                let user = format!("【完整继承上下文】\n{}\n\n{prior}\n\n这是第 {round}/{rounds} 轮。请针对上一位的具体观点回应，可质疑或坚持分歧；说明引用了哪些已核实证据 ID，哪些仍是假设，以及你的意见是否修订。可用 JSON 字段 text、evidence_refs、revision_status；自然语言也可，不能编造证据 ID。只写真实判断，不为凑群聊制造一致。", context);
                match engine::ask_for_lens(&sink, &config, session_id, "DISCUSSION", &role, &system, &user, 1800).await {
                    Ok((parsed, model, raw)) if !raw.trim().is_empty() => {
                        let display = lenient::parse_lenient(&raw).display_text();
                        let reply_id = previous.as_ref().map(|(id, _, _)| id.as_str());
                        let state = if round > 1 || previous.is_some() { "RESPONDED" } else { "INITIAL" };
                        let allowed: Vec<String> = context["evidence_with_source_status"].as_array().into_iter().flatten()
                            .filter_map(|row| row["id"].as_str().map(str::to_string)).collect();
                        let refs: Vec<String> = parsed["evidence_refs"].as_array().into_iter().flatten()
                            .filter_map(Value::as_str).filter(|id| allowed.iter().any(|known| known == id))
                            .map(str::to_string).collect();
                        let revision = parsed["revision_status"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or(state);
                        let id = save_turn(&conn, session_id, run_id, round, &role, &name, &display, &model, reply_id, revision, &refs)?;
                        all_turns.push(json!({"id":id,"role":role,"round":round,"text":display,"parsed":parsed}));
                        previous = Some((id, name, display));
                        participant_status(&conn, run_id, &role, "SPOKE", None);
                        event(app, session_id, "有新的专家发言", "RUNNING");
                    }
                    Ok(_) => { errors.push(format!("{name} 第 {round} 轮返回空内容")); participant_status(&conn, run_id, &role, "FAILED", Some("返回空内容")); },
                    Err(error) => { errors.push(format!("{name} 第 {round} 轮失败：{error}")); participant_status(&conn, run_id, &role, "FAILED", Some(&error)); },
                }
            }
        }
        if all_turns.is_empty() { return Err(format!("没有专家形成可用意见：{}", errors.join("；"))); }
        engine::gate(rt, &sink, session_id, "DISCUSSION").await?;
        let chair_system = store::one(&conn, "SELECT system_prompt FROM dc_roles WHERE id='leader'", &[])
            .and_then(|v| v["system_prompt"].as_str().map(str::to_string)).unwrap_or_else(|| "你是决策委员会的综合角色。".into());
        let chair_prompt = format!("【原议题与完整上下文】\n{context}\n\n【本次真实发言，按顺序】\n{}\n\n请综合形成新版报告。允许维持原推荐，但须说明原因。保留真实分歧和风险。只基于这些发言与已登记证据，输出 JSON：{{\"title\":\"\",\"summary\":\"\",\"why_this\":\"\",\"steps\":[],\"action_flow\":{{\"nodes\":[],\"edges\":[]}},\"warning_thresholds\":[],\"unverified\":[],\"dissent\":{{\"text\":\"\"}},\"keep_original\":false,\"change_reason\":\"\"}}。不确定的行动路线留空。", all_turns.iter().map(|t| format!("{}：{}",t["role"],t["text"])).collect::<Vec<_>>().join("\n\n"));
        let (_, model, raw) = engine::ask_for_lens(&sink, &config, session_id, "DISCUSSION", "leader",
            &prompt::with_plain_language_rule(&chair_system), &chair_prompt, 2600).await?;
        if raw.trim().is_empty() { return Err("综合角色未返回结论，已保存专家发言".into()); }
        let parsed = lenient::parse_lenient(&raw);
        synthesis = parsed.as_value().and_then(|v| v["summary"].as_str())
            .filter(|s| !s.trim().is_empty()).map(str::to_string).unwrap_or_else(|| parsed.display_text());
        response = parsed.as_value().cloned().unwrap_or(Value::Null);
        let reply_id = previous.as_ref().map(|(id,_,_)| id.as_str());
        save_turn(&conn, session_id, run_id, rounds, "leader", "议长", &synthesis, &model, reply_id, "SYNTHESIZED", &[])?;
    }

    if synthesis.trim().is_empty() { return Err("本轮没有可用的综合结论".into()); }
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
    tx.execute("UPDATE dc_discussion_run_participants SET status='DONE',updated_at=?2 WHERE run_id=?1 AND status='SPOKE'",
        params![run_id,store::now()]).map_err(|e| e.to_string())?;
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
        let first = save_turn(&conn,"s","run1",1,"planner_a","专家A","暂缓","local",None,"INITIAL",&[]).unwrap();
        let second = save_turn(&conn,"s","run1",1,PRACTICE,"实践顾问","若到账可试点","local",Some(&first),"RESPONDED",&["e".into()]).unwrap();
        let rows = store::query_json(&conn,"SELECT id,meta FROM dc_messages WHERE session_id='s' ORDER BY seq",&[]).unwrap();
        assert_eq!(rows[0]["id"], first);
        assert_eq!(rows[1]["id"], second);
        assert_eq!(rows[1]["meta"]["reply_to_message_id"], first);
        assert_eq!(rows[1]["meta"]["discussion_round"], 1);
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
    fn joint_round_is_an_exchange_and_stops_at_requested_bound() {
        let experts = vec!["planner_a".to_string(), "planner_b".to_string()];
        let roster = vec![experts[0].clone(), experts[1].clone(), PRACTICE.into(), HISTORY.into()];
        assert_eq!(turn_order("JOINT_GROUP",1,&roster,&experts),
            vec!["planner_a",PRACTICE,"planner_a",HISTORY,"planner_b"].into_iter().map(str::to_string).collect::<Vec<_>>());
        assert_eq!(turn_order("JOINT_GROUP",2,&roster,&experts),roster);
        assert_eq!(turn_order("JOINT_GROUP",3,&roster,&experts),roster);
        assert_eq!(turn_order("EXPERT_CONTINUE",1,&experts,&experts),experts);
    }
}
