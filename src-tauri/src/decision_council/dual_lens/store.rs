//! 双镜鉴与 Skill 的数据存储（口令 §13）。
//!
//! 全部走**幂等迁移**：`CREATE TABLE IF NOT EXISTS` + 按 `pragma_table_info`
//! 检查后再 `ADD COLUMN`。旧会话、旧角色记录、旧报告必须继续可读 ——
//! 替换 Skill 不等于清空历史数据。

use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};

use super::modes::LensRun;

/// V4 迁移：在既有 `decision_council.db` 上增量增加表与列。
pub fn migrate_v4(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
-- 每次镜鉴调用：模式、轮次、角色、实际加载的 Skill、提示词快照、
-- 原始回答、解析降级状态、结构化结果。原始回答一字不改地留着。
CREATE TABLE IF NOT EXISTS dc_lens_run (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  mode TEXT NOT NULL,
  round TEXT NOT NULL,
  role_id TEXT NOT NULL,
  skill_ids TEXT,
  prompt_snapshot TEXT,
  raw_reply TEXT,
  parse_state TEXT NOT NULL DEFAULT 'EMPTY',
  parsed TEXT,
  routed_by_model INTEGER NOT NULL DEFAULT 0,
  error TEXT,
  created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_lens_run_session ON dc_lens_run(session_id, round);

-- 已引入的开源 Skill 来源与启用状态，可追溯到 Commit SHA。
CREATE TABLE IF NOT EXISTS dc_skill_registry (
  skill_id TEXT PRIMARY KEY,
  display_name TEXT NOT NULL,
  owner_role TEXT NOT NULL,
  repo TEXT NOT NULL,
  commit_sha TEXT NOT NULL,
  license TEXT NOT NULL,
  entry_file TEXT NOT NULL,
  version TEXT NOT NULL,
  when_to_use TEXT,
  when_not_to_use TEXT,
  enabled INTEGER NOT NULL DEFAULT 1,
  updated_at INTEGER NOT NULL
);

-- 模式 B 用：原专家委员会方案，用于与新方案做差异对比。
CREATE TABLE IF NOT EXISTS dc_expert_draft (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  version INTEGER NOT NULL DEFAULT 1,
  payload TEXT NOT NULL,
  created_at INTEGER NOT NULL
);

-- 交叉质询记录：谁质疑谁、质疑了什么、是否接受。
CREATE TABLE IF NOT EXISTS dc_lens_challenge (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  from_role TEXT NOT NULL,
  to_role TEXT NOT NULL,
  content TEXT NOT NULL,
  accepted INTEGER,
  created_at INTEGER NOT NULL
);

-- 原专家方案与复议结果的差异。没有新增有效信息时允许为空（即维持原方案）。
CREATE TABLE IF NOT EXISTS dc_plan_diff (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  changed INTEGER NOT NULL DEFAULT 0,
  diff_text TEXT,
  keep_reason TEXT,
  created_at INTEGER NOT NULL
);

-- 最终方案。
CREATE TABLE IF NOT EXISTS dc_final_plan (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  mode TEXT NOT NULL,
  payload TEXT NOT NULL,
  partial INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);
"#,
    )
    .map_err(|e| format!("V4 建表失败：{e}"))?;

    // 会话上的决策模式（默认标准模式）
    add_column_if_missing(conn, "dc_sessions", "decision_mode", "TEXT NOT NULL DEFAULT 'STANDARD_EXPERT'")?;
    // 历史案例的正典范围：shiji_tongjian（两书） / extended（其他朝代）
    add_column_if_missing(conn, "dc_hist_cases", "canon_scope", "TEXT")?;
    // 报告是否已自动生成（不再等待人工审批）
    add_column_if_missing(conn, "dc_reports", "auto_published", "INTEGER NOT NULL DEFAULT 0")?;

    Ok(())
}

/// 表存在且缺列时才 `ADD COLUMN`，避免对不存在的表执行 DDL 报错。
fn add_column_if_missing(conn: &Connection, table: &str, column: &str, ddl: &str) -> Result<(), String> {
    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
            [table],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if exists == 0 {
        return Ok(());
    }
    let has: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name=?2",
            rusqlite::params![table, column],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if has == 0 {
        conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {column} {ddl}"), [])
            .map_err(|e| format!("给 {table} 增加 {column} 列失败：{e}"))?;
    }
    Ok(())
}

// ── 写入 ───────────────────────────────────────────────────────────

/// 保存一次镜鉴调用。**先存原始回答，再存解析结果** —— 顺序即 §10 的原则。
pub fn save_lens_run(conn: &Connection, run: &LensRun) -> Result<(), String> {
    conn.execute(
        "INSERT OR REPLACE INTO dc_lens_run
         (id, session_id, mode, round, role_id, skill_ids, prompt_snapshot,
          raw_reply, parse_state, parsed, routed_by_model, created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        rusqlite::params![
            run.id,
            run.session_id,
            run.mode,
            run.round,
            run.role_id,
            serde_json::to_string(&run.skill_ids).unwrap_or_else(|_| "[]".into()),
            run.prompt_snapshot,
            run.raw_reply,
            run.parse_state,
            run.parsed.to_string(),
            if run.routed_by_model { 1 } else { 0 },
            run.created_at,
        ],
    )
    .map_err(|e| format!("保存镜鉴调用失败：{e}"))?;
    Ok(())
}

/// 记录一次调用失败。**不覆盖已有成果**，只追加一条错误记录。
pub fn save_lens_error(
    conn: &Connection,
    session_id: &str,
    mode: &str,
    round: &str,
    role_id: &str,
    err: &str,
) -> Result<(), String> {
    let id = crate::decision_council::store::uid("lenserr");
    conn.execute(
        "INSERT INTO dc_lens_run (id, session_id, mode, round, role_id, parse_state, error, created_at)
         VALUES (?1,?2,?3,?4,?5,'EMPTY',?6,?7)",
        rusqlite::params![
            id, session_id, mode, round, role_id, err,
            crate::decision_council::store::now()
        ],
    )
    .map_err(|e| format!("保存镜鉴失败记录出错：{e}"))?;
    Ok(())
}

/// 同步 Skill 注册表。已存在的按最新元数据更新，不删历史。
pub fn sync_skill_registry(conn: &Connection) -> Result<usize, String> {
    let all = crate::decision_council::skill_adapter::registry::all();
    let now = crate::decision_council::store::now();
    for m in &all {
        conn.execute(
            "INSERT INTO dc_skill_registry
             (skill_id, display_name, owner_role, repo, commit_sha, license,
              entry_file, version, when_to_use, when_not_to_use, enabled, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,1,?11)
             ON CONFLICT(skill_id) DO UPDATE SET
               display_name=excluded.display_name,
               owner_role=excluded.owner_role,
               repo=excluded.repo,
               commit_sha=excluded.commit_sha,
               license=excluded.license,
               entry_file=excluded.entry_file,
               version=excluded.version,
               when_to_use=excluded.when_to_use,
               when_not_to_use=excluded.when_not_to_use,
               updated_at=excluded.updated_at",
            rusqlite::params![
                m.skill_id, m.display_name, m.owner_role, m.repo, m.commit_sha,
                m.license, m.entry_file, m.version, m.when_to_use, m.when_not_to_use, now,
            ],
        )
        .map_err(|e| format!("写入 Skill 注册表失败：{e}"))?;
    }
    Ok(all.len())
}

/// 保存原专家方案（模式 B）。
pub fn save_expert_draft(conn: &Connection, session_id: &str, payload: &Value) -> Result<String, String> {
    let id = crate::decision_council::store::uid("expert");
    conn.execute(
        "INSERT INTO dc_expert_draft (id, session_id, version, payload, created_at) VALUES (?1,?2,1,?3,?4)",
        rusqlite::params![id, session_id, payload.to_string(), crate::decision_council::store::now()],
    )
    .map_err(|e| format!("保存专家草案失败：{e}"))?;
    Ok(id)
}

/// 保存交叉质询。
pub fn save_challenge(
    conn: &Connection,
    session_id: &str,
    from_role: &str,
    to_role: &str,
    content: &str,
) -> Result<String, String> {
    let id = crate::decision_council::store::uid("chal");
    conn.execute(
        "INSERT INTO dc_lens_challenge (id, session_id, from_role, to_role, content, created_at)
         VALUES (?1,?2,?3,?4,?5,?6)",
        rusqlite::params![id, session_id, from_role, to_role, content, crate::decision_council::store::now()],
    )
    .map_err(|e| format!("保存交叉质询失败：{e}"))?;
    Ok(id)
}

/// 标记某条质询是否被接受（第三轮修订时回填）。
pub fn mark_challenge_accepted(conn: &Connection, challenge_id: &str, accepted: bool) -> Result<(), String> {
    conn.execute(
        "UPDATE dc_lens_challenge SET accepted=?1 WHERE id=?2",
        rusqlite::params![if accepted { 1 } else { 0 }, challenge_id],
    )
    .map_err(|e| format!("标记质询处置失败：{e}"))?;
    Ok(())
}

/// 保存差异。维持原方案时 `changed=0` 并写清理由。
pub fn save_diff(
    conn: &Connection,
    session_id: &str,
    changed: bool,
    diff_text: &str,
    keep_reason: &str,
) -> Result<String, String> {
    let id = crate::decision_council::store::uid("diff");
    conn.execute(
        "INSERT INTO dc_plan_diff (id, session_id, changed, diff_text, keep_reason, created_at)
         VALUES (?1,?2,?3,?4,?5,?6)",
        rusqlite::params![
            id, session_id, if changed { 1 } else { 0 }, diff_text, keep_reason,
            crate::decision_council::store::now()
        ],
    )
    .map_err(|e| format!("保存方案差异失败：{e}"))?;
    Ok(id)
}

/// 保存最终方案。`partial` 表示部分完成（有辅助角色失败但主成果在）。
pub fn save_final_plan(
    conn: &Connection,
    session_id: &str,
    mode: &str,
    payload: &Value,
    partial: bool,
) -> Result<String, String> {
    let id = crate::decision_council::store::uid("final");
    conn.execute(
        "INSERT INTO dc_final_plan (id, session_id, mode, payload, partial, created_at)
         VALUES (?1,?2,?3,?4,?5,?6)",
        rusqlite::params![
            id, session_id, mode, payload.to_string(), if partial { 1 } else { 0 },
            crate::decision_council::store::now()
        ],
    )
    .map_err(|e| format!("保存最终方案失败：{e}"))?;
    Ok(id)
}

// ── 读取 ───────────────────────────────────────────────────────────

/// 读取某会话的决策模式。读不到就用默认值，**不报错**。
pub fn session_mode(conn: &Connection, session_id: &str) -> String {
    conn.query_row(
        "SELECT decision_mode FROM dc_sessions WHERE id=?1",
        [session_id],
        |r| r.get::<_, String>(0),
    )
    .unwrap_or_else(|_| super::modes::DEFAULT_MODE.to_string())
}

/// 设置某会话的决策模式。非法值会被归一化成默认模式，不阻断。
pub fn set_session_mode(conn: &Connection, session_id: &str, mode: &str) -> Result<(), String> {
    let m = super::modes::normalize(mode);
    conn.execute(
        "UPDATE dc_sessions SET decision_mode=?1, updated_at=?2 WHERE id=?3",
        rusqlite::params![m, crate::decision_council::store::now(), session_id],
    )
    .map_err(|e| format!("设置决策模式失败：{e}"))?;
    Ok(())
}

/// 读取某会话某轮次的全部调用。
pub fn list_runs(conn: &Connection, session_id: &str, round: Option<&str>) -> Result<Vec<LensRun>, String> {
    let mut sql = "SELECT id, session_id, mode, round, role_id, skill_ids, prompt_snapshot,
                          raw_reply, parse_state, parsed, routed_by_model, created_at
                   FROM dc_lens_run WHERE session_id=?1".to_string();
    if round.is_some() {
        sql.push_str(" AND round=?2");
    }
    sql.push_str(" ORDER BY created_at, rowid");
    let mut stmt = conn.prepare(&sql).map_err(|e| format!("查询镜鉴调用失败：{e}"))?;
    let rows = if let Some(r) = round {
        stmt.query_map(rusqlite::params![session_id, r], map_run)
    } else {
        stmt.query_map([session_id], map_run)
    }
    .map_err(|e| format!("读取镜鉴调用失败：{e}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("解析镜鉴调用失败：{e}"))
}

fn map_run(r: &rusqlite::Row) -> rusqlite::Result<LensRun> {
    let skills_txt: Option<String> = r.get(5)?;
    let parsed_txt: Option<String> = r.get(9)?;
    Ok(LensRun {
        id: r.get(0)?,
        session_id: r.get(1)?,
        mode: r.get(2)?,
        round: r.get(3)?,
        role_id: r.get(4)?,
        skill_ids: skills_txt
            .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
            .unwrap_or_default(),
        prompt_snapshot: r.get(6).unwrap_or_default(),
        raw_reply: r.get(7).unwrap_or_default(),
        parse_state: r.get(8).unwrap_or_else(|_| "EMPTY".to_string()),
        parsed: parsed_txt
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .unwrap_or(Value::Null),
        routed_by_model: r.get::<_, i64>(10).unwrap_or(0) == 1,
        created_at: r.get(11)?,
    })
}

/// 读取某会话的交叉质询。
pub fn list_challenges(conn: &Connection, session_id: &str) -> Result<Vec<Value>, String> {
    let mut stmt = conn
        .prepare("SELECT id, from_role, to_role, content, accepted FROM dc_lens_challenge
                  WHERE session_id=?1 ORDER BY created_at")
        .map_err(|e| format!("查询质询失败：{e}"))?;
    let rows = stmt
        .query_map([session_id], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "from_role": r.get::<_, String>(1)?,
                "to_role": r.get::<_, String>(2)?,
                "content": r.get::<_, String>(3)?,
                "accepted": r.get::<_, Option<i64>>(4)?.map(|v| v == 1),
            }))
        })
        .map_err(|e| format!("读取质询失败：{e}"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("解析质询失败：{e}"))
}

/// 读取最终方案。
pub fn final_plan(conn: &Connection, session_id: &str) -> Result<Option<Value>, String> {
    conn.query_row(
        "SELECT payload, partial FROM dc_final_plan WHERE session_id=?1 ORDER BY created_at DESC LIMIT 1",
        [session_id],
        |r| {
            let txt: String = r.get(0)?;
            let partial: i64 = r.get(1)?;
            let mut v: Value = serde_json::from_str(&txt).unwrap_or(Value::Null);
            if let Value::Object(m) = &mut v {
                m.insert("partial".into(), Value::Bool(partial == 1));
            }
            Ok(v)
        },
    )
    .optional()
    .map_err(|e| format!("读取最终方案失败：{e}"))
}

/// 读取原专家方案。
pub fn expert_draft(conn: &Connection, session_id: &str) -> Result<Option<Value>, String> {
    conn.query_row(
        "SELECT payload FROM dc_expert_draft WHERE session_id=?1 ORDER BY version DESC LIMIT 1",
        [session_id],
        |r| {
            let txt: String = r.get(0)?;
            Ok(serde_json::from_str(&txt).unwrap_or(Value::Null))
        },
    )
    .optional()
    .map_err(|e| format!("读取专家草案失败：{e}"))
}

/// 读取方案差异。
pub fn plan_diff(conn: &Connection, session_id: &str) -> Result<Option<Value>, String> {
    conn.query_row(
        "SELECT changed, diff_text, keep_reason FROM dc_plan_diff WHERE session_id=?1 ORDER BY created_at DESC LIMIT 1",
        [session_id],
        |r| {
            Ok(json!({
                "changed": r.get::<_, i64>(0)? == 1,
                "diff_text": r.get::<_, String>(1).unwrap_or_default(),
                "keep_reason": r.get::<_, String>(2).unwrap_or_default(),
            }))
        },
    )
    .optional()
    .map_err(|e| format!("读取方案差异失败：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decision_council::dual_lens::modes;
    use crate::decision_council::store::migrate;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("PRAGMA foreign_keys=OFF;").unwrap();
        migrate(&c).unwrap();
        migrate_v4(&c).unwrap();
        c
    }

    #[test]
    fn migration_is_idempotent() {
        let c = mem();
        migrate_v4(&c).unwrap();
        migrate_v4(&c).unwrap();
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM dc_lens_run", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0, "重复迁移不得产生数据");
    }

    #[test]
    fn old_sessions_remain_readable_after_v4() {
        // 旧会话先建，再迁移，必须还能查到
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("PRAGMA foreign_keys=OFF;").unwrap();
        migrate(&c).unwrap();
        c.execute(
            "INSERT INTO dc_sessions (id,title,status,stage,issue_text,entry_mode,created_at,updated_at)
             VALUES ('old1','旧会话','RUNNING','CREATED','老议题','COUNCIL',1,1)",
            [],
        )
        .unwrap();
        migrate_v4(&c).unwrap();
        let mode: String = c
            .query_row("SELECT decision_mode FROM dc_sessions WHERE id='old1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "STANDARD_EXPERT", "旧会话应自动获得默认模式");
    }

    #[test]
    fn lens_run_round_trip_keeps_raw_reply_verbatim() {
        let c = mem();
        let raw = "【局面判断】原文一字不改。{}也不是JSON";
        let run = LensRun {
            id: "r1".into(),
            session_id: "s1".into(),
            mode: modes::DUAL_LENS_ONLY.into(),
            round: "独立初稿".into(),
            role_id: "historical_decision_researcher".into(),
            skill_ids: vec!["shiji-tongjian-decisions".into()],
            prompt_snapshot: "system...".into(),
            raw_reply: raw.into(),
            parse_state: "PROSE_KEPT".into(),
            parsed: json!({}),
            routed_by_model: false,
            created_at: 1,
        };
        save_lens_run(&c, &run).unwrap();
        let got = list_runs(&c, "s1", None).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].raw_reply, raw, "原始回答必须一字不改");
        assert_eq!(got[0].parse_state, "PROSE_KEPT");
        assert_eq!(got[0].skill_ids, vec!["shiji-tongjian-decisions"]);
    }

    #[test]
    fn skill_registry_is_synced_from_real_assets() {
        let c = mem();
        let n = sync_skill_registry(&c).unwrap();
        assert_eq!(n, 27, "25 个毛选 + 2 个历史 = 27");
        let sha: String = c
            .query_row(
                "SELECT commit_sha FROM dc_skill_registry WHERE skill_id='maodun-fenxi'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(sha.len(), 40, "必须存完整 SHA：{sha}");
    }

    #[test]
    fn expert_draft_diff_and_final_plan_round_trip() {
        let c = mem();
        save_expert_draft(&c, "s1", &json!({"plan": "原方案"})).unwrap();
        save_diff(&c, "s1", false, "", "复议没有带来新信息，维持原方案").unwrap();
        save_final_plan(&c, "s1", "EXPERT_PLUS_DUAL_REVIEW", &json!({"plan": "原方案"}), false).unwrap();

        assert_eq!(expert_draft(&c, "s1").unwrap().unwrap()["plan"], "原方案");
        let d = plan_diff(&c, "s1").unwrap().unwrap();
        assert_eq!(d["changed"], false);
        assert!(d["keep_reason"].as_str().unwrap().contains("维持原方案"));
        let f = final_plan(&c, "s1").unwrap().unwrap();
        assert_eq!(f["partial"], false);
    }

    #[test]
    fn challenges_can_be_marked_accepted_later() {
        let c = mem();
        let id = save_challenge(&c, "s1", "a", "b", "这里忽略了长期代价").unwrap();
        let list = list_challenges(&c, "s1").unwrap();
        assert_eq!(list[0]["accepted"], Value::Null, "未处置前不应有值");
        mark_challenge_accepted(&c, &id, true).unwrap();
        let list = list_challenges(&c, "s1").unwrap();
        assert_eq!(list[0]["accepted"], true);
    }

    #[test]
    fn error_record_does_not_overwrite_existing_runs() {
        let c = mem();
        let run = LensRun {
            id: "r1".into(), session_id: "s1".into(), mode: "X".into(), round: "Y".into(),
            role_id: "z".into(), skill_ids: vec![], prompt_snapshot: String::new(),
            raw_reply: "已有成果".into(), parse_state: "STRUCTURED".into(), parsed: json!({}),
            routed_by_model: false, created_at: 1,
        };
        save_lens_run(&c, &run).unwrap();
        save_lens_error(&c, "s1", "X", "Y", "z", "另一个辅助角色超时").unwrap();
        let got = list_runs(&c, "s1", None).unwrap();
        assert_eq!(got.len(), 2, "失败记录应追加，不能覆盖已有成果");
        assert!(got.iter().any(|r| r.raw_reply == "已有成果"));
    }
}
