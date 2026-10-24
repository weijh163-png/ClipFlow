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

pub const SCHEMA_VERSION: i64 = 2;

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
pub(crate) fn migrate(conn: &Connection) -> Result<(), String> {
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
