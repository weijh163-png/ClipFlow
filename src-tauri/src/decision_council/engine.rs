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
use tauri::AppHandle;
use tauri::Emitter;

use super::{chatmsg, evidence, model_selection, models, prompt, quality_gate, render, roles, store};

// ── 事件出口（真实应用 / 测试静默）─────────────────────────────────
//
// 引擎核心不直接依赖 AppHandle：集成测试没有桌面进程，用一个 Noop 出口就能
// 真实驱动完整流水线（真实模型调用、真实落库），事件推送在测试里跳过。

#[derive(Clone)]
pub enum Sink {
    App(AppHandle),
    Noop,
}

impl Sink {
    fn send(&self, event: &str, payload: Value) {
        if let Sink::App(app) = self {
            let _ = app.emit(event, payload);
        }
    }
}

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

/// 单次模型调用的**外层看门狗**上限（秒）。
///
/// 2026-10-25 实测缺陷 Q：`chat_single` 内部的 reqwest 240 秒超时
/// **未能兜住**一次挂起 20 分钟以上的请求（planner_b 第 3 次尝试，
/// 8000 token 预算），导致整个会议永久卡死、界面毫无提示。
///
/// 这里在最外层用 `tokio::time::timeout` 兜一个**硬上限**：
/// 超时即判该端点本轮不可用，走换端点路径，绝不无限等待。
///
/// 免费池以交互响应为优先：35 秒无首包即冷却该端点并切换下一候选，避免
/// 单一端点的半开连接把整场会议拖到数分钟。
pub const MODEL_CALL_WATCHDOG_SECS: u64 = 35;

pub const STATUS_RUNNING: &str = "RUNNING";
pub const STATUS_AWAIT_HUMAN: &str = "AWAIT_HUMAN";
/// 报告已生成并自动交付（第十一章：不再等待人工审批）。
pub const STATUS_COMPLETED: &str = "COMPLETED";
pub const STATUS_FAILED: &str = "FAILED";
pub const STATUS_CANCELLED: &str = "CANCELLED";

fn published_status(inherited_flag: bool, review_flag: bool, findings: &[quality_gate::Finding]) -> &'static str {
    let (_, gate_flag) = quality_gate::verdict(findings);
    if inherited_flag || review_flag || gate_flag { "PUBLISHED_AUTO_FLAGGED" } else { "PUBLISHED_AUTO" }
}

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

/// 供集成测试（无桌面进程）驱动完整流水线：语义与 spawn 一致，
/// 但用调用方提供的 Sink（测试里为 Noop），并同步等待完成。
pub async fn drive_full(sink: &Sink, session_id: &str) -> Result<(), String> {
    let rt = runtime(session_id);
    if rt.running.swap(true, Ordering::SeqCst) {
        return Err("该会话已有运行中的引擎".into());
    }
    rt.paused.store(false, Ordering::SeqCst);
    rt.cancelled.store(false, Ordering::SeqCst);
    let result = run_full(sink, session_id, &rt).await;
    rt.running.store(false, Ordering::SeqCst);
    forget(session_id);
    result
}

/// 供集成测试同步驱动双镜鉴独立模式，与桌面启动路径共用同一实现。
pub async fn drive_lens_only(sink: &Sink, session_id: &str) -> Result<(), String> {
    let rt = runtime(session_id);
    if rt.running.swap(true, Ordering::SeqCst) {
        return Err("该会话已有运行中的引擎".into());
    }
    rt.paused.store(false, Ordering::SeqCst);
    rt.cancelled.store(false, Ordering::SeqCst);
    let result = run_lens_only(sink, session_id, &rt).await;
    rt.running.store(false, Ordering::SeqCst);
    forget(session_id);
    result
}

/// 供集成测试驱动定向复议（质询→修订→综合→复核）。
pub async fn drive_recheck(sink: &Sink, session_id: &str, focus: &str, role_id: &str) -> Result<(), String> {
    let rt = runtime(session_id);
    if rt.running.swap(true, Ordering::SeqCst) {
        return Err("该会话已有运行中的引擎".into());
    }
    rt.paused.store(false, Ordering::SeqCst);
    rt.cancelled.store(false, Ordering::SeqCst);
    let result = run_recheck(sink, session_id, &rt, focus, role_id).await;
    rt.running.store(false, Ordering::SeqCst);
    forget(session_id);
    result
}

fn emit(sink: &Sink, session_id: &str, stage: &str, status: &str, message: &str) {
    publish(sink, session_id, json!({
        "session_id": session_id, "stage": stage, "status": status, "message": message
    }));
}

fn publish(sink: &Sink, _session_id: &str, payload: Value) {
    sink.send("dc-progress", payload);
}

pub(crate) async fn gate(rt: &Runtime, sink: &Sink, session_id: &str, stage: &str) -> Result<(), String> {
    loop {
        if rt.cancelled.load(Ordering::SeqCst) {
            return Err("CANCELLED".into());
        }
        if !rt.paused.load(Ordering::SeqCst) {
            return Ok(());
        }
        emit(sink, session_id, stage, "PAUSED", "已暂停，等待恢复");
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

/// 供集成测试探针使用：走与引擎完全相同的委员会配置加载路径调用一次模型，
/// 不经过阶段编排。
pub async fn probe_once(system: &str, user: &str, max_tokens: u32) -> Result<Value, String> {
    let config = load_council_config()?;
    let body = json!({
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": user}
        ],
        "max_tokens": max_tokens,
        "temperature": 0.3
    });
    crate::ai_provider::chat(&config, body, 240).await
}

// ── 检查点恢复（V6.1 P0-3）────────────────────────────────────────

/// 会话检查点对应的阶段序号；没有检查点（或不可识别）时从 0 开始。
fn checkpoint_index(conn: &rusqlite::Connection, session_id: &str) -> usize {
    let order = stage_order();
    match store::checkpoint(conn, session_id) {
        Some(stage) => order.iter().position(|s| *s == stage).unwrap_or(0),
        None => 0,
    }
}

/// 从库里恢复分诊出的分析角度（检查点恢复用）；没有则空。
fn load_angles(conn: &rusqlite::Connection, session_id: &str) -> Vec<(String, String)> {
    let text: Option<String> = conn
        .query_row(
            "SELECT angles FROM dc_sessions WHERE id=?1",
            [session_id],
            |r| r.get(0),
        )
        .ok()
        .flatten();
    text.and_then(|t| serde_json::from_str::<Vec<(String, String)>>(&t).ok())
        .unwrap_or_default()
}

/// 应用启动时调用：把"库里有 RUNNING/PAUSED 但本进程没有活引擎"的会话标记为
/// 失败但可从检查点重启。返回被清理的会话数（供启动日志/测试断言）。
pub fn recover_stale_sessions() -> usize {
    let Ok(conn) = store::open() else { return 0 };
    let Ok(stale) = store::stale_running_sessions(&conn) else { return 0 };
    let mut recovered = 0;
    for session_id in stale {
        if runtime(&session_id).running.load(Ordering::SeqCst) {
            continue; // 本进程确有活引擎，不是僵尸
        }
        if set_status(&conn, &session_id, STATUS_FAILED, Some("应用退出导致本次讨论中断（未取消）。可从最近检查点继续，已完成阶段不会重复调用模型。")).is_ok() {
            let _ = conn.execute(
                "UPDATE dc_sessions SET progress='已中断，可从检查点继续' WHERE id=?1",
                [&session_id],
            );
            recovered += 1;
        }
    }
    recovered
}

fn next_seq(conn: &rusqlite::Connection, session_id: &str) -> i64 {
    conn.query_row(
        "SELECT COALESCE(MAX(seq),0)+1 FROM dc_messages WHERE session_id=?1",
        [session_id],
        |r| r.get(0),
    )
    .unwrap_or(1)
}

pub(crate) fn add_message(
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

/// 从失败文本里抽出**实际打到过**的端点名，用于填 `actual_model`。
///
/// 口令要求"请求失败回退是否保留模型/阶段记录"：失败时不能只留一句
/// "模型不可用"，必须能看出是哪个端点失败、失败在哪个阶段。
/// `ai_provider` 把尝试过的端点写进错误文本的审计数组里，这里把它取出来。
fn attempted_models(error: &str) -> String {
    let mut found: Vec<String> = Vec::new();
    let mut rest = error;
    while let Some(pos) = rest.find("\"model\":\"") {
        let after = &rest[pos + 9..];
        match after.find('"') {
            Some(end) => {
                let model = &after[..end];
                if !model.is_empty() && !found.iter().any(|m| m == model) {
                    found.push(model.to_string());
                }
                rest = &after[end..];
            }
            None => break,
        }
    }
    found.join(",")
}

// ── 单次模型调用 ─────────────────────────────────────────────────

/// 外发留痕：记录本次实际外发的字符量、脱敏命中项、提供商与模型。
///
/// 这是"外发预览"的证据面：用户确认时看到的就是这组数字。
/// 永远不写 API Key——这里只写模型名与统计量。
fn record_outbound(
    session_id: &str,
    phase: &str,
    provider: &str,
    model: &str,
    excerpt_count: usize,
    redacted_chars: usize,
    total_chars: usize,
    redaction_note: &str,
) {
    if let Ok(conn) = store::open() {
        let _ = conn.execute(
            "INSERT INTO dc_outbound_previews(id,session_id,provider,model,stage,excerpt_count,redacted_chars,total_chars,redaction_note,confirmed,created_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,0,?10)",
            rusqlite::params![
                store::uid("ob"), session_id, provider, model, phase,
                excerpt_count as i64, redacted_chars as i64, total_chars as i64,
                redaction_note, store::now()
            ],
        );
    }
}

/// 委员会只使用用户当前明确选择的服务。OpenRouter 保持零价队列；DeepSeek
/// 则只允许设置中明确保存的 Flash 或 Pro，绝不隐式切换收费模型。
fn load_council_config() -> Result<AIConfig, String> {
    let config = crate::deepseek_client::load_ai_config();
    if !matches!(config.provider.as_str(), "openrouter" | "deepseek") {
        return Err("决策委员会仅支持 OpenRouter 免费模型或用户主动配置的 DeepSeek 官方 API。".into());
    }
    if config.api_key.trim().is_empty() {
        return Err(format!("尚未配置 {} API Key，请先在「配置 AI 服务」中填写。", if config.provider=="deepseek" {"DeepSeek 官方"} else {"OpenRouter"}));
    }
    Ok(config)
}

/// 「历史抉择镜鉴」专用的发问入口（口径 §5：复用现有引擎的 API 路由、
/// 错误冷却与看门狗，不另起一套 HTTP 流程）。
pub(crate) async fn ask_for_lens(
    sink: &Sink,
    config: &AIConfig,
    session_id: &str,
    phase: &str,
    role_id: &str,
    system: &str,
    user: &str,
    max_tokens: u32,
) -> Result<(Value, String, String), String> {
    // 第十章：镜鉴角色的输出**不得**因为不是 JSON 就被整轮丢弃。
    // 镜鉴侧自己用 `lenient` 三级处理，这里只负责把原文拿回来。
    ask_raw(sink, config, session_id, phase, role_id, system, user, max_tokens).await
}

/// 历史镜鉴专用的委员会配置读取。
pub(crate) fn load_free_config_for_lens() -> Result<AIConfig, String> {
    load_council_config()
}

async fn ask(
    sink: &Sink,
    config: &AIConfig,
    session_id: &str,
    phase: &str,
    role_id: &str,
    system: &str,
    user: &str,
    max_tokens: u32,
) -> Result<(Value, String), String> {
    ask_with(sink, config, session_id, phase, role_id, system, user, max_tokens, true)
        .await
        .map(|(value, model, _raw)| (value, model))
}

/// 与 `ask` 相同，但**不要求**返回 JSON。
///
/// 镜鉴角色的回答有时就是一段连贯的话（这恰恰是第十二章想要的），
/// 若在这里因"不是 JSON"整轮判失败，等于把模型实际产出扔掉 —— 违反第十章。
/// 这里改为原样带回，由 `lenient` 决定怎么展示。
async fn ask_raw(
    sink: &Sink,
    config: &AIConfig,
    session_id: &str,
    phase: &str,
    role_id: &str,
    system: &str,
    user: &str,
    max_tokens: u32,
) -> Result<(Value, String, String), String> {
    ask_with(sink, config, session_id, phase, role_id, system, user, max_tokens, false).await
}

async fn ask_with(
    sink: &Sink,
    config: &AIConfig,
    session_id: &str,
    phase: &str,
    role_id: &str,
    system: &str,
    user: &str,
    max_tokens: u32,
    require_json: bool,
) -> Result<(Value, String, String), String> {
    // 实测（2026-10-24，nemotron 免费端点）：一次结构化回答会先花约 300 个
    // reasoning token，900 的预算直接撞长度上限并触发模型切换。所以这里
    // 允许一次"加预算重试"，而不是把一个可救的截断判成失败。
    //
    // V6.1 P0-3：角色没指定模型时，只用**本场实测通过的端点**，
    // 不走公共目录（那里的 :free 端点大半对本账户 403/404/429）。
    let mut candidates = models::candidates_for(session_id, role_id);
    if let Some(model) = role_model_override(session_id, role_id) {
        candidates.retain(|m|m!=&model); candidates.insert(0,model);
    }
    if !candidates.is_empty() {
        return ask_pinned(sink, config, session_id, phase, role_id, system, user, max_tokens, &candidates, require_json).await;
    }
    ask_inner(sink, config, session_id, phase, role_id, system, user, max_tokens, None, PinnedKind::Assigned, require_json).await
}

/// 用**指定模型候选列表**发问（不读角色覆盖）。
///
/// 角色模型覆盖优先于这里的自动分配——用户显式配置过的角色不该被委员会
/// 的自动分配覆盖。候选列表里第一个失败时自动试下一个（均为实测可用端点），
/// 全部失败才判定该角色失败。
async fn ask_pinned(
    sink: &Sink,
    config: &AIConfig,
    session_id: &str,
    phase: &str,
    role_id: &str,
    system: &str,
    user: &str,
    max_tokens: u32,
    candidates: &[String],
    require_json: bool,
) -> Result<(Value, String, String), String> {
    let fixed=frozen_role_models(session_id).is_some();
    let available=if fixed {models::candidates_for(session_id,role_id)} else {candidates.to_vec()};
    let ordered=ordered_candidates(available,role_model_override(session_id,role_id),fixed);
    let candidates=&ordered;
    if candidates.is_empty() {
        return ask_inner(sink, config, session_id, phase, role_id, system, user, max_tokens, None, PinnedKind::Assigned, require_json).await;
    }
    let mut last_error=String::new();let mut retry_round=0u32;
    // 群聊是串行的：本次被主持人选中的专家独占模型调用权。该专家首选失败时，
    // 只在其已测试候补中切换和退避；成功落库后才会进入下一位专家。
    loop {
        let mut temporary=false;let mut retry_after=0u64;
        for (index,model) in candidates.iter().enumerate(){
            if runtime(session_id).cancelled.load(Ordering::SeqCst){return Err("CANCELLED".into());}
            match ask_inner(sink,config,session_id,phase,role_id,system,user,max_tokens,Some(model),PinnedKind::Assigned,require_json).await {
                Ok(value)=>return Ok(value),Err(error)=>{
                    temporary|=retryable_failure(&error);retry_after=retry_after.max(retry_after_failure(&error).unwrap_or(0));last_error=visible_failure(&error);
                    if index+1<candidates.len(){publish(sink,session_id,json!({"session_id":session_id,"phase":phase,"status":"RUNNING","message":format!("{role_id} 在 {model} 上暂未成功，正在换下一个已测试可用模型")}));}
                }
            }
        }
        if !temporary{return Err(last_error);}
        retry_round=retry_round.saturating_add(1);let wait=retry_after.max((3u64.saturating_mul(1u64<<retry_round.min(4))).min(45));
        publish(sink,session_id,json!({"session_id":session_id,"phase":phase,"status":"RUNNING","message":format!("{role_id} 的已测试候补模型均暂时忙碌，{} 秒后自动继续，不会跳过本专家",wait)}));
        tokio::select!{_ = tokio::time::sleep(Duration::from_secs(wait))=>{},_ = async {while !runtime(session_id).cancelled.load(Ordering::SeqCst){tokio::time::sleep(Duration::from_millis(100)).await;}}=>return Err("CANCELLED".into()),}
    }
}
fn retryable_failure(error:&str)->bool{
    error.contains("[retryable=true]")
        || crate::ai_provider::transient_error(error)
        // 流式免费端点偶发在首个 token 前停滞，或连接建立阶段直接断开。
        // 这不是角色答案无效，更不是配置永久错误；当前专家应先在同一批
        // 已测候补中重试，不能把一次短暂网络/路由波动升级为整场会议失败。
        || error.contains("模型输出超时或停滞")
        || error.contains("模型连接失败")
        || error.contains("请求挂起")
        || error.contains("连接超时")
}
fn retry_after_failure(error:&str)->Option<u64>{error.split("[retry_after=").nth(1)?.split(']').next()?.parse().ok()}
fn visible_failure(error:&str)->String{error.split(" [retryable=").next().unwrap_or(error).trim().to_string()}

/// 读取本场角色快照里的模型覆盖（冻结配置，避免会话中途改角色影响可复现性）。
fn ordered_candidates(mut available:Vec<String>,preferred:Option<String>,fixed:bool)->Vec<String>{
    if let Some(model)=preferred {if available.contains(&model)||fixed {available.retain(|m|m!=&model);available.insert(0,model);}}
    available
}
fn frozen_role_models(session_id:&str)->Option<Value>{
    let conn=store::open().ok()?;
    let text:String=conn.query_row("SELECT model_roster FROM dc_sessions WHERE id=?1",[session_id],|r|r.get(0)).ok()?;
    let roster:Value=serde_json::from_str(&text).ok()?;
    roster["role_models"].as_object().map(|_|roster["role_models"].clone())
}
fn role_model_override(session_id: &str, role_id: &str) -> Option<String> {
    if let Some(model)=frozen_role_models(session_id).and_then(|v|v[role_id].as_str().map(str::to_string)){return Some(model);}
    let conn = store::open().ok()?;
    let snap: Option<String> = conn
        .query_row(
            "SELECT snapshot FROM dc_role_snapshots WHERE session_id=?1 ORDER BY created_at DESC LIMIT 1",
            [session_id],
            |r| r.get(0),
        )
        .ok();
    let roles: Vec<Value> = snap
        .as_deref()
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or_default();
    let from_snapshot = roles
        .iter()
        .find(|r| r["id"].as_str() == Some(role_id))
        .and_then(|r| r["model_override"].as_str())
        .map(str::to_string)
        .filter(|m| !m.is_empty());
    if from_snapshot.is_some() {
        return from_snapshot;
    }
    // 快照缺失（测试或历史会话）时回退到角色库当前值。
    conn.query_row(
        "SELECT model_override FROM dc_roles WHERE id=?1",
        [role_id],
        |r| r.get::<_, Option<String>>(0),
    )
    .ok()
    .flatten()
    .filter(|m| !m.is_empty())
}

/// 用户对"指定模型不可用"的回退策略：fail（默认，明确失败不静默换模型）
/// 或 auto（回退到自动免费队列，并在消息与调用记录里标注）。
fn override_fallback_policy() -> String {
    store::open()
        .ok()
        .and_then(|conn| {
            conn.query_row(
                "SELECT value FROM dc_preferences WHERE key='override_fallback'",
                [],
                |r| r.get::<_, String>(0),
            )
            .ok()
        })
        .unwrap_or_else(|| "fail".to_string())
}

/// 定点调用的两种语义，回退策略完全不同。
#[derive(Clone, Copy, PartialEq)]
enum PinnedKind {
    /// 用户在角色里显式指定的模型：不可用时按用户偏好（fail/auto）处理，
    /// 绝不无提示换模型。
    UserOverride,
    /// 委员会实测后自动分配的模型：不可用时换下一个实测可用模型，
    /// 因为这些模型本来就在同一批实测通过的集合里，不存在"擅自换模型"。
    Assigned,
}

/// 单次模型调用的**外层看门狗**结果。
///
/// 见 `MODEL_CALL_WATCHDOG_SECS` 的说明：这是为了兜住"请求挂起不返回"的情况，
/// 让会议永远不会无限期卡在某一次调用上。
#[derive(Debug)]
enum Watchdog<T> {
    /// 调用在时限内返回（可能是业务失败，如 HTTP 429）。
    Finished(Result<T, crate::ai_provider::CallFailure>),
    /// 超过时限仍未返回 —— 视为该端点本轮不可用。
    TimedOut,
}

/// 用外层看门狗包裹一次模型调用。
///
/// 2026-10-25 实测缺陷 Q：`reqwest` 自带的 240 秒 request timeout
/// 未能兜住一次挂起 20 分钟以上的请求（8000 token 预算的 planner_b 调用），
/// 会议就此永久卡死。这里在**最外层**再兜一个硬上限。
async fn with_watchdog<T>(
    fut: impl std::future::Future<Output = Result<T, crate::ai_provider::CallFailure>>,
) -> Watchdog<T> {
    with_watchdog_secs(MODEL_CALL_WATCHDOG_SECS, fut).await
}

/// 可指定时限的看门狗（测试用短时限，生产走 `with_watchdog`）。
async fn with_watchdog_secs<T>(
    secs: u64,
    fut: impl std::future::Future<Output = Result<T, crate::ai_provider::CallFailure>>,
) -> Watchdog<T> {
    match tokio::time::timeout(Duration::from_secs(secs), fut).await {
        Ok(result) => Watchdog::Finished(result),
        Err(_elapsed) => Watchdog::TimedOut,
    }
}

/// 免费模型的 `max_tokens` 同时会被推理与正文消耗。长 JSON 若只靠服务端
/// 截止，容易在最后一个数组或括号处断开；按阶段给出可完成的正文上限，
/// 并明确“先闭合 JSON”，能显著减少无效重试。
fn output_budget_instruction(phase: &str) -> String {
    let (limit, shape) = match phase {
        "DISCUSSION_SELECT" => (180, "只给一个角色、一个原因；不要复述上下文。"),
        "TRIAGE" | "CONTRACT" => (800, "每个数组最多 3 项；每项最多一句。"),
        "INDEPENDENT_PROPOSALS" | "RECHECK_REVISION" => (1100, "steps 与 claims 各最多 4 项，risks 与 conditions 各最多 2 项；每个字符串最多约 60 字。"),
        "REVISE" => (900, "只保留修订后必需的 steps/claims（各最多 3 项）与 changes（最多 2 项）；不得逐段复写上一版方案。"),
        "AUDIT" | "CHALLENGE" => (700, "reviews/responses 最多 3 项，争议与失效条件各最多 2 项；每项只写一个可核验要点。"),
        "SYNTHESIZE" | "REPORT" => (1100, "steps 最多 4 项，备选/不选理由/前提/预警各最多 2 项；流程图节点最多 4 个、边最多 3 条，且不得重复步骤内容。"),
        "REPORT_REVIEW" => (360, "issues 最多 3 项；notes 只写一句结论。"),
        "DISCUSSION" => (500, "只回应当前问题；最多 3 个要点。"),
        _ => (700, "数组最多 3 项，每项最多一句。"),
    };
    format!(
        "【输出长度纪律】本次 JSON 的说明性中文总量控制在约 {limit} 字以内；先给关键结论和必要字段，再补充理由。{shape} 必须在 token 上限前输出完整、可解析的 JSON（包括所有右括号）；宁可删去次要展开，也不能输出半截 JSON。"
    )
}

async fn ask_inner(
    sink: &Sink,
    config: &AIConfig,
    session_id: &str,
    phase: &str,
    role_id: &str,
    system: &str,
    user: &str,
    max_tokens: u32,
    pinned: Option<&str>,
    kind: PinnedKind,
    require_json: bool,
) -> Result<(Value, String, String), String> {
    let mut budget = max_tokens;
    let mut last_error = String::new();
    // 第十章：JSON 解析失败时不要立刻放弃整轮。实测免费端点常先输出一段
    // 分析再给 JSON，或干脆忘了 JSON。这里允许追加一次「只输出 JSON」的
    // 硬要求重试一次 —— 救回来的概率很高，成本只是一次调用。
    let mut user = user.to_string();
    let mut json_only_retried = false;
    // 角色指定了免费模型时，第一轮走定点调用：不静默换模型（V6.1 验收 E）。
    let mut pinned = pinned.map(str::to_string);
    // 最终兜底：无论 system 从哪条路径来（角色提示词、阶段内联提示词、
    // 模型探针），都保证带上全局表达规则。`with_plain_language_rule` 是
    // 幂等的，已经带过的不会重复追加。
    let system = format!("{}\n{}", prompt::with_plain_language_rule(system), output_budget_instruction(phase));
    for attempt in 0..3 {
        if runtime(session_id).cancelled.load(Ordering::SeqCst) {return Err("CANCELLED".into());}
        let mut body = json!({
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": &user}
            ],
            "max_tokens": budget,
            "temperature": 0.35
        });
        let planned_model=pinned.as_deref().unwrap_or(&config.model);
        if model_selection::disable_reasoning(config,planned_model){body["reasoning"]=json!({"enabled":false});}
        let started = Instant::now();
        let progress_sink = sink.clone();
        let progress_sid = session_id.to_string();
        let progress_phase = phase.to_string();
        let progress = move |message: &str| {
            publish(&progress_sink, &progress_sid, json!({
                "session_id": progress_sid,
                "phase": progress_phase,
                "message": message,
                "status": "RUNNING"
            }));
        };
        // 草稿只用于让用户看见当前专家正在形成哪一句话；没有完整结束标记
        // 就绝不写入消息、也绝不传给主席，避免把截断半句当成会议事实。
        let stream_sink = sink.clone();
        let stream_sid = session_id.to_string();
        let stream_phase = phase.to_string();
        let stream_role = role_id.to_string();
        let delta = move |part: &str| publish(&stream_sink, &stream_sid, json!({
            "session_id": stream_sid, "phase": stream_phase, "role_id": stream_role,
            "status": "STREAMING", "delta": part
        }));
        // 外发留痕（V6.1 P1）：每次真正把文本交给服务商前，记录实际外发量与
        // 脱敏情况。密钥永远不写库（config.api_key 只在内存里替换）。
        //
        // 字段口径：excerpt_count = 命中的脱敏规则条数；
        // redacted_chars = 脱敏**后**文本的字符数；
        // total_chars = 脱敏前原文的字符数。
        //
        // 2026-10-24 记录：此前库里出现"脱敏字符数 > 原文长度"的自相矛盾，
        // 根因不是这里的字段映射，而是脱敏器把整篇正文逐字符打烂
        // （每 1 位数字/字母被替换成 7—8 字符的掩码）——已修，见 evidence.rs。
        let outbound = evidence::redact(&user);
        record_outbound(
            session_id,
            phase,
            &config.provider,
            &pinned.clone().unwrap_or_else(|| config.model.clone()),
            outbound.1.len(),
            outbound.0.chars().count(),
            user.chars().count(),
            &outbound.1.join("；"),
        );
        let request = async { match pinned.as_deref() {
            Some(model) => {
                // 定点路径：单模型直连，强制零价 provider，不走回退队列。
                // chat_single 返回结构化 CallFailure（含状态码/Retry-After）。
                //
                // V6.1 P0-3：429 是上游**瞬时**限流，不是端点坏了。
                // 2026-10-24 实测：poolside/laguna 偶发 429，若直接判失败，
                // 策论人整条腿就废了（实测导致"独立提案不足 2 条"）。
                // 这里对 429 做有限次退避重试，重试仍失败才如实判失败。
                loop {
                    // V6.1 缺陷 Q（2026-10-25 实测）：**外层看门狗超时**。
                    //
                    // 实测：planner_b 在 lightning 上第 3 次尝试（8000 token 预算）
                    // 的 HTTP 请求**挂起 20 分钟以上零进展**，
                    // `chat_single` 内部的 `reqwest` 240 秒超时**没有兜住**，
                    // 整个评测/会议就永久卡在那里，用户界面上毫无提示。
                    //
                    // 不能再依赖单一层的超时：`reqwest` 的 request timeout
                    // 只保证"请求-响应"这一段，网络层出现半开连接、
                    // 服务端挂起不返回、代理层吞掉连接重置时都可能失效。
                    // 这里在**最外层**用 `tokio::time::timeout` 兜一个硬上限，
                    // 超时即视为该端点本轮失败，走换端点路径，不让会议卡死。
                    // 已通过短探针的免费模型不应让一个无首字的半开连接占用数分钟；
                    // 流内仍有首包/空闲监测，120 秒仅兜住完全挂死的外层调用。
                    match with_watchdog_secs(120, async {
                        crate::ai_provider::council_chat_single_with_delta(config, model, body.clone(), &progress, &delta).await
                            .map(|value|(value,0u64))
                    })
                    .await
                    {
                        Watchdog::Finished(Ok((value, _ms))) => break Ok(value),
                        Watchdog::Finished(Err(failure)) => break Err(failure),
                        Watchdog::TimedOut => {
                            // 看门狗超时：如实判该端点本轮不可用，交由调用方换端点。
                            let message = format!(
                                "{model} 在 {} 秒内未返回（请求挂起），本轮判定该端点不可用",
                                120
                            );
                            publish(sink, session_id, json!({
                                "session_id": session_id, "phase": phase, "status": "RUNNING",
                                "message": format!("{model} 请求总时长超过120秒，正在换端点重试")
                            }));
                            break Err(crate::ai_provider::CallFailure::new(message));
                        }
                    }
                }
            }
            // 非定点路径同样需要看门狗（缺陷 Q）：流式进度接口更容易半开挂起。
            None => match tokio::time::timeout(
                Duration::from_secs(120),
                crate::ai_provider::council_chat_auto(config, body, &progress),
            )
            .await
            {
                Ok(result) => result,
                Err(_elapsed) => Err(crate::ai_provider::CallFailure::new(format!(
                    "请求挂起超过 {} 秒，本轮判定该端点不可用",
                    120
                ))),
            },
        }};
        let cancelled=async {loop {if runtime(session_id).cancelled.load(Ordering::SeqCst){break;}tokio::time::sleep(Duration::from_millis(100)).await;}};
        let response=tokio::select! {result=request=>result,_=cancelled=>return Err("CANCELLED".into())};
        let latency = started.elapsed().as_millis() as i64;
        let requested = pinned.clone().unwrap_or_else(|| config.model.clone());
        publish(sink, session_id, json!({
            "session_id": session_id, "phase": phase, "role_id": role_id,
            "status": if response.is_ok() {"STREAM_COMPLETE"} else {"STREAM_FAILED"}
        }));

        match response {
            Ok(value) => {
                let model = value["routed_model"]
                    .as_str()
                    .or_else(|| value["model"].as_str())
                    .unwrap_or(&config.model)
                    .to_string();
                let usage = value["usage"].clone();
                let content = value["choices"][0]["message"]["content"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                let status = if pinned.is_some() { "OK_PINNED" } else { "OK" };
                match prompt::parse_json(&content) {
                    Ok(data) => {
                        record_call(session_id, phase, role_id, &requested, &model, latency, usage, status, None);
                        return Ok((data, model, content));
                    }
                    Err(error) => {
                        // 截断导致的 JSON 不可解析：加预算重试一次，而不是立刻放弃这个模型。
                        // 实测（2026-10-24）：nemotron-lightning 在 3600 token 预算下
                        // 会因 reasoning 占位而截断 JSON，加预算即可救回。
                        let finish = value["choices"][0]["finish_reason"].as_str().unwrap_or("");
                        let truncated = finish == "length" || content.trim().is_empty();
                        // 第十章：不要求 JSON 时，只要拿到了文字就原样带回，
                        // 绝不因为"结构不对"把模型实际产出丢掉。
                        if !require_json && !content.trim().is_empty() {
                            record_call(session_id, phase, role_id, &requested, &model, latency, usage, status, Some("非 JSON 输出，已原样保留"));
                            return Ok((json!({"text": content.clone()}), model, content));
                        }
                        record_call(
                            session_id, phase, role_id, &requested, &model, latency, usage,
                            if truncated { "TRUNCATED" } else { "BAD_JSON" },
                            Some(&format!("{error}；finish_reason={finish}；原始开头：{}", content.chars().take(200).collect::<String>())),
                        );
                        // 同一端点只允许一次加预算自救；第二次仍截断说明它不适合
                        // 当前长方案，立刻释放给 ask_pinned 的实测候补，不能连续
                        // 消耗三次 60+ 秒请求。
                        if truncated && attempt == 0 && budget < 8000 {
                            budget = (budget * 3 / 2).min(8000);
                            publish(sink, session_id, json!({
                                "session_id": session_id, "phase": phase, "status": "RUNNING",
                                "message": format!("{role_id} 在 {model} 上输出被截断，正在用 {budget} token 预算重试")
                            }));
                            last_error = format!("{role_id} 输出被截断（{error}）");
                            continue;
                        }
                        // 不是截断，而是压根没给 JSON：追加一次硬性要求再试一轮。
                        if !json_only_retried && attempt < 2 {
                            json_only_retried = true;
                            user = format!(
                                "{user}\n\n【格式要求（这条必须遵守）】只输出一个 JSON 对象，                                 不要输出任何说明文字、不要 Markdown 代码块、不要在 JSON 前后加话。                                 上一次的输出无法解析，原因是：{error}"
                            );
                            publish(sink, session_id, json!({
                                "session_id": session_id, "phase": phase, "status": "RUNNING",
                                "message": format!("{role_id} 上一次没有给出可解析的 JSON，正在用更严格的格式要求重试")
                            }));
                            last_error = format!("{role_id} 输出结构不可解析（{error}）");
                            continue;
                        }
                        return Err(format!("{role_id} 输出结构不可解析（{error}）。该轮未采用其结果。"));
                    }
                }
            }
            Err(error) => {
                let safe = error.message.replace(&config.api_key, "[redacted]");
                let retry_tag=format!(" [retryable={}]{}",error.retryable(),error.retry_after.map(|seconds|format!(" [retry_after={seconds}]")).unwrap_or_default());
                if let Some(model) = pinned.clone() {
                    if kind == PinnedKind::Assigned {
                        // 自动分配的实测模型失败：交给调用方换下一个实测可用模型。
                        record_call(session_id, phase, role_id, &model, &model, latency, Value::Null, "ASSIGNED_UNAVAILABLE", Some(&safe));
                        return Err(format!("实测可用模型 {model} 本轮不可用（{safe}）{retry_tag}"));
                    }
                    // 定点模型失败：按用户设置的回退策略处理，绝不无提示换模型。
                    record_call(session_id, phase, role_id, &model, &model, latency, Value::Null, "OVERRIDE_UNAVAILABLE", Some(&safe));
                    if override_fallback_policy() == "auto" && attempt == 0 {
                        publish(sink, session_id, json!({
                            "session_id": session_id, "phase": phase, "status": "RUNNING",
                            "message": format!("{role_id} 指定的免费模型 {model} 暂不可用（{safe}），已按你的回退设置切换到自动免费队列")
                        }));
                        pinned = None;
                        continue;
                    }
                    return Err(format!(
                        "{role_id} 指定的免费模型 {model} 暂不可用（{safe}）。未擅自切换模型；可在角色设置里改回自动队列，或在偏好里把回退策略改为“自动队列”。"
                    ));
                }
                let truncated = safe.contains("长度上限") || safe.contains("length");
                // 失败时也必须留下"实际打到哪个端点"，
                // 否则事后无法判断该换端点还是该加预算。
                let actual = attempted_models(&safe);
                // 自动队列也只对截断做一次加预算重试，避免慢端点拖住整场会议。
                if truncated && attempt == 0 && budget < 8000 {
                    record_call(session_id, phase, role_id, &config.model, &actual, latency, Value::Null, "TRUNCATED", Some(&safe));
                    budget = (budget * 3 / 2).min(8000);
                    publish(sink, session_id, json!({
                        "session_id": session_id, "phase": phase, "status": "RUNNING",
                        "message": format!("{role_id} 输出被长度上限截断，正在用 {budget} token 预算重试一次")
                    }));
                    last_error = safe;
                    continue;
                }
                record_call(session_id, phase, role_id, &config.model, &actual, latency, Value::Null, "FAILED", Some(&safe));
                return Err(safe);
            }
        }
    }
    Err(last_error)
}

/// 契约完整性检查：字段缺失或（数组）为空即视为不合格。
fn contract_gaps(data: &Value, required: &[&str]) -> Vec<String> {
    let mut gaps = Vec::new();
    for field in required {
        match data.get(*field) {
            None => gaps.push((*field).to_string()),
            Some(Value::Array(items)) if items.is_empty() => gaps.push((*field).to_string()),
            Some(Value::Null) => gaps.push((*field).to_string()),
            Some(Value::String(text)) if text.trim().is_empty() => gaps.push((*field).to_string()),
            _ => {}
        }
    }
    gaps
}

/// 一次定向修复（上限 1 次）：模型输出缺关键字段时，只补齐这些字段。
/// 返回是否修复成功。修复调用单独留痕（phase 记为 "<阶段>_REPAIR"）。
async fn repair_contract(
    sink: &Sink,
    config: &AIConfig,
    session_id: &str,
    phase: &str,
    role_id: &str,
    system: &str,
    user: &str,
    data: &mut Value,
    required: &[&str],
    schema_hint: &str,
) -> bool {
    let gaps = contract_gaps(data, required);
    if gaps.is_empty() {
        return true;
    }
    let gap_refs: Vec<&str> = gaps.iter().map(|s| s.as_str()).collect();
    let original = data.to_string();
    let repair_user = prompt::contract_repair_prompt(&original, &gap_refs, schema_hint);
    let repair_phase = format!("{phase}_REPAIR");
    publish(
        sink,
        session_id,
        json!({
            "session_id": session_id, "phase": phase, "status": "RUNNING",
            "message": format!("{role_id} 的输出缺少 {}，正在做一次定向补齐", gaps.join("、"))
        }),
    );
    match ask(
        sink,
        config,
        session_id,
        &repair_phase,
        role_id,
        system,
        &repair_user,
        2000,
    )
    .await
    {
        Ok((patch, _model)) => {
            let mut repaired = false;
            if let (Some(target), Some(source)) = (data.as_object_mut(), patch.as_object()) {
                for (key, value) in source {
                    let has_value = match value {
                        Value::Array(items) => !items.is_empty(),
                        Value::String(text) => !text.trim().is_empty(),
                        Value::Null => false,
                        _ => true,
                    };
                    if has_value {
                        target.insert(key.clone(), value.clone());
                        repaired = true;
                    }
                }
            }
            let still_missing = contract_gaps(data, required);
            if !still_missing.is_empty() {
                if let Ok(conn) = store::open() {
                add_message(
                    &conn,
                    session_id,
                    "system",
                    "系统",
                    phase,
                    "notice",
                    &format!(
                        "{role_id} 的输出缺少 {}，一次定向补齐后仍不完整；相关结论按「未说明」处理，不得当作已确认。",
                        still_missing.join("、")
                    ),
                    "",
                    json!({}),
                )
                .ok();
                }
            }
            repaired && still_missing.is_empty()
        }
        Err(error) => {
            let Ok(conn) = store::open() else { return false };
            add_message(
                &conn,
                session_id,
                "system",
                "系统",
                phase,
                "notice",
                &format!("{role_id} 的输出缺少 {}，定向补齐失败：{error}。相关结论按「未说明」处理。", gaps.join("、")),
                "",
                json!({}),
            )
            .ok();
            false
        }
    }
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
    let base = ctx
        .role_names
        .get(role_id)
        .map(|(_, p)| p.clone())
        .unwrap_or_else(|| "你是一位严谨的分析专家。".to_string());
    // 全局表达规则在这里注入：**所有角色、所有阶段**都从第一句开始
    // 就按"说人话"的标准发言，而不是等到最终报告再统一改写。
    // 用户自定义角色同样覆盖到。
    prompt::with_plain_language_rule(&base)
}

fn role_name(ctx: &Context, role_id: &str) -> String {
    ctx.role_names
        .get(role_id)
        .map(|(n, _)| n.clone())
        .unwrap_or_else(|| role_id.to_string())
}

// ── 主流程 ───────────────────────────────────────────────────────

pub fn spawn(app: AppHandle, session_id: String, recheck: Option<(String, String)>) {
    let sink = Sink::App(app);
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
        // 模式 C：跳过常规专家委员会，直接由双镜鉴独立成案。
        // 读模式要在同一个线程里做（Connection 不是 Send），放在 block_on 外不行。
        let lens_only = std::cell::RefCell::new(false);
        let result = runtime.block_on(async {
            match recheck {
                Some((focus, role_id)) => run_recheck(&sink, &session_id, &rt, &focus, &role_id).await,
                None => {
                    let mode = match store::open() {
                        Ok(c) => crate::decision_council::dual_lens::store::session_mode(&c, &session_id),
                        Err(_) => crate::decision_council::dual_lens::modes::DEFAULT_MODE.to_string(),
                    };
                    if mode == crate::decision_council::dual_lens::modes::DUAL_LENS_ONLY {
                        *lens_only.borrow_mut() = true;
                        run_lens_only(&sink, &session_id, &rt).await
                    } else {
                        run_full(&sink, &session_id, &rt).await
                    }
                }
            }
        });
        let _ = lens_only;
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
                emit(&sink, &session_id, "", STATUS_CANCELLED, "已取消本次讨论");
            }
            Err(error) => {
                if let Ok(conn) = store::open() {
                    let _ = set_status(&conn, &session_id, STATUS_FAILED, Some(&error));
                    let _ = add_message(
                        &conn, &session_id, "system", "系统", "", "error",
                        &format!("本轮已中止：{error}"), "", json!({}),
                    );
                }
                emit(&sink, &session_id, "", STATUS_FAILED, &format!("本轮已中止：{error}"));
            }
        }
        rt.running.store(false, Ordering::SeqCst);
        forget(&session_id);
    });
}

async fn run_full(sink: &Sink, session_id: &str, rt: &Runtime) -> Result<(), String> {
    let config = load_council_config()?;
    if super::model_selection::selected(&config).is_some() {
        models::prepare_for_session(&config,session_id,0).await?;
    }
    let conn = store::open()?;
    set_status(&conn, session_id, STATUS_RUNNING, None)?;
    let _ = conn.execute("UPDATE dc_sessions SET cancelled=0 WHERE id=?1", [&session_id]);
    roles::snapshot(&conn, session_id)?;

    // V6.1：从最近完整检查点继续；已完成阶段不重复调用模型、不重复写入。
    let resume_at = checkpoint_index(&conn, session_id);
    if resume_at > 0 {
        let order = stage_order();
        let done = order[resume_at];
        let next = order.get(resume_at + 1).copied().unwrap_or(done);
        add_message(
            &conn, session_id, "system", "系统", STAGE_CREATED, "notice",
            &format!("从检查点「{done}」继续，下一阶段「{next}」；已完成阶段不重复调用模型、不重复写入。"),
            "", json!({"resume_from": next}),
        )?;
    }

    // 跨阶段变量：全部在阶段守卫之外定义。恢复运行时从数据库重建，
    // 避免"早阶段被跳过导致晚阶段找不到变量"，也保证不重复调用模型。
    let ctx = load_context(&conn, session_id)?;
    let brief = build_brief(&ctx);
    let angles: Vec<(String, String)> = load_angles(&conn, session_id);
    let mut plan_keys: Vec<String> = store::query_json(
        &conn,
        "SELECT DISTINCT plan_key FROM dc_plans WHERE session_id=?1 ORDER BY plan_key",
        &[&session_id],
    )?
    .into_iter()
    .filter_map(|row| row["plan_key"].as_str().map(str::to_string))
    .collect();
    // 跨阶段变量用赋值传递，不允许遮蔽：遮蔽会让后续阶段拿到空摘要。
    let mut plans_text = plans_digest(&conn, session_id)?;
    // 恢复运行时未重新质询，明确告知综合阶段"结论见群聊记录"而不是假装已解决。
    let mut resolved_text = if resume_at >= 5 {
        String::from("（恢复运行：未重新质询，争议结论见群聊记录与 dc_disputes 表）")
    } else {
        String::from("（无未决争议）")
    };

    // ── 1. 分诊 + 契约初拟 ─────────────────────────────────────
    if resume_at < 1 {
    gate(rt, sink, session_id, STAGE_TRIAGE).await?;
    set_stage(&conn, session_id, STAGE_TRIAGE, "正在理解议题并拆解决策契约")?;
    emit(sink, session_id, STAGE_TRIAGE, STATUS_RUNNING, "编排官正在理解议题");

    let (triage, model) = ask(
        sink, &config, session_id, STAGE_TRIAGE, "orchestrator",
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

    // 调度不增加额外模型调用：复用编排官已经给出的分析角度，并在本地按
    // 用户设置过滤思维专家。每场最多两位，MANUAL 角色绝不因全局启用而入场。
    let auto_thinking: std::collections::HashSet<String> = store::query_json(
        &conn,
        "SELECT id FROM dc_roles WHERE kind='thinking_expert' AND enabled=1 AND dispatch_mode='AUTO'",
        &[],
    )?
    .into_iter()
    .filter_map(|row| row["id"].as_str().map(str::to_string))
    .collect();
    let mut thinking_count = 0usize;
    let mut angles: Vec<(String, String)> = prompt::arr(&triage, "angles")
        .into_iter()
        .map(|a| {
            let requested = prompt::s(&a, "role_id");
            let role = if roles::is_thinking_role(&requested)
                && auto_thinking.contains(&requested)
                && thinking_count < 2
            {
                thinking_count += 1;
                requested
            } else if requested.is_empty() || requested == "general" {
                "planner_a".to_string()
            } else {
                requested
            };
            (prompt::s(&a, "angle"), role)
        })
        .filter(|(angle, _)| !angle.is_empty())
        .take(3)
        .collect();
    // 编排官的历史提示词可能尚未建议 V7.4 角色。这里用议题中的可解释
    // 本地信号补一个候选，且仍受 AUTO、最多两位、最多三条提案的硬限制。
    // 不以此做任何模型调用或分类请求。
    let issue_hint = ctx.issue.to_lowercase();
    let local_candidates = [
        ("first_principles_analyst", ["战略", "创业", "商业模式", "投资", "方向", "卡住"].as_slice(), "重新审视问题定义、基本假设与根本约束"),
        ("steelman_debate_expert", ["取舍", "对比", "还是", "选择", "两种方案", "争议"].as_slice(), "公平比较相互竞争方案的关键条件"),
        ("minimum_experiment_designer", ["验证", "试点", "实验", "可行性", "测试"].as_slice(), "用低成本步骤验证最关键的不确定性"),
    ];
    for (role_id, hints, angle) in local_candidates {
        if thinking_count >= 2 || angles.len() >= 3 { break; }
        if auto_thinking.contains(role_id)
            && !angles.iter().any(|(_, assigned)| assigned == role_id)
            && hints.iter().any(|hint| issue_hint.contains(hint))
        {
            angles.push((angle.to_string(), role_id.to_string()));
            thinking_count += 1;
        }
    }
    // 落库供检查点恢复时重建提案配对（V6.1）。
    let _ = conn.execute(
        "UPDATE dc_sessions SET angles=?1 WHERE id=?2",
        rusqlite::params![serde_json::to_string(&angles).unwrap_or_default(), session_id],
    );

    add_message(
        &conn, session_id, "orchestrator", "编排官", STAGE_TRIAGE, "triage",
        &chatmsg::triage(
            &triage_tag,
            &prompt::s(&triage, "triage_reason"),
            &angles.iter().map(|(a, _)| a.as_str().to_string()).collect::<Vec<_>>(),
            &prompt::str_list(&triage, "must_verify"),
        ),
        &model, json!({"triage": triage_tag, "angles": angles.len()}),
    )?;

        store::set_checkpoint(&conn, session_id, STAGE_TRIAGE)?;
    }

    // 分诊后重载：契约已由编排官升到 v2，后续阶段必须基于新契约的简报。
    // （恢复运行时 TRIAGE 被跳过，这次重载同样保证拿到最新契约。）
    let ctx = load_context(&conn, session_id)?;
    let brief = build_brief(&ctx);

    // ── 2. 证据准备 ───────────────────────────────────────────
    if resume_at < 2 {
    gate(rt, sink, session_id, STAGE_EVIDENCE).await?;
    set_stage(&conn, session_id, STAGE_EVIDENCE, "正在建立证据包")?;
    let summary = evidence::summary(&ctx.evidence_rows);
    add_message(
        &conn, session_id, "evidence_reviewer", "证据核验官", STAGE_EVIDENCE, "evidence_pack",
        &format!(
            "证据包已建立：共 {} 条，已核验 {} 条，未核验 {} 条，冲突 {} 条。本模块未配置联网检索，外部事实一律标注「未联网核验」。",
            summary["total"], summary["verified"], summary["unverified"], summary["conflicted"]
        ),
        "", summary.clone(),
    )?;

        store::set_checkpoint(&conn, session_id, STAGE_EVIDENCE)?;
    }

    // ── 3. 独立提案（互不读取） ────────────────────────────────
    if resume_at < 3 {
    gate(rt, sink, session_id, STAGE_PROPOSALS).await?;
    set_stage(&conn, session_id, STAGE_PROPOSALS, "策论家正在独立提出候选方案")?;
    let pairs: Vec<(String, String)> = if angles.len() >= 2 {
        angles.clone()
    } else {
        let angle = angles.first().map(|(a, _)| a.clone()).unwrap_or_else(|| "从成本、风险与可执行性综合考虑".to_string());
        vec![(angle.clone(), "planner_a".to_string()), ("从更保守/更慢但更稳的角度".to_string(), "planner_b".to_string())]
    };

    // plan_keys 在守卫外已从库中预载（恢复运行时即已有方案）；这里只累积本轮新增。
    let mut proposal_errors: Vec<String> = Vec::new();
    // V6.1 P0-2：两个策论人必须落到**不同**的实测可用模型，否则"独立提案"
    // 只是同一个模型写了两遍。开会前先实测账户可用端点，再按序分配。
    //
    // 名单固定到会话上：检查点恢复后仍用同一批端点，不会退回公共目录
    // 重新撞上 403/429 端点。
    // 端点数按"角色数 + 1 个后备"准备：端点恰好等于角色数时，
    // 首选端点一失败就没有任何可切的备选，角色会直接卡死。
    let assignment = match models::prepare_for_session(
        &config,
        session_id,
        models::required_endpoints(pairs.len()),
    )
    .await {
        Ok(value) => value,
        Err(error) => {
            // 实测失败不直接毁掉会议：退回自动队列，但把真实情况写进群聊。
            add_message(
                &conn, session_id, "system", "系统", STAGE_PROPOSALS, "notice",
                &format!("委员会模型实测未完成（{error}）。本轮将使用当前服务商队列，提案可能落到同一模型，独立性无法保证。"),
                "",
                json!({"model_probe": "failed", "error": error}),
            )?;
            models::Assignment {
                verified: Vec::new(),
                assigned: Vec::new(),
                probes: Vec::new(),
                from_cache: false,
            }
        }
    };
    if !assignment.probes.is_empty() {
        add_message(
            &conn, session_id, "system", "系统", STAGE_PROPOSALS, "model_probe",
            &format!(
                "委员会模型实测（{}）：{}",
                if assignment.from_cache { "命中缓存" } else { "现场实测" },
                assignment
                    .probes
                    .iter()
                    .map(|p| format!("{} {}", if p.ok { "✓" } else { "✗" }, p.model))
                    .collect::<Vec<_>>()
                    .join("；")
            ),
            "",
            json!({
                "verified": assignment.verified,
                "probes": assignment.probes.iter().map(|p| json!({"model": p.model, "ok": p.ok, "detail": p.detail})).collect::<Vec<_>>(),
                "from_cache": assignment.from_cache,
            }),
        )?;
    }
    // 实测可用模型不足两个时，独立性无法保证——必须明说，不能装作多视角。
    if assignment.verified.len() < 2 {
        add_message(
            &conn, session_id, "system", "系统", STAGE_PROPOSALS, "notice",
            &format!(
                "本账户当前只有 {} 个委员会模型实测可用，两个策论人可能落到同一模型。本场讨论的「多视角」无法得到保证，结论请按单模型水平看待。",
                assignment.verified.len()
            ),
            "",
            json!({"model_independence": false, "verified_count": assignment.verified.len()}),
        )?;
    }
    // 策论人之间的端点必须**互斥**：一旦某个策论人回退到另一个策论人已经
    // 用过的模型，"两个独立视角"就退化成"同一个模型写了两遍"。
    // 2026-10-24 实测踩过：planner_b 的首选端点返回空内容后回退到
    // planner_a 正在用的 ultra，DB 里两条方案的 model 字段完全相同。
    let planner_roles: Vec<String> = pairs
        .iter()
        .enumerate()
        .take(3)
        .map(|(index, (_, role_id))| {
            if role_id.starts_with("planner") || roles::is_thinking_role(role_id) {
                role_id.clone()
            } else {
                format!("planner_{}", if index == 0 { "a" } else { "b" })
            }
        })
        .collect();
    // 已在本阶段被别的角色占用、不得再发放的端点（当前为空：占用记录在
    // 运行时的 planner_used_models 里，见下面的 exclude_used）。
    let claimed_fallbacks: Vec<String> = Vec::new();
    let planner_candidates = models::stage_candidates(&assignment, &planner_roles, &claimed_fallbacks);
    // 运行时实际用掉的模型：后续策论人不得再回退到这些端点。
    let mut planner_used_models: Vec<String> = Vec::new();

    for (index, (angle, role_id)) in pairs.iter().enumerate().take(3) {
        gate(rt, sink, session_id, STAGE_PROPOSALS).await?;
        if index > 0 {
            // 顺序执行以保证免费额度下的稳定性；两次调用之间不共享任何内容。
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        let role = if role_id.starts_with("planner") || roles::is_thinking_role(role_id) {
            role_id.clone()
        } else {
            format!("planner_{}", if index == 0 { "a" } else { "b" })
        };
        let name = role_name(&ctx, &role);
        // 该角色的候选模型来自互斥分配：首选已预留给他人时不会出现在这里。
        // 再叠加运行时过滤——别的策论人已经用掉的端点，这里直接剔除，
        // 宁可这一位失败，也不让两个"独立视角"变成同一个模型写两遍。
        let assigned: Vec<String> = planner_candidates
            .iter()
            .find(|(id, _)| id == &role)
            .map(|(_, list)| list.clone())
            .unwrap_or_default();
        // 运行时独立性过滤（V6.1 P0-2）：别的策论人**实际用过**的端点，
        // 这个策论人不再拿。静态分配只能保证首选不同，回退路径必须靠这里拦。
        let mut candidates: Vec<String> = models::exclude_used(&assigned, &planner_used_models);
        // 同模型只能作为最后候补：先给本角色保留的独立端点机会；一旦它
        // 截断、超时或临时限流，立刻尝试已被上一位策论人用过的实测端点。
        // 不能把这个候补留给 ask_pinned 的所有退避轮之后，否则一个波动的
        // 免费端点会无限占住当前专家，永远轮不到真正可用的模型。
        for used in &planner_used_models {
            if !candidates.contains(used) {
                candidates.push(used.clone());
            }
        }
        emit(sink, session_id, STAGE_PROPOSALS, STATUS_RUNNING, &format!("{name} 正在独立提案"));
        let thinking_contract = if roles::is_thinking_role(&role) {
            "\n【思维专家共用结构】除候选方案必要字段外，尽量在 JSON 中保留 summary、facts、assumptions、key_insights、options、objections、recommendation、risks、action_items、decision_triggers、evidence_refs；没有可靠内容可省略，不能为填字段编造。第一性原理可补 hidden_assumptions/reconstructed_options；钢人辩论可补 strongest_cases/decisive_variables；最小实验可补 hypothesis/experiment_plan/success_criteria；跨领域可补 source_domain/transfer_mechanism/analogy_limitations。"
        } else { "" };
        let proposal_user = format!("{}\n\n【你的分析角度】{angle}{thinking_contract}", role_prompt(&ctx, &role));
        let proposal_prompt_text = prompt::proposal_prompt(&brief, angle, &name, index);
        // 第一轮：按分配好的候选依次尝试。
        let mut outcome = ask_pinned(
            sink, &config, session_id, STAGE_PROPOSALS, &role,
            &proposal_user,
            // 提案预算（V6.1 P0-1 实测修正）：3600 token 时 nemotron 系列
            // 普遍在 JSON 中途撞上 finish_reason=length——连 P1 都截断，
            // 提案 JSON 里的 claims/steps 数组往往写到一半就没了。
            // 提到 5600 后重试余量也更足（加预算重试上限 8000）。
            &proposal_prompt_text, 5600,
            &candidates, true,
        ).await;
        // 第二轮（V6.1 P0-1 实测修正）：第一轮全部候选失败时，
        // 用本场其余实测可用端点再试一次。
        //
        // 2026-10-25 实测：只有 2 个端点可用时，planner_b 的首选端点连续截断，
        // 而 `exclude_used` 把另一个策论人用过的端点也剔了 → 候选列表为空 →
        // 角色直接失败，整场会议卡在提案阶段。
        // 过去这里把已由另一位策论人成功使用的端点永久排除。实际账户往往只
        // 有两个免费端点：乙的 Lightning 多次因 reasoning 耗尽而空截断时，
        // 明明可用的 Ultra 却不允许作为候补，整场会议被单一端点拖死。
        //
        // 现在仍优先保持端点互斥；但在本专家自己的候选已全部失败之后，允许
        // 复用另一个已实测可用端点作为**最后候补**。这符合“当前专家必须先
        // 回答完，失败才换模型”的会话语义。成功后下方会明确写入
        // model_independence=false，绝不把同模型的两条角色答案冒充双模型验证。
        if outcome.is_err() && frozen_role_models(session_id).is_none() {
            let extra: Vec<String> = assignment
                .verified
                .iter()
                .filter(|m| !candidates.contains(m))
                .cloned()
                .collect();
            if !extra.is_empty() {
                publish(sink, session_id, json!({
                    "session_id": session_id, "phase": STAGE_PROPOSALS, "status": STATUS_RUNNING,
                    "message": format!("{name} 的独立候选端点未成功，正在改用本场另一个实测可用端点完成本次回答；模型独立性将如实标注")
                }));
                outcome = ask_pinned(
                    sink, &config, session_id, STAGE_PROPOSALS, &role,
                    &proposal_user,
                    &proposal_prompt_text, 5600,
                    &extra, true,
                ).await;
            }
        }
        match outcome {
            Ok((mut data, model, _raw)) => {
                if planner_used_models.contains(&model) {
                    add_message(&conn,session_id,"system","系统",STAGE_PROPOSALS,"notice",&format!("本次固定方案或故障候补使多个策论人使用了 {model}，不能视为不同模型的独立验证。"),"",json!({"model_independence":false,"model":model}))?;
                }
                planner_used_models.push(model.clone());
                // 一次定向补齐：提案缺 claims/steps 时只让模型补这两项。
                let _ = repair_contract(
                    sink, &config, session_id, STAGE_PROPOSALS, &role,
                    &role_prompt(&ctx, &role),
                    &prompt::proposal_prompt(&brief, angle, &name, index),
                    &mut data,
                    &["claims", "steps"],
                    "claims: [{text, type, importance, evidence_refs}]；steps: [{action, owner, checkpoint}]",
                ).await;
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
                    &chatmsg::proposal_from_json(&plan_key, &data),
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

        store::set_checkpoint(&conn, session_id, STAGE_PROPOSALS)?;
    }

    // ── 4. 独立审查 ───────────────────────────────────────────
    if resume_at < 4 {
    gate(rt, sink, session_id, STAGE_AUDIT).await?;
    set_stage(&conn, session_id, STAGE_AUDIT, "监察官与质疑官正在独立审查")?;
    // 跨阶段变量用赋值传递，不允许遮蔽：遮蔽会让后续阶段拿到空摘要。
    let mut plans_text = plans_digest(&conn, session_id)?;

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

    // 审查者之间也必须互斥：监察官与质疑官若落到同一个模型，就等于
    // "自己审自己"——交叉质疑的决策价值归零。
    //
    // 2026-10-24 实测：审查阶段 auditor 与 devil 都用了 lightning，
    // devil 的首选 ultra 被 lightning 抢占后回退，两条审查意见实为同一模型所出。
    let reviewer_roles: Vec<String> = reviewers.iter().map(|(id, _)| id.clone()).collect();
    // 端点名单固定在会话上（检查点恢复后仍是同一批），直接读会话名单，
    // 不重新实测——实测过的端点才值得信任。
    let reviewer_assignment = models::roster_of(session_id).unwrap_or(models::Assignment {
        verified: Vec::new(),
        assigned: Vec::new(),
        probes: Vec::new(),
        from_cache: false,
    });
    let reviewer_candidates = models::stage_candidates(&reviewer_assignment, &reviewer_roles, &[]);
    // 运行时实际占用：某个审查者真的用掉的端点，后面的审查者不再拿。
    let mut reviewer_used_models: Vec<String> = Vec::new();

    let mut review_count = 0;
    for (role_id, focus) in reviewers {
        gate(rt, sink, session_id, STAGE_AUDIT).await?;
        let name = role_name(&ctx, &role_id);
        emit(sink, session_id, STAGE_AUDIT, STATUS_RUNNING, &format!("{name} 正在审查方案"));
        // 该审查者的候选端点：静态互斥分配 + 运行时占用过滤。
        let assigned: Vec<String> = reviewer_candidates
            .iter()
            .find(|(id, _)| id == &role_id)
            .map(|(_, list)| list.clone())
            .unwrap_or_default();
        let mut audit_candidates: Vec<String> = models::exclude_used(&assigned, &reviewer_used_models);
        // 与独立提案相同：已用端点是保留给本审查者的最后候补，而不是
        // 让当前端点耗尽所有退避轮后才考虑。模型复用会在成功落库时留痕。
        for used in &reviewer_used_models {
            if !audit_candidates.contains(used) {
                audit_candidates.push(used.clone());
            }
        }
        let audit_user = role_prompt(&ctx, &role_id);
        let audit_prompt_text = prompt::audit_prompt(&brief, &plans_text, &name, &focus);
        let mut audit_outcome = ask_pinned(
            sink, &config, session_id, STAGE_AUDIT, &role_id,
            &audit_user,
            &audit_prompt_text,
            // 审查预算：实测 3000 token 时 10/12 次被截断（nemotron 的
            // reasoning token 会先吃掉大部分预算），审查意见大量丢失。
            // 提到 5200 后截断比例显著下降，且失败时还有一次加预算重试的余地。
            5200,
            &audit_candidates, true,
        ).await;
        // 换端点再试一次（与提案阶段同因）：端点少时首选一失败就只剩空候选。
        // 先保留审查者端点互斥；当前审查者自己的候选都失败后，才允许
        // 借用已经被另一审查者用过的实测端点，确保本轮审查不会因为一台
        // 免费模型空截断而直接消失。复用会在下方留痕为非独立审查。
        if audit_outcome.is_err() && frozen_role_models(session_id).is_none() {
            let extra: Vec<String> = reviewer_assignment
                .verified
                .iter()
                .filter(|m| !audit_candidates.contains(m))
                .cloned()
                .collect();
            if !extra.is_empty() {
                publish(sink, session_id, json!({
                    "session_id": session_id, "phase": STAGE_AUDIT, "status": STATUS_RUNNING,
                    "message": format!("{name} 的独立候选端点未成功，正在改用本场另一个实测可用端点完成审查；模型独立性将如实标注")
                }));
                audit_outcome = ask_pinned(
                    sink, &config, session_id, STAGE_AUDIT, &role_id,
                    &audit_user,
                    &audit_prompt_text,
                    5200,
                    &extra, true,
                ).await;
            }
        }
        let (mut data, model) = match audit_outcome {
            Ok((data, model, _raw)) => (data, model),
            Err(error) => {
                emit(sink, session_id, STAGE_AUDIT, "WARN", &format!("{name} 本轮未返回可用意见：{error}"));
                continue;
            }
        };
        // 记录该审查者实际占用的端点：后面的审查者不得再用同一个模型，
        // 否则"监察官与质疑官互相独立"就成了空话。
        if reviewer_used_models.contains(&model) {
            add_message(&conn,session_id,"system","系统",STAGE_AUDIT,"notice",&format!("审查角色因固定方案或候补共用了 {model}，本轮不能视为不同模型的独立审查。"),"",json!({"model_independence":false,"model":model}))?;
        }
        if !model.is_empty() && !reviewer_used_models.contains(&model) {
            reviewer_used_models.push(model.clone());
        }
        // 一次定向补齐：审查必须给出可定位的意见，否则等于没审查。
        let _ = repair_contract(
            sink, &config, session_id, STAGE_AUDIT, &role_id,
            &role_prompt(&ctx, &role_id),
            &prompt::audit_prompt(&brief, &plans_text, &name, &focus),
            &mut data,
            &["reviews"],
            "reviews: [{plan_key, verdict, severity, issue, basis, suggested_fix}]；必须引用具体 plan_key",
        ).await;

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
                &chatmsg::review_from_json(&prompt::s(&review, "plan_key"), &review),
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
                &chatmsg::failure_modes(&prompt::str_list(&data, "failure_modes")),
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

        store::set_checkpoint(&conn, session_id, STAGE_AUDIT)?;
    }

    // ── 5. 定向质询 ───────────────────────────────────────────
    if resume_at < 5 {
    gate(rt, sink, session_id, STAGE_CHALLENGE).await?;
    set_stage(&conn, session_id, STAGE_CHALLENGE, "正在针对未决争议做定向核验")?;
    let disputes = store::query_json(
        &conn,
        "SELECT * FROM dc_disputes WHERE session_id=?1 AND status='待核实' ORDER BY created_at LIMIT 5",
        &[&session_id],
    )?;
    resolved_text = String::from("（无未决争议）");
    if !disputes.is_empty() {
        let dispute_text = disputes
            .iter()
            .map(|d| format!("- {}（涉及 {}）：质疑={}；可能的辩护={}；核验办法={}",
                d["topic"].as_str().unwrap_or(""), d["plan_key"].as_str().unwrap_or("全部方案"),
                d["offense"].as_str().unwrap_or(""), d["defense"].as_str().unwrap_or(""), ""))
            .collect::<Vec<_>>()
            .join("\n");
        match ask(
            sink, &config, session_id, STAGE_CHALLENGE, "evidence_reviewer",
            &role_prompt(&ctx, "evidence_reviewer"),
            // 质询预算 2600 → 4200：质询要逐条回应争议并给出证据状态，
            // 2600 时 JSON 数组往往写到一半就被截断。
            &prompt::challenge_prompt(&brief, &plans_text, &dispute_text, "证据核验官"), 4200,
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
                        &chatmsg::challenge(&topic, &position, &basis, &status), &model,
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

        store::set_checkpoint(&conn, session_id, STAGE_CHALLENGE)?;
    }

    // ── 6. 定向修订 ───────────────────────────────────────────
    if resume_at < 6 {
    gate(rt, sink, session_id, STAGE_REVISE).await?;
    set_stage(&conn, session_id, STAGE_REVISE, "策论家正在根据审查意见修订")?;
    for plan_key in plan_keys.clone() {
        gate(rt, sink, session_id, STAGE_REVISE).await?;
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
        emit(sink, session_id, STAGE_REVISE, STATUS_RUNNING, &format!("{name} 正在修订 {plan_key}"));
        match ask(
            sink, &config, session_id, STAGE_REVISE, &role_id,
            &role_prompt(&ctx, &role_id),
            &prompt::revise_prompt(&brief, &plan["body"].to_string(), &review_text, &resolved_text, &name),
            // 修订预算 3400 → 5000：修订要保留原方案 + 写明改动 + 保留最强反对意见，
            // 3400 时很容易在"改动说明"处截断。
            5000,
        ).await {
            Ok((mut data, model)) => {
                // 一次定向补齐：修订必须说明改了什么，否则视为未接受审查意见。
                let _ = repair_contract(
                    sink, &config, session_id, STAGE_REVISE, &role_id,
                    &role_prompt(&ctx, &role_id),
                    &prompt::revise_prompt(&brief, &plan["body"].to_string(), &review_text, &resolved_text, &name),
                    &mut data,
                    &["changes"],
                    "changes: [{from, to, why, trigger}]；trigger ∈ NEW_EVIDENCE|VERIFIED_CALC|STRONGER_REASONING|NOT_CHANGED",
                ).await;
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
                    &chatmsg::revision_from_json(&plan_key, version, &prompt::arr(&data, "changes")),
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

        store::set_checkpoint(&conn, session_id, STAGE_REVISE)?;
    }

    let lens_pending = crate::decision_council::dual_lens::store::session_mode(&conn, session_id)
        == crate::decision_council::dual_lens::modes::EXPERT_PLUS_DUAL_REVIEW;
    let result = synthesize_and_report(sink, &config, session_id, rt, &conn, !lens_pending).await;
    // 模式 B：专家委员会已经出完方案与报告，这时才让双镜鉴独立复议。
    // 放在主流程之后是刻意的 —— 专家流程一步都不改，镜鉴只是追加一层。
    if result.is_ok() {
        if let Err(error) = run_lens_review(sink, &config, session_id, rt, &conn).await {
            if error == "CANCELLED" {
                return Err(error);
            }
            // 复议失败不推翻已有报告，只如实记一条。
            let _ = add_message(
                &conn, session_id, "system", "系统", STAGE_REPORT_REVIEW, "notice",
                &format!("双镜鉴复议未跑完（专家报告不受影响）：{error}"), "", json!({}),
            );
        }
        if lens_pending {
            set_status(&conn, session_id, STATUS_COMPLETED, None)?;
            emit(sink, session_id, STAGE_REPORT_REVIEW, STATUS_COMPLETED, "双镜鉴复议已结束，报告可以查看");
        }
    }
    result
}

/// 模式 B 的复议阶段：把已生成的专家报告交给两个镜鉴角色独立复审。
///
/// 失败不抛给主流程 —— 专家方案已经成立，复议是加分项不是必经项。
async fn run_lens_review(
    sink: &Sink,
    config: &AIConfig,
    session_id: &str,
    rt: &Runtime,
    conn: &rusqlite::Connection,
) -> Result<(), String> {
    let mode = crate::decision_council::dual_lens::store::session_mode(conn, session_id);
    if mode != crate::decision_council::dual_lens::modes::EXPERT_PLUS_DUAL_REVIEW {
        return Ok(()); // 标准模式不调用镜鉴
    }
    let issue: String = conn
        .query_row("SELECT issue_text FROM dc_sessions WHERE id=?1", [session_id], |r| r.get(0))
        .unwrap_or_default();
    // 把刚生成的专家报告作为「原方案」交给镜鉴。
    let expert: Option<Value> = conn
        .query_row(
            "SELECT content FROM dc_reports WHERE session_id=?1 ORDER BY version DESC LIMIT 1",
            [session_id],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok());

    emit(sink, session_id, STAGE_REPORT_REVIEW, STATUS_RUNNING, "双镜鉴正在独立复议");
    let _ = crate::decision_council::dual_lens::store::save_expert_draft(
        conn, session_id, &expert.clone().unwrap_or(Value::Null),
    );

    let out = crate::decision_council::dual_lens::orchestrator::run_dual_lens(
        sink, config, session_id, &issue, &mode, expert.as_ref(), Some(rt),
    ).await?;
    if !out.rounds.iter().any(|r| r.round == "独立初稿" && r.usable()) {
        return Err("两个镜鉴均未形成可用初稿，保留原专家报告".into());
    }

    // 差异：综合结论有实质内容才算改动，否则明说维持原方案（第八章允许维持）。
    let changed = out.failures.is_empty() && out.synthesis.chars().count() > 60;
    let keep_reason = if changed {
        ""
    } else {
        "复议没有带来实质性修改，维持原专家方案"
    };
    let _ = crate::decision_council::dual_lens::store::save_diff(
        conn, session_id, changed, &out.synthesis, keep_reason,
    );

    // 把复议结果**合并进报告并另存新版本**：原专家方案完整留在 expert_original，
    // 用户能直接看出改了什么；复议失败则原报告一字不动（第十章不丢成果）。
    if let Ok(mut content) = conn
        .query_row(
            "SELECT content FROM dc_reports WHERE session_id=?1 ORDER BY version DESC LIMIT 1",
            [session_id],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .ok_or_else(|| "没有可合并的报告".to_string())
    {
        if !content["recommendation"].is_object() {
            content["recommendation"] = json!({});
        }
        content["expert_original"] = content["recommendation"].clone();
        let original_summary = super::prompt::s(&content["expert_original"], "summary").to_string();
        if changed {
            content["recommendation"]["summary"] = json!(out.synthesis);
            content["recommendation"]["reviewed_by_lens"] = json!(true);
            let final_json = out.rounds.last().map(|r| &r.parsed).unwrap_or(&Value::Null);
            if let Some(why) = final_json["why_this"].as_str() {
                content["recommendation"]["why_this"] = json!(why);
            }
            // 复议改了方案后，旧执行路线不能冒充新路线。
            content["recommendation"]["steps"] = final_json["steps"].clone();
            content["action_flow"] = final_json["action_flow"].clone();
            if final_json["warning_thresholds"].is_array() {
                content["recommendation"]["warning_thresholds"] = final_json["warning_thresholds"].clone();
            }
        }
        content["lens"] = json!({
            "mode": out.mode,
            "partial": out.partial,
            "failures": out.failures,
            "changed": changed,
            "keep_reason": keep_reason,
            "expert_original_summary": original_summary,
            "final_recommendation": out.synthesis,
            "rounds": out.rounds.iter().map(|r| json!({
                "role": r.role, "round": r.round, "parse_state": r.parse_state,
                "skills": r.skills, "model": r.model, "routed_by_model": r.routed_by_model,
                "error": r.error,
            })).collect::<Vec<Value>>(),
        });
        let version: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(version),0)+1 FROM dc_reports WHERE session_id=?1",
                [session_id],
                |r| r.get(0),
            )
            .unwrap_or(2);
        let original_flagged: bool = conn.query_row(
            "SELECT status FROM dc_reports WHERE session_id=?1 ORDER BY version DESC LIMIT 1",
            [session_id], |r| r.get::<_, String>(0),
        ).unwrap_or_default().contains("FLAGGED");
        let evidence_rows = load_context(conn, session_id)?.evidence_rows;
        // V6.8 复盘：复议版同样按证据状态校正置信度（落库取较低者），
        // 且必须在闸门检查前覆写，让闸门看到最终落库值。
        let objective = quality_gate::evidence_confidence(&evidence_rows);
        let self_reported = prompt::s(&content["recommendation"], "confidence");
        let final_confidence = quality_gate::stricter(&self_reported, objective);
        if final_confidence != self_reported {
            content["recommendation"]["confidence"] = json!(final_confidence);
            let _ = add_message(
                conn, session_id, "system", "系统", STAGE_REPORT_REVIEW, "notice",
                &format!(
                    "复议版置信度已按证据状态校正：模型自报「{self_reported}」→「{final_confidence}」。低置信建议只是待验证假设，请先补证或完成最小验证实验。",
                ),
                "", json!({"confidence_self_reported": self_reported, "confidence_objective": objective}),
            );
        }
        let gate_findings = quality_gate::check(&content, &evidence_rows);
        let status = published_status(original_flagged, out.partial, &gate_findings);
        let gate_detail = json!({
            "hard_blockers": gate_findings.iter().filter(|f| f.level == quality_gate::HARD_BLOCKER).count(),
            "warnings": gate_findings.iter().filter(|f| f.level == quality_gate::WARNING).count(),
            "findings": gate_findings.iter().map(|f| json!({
                "level": f.level, "code": f.code, "detail": f.detail
            })).collect::<Vec<_>>(),
            "inherited_flag": original_flagged,
        });
        content["status"] = json!(status);
        content["quality_gate"] = gate_detail.clone();
        let markdown = render::markdown(&content);
        let rid = store::uid("rpt");
        conn.execute(
            "INSERT INTO dc_reports(id,session_id,version,content,review_id,status,markdown,created_at,auto_published)
             VALUES(?1,?2,?3,?4,NULL,?5,?6,?7,1)",
            rusqlite::params![
                rid, session_id, version, content.to_string(),
                status,
                markdown, store::now()
            ],
        ).map_err(|e| format!("保存双镜鉴复议报告失败：{e}"))?;
        conn.execute(
            "INSERT INTO dc_quality_gates(id,session_id,report_id,result,detail,created_at)
             VALUES(?1,?2,?3,?4,?5,?6)",
            rusqlite::params![store::uid("qg"), session_id, rid, status, gate_detail.to_string(), store::now()],
        ).map_err(|e| format!("保存双镜鉴复议闸门失败：{e}"))?;
    }

    Ok(())
}

/// 模式 C：跳过常规专家流程，直接由双镜鉴独立成案并生成报告。
async fn run_lens_only(sink: &Sink, session_id: &str, rt: &Runtime) -> Result<(), String> {
    let config = load_council_config()?;
    let conn = store::open()?;
    let ctx = load_context(&conn, session_id)?;
    let brief = build_brief(&ctx);
    let mode = crate::decision_council::dual_lens::store::session_mode(&conn, session_id);

    // 镜鉴独立模式也必须使用同一份实测、按延迟排序的免费端点名单；否则它会
    // 绕开标准委员会的快速路由，退回通用模型队列并再次遭遇慢端点或限流。
    let assignment = models::prepare_for_session(&config, session_id, 2).await?;
    add_message(
        &conn, session_id, "system", "系统", STAGE_PROPOSALS, "notice",
        &format!("已选定 {} 个当前实测可用的委员会模型，双镜鉴将按该顺序调用。", assignment.verified.len()),
        "", json!({"models": assignment.verified, "from_cache": assignment.from_cache}),
    )?;

    emit(sink, session_id, STAGE_PROPOSALS, STATUS_RUNNING, "两个镜鉴角色正在独立分析");
    let out = crate::decision_council::dual_lens::orchestrator::run_dual_lens(
        sink, &config, session_id, &brief, &mode, None, Some(rt),
    ).await?;
    if !out.rounds.iter().any(|r| r.round == "独立初稿" && r.usable()) {
        return Err("两个镜鉴均未形成可用初稿，未生成决策报告".into());
    }

    // V6.8 复盘：镜鉴独立成案同样按证据状态校正置信度（落库取较低者）。
    let objective = quality_gate::evidence_confidence(&ctx.evidence_rows);
    let base_confidence: &str = if out.partial { "MEDIUM" } else { "HIGH" };
    let lens_confidence = quality_gate::stricter(base_confidence, objective);
    if lens_confidence == "LOW" {
        let _ = add_message(
            &conn, session_id, "system", "系统", STAGE_PROPOSALS, "notice",
            "双镜鉴建议置信度已按证据状态校正为 LOW：这是待验证建议，不得直接批准；请先补证或完成最小验证实验。",
            "", json!({"confidence_objective": objective}),
        );
    }

    let final_json = out.rounds.last().map(|r| &r.parsed).unwrap_or(&Value::Null);
    let synth = json!({
        "recommended": {
            "title": final_json["title"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or("双镜鉴综合建议"),
            "summary": out.synthesis,
            "why_this": final_json["why_this"],
            "steps": final_json["steps"],
            "warning_thresholds": final_json["warning_thresholds"],
            "confidence": lens_confidence,
        },
        "action_flow": final_json["action_flow"],
        "unverified": final_json["unverified"],
        "strongest_dissent": {"text": final_json["dissent"]},
        "lens": {
            "mode": out.mode,
            "rounds": out.rounds.iter().map(|r| json!({
                "role": r.role, "round": r.round, "parse_state": r.parse_state,
                "skills": r.skills, "model": r.model, "routed_by_model": r.routed_by_model,
                "error": r.error,
            })).collect::<Vec<_>>(),
            "failures": out.failures,
            "partial": out.partial,
        },
    });
    let mut payload = render::report_payload(&conn, session_id, &synth, &ctx.evidence_rows)?;
    let gate_findings = quality_gate::check(&payload, &ctx.evidence_rows);
    let status = published_status(false, out.partial, &gate_findings);
    let gate_detail = json!({
        "hard_blockers": gate_findings.iter().filter(|f| f.level == quality_gate::HARD_BLOCKER).count(),
        "warnings": gate_findings.iter().filter(|f| f.level == quality_gate::WARNING).count(),
        "findings": gate_findings.iter().map(|f| json!({
            "level": f.level, "code": f.code, "detail": f.detail
        })).collect::<Vec<_>>(),
    });
    payload["status"] = json!(status);
    payload["quality_gate"] = gate_detail.clone();
    let markdown = render::markdown(&payload);
    let rid = store::uid("rpt");
    conn.execute(
        "INSERT INTO dc_reports(id,session_id,version,content,review_id,status,markdown,created_at,auto_published)
         VALUES(?1,?2,1,?3,NULL,?4,?5,?6,1)",
        rusqlite::params![
            rid, session_id, payload.to_string(),
            status,
            markdown, store::now()
        ],
    ).map_err(|e| format!("保存双镜鉴报告失败：{e}"))?;
    conn.execute(
        "INSERT INTO dc_quality_gates(id,session_id,report_id,result,detail,created_at)
         VALUES(?1,?2,?3,?4,?5,?6)",
        rusqlite::params![store::uid("qg"), session_id, rid, status, gate_detail.to_string(), store::now()],
    ).map_err(|e| format!("保存双镜鉴报告闸门失败：{e}"))?;

    set_stage(&conn, session_id, STAGE_REPORT_REVIEW, "报告已生成并自动交付")?;
    set_status(&conn, session_id, STATUS_COMPLETED, None)?;
    emit(sink, session_id, STAGE_REPORT_REVIEW, STATUS_COMPLETED, "报告已生成，可以直接查看");
    Ok(())
}

async fn synthesize_and_report(
    sink: &Sink,
    config: &AIConfig,
    session_id: &str,
    rt: &Runtime,
    conn: &rusqlite::Connection,
    complete_after_report: bool,
) -> Result<(), String> {
    // ── 7. 综合决策 ───────────────────────────────────────────
    gate(rt, sink, session_id, STAGE_SYNTHESIZE).await?;
    set_stage(conn, session_id, STAGE_SYNTHESIZE, "议长正在综合形成首选方案")?;
    emit(sink, session_id, STAGE_SYNTHESIZE, STATUS_RUNNING, "议长正在综合形成首选方案");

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

    let (mut synth, model) = ask(
        sink, config, session_id, STAGE_SYNTHESIZE, "leader",
        &role_prompt(&ctx, "leader"),
        &prompt::synthesize_prompt(&brief, &plans_text, &review_text, &dispute_text, &summary.to_string()),
        4200,
    ).await?;
    // 一次定向补齐：最强反对意见与备选方案是报告硬要求，缺一不可。
    let _ = repair_contract(
        sink, config, session_id, STAGE_SYNTHESIZE, "leader",
        &role_prompt(&ctx, "leader"),
        &prompt::synthesize_prompt(&brief, &plans_text, &review_text, &dispute_text, &summary.to_string()),
        &mut synth,
        &["strongest_dissent", "alternatives"],
        "strongest_dissent: {text, held_by, valid_when}；alternatives: [{title, when_to_choose, main_risk}]",
    ).await;

    // V6.8 复盘（推荐可信度）：置信度不得只信模型自报。
    // 用证据状态算客观档位，落库永远取「自报 ∨ 客观」中较低者；
    // 被降级时留痕一条 notice，用户能看到"为什么从 HIGH 变成 LOW"。
    let objective = quality_gate::evidence_confidence(&ctx.evidence_rows);
    let self_reported = prompt::s(&synth["recommended"], "confidence");
    let final_confidence = quality_gate::stricter(&self_reported, objective);
    if final_confidence != self_reported {
        let _ = add_message(
            conn, session_id, "system", "系统", STAGE_SYNTHESIZE, "notice",
            &format!(
                "置信度已按证据状态校正：模型自报「{}」，本会话证据状态支持「{}」（已核验 {}/{} 条），已按较低档落库。低置信建议只是待验证假设，请先补证或完成最小验证实验。",
                self_reported, objective,
                summary["verified"].as_i64().unwrap_or(0),
                summary["total"].as_i64().unwrap_or(0),
            ),
            "", json!({"confidence_self_reported": self_reported, "confidence_objective": objective}),
        );
    }
    synth["recommended"]["confidence"] = json!(final_confidence);

    add_message(
        conn, session_id, "leader", "议长", STAGE_SYNTHESIZE, "synthesis",
        &chatmsg::synthesis_from_json(&synth["recommended"]),
        &model, json!({"confidence": prompt::s(&synth["recommended"], "confidence")}),
    )?;

    // ── 8. 报告复核 ───────────────────────────────────────────
    gate(rt, sink, session_id, STAGE_REPORT_REVIEW).await?;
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
            sink, config, session_id, STAGE_REPORT_REVIEW, "report_reviewer",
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
            &chatmsg::report_review(&verdict, attempts, &prompt::s(&review, "notes")),
            &review_model, json!({"verdict": verdict}),
        )?;

        if verdict == "PASS" || !has_high || attempts >= 2 {
            break;
        }
        // 退回一次：把 HIGH 缺陷作为补充要求重新综合，改动会记录在报告版本里。
        gate(rt, sink, session_id, STAGE_SYNTHESIZE).await?;
        let fix_text = issues.iter()
            .filter(|i| prompt::s(i, "severity").eq_ignore_ascii_case("HIGH"))
            .map(|i| format!("- [{}] {}", prompt::s(i, "area"), prompt::s(i, "detail")))
            .collect::<Vec<_>>().join("\n");
        let ctx2 = load_context(conn, session_id)?;
        let (repaired, repair_model) = ask(
            sink, config, session_id, STAGE_SYNTHESIZE, "leader",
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
    // 第十一章：报告自动生成即交付，不再挂在"待人工审批"上。
    // 复核结论与质量闸门照旧落库，审计能力一条不少；
    // 变的是「已生成」不再被混同为「未经批准前不可用」。
    let report_status = if verdict == "PASS" {
        "PUBLISHED_AUTO"
    } else {
        "PUBLISHED_AUTO_FLAGGED"
    };
    let version: i64 = conn
        .query_row("SELECT COALESCE(MAX(version),0)+1 FROM dc_reports WHERE session_id=?1", [session_id], |r| r.get(0))
        .unwrap_or(1);
    let report_id = store::uid("rpt");
    conn.execute(
        "INSERT INTO dc_reports(id,session_id,version,content,review_id,status,markdown,created_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
        rusqlite::params![
            report_id, session_id, version, content.to_string(),
            review_id, report_status, markdown, store::now()
        ],
    ).map_err(|e| format!("保存报告失败：{e}"))?;

    // ── 9. 最终质量闸门（V6.1 P1）────────────────────────────────
    // 模型复核只是"意见"，最终能否交付由本地可检查的闸门决定：
    // 引用不存在的证据 / 关键财务算错 / 谎报审批状态 → DRAFT_FLAGGED。
    let gate_findings = quality_gate::check(&content, &ctx.evidence_rows);
    let final_status = published_status(false, report_status == "PUBLISHED_AUTO_FLAGGED", &gate_findings);
    let gate_detail = json!({
        "hard_blockers": gate_findings.iter().filter(|f| f.level == quality_gate::HARD_BLOCKER).count(),
        "warnings": gate_findings.iter().filter(|f| f.level == quality_gate::WARNING).count(),
        "findings": gate_findings.iter().map(|f| json!({
            "level": f.level, "code": f.code, "detail": f.detail
        })).collect::<Vec<_>>(),
        "checked_at": chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
    });
    conn.execute(
        "INSERT INTO dc_quality_gates(id,session_id,report_id,result,detail,created_at)
         VALUES(?1,?2,?3,?4,?5,?6)",
        rusqlite::params![
            store::uid("qg"), session_id, report_id, final_status,
            gate_detail.to_string(), store::now()
        ],
    ).map_err(|e| format!("保存质量闸门失败：{e}"))?;
    if let Some(object) = content.as_object_mut() {
        object.insert("quality_gate".into(), gate_detail.clone());
        object.insert("status".into(), json!(final_status));
    }
    conn.execute(
        "UPDATE dc_reports SET status=?1, content=?2, markdown=?3, auto_published=1 WHERE id=?4",
        rusqlite::params![final_status, content.to_string(), render::markdown(&content), report_id],
    ).map_err(|e| format!("更新报告状态失败：{e}"))?;
    // 闸门结论写进群聊，让用户一眼看到为什么被拦。
    let hard_count = gate_findings.iter().filter(|f| f.level == quality_gate::HARD_BLOCKER).count();
    let warn_count = gate_findings.iter().filter(|f| f.level == quality_gate::WARNING).count();
    add_message(
        conn, session_id, "system", "质量闸门", STAGE_REPORT_REVIEW, "quality_gate",
        &format!(
            "质量闸门：严重问题 {hard_count} 条、提醒 {warn_count} 条。报告状态：{final_status}。{}",
            gate_findings.iter().map(|f| format!("[{}] {}", f.code, f.detail)).collect::<Vec<_>>().join("\n")
        ),
        "",
        json!({"hard_blockers": hard_count, "warnings": warn_count, "status": final_status}),
    )?;

    // 第十一章：报告已生成即完成，不等待人工审批。
    // 用户仍可主动发起「定向复议」或重新讨论，那是他的选择，不是流程卡点。
    set_stage(conn, session_id, STAGE_REPORT_REVIEW, if complete_after_report { "报告已生成并自动交付" } else { "专家报告已生成，双镜鉴正在复议" })?;
    if complete_after_report {
        set_status(conn, session_id, STATUS_COMPLETED, None)?;
    }
    store::set_checkpoint(conn, session_id, STAGE_REPORT_REVIEW)?;
    emit(sink, session_id, STAGE_REPORT_REVIEW,
        if complete_after_report { STATUS_COMPLETED } else { STATUS_RUNNING },
        if complete_after_report { "报告已生成，可以直接查看" } else { "专家报告已生成，双镜鉴正在复议" });
    Ok(())
}

/// 定向复议：用户补充资料或点名角色后，只重跑质询→修订→综合→复核。
async fn run_recheck(
    sink: &Sink,
    session_id: &str,
    rt: &Runtime,
    focus: &str,
    role_id: &str,
) -> Result<(), String> {
    let config = load_council_config()?;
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
    emit(sink, session_id, STAGE_CHALLENGE, STATUS_RUNNING, "正在按你的复议要求重新质询");
    gate(rt, sink, session_id, STAGE_CHALLENGE).await?;

    // 跨阶段变量用赋值传递，不允许遮蔽：遮蔽会让后续阶段拿到空摘要。
    let mut plans_text = plans_digest(&conn, session_id)?;
    let name = role_name(&ctx, reviewer);
    let (data, model) = ask(
        sink, &config, session_id, STAGE_CHALLENGE, reviewer,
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
        gate(rt, sink, session_id, STAGE_REVISE).await?;
        let Some(plan) = store::one(
            &conn,
            "SELECT * FROM dc_plans WHERE session_id=?1 AND plan_key=?2 ORDER BY version DESC LIMIT 1",
            &[&session_id, &plan_key.to_string()],
        ) else { continue };
        let role = plan["role_id"].as_str().unwrap_or(if index == 0 { "planner_a" } else { "planner_b" }).to_string();
        let role_name_text = role_name(&ctx, &role);
        if let Ok((data, rev_model)) = ask(
            sink, &config, session_id, STAGE_REVISE, &role,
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

    synthesize_and_report(sink, &config, session_id, rt, &conn, true).await
}

/// 把每份方案的最新版本拼成审查输入。
fn plans_digest(conn: &rusqlite::Connection, session_id: &str) -> Result<String, String> {
    let plans = store::query_json(
        conn,
        "SELECT p.*,COALESCE(r.name,p.role_id,'专家') AS role_name FROM dc_plans p
         LEFT JOIN dc_roles r ON r.id=p.role_id WHERE p.session_id=?1 AND p.version=(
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
            "【{}的《{}》】（内部编号 {}，v{}）{}\n摘要：{}\n步骤：{}\n成立条件：{}\n论断：{}\n预算/成本：{}",
            p["role_name"].as_str().unwrap_or("专家"),
            p["title"].as_str().unwrap_or("未命名"),
            p["plan_key"].as_str().unwrap_or("?"),
            p["version"],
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
    if !matches!(config.provider.as_str(), "openrouter" | "deepseek") {
        return json!({
            "provider": config.provider, "usable": false,
            "message": "决策委员会仅支持 OpenRouter 免费模型或用户主动配置的 DeepSeek 官方 API。",
            "routes": []
        });
    }
    let mut gate = crate::ai_provider::account_gate(&config).await;
    gate["routes"] = json!(crate::ai_provider::routes(&config));
    gate["active_model"] = json!(config.model);
    gate["usable"] = json!(gate["key_ok"].as_bool().unwrap_or(false) && !gate["quota_exhausted"].as_bool().unwrap_or(false));
    gate["paid_guard"] = json!(if config.provider=="deepseek" {"DeepSeek 只使用 AI 设置中明确选择的模型；默认 Flash，不会自动回退或切换 Pro。测试或开始会议后按官方账户计费。"} else {"本模块不会自动调用任何收费模型"});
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
    let sink = Sink::App(app);
    tauri::async_runtime::spawn_blocking(move || {
        let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
            Ok(runtime) => runtime,
            Err(_) => return,
        };
        let _ = runtime.block_on(eval_run(&sink, &case_id, &mode));
    });
}

/// 对外暴露的评测执行接口（供集成测试驱动 A/B/C 对照实测）。
///
/// 返回评测会话 id 与自动粗筛结果；人工评审栏留给真人填写。
pub async fn eval_run_public(sink: &Sink, case_id: &str, mode: &str) -> Result<Value, String> {
    let case = super::cases::find(case_id).ok_or_else(|| "案例不存在".to_string())?;
    let session_id = store::uid("eval");
    eval_run_with_session(sink, case_id, mode, session_id.clone()).await?;
    let conn = store::open()?;
    let row = store::one(
        &conn,
        "SELECT score,detail,latency_ms,model FROM dc_eval_results WHERE session_id=?1 ORDER BY created_at DESC LIMIT 1",
        &[&session_id],
    )
    .ok_or_else(|| "评测未产生结果".to_string())?;
    let detail: Value = serde_json::from_str(row["detail"].as_str().unwrap_or("{}")).unwrap_or(json!({}));
    Ok(json!({
        "session_id": session_id,
        "score": row["score"],
        "coverage": detail["coverage"],
        "traps_triggered": detail["traps_triggered"],
        "miss": detail["miss"],
        "model": row["model"],
        "latency_ms": row["latency_ms"],
    }))
}

async fn eval_run(sink: &Sink, case_id: &str, mode: &str) -> Result<(), String> {
    let session_id = store::uid("eval");
    eval_run_with_session(sink, case_id, mode, session_id).await
}

async fn eval_run_with_session(sink: &Sink, case_id: &str, mode: &str, session_id: String) -> Result<(), String> {
    let case = super::cases::find(case_id).ok_or_else(|| "案例不存在".to_string())?;
    let config = load_council_config()?;
    let conn = store::open()?;
    let issue = prompt::s(&case, "issue");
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
                sink, &config, &session_id, "EVAL_SINGLE", "leader",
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
                sink, &config, &session_id, "EVAL_CHAT", "planner_a",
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
                sink, &config, &session_id, "EVAL_CHAT", "auditor",
                &role_prompt(&ctx, "auditor"),
                &prompt::audit_prompt(&brief, &plans_text, "监察官", "检查证据与执行可行性"), 2600,
            ).await.unwrap_or((json!({"reviews": []}), String::new()));
            let review_text = prompt::arr(&audit, "reviews").iter()
                .map(|r| format!("- [{}] {}", prompt::s(r, "verdict"), prompt::s(r, "issue")))
                .collect::<Vec<_>>().join("\n");
            let (synth, _) = ask(
                sink, &config, &session_id, "EVAL_CHAT", "leader",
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
            run_full(sink, &session_id, &rt).await?;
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
    emit(sink, &session_id, "DONE", "EVAL_DONE", &format!("{case_id}/{mode} 评测完成"));
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test] fn fixed_role_primary_is_preserved_and_tested_fallbacks_remain_available(){
        let models=vec!["fast:free".into(),"backup:free".into()];
        assert_eq!(super::ordered_candidates(models.clone(),Some("backup:free".into()),true),vec!["backup:free","fast:free"]);
        assert_eq!(super::ordered_candidates(models.clone(),Some("trial".into()),true),vec!["trial","fast:free","backup:free"]);
        assert_eq!(super::ordered_candidates(models,Some("other:free".into()),false),vec!["fast:free","backup:free"]);
    }
    #[test] fn temporary_failure_keeps_the_same_expert_task_retryable(){
        let error="实测可用模型 fast:free 本轮不可用（HTTP 429） [retryable=true] [retry_after=12]";
        assert!(super::retryable_failure(error));assert_eq!(super::retry_after_failure(error),Some(12));
        assert_eq!(super::visible_failure(error),"实测可用模型 fast:free 本轮不可用（HTTP 429）");
        assert!(super::retryable_failure("ultra:free: 模型输出超时或停滞；lightning:free: 模型连接失败"));
        assert!(!super::retryable_failure("HTTP 401：密钥无效"));
    }
    #[test] fn long_structured_phases_receive_a_completion_first_output_limit(){
        let proposal=super::output_budget_instruction("INDEPENDENT_PROPOSALS");
        let selector=super::output_budget_instruction("DISCUSSION_SELECT");
        assert!(proposal.contains("1100") && proposal.contains("steps 与 claims 各最多 4 项") && proposal.contains("完整、可解析的 JSON"));
        assert!(selector.contains("180"));
        assert_ne!(proposal,selector);
    }
    use super::*;

    #[test]
    fn published_report_never_loses_existing_or_new_flags() {
        let blocker = quality_gate::Finding {
            level: quality_gate::HARD_BLOCKER,
            code: "TEST_BLOCKER",
            detail: "测试严重问题".to_string(),
        };
        assert_eq!(published_status(false, false, &[]), "PUBLISHED_AUTO");
        assert_eq!(published_status(true, false, &[]), "PUBLISHED_AUTO_FLAGGED");
        assert_eq!(published_status(false, true, &[]), "PUBLISHED_AUTO_FLAGGED");
        assert_eq!(published_status(false, false, &[blocker]), "PUBLISHED_AUTO_FLAGGED");
    }

    /// 「自然语言表达最高规则」必须从**第一次发言**就生效，
    /// 而不是等到最终报告才统一改写。
    ///
    /// 这里逐个角色验证 `role_prompt` 的输出都带上了全局规则；
    /// 用户在角色管理里自定义的角色同样覆盖到（走同一条代码路径）。
    #[test]
    fn every_role_prompt_carries_the_global_expression_rule() {
        let mut role_names = std::collections::HashMap::new();
        role_names.insert(
            "planner_a".to_string(),
            ("策论家·甲".to_string(), "你是策论家。".to_string()),
        );
        role_names.insert(
            "custom_user_role".to_string(),
            ("我自己的角色".to_string(), "按你自己的方式回答。".to_string()),
        );
        let ctx = Context {
            issue: "测试议题".to_string(),
            contract: json!({}),
            evidence_rows: Vec::new(),
            pack: String::new(),
            role_names,
        };
        for role_id in ["planner_a", "custom_user_role"] {
            let text = role_prompt(&ctx, role_id);
            assert!(
                text.contains(prompt::PLAIN_LANGUAGE_MARKER),
                "角色 {role_id} 的提示词没有带上表达规则"
            );
            assert!(
                text.contains(prompt::PLAIN_LANGUAGE_RULE.trim()),
                "角色 {role_id} 的提示词没有带上规则正文"
            );
            assert_eq!(
                text.matches(prompt::PLAIN_LANGUAGE_MARKER).count(),
                1,
                "角色 {role_id} 的规则被重复注入了"
            );
        }
    }

    /// 找不到角色时走兜底提示词，兜底也必须带规则。
    #[test]
    fn fallback_role_prompt_also_carries_the_rule() {
        let ctx = Context {
            issue: "测试议题".to_string(),
            contract: json!({}),
            evidence_rows: Vec::new(),
            pack: String::new(),
            role_names: std::collections::HashMap::new(),
        };
        let text = role_prompt(&ctx, "not_exists");
        assert!(text.contains(prompt::PLAIN_LANGUAGE_MARKER));
    }

    /// 2026-10-25 实测缺陷 Q 的守护测试：看门狗必须**真的**把挂起的请求打断。
    ///
    /// 实测现象：`chat_single` 内部的 reqwest 240 秒超时没能兜住一次
    /// 挂起 20 分钟以上的请求，整个会议永久卡死。
    /// 这个用例用一个"永不返回"的 future 证明外层看门狗有效。
    #[test]
    fn watchdog_interrupts_a_hanging_call() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("构建测试运行时失败");
        let outcome = rt.block_on(async {
            // 用 1 秒时限的看门狗（生产是 35 秒），测试才不会真的等 35 秒。
            with_watchdog_secs::<u64>(1, async {
                // 模拟"服务端挂起不返回"：永远 pending。
                std::future::pending::<()>().await;
                unreachable!()
            })
            .await
        });
        assert!(
            matches!(outcome, Watchdog::TimedOut),
            "挂起的调用必须被看门狗打断，实际：{outcome:?}"
        );
    }

    /// 反向：正常返回的调用不得被误判为超时。
    #[test]
    fn watchdog_does_not_fire_on_normal_completion() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("构建测试运行时失败");
        let outcome = rt.block_on(async {
            with_watchdog(async { Ok::<u64, crate::ai_provider::CallFailure>(42) }).await
        });
        match outcome {
            Watchdog::Finished(Ok(value)) => assert_eq!(value, 42),
            other => panic!("正常返回不应被判超时：{other:?}"),
        }
    }

    /// 看门狗时限必须是**有限且合理**的值，不能是"等于没有"。
    #[test]
    fn watchdog_limit_is_finite_and_bounded() {
        assert!(MODEL_CALL_WATCHDOG_SECS > 0, "看门狗时限必须为正");
        assert!(
            MODEL_CALL_WATCHDOG_SECS <= 600,
            "看门狗时限过长，失去兜底意义：{MODEL_CALL_WATCHDOG_SECS}"
        );
        // 快速免费路由不能等待到分钟级；35 秒足够容纳普通短回复，失败后应切换。
        assert!(
            (20..=60).contains(&MODEL_CALL_WATCHDOG_SECS),
            "快速路由的看门狗应在 20~60 秒：{MODEL_CALL_WATCHDOG_SECS}"
        );
    }
}
