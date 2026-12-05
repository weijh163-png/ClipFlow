use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::OnceLock;

// ═══════════════════════════════════════════════════════
//  Types
// ═══════════════════════════════════════════════════════

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AliasEntry {
    pub id: i64,
    pub customer: String,
    pub alias: String,
    pub alias_type: String,
    pub hit_count: i64,
    pub last_hit_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SummaryAlias {
    pub id: i64,
    pub keyword: String,
    pub customer: String,
    pub source: String,
    pub confidence: f64,
    pub hit_count: i64,
    pub miss_count: i64,
    pub last_hit_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct MatchHistoryRecord {
    pub id: i64,
    pub session_id: String,
    pub bank_date: String,
    pub bank_amount: f64,
    pub bank_direction: String,
    pub bank_summary: String,
    pub bank_counterparty: String,
    pub book_date: Option<String>,
    pub book_amount: Option<f64>,
    pub book_summary: Option<String>,
    pub book_voucher: Option<String>,
    pub book_counterparty: Option<String>,
    pub match_type: String,
    pub confidence: f64,
    pub score: i64,
    pub reasoning: String,
    pub status: String,
    pub created_at: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct FeedbackRecord {
    pub id: i64,
    pub match_id: i64,
    pub action: String,
    pub correct_customer: Option<String>,
    pub feedback_note: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct LogEntry {
    pub id: i64,
    pub created_at: String,
    pub level: String,
    pub module: String,
    pub message: String,
}

// ═══════════════════════════════════════════════════════
//  Connection
// ═══════════════════════════════════════════════════════

static AI_DB_INIT: OnceLock<bool> = OnceLock::new();

pub fn app_data_dir() -> PathBuf {
    // 优先使用 APPDATA 目录（卸载不丢失）
    if let Some(data_dir) = dirs_next::data_dir() {
        let dir = data_dir.join("com.xiaomishu.efficiency-tools");
        let _ = std::fs::create_dir_all(&dir);
        return dir;
    }
    // 回退到可执行文件目录
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn ai_db_path() -> PathBuf {
    app_data_dir().join("ai_match.db")
}

pub fn get_ai_conn() -> Result<Connection, String> {
    let path = ai_db_path();
    let conn = Connection::open(&path).map_err(|e| format!("打开AI数据库失败: {}", e))?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA foreign_keys=ON;
         PRAGMA synchronous=NORMAL;
         PRAGMA cache_size=-64000;",
    )
    .map_err(|e| format!("AI数据库配置失败: {}", e))?;
    Ok(conn)
}

pub fn ensure_ai_tables() -> Result<(), String> {
    let conn = get_ai_conn()?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS customer_aliases (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            customer    TEXT NOT NULL,
            alias       TEXT NOT NULL,
            alias_type  TEXT NOT NULL DEFAULT 'manual',
            hit_count   INTEGER NOT NULL DEFAULT 0,
            last_hit_at TEXT,
            created_at  TEXT NOT NULL DEFAULT (datetime('now','localtime')),
            UNIQUE(customer, alias)
         );

         CREATE INDEX IF NOT EXISTS idx_ca_alias    ON customer_aliases(alias);
         CREATE INDEX IF NOT EXISTS idx_ca_customer ON customer_aliases(customer);
         CREATE INDEX IF NOT EXISTS idx_ca_hitcount ON customer_aliases(hit_count DESC);

         CREATE TABLE IF NOT EXISTS summary_aliases (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            keyword     TEXT NOT NULL,
            customer    TEXT NOT NULL,
            source      TEXT NOT NULL DEFAULT 'manual',
            confidence  REAL NOT NULL DEFAULT 1.0,
            hit_count   INTEGER NOT NULL DEFAULT 0,
            miss_count  INTEGER NOT NULL DEFAULT 0,
            last_hit_at TEXT,
            created_at  TEXT NOT NULL DEFAULT (datetime('now','localtime')),
            UNIQUE(keyword, customer)
         );

         CREATE INDEX IF NOT EXISTS idx_sa_keyword    ON summary_aliases(keyword);
         CREATE INDEX IF NOT EXISTS idx_sa_customer   ON summary_aliases(customer);
         CREATE INDEX IF NOT EXISTS idx_sa_hitcount   ON summary_aliases(hit_count DESC);
         CREATE INDEX IF NOT EXISTS idx_sa_confidence ON summary_aliases(confidence DESC);

         CREATE TABLE IF NOT EXISTS match_history (
            id                INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id        TEXT NOT NULL,
            bank_date         TEXT NOT NULL,
            bank_amount       REAL NOT NULL,
            bank_direction    TEXT NOT NULL,
            bank_summary      TEXT NOT NULL,
            bank_counterparty TEXT NOT NULL DEFAULT '',
            book_date         TEXT,
            book_amount       REAL,
            book_summary      TEXT,
            book_voucher      TEXT DEFAULT '',
            book_counterparty TEXT DEFAULT '',
            match_type        TEXT NOT NULL,
            confidence        REAL NOT NULL DEFAULT 1.0,
            score             INTEGER NOT NULL DEFAULT 0,
            reasoning         TEXT DEFAULT '',
            status            TEXT NOT NULL DEFAULT 'auto',
            created_at        TEXT NOT NULL DEFAULT (datetime('now','localtime'))
         );

         CREATE INDEX IF NOT EXISTS idx_mh_session  ON match_history(session_id);
         CREATE INDEX IF NOT EXISTS idx_mh_type     ON match_history(match_type);
         CREATE INDEX IF NOT EXISTS idx_mh_status   ON match_history(status);
         CREATE INDEX IF NOT EXISTS idx_mh_banksum  ON match_history(bank_summary);
         CREATE INDEX IF NOT EXISTS idx_mh_customer ON match_history(book_counterparty);

         CREATE TABLE IF NOT EXISTS ai_feedback (
            id              INTEGER PRIMARY KEY AUTOINCREMENT,
            match_id        INTEGER NOT NULL,
            action          TEXT NOT NULL,
            correct_customer TEXT,
            feedback_note   TEXT,
            created_at      TEXT NOT NULL DEFAULT (datetime('now','localtime')),
            FOREIGN KEY (match_id) REFERENCES match_history(id) ON DELETE CASCADE
         );

         CREATE INDEX IF NOT EXISTS idx_af_match  ON ai_feedback(match_id);
         CREATE INDEX IF NOT EXISTS idx_af_action ON ai_feedback(action);

         CREATE TABLE IF NOT EXISTS ai_logs (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            created_at  TEXT NOT NULL DEFAULT (datetime('now','localtime')),
            level       TEXT NOT NULL DEFAULT 'INFO',
            module      TEXT NOT NULL DEFAULT '',
            message     TEXT NOT NULL DEFAULT ''
         );

         CREATE INDEX IF NOT EXISTS idx_al_created ON ai_logs(created_at DESC);
         CREATE INDEX IF NOT EXISTS idx_al_level   ON ai_logs(level);",
    )
    .map_err(|e| format!("创建AI表失败: {}", e))?;

    // FTS5 virtual tables (ignore errors if already exist)
    let _ = conn.execute_batch(
        "CREATE VIRTUAL TABLE IF NOT EXISTS customer_aliases_fts USING fts5(
            alias, content='customer_aliases', content_rowid='id'
         );
         CREATE VIRTUAL TABLE IF NOT EXISTS summary_aliases_fts USING fts5(
            keyword, content='summary_aliases', content_rowid='id'
         );
         CREATE VIRTUAL TABLE IF NOT EXISTS match_history_fts USING fts5(
            bank_summary, bank_counterparty, content='match_history', content_rowid='id'
         );",
    );

    // FTS sync triggers
    let _ = conn.execute_batch(
        "CREATE TRIGGER IF NOT EXISTS ca_ai AFTER INSERT ON customer_aliases BEGIN
            INSERT INTO customer_aliases_fts(rowid, alias) VALUES (new.id, new.alias);
         END;
         CREATE TRIGGER IF NOT EXISTS ca_ad AFTER DELETE ON customer_aliases BEGIN
            INSERT INTO customer_aliases_fts(customer_aliases_fts, rowid, alias)
            VALUES ('delete', old.id, old.alias);
         END;
         CREATE TRIGGER IF NOT EXISTS ca_au AFTER UPDATE ON customer_aliases BEGIN
            INSERT INTO customer_aliases_fts(customer_aliases_fts, rowid, alias)
            VALUES ('delete', old.id, old.alias);
            INSERT INTO customer_aliases_fts(rowid, alias) VALUES (new.id, new.alias);
         END;

         CREATE TRIGGER IF NOT EXISTS sa_ai AFTER INSERT ON summary_aliases BEGIN
            INSERT INTO summary_aliases_fts(rowid, keyword) VALUES (new.id, new.keyword);
         END;
         CREATE TRIGGER IF NOT EXISTS sa_ad AFTER DELETE ON summary_aliases BEGIN
            INSERT INTO summary_aliases_fts(summary_aliases_fts, rowid, keyword)
            VALUES ('delete', old.id, old.keyword);
         END;
         CREATE TRIGGER IF NOT EXISTS sa_au AFTER UPDATE ON summary_aliases BEGIN
            INSERT INTO summary_aliases_fts(summary_aliases_fts, rowid, keyword)
            VALUES ('delete', old.id, old.keyword);
            INSERT INTO summary_aliases_fts(rowid, keyword) VALUES (new.id, new.keyword);
         END;

         CREATE TRIGGER IF NOT EXISTS mh_ai AFTER INSERT ON match_history BEGIN
            INSERT INTO match_history_fts(rowid, bank_summary, bank_counterparty)
            VALUES (new.id, new.bank_summary, new.bank_counterparty);
         END;
         CREATE TRIGGER IF NOT EXISTS mh_ad AFTER DELETE ON match_history BEGIN
            INSERT INTO match_history_fts(match_history_fts, rowid, bank_summary, bank_counterparty)
            VALUES ('delete', old.id, old.bank_summary, old.bank_counterparty);
         END;",
    );

    Ok(())
}

fn init_ai_db_once() {
    AI_DB_INIT.get_or_init(|| {
        let _ = ensure_ai_tables();
        true
    });
}

// ═══════════════════════════════════════════════════════
//  customer_aliases CRUD
// ═══════════════════════════════════════════════════════

pub fn query_customer_by_alias(alias: &str) -> Result<Vec<AliasEntry>, String> {
    init_ai_db_once();
    let conn = get_ai_conn()?;
    let mut stmt = conn
        .prepare(
            "SELECT id, customer, alias, alias_type, hit_count, last_hit_at, created_at
             FROM customer_aliases WHERE alias = ?1 ORDER BY hit_count DESC",
        )
        .map_err(|e| format!("{}", e))?;
    let rows = stmt
        .query_map(params![alias], |row| {
            Ok(AliasEntry {
                id: row.get(0)?,
                customer: row.get(1)?,
                alias: row.get(2)?,
                alias_type: row.get(3)?,
                hit_count: row.get(4)?,
                last_hit_at: row.get(5)?,
                created_at: row.get(6)?,
            })
        })
        .map_err(|e| format!("{}", e))?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn fts_search_customer_alias(prefix: &str) -> Result<Vec<AliasEntry>, String> {
    init_ai_db_once();
    let conn = get_ai_conn()?;
    let query = format!("{}*", prefix);
    let mut stmt = conn
        .prepare(
            "SELECT ca.id, ca.customer, ca.alias, ca.alias_type, ca.hit_count, ca.last_hit_at, ca.created_at
             FROM customer_aliases_fts fts
             JOIN customer_aliases ca ON ca.id = fts.rowid
             WHERE customer_aliases_fts MATCH ?1
             ORDER BY ca.hit_count DESC LIMIT 10",
        )
        .map_err(|e| format!("{}", e))?;
    let rows = stmt
        .query_map(params![query], |row| {
            Ok(AliasEntry {
                id: row.get(0)?,
                customer: row.get(1)?,
                alias: row.get(2)?,
                alias_type: row.get(3)?,
                hit_count: row.get(4)?,
                last_hit_at: row.get(5)?,
                created_at: row.get(6)?,
            })
        })
        .map_err(|e| format!("{}", e))?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn upsert_customer_alias(
    customer: &str,
    alias: &str,
    alias_type: &str,
) -> Result<(), String> {
    init_ai_db_once();
    let conn = get_ai_conn()?;
    conn.execute(
        "INSERT INTO customer_aliases (customer, alias, alias_type, hit_count, last_hit_at)
         VALUES (?1, ?2, ?3, 1, datetime('now','localtime'))
         ON CONFLICT(customer, alias) DO UPDATE SET
           hit_count = hit_count + 1,
           last_hit_at = datetime('now','localtime')",
        params![customer, alias, alias_type],
    )
    .map_err(|e| format!("{}", e))?;
    Ok(())
}

pub fn increment_alias_hit(customer: &str, alias: &str) -> Result<(), String> {
    init_ai_db_once();
    let conn = get_ai_conn()?;
    conn.execute(
        "UPDATE customer_aliases
         SET hit_count = hit_count + 1, last_hit_at = datetime('now','localtime')
         WHERE customer = ?1 AND alias = ?2",
        params![customer, alias],
    )
    .map_err(|e| format!("{}", e))?;
    Ok(())
}

pub fn delete_customer_alias(id: i64) -> Result<(), String> {
    init_ai_db_once();
    let conn = get_ai_conn()?;
    conn.execute("DELETE FROM customer_aliases WHERE id = ?1", params![id])
        .map_err(|e| format!("{}", e))?;
    Ok(())
}

pub fn list_customer_aliases(limit: i64) -> Result<Vec<AliasEntry>, String> {
    init_ai_db_once();
    let conn = get_ai_conn()?;
    let mut stmt = conn
        .prepare(
            "SELECT id, customer, alias, alias_type, hit_count, last_hit_at, created_at
             FROM customer_aliases ORDER BY hit_count DESC LIMIT ?1",
        )
        .map_err(|e| format!("{}", e))?;
    let rows = stmt
        .query_map(params![limit], |row| {
            Ok(AliasEntry {
                id: row.get(0)?,
                customer: row.get(1)?,
                alias: row.get(2)?,
                alias_type: row.get(3)?,
                hit_count: row.get(4)?,
                last_hit_at: row.get(5)?,
                created_at: row.get(6)?,
            })
        })
        .map_err(|e| format!("{}", e))?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

// ═══════════════════════════════════════════════════════
//  summary_aliases CRUD
// ═══════════════════════════════════════════════════════

pub fn query_summary_alias(keyword: &str) -> Result<Vec<SummaryAlias>, String> {
    init_ai_db_once();
    let conn = get_ai_conn()?;
    let mut stmt = conn
        .prepare(
            "SELECT id, keyword, customer, source, confidence, hit_count, miss_count, last_hit_at, created_at
             FROM summary_aliases WHERE keyword = ?1 ORDER BY hit_count DESC",
        )
        .map_err(|e| format!("{}", e))?;
    let rows = stmt
        .query_map(params![keyword], |row| {
            Ok(SummaryAlias {
                id: row.get(0)?,
                keyword: row.get(1)?,
                customer: row.get(2)?,
                source: row.get(3)?,
                confidence: row.get(4)?,
                hit_count: row.get(5)?,
                miss_count: row.get(6)?,
                last_hit_at: row.get(7)?,
                created_at: row.get(8)?,
            })
        })
        .map_err(|e| format!("{}", e))?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn fts_search_summary_alias(prefix: &str) -> Result<Vec<SummaryAlias>, String> {
    init_ai_db_once();
    let conn = get_ai_conn()?;
    let query = format!("{}*", prefix);
    let mut stmt = conn
        .prepare(
            "SELECT sa.id, sa.keyword, sa.customer, sa.source, sa.confidence, sa.hit_count, sa.miss_count, sa.last_hit_at, sa.created_at
             FROM summary_aliases_fts fts
             JOIN summary_aliases sa ON sa.id = fts.rowid
             WHERE summary_aliases_fts MATCH ?1
             ORDER BY sa.hit_count DESC LIMIT 10",
        )
        .map_err(|e| format!("{}", e))?;
    let rows = stmt
        .query_map(params![query], |row| {
            Ok(SummaryAlias {
                id: row.get(0)?,
                keyword: row.get(1)?,
                customer: row.get(2)?,
                source: row.get(3)?,
                confidence: row.get(4)?,
                hit_count: row.get(5)?,
                miss_count: row.get(6)?,
                last_hit_at: row.get(7)?,
                created_at: row.get(8)?,
            })
        })
        .map_err(|e| format!("{}", e))?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn upsert_summary_alias(
    keyword: &str,
    customer: &str,
    source: &str,
    confidence: f64,
) -> Result<(), String> {
    init_ai_db_once();
    let conn = get_ai_conn()?;
    conn.execute(
        "INSERT INTO summary_aliases (keyword, customer, source, confidence, hit_count, last_hit_at)
         VALUES (?1, ?2, ?3, ?4, 1, datetime('now','localtime'))
         ON CONFLICT(keyword, customer) DO UPDATE SET
           hit_count = hit_count + 1,
           confidence = MAX(confidence, ?4),
           last_hit_at = datetime('now','localtime')",
        params![keyword, customer, source, confidence],
    )
    .map_err(|e| format!("{}", e))?;
    Ok(())
}

pub fn increment_summary_hit(keyword: &str, customer: &str) -> Result<(), String> {
    init_ai_db_once();
    let conn = get_ai_conn()?;
    conn.execute(
        "UPDATE summary_aliases
         SET hit_count = hit_count + 1, last_hit_at = datetime('now','localtime')
         WHERE keyword = ?1 AND customer = ?2",
        params![keyword, customer],
    )
    .map_err(|e| format!("{}", e))?;
    Ok(())
}

// ═══════════════════════════════════════════════════════
//  match_history CRUD
// ═══════════════════════════════════════════════════════

pub fn insert_match_history(
    session_id: &str,
    bank_date: &str,
    bank_amount: f64,
    bank_direction: &str,
    bank_summary: &str,
    bank_counterparty: &str,
    book_date: Option<&str>,
    book_amount: Option<f64>,
    book_summary: Option<&str>,
    book_voucher: Option<&str>,
    book_counterparty: Option<&str>,
    match_type: &str,
    confidence: f64,
    score: i64,
    reasoning: &str,
    status: &str,
) -> Result<i64, String> {
    init_ai_db_once();
    let conn = get_ai_conn()?;
    conn.execute(
        "INSERT INTO match_history
         (session_id, bank_date, bank_amount, bank_direction, bank_summary, bank_counterparty,
          book_date, book_amount, book_summary, book_voucher, book_counterparty,
          match_type, confidence, score, reasoning, status)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
        params![
            session_id,
            bank_date,
            bank_amount,
            bank_direction,
            bank_summary,
            bank_counterparty,
            book_date,
            book_amount,
            book_summary,
            book_voucher,
            book_counterparty,
            match_type,
            confidence,
            score,
            reasoning,
            status,
        ],
    )
    .map_err(|e| format!("{}", e))?;
    Ok(conn.last_insert_rowid())
}

pub fn update_match_status(match_id: i64, status: &str) -> Result<(), String> {
    init_ai_db_once();
    let conn = get_ai_conn()?;
    conn.execute(
        "UPDATE match_history SET status = ?1 WHERE id = ?2",
        params![status, match_id],
    )
    .map_err(|e| format!("{}", e))?;
    Ok(())
}

pub fn fts_search_match_history(query: &str) -> Result<Vec<MatchHistoryRecord>, String> {
    init_ai_db_once();
    let conn = get_ai_conn()?;
    let search = format!("{}*", query);
    let mut stmt = conn
        .prepare(
            "SELECT mh.id, mh.session_id, mh.bank_date, mh.bank_amount, mh.bank_direction,
                    mh.bank_summary, mh.bank_counterparty, mh.book_date, mh.book_amount,
                    mh.book_summary, mh.book_voucher, mh.book_counterparty,
                    mh.match_type, mh.confidence, mh.score, mh.reasoning, mh.status, mh.created_at
             FROM match_history_fts fts
             JOIN match_history mh ON mh.id = fts.rowid
             WHERE match_history_fts MATCH ?1
             ORDER BY mh.created_at DESC LIMIT 20",
        )
        .map_err(|e| format!("{}", e))?;
    let rows = stmt
        .query_map(params![search], |row| {
            Ok(MatchHistoryRecord {
                id: row.get(0)?,
                session_id: row.get(1)?,
                bank_date: row.get(2)?,
                bank_amount: row.get(3)?,
                bank_direction: row.get(4)?,
                bank_summary: row.get(5)?,
                bank_counterparty: row.get(6)?,
                book_date: row.get(7)?,
                book_amount: row.get(8)?,
                book_summary: row.get(9)?,
                book_voucher: row.get(10)?,
                book_counterparty: row.get(11)?,
                match_type: row.get(12)?,
                confidence: row.get(13)?,
                score: row.get(14)?,
                reasoning: row.get(15)?,
                status: row.get(16)?,
                created_at: row.get(17)?,
            })
        })
        .map_err(|e| format!("{}", e))?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

/// 查询历史匹配：给定银行摘要，返回曾匹配过的客户
pub fn query_history_customer(bank_summary: &str) -> Result<Vec<(String, f64, i64)>, String> {
    init_ai_db_once();
    let conn = get_ai_conn()?;
    let mut stmt = conn
        .prepare(
            "SELECT book_counterparty, AVG(confidence) as avg_conf, COUNT(*) as cnt
             FROM match_history
             WHERE bank_summary = ?1
               AND status IN ('confirmed', 'auto')
               AND book_counterparty != ''
             GROUP BY book_counterparty
             ORDER BY cnt DESC, avg_conf DESC
             LIMIT 5",
        )
        .map_err(|e| format!("{}", e))?;
    let rows = stmt
        .query_map(params![bank_summary], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, f64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(|e| format!("{}", e))?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

// ═══════════════════════════════════════════════════════
//  ai_feedback CRUD
// ═══════════════════════════════════════════════════════

pub fn insert_feedback(
    match_id: i64,
    action: &str,
    correct_customer: Option<&str>,
    feedback_note: Option<&str>,
) -> Result<i64, String> {
    init_ai_db_once();
    let conn = get_ai_conn()?;
    conn.execute(
        "INSERT INTO ai_feedback (match_id, action, correct_customer, feedback_note)
         VALUES (?1, ?2, ?3, ?4)",
        params![match_id, action, correct_customer, feedback_note],
    )
    .map_err(|e| format!("{}", e))?;
    Ok(conn.last_insert_rowid())
}

// ═══════════════════════════════════════════════════════
//  统计
// ═══════════════════════════════════════════════════════

pub fn get_ai_stats() -> Result<serde_json::Value, String> {
    init_ai_db_once();
    let conn = get_ai_conn()?;

    let total_aliases: i64 = conn
        .query_row("SELECT COUNT(*) FROM customer_aliases", [], |r| r.get(0))
        .unwrap_or(0);
    let total_summary: i64 = conn
        .query_row("SELECT COUNT(*) FROM summary_aliases", [], |r| r.get(0))
        .unwrap_or(0);
    let total_history: i64 = conn
        .query_row("SELECT COUNT(*) FROM match_history", [], |r| r.get(0))
        .unwrap_or(0);
    let confirmed: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM match_history WHERE status='confirmed'",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let ai_rec: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM match_history WHERE match_type IN ('alias','semantic','combo_1n')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);

    Ok(serde_json::json!({
        "customer_aliases_count": total_aliases,
        "summary_aliases_count": total_summary,
        "match_history_count": total_history,
        "confirmed_count": confirmed,
        "ai_recommendation_count": ai_rec,
    }))
}

// ═══════════════════════════════════════════════════════
//  ai_logs CRUD
// ═══════════════════════════════════════════════════════

pub fn log(level: &str, module: &str, message: &str) {
    let _ = log_inner(level, module, message);
}

fn log_inner(level: &str, module: &str, message: &str) -> Result<(), String> {
    init_ai_db_once();
    let conn = get_ai_conn()?;
    conn.execute(
        "INSERT INTO ai_logs (level, module, message) VALUES (?1, ?2, ?3)",
        params![level, module, message],
    )
    .map_err(|e| format!("{}", e))?;
    Ok(())
}

pub fn get_logs(limit: i64) -> Result<Vec<LogEntry>, String> {
    init_ai_db_once();
    let conn = get_ai_conn()?;
    let mut stmt = conn
        .prepare(
            "SELECT id, created_at, level, module, message
             FROM ai_logs ORDER BY id DESC LIMIT ?1",
        )
        .map_err(|e| format!("{}", e))?;
    let rows = stmt
        .query_map(params![limit], |row| {
            Ok(LogEntry {
                id: row.get(0)?,
                created_at: row.get(1)?,
                level: row.get(2)?,
                module: row.get(3)?,
                message: row.get(4)?,
            })
        })
        .map_err(|e| format!("{}", e))?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}
