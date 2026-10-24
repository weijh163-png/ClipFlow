//! AI 决策委员会 V6.0 —— 独立模块，只做加法。
//!
//! 边界（刻意不动的东西）：
//! - 不碰灵犀对账、发票对账、账票税联合核对、规则学习、便签、待办、
//!   剪贴板、截图、批量打印的任何算法与交互；
//! - 不复用 `efficiency.db`，全部数据写在 `decision_council.db`；
//! - AI 只通过现有 `ai_provider` 免费队列调用，绝不自动使用收费模型。

pub mod cases;
pub mod engine;
pub mod evidence;
pub mod prompt;
pub mod render;
pub mod roles;
pub mod store;

use serde_json::{json, Value};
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
        return Ok(());
    }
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
    let add = |kind: &str, title: &str, content: &str, source: &str, limitations: &str| {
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
            match evidence::read_attachment(&file, 12000) {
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

    // 外发同意单独记录，未同意时不允许启动（§4.7）。
    let consent = payload.get("consent").and_then(|v| v.as_bool()).unwrap_or(false);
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
        "approvals": approvals,
        "api_calls": calls,
        "role_snapshot": snapshot,
        "consent": has_consent(&conn, &session_id),
        "stages": engine::stage_order(),
    }))
}

#[tauri::command]
pub fn dc_start(app: tauri::AppHandle, session_id: String) -> Result<(), String> {
    let conn = store::open()?;
    let (status, _stage) = store::session_status(&conn, &session_id)?;
    if matches!(status.as_str(), "RUNNING" | "PAUSED") {
        return Err("本轮已经在运行中".into());
    }
    if !has_consent(&conn, &session_id) {
        return Err("尚未确认外发内容。请先预览将要发送给免费模型的文本并确认。".into());
    }
    let config = crate::deepseek_client::load_ai_config();
    if config.provider != "openrouter" {
        return Err("决策委员会只使用 OpenRouter 免费模型，当前服务商不是 OpenRouter。".into());
    }
    let _ = conn.execute(
        "UPDATE dc_sessions SET paused=0, cancelled=0, failure=NULL, status='RUNNING' WHERE id=?1",
        [&session_id],
    );
    engine::spawn(app, session_id, None);
    Ok(())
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
    let conn = store::open()?;
    for table in ["dc_messages", "dc_plans", "dc_claims", "dc_evidence", "dc_disputes", "dc_reviews", "dc_reports", "dc_approvals", "dc_api_calls", "dc_contracts", "dc_role_snapshots"] {
        let _ = conn.execute(&format!("DELETE FROM {table} WHERE session_id=?1"), [&session_id]);
    }
    conn.execute("DELETE FROM dc_sessions WHERE id=?1", [&session_id])
        .map_err(|e| format!("删除会话失败：{e}"))?;
    Ok(())
}

#[tauri::command]
pub fn dc_user_message(session_id: String, text: String) -> Result<(), String> {
    let conn = store::open()?;
    let seq: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(seq),0)+1 FROM dc_messages WHERE session_id=?1",
            [&session_id],
            |r| r.get(0),
        )
        .unwrap_or(1);
    conn.execute(
        "INSERT INTO dc_messages(id,session_id,seq,role_id,role_name,phase,kind,content,model,meta,created_at)
         VALUES(?1,?2,?3,'user','你','','user_message',?4,NULL,'{}',?5)",
        rusqlite::params![store::uid("msg"), session_id, seq, text, store::now()],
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

#[tauri::command]
pub fn dc_request_recheck(app: tauri::AppHandle, session_id: String, focus: String, role_id: String) -> Result<(), String> {
    if focus.trim().chars().count() < 2 {
        return Err("请把复议要求写具体一些".into());
    }
    let conn = store::open()?;
    let (status, _) = store::session_status(&conn, &session_id)?;
    if status == "RUNNING" {
        return Err("本轮仍在运行，请等待或先暂停".into());
    }
    conn.execute(
        "INSERT INTO dc_messages(id,session_id,seq,role_id,role_name,phase,kind,content,model,meta,created_at)
         VALUES(?1,?2,(SELECT COALESCE(MAX(seq),0)+1 FROM dc_messages WHERE session_id=?2),'user','你','','recheck_request',?3,NULL,'{}',?4)",
        rusqlite::params![store::uid("msg"), session_id, focus, store::now()],
    )
    .ok();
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
