//! 决策委员会编排引擎（V6.0 §2 / §6.4）。
//!
//! 设计要点：
//! - 阶段与状态转换由 Rust 决定，不信任模型自述（§6.4）；
//! - 每个关键阶段落盘检查点，重启后可看到真实进度，不会假装完成；
//! - 全部调用走 `ai_provider` 现有免费队列，绝不自动使用收费模型（§5.3）；
//! - 并行只用于"互不读取"的独立提案与独立审查，避免上下文互相污染。

use crate::deepseek_client::AIConfig;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

use super::{evidence, prompt, render, roles, store};

// ── 阶段与状态常量 ───────────────────────────────────────────────

pub const STAGE_CREATED: &str = "CREATED";
pub const STAGE_TRIAGE: &str = "TRIAGE";
pub const STAGE_EVIDENCE: &str = "EVIDENCE_PREP";
pub const STAGE_PROPOSALS: &str = "INDEPENDENT_PROPOSALS";
pub const STAGE_AUDIT: &str = "AUDIT";
pub const STAGE_CHALLENGE: &str = "TARGETED_CHALLENGE";
pub const STAGE_REVISE: &str = "REVISE";
pub const STAGE_SYNTHESIZE: &str = "SYNTHESIZE";
pub const STAGE_REPORT_REVIEW: &str = "REPORT_REVIEW";
pub const STAGE_AWAIT_HUMAN: &str = "AWAIT_HUMAN";

pub const STATUS_RUNNING: &str = "RUNNING";
pub const STATUS_AWAIT_HUMAN: &str = "AWAIT_HUMAN";
pub const STATUS_FAILED: &str = "FAILED";
pub const STATUS_CANCELLED: &str = "CANCELLED";

pub fn stage_order() -> Vec<&'static str> {
    vec![
        STAGE_CREATED,
        STAGE_TRIAGE,
        STAGE_EVIDENCE,
        STAGE_PROPOSALS,
        STAGE_AUDIT,
        STAGE_CHALLENGE,
        STAGE_REVISE,
        STAGE_SYNTHESIZE,
        STAGE_REPORT_REVIEW,
        STAGE_AWAIT_HUMAN,
    ]
}

// ── 运行时控制（暂停 / 取消） ─────────────────────────────────────

#[derive(Default)]
pub struct Runtime {
    pub paused: AtomicBool,
    pub cancelled: AtomicBool,
    pub running: AtomicBool,
}

fn registry() -> &'static Mutex<std::collections::HashMap<String, Arc<Runtime>>> {
    static REG: OnceLock<Mutex<std::collections::HashMap<String, Arc<Runtime>>>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

pub fn runtime(session_id: &str) -> Arc<Runtime> {
    let mut map = registry().lock().unwrap();
    map.entry(session_id.to_string())
        .or_insert_with(|| Arc::new(Runtime::default()))
        .clone()
}

pub fn forget(session_id: &str) {
    registry().lock().unwrap().remove(session_id);
}

fn emit(app: &AppHandle, session_id: &str, stage: &str, status: &str, message: &str) {
    publish(app, session_id, json!({
        "session_id": session_id, "stage": stage, "status": status, "message": message
    }));
}

fn publish(app: &AppHandle, _session_id: &str, payload: Value) {
    let _ = app.emit("dc-progress", payload);
}

async fn gate(rt: &Runtime, app: &AppHandle, session_id: &str, stage: &str) -> Result<(), String> {
    loop {
        if rt.cancelled.load(Ordering::SeqCst) {
            return Err("CANCELLED".into());
        }
        if !rt.paused.load(Ordering::SeqCst) {
            return Ok(());
        }
        emit(app, session_id, stage, "PAUSED", "已暂停，等待恢复");
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
}

// ── 数据库写入小工具 ─────────────────────────────────────────────

fn set_stage(conn: &rusqlite::Connection, session_id: &str, stage: &str, progress: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE dc_sessions SET stage=?1, progress=?2, updated_at=?3 WHERE id=?4",
        rusqlite::params![stage, progress, store::now(), session_id],
    )
    .map_err(|e| format!("更新阶段失败：{e}"))?;
    Ok(())
}

fn set_status(conn: &rusqlite::Connection, session_id: &str, status: &str, failure: Option<&str>) -> Result<(), String> {
    conn.execute(
        "UPDATE dc_sessions SET status=?1, failure=?2, updated_at=?3 WHERE id=?4",
        rusqlite::params![status, failure, store::now(), session_id],
    )
    .map_err(|e| format!("更新会话状态失败：{e}"))?;
    Ok(())
}

fn next_seq(conn: &rusqlite::Connection, session_id: &str) -> i64 {
    conn.query_row(
        "SELECT COALESCE(MAX(seq),0)+1 FROM dc_messages WHERE session_id=?1",
        [session_id],
        |r| r.get(0),
    )
    .unwrap_or(1)
}

fn add_message(
    conn: &rusqlite::Connection,
    session_id: &str,
    role_id: &str,
    role_name: &str,
    phase: &str,
    kind: &str,
    content: &str,
    model: &str,
    meta: Value,
) -> Result<(), String> {
    let seq = next_seq(conn, session_id);
    conn.execute(
        "INSERT INTO dc_messages(id,session_id,seq,role_id,role_name,phase,kind,content,model,meta,created_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        rusqlite::params![
            store::uid("msg"), session_id, seq, role_id, role_name, phase, kind, content, model,
            meta.to_string(), store::now()
        ],
    )
    .map_err(|e| format!("写入讨论记录失败：{e}"))?;
    Ok(())
}

fn record_call(
    session_id: &str,
    phase: &str,
    role_id: &str,
    requested: &str,
    actual: &str,
    latency: i64,
    usage: Value,
    status: &str,
    error: Option<&str>,
) {
    if let Ok(conn) = store::open() {
        let _ = conn.execute(
            "INSERT INTO dc_api_calls(id,session_id,phase,role_id,requested_model,actual_model,latency_ms,usage,status,error,created_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            rusqlite::params![
                store::uid("call"), session_id, phase, role_id, requested, actual, latency,
                usage.to_string(), status, error, store::now()
            ],
        );
    }
}

// ── 单次模型调用 ─────────────────────────────────────────────────

/// 拒绝任何收费路径：委员会只允许 OpenRouter 免费队列。
fn load_free_config() -> Result<AIConfig, String> {
    let config = crate::deepseek_client::load_ai_config();
    if config.provider != "openrouter" {
        return Err(
            "当前 AI 服务不是 OpenRouter。决策委员会只使用免费模型，不会自动切换到收费服务；请在「配置 AI 服务」里保留免费默认项后再试。"
                .into(),
        );
    }
    if config.api_key.trim().is_empty() {
        return Err("尚未配置 OpenRouter API Key，请先在「配置 AI 服务」中填写。".into());
    }
    Ok(config)
}

async fn ask(
    app: &AppHandle,
    config: &AIConfig,
    session_id: &str,
    phase: &str,
    role_id: &str,
    system: &str,
    user: &str,
    max_tokens: u32,
) -> Result<(Value, String), String> {
    // 实测（2026-10-24，nemotron 免费端点）：一次结构化回答会先花约 300 个
    // reasoning token，900 的预算直接撞长度上限并触发模型切换。所以这里
    // 允许一次"加预算重试"，而不是把一个可救的截断判成失败。
    let mut budget = max_tokens;
    let mut last_error = String::new();
    for attempt in 0..2 {
        let body = json!({
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": user}
            ],
            "max_tokens": budget,
            "temperature": 0.35
        });
        let started = Instant::now();
        let progress_app = app.clone();
        let progress_sid = session_id.to_string();
        let progress_phase = phase.to_string();
        let progress = move |message: &str| {
            publish(&progress_app, &progress_sid, json!({
                "session_id": progress_sid,
                "phase": progress_phase,
                "message": message,
                "status": "RUNNING"
            }));
        };
        let response = crate::ai_provider::chat_progress(config, body, 240, &progress).await;
        let latency = started.elapsed().as_millis() as i64;

        match response {
            Ok(value) => {
                let model = value["routed_model"].as_str().unwrap_or(&config.model).to_string();
                let usage = value["usage"].clone();
                let content = value["choices"][0]["message"]["content"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                match prompt::parse_json(&content) {
                    Ok(data) => {
                        record_call(session_id, phase, role_id, &config.model, &model, latency, usage, "OK", None);
                        return Ok((data, model));
                    }
                    Err(error) => {
                        record_call(
                            session_id, phase, role_id, &config.model, &model, latency, usage,
                            "BAD_JSON",
                            Some(&format!("{error}；原始开头：{}", content.chars().take(200).collect::<String>())),
                        );
                        return Err(format!("{role_id} 输出结构不可解析（{error}）。该轮未采用其结果。"));
                    }
                }
            }
            Err(error) => {
                let safe = error.replace(&config.api_key, "[redacted]");
                let truncated = safe.contains("长度上限") || safe.contains("length");
                if truncated && attempt == 0 && budget < 8000 {
                    record_call(session_id, phase, role_id, &config.model, "", latency, Value::Null, "TRUNCATED", Some(&safe));
                    budget = (budget * 3 / 2).min(8000);
                    publish(app, session_id, json!({
                        "session_id": session_id, "phase": phase, "status": "RUNNING",
                        "message": format!("{role_id} 输出被长度上限截断，正在用 {budget} token 预算重试一次")
                    }));
                    last_error = safe;
                    continue;
                }
                record_call(session_id, phase, role_id, &config.model, "", latency, Value::Null, "FAILED", Some(&safe));
                return Err(safe);
            }
        }
    }
    Err(last_error)
}

// ── 会话数据装载 ─────────────────────────────────────────────────

pub struct Context {
    pub issue: String,
    pub contract: Value,
    pub evidence_rows: Vec<Value>,
    pub pack: String,
    pub role_names: std::collections::HashMap<String, (String, String)>,
}

fn load_context(conn: &rusqlite::Connection, session_id: &str) -> Result<Context, String> {
    let session = store::one(conn, "SELECT * FROM dc_sessions WHERE id=?1", &[&session_id])
        .ok_or_else(|| "会话不存在".to_string())?;
    let contract = store::one(
        conn,
        "SELECT * FROM dc_contracts WHERE session_id=?1 ORDER BY version DESC LIMIT 1",
        &[&session_id],
    )
    .unwrap_or_else(|| json!({}));
    let evidence_rows = store::query_json(
        conn,
        "SELECT * FROM dc_evidence WHERE session_id=?1 ORDER BY created_at",
        &[&session_id],
    )?;
    let pack = evidence::render_pack(&evidence_rows);
    let mut role_names = std::collections::HashMap::new();
    for row in store::query_json(conn, "SELECT id,name,system_prompt FROM dc_roles", &[])? {
        let id = row["id"].as_str().unwrap_or("").to_string();
        role_names.insert(
            id,
            (
                row["name"].as_str().unwrap_or("专家").to_string(),
                row["system_prompt"].as_str().unwrap_or("").to_string(),
            ),
        );
    }
    Ok(Context {
        issue: session["issue_text"].as_str().unwrap_or("").to_string(),
        contract,
        evidence_rows,
        pack,
        role_names,
    })
}

fn split_lines(value: &Value) -> Vec<String> {
    value
        .as_str()
        .map(|text| {
            text.lines()
                .map(|line| line.trim().to_string())
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

/// 渲染成提示词用的简报文本。返回 String 而不是借用结构，避免把临时
/// Vec 的生命周期泄漏到调用方。
fn build_brief(ctx: &Context) -> String {
    let known = split_lines(&ctx.contract["known_facts"]);
    let success = split_lines(&ctx.contract["success_criteria"]);
    let constraints = split_lines(&ctx.contract["hard_constraints"]);
    let missing = split_lines(&ctx.contract["missing_info"]);
    prompt::Briefing {
        issue: &ctx.issue,
        goal: ctx.contract["goal"].as_str().unwrap_or(""),
        scope: ctx.contract["scope"].as_str().unwrap_or(""),
        known_facts: &known,
        success_criteria: &success,
        resources: ctx.contract["resources"].as_str().unwrap_or(""),
        hard_constraints: &constraints,
        missing_info: &missing,
        evidence_pack: &ctx.pack,
    }
    .render()
}

fn role_prompt(ctx: &Context, role_id: &str) -> String {
    ctx.role_names
        .get(role_id)
        .map(|(_, p)| p.clone())
        .unwrap_or_else(|| "你是一位严谨的分析专家。".to_string())
}

fn role_name(ctx: &Context, role_id: &str) -> String {
    ctx.role_names
        .get(role_id)
        .map(|(n, _)| n.clone())
        .unwrap_or_else(|| role_id.to_string())
}

// ── 主流程 ───────────────────────────────────────────────────────

pub fn spawn(app: AppHandle, session_id: String, recheck: Option<(String, String)>) {
    let rt = runtime(&session_id);
    if rt.running.swap(true, Ordering::SeqCst) {
        return;
    }
    rt.paused.store(false, Ordering::SeqCst);
    rt.cancelled.store(false, Ordering::SeqCst);
    // 引擎在独立的 current_thread 运行时里跑：rusqlite 的 Connection 不是 Sync，
    // 若放进多线程 spawn 的 Send future 里会跨 await 持有引用而无法编译。
    // 这里用专用运行时可安全地"单线程持有连接 + 异步等待网络"，且不占用 UI 线程。
    tauri::async_runtime::spawn_blocking(move || {
        let runtime = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(error) => {
                if let Ok(conn) = store::open() {
                    let _ = set_status(&conn, &session_id, STATUS_FAILED, Some(&format!("创建运行时失败：{error}")));
                }
                rt.running.store(false, Ordering::SeqCst);
                forget(&session_id);
                return;
            }
        };
        let result = runtime.block_on(async {
            match recheck {
                Some((focus, role_id)) => run_recheck(&app, &session_id, &rt, &focus, &role_id).await,
                None => run_full(&app, &session_id, &rt).await,
            }
        });
        match result {
            Ok(()) => {}
            Err(error) if error == "CANCELLED" => {
                if let Ok(conn) = store::open() {
                    let _ = set_status(&conn, &session_id, STATUS_CANCELLED, None);
                    let _ = conn.execute(
                        "UPDATE dc_sessions SET cancelled=1, progress='已由用户取消' WHERE id=?1",
                        [&session_id],
                    );
                }
                emit(&app, &session_id, "", STATUS_CANCELLED, "已取消本次讨论");
            }
            Err(error) => {
                if let Ok(conn) = store::open() {
                    let _ = set_status(&conn, &session_id, STATUS_FAILED, Some(&error));
                    let _ = add_message(
                        &conn, &session_id, "system", "系统", "", "error",
                        &format!("本轮已中止：{error}"), "", json!({}),
                    );
                }
                emit(&app, &session_id, "", STATUS_FAILED, &format!("本轮已中止：{error}"));
            }
        }
        rt.running.store(false, Ordering::SeqCst);
        forget(&session_id);
    });
}

async fn run_full(app: &AppHandle, session_id: &str, rt: &Runtime) -> Result<(), String> {
    let config = load_free_config()?;
    let conn = store::open()?;
    set_status(&conn, session_id, STATUS_RUNNING, None)?;
    let _ = conn.execute("UPDATE dc_sessions SET cancelled=0 WHERE id=?1", [&session_id]);
    roles::snapshot(&conn, session_id)?;

    // ── 1. 分诊 + 契约初拟 ─────────────────────────────────────
    gate(rt, app, session_id, STAGE_TRIAGE).await?;
    set_stage(&conn, session_id, STAGE_TRIAGE, "正在理解议题并拆解决策契约")?;
    emit(app, session_id, STAGE_TRIAGE, STATUS_RUNNING, "编排官正在理解议题");

    let ctx = load_context(&conn, session_id)?;
    let brief = build_brief(&ctx);
    let (triage, model) = ask(
        app, &config, session_id, STAGE_TRIAGE, "orchestrator",
        &role_prompt(&ctx, "orchestrator"), &prompt::triage_prompt(&brief), 2600,
    ).await?;

    let triage_tag = prompt::s(&triage, "triage");
    let triage_tag = if triage_tag.is_empty() { "COUNCIL".to_string() } else { triage_tag };
    conn.execute("UPDATE dc_sessions SET triage=?1 WHERE id=?2", rusqlite::params![triage_tag, session_id])
        .map_err(|e| format!("保存分诊结果失败：{e}"))?;

    // 契约 v2：AI 初拟，仍可被用户修改，原始问题永久保留在 v1。
    let contract = &triage["contract"];
    let version: i64 = conn
        .query_row("SELECT COALESCE(MAX(version),0)+1 FROM dc_contracts WHERE session_id=?1", [session_id], |r| r.get(0))
        .unwrap_or(2);
    conn.execute(
        "INSERT INTO dc_contracts(id,session_id,version,immutable_original,goal,scope,known_facts,success_criteria,resources,hard_constraints,missing_info,edited_by,created_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,'orchestrator',?12)",
        rusqlite::params![
            store::uid("ct"), session_id, version, ctx.issue,
            prompt::s(contract, "goal"), prompt::s(contract, "scope"),
            store::text_list(Some(&contract["known_facts"])),
            store::text_list(Some(&contract["success_criteria"])),
            prompt::s(contract, "resources"),
            store::text_list(Some(&contract["hard_constraints"])),
            store::text_list(Some(&contract["missing_info"])),
            store::now()
        ],
    ).map_err(|e| format!("保存决策契约失败：{e}"))?;

    let angles: Vec<(String, String)> = prompt::arr(&triage, "angles")
        .into_iter()
        .map(|a| {
            let role = prompt::s(&a, "role_id");
            let role = if role.is_empty() || role == "general" { "planner_a".to_string() } else { role };
            (prompt::s(&a, "angle"), role)
        })
        .filter(|(angle, _)| !angle.is_empty())
        .take(3)
        .collect();

    add_message(
        &conn, session_id, "orchestrator", "编排官", STAGE_TRIAGE, "triage",
        &format!(
            "议题分诊：{triage_tag}（{}）\n分析角度：{}\n需要先核实：{}",
            prompt::s(&triage, "triage_reason"),
            angles.iter().map(|(a, _)| a.as_str()).collect::<Vec<_>>().join("；"),
            prompt::str_list(&triage, "must_verify").join("；")
        ),
        &model, json!({"triage": triage_tag, "angles": angles.len()}),
    )?;

    // ── 2. 证据准备 ───────────────────────────────────────────
    gate(rt, app, session_id, STAGE_EVIDENCE).await?;
    set_stage(&conn, session_id, STAGE_EVIDENCE, "正在建立证据包")?;
    let ctx = load_context(&conn, session_id)?;
    let summary = evidence::summary(&ctx.evidence_rows);
    add_message(
        &conn, session_id, "evidence_reviewer", "证据核验官", STAGE_EVIDENCE, "evidence_pack",
        &format!(
            "证据包已建立：共 {} 条，已核验 {} 条，未核验 {} 条，冲突 {} 条。本模块未配置联网检索，外部事实一律标注「未联网核验」。",
            summary["total"], summary["verified"], summary["unverified"], summary["conflicted"]
        ),
        "", summary.clone(),
    )?;

    // ── 3. 独立提案（互不读取） ────────────────────────────────
    gate(rt, app, session_id, STAGE_PROPOSALS).await?;
    set_stage(&conn, session_id, STAGE_PROPOSALS, "策论家正在独立提出候选方案")?;
    let brief = build_brief(&ctx);
    let pairs: Vec<(String, String)> = if angles.len() >= 2 {
        angles.clone()
    } else {
        let angle = angles.first().map(|(a, _)| a.clone()).unwrap_or_else(|| "从成本、风险与可执行性综合考虑".to_string());
        vec![(angle.clone(), "planner_a".to_string()), ("从更保守/更慢但更稳的角度".to_string(), "planner_b".to_string())]
    };

    let mut plan_keys: Vec<String> = Vec::new();
    let mut proposal_errors: Vec<String> = Vec::new();
    for (index, (angle, role_id)) in pairs.iter().enumerate().take(3) {
        gate(rt, app, session_id, STAGE_PROPOSALS).await?;
        if index > 0 {
            // 顺序执行以保证免费额度下的稳定性；两次调用之间不共享任何内容。
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        let role = if role_id.starts_with("planner") { role_id.clone() } else { format!("planner_{}", if index == 0 { "a" } else { "b" }) };
        let name = role_name(&ctx, &role);
        emit(app, session_id, STAGE_PROPOSALS, STATUS_RUNNING, &format!("{name} 正在独立提案"));
        match ask(
            app, &config, session_id, STAGE_PROPOSALS, &role,
            &format!("{}\n\n【你的分析角度】{angle}", role_prompt(&ctx, &role)),
            &prompt::proposal_prompt(&brief, angle, &name, index), 3600,
        ).await {
            Ok((data, model)) => {
                let plan_key = format!("P{}", index + 1);
                let plan_id = store::uid("plan");
                conn.execute(
                    "INSERT INTO dc_plans(id,session_id,plan_key,version,angle,title,summary,body,change_reason,parent_id,role_id,model,created_at)
                     VALUES(?1,?2,?3,1,?4,?5,?6,?7,NULL,NULL,?8,?9,?10)",
                    rusqlite::params![
                        plan_id, session_id, plan_key, angle,
                        prompt::s(&data, "title"), prompt::s(&data, "summary"),
                        data.to_string(), role, model, store::now()
                    ],
                ).map_err(|e| format!("保存方案失败：{e}"))?;

                for claim in prompt::arr(&data, "claims").into_iter().take(12) {
                    let text = prompt::s(&claim, "text");
                    if text.is_empty() { continue; }
                    let claim_id = store::uid("clm");
                    conn.execute(
                        "INSERT INTO dc_claims(id,session_id,plan_id,plan_key,text,claim_type,importance,created_at)
                         VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                        rusqlite::params![
                            claim_id, session_id, plan_id, plan_key, text,
                            prompt::s(&claim, "type"), prompt::s(&claim, "importance"), store::now()
                        ],
                    ).ok();
                    for reference in prompt::str_list(&claim, "evidence_refs") {
                        conn.execute(
                            "INSERT OR IGNORE INTO dc_claim_evidence(claim_id,evidence_id) VALUES(?1,?2)",
                            rusqlite::params![claim_id, reference],
                        ).ok();
                    }
                }
                add_message(
                    &conn, session_id, &role, &name, STAGE_PROPOSALS, "proposal",
                    &format!(
                        "【{}】{}\n{}\n\n执行步骤：{}\n成立条件：{}\n最值得先验证：{}",
                        plan_key,
                        prompt::s(&data, "title"),
                        prompt::s(&data, "summary"),
                        prompt::arr(&data, "steps").iter()
                            .map(|s| format!("{}. {}", prompt::s(s, "action"), prompt::s(s, "checkpoint")))
                            .collect::<Vec<_>>().join("；"),
                        prompt::str_list(&data, "conditions").join("；"),
                        prompt::s(&data, "first_verify")
                    ),
                    &model, json!({"plan_key": plan_key}),
                )?;
                plan_keys.push(plan_key);
            }
            Err(error) => proposal_errors.push(format!("{name}: {error}")),
        }
    }

    if plan_keys.len() < 2 {
        return Err(format!(
            "独立提案不足 2 条（成功 {} 条）。委员会不会用单个模型的答案冒充多视角讨论。失败原因：{}",
            plan_keys.len(),
            proposal_errors.join("；")
        ));
    }

    // ── 4. 独立审查 ───────────────────────────────────────────
    gate(rt, app, session_id, STAGE_AUDIT).await?;
    set_stage(&conn, session_id, STAGE_AUDIT, "监察官与质疑官正在独立审查")?;
    let plans_text = plans_digest(&conn, session_id)?;

    let mut reviewers: Vec<(String, String)> = vec![
        ("auditor".into(), "重点检查成本、实施资源、业务适用性与证据是否支撑".into()),
        ("devil".into(), "重点检验隐含假设、被遗漏的替代路径与决定性失败场景".into()),
    ];
    // 用户启用的领域专家参与审查（默认未启用，不产生额外调用）。
    for row in store::query_json(&conn, "SELECT id FROM dc_roles WHERE enabled=1 AND kind='domain'", &[])? {
        if reviewers.len() >= 4 { break; }
        let id = row["id"].as_str().unwrap_or("").to_string();
        if !id.is_empty() {
            let name = role_name(&ctx, &id);
            reviewers.push((id, format!("从{name}的专业角度指出该领域内的硬约束与错误")));
        }
    }

    let mut review_count = 0;
    for (role_id, focus) in reviewers {
        gate(rt, app, session_id, STAGE_AUDIT).await?;
        let name = role_name(&ctx, &role_id);
        emit(app, session_id, STAGE_AUDIT, STATUS_RUNNING, &format!("{name} 正在审查方案"));
        let (data, model) = match ask(
            app, &config, session_id, STAGE_AUDIT, &role_id,
            &role_prompt(&ctx, &role_id),
            &prompt::audit_prompt(&brief, &plans_text, &name, &focus), 3000,
        ).await {
            Ok(value) => value,
            Err(error) => {
                emit(app, session_id, STAGE_AUDIT, "WARN", &format!("{name} 本轮未返回可用意见：{error}"));
                continue;
            }
        };

        for review in prompt::arr(&data, "reviews").into_iter().take(8) {
            let mut content = prompt::s(&review, "issue");
            if content.is_empty() { continue; }
            if !prompt::s(&review, "basis").is_empty() {
                content.push_str(&format!("\n依据：{}", prompt::s(&review, "basis")));
            }
            if !prompt::s(&review, "suggested_fix").is_empty() {
                content.push_str(&format!("\n修正建议：{}", prompt::s(&review, "suggested_fix")));
            }
            conn.execute(
                "INSERT INTO dc_reviews(id,session_id,reviewer_id,reviewer_name,target_type,target_id,verdict,severity,content,created_at)
                 VALUES(?1,?2,?3,?4,'plan',?5,?6,?7,?8,?9)",
                rusqlite::params![
                    store::uid("rev"), session_id, role_id, name,
                    prompt::s(&review, "plan_key"), prompt::s(&review, "verdict"),
                    prompt::s(&review, "severity"), content, store::now()
                ],
            ).map_err(|e| format!("保存审查意见失败：{e}"))?;
            review_count += 1;
            add_message(
                &conn, session_id, &role_id, &name, STAGE_AUDIT, "review",
                &format!(
                    "针对 {} {}：{}\n依据：{}\n建议：{}",
                    prompt::s(&review, "plan_key"), prompt::s(&review, "verdict"), prompt::s(&review, "issue"),
                    prompt::s(&review, "basis"), prompt::s(&review, "suggested_fix")
                ),
                &model, json!({"verdict": prompt::s(&review, "verdict"), "severity": prompt::s(&review, "severity")}),
            )?;
        }
        for dispute in prompt::arr(&data, "disputes").into_iter().take(4) {
            let topic = prompt::s(&dispute, "topic");
            if topic.is_empty() { continue; }
            conn.execute(
                "INSERT INTO dc_disputes(id,session_id,topic,plan_key,claim_id,offense,defense,status,resolution,created_at,updated_at)
                 VALUES(?1,?2,?3,?4,NULL,?5,?6,'待核实',NULL,?7,?7)",
                rusqlite::params![
                    store::uid("dsp"), session_id, topic, prompt::s(&dispute, "plan_key"),
                    prompt::s(&dispute, "offense"), prompt::s(&dispute, "defense"), store::now()
                ],
            ).map_err(|e| format!("保存争议失败：{e}"))?;
        }
        if !prompt::str_list(&data, "failure_modes").is_empty() {
            add_message(
                &conn, session_id, &role_id, &name, STAGE_AUDIT, "failure_mode",
                &format!("决定性失效条件：{}", prompt::str_list(&data, "failure_modes").join("；")),
                &model, json!({}),
            )?;
        }
    }

    if review_count == 0 {
        add_message(
            &conn, session_id, "system", "系统", STAGE_AUDIT, "notice",
            "本轮独立审查未产出可用意见（模型失败或未给出具体缺陷）。这属于「审查缺失」，不能当作「已通过」。",
            "", json!({}),
        )?;
    }

    // ── 5. 定向质询 ───────────────────────────────────────────
    gate(rt, app, session_id, STAGE_CHALLENGE).await?;
    set_stage(&conn, session_id, STAGE_CHALLENGE, "正在针对未决争议做定向核验")?;
    let disputes = store::query_json(
        &conn,
        "SELECT * FROM dc_disputes WHERE session_id=?1 AND status='待核实' ORDER BY created_at LIMIT 5",
        &[&session_id],
    )?;
    let mut resolved_text = String::from("（无未决争议）");
    if !disputes.is_empty() {
        let dispute_text = disputes
            .iter()
            .map(|d| format!("- {}（涉及 {}）：质疑={}；可能的辩护={}；核验办法={}",
                d["topic"].as_str().unwrap_or(""), d["plan_key"].as_str().unwrap_or("全部方案"),
                d["offense"].as_str().unwrap_or(""), d["defense"].as_str().unwrap_or(""), ""))
            .collect::<Vec<_>>()
            .join("\n");
        match ask(
            app, &config, session_id, STAGE_CHALLENGE, "evidence_reviewer",
            &role_prompt(&ctx, "evidence_reviewer"),
            &prompt::challenge_prompt(&brief, &plans_text, &dispute_text, "证据核验官"), 2600,
        ).await {
            Ok((data, model)) => {
                let mut lines: Vec<String> = Vec::new();
                for response in prompt::arr(&data, "responses").into_iter().take(6) {
                    let topic = prompt::s(&response, "dispute_topic");
                    let position = prompt::s(&response, "position");
                    let basis = prompt::s(&response, "basis");
                    let concede = response["concede"].as_bool().unwrap_or(false);
                    // 只有引用到具体证据编号或本地计算，才允许把争议标为"已通过证据解决"。
                    let has_concrete = basis.contains("ev_") || basis.contains("calc_");
                    let status = if has_concrete { "已通过证据解决" } else if concede { "仍有分歧" } else { "需要用户确认" };
                    let resolution = format!(
                        "{position}（依据：{basis}）{}",
                        if has_concrete { "" } else { "；依据未落到具体证据编号或本地计算，仍属判断而非已验证事实" }
                    );
                    conn.execute(
                        "UPDATE dc_disputes SET status=?1, resolution=?2, updated_at=?3 WHERE session_id=?4 AND topic=?5",
                        rusqlite::params![status, resolution, store::now(), session_id, topic],
                    ).ok();
                    lines.push(format!("{topic} → {status}"));
                    add_message(
                        &conn, session_id, "evidence_reviewer", "证据核验官", STAGE_CHALLENGE, "challenge",
                        &format!("争议「{topic}」：{position}\n依据：{basis}\n处置：{status}"), &model,
                        json!({"status": status}),
                    )?;
                }
                if lines.is_empty() { lines.push("模型未给出可定位的争议回应，全部争议保持待核实".into()); }
                resolved_text = lines.join("\n");
            }
            Err(error) => {
                add_message(
                    &conn, session_id, "system", "系统", STAGE_CHALLENGE, "notice",
                    &format!("定向质询未完成：{error}。相关争议保持「待核实」，不会被当作已解决。"), "", json!({}),
                )?;
            }
        }
    }

    // ── 6. 定向修订 ───────────────────────────────────────────
    gate(rt, app, session_id, STAGE_REVISE).await?;
    set_stage(&conn, session_id, STAGE_REVISE, "策论家正在根据审查意见修订")?;
    for plan_key in plan_keys.clone() {
        gate(rt, app, session_id, STAGE_REVISE).await?;
        let Some(plan) = store::one(
            &conn,
            "SELECT * FROM dc_plans WHERE session_id=?1 AND plan_key=?2 ORDER BY version DESC LIMIT 1",
            &[&session_id, &plan_key],
        ) else { continue };
        let reviews = store::query_json(
            &conn,
            "SELECT reviewer_name,verdict,severity,content FROM dc_reviews WHERE session_id=?1 AND target_id=?2",
            &[&session_id, &plan_key],
        )?;
        let review_text = if reviews.is_empty() {
            "（对本方案没有具体审查意见）".to_string()
        } else {
            reviews.iter()
                .map(|r| format!("- {} [{}] {}", r["reviewer_name"].as_str().unwrap_or(""), r["verdict"].as_str().unwrap_or(""), r["content"].as_str().unwrap_or("")))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let role_id = plan["role_id"].as_str().unwrap_or("planner_a").to_string();
        let name = role_name(&ctx, &role_id);
        emit(app, session_id, STAGE_REVISE, STATUS_RUNNING, &format!("{name} 正在修订 {plan_key}"));
        match ask(
            app, &config, session_id, STAGE_REVISE, &role_id,
            &role_prompt(&ctx, &role_id),
            &prompt::revise_prompt(&brief, &plan["body"].to_string(), &review_text, &resolved_text, &name),
            3400,
        ).await {
            Ok((data, model)) => {
                let version: i64 = conn
                    .query_row(
                        "SELECT COALESCE(MAX(version),0)+1 FROM dc_plans WHERE session_id=?1 AND plan_key=?2",
                        rusqlite::params![session_id, plan_key], |r| r.get(0),
                    )
                    .unwrap_or(2);
                let changes = prompt::arr(&data, "changes");
                let change_text = changes.iter()
                    .map(|c| format!("{} → {}（原因：{}｜触发：{}）",
                        prompt::s(c, "from"), prompt::s(c, "to"), prompt::s(c, "why"), prompt::s(c, "trigger")))
                    .collect::<Vec<_>>().join("\n");
                conn.execute(
                    "INSERT INTO dc_plans(id,session_id,plan_key,version,angle,title,summary,body,change_reason,parent_id,role_id,model,created_at)
                     VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                    rusqlite::params![
                        store::uid("plan"), session_id, plan_key, version,
                        plan["angle"].as_str().unwrap_or(""),
                        prompt::s(&data, "title").is_empty().then(|| plan["title"].as_str().unwrap_or("").to_string())
                            .unwrap_or_else(|| prompt::s(&data, "title")),
                        prompt::s(&data, "summary"), data.to_string(), change_text,
                        plan["id"].as_str().unwrap_or(""), role_id, model, store::now()
                    ],
                ).map_err(|e| format!("保存修订方案失败：{e}"))?;
                add_message(
                    &conn, session_id, &role_id, &name, STAGE_REVISE, "revision",
                    &format!("{plan_key} 修订至 v{version}：{}", if change_text.is_empty() { "未说明改动（视为未接受审查意见）".to_string() } else { change_text }),
                    &model, json!({"plan_key": plan_key, "version": version}),
                )?;
            }
            Err(error) => {
                add_message(
                    &conn, session_id, "system", "系统", STAGE_REVISE, "notice",
                    &format!("{plan_key} 修订未完成：{error}。综合时使用上一版并标注该方案未经修订。"), "", json!({}),
                )?;
            }
        }
    }

    synthesize_and_report(app, &config, session_id, rt, &conn).await
}

async fn synthesize_and_report(
    app: &AppHandle,
    config: &AIConfig,
    session_id: &str,
    rt: &Runtime,
    conn: &rusqlite::Connection,
) -> Result<(), String> {
    // ── 7. 综合决策 ───────────────────────────────────────────
    gate(rt, app, session_id, STAGE_SYNTHESIZE).await?;
    set_stage(conn, session_id, STAGE_SYNTHESIZE, "议长正在综合形成首选方案")?;
    emit(app, session_id, STAGE_SYNTHESIZE, STATUS_RUNNING, "议长正在综合形成首选方案");

    let ctx = load_context(conn, session_id)?;
    let brief = build_brief(&ctx);
    let plans_text = plans_digest(conn, session_id)?;
    let reviews = store::query_json(
        conn,
        "SELECT reviewer_name,verdict,severity,content,target_id FROM dc_reviews WHERE session_id=?1 ORDER BY created_at",
        &[&session_id],
    )?;
    let review_text = if reviews.is_empty() {
        "（无审查意见，本次综合缺少交叉质询）".to_string()
    } else {
        reviews.iter()
            .map(|r| format!("- [{}] 针对{} {}：{}", r["reviewer_name"].as_str().unwrap_or(""), r["target_id"].as_str().unwrap_or(""), r["verdict"].as_str().unwrap_or(""), r["content"].as_str().unwrap_or("")))
            .collect::<Vec<_>>().join("\n")
    };
    let disputes = store::query_json(conn, "SELECT * FROM dc_disputes WHERE session_id=?1", &[&session_id])?;
    let dispute_text = if disputes.is_empty() {
        "（无争议记录）".to_string()
    } else {
        disputes.iter()
            .map(|d| format!("- {}：状态={}；{}", d["topic"].as_str().unwrap_or(""), d["status"].as_str().unwrap_or(""), d["resolution"].as_str().unwrap_or("尚未裁决")))
            .collect::<Vec<_>>().join("\n")
    };
    let summary = evidence::summary(&ctx.evidence_rows);

    let (synth, model) = ask(
        app, config, session_id, STAGE_SYNTHESIZE, "leader",
        &role_prompt(&ctx, "leader"),
        &prompt::synthesize_prompt(&brief, &plans_text, &review_text, &dispute_text, &summary.to_string()),
        4200,
    ).await?;

    add_message(
        conn, session_id, "leader", "议长", STAGE_SYNTHESIZE, "synthesis",
        &format!(
            "首选：{}\n{}\n置信度：{}",
            prompt::s(&synth["recommended"], "title"),
            prompt::s(&synth["recommended"], "summary"),
            prompt::s(&synth["recommended"], "confidence")
        ),
        &model, json!({"confidence": prompt::s(&synth["recommended"], "confidence")}),
    )?;

    // ── 8. 报告复核 ───────────────────────────────────────────
    gate(rt, app, session_id, STAGE_REPORT_REVIEW).await?;
    set_stage(conn, session_id, STAGE_REPORT_REVIEW, "报告审核官正在复核")?;
    let ctx = load_context(conn, session_id)?;
    let mut content = render::report_payload(conn, session_id, &synth, &ctx.evidence_rows)?;
    let mut markdown = render::markdown(&content);
    let mut verdict: String;
    let mut review_id: Option<String> = None;
    let mut attempts = 0;
    loop {
        attempts += 1;
        let (review, review_model) = match ask(
            app, config, session_id, STAGE_REPORT_REVIEW, "report_reviewer",
            &role_prompt(&ctx, "report_reviewer"),
            &prompt::report_review_prompt(&render::markdown(&content)), 2200,
        ).await {
            Ok(value) => value,
            Err(error) => {
                add_message(
                    conn, session_id, "system", "系统", STAGE_REPORT_REVIEW, "notice",
                    &format!("报告复核未完成（{error}）。报告将被标记为「未经独立复核」，不能当作已通过。"), "", json!({}),
                )?;
                verdict = "UNREVIEWED".into();
                break;
            }
        };
        verdict = prompt::s(&review, "verdict").to_uppercase();
        if verdict.is_empty() { verdict = "UNREVIEWED".into(); }
        let issues = prompt::arr(&review, "issues");
        let has_high = issues.iter().any(|i| prompt::s(i, "severity").eq_ignore_ascii_case("HIGH"));
        let id = store::uid("rvw");
        conn.execute(
            "INSERT INTO dc_reviews(id,session_id,reviewer_id,reviewer_name,target_type,target_id,verdict,severity,content,created_at)
             VALUES(?1,?2,'report_reviewer','报告审核官','report',?3,?4,?5,?6,?7)",
            rusqlite::params![
                id, session_id, format!("report_attempt_{attempts}"), verdict,
                if has_high { "HIGH" } else { "LOW" },
                issues.iter().map(|i| format!("[{}] {}：{}", prompt::s(i, "area"), prompt::s(i, "severity"), prompt::s(i, "detail"))).collect::<Vec<_>>().join("\n"),
                store::now()
            ],
        ).ok();
        review_id = Some(id.clone());
        add_message(
            conn, session_id, "report_reviewer", "报告审核官", STAGE_REPORT_REVIEW, "report_review",
            &format!("复核结论：{verdict}（第 {attempts} 次）\n{}", prompt::s(&review, "notes")),
            &review_model, json!({"verdict": verdict}),
        )?;

        if verdict == "PASS" || !has_high || attempts >= 2 {
            break;
        }
        // 退回一次：把 HIGH 缺陷作为补充要求重新综合，改动会记录在报告版本里。
        gate(rt, app, session_id, STAGE_SYNTHESIZE).await?;
        let fix_text = issues.iter()
            .filter(|i| prompt::s(i, "severity").eq_ignore_ascii_case("HIGH"))
            .map(|i| format!("- [{}] {}", prompt::s(i, "area"), prompt::s(i, "detail")))
            .collect::<Vec<_>>().join("\n");
        let ctx2 = load_context(conn, session_id)?;
        let (repaired, repair_model) = ask(
            app, config, session_id, STAGE_SYNTHESIZE, "leader",
            &role_prompt(&ctx2, "leader"),
            &format!(
                "{}\n\n【上一版综合结论】\n{}\n\n【报告审核官指出的高危缺陷（必须逐条修正，不得忽略）】\n{fix_text}\n\n请输出修正后的完整 JSON（结构同上）。",
                prompt::synthesize_prompt(&brief, &plans_text, &review_text, &dispute_text, &summary.to_string()),
                synth.to_string()
            ),
            4200,
        ).await?;
        content = render::report_payload(conn, session_id, &repaired, &ctx2.evidence_rows)?;
        markdown = render::markdown(&content);
        add_message(
            conn, session_id, "leader", "议长", STAGE_SYNTHESIZE, "repair",
            &format!("根据报告复核意见修正：{fix_text}"), &repair_model, json!({"attempt": attempts}),
        )?;
    }

    // 复核未通过/未执行的报告照样交付，但用不同状态明确标出，
    // 绝不把「没复核成功」包装成「已通过」（V6.0 §5.6 / §8.J）。
    let report_status = if verdict == "PASS" {
        "DRAFT_PENDING_HUMAN_REVIEW"
    } else {
        "DRAFT_PENDING_HUMAN_REVIEW_FLAGGED"
    };
    let version: i64 = conn
        .query_row("SELECT COALESCE(MAX(version),0)+1 FROM dc_reports WHERE session_id=?1", [session_id], |r| r.get(0))
        .unwrap_or(1);
    conn.execute(
        "INSERT INTO dc_reports(id,session_id,version,content,review_id,status,markdown,created_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
        rusqlite::params![
            store::uid("rpt"), session_id, version, content.to_string(),
            review_id, report_status, markdown, store::now()
        ],
    ).map_err(|e| format!("保存报告失败：{e}"))?;

    set_stage(conn, session_id, STAGE_AWAIT_HUMAN, "报告已生成，等待用户审批")?;
    set_status(conn, session_id, STATUS_AWAIT_HUMAN, None)?;
    emit(app, session_id, STAGE_AWAIT_HUMAN, STATUS_AWAIT_HUMAN, "报告已生成，等待你审批");
    Ok(())
}

/// 定向复议：用户补充资料或点名角色后，只重跑质询→修订→综合→复核。
async fn run_recheck(
    app: &AppHandle,
    session_id: &str,
    rt: &Runtime,
    focus: &str,
    role_id: &str,
) -> Result<(), String> {
    let config = load_free_config()?;
    let conn = store::open()?;
    set_status(&conn, session_id, STATUS_RUNNING, None)?;
    let ctx = load_context(&conn, session_id)?;
    let brief = build_brief(&ctx);

    let reviewer = if role_id.trim().is_empty() { "devil" } else { role_id };
    conn.execute(
        "INSERT INTO dc_disputes(id,session_id,topic,plan_key,claim_id,offense,defense,status,resolution,created_at,updated_at)
         VALUES(?1,?2,?3,NULL,NULL,?4,NULL,'待核实',NULL,?5,?5)",
        rusqlite::params![
            store::uid("dsp"), session_id,
            format!("用户定向复议：{}", focus.chars().take(80).collect::<String>()),
            focus, store::now()
        ],
    ).ok();

    set_stage(&conn, session_id, STAGE_CHALLENGE, "正在按你的复议要求重新质询")?;
    emit(app, session_id, STAGE_CHALLENGE, STATUS_RUNNING, "正在按你的复议要求重新质询");
    gate(rt, app, session_id, STAGE_CHALLENGE).await?;

    let plans_text = plans_digest(&conn, session_id)?;
    let name = role_name(&ctx, reviewer);
    let (data, model) = ask(
        app, &config, session_id, STAGE_CHALLENGE, reviewer,
        &role_prompt(&ctx, reviewer),
        &format!(
            "{brief}\n\n【现有候选方案】\n{plans_text}\n\n【用户要求定向复议】\n{focus}\n\n\
请只针对这条要求作答，输出 JSON：{{\"reviews\":[{{\"plan_key\":\"\",\"claim_ref\":\"\",\"verdict\":\"PASS|CONCERN|BLOCK\",\"severity\":\"HIGH|MEDIUM|LOW\",\"issue\":\"\",\"basis\":\"\",\"suggested_fix\":\"\",\"verify_action\":\"\"}}],\"disputes\":[],\"failure_modes\":[],\"missing_alternatives\":[]}}"
        ),
        2000,
    ).await?;

    for review in prompt::arr(&data, "reviews").into_iter().take(6) {
        let issue = prompt::s(&review, "issue");
        if issue.is_empty() { continue; }
        conn.execute(
            "INSERT INTO dc_reviews(id,session_id,reviewer_id,reviewer_name,target_type,target_id,verdict,severity,content,created_at)
             VALUES(?1,?2,?3,?4,'plan',?5,?6,?7,?8,?9)",
            rusqlite::params![
                store::uid("rev"), session_id, reviewer, name, prompt::s(&review, "plan_key"),
                prompt::s(&review, "verdict"), prompt::s(&review, "severity"),
                format!("{}\n依据：{}\n建议：{}", issue, prompt::s(&review, "basis"), prompt::s(&review, "suggested_fix")),
                store::now()
            ],
        ).ok();
    }
    add_message(
        &conn, session_id, reviewer, &name, STAGE_CHALLENGE, "recheck",
        &format!("按你的要求复议：{focus}"), &model, json!({"focus": focus}),
    )?;

    // 修订 + 综合 + 复核（复用主流程的后半段）
    set_stage(&conn, session_id, STAGE_REVISE, "正在根据复议意见修订方案")?;
    let reviews = store::query_json(
        &conn,
        "SELECT reviewer_name,verdict,severity,content,target_id FROM dc_reviews WHERE session_id=?1 ORDER BY created_at DESC LIMIT 12",
        &[&session_id],
    )?;
    let review_text = reviews.iter()
        .map(|r| format!("- {} 针对{}：{}", r["reviewer_name"].as_str().unwrap_or(""), r["target_id"].as_str().unwrap_or(""), r["content"].as_str().unwrap_or("")))
        .collect::<Vec<_>>().join("\n");
    for (index, plan_key) in ["P1", "P2"].iter().enumerate() {
        gate(rt, app, session_id, STAGE_REVISE).await?;
        let Some(plan) = store::one(
            &conn,
            "SELECT * FROM dc_plans WHERE session_id=?1 AND plan_key=?2 ORDER BY version DESC LIMIT 1",
            &[&session_id, &plan_key.to_string()],
        ) else { continue };
        let role = plan["role_id"].as_str().unwrap_or(if index == 0 { "planner_a" } else { "planner_b" }).to_string();
        let role_name_text = role_name(&ctx, &role);
        if let Ok((data, rev_model)) = ask(
            app, &config, session_id, STAGE_REVISE, &role,
            &role_prompt(&ctx, &role),
            &prompt::revise_prompt(&brief, &plan["body"].to_string(), &review_text, &format!("用户复议要求：{focus}"), &role_name_text),
            2400,
        ).await {
            let version: i64 = conn
                .query_row("SELECT COALESCE(MAX(version),0)+1 FROM dc_plans WHERE session_id=?1 AND plan_key=?2", rusqlite::params![session_id, plan_key], |r| r.get(0))
                .unwrap_or(2);
            let change_text = prompt::arr(&data, "changes").iter()
                .map(|c| format!("{} → {}（{}）", prompt::s(c, "from"), prompt::s(c, "to"), prompt::s(c, "why")))
                .collect::<Vec<_>>().join("\n");
            conn.execute(
                "INSERT INTO dc_plans(id,session_id,plan_key,version,angle,title,summary,body,change_reason,parent_id,role_id,model,created_at)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                rusqlite::params![
                    store::uid("plan"), session_id, plan_key, version, plan["angle"].as_str().unwrap_or(""),
                    prompt::s(&data, "title"), prompt::s(&data, "summary"), data.to_string(),
                    change_text, plan["id"].as_str().unwrap_or(""), role, rev_model, store::now()
                ],
            ).ok();
        }
    }

    synthesize_and_report(app, &config, session_id, rt, &conn).await
}

/// 把每份方案的最新版本拼成审查输入。
fn plans_digest(conn: &rusqlite::Connection, session_id: &str) -> Result<String, String> {
    let plans = store::query_json(
        conn,
        "SELECT p.* FROM dc_plans p WHERE p.session_id=?1 AND p.version=(
            SELECT MAX(x.version) FROM dc_plans x WHERE x.session_id=p.session_id AND x.plan_key=p.plan_key
         ) ORDER BY p.plan_key",
        &[&session_id],
    )?;
    if plans.is_empty() {
        return Ok("（尚无方案）".to_string());
    }
    Ok(plans.iter().map(|p| {
        let body = p["body"].as_object().cloned().unwrap_or_default();
        let body_value = Value::Object(body);
        format!(
            "【{}】v{}｜{}{}\n摘要：{}\n步骤：{}\n成立条件：{}\n论断：{}\n预算/成本：{}",
            p["plan_key"].as_str().unwrap_or("?"),
            p["version"],
            p["title"].as_str().unwrap_or("未命名"),
            if p["version"].as_i64().unwrap_or(1) > 1 { "（已修订）" } else { "" },
            p["summary"].as_str().unwrap_or(""),
            prompt::arr(&body_value, "steps").iter()
                .map(|s| format!("{}(完成判据:{})", prompt::s(s, "action"), prompt::s(s, "checkpoint")))
                .collect::<Vec<_>>().join("；"),
            prompt::str_list(&body_value, "conditions").join("；"),
            prompt::arr(&body_value, "claims").iter()
                .map(|c| format!("[{}]{}", prompt::s(c, "type"), prompt::s(c, "text")))
                .collect::<Vec<_>>().join("；"),
            prompt::s(&body_value, "cost")
        )
    }).collect::<Vec<_>>().join("\n\n"))
}

/// 供命令层复用的模型状态检查。
pub async fn model_status() -> Value {
    let config = crate::deepseek_client::load_ai_config();
    if config.provider != "openrouter" {
        return json!({
            "provider": config.provider, "usable": false,
            "message": "决策委员会只使用 OpenRouter 免费模型，当前服务商不是 OpenRouter，已拒绝运行以避免产生费用。",
            "routes": []
        });
    }
    let mut gate = crate::ai_provider::account_gate(&config).await;
    gate["routes"] = json!(crate::ai_provider::routes(&config));
    gate["active_model"] = json!(config.model);
    gate["usable"] = json!(gate["key_ok"].as_bool().unwrap_or(false) && !gate["quota_exhausted"].as_bool().unwrap_or(false));
    gate["paid_guard"] = json!("本模块不会自动调用任何收费模型");
    gate
}

// ── A/B/C 对照评测（V6.0 §5.5）────────────────────────────────────
//
// 三种模式严格区分：
//   single  = 单个模型直接回答（基准）
//   chat    = 固定三角色群聊（提案→审查→综合），不按议题选角、不建争议清单
//   council = 本模块的完整证据驱动流程
// 打分只做关键词覆盖粗筛，结果里写明"不能替代人工评审"。

pub fn spawn_eval(app: AppHandle, case_id: String, mode: String) {
    tauri::async_runtime::spawn_blocking(move || {
        let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
            Ok(runtime) => runtime,
            Err(_) => return,
        };
        let _ = runtime.block_on(eval_run(&app, &case_id, &mode));
    });
}

async fn eval_run(app: &AppHandle, case_id: &str, mode: &str) -> Result<(), String> {
    let case = super::cases::find(case_id).ok_or_else(|| "案例不存在".to_string())?;
    let config = load_free_config()?;
    let conn = store::open()?;
    let issue = prompt::s(&case, "issue");
    let session_id = store::uid("eval");
    let now = store::now();
    conn.execute(
        "INSERT INTO dc_sessions(id,title,status,stage,issue_text,entry_mode,triage,progress,failure,paused,cancelled,internal,created_at,updated_at)
         VALUES(?1,?2,'RUNNING','TRIAGE',?3,?4,'EVAL','评测中',NULL,0,0,1,?5,?5)",
        rusqlite::params![session_id, format!("[{case_id}] {issue}"), issue, mode, now],
    ).map_err(|e| format!("创建评测会话失败：{e}"))?;
    conn.execute(
        "INSERT INTO dc_contracts(id,session_id,version,immutable_original,goal,scope,known_facts,success_criteria,resources,hard_constraints,missing_info,edited_by,created_at)
         VALUES(?1,?2,1,?3,NULL,NULL,NULL,NULL,NULL,NULL,NULL,'system',?4)",
        rusqlite::params![store::uid("ct"), session_id, issue, now],
    ).ok();
    for fact in prompt::str_list(&case, "facts") {
        conn.execute(
            "INSERT INTO dc_evidence(id,session_id,kind,title,content,source,source_date,locality,url,accessed_at,hash,confidence,status,limitations,created_by,created_at)
             VALUES(?1,?2,'case_fact',?3,?4,'评测案例事实包',?5,NULL,NULL,NULL,NULL,'CASE',?6,?7,'system',?8)",
            rusqlite::params![
                store::uid("ev"), session_id,
                fact.chars().take(40).collect::<String>(), fact,
                chrono::Local::now().format("%Y-%m-%d").to_string(),
                evidence::USER_ASSERTED,
                "评测用的合成事实，视为已给定前提",
                now
            ],
        ).ok();
    }
    let _ = conn.execute(
        "INSERT INTO dc_preferences(key,value) VALUES(?1,'1') ON CONFLICT(key) DO UPDATE SET value='1'",
        [format!("consent:{session_id}")],
    );
    drop(conn);

    let started = Instant::now();
    let used_model: String;
    let text = match mode {
        "single" => {
            let conn = store::open()?;
            let ctx = load_context(&conn, &session_id)?;
            let brief = build_brief(&ctx);
            let (synth, model) = ask(
                app, &config, &session_id, "EVAL_SINGLE", "leader",
                "你是一位资深顾问。", &prompt::direct_answer_prompt(&brief), 3600,
            ).await?;
            used_model = model;
            let payload = render::report_payload(&conn, &session_id, &synth, &ctx.evidence_rows)?;
            let markdown = render::markdown(&payload);
            conn.execute(
                "INSERT INTO dc_reports(id,session_id,version,content,review_id,status,markdown,created_at)
                 VALUES(?1,?2,1,?3,NULL,'EVAL_SINGLE',?4,?5)",
                rusqlite::params![store::uid("rpt"), session_id, payload.to_string(), markdown, store::now()],
            ).ok();
            markdown
        }
        "chat" => {
            let conn = store::open()?;
            let ctx = load_context(&conn, &session_id)?;
            let brief = build_brief(&ctx);
            let (proposal, model_a) = ask(
                app, &config, &session_id, "EVAL_CHAT", "planner_a",
                &role_prompt(&ctx, "planner_a"),
                &prompt::proposal_prompt(&brief, "从最直观可行的角度", "策论家", 0), 3600,
            ).await?;
            used_model = model_a;
            let plans_text = format!(
                "【P1】{}\n{}\n成立条件：{}",
                prompt::s(&proposal, "title"),
                prompt::s(&proposal, "summary"),
                prompt::str_list(&proposal, "conditions").join("；")
            );
            let (audit, _) = ask(
                app, &config, &session_id, "EVAL_CHAT", "auditor",
                &role_prompt(&ctx, "auditor"),
                &prompt::audit_prompt(&brief, &plans_text, "监察官", "检查证据与执行可行性"), 2600,
            ).await.unwrap_or((json!({"reviews": []}), String::new()));
            let review_text = prompt::arr(&audit, "reviews").iter()
                .map(|r| format!("- [{}] {}", prompt::s(r, "verdict"), prompt::s(r, "issue")))
                .collect::<Vec<_>>().join("\n");
            let (synth, _) = ask(
                app, &config, &session_id, "EVAL_CHAT", "leader",
                &role_prompt(&ctx, "leader"),
                &prompt::synthesize_prompt(&brief, &plans_text, &review_text, "（固定群聊不建争议清单）", &evidence::summary(&ctx.evidence_rows).to_string()),
                4200,
            ).await?;
            let payload = render::report_payload(&conn, &session_id, &synth, &ctx.evidence_rows)?;
            let markdown = render::markdown(&payload);
            conn.execute(
                "INSERT INTO dc_reports(id,session_id,version,content,review_id,status,markdown,created_at)
                 VALUES(?1,?2,1,?3,NULL,'EVAL_CHAT',?4,?5)",
                rusqlite::params![store::uid("rpt"), session_id, payload.to_string(), markdown, store::now()],
            ).ok();
            markdown
        }
        _ => {
            let rt = Runtime::default();
            run_full(app, &session_id, &rt).await?;
            let conn = store::open()?;
            let report = store::one(
                &conn,
                "SELECT markdown FROM dc_reports WHERE session_id=?1 ORDER BY version DESC LIMIT 1",
                &[&session_id],
            )
            .ok_or_else(|| "评测未生成报告".to_string())?;
            used_model = store::one(
                &conn,
                "SELECT actual_model FROM dc_api_calls WHERE session_id=?1 AND status='OK' ORDER BY created_at DESC LIMIT 1",
                &[&session_id],
            )
            .and_then(|v| v["actual_model"].as_str().map(str::to_string))
            .unwrap_or_default();
            report["markdown"].as_str().unwrap_or("").to_string()
        }
    };

    let latency = started.elapsed().as_millis() as i64;
    let scored = super::cases::score(&case, &text);
    let conn = store::open()?;
    conn.execute(
        "INSERT INTO dc_eval_results(id,case_id,mode,session_id,score,detail,latency_ms,model,created_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        rusqlite::params![
            store::uid("evr"), case_id, mode, session_id,
            scored["value"].as_f64(), scored.to_string(), latency, used_model, store::now()
        ],
    ).map_err(|e| format!("保存评测结果失败：{e}"))?;
    conn.execute(
        "UPDATE dc_sessions SET status='EVAL_DONE', stage='DONE', progress='评测完成', updated_at=?1 WHERE id=?2",
        rusqlite::params![store::now(), session_id],
    ).ok();
    emit(app, &session_id, "DONE", "EVAL_DONE", &format!("{case_id}/{mode} 评测完成"));
    Ok(())
}
