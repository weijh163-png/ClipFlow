//! 「历史抉择镜鉴」数据层：独立的 `dc_hist_*` 表，幂等迁移。
//!
//! 口径 §6 的要求逐条落实：
//! - **在 decision_council.db 内采用命名明确且版本化的历史技能数据表**
//!   → 表名统一 `dc_hist_` 前缀；版本记录在 `dc_meta` 的 `hist_schema_version`。
//! - **不改动账套、发票、剪贴板原始表** → 本模块只写 `dc_hist_*`，从不动其他表。
//! - **幂等迁移** → 全部 `CREATE TABLE IF NOT EXISTS` + `ADD COLUMN` 判存。
//! - **检索结果缓存失效规则与可清除能力** → `dc_hist_fetch_cache` 带
//!   `expires_at`，并提供 `clear_fetch_cache`。
//! - **保存最小必要的来源片段** → 只存引文片段（≤ 2000 字）与元数据，
//!   **不镜像古籍网站全文**。

use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};

// 重新导出委员会存储层的时间与 ID 助手，避免上层模块重复写路径。
pub use super::super::store::{now, uid};

/// 历史技能数据表版本。独立于委员会主 schema 版本，便于单独回滚。
pub const HIST_SCHEMA_VERSION: i64 = 1;
/// 抓取缓存默认有效期（秒）。7 天：足够覆盖一次会议周期，
/// 又不会让底本修订长期看不到。
pub const CACHE_TTL_SECS: i64 = 7 * 24 * 3600;

/// 单次允许保存的最大引文片段长度（字符）。**不镜像全文**（口径 §6）。
pub const MAX_QUOTE_CHARS: usize = 2000;

/// 打开委员会数据库（复用同一份 `decision_council.db`）。
///
/// **必须在这里顺带跑历史镜鉴的幂等迁移**：`dc_hist_*` 四张表由本模块自建，
/// 主库 `store::migrate()` 不包含它们。若不在此处迁移，真机首次调用
/// `dc_history_state` 会直接报 "no such table: dc_hist_lens_state"。
pub fn open() -> Result<Connection, String> {
    let conn = super::super::store::open()?;
    migrate(&conn)?;
    Ok(conn)
}

/// 历史镜鉴的幂等迁移。
pub fn migrate(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
-- 元数据表：与主库共用，但此处再声明一次以保证本模块可独立迁移（幂等）。
CREATE TABLE IF NOT EXISTS dc_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);

-- 会话级状态：模式（auto/on/off）+ 最近一次自动判定结果。
CREATE TABLE IF NOT EXISTS dc_hist_lens_state (
  session_id TEXT PRIMARY KEY,
  mode TEXT NOT NULL DEFAULT 'auto',
  enabled INTEGER NOT NULL DEFAULT 0,
  reason TEXT NOT NULL DEFAULT '',
  category TEXT NOT NULL DEFAULT '',
  origin TEXT NOT NULL DEFAULT '',
  issue_digest TEXT NOT NULL DEFAULT '',
  decided_at INTEGER NOT NULL DEFAULT 0
);

-- 历史案例卡：口径 §4 的 30 个字段全部落列，便于按字段做审计与筛选。
CREATE TABLE IF NOT EXISTS dc_hist_cases (
  case_id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  title TEXT NOT NULL DEFAULT '',
  work_title TEXT NOT NULL DEFAULT '',
  volume_or_chapter TEXT NOT NULL DEFAULT '',
  characters TEXT NOT NULL DEFAULT '',
  event_period TEXT NOT NULL DEFAULT '',
  source_url TEXT NOT NULL DEFAULT '',
  edition_note TEXT NOT NULL DEFAULT '',
  exact_quote TEXT NOT NULL DEFAULT '',
  quote_location TEXT NOT NULL DEFAULT '',
  retrieval_time TEXT NOT NULL DEFAULT '',
  quote_verification_state TEXT NOT NULL DEFAULT 'PENDING',
  historical_context TEXT NOT NULL DEFAULT '',
  info_at_decision TEXT NOT NULL DEFAULT '',
  objectives TEXT NOT NULL DEFAULT '',
  options_documented TEXT NOT NULL DEFAULT '',
  options_inferred TEXT NOT NULL DEFAULT '',
  actual_choice TEXT NOT NULL DEFAULT '',
  stated_reasons TEXT NOT NULL DEFAULT '',
  observed_outcome TEXT NOT NULL DEFAULT '',
  explicit_costs TEXT NOT NULL DEFAULT '',
  inferred_hidden_costs TEXT NOT NULL DEFAULT '',
  alternative_counterfactuals TEXT NOT NULL DEFAULT '',
  mechanism_similarity TEXT NOT NULL DEFAULT '',
  material_differences TEXT NOT NULL DEFAULT '',
  transferable_lessons TEXT NOT NULL DEFAULT '',
  warnings TEXT NOT NULL DEFAULT '',
  confidence_notes TEXT NOT NULL DEFAULT '',
  references_json TEXT NOT NULL DEFAULT '[]',
  field_kinds TEXT NOT NULL DEFAULT '{}',
  payload TEXT NOT NULL DEFAULT '{}',
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_hist_case_session ON dc_hist_cases(session_id);

-- 检索/抓取缓存：只存**最小必要**的来源片段与定位信息，不镜像全文。
CREATE TABLE IF NOT EXISTS dc_hist_fetch_cache (
  cache_key TEXT PRIMARY KEY,
  session_id TEXT,
  source_kind TEXT NOT NULL DEFAULT '',
  url TEXT NOT NULL DEFAULT '',
  locator TEXT NOT NULL DEFAULT '',
  title TEXT NOT NULL DEFAULT '',
  snippet TEXT NOT NULL DEFAULT '',
  snippet_hash TEXT NOT NULL DEFAULT '',
  content_hash TEXT NOT NULL DEFAULT '',
  http_status INTEGER NOT NULL DEFAULT 0,
  fetched_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_hist_cache_session ON dc_hist_fetch_cache(session_id);

-- 核验流水：每一次"候选 → 检索 → 比对"的完整留痕，可审计。
CREATE TABLE IF NOT EXISTS dc_hist_verifications (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  case_id TEXT NOT NULL,
  work_title TEXT NOT NULL DEFAULT '',
  query_term TEXT NOT NULL DEFAULT '',
  source_kind TEXT NOT NULL DEFAULT '',
  source_url TEXT NOT NULL DEFAULT '',
  quote_location TEXT NOT NULL DEFAULT '',
  matched INTEGER NOT NULL DEFAULT 0,
  match_ratio REAL NOT NULL DEFAULT 0,
  conflict_note TEXT NOT NULL DEFAULT '',
  state TEXT NOT NULL DEFAULT 'PENDING',
  detail TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_hist_verify_case ON dc_hist_verifications(case_id);
"#,
    )
    .map_err(|e| format!("创建历史镜鉴数据表失败：{e}"))?;

    // 幂等加列（老库升级时补齐，不丢数据）。
    for (table, column, ddl) in [
        (
            "dc_hist_cases",
            "conflict_note",
            "ALTER TABLE dc_hist_cases ADD COLUMN conflict_note TEXT NOT NULL DEFAULT ''",
        ),
        (
            "dc_hist_cases",
            "sources_count",
            "ALTER TABLE dc_hist_cases ADD COLUMN sources_count INTEGER NOT NULL DEFAULT 0",
        ),
        (
            "dc_hist_cases",
            "review_note",
            "ALTER TABLE dc_hist_cases ADD COLUMN review_note TEXT NOT NULL DEFAULT ''",
        ),
    ] {
        let exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name=?2",
                rusqlite::params![table, column],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if exists == 0 {
            conn.execute(ddl, []).map_err(|e| format!("新增历史表列 {column} 失败：{e}"))?;
        }
    }

    let current: Option<String> = conn
        .query_row(
            "SELECT value FROM dc_meta WHERE key='hist_schema_version'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| format!("读取历史架构版本失败：{e}"))?;
    if current.as_deref() != Some(&HIST_SCHEMA_VERSION.to_string()) {
        conn.execute(
            "INSERT INTO dc_meta(key,value) VALUES('hist_schema_version',?1)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [HIST_SCHEMA_VERSION.to_string()],
        )
        .map_err(|e| format!("写入历史架构版本失败：{e}"))?;
    }
    Ok(())
}

// ── 抓取缓存 ─────────────────────────────────────────────────────

/// 读缓存（未过期才返回）。
pub fn cache_get(conn: &Connection, cache_key: &str) -> Option<Value> {
    conn.query_row(
        "SELECT cache_key,session_id,source_kind,url,locator,title,snippet,snippet_hash,
                content_hash,http_status,fetched_at,expires_at
         FROM dc_hist_fetch_cache WHERE cache_key=?1 AND expires_at>?2",
        rusqlite::params![cache_key, now()],
        |r| {
            Ok(json!({
                "cache_key": r.get::<_, String>(0)?,
                "session_id": r.get::<_, String>(1)?,
                "source_kind": r.get::<_, String>(2)?,
                "url": r.get::<_, String>(3)?,
                "locator": r.get::<_, String>(4)?,
                "title": r.get::<_, String>(5)?,
                "snippet": r.get::<_, String>(6)?,
                "snippet_hash": r.get::<_, String>(7)?,
                "content_hash": r.get::<_, String>(8)?,
                "http_status": r.get::<_, i64>(9)?,
                "fetched_at": r.get::<_, i64>(10)?,
                "expires_at": r.get::<_, i64>(11)?,
            }))
        },
    )
    .optional()
    .ok()
    .flatten()
}

/// 写缓存。
pub fn cache_put(
    conn: &Connection,
    cache_key: &str,
    session_id: &str,
    source_kind: &str,
    url: &str,
    locator: &str,
    title: &str,
    snippet: &str,
    snippet_hash: &str,
    content_hash: &str,
    http_status: i64,
) -> Result<(), String> {
    let trimmed: String = snippet.chars().take(MAX_QUOTE_CHARS).collect();
    conn.execute(
        "INSERT INTO dc_hist_fetch_cache(
            cache_key,session_id,source_kind,url,locator,title,snippet,snippet_hash,
            content_hash,http_status,fetched_at,expires_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
         ON CONFLICT(cache_key) DO UPDATE SET
            snippet=excluded.snippet, snippet_hash=excluded.snippet_hash,
            content_hash=excluded.content_hash, http_status=excluded.http_status,
            fetched_at=excluded.fetched_at, expires_at=excluded.expires_at",
        rusqlite::params![
            cache_key,
            session_id,
            source_kind,
            url,
            locator,
            title,
            trimmed,
            snippet_hash,
            content_hash,
            http_status,
            now(),
            now() + CACHE_TTL_SECS,
        ],
    )
    .map_err(|e| format!("写入历史检索缓存失败：{e}"))?;
    Ok(())
}

/// 清除缓存。`session_id` 为 `None` 时清全部。
pub fn clear_fetch_cache(conn: &Connection, session_id: Option<&str>) -> Result<usize, String> {
    let removed = match session_id {
        Some(sid) => conn
            .execute(
                "DELETE FROM dc_hist_fetch_cache WHERE session_id=?1 OR session_id IS NULL",
                rusqlite::params![sid],
            )
            .map_err(|e| format!("清除历史检索缓存失败：{e}"))?,
        None => conn
            .execute("DELETE FROM dc_hist_fetch_cache", [])
            .map_err(|e| format!("清除历史检索缓存失败：{e}"))?,
    };
    Ok(removed)
}

/// 缓存统计（供 UI 显示与审计）。
pub fn cache_stats(conn: &Connection) -> Result<Value, String> {
    let total: i64 = conn
        .query_row("SELECT COUNT(*) FROM dc_hist_fetch_cache", [], |r| r.get(0))
        .unwrap_or(0);
    let expired: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM dc_hist_fetch_cache WHERE expires_at<=?1",
            [now()],
            |r| r.get(0),
        )
        .unwrap_or(0);
    Ok(json!({ "total": total, "expired": expired, "ttl_days": CACHE_TTL_SECS / 86400 }))
}

// ── 核验流水 ─────────────────────────────────────────────────────

/// 记录一次核验尝试。
pub fn log_verification(conn: &Connection, entry: &Value) -> Result<String, String> {
    let id = uid("hv");
    let get = |k: &str| entry.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let matched = entry.get("matched").and_then(|v| v.as_bool()).unwrap_or(false);
    let ratio = entry.get("match_ratio").and_then(|v| v.as_f64()).unwrap_or(0.0);
    conn.execute(
        "INSERT INTO dc_hist_verifications(
            id,session_id,case_id,work_title,query_term,source_kind,source_url,
            quote_location,matched,match_ratio,conflict_note,state,detail,created_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
        rusqlite::params![
            id,
            get("session_id"),
            get("case_id"),
            get("work_title"),
            get("query_term"),
            get("source_kind"),
            get("source_url"),
            get("quote_location"),
            matched as i64,
            ratio,
            get("conflict_note"),
            get("state"),
            get("detail"),
            now(),
        ],
    )
    .map_err(|e| format!("记录历史核验流水失败：{e}"))?;
    Ok(id)
}

/// 读某案例的核验流水。
pub fn verifications_for_case(conn: &Connection, case_id: &str) -> Result<Vec<Value>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id,work_title,query_term,source_kind,source_url,quote_location,
                    matched,match_ratio,conflict_note,state,detail,created_at
             FROM dc_hist_verifications WHERE case_id=?1 ORDER BY created_at ASC",
        )
        .map_err(|e| format!("读取历史核验流水失败：{e}"))?;
    let rows = stmt
        .query_map(rusqlite::params![case_id], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "work_title": r.get::<_, String>(1)?,
                "query_term": r.get::<_, String>(2)?,
                "source_kind": r.get::<_, String>(3)?,
                "source_url": r.get::<_, String>(4)?,
                "quote_location": r.get::<_, String>(5)?,
                "matched": r.get::<_, i64>(6)? != 0,
                "match_ratio": r.get::<_, f64>(7)?,
                "conflict_note": r.get::<_, String>(8)?,
                "state": r.get::<_, String>(9)?,
                "detail": r.get::<_, String>(10)?,
                "created_at": r.get::<_, i64>(11)?,
            }))
        })
        .map_err(|e| format!("读取历史核验流水失败：{e}"))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| format!("读取历史核验流水失败：{e}"))?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE dc_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);")
            .unwrap();
        migrate(&c).unwrap();
        c
    }

    #[test]
    fn migration_is_idempotent() {
        let c = conn();
        // 二次迁移不得报错，也不得丢数据。
        migrate(&c).unwrap();
        migrate(&c).unwrap();
        let v: String = c
            .query_row(
                "SELECT value FROM dc_meta WHERE key='hist_schema_version'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(v, "1");
    }

    #[test]
    fn migration_creates_every_table_on_a_bare_database() {
        // 复现真机首次启动场景：主库迁移尚未跑过时，历史模块必须自建全部表，
        // 否则 `dc_history_state` 会因 "no such table" 直接失败。
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).expect("空库上也必须能完成历史表迁移");
        for table in [
            "dc_hist_lens_state",
            "dc_hist_cases",
            "dc_hist_fetch_cache",
            "dc_hist_verifications",
        ] {
            let n: i64 = c
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
                    [table],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(n, 1, "缺少历史表：{table}");
        }
        let v: String = c
            .query_row(
                "SELECT value FROM dc_meta WHERE key='hist_schema_version'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(v, "1");
    }

    #[test]
    fn cache_roundtrip_and_expiry() {
        let c = conn();
        cache_put(&c, "k1", "s1", "ctext", "https://x", "n1", "T", "片段", "h1", "c1", 200)
            .unwrap();
        let got = cache_get(&c, "k1").expect("应命中缓存");
        assert_eq!(got["snippet"].as_str().unwrap(), "片段");
        // 过期后不再命中。
        c.execute("UPDATE dc_hist_fetch_cache SET expires_at=1 WHERE cache_key='k1'", [])
            .unwrap();
        assert!(cache_get(&c, "k1").is_none());
    }

    #[test]
    fn cache_snippet_is_truncated_not_mirrored() {
        let c = conn();
        let long = "古".repeat(MAX_QUOTE_CHARS + 500);
        cache_put(&c, "k2", "s1", "ctext", "https://x", "n", "T", &long, "h", "c", 200)
            .unwrap();
        let got = cache_get(&c, "k2").unwrap();
        assert_eq!(got["snippet"].as_str().unwrap().chars().count(), MAX_QUOTE_CHARS);
    }

    #[test]
    fn clear_cache_removes_rows() {
        let c = conn();
        cache_put(&c, "k3", "s1", "ctext", "https://x", "n", "T", "s", "h", "c", 200).unwrap();
        assert_eq!(clear_fetch_cache(&c, None).unwrap(), 1);
        assert!(cache_get(&c, "k3").is_none());
    }

    #[test]
    fn verification_log_is_recorded() {
        let c = conn();
        let id = log_verification(
            &c,
            &json!({
                "session_id": "s1", "case_id": "hc_1", "work_title": "史记",
                "query_term": "商君列傳", "source_kind": "ctext",
                "source_url": "https://ctext.org/x", "quote_location": "n7614",
                "matched": true, "match_ratio": 1.0, "state": "VERIFIED",
                "detail": "逐字命中"
            }),
        )
        .unwrap();
        let list = verifications_for_case(&c, "hc_1").unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["id"].as_str().unwrap(), id);
        assert_eq!(list[0]["state"].as_str().unwrap(), "VERIFIED");
    }
}
