//! 决策委员会独立存储层。
//!
//! 设计约束（V6.0 §6.2）：
//! - 只使用独立的 `decision_council.db`，绝不写入业务库 `efficiency.db`，
//!   避免与会话内容混入账务数据。
//! - 迁移必须幂等：`schema_version` 记录在 `dc_meta`，每一步都可用
//!   `CREATE TABLE IF NOT EXISTS` / `ADD COLUMN` 安全重入。
//! - 任何表都不做破坏性 DDL，用户数据只增不改结构。

use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};
use std::path::PathBuf;

/// V4（2026-10-26）：双镜鉴、开源 Skill 注册表、无阻断输出留痕、决策模式。
pub const SCHEMA_VERSION: i64 = 5;

pub fn db_path() -> PathBuf {
    crate::ai_db::app_data_dir().join("decision_council.db")
}

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

pub fn uid(prefix: &str) -> String {
    format!("{}_{}", prefix, &uuid::Uuid::new_v4().simple().to_string()[..12])
}

pub fn open() -> Result<Connection, String> {
    let path = db_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建决策数据目录失败：{e}"))?;
    }
    let conn = Connection::open(&path).map_err(|e| format!("打开决策数据库失败：{e}"))?;
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| format!("设置数据库等待时间失败：{e}"))?;
    conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=OFF;")
        .map_err(|e| format!("初始化数据库参数失败：{e}"))?;
    migrate(&conn)?;
    Ok(conn)
}

/// 事务化、幂等的迁移。外键关掉是刻意的：历史记录删除会话后仍需保留审计线索，
/// 关联完整性由应用层显式维护，不依赖级联删除造成静默数据丢失。
///
/// 对外公开是为了让集成测试能在内存库上复现真实库的表结构。
pub fn migrate(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
CREATE TABLE IF NOT EXISTS dc_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE IF NOT EXISTS dc_sessions (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  status TEXT NOT NULL,
  stage TEXT NOT NULL,
  issue_text TEXT NOT NULL,
  entry_mode TEXT NOT NULL DEFAULT 'COUNCIL',
  triage TEXT,
  progress TEXT,
  failure TEXT,
  paused INTEGER NOT NULL DEFAULT 0,
  cancelled INTEGER NOT NULL DEFAULT 0,
  internal INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS dc_contracts (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  version INTEGER NOT NULL,
  immutable_original TEXT NOT NULL,
  goal TEXT,
  scope TEXT,
  known_facts TEXT,
  success_criteria TEXT,
  resources TEXT,
  hard_constraints TEXT,
  missing_info TEXT,
  edited_by TEXT NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_contract_session ON dc_contracts(session_id, version);

CREATE TABLE IF NOT EXISTS dc_roles (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  name TEXT NOT NULL,
  duty TEXT NOT NULL,
  capability TEXT,
  phases TEXT,
  enabled INTEGER NOT NULL DEFAULT 1,
  system_prompt TEXT NOT NULL,
  prompt_version TEXT NOT NULL,
  dispatch_mode TEXT NOT NULL DEFAULT 'AUTO',
  model_override TEXT,
  schema_version TEXT NOT NULL,
  builtin INTEGER NOT NULL DEFAULT 1,
  created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS dc_role_snapshots (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  snapshot TEXT NOT NULL,
  created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS dc_messages (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  seq INTEGER NOT NULL,
  role_id TEXT,
  role_name TEXT,
  phase TEXT NOT NULL,
  kind TEXT NOT NULL,
  content TEXT NOT NULL,
  model TEXT,
  meta TEXT,
  created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_msg_session ON dc_messages(session_id, seq);

CREATE TABLE IF NOT EXISTS dc_plans (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  plan_key TEXT NOT NULL,
  version INTEGER NOT NULL,
  angle TEXT,
  title TEXT,
  summary TEXT,
  body TEXT NOT NULL,
  change_reason TEXT,
  parent_id TEXT,
  role_id TEXT,
  model TEXT,
  created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_plan_session ON dc_plans(session_id, plan_key, version);

CREATE TABLE IF NOT EXISTS dc_claims (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  plan_id TEXT,
  plan_key TEXT,
  text TEXT NOT NULL,
  claim_type TEXT NOT NULL,
  importance TEXT,
  created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS dc_evidence (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  title TEXT NOT NULL,
  content TEXT,
  source TEXT,
  source_date TEXT,
  locality TEXT,
  url TEXT,
  accessed_at TEXT,
  hash TEXT,
  confidence TEXT,
  status TEXT NOT NULL,
  limitations TEXT,
  created_by TEXT NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_ev_session ON dc_evidence(session_id);

CREATE TABLE IF NOT EXISTS dc_claim_evidence (
  claim_id TEXT NOT NULL,
  evidence_id TEXT NOT NULL,
  PRIMARY KEY (claim_id, evidence_id)
);

-- V6.1：claim→evidence 映射的完整取证字段（原文摘录、定位、来源时间、
-- 获取时间、支持/反对关系、核验方式）。旧的两列关联保留不动，只加列。
CREATE TABLE IF NOT EXISTS dc_claim_evidence_detail (
  claim_id TEXT NOT NULL,
  evidence_id TEXT NOT NULL,
  excerpt TEXT NOT NULL DEFAULT '',
  locator TEXT NOT NULL DEFAULT '',
  source_date TEXT NOT NULL DEFAULT '',
  accessed_at TEXT NOT NULL DEFAULT '',
  relation TEXT NOT NULL DEFAULT 'SUPPORTS',
  verification TEXT NOT NULL DEFAULT 'UNVERIFIED',
  created_at INTEGER NOT NULL,
  PRIMARY KEY (claim_id, evidence_id)
);

-- V6.1：外发预览与确认留痕。每次真正把内容交给免费模型前必须落一条，
-- 记录实际摘录条数、脱敏后字符数、提供商与模型，供事后核对。
CREATE TABLE IF NOT EXISTS dc_outbound_previews (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  provider TEXT NOT NULL,
  model TEXT NOT NULL,
  stage TEXT NOT NULL,
  excerpt_count INTEGER NOT NULL,
  redacted_chars INTEGER NOT NULL,
  total_chars INTEGER NOT NULL,
  redaction_note TEXT NOT NULL,
  confirmed INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_outbound_session ON dc_outbound_previews(session_id);

-- V6.1：决策质量闸门结果（可逐条复核）。hard blocker 会让报告落到 DRAFT_FLAGGED。
CREATE TABLE IF NOT EXISTS dc_quality_gates (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  report_id TEXT NOT NULL,
  result TEXT NOT NULL,
  detail TEXT NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_gate_session ON dc_quality_gates(session_id);

CREATE TABLE IF NOT EXISTS dc_disputes (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  topic TEXT NOT NULL,
  plan_key TEXT,
  claim_id TEXT,
  offense TEXT,
  defense TEXT,
  status TEXT NOT NULL,
  resolution TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS dc_reviews (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  reviewer_id TEXT NOT NULL,
  reviewer_name TEXT,
  target_type TEXT NOT NULL,
  target_id TEXT,
  verdict TEXT NOT NULL,
  severity TEXT,
  content TEXT NOT NULL,
  created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS dc_reports (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  version INTEGER NOT NULL,
  content TEXT NOT NULL,
  review_id TEXT,
  status TEXT NOT NULL,
  markdown TEXT,
  created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_report_session ON dc_reports(session_id, version);

-- V7.2: one topic can have several bounded discussion runs. Existing reports and
-- messages remain valid without a run id (the initial meeting is legacy run 1).
CREATE TABLE IF NOT EXISTS dc_discussion_runs (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  status TEXT NOT NULL,
  rounds INTEGER NOT NULL,
  input_context TEXT NOT NULL,
  source_report_id TEXT NOT NULL,
  source_version INTEGER NOT NULL,
  output_report_id TEXT,
  output_version INTEGER,
  error TEXT,
  started_at INTEGER NOT NULL,
  finished_at INTEGER
);
CREATE INDEX IF NOT EXISTS ix_discussion_session ON dc_discussion_runs(session_id, started_at);
CREATE UNIQUE INDEX IF NOT EXISTS ix_discussion_one_active ON dc_discussion_runs(session_id) WHERE status='RUNNING';
CREATE TABLE IF NOT EXISTS dc_discussion_participants (
  session_id TEXT NOT NULL,
  role_id TEXT NOT NULL,
  active INTEGER NOT NULL DEFAULT 1,
  joined_at INTEGER NOT NULL,
  left_at INTEGER,
  PRIMARY KEY(session_id,role_id)
);
CREATE TABLE IF NOT EXISTS dc_discussion_run_participants (
  run_id TEXT NOT NULL,
  role_id TEXT NOT NULL,
  status TEXT NOT NULL,
  last_error TEXT,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY(run_id,role_id)
);

CREATE TABLE IF NOT EXISTS dc_approvals (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  report_id TEXT NOT NULL,
  action TEXT NOT NULL,
  comment TEXT,
  edited_report TEXT,
  created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS dc_api_calls (
  id TEXT PRIMARY KEY,
  session_id TEXT,
  phase TEXT,
  role_id TEXT,
  requested_model TEXT,
  actual_model TEXT,
  latency_ms INTEGER,
  usage TEXT,
  status TEXT NOT NULL,
  error TEXT,
  created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_call_session ON dc_api_calls(session_id);

CREATE TABLE IF NOT EXISTS dc_preferences (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE IF NOT EXISTS dc_eval_results (
  id TEXT PRIMARY KEY,
  case_id TEXT NOT NULL,
  mode TEXT NOT NULL,
  session_id TEXT,
  score REAL,
  detail TEXT,
  latency_ms INTEGER,
  model TEXT,
  created_at INTEGER NOT NULL
);
"#,
    )
    .map_err(|e| format!("创建决策数据表失败：{e}"))?;

    // V6.1 迁移：dc_sessions.checkpoint（最近一个完整完成的阶段）与
    // dc_sessions.angles（分诊出的分析角度，供检查点恢复时重建提案配对）。
    // 幂等：列已存在则跳过；老库升级不丢任何既有数据。
    let has_checkpoint: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('dc_sessions') WHERE name='checkpoint'",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if has_checkpoint == 0 {
        conn.execute("ALTER TABLE dc_sessions ADD COLUMN checkpoint TEXT", [])
            .map_err(|e| format!("新增检查点列失败：{e}"))?;
    }
    let has_angles: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('dc_sessions') WHERE name='angles'",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if has_angles == 0 {
        conn.execute("ALTER TABLE dc_sessions ADD COLUMN angles TEXT", [])
            .map_err(|e| format!("新增分析角度列失败：{e}"))?;
    }

    // V6.1：证据补两个政策/税法/价格必需字段——适用对象与生效日期。
    // 「2024 年增值税加计抵减」这类结论没有生效日期与适用范围就是不可用的。
    for (column, ddl) in [
        ("effective_date", "ALTER TABLE dc_evidence ADD COLUMN effective_date TEXT"),
        ("applies_to", "ALTER TABLE dc_evidence ADD COLUMN applies_to TEXT"),
        ("provider_name", "ALTER TABLE dc_evidence ADD COLUMN provider_name TEXT"),
    ] {
        let exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('dc_evidence') WHERE name=?1",
                [column],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if exists == 0 {
            conn.execute(ddl, []).map_err(|e| format!("新增证据列 {column} 失败：{e}"))?;
        }
    }

    // V6.1 P0-2/P0-3：本场会议的**实测可用端点名单**。
    // 存在会话里而不是只放在内存里，是为了让检查点恢复后的阶段
    // 仍然使用同一批实测通过的端点（否则恢复后会退回公共目录，
    // 重新撞上 403/429 端点）。
    let has_roster: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('dc_sessions') WHERE name='model_roster'",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if has_roster == 0 {
        conn.execute("ALTER TABLE dc_sessions ADD COLUMN model_roster TEXT", [])
            .map_err(|e| format!("新增模型名单列失败：{e}"))?;
    }

    // V7.4：角色的启用状态与调用方式分离。AUTO 表示可由本地规则选择，
    // MANUAL 只在用户临时邀请时参加；旧库平滑默认为 AUTO。
    let has_dispatch_mode: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('dc_roles') WHERE name='dispatch_mode'",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if has_dispatch_mode == 0 {
        conn.execute(
            "ALTER TABLE dc_roles ADD COLUMN dispatch_mode TEXT NOT NULL DEFAULT 'AUTO'",
            [],
        )
        .map_err(|e| format!("新增角色调用方式列失败：{e}"))?;
    }

    let current: Option<String> = conn
        .query_row("SELECT value FROM dc_meta WHERE key='schema_version'", [], |r| r.get(0))
        .optional()
        .map_err(|e| format!("读取架构版本失败：{e}"))?;
    if current.as_deref() != Some(&SCHEMA_VERSION.to_string()) {
        conn.execute(
            "INSERT INTO dc_meta(key,value) VALUES('schema_version',?1)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [SCHEMA_VERSION.to_string()],
        )
        .map_err(|e| format!("写入架构版本失败：{e}"))?;
    }

    // 历史抉择镜鉴的 `dc_hist_*` 表由技能模块自建（独立版本号，便于单独回滚）。
    // 这里顺带迁移一次，保证任何走主库迁移的连接都能直接读到历史案例卡；
    // `history_lens::store::open()` 也会迁移，双保险且完全幂等。
    super::history_lens::store::migrate(conn)?;

    // V4：双镜鉴与开源 Skill 适配层。
    // 同样完全幂等，且与历史镜鉴的独立版本号互不影响。
    super::dual_lens::migrate(conn)?;

    Ok(())
}

// ── 通用查询助手：把结果集读成 JSON，避免每张表写一套映射 ──────────────

pub fn query_json(
    conn: &Connection,
    sql: &str,
    params: &[&dyn rusqlite::ToSql],
) -> Result<Vec<Value>, String> {
    let mut stmt = conn.prepare(sql).map_err(|e| format!("SQL 准备失败：{e}"))?;
    let names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let mut rows = stmt.query(params).map_err(|e| format!("SQL 执行失败：{e}"))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next().map_err(|e| format!("SQL 读取失败：{e}"))? {
        let mut map = serde_json::Map::new();
        for (index, name) in names.iter().enumerate() {
            let value = match row.get_ref(index).map_err(|e| format!("字段读取失败：{e}"))? {
                rusqlite::types::ValueRef::Null => Value::Null,
                rusqlite::types::ValueRef::Integer(n) => json!(n),
                rusqlite::types::ValueRef::Real(f) => json!(f),
                rusqlite::types::ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
                rusqlite::types::ValueRef::Blob(_) => Value::Null,
            };
            map.insert(name.clone(), value);
        }
        // 整列 JSON 文本自动展开，前端不必二次解析。
        for key in ["body", "content", "meta", "snapshot"] {
            if let Some(Value::String(text)) = map.get(key) {
                if text.starts_with('{') || text.starts_with('[') {
                    if let Ok(parsed) = serde_json::from_str::<Value>(text) {
                        map.insert(key.to_string(), parsed);
                    }
                }
            }
        }
        out.push(Value::Object(map));
    }
    Ok(out)
}

pub fn one(conn: &Connection, sql: &str, params: &[&dyn rusqlite::ToSql]) -> Option<Value> {
    query_json(conn, sql, params).ok().and_then(|rows| rows.into_iter().next())
}

pub fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

/// 数组字段既可能是字符串也可能是数组，统一成文本存库。
pub fn text_list(value: Option<&Value>) -> String {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            })
            .filter(|s| !s.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

pub fn session_status(conn: &Connection, session_id: &str) -> Result<(String, String), String> {
    let row = conn
        .query_row(
            "SELECT status, stage FROM dc_sessions WHERE id=?1",
            [session_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(|e| format!("读取会话状态失败：{e}"))?;
    row.ok_or_else(|| "会话不存在".to_string())
}

/// 读取最近一个完整完成的阶段（V6.1 检查点恢复）。
pub fn checkpoint(conn: &Connection, session_id: &str) -> Option<String> {
    conn.query_row(
        "SELECT checkpoint FROM dc_sessions WHERE id=?1",
        [session_id],
        |r| r.get::<_, Option<String>>(0),
    )
    .ok()
    .flatten()
    .filter(|s| !s.is_empty())
}

pub fn set_checkpoint(conn: &Connection, session_id: &str, stage: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE dc_sessions SET checkpoint=?1, updated_at=?2 WHERE id=?3",
        rusqlite::params![stage, now(), session_id],
    )
    .map(|_| ())
    .map_err(|e| format!("写入检查点失败：{e}"))
}

/// 应用重启后把"还在 RUNNING/PAUSED 但没有活引擎"的会话标记为可恢复的失败，
/// 避免用户既不能开始也不能恢复（V6.1 P0-3）。
pub fn stale_running_sessions(conn: &Connection) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare("SELECT id FROM dc_sessions WHERE status IN ('RUNNING','PAUSED')")
        .map_err(|e| format!("读取中断会话失败：{e}"))?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|e| format!("读取中断会话失败：{e}"))?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| format!("读取中断会话失败：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 迁移必须可重复执行：应用每次启动都会调用，重复执行不能报错也不能丢表。
    #[test]
    fn migration_is_idempotent_and_creates_every_table() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        migrate(&conn).unwrap();
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name LIKE 'dc_%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(count >= 16, "expected the full council schema, got {count} tables");
        let version: String = conn
            .query_row("SELECT value FROM dc_meta WHERE key='schema_version'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION.to_string());
    }

    #[test]
    fn json_columns_are_expanded_for_the_frontend() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        conn.execute(
            "INSERT INTO dc_sessions(id,title,status,stage,issue_text,entry_mode,created_at,updated_at)
             VALUES('s1','t','DRAFT','CREATED','i','COUNCIL',1,1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO dc_plans(id,session_id,plan_key,version,body,created_at) VALUES('p1','s1','P1',1,?1,1)",
            [r#"{"title":"A","steps":[{"action":"x"}]}"#],
        )
        .unwrap();
        let rows = query_json(&conn, "SELECT body FROM dc_plans WHERE id='p1'", &[]).unwrap();
        assert_eq!(rows[0]["body"]["title"], "A");
        assert_eq!(rows[0]["body"]["steps"][0]["action"], "x");
    }
}
