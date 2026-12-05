//! AI 决策委员会 V6.0 —— 独立模块，只做加法。
//!
//! 边界（刻意不动的东西）：
//! - 不碰灵犀对账、发票对账、账票税联合核对、规则学习、便签、待办、
//!   剪贴板、截图、批量打印的任何算法与交互；
//! - 不复用 `efficiency.db`，全部数据写在 `decision_council.db`；
//! - AI 只通过现有 `ai_provider` 免费队列调用，绝不自动使用收费模型。

pub mod cases;
pub mod chatmsg;
pub mod engine;
pub mod evidence;
pub mod history_lens;
pub mod models;
pub mod prompt;
pub mod quality_gate;
pub mod render;
pub mod roles;
pub mod dual_lens;
pub mod discussion;
pub mod lenient;
pub mod skill_adapter;
pub mod store;

use serde_json::{json, Value};
pub mod model_selection;
use tauri::Manager;

// ── 窗口 ─────────────────────────────────────────────────────────

pub fn open_window(app: &tauri::AppHandle) -> Result<(), String> {
    let label = "council";
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }
    tauri::WebviewWindowBuilder::new(app, label, tauri::WebviewUrl::App("council.html".into()))
        .title("AI 决策委员会")
        .inner_size(1320.0, 860.0)
        .min_inner_size(1040.0, 680.0)
        .center()
        .build()
        .map_err(|e| format!("打开决策委员会窗口失败：{e}"))?;
    Ok(())
}

#[tauri::command]
pub async fn dc_open(app: tauri::AppHandle) -> Result<(), String> {
    open_window(&app)
}

// ── 模型状态 ─────────────────────────────────────────────────────

#[tauri::command]
pub async fn dc_model_status() -> Result<Value, String> {
    Ok(engine::model_status().await)
}

/// 模块偏好设置（V6.1）。当前键：
/// - override_fallback：角色指定模型不可用时的回退策略，"fail"（默认，明确失败）
///   或 "auto"（回退自动免费队列并留痕）。
#[tauri::command]
pub fn dc_set_preference(key: String, value: String) -> Result<(), String> {
    let allowed = ["override_fallback"];
    if !allowed.contains(&key.as_str()) {
        return Err(format!("不支持的偏好项：{key}"));
    }
    if key == "override_fallback" && !matches!(value.as_str(), "fail" | "auto") {
        return Err("回退策略只能是 fail（明确失败）或 auto（回退自动队列）".into());
    }
    let conn = store::open()?;
    conn.execute(
        "INSERT INTO dc_preferences(key,value) VALUES(?1,?2)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        rusqlite::params![key, value],
    )
    .map_err(|e| format!("保存偏好失败：{e}"))?;
    Ok(())
}

#[tauri::command]
pub fn dc_get_preferences() -> Result<Value, String> {
    let conn = store::open()?;
    let rows = store::query_json(&conn, "SELECT key,value FROM dc_preferences", &[])?;
    let mut map = serde_json::Map::new();
    for row in rows {
        if let (Some(k), Some(v)) = (row["key"].as_str(), row["value"].as_str()) {
            map.insert(k.to_string(), json!(v));
        }
    }
    map.entry("override_fallback".to_string())
        .or_insert_with(|| json!("fail"));
    Ok(Value::Object(map))
}

// ── 角色库 ───────────────────────────────────────────────────────

#[tauri::command]
pub fn dc_list_roles() -> Result<Vec<Value>, String> {
    let conn = store::open()?;
    roles::seed(&conn)?;
    roles::list(&conn)
}

#[tauri::command]
pub fn dc_save_role(payload: Value) -> Result<(), String> {
    let conn = store::open()?;
    roles::seed(&conn)?;
    let id = store::text(payload.get("id"));
    if id.is_empty() {
        return Err("角色 id 不能为空".into());
    }
    let existing = roles::get(&conn, &id);
    let builtin = existing.as_ref().and_then(|v| v["builtin"].as_i64()).unwrap_or(0);
    if existing.is_none() {
        // 新建角色：必须由用户显式确认后才入库（§3.2）。
        conn.execute(
            "INSERT INTO dc_roles(id,kind,name,duty,capability,phases,enabled,system_prompt,prompt_version,model_override,schema_version,builtin,created_at)
             VALUES(?1,'custom',?2,?3,?4,'AUDIT|TARGETED_CHALLENGE',1,?5,?6,NULL,?7,0,?8)",
            rusqlite::params![
                id,
                store::text(payload.get("name")),
                store::text(payload.get("duty")),
                store::text(payload.get("capability")),
                store::text(payload.get("system_prompt")),
                format!("{}-custom", roles::PROMPT_VERSION),
                roles::SCHEMA_VERSION,
                store::now()
            ],
        )
        .map_err(|e| format!("新建角色失败：{e}"))?;
        return Ok(());
    }
    // 内置角色只允许改启用状态与模型覆盖，避免误改不可复现的提示词。
    if builtin == 1 {
        if let Some(enabled) = payload.get("enabled").and_then(|v| v.as_bool()) {
            conn.execute(
                "UPDATE dc_roles SET enabled=?1 WHERE id=?2",
                rusqlite::params![if enabled { 1 } else { 0 }, id],
            )
            .map_err(|e| format!("更新角色失败：{e}"))?;
        }
        if let Some(model) = payload.get("model_override") {
            let text = store::text(Some(model));
            // 只接受免费端点，防止通过角色覆盖把委员会引向收费模型。
            if !text.is_empty() && !text.ends_with(":free") {
                return Err("角色模型覆盖只允许以 :free 结尾的免费端点".into());
            }
            conn.execute(
                "UPDATE dc_roles SET model_override=?1 WHERE id=?2",
                rusqlite::params![if text.is_empty() { None } else { Some(text) }, id],
            )
            .map_err(|e| format!("更新角色模型失败：{e}"))?;
        }
        if let Some(mode) = payload.get("dispatch_mode").and_then(|v| v.as_str()) {
            if !matches!(mode, "AUTO" | "MANUAL") {
                return Err("角色调用方式只能是 AUTO（智能调度）或 MANUAL（仅手动邀请）".into());
            }
            conn.execute(
                "UPDATE dc_roles SET dispatch_mode=?1 WHERE id=?2",
                rusqlite::params![mode, id],
            )
            .map_err(|e| format!("更新角色调用方式失败：{e}"))?;
        }
        return Ok(());
    }
    // 自定义角色：可改全部字段；模型覆盖同样只接受 :free。
    // 注意：payload 未带 model_override 时不清空原值（允许只改启停等局部字段）。
    let has_override = payload.get("model_override").is_some();
    let model_text = payload
        .get("model_override")
        .map(|m| store::text(Some(m)))
        .unwrap_or_default();
    if has_override && !model_text.is_empty() && !model_text.ends_with(":free") {
        return Err("角色模型覆盖只允许以 :free 结尾的免费端点".into());
    }
    if has_override {
        conn.execute(
            "UPDATE dc_roles SET name=?1, duty=?2, capability=?3, system_prompt=?4, enabled=?5, model_override=?6 WHERE id=?7",
            rusqlite::params![
                store::text(payload.get("name")),
                store::text(payload.get("duty")),
                store::text(payload.get("capability")),
                store::text(payload.get("system_prompt")),
                if payload.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true) { 1 } else { 0 },
                if model_text.is_empty() { None } else { Some(model_text) },
                id
            ],
        )
        .map_err(|e| format!("更新角色失败：{e}"))?;
    } else {
        conn.execute(
            "UPDATE dc_roles SET name=?1, duty=?2, capability=?3, system_prompt=?4, enabled=?5 WHERE id=?6",
            rusqlite::params![
                store::text(payload.get("name")),
                store::text(payload.get("duty")),
                store::text(payload.get("capability")),
                store::text(payload.get("system_prompt")),
                if payload.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true) { 1 } else { 0 },
                id
            ],
        )
        .map_err(|e| format!("更新角色失败：{e}"))?;
    }
    Ok(())
}

#[tauri::command]
pub fn dc_delete_role(id: String) -> Result<(), String> {
    let conn = store::open()?;
    let builtin = roles::get(&conn, &id)
        .and_then(|v| v["builtin"].as_i64())
        .unwrap_or(1);
    if builtin == 1 {
        return Err("内置角色不可删除，只能停用".into());
    }
    conn.execute("DELETE FROM dc_roles WHERE id=?1 AND builtin=0", [&id])
        .map_err(|e| format!("删除角色失败：{e}"))?;
    Ok(())
}

// ── 会话 ─────────────────────────────────────────────────────────

#[tauri::command]
pub fn dc_list_sessions() -> Result<Vec<Value>, String> {
    let conn = store::open()?;
    store::query_json(
        &conn,
        "SELECT s.id,s.title,s.status,s.stage,s.triage,s.progress,s.failure,s.paused,s.internal,
                s.created_at,s.updated_at,
                (SELECT COUNT(*) FROM dc_messages m WHERE m.session_id=s.id) AS message_count,
                (SELECT COUNT(*) FROM dc_evidence e WHERE e.session_id=s.id) AS evidence_count,
                (SELECT MAX(version) FROM dc_reports r WHERE r.session_id=s.id) AS report_version
         FROM dc_sessions s WHERE s.internal=0 ORDER BY s.updated_at DESC LIMIT 200",
        &[],
    )
}

#[tauri::command]
pub fn dc_create_session(payload: Value) -> Result<String, String> {
    let issue = store::text(payload.get("issue")).trim().to_string();
    if issue.chars().count() < 4 {
        return Err("请把议题写具体一些（至少 4 个字）".into());
    }
    let conn = store::open()?;
    roles::seed(&conn)?;

    let title: String = issue.chars().take(28).collect();
    let session_id = store::uid("dcs");
    let now = store::now();
    conn.execute(
        "INSERT INTO dc_sessions(id,title,status,stage,issue_text,entry_mode,triage,progress,failure,paused,cancelled,internal,created_at,updated_at)
         VALUES(?1,?2,'DRAFT','CREATED',?3,?4,NULL,'尚未开始',NULL,0,0,0,?5,?5)",
        rusqlite::params![
            session_id, title, issue,
            store::text(payload.get("mode")).if_empty("COUNCIL"),
            now
        ],
    )
    .map_err(|e| format!("创建会话失败：{e}"))?;

    // V6.8 第八章：建会话时可直接指定决策模式（默认标准专家模式）。
    let mode = crate::decision_council::dual_lens::modes::normalize(
        &store::text(payload.get("decision_mode")),
    );
    let _ = crate::decision_council::dual_lens::store::set_session_mode(&conn, &session_id, mode);

    // 契约 v1：原始问题永久冻结，后续任何总结都不能悄悄改它。
    let goal = store::text(payload.get("goal"));
    let scope = store::text(payload.get("scope"));
    let constraints = store::text(payload.get("constraints"));
    conn.execute(
        "INSERT INTO dc_contracts(id,session_id,version,immutable_original,goal,scope,known_facts,success_criteria,resources,hard_constraints,missing_info,edited_by,created_at)
         VALUES(?1,?2,1,?3,?4,?5,NULL,NULL,NULL,?6,NULL,'user',?7)",
        rusqlite::params![store::uid("ct"), session_id, issue, goal, scope, constraints, now],
    )
    .map_err(|e| format!("保存决策契约失败：{e}"))?;

    // 用户陈述本身是最基础的证据，但只是"自述"，不是已核对事实。
    let mut add = |kind: &str, title: &str, content: &str, source: &str, limitations: &str| {
        if content.trim().is_empty() {
            return;
        }
        let _ = conn.execute(
            "INSERT INTO dc_evidence(id,session_id,kind,title,content,source,source_date,locality,url,accessed_at,hash,confidence,status,limitations,created_by,created_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,NULL,NULL,NULL,NULL,'USER',?8,?9,'user',?10)",
            rusqlite::params![
                store::uid("ev"), session_id, kind, title, content, source,
                chrono::Local::now().format("%Y-%m-%d").to_string(),
                evidence::USER_ASSERTED, limitations, store::now()
            ],
        );
    };
    add("user_statement", "用户原始议题", &issue, "用户输入", "用户自述，未经独立核验");
    add("user_statement", "背景补充", &store::text(payload.get("background")), "用户输入", "用户自述，未经独立核验");
    add("user_statement", "硬约束", &constraints, "用户输入", "用户自述，未经独立核验");

    // 剪贴板内容只在用户明确勾选时进入（§4.7）。
    if payload.get("include_clipboard").and_then(|v| v.as_bool()).unwrap_or(false) {
        let clip = store::text(payload.get("clipboard_text"));
        let clip: String = clip.chars().take(8000).collect();
        add("clipboard", "用户选中的剪贴板内容", &clip, "用户主动勾选的剪贴板", "用户选择导入，内容未核验");
    }

    // 附件只读 + 哈希；非文本格式不假装解析成功（§6.6）。
    // V6.1 P1：先过路径安全检查（符号链接 / 路径穿越 / 扩展名白名单 / 体积上限），
    // Excel/CSV 额外按行解析并保留可回查的行号。
    if let Some(paths) = payload.get("attachments").and_then(|v| v.as_array()) {
        for path in paths.iter().take(8) {
            let path_text = path.as_str().unwrap_or("");
            if path_text.trim().is_empty() {
                continue;
            }
            let file = std::path::PathBuf::from(path_text);
            let name = file
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(path_text)
                .to_string();
            let checked = evidence::check_attachment_path(&file);
            let is_sheet = checked
                .as_ref()
                .map(|c| matches!(c.extension.as_str(), "xlsx" | "xls" | "csv" | "tsv"))
                .unwrap_or(false);
            if is_sheet {
                // 表格：按行解析，行号可回查。
                match evidence::read_sheet(&file, 200) {
                    Ok((rows, note)) => {
                        let content = rows
                            .iter()
                            .map(|r| format!("第 {} 行：{}", r.row, r.text))
                            .collect::<Vec<_>>()
                            .join("\n");
                        let hash = evidence::hash_bytes(content.as_bytes());
                        let _ = conn.execute(
                            "INSERT INTO dc_evidence(id,session_id,kind,title,content,source,source_date,locality,url,accessed_at,hash,confidence,status,limitations,created_by,created_at)
                             VALUES(?1,?2,'file',?3,?4,?5,?6,NULL,NULL,?7,?8,'SOURCE',?9,?10,'user',?11)",
                            rusqlite::params![
                                store::uid("ev"), session_id, name, content, path_text,
                                chrono::Local::now().format("%Y-%m-%d").to_string(),
                                chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
                                hash, evidence::SOURCE_PRESENT, note, store::now()
                            ],
                        );
                    }
                    Err(error) => {
                        let _ = conn.execute(
                            "INSERT INTO dc_evidence(id,session_id,kind,title,content,source,source_date,locality,url,accessed_at,hash,confidence,status,limitations,created_by,created_at)
                             VALUES(?1,?2,'file',?3,NULL,?4,NULL,NULL,NULL,NULL,NULL,NULL,?5,?6,'user',?7)",
                            rusqlite::params![
                                store::uid("ev"), session_id, name, path_text,
                                evidence::UNVERIFIED, format!("表格未能读取：{error}"), store::now()
                            ],
                        );
                    }
                }
                continue;
            }
            match checked.and_then(|_| evidence::read_attachment(&file, 12000)) {
                Ok((content, hash, note)) => {
                    let _ = conn.execute(
                        "INSERT INTO dc_evidence(id,session_id,kind,title,content,source,source_date,locality,url,accessed_at,hash,confidence,status,limitations,created_by,created_at)
                         VALUES(?1,?2,'file',?3,?4,?5,?6,NULL,NULL,?7,?8,'SOURCE',?9,?10,'user',?11)",
                        rusqlite::params![
                            store::uid("ev"), session_id, name, content, path_text,
                            chrono::Local::now().format("%Y-%m-%d").to_string(),
                            chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
                            hash, evidence::SOURCE_PRESENT, note, store::now()
                        ],
                    );
                }
                Err(error) => {
                    let _ = conn.execute(
                        "INSERT INTO dc_evidence(id,session_id,kind,title,content,source,source_date,locality,url,accessed_at,hash,confidence,status,limitations,created_by,created_at)
                         VALUES(?1,?2,'file',?3,NULL,?4,NULL,NULL,NULL,NULL,NULL,NULL,?5,?6,'user',?7)",
                        rusqlite::params![
                            store::uid("ev"), session_id, name, path_text,
                            evidence::UNVERIFIED, format!("文件未能读取：{error}"), store::now()
                        ],
                    );
                }
            }
        }
    }

    // 第十一章：不再每次要求勾选授权。用户已配置 OpenRouter 并主动发起讨论，
    // 即视为同意把本场资料发送给所选模型。记录照写，便于事后追溯。
    let consent = payload.get("consent").and_then(|v| v.as_bool()).unwrap_or(true);
    let _ = conn.execute(
        "INSERT INTO dc_preferences(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        rusqlite::params![format!("consent:{session_id}"), if consent { "1" } else { "0" }],
    );
    Ok(session_id)
}

trait IfEmpty {
    fn if_empty(self, fallback: &str) -> String;
}
impl IfEmpty for String {
    fn if_empty(self, fallback: &str) -> String {
        if self.trim().is_empty() {
            fallback.to_string()
        } else {
            self
        }
    }
}

#[tauri::command]
pub fn dc_set_consent(session_id: String, consent: bool) -> Result<(), String> {
    let conn = store::open()?;
    conn.execute(
        "INSERT INTO dc_preferences(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        rusqlite::params![format!("consent:{session_id}"), if consent { "1" } else { "0" }],
    )
    .map_err(|e| format!("记录外发同意失败：{e}"))?;
    Ok(())
}

fn has_consent(conn: &rusqlite::Connection, session_id: &str) -> bool {
    conn.query_row(
        "SELECT value FROM dc_preferences WHERE key=?1",
        [format!("consent:{session_id}")],
        |r| r.get::<_, String>(0),
    )
    .map(|v| v == "1")
    .unwrap_or(false)
}

#[tauri::command]
pub fn dc_get_session(session_id: String) -> Result<Value, String> {
    let conn = store::open()?;
    roles::seed(&conn)?;
    // A desktop process cannot resume an in-flight network call after exit.
    // Preserve its messages, mark that run interrupted, and keep the last
    // completed report available for a fresh user-initiated run.
    if !engine::runtime(&session_id).running.load(std::sync::atomic::Ordering::SeqCst) {
        let _ = conn.execute(
            "UPDATE dc_discussion_runs SET status='INTERRUPTED',error='应用关闭时本轮未完成',finished_at=?2 WHERE session_id=?1 AND status='RUNNING'",
            rusqlite::params![session_id,store::now()],
        );
    }
    let session = store::one(&conn, "SELECT * FROM dc_sessions WHERE id=?1", &[&session_id])
        .ok_or_else(|| "会话不存在".to_string())?;
    let contract = store::one(
        &conn,
        "SELECT * FROM dc_contracts WHERE session_id=?1 ORDER BY version DESC LIMIT 1",
        &[&session_id],
    );
    let messages = store::query_json(
        &conn,
        "SELECT * FROM dc_messages WHERE session_id=?1 ORDER BY seq",
        &[&session_id],
    )?;
    let plans = store::query_json(
        &conn,
        "SELECT id,plan_key,version,angle,title,summary,body,change_reason,role_id,model,created_at
         FROM dc_plans WHERE session_id=?1 ORDER BY plan_key, version",
        &[&session_id],
    )?;
    let ev = store::query_json(&conn, "SELECT * FROM dc_evidence WHERE session_id=?1 ORDER BY created_at", &[&session_id])?;
    let disputes = store::query_json(&conn, "SELECT * FROM dc_disputes WHERE session_id=?1 ORDER BY created_at", &[&session_id])?;
    let reviews = store::query_json(
        &conn,
        "SELECT id,reviewer_id,reviewer_name,target_type,target_id,verdict,severity,content,created_at FROM dc_reviews WHERE session_id=?1 ORDER BY created_at",
        &[&session_id],
    )?;
    let report = store::one(
        &conn,
        "SELECT * FROM dc_reports WHERE session_id=?1 ORDER BY version DESC LIMIT 1",
        &[&session_id],
    );
    let reports = store::query_json(&conn,
        "SELECT * FROM dc_reports WHERE session_id=?1 ORDER BY version",
        &[&session_id])?;
    let discussion_runs = store::query_json(&conn,
        "SELECT * FROM dc_discussion_runs WHERE session_id=?1 ORDER BY started_at,id",
        &[&session_id])?;
    let discussion_participants = store::query_json(&conn,
        "SELECT * FROM dc_discussion_participants WHERE session_id=?1 ORDER BY joined_at,role_id",
        &[&session_id])?;
    let discussion_run_participants = store::query_json(&conn,
        "SELECT p.* FROM dc_discussion_run_participants p JOIN dc_discussion_runs r ON r.id=p.run_id WHERE r.session_id=?1 ORDER BY r.started_at,p.role_id",
        &[&session_id])?;
    let approvals = store::query_json(&conn, "SELECT * FROM dc_approvals WHERE session_id=?1 ORDER BY created_at", &[&session_id])?;
    let calls = store::query_json(
        &conn,
        "SELECT phase,role_id,actual_model,latency_ms,status,error,created_at FROM dc_api_calls WHERE session_id=?1 ORDER BY created_at",
        &[&session_id],
    )?;
    let snapshot = store::one(
        &conn,
        "SELECT snapshot,created_at FROM dc_role_snapshots WHERE session_id=?1 ORDER BY created_at DESC LIMIT 1",
        &[&session_id],
    );
    Ok(json!({
        "session": session,
        "contract": contract,
        "messages": messages,
        "plans": plans,
        "evidence": ev,
        "evidence_summary": evidence::summary(&ev),
        "disputes": disputes,
        "reviews": reviews,
        "report": report,
        "reports": reports,
        "discussion_runs": discussion_runs,
        "discussion_participants": discussion_participants,
        "discussion_run_participants": discussion_run_participants,
        "approvals": approvals,
        "api_calls": calls,
        "role_snapshot": snapshot,
        // 第十一章：恒为 true，前端不再弹授权确认。真实记录仍在 dc_preferences 里可查。
        "consent": true,
        "stages": engine::stage_order(),
    }))
}

#[tauri::command]
pub fn dc_start(app: tauri::AppHandle, session_id: String) -> Result<(), String> {
    let conn = store::open()?;
    let (status, _stage) = store::session_status(&conn, &session_id)?;
    // V6.1：区分"本进程有活引擎"与"库里残留的运行中状态"。重启后残留的
    // RUNNING/FAILED/CANCELLED 都允许从最近检查点重启，不重复已完成阶段。
    let live = engine::runtime(&session_id)
        .running
        .load(std::sync::atomic::Ordering::SeqCst);
    if live {
        return Err("本轮已经在运行中".into());
    }
    match status.as_str() {
        "PAUSED" => return Err("会话已暂停，请点「继续」恢复运行。".into()),
        // 第十一章：报告不再停在"等待审批"，因此这个分支基本不会再命中；
        // 但旧会话可能仍是该状态，保留兼容处理，允许重新讨论。
        "AWAIT_HUMAN" | "COMPLETED" => return Err("本轮已完成并生成报告；如需重新讨论请使用「定向复议」或新建议题。".into()),
        _ => {}
    }
    // 第十一章：这里原本会拦下未授权的会话，要求用户先预览再确认。
    // 现在改为自动补记一次同意并放行 —— 用户配置好模型、点了开始，就是授权。
    // 旧会话已有的授权记录原样保留，不做任何清理。
    if !has_consent(&conn, &session_id) {
        let _ = conn.execute(
            "INSERT INTO dc_preferences(key,value) VALUES(?1,'1') ON CONFLICT(key) DO UPDATE SET value='1'",
            [format!("consent:{session_id}")],
        );
        let _ = conn.execute(
            "INSERT INTO dc_preferences(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            rusqlite::params![format!("consent_source:{session_id}"), "auto_on_start"],
        );
    }
    let config = crate::deepseek_client::load_ai_config();
    if config.provider != "openrouter" {
        return Err("决策委员会只使用 OpenRouter 免费模型，当前服务商不是 OpenRouter。".into());
    }
    let resumed_from = store::checkpoint(&conn, &session_id);
    let _ = conn.execute(
        "UPDATE dc_sessions SET paused=0, cancelled=0, failure=NULL, status='RUNNING', progress=?2 WHERE id=?1",
        rusqlite::params![
            session_id,
            match &resumed_from {
                Some(stage) => format!("从检查点 {stage} 继续"),
                None => "准备开始".to_string(),
            }
        ],
    );
    engine::spawn(app, session_id, None);
    Ok(())
}

#[tauri::command]
pub fn dc_start_discussion(app: tauri::AppHandle, session_id: String, kind: String,
                           focus: String, rounds: i64, reply_to_message_id: Option<String>,
                           target_role_id: Option<String>) -> Result<String, String> {
    discussion::start(app, session_id, kind, focus, rounds, reply_to_message_id, target_role_id)
}

#[tauri::command]
pub fn dc_remove_discussion_lens(session_id: String, role_id: String) -> Result<(), String> {
    discussion::remove_participant(session_id, role_id)
}

#[tauri::command]
pub fn dc_invite_discussion_role(session_id: String, role_id: String) -> Result<(), String> {
    discussion::invite_role(session_id, role_id)
}

#[tauri::command]
pub fn dc_cancel_discussion(session_id: String) -> Result<(), String> {
    discussion::cancel(session_id)
}

/// 设置某会话的决策模式。非法值会被归一化成默认模式，不报错。
#[tauri::command]
pub fn dc_set_decision_mode(session_id: String, mode: String) -> Result<String, String> {
    let conn = store::open()?;
    // 会议进行中不允许换模式：引擎在启动时读模式，中途改只会造成"界面显示的
    // 和实际跑的不一致"。想换就先暂停/结束本轮，下一轮生效。
    let status: String = conn
        .query_row(
            "SELECT status FROM dc_sessions WHERE id=?1",
            [&session_id],
            |r| r.get(0),
        )
        .map_err(|_| "会话不存在".to_string())?;
    if status == "RUNNING" || status == "PAUSED"
        || engine::runtime(&session_id).running.load(std::sync::atomic::Ordering::SeqCst)
    {
        return Err("本轮正在运行，不能中途切换决策模式；等本轮结束后再切换".into());
    }
    let normalized = crate::decision_council::dual_lens::modes::normalize(&mode);
    crate::decision_council::dual_lens::store::set_session_mode(&conn, &session_id, &mode)?;
    Ok(normalized.to_string())
}

/// 读取某会话的决策模式与三模式选项（供界面展示）。
#[tauri::command]
pub fn dc_decision_modes(session_id: String) -> Result<Value, String> {
    let conn = store::open()?;
    let current = crate::decision_council::dual_lens::store::session_mode(&conn, &session_id);
    let options: Vec<Value> = crate::decision_council::dual_lens::modes::ALL_MODES
        .iter()
        .map(|m| json!({
            "id": *m,
            "name": crate::decision_council::dual_lens::modes::display_name(m),
            "desc": crate::decision_council::dual_lens::modes::one_line(m),
        }))
        .collect();
    Ok(json!({"current": current, "options": options}))
}

/// 供界面显示「已引入哪些开源 Skill」。
/// 列出某场会议的全部双镜鉴调用留痕（第十一章审计能力 / 第十二章"原始发言可查"）。
///
/// `raw_reply` 是模型当时返回的**原文**，一字不改；解析状态与结构化结果并列展示，
/// 用户可以自己核对"AI 到底说了什么"和"系统是怎么解析的"是否一致。
#[tauri::command]
pub fn dc_list_lens_runs(session_id: String) -> Result<Value, String> {
    let conn = store::open()?;
    let rows = store::query_json(
        &conn,
        "SELECT id, mode, round, role_id, skill_ids, parse_state, raw_reply, parsed, prompt_snapshot, routed_by_model, error, created_at
         FROM dc_lens_run WHERE session_id=?1 ORDER BY created_at, rowid",
        &[&session_id],
    )?;
    Ok(json!({"total": rows.len(), "runs": rows}))
}

#[tauri::command]
pub fn dc_skill_sources() -> Result<Value, String> {
    let all = crate::decision_council::skill_adapter::registry::all();
    let items: Vec<Value> = all
        .iter()
        .map(|m| json!({
            "skill_id": m.skill_id,
            "display_name": m.display_name,
            "owner_role": m.owner_role,
            "repo": m.repo,
            "commit_sha": m.commit_sha,
            "license": m.license,
            "version": m.version,
            "entry_file": m.entry_file,
            "when_to_use": m.when_to_use,
            "when_not_to_use": m.when_not_to_use,
            "enabled": m.enabled,
        }))
        .collect();
    // 旧七张方法卡只作兼容分类与界面导航，映射到新 Skill（V6.8 第五章）。
    let legacy: Vec<Value> = crate::decision_council::skill_adapter::registry::LEGACY_CARD_MAP
        .iter()
        .map(|(id, name, targets)| {
            json!({
                "card_id": id,
                "card_name": name,
                "skills": targets.iter().map(|s| json!({
                    "skill_id": s,
                    "display_name": crate::decision_council::skill_adapter::registry::find(s)
                        .map(|m| m.display_name.clone()).unwrap_or_else(|| s.to_string()),
                })).collect::<Vec<Value>>(),
            })
        })
        .collect();
    Ok(json!({"total": items.len(), "items": items, "legacy_cards": legacy}))
}

#[tauri::command]
pub fn dc_pause(session_id: String) -> Result<(), String> {
    let rt = engine::runtime(&session_id);
    rt.paused.store(true, std::sync::atomic::Ordering::SeqCst);
    let conn = store::open()?;
    conn.execute(
        "UPDATE dc_sessions SET paused=1, status='PAUSED', progress='已暂停' WHERE id=?1",
        [&session_id],
    )
    .map_err(|e| format!("暂停失败：{e}"))?;
    Ok(())
}

#[tauri::command]
pub fn dc_resume(session_id: String) -> Result<(), String> {
    // V6.1：没有活引擎时（如应用重启后残留的暂停态）不能只翻标志位，
    // 那会把会话置为 RUNNING 却没有任何东西在跑。引导用户用「开始」从检查点恢复。
    let live = engine::runtime(&session_id)
        .running
        .load(std::sync::atomic::Ordering::SeqCst);
    if !live {
        return Err("本进程内没有正在运行的讨论（可能应用重启过）。请点「开始」，会从最近检查点继续，不重复已完成阶段。".into());
    }
    let rt = engine::runtime(&session_id);
    rt.paused.store(false, std::sync::atomic::Ordering::SeqCst);
    let conn = store::open()?;
    conn.execute(
        "UPDATE dc_sessions SET paused=0, status='RUNNING' WHERE id=?1",
        [&session_id],
    )
    .map_err(|e| format!("恢复失败：{e}"))?;
    Ok(())
}

#[tauri::command]
pub fn dc_cancel(session_id: String) -> Result<(), String> {
    let rt = engine::runtime(&session_id);
    rt.cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
    rt.paused.store(false, std::sync::atomic::Ordering::SeqCst);
    let conn = store::open()?;
    conn.execute(
        "UPDATE dc_sessions SET cancelled=1, paused=0, progress='已取消' WHERE id=?1",
        [&session_id],
    )
    .map_err(|e| format!("取消失败：{e}"))?;
    Ok(())
}

#[tauri::command]
pub fn dc_delete_session(session_id: String) -> Result<(), String> {
    let mut conn = store::open()?;
    if engine::runtime(&session_id).running.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("议题仍在讨论，请先停止本轮再删除".into());
    }
    let tx = conn.transaction().map_err(|e| format!("准备删除议题失败：{e}"))?;
    let execute = |sql: &str| tx.execute(sql, [&session_id])
        .map_err(|e| format!("删除议题数据失败：{e}"));

    // 先清二级关联，再清所有直接挂到会话的记录。任何一步失败都会回滚，
    // 不允许出现“列表已删、隐私记录仍残留”的半删除状态。
    execute("DELETE FROM dc_claim_evidence WHERE claim_id IN (SELECT id FROM dc_claims WHERE session_id=?1)")?;
    execute("DELETE FROM dc_claim_evidence_detail WHERE claim_id IN (SELECT id FROM dc_claims WHERE session_id=?1)")?;
    execute("DELETE FROM dc_discussion_run_participants WHERE run_id IN (SELECT id FROM dc_discussion_runs WHERE session_id=?1)")?;
    for table in [
        "dc_messages", "dc_plans", "dc_claims", "dc_evidence", "dc_disputes", "dc_reviews",
        "dc_api_calls", "dc_contracts", "dc_role_snapshots", "dc_outbound_previews",
        "dc_approvals", "dc_quality_gates", "dc_reports", "dc_discussion_runs",
        "dc_discussion_participants", "dc_eval_results",
        // 双镜鉴与历史镜鉴均可能保存包含议题内容的会话级副本。
        "dc_lens_run", "dc_expert_draft", "dc_lens_challenge", "dc_plan_diff", "dc_final_plan",
        "dc_hist_lens_state", "dc_hist_cases", "dc_hist_fetch_cache", "dc_hist_verifications",
    ] {
        execute(&format!("DELETE FROM {table} WHERE session_id=?1"))?;
    }
    tx.execute(
        "DELETE FROM dc_preferences WHERE key IN (?1, ?2)",
        rusqlite::params![format!("consent:{session_id}"), format!("consent_source:{session_id}")],
    ).map_err(|e| format!("删除议题授权记录失败：{e}"))?;
    let removed = tx.execute("DELETE FROM dc_sessions WHERE id=?1", [&session_id])
        .map_err(|e| format!("删除议题失败：{e}"))?;
    if removed != 1 { return Err("议题不存在，未执行删除".into()); }
    tx.commit().map_err(|e| format!("提交议题删除失败：{e}"))?;
    engine::forget(&session_id);
    Ok(())
}

#[tauri::command]
pub fn dc_user_message(session_id: String, text: String) -> Result<(), String> {
    dc_user_message_with_target(session_id, text, None, None)
}

#[tauri::command]
pub fn dc_user_message_with_target(session_id: String, text: String,
                                   reply_to_message_id: Option<String>, target_role_id: Option<String>) -> Result<(), String> {
    let conn = store::open()?;
    if text.trim().is_empty() { return Err("留言不能为空".into()); }
    let reply_to = reply_to_message_id.filter(|id| conn.query_row(
        "SELECT COUNT(*) FROM dc_messages WHERE session_id=?1 AND id=?2",
        rusqlite::params![session_id, id], |row| row.get::<_, i64>(0),
    ).unwrap_or(0) == 1);
    let target_role = target_role_id.filter(|id| conn.query_row(
        "SELECT COUNT(*) FROM dc_roles WHERE id=?1 AND enabled=1", [id], |row| row.get::<_, i64>(0),
    ).unwrap_or(0) == 1);
    let active_run: Option<String> = conn.query_row(
        "SELECT id FROM dc_discussion_runs WHERE session_id=?1 AND status='RUNNING' ORDER BY started_at DESC LIMIT 1",
        [&session_id], |row| row.get(0)).ok();
    let seq: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(seq),0)+1 FROM dc_messages WHERE session_id=?1",
            [&session_id],
            |r| r.get(0),
        )
        .unwrap_or(1);
    conn.execute(
        "INSERT INTO dc_messages(id,session_id,seq,role_id,role_name,phase,kind,content,model,meta,created_at)
         VALUES(?1,?2,?3,'user','你','','user_message',?4,NULL,?5,?6)",
        rusqlite::params![store::uid("msg"), session_id, seq, text.trim(),
            json!({"run_id":active_run,"reply_to_message_id":reply_to,
                "target_role_id":target_role,
                "handling_status":if active_run.is_some() { "PENDING_IN_RUN" } else { "RECORDED" }}).to_string(), store::now()],
    )
    .map_err(|e| format!("写入消息失败：{e}"))?;
    Ok(())
}

// ── 证据 ─────────────────────────────────────────────────────────

#[tauri::command]
pub fn dc_add_evidence(payload: Value) -> Result<String, String> {
    let session_id = store::text(payload.get("session_id"));
    let title = store::text(payload.get("title"));
    let content = store::text(payload.get("content"));
    if session_id.is_empty() || title.is_empty() {
        return Err("会话与证据标题不能为空".into());
    }
    if content.trim().is_empty() && store::text(payload.get("url")).is_empty() {
        return Err("请填写证据内容或来源网址".into());
    }
    let conn = store::open()?;
    let id = store::uid("ev");
    let url = store::text(payload.get("url"));
    let status = if url.is_empty() { evidence::USER_ASSERTED } else { evidence::UNVERIFIED };
    let limitations = if url.is_empty() {
        "用户提供的资料，未经独立核验".to_string()
    } else {
        "记录了网址但本模块未联网抓取，内容需人工核对".to_string()
    };
    conn.execute(
        "INSERT INTO dc_evidence(id,session_id,kind,title,content,source,source_date,locality,url,accessed_at,hash,confidence,status,limitations,created_by,created_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,NULL,NULL,'USER',?10,?11,'user',?12)",
        rusqlite::params![
            id, session_id,
            store::text(payload.get("kind")).if_empty("user_material"),
            title, content, store::text(payload.get("source")),
            store::text(payload.get("source_date")),
            store::text(payload.get("locality")),
            url, status, limitations, store::now()
        ],
    )
    .map_err(|e| format!("保存证据失败：{e}"))?;
    Ok(id)
}

/// 用户本人的可追踪核对动作：只有这个命令能把证据标为 SOURCE_CHECKED。
#[tauri::command]
pub fn dc_mark_evidence(evidence_id: String, note: String) -> Result<(), String> {
    let conn = store::open()?;
    let existing = store::one(&conn, "SELECT * FROM dc_evidence WHERE id=?1", &[&evidence_id])
        .ok_or_else(|| "证据不存在".to_string())?;
    let current = existing["status"].as_str().unwrap_or(evidence::UNVERIFIED);
    if current == evidence::CALC_VERIFIED {
        return Err("本地计算验算的证据不可被人工改写".into());
    }
    let limitations = format!(
        "{}｜人工核对于 {}：{}",
        existing["limitations"].as_str().unwrap_or(""),
        chrono::Local::now().format("%Y-%m-%d %H:%M"),
        note.trim()
    );
    conn.execute(
        "UPDATE dc_evidence SET status=?1, limitations=?2, confidence='HUMAN_CHECKED' WHERE id=?3",
        rusqlite::params![evidence::SOURCE_CHECKED, limitations, evidence_id],
    )
    .map_err(|e| format!("更新证据状态失败：{e}"))?;
    Ok(())
}

// ── 外部检索能力与替代流程 ────────────────────────────────────────

/// 外部检索能力总览。未配置检索服务时明确告知，并给出"粘贴网址/摘录"替代路径，
/// 绝不假装搜索成功。
#[tauri::command]
pub fn dc_search_capability() -> Value {
    evidence::search_capability(&evidence::UnconfiguredSearch)
}

/// 用户粘贴网址或原文摘录，作为外部检索不可用时的替代取证路径。
///
/// 登记后状态为 SOURCE_PRESENT（已取得），由用户人工核对后再升级为 SOURCE_CHECKED。
#[tauri::command]
pub fn dc_add_pasted_source(payload: Value) -> Result<String, String> {
    let session_id = store::text(payload.get("session_id"));
    let title = store::text(payload.get("title"));
    let url = store::text(payload.get("url"));
    let excerpt = store::text(payload.get("excerpt"));
    let source_date = store::text(payload.get("source_date"));
    let locality = store::text(payload.get("locality"));
    let applies_to = store::text(payload.get("applies_to"));
    let effective_date = store::text(payload.get("effective_date"));
    if title.trim().is_empty() {
        return Err("请填写来源标题".into());
    }
    if url.trim().is_empty() && excerpt.trim().is_empty() {
        return Err("请至少提供网址或原文摘录".into());
    }
    if session_id.trim().is_empty() {
        return Err("缺少会话 id".into());
    }
    let (content, url, limitations) = evidence::pasted_source(
        &title, &url, &excerpt, &source_date, &locality, &applies_to, &effective_date,
    );
    let conn = store::open()?;
    let id = store::uid("ev");
    conn.execute(
        "INSERT INTO dc_evidence(id,session_id,kind,title,content,source,source_date,locality,url,accessed_at,hash,confidence,status,limitations,created_by,created_at,effective_date,applies_to,provider_name)
         VALUES(?1,?2,'pasted_source',?3,?4,?5,?6,?7,?8,?9,NULL,'USER',?10,?11,'user',?12,?13,?14,?15)",
        rusqlite::params![
            id, session_id, title, content,
            if url.is_empty() { "用户粘贴的原文摘录".to_string() } else { url.clone() },
            if source_date.is_empty() { None } else { Some(source_date) },
            if locality.is_empty() { None } else { Some(locality) },
            if url.is_empty() { None } else { Some(url.clone()) },
            chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
            evidence::SOURCE_PRESENT, limitations, store::now(),
            if effective_date.is_empty() { None } else { Some(effective_date) },
            if applies_to.is_empty() { None } else { Some(applies_to) },
            if url.is_empty() { None } else { Some("用户提供的网址（未抓取）".to_string()) },
        ],
    )
    .map_err(|e| format!("保存粘贴来源失败：{e}"))?;
    Ok(id)
}

/// 从本地表格（Excel/CSV）取行级可定位证据，复用既有只读解析。
#[tauri::command]
pub fn dc_read_sheet(path: String, max_rows: usize) -> Result<Value, String> {
    let file = std::path::PathBuf::from(&path);
    let limit = max_rows.clamp(1, 500);
    let (rows, note) = evidence::read_sheet(&file, limit)?;
    let items: Vec<Value> = rows
        .iter()
        .map(|r| json!({"row": r.row, "text": r.text}))
        .collect();
    Ok(json!({
        "path": path,
        "row_count": rows.len(),
        "note": note,
        "rows": items,
    }))
}

/// 在已登记的表格证据里定位一个数字，返回可回查的行位置。
#[tauri::command]
pub fn dc_locate_in_sheet(evidence_id: String, needle: String) -> Result<Value, String> {
    let conn = store::open()?;
    let row = store::one(&conn, "SELECT * FROM dc_evidence WHERE id=?1", &[&evidence_id])
        .ok_or_else(|| "证据不存在".to_string())?;
    let content = row["content"].as_str().unwrap_or("");
    // 表格证据在 content 里按「第 N 行：xxx」逐行存储，可直接回查。
    let mut hits: Vec<String> = Vec::new();
    for line in content.lines() {
        if line.trim_start().starts_with("第") {
            let text = line.trim_start().trim_start_matches("第");
            let text = text.split_once('：').map(|(_, rest)| rest).unwrap_or(text);
            let compact = text.replace(",", "").replace("，", "");
            let target = needle.trim().replace(",", "").replace("，", "");
            if !target.is_empty() && (compact.contains(&target) || text.contains(needle.trim())) {
                hits.push(line.trim().to_string());
            }
        }
    }
    Ok(json!({
        "evidence_id": evidence_id,
        "needle": needle,
        "found": !hits.is_empty(),
        "hits": hits,
        "note": if hits.is_empty() {
            "未在表格证据中找到该数字，请人工核对（不得据此断定数字错误）".to_string()
        } else {
            "已定位到可回查的行号".to_string()
        },
    }))
}

/// 外发预览：把"将要交给免费模型的内容"如实摊给用户看。
#[tauri::command]
pub fn dc_preview_outbound(session_id: String) -> Result<Value, String> {
    let conn = store::open()?;
    let rows = store::query_json(
        &conn,
        "SELECT id,title,kind,status,source,source_date,locality,effective_date,applies_to,hash,limitations,content
         FROM dc_evidence WHERE session_id=?1 ORDER BY created_at",
        &[&session_id],
    )?;
    // 逐条脱敏，统计真正会外发的字符量。
    let mut items = Vec::new();
    let mut total = 0usize;
    let mut redacted_total = 0usize;
    let mut all_notes: Vec<String> = Vec::new();
    for row in &rows {
        let content = row["content"].as_str().unwrap_or("");
        let (masked, notes) = evidence::redact(content);
        total += content.chars().count();
        redacted_total += masked.chars().count();
        for note in &notes {
            if !all_notes.contains(note) {
                all_notes.push(note.clone());
            }
        }
        items.push(json!({
            "id": row["id"], "title": row["title"], "kind": row["kind"],
            "status": row["status"], "status_label": evidence::status_label(row["status"].as_str().unwrap_or(evidence::UNVERIFIED)),
            "source": row["source"], "source_date": row["source_date"],
            "locality": row["locality"], "effective_date": row["effective_date"],
            "applies_to": row["applies_to"], "hash": row["hash"],
            "limitations": row["limitations"],
            "chars": content.chars().count(),
            "preview": masked.chars().take(400).collect::<String>(),
            "redactions": notes,
        }));
    }
    let history = store::query_json(
        &conn,
        "SELECT stage,provider,model,excerpt_count,redacted_chars,total_chars,redaction_note,created_at
         FROM dc_outbound_previews WHERE session_id=?1 ORDER BY created_at DESC LIMIT 20",
        &[&session_id],
    )?;
    Ok(json!({
        "session_id": session_id,
        "provider": "openrouter（免费队列）",
        "evidence_count": rows.len(),
        "total_chars": total,
        "redacted_chars": redacted_total,
        "redaction_notes": all_notes,
        "items": items,
        "history": history,
        "consent_hint": "确认后本场证据文本会发送到 OpenRouter 免费模型；本地数据库不保存 API Key。",
    }))
}

/// 质量闸门结果查询（供前端展示"为什么被拦"）。
#[tauri::command]
pub fn dc_quality_gates(session_id: String) -> Result<Vec<Value>, String> {
    let conn = store::open()?;
    store::query_json(
        &conn,
        "SELECT id,report_id,result,detail,created_at FROM dc_quality_gates WHERE session_id=?1 ORDER BY created_at DESC",
        &[&session_id],
    )
}

/// 真实进度详情（V6.1 P0-3）。
///
/// 口令要求进度指示必须真实：当前角色与模型、已完成阶段数、失败重试次数。
/// 这里**不从内存计数**取数——内存计数在崩溃/恢复后会与实际调用脱节。
/// 直接查 `dc_api_calls`（每次真实调用都留痕），因此显示的进度永远等于
/// 实际发生的事：当前在用的角色与模型来自最后一条记录，失败重试次数来自
/// 非 OK 状态的调用计数。
#[tauri::command]
pub fn dc_progress_detail(session_id: String) -> Result<Value, String> {
    let conn = store::open()?;
    // 阶段顺序：用于计算"已完成阶段数"。
    let stage_order = [
        "TRIAGE",
        "INDEPENDENT_PROPOSALS",
        "AUDIT",
        "TARGETED_CHALLENGE",
        "REVISE",
        "SYNTHESIZE",
        "REPORT_REVIEW",
    ];
    let rows = store::query_json(
        &conn,
        "SELECT phase,role_id,actual_model,requested_model,status,latency_ms,created_at
         FROM dc_api_calls WHERE session_id=?1 ORDER BY created_at ASC, rowid ASC",
        &[&session_id],
    )?;
    if rows.is_empty() {
        return Ok(json!({
            "current_role": "",
            "current_model": "",
            "current_phase": "",
            "done_stages": 0,
            "total_stages": stage_order.len(),
            "total_calls": 0,
            "failed_calls": 0,
            "retry_calls": 0,
            "last_status": "",
            "stages": [],
        }));
    }
    let last = rows.last().cloned().unwrap_or(Value::Null);
    // 阶段进度：每个阶段实际发生的调用数与失败数。
    let mut stages: Vec<Value> = Vec::new();
    for name in stage_order.iter() {
        let calls: Vec<&Value> = rows.iter().filter(|r| r["phase"].as_str() == Some(*name)).collect();
        if calls.is_empty() {
            continue;
        }
        let failed = calls
            .iter()
            .filter(|r| {
                let status = r["status"].as_str().unwrap_or("");
                status != "OK" && status != "OK_PINNED"
            })
            .count();
        // 阶段是否"完成"= 该阶段最后一次调用成功。
        // 不能用"该阶段有无失败记录"来判定：先失败、后重试成功的阶段同样算完成，
        // 否则重试机制一旦生效，进度就会永远少算阶段，反而失真。
        let last_status = calls.last().map(|r| r["status"].as_str().unwrap_or("")).unwrap_or("");
        let done = last_status == "OK" || last_status == "OK_PINNED";
        stages.push(json!({
            "phase": name,
            "calls": calls.len(),
            "failed": failed,
            "done": done,
        }));
    }
    // "已完成阶段"= 已经发生过调用且没有失败记录的阶段数。
    let done_stages = stages.iter().filter(|s| s["done"].as_bool().unwrap_or(false)).count();
    let failed_calls = rows
        .iter()
        .filter(|r| {
            let status = r["status"].as_str().unwrap_or("");
            status != "OK" && status != "OK_PINNED"
        })
        .count();
    // 失败重试次数：某次失败之后，同一阶段同一角色还有过调用 → 说明发生了重试。
    let mut retry_calls = 0usize;
    for (index, row) in rows.iter().enumerate() {
        let status = row["status"].as_str().unwrap_or("");
        if status == "OK" || status == "OK_PINNED" {
            continue;
        }
        if rows[index + 1..].iter().any(|later| {
            later["phase"] == row["phase"] && later["role_id"] == row["role_id"]
        }) {
            retry_calls += 1;
        }
    }
    Ok(json!({
        "current_role": last["role_id"].as_str().unwrap_or(""),
        "current_model": last["actual_model"].as_str().filter(|m| !m.is_empty())
            .or_else(|| last["requested_model"].as_str())
            .unwrap_or(""),
        "current_phase": last["phase"].as_str().unwrap_or(""),
        "done_stages": done_stages,
        "total_stages": stage_order.len(),
        "total_calls": rows.len(),
        "failed_calls": failed_calls,
        "retry_calls": retry_calls,
        "last_status": last["status"].as_str().unwrap_or(""),
        "stages": stages,
    }))
}

/// 免费端点实测与角色分配（V6.1 P0-2）。
///
/// 返回每个候选端点的真实可用性与实测结论，让"哪些模型真的能用"可见。
#[tauri::command]
pub async fn dc_probe_models(refresh: bool) -> Result<Value, String> {
    let config = crate::deepseek_client::load_ai_config();
    if config.provider != "openrouter" {
        return Err("决策委员会只使用 OpenRouter 免费端点".into());
    }
    if refresh {
        models::clear_cache();
    }
    let assignment = models::prepare(&config, 2).await?;
    Ok(json!({
        "verified": assignment.verified,
        "assigned": assignment.assigned,
        "from_cache": assignment.from_cache,
        "probes": assignment.probes.iter().map(|p| json!({
            "model": p.model, "ok": p.ok, "detail": p.detail, "latency_ms": p.latency_ms
        })).collect::<Vec<_>>(),
        "note": "只有实测返回 200 且正文非空的端点才会进入委员会队列；成功端点按本次延迟优先，两个独立角色会优先使用不同模型。",
    }))
}

#[tauri::command]
pub fn dc_model_scan_status() -> Value { model_selection::status() }
#[tauri::command]
pub fn dc_cancel_model_scan() { model_selection::cancel(); }
#[tauri::command]
pub async fn dc_scan_free_models(app: tauri::AppHandle) -> Result<Value,String> { model_selection::scan(app).await }
#[tauri::command]
pub fn dc_apply_model_plan(scan_id:String,strategy:String)->Result<Value,String>{model_selection::apply(scan_id,strategy)}

/// 确定性计算：唯一能把证据标为 CALC_VERIFIED 的路径。
#[tauri::command]
pub fn dc_calc(session_id: String, expression: String, label: String) -> Result<Value, String> {
    let result = evidence::calculate(&expression)?;
    let conn = store::open()?;
    let id = store::uid("ev");
    let title = if label.trim().is_empty() {
        format!("本地计算：{expression}")
    } else {
        label
    };
    conn.execute(
        "INSERT INTO dc_evidence(id,session_id,kind,title,content,source,source_date,locality,url,accessed_at,hash,confidence,status,limitations,created_by,created_at)
         VALUES(?1,?2,'calculation',?3,?4,'Rust 本地受控运算',?5,NULL,NULL,NULL,NULL,'TOOL',?6,?7,'tool',?8)",
        rusqlite::params![
            id, session_id, title,
            format!("{expression} = {}（原始值 {}）", result["formatted"].as_str().unwrap_or(""), result["raw"]),
            chrono::Local::now().format("%Y-%m-%d").to_string(),
            evidence::CALC_VERIFIED,
            "由本机确定性计算器验算，不含外部数据",
            store::now()
        ],
    )
    .map_err(|e| format!("保存计算结果失败：{e}"))?;
    Ok(json!({"evidence_id": id, "result": result}))
}

// ── 复议与审批 ───────────────────────────────────────────────────

/// 定向复议的**请求入队**部分（不含引擎调度），单独抽出以便自动化测试覆盖。
///
/// 与 `dc_request_recheck` 的区别：这里不碰 `AppHandle`、不启动引擎，
/// 只负责校验并把用户复议要求落库为 `recheck_request` 消息。
/// 返回值是落库的 message id，便于测试断言"同一次复议只入队一条"。
pub fn stage_recheck_request(session_id: &str, focus: &str) -> Result<String, String> {
    if focus.trim().chars().count() < 2 {
        return Err("请把复议要求写具体一些".into());
    }
    let conn = store::open()?;
    let (status, _) = store::session_status(&conn, session_id)?;
    if status == "RUNNING" {
        return Err("本轮仍在运行，请等待或先暂停".into());
    }
    if engine::runtime(session_id).running.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("当前议题已有讨论在进行，请等这一轮结束后再复议".into());
    }
    let msg_id = store::uid("msg");
    conn.execute(
        "INSERT INTO dc_messages(id,session_id,seq,role_id,role_name,phase,kind,content,model,meta,created_at)
         VALUES(?1,?2,(SELECT COALESCE(MAX(seq),0)+1 FROM dc_messages WHERE session_id=?2),'user','你','','recheck_request',?3,NULL,'{}',?4)",
        rusqlite::params![msg_id, session_id, focus, store::now()],
    )
    .map_err(|e| format!("保存复议要求失败：{e}"))?;
    Ok(msg_id)
}

#[tauri::command]
pub fn dc_request_recheck(app: tauri::AppHandle, session_id: String, focus: String, role_id: String) -> Result<(), String> {
    stage_recheck_request(&session_id, &focus)?;
    engine::spawn(app, session_id, Some((focus, role_id)));
    Ok(())
}

const APPROVAL_ACTIONS: &[&str] = &[
    "APPROVED",
    "APPROVED_WITH_EDITS",
    "NEEDS_EVIDENCE",
    "PILOT_FIRST",
    "DEFERRED",
    "REJECTED",
];

#[tauri::command]
pub fn dc_submit_approval(payload: Value) -> Result<(), String> {
    let session_id = store::text(payload.get("session_id"));
    let action = store::text(payload.get("action")).to_uppercase();
    let comment = store::text(payload.get("comment"));
    let edited = store::text(payload.get("edited_report"));
    if !APPROVAL_ACTIONS.contains(&action.as_str()) {
        return Err(format!("不支持的审批动作：{action}"));
    }
    if action == "REJECTED" && comment.trim().is_empty() {
        return Err("驳回必须写明原因".into());
    }
    let conn = store::open()?;
    let active_run: i64 = conn.query_row(
        "SELECT COUNT(*) FROM dc_discussion_runs WHERE session_id=?1 AND status='RUNNING'",
        [&session_id], |row| row.get(0)).unwrap_or(0);
    if active_run > 0 { return Err("新一轮讨论进行中，请等新版报告完成后再记录你的决定".into()); }
    let report = store::one(
        &conn,
        "SELECT * FROM dc_reports WHERE session_id=?1 ORDER BY version DESC LIMIT 1",
        &[&session_id],
    )
    .ok_or_else(|| "还没有可审批的报告".to_string())?;
    let report_id = report["id"].as_str().unwrap_or("").to_string();

    if action == "APPROVED_WITH_EDITS" && edited.trim().is_empty() {
        return Err("修改后批准必须提交修改后的报告正文".into());
    }

    conn.execute(
        "INSERT INTO dc_approvals(id,session_id,report_id,action,comment,edited_report,created_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7)",
        rusqlite::params![
            store::uid("apv"), session_id, report_id, action,
            if comment.trim().is_empty() { None } else { Some(comment.clone()) },
            if edited.trim().is_empty() { None } else { Some(edited.clone()) },
            store::now()
        ],
    )
    .map_err(|e| format!("保存审批失败：{e}"))?;

    if action == "APPROVED_WITH_EDITS" {
        // 旧版本不覆盖，新增一版并标注来源，保留完整审批痕迹（§8.E）。
        let version: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(version),0)+1 FROM dc_reports WHERE session_id=?1",
                [&session_id],
                |r| r.get(0),
            )
            .unwrap_or(2);
        let mut content = report["content"].clone();
        if let Some(object) = content.as_object_mut() {
            object.insert("human_edited_markdown".into(), json!(edited));
            object.insert("status".into(), json!("APPROVED_WITH_EDITS"));
        }
        conn.execute(
            "INSERT INTO dc_reports(id,session_id,version,content,review_id,status,markdown,created_at)
             VALUES(?1,?2,?3,?4,?5,'APPROVED_WITH_EDITS',?6,?7)",
            rusqlite::params![
                store::uid("rpt"), session_id, version, content.to_string(),
                report["review_id"].as_str(), edited, store::now()
            ],
        )
        .ok();
    } else {
        conn.execute(
            "UPDATE dc_reports SET status=?1 WHERE id=?2",
            rusqlite::params![action, report_id],
        )
        .ok();
    }

    conn.execute(
        "UPDATE dc_sessions SET status=?1, updated_at=?2 WHERE id=?3",
        rusqlite::params![action, store::now(), session_id],
    )
    .map_err(|e| format!("更新会话状态失败：{e}"))?;
    Ok(())
}

#[tauri::command]
pub fn dc_export_markdown(session_id: String) -> Result<String, String> {
    let conn = store::open()?;
    let report = store::one(
        &conn,
        "SELECT * FROM dc_reports WHERE session_id=?1 ORDER BY version DESC LIMIT 1",
        &[&session_id],
    );
    if let Some(report) = report {
        if let Some(markdown) = report["markdown"].as_str() {
            if !markdown.trim().is_empty() {
                return Ok(markdown.to_string());
            }
        }
        // 有内容无 markdown 时按结构重新渲染，绝不返回空。
        return Ok(render::markdown(&report["content"]));
    }
    // 还没有报告：导出讨论全文，方便用户留档。
    let session = store::one(&conn, "SELECT * FROM dc_sessions WHERE id=?1", &[&session_id])
        .ok_or_else(|| "会话不存在".to_string())?;
    let messages = store::query_json(
        &conn,
        "SELECT role_name,phase,kind,content,model FROM dc_messages WHERE session_id=?1 ORDER BY seq",
        &[&session_id],
    )?;
    let mut out = format!(
        "# {}\n\n> 本场尚未形成报告，以下为讨论原文。\n\n**原始问题**：{}\n\n",
        session["title"].as_str().unwrap_or("决策讨论"),
        session["issue_text"].as_str().unwrap_or("")
    );
    for message in messages {
        out.push_str(&format!(
            "## {} · {} · {}\n\n{}\n\n",
            message["role_name"].as_str().unwrap_or("系统"),
            message["phase"].as_str().unwrap_or(""),
            message["kind"].as_str().unwrap_or(""),
            message["content"].as_str().unwrap_or("")
        ));
    }
    Ok(out)
}

#[tauri::command]
pub fn dc_update_contract(session_id: String, payload: Value) -> Result<(), String> {
    let conn = store::open()?;
    let latest = store::one(
        &conn,
        "SELECT * FROM dc_contracts WHERE session_id=?1 ORDER BY version DESC LIMIT 1",
        &[&session_id],
    )
    .ok_or_else(|| "契约不存在".to_string())?;
    let version: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(version),0)+1 FROM dc_contracts WHERE session_id=?1",
            [&session_id],
            |r| r.get(0),
        )
        .unwrap_or(2);
    conn.execute(
        "INSERT INTO dc_contracts(id,session_id,version,immutable_original,goal,scope,known_facts,success_criteria,resources,hard_constraints,missing_info,edited_by,created_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,'user',?12)",
        rusqlite::params![
            store::uid("ct"), session_id, version,
            latest["immutable_original"].as_str().unwrap_or(""),
            store::text(payload.get("goal")),
            store::text(payload.get("scope")),
            store::text(payload.get("known_facts")),
            store::text(payload.get("success_criteria")),
            store::text(payload.get("resources")),
            store::text(payload.get("hard_constraints")),
            store::text(payload.get("missing_info")),
            store::now()
        ],
    )
    .map_err(|e| format!("更新契约失败：{e}"))?;
    Ok(())
}

// ── 评测 ─────────────────────────────────────────────────────────

#[tauri::command]
pub fn dc_eval_cases() -> Value {
    cases::all()
}

#[tauri::command]
pub fn dc_eval_run(app: tauri::AppHandle, case_id: String, mode: String) -> Result<(), String> {
    if cases::find(&case_id).is_none() {
        return Err("案例不存在".into());
    }
    if !matches!(mode.as_str(), "single" | "chat" | "council") {
        return Err("对照模式必须是 single / chat / council".into());
    }
    engine::spawn_eval(app, case_id, mode);
    Ok(())
}

#[tauri::command]
pub fn dc_eval_results() -> Result<Vec<Value>, String> {
    let conn = store::open()?;
    store::query_json(
        &conn,
        "SELECT * FROM dc_eval_results ORDER BY created_at DESC LIMIT 200",
        &[],
    )
}

// ── 「历史抉择镜鉴」V6.2 ─────────────────────────────────────────
//
// 入口只在委员会内部（口径 §2），不新增顶层窗口。
// 三态模式：auto（默认）/ on / off；用户手动优先于自动判定。
// 历史类比**不是**现代证据，本模块产出的任何内容都不写 dc_evidence。

/// 读取某会话的历史镜鉴状态（模式 + 最近一次自动判定）。
#[tauri::command]
pub fn dc_history_state(session_id: String) -> Result<Value, String> {
    history_lens::lens_state(&session_id)
}

/// 设置历史镜鉴模式：auto / on / off。允许会话中途切换。
#[tauri::command]
pub fn dc_history_set_mode(session_id: String, mode: String) -> Result<Value, String> {
    history_lens::set_lens_mode(&session_id, &mode)
}

/// 对某个议题执行历史镜鉴分析（两阶段：模型候选 → 真实网页核原文）。
#[tauri::command]
pub async fn dc_history_run(session_id: String, issue: String) -> Result<Value, String> {
    if issue.trim().is_empty() {
        return Err("议题为空，无法进行历史镜鉴分析".into());
    }
    history_lens::runtime::run(&session_id, &issue).await
}

/// 列出某会话已保存的历史案例卡。
#[tauri::command]
pub fn dc_history_cases(session_id: String) -> Result<Value, String> {
    history_lens::list_cases(&session_id)
}

/// 对某张卡片重新做一次原文核验。
#[tauri::command]
pub async fn dc_history_reverify(session_id: String, case_id: String) -> Result<Value, String> {
    history_lens::runtime::reverify(&session_id, &case_id).await
}

/// 历史镜鉴的检索缓存统计与清除（口径 §6「可清除能力」）。
#[tauri::command]
pub fn dc_history_cache(action: String, session_id: Option<String>) -> Result<Value, String> {
    match action.as_str() {
        "stats" => history_lens::runtime::cache_stats(),
        "clear" => history_lens::clear_cache(session_id.as_deref()),
        _ => Err("缓存操作只能是 stats 或 clear".into()),
    }
}

/// 委员会审查历史案例（口径 §5）。
///
/// 证据核验官独立检查引用 → 监察官/质疑官定向质疑 → 合成议长结论。
/// **只写历史案例卡的 `review_note`，绝不修改现代证据的核验状态。**
#[tauri::command]
pub async fn dc_history_review(session_id: String, issue: String) -> Result<Value, String> {
    if issue.trim().is_empty() {
        return Err("议题为空，无法审查历史案例".into());
    }
    history_lens::runtime::review_cases(&session_id, &issue).await
}
