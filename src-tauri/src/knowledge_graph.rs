use rusqlite::{params, Connection};
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Serialize, Clone)]
pub struct NodeRow {
    pub name: String,
    pub etype: String,
    pub source: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct EdgeRow {
    pub source: String,
    pub target: String,
    pub rtype: String,
}

pub fn kg_db_path() -> PathBuf {
    crate::ai_db::app_data_dir().join("kg.db")
}

pub fn test_conn() -> Connection {
    Connection::open_in_memory().expect("in-memory db")
}

pub fn get_conn() -> Result<Connection, String> {
    let conn = Connection::open(kg_db_path()).map_err(|e| format!("打开 kg.db: {}", e))?;
    conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL;")
        .map_err(|e| format!("kg.db 配置失败: {}", e))?;
    ensure_tables_in(&conn)?;
    Ok(conn)
}

pub fn ensure_tables_in(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS nodes (
            name TEXT PRIMARY KEY,
            etype TEXT NOT NULL DEFAULT '',
            source TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
         );
         CREATE TABLE IF NOT EXISTS edges (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            source TEXT NOT NULL,
            target TEXT NOT NULL,
            rtype TEXT NOT NULL DEFAULT 'related_to',
            created_at TEXT NOT NULL DEFAULT (datetime('now','localtime')),
            UNIQUE(source, target, rtype)
         );
         CREATE INDEX IF NOT EXISTS idx_edges_source ON edges(source);
         CREATE INDEX IF NOT EXISTS idx_edges_target ON edges(target);",
    )
    .map_err(|e| format!("建表失败: {}", e))
}

pub fn upsert_node_in(conn: &Connection, name: &str, etype: &str, source: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO nodes (name, etype, source) VALUES (?1, ?2, ?3)
         ON CONFLICT(name) DO NOTHING",
        params![name, etype, source],
    )
    .map_err(|e| format!("写节点失败: {}", e))?;
    Ok(())
}

pub fn add_edge_in(conn: &Connection, source: &str, target: &str, rtype: &str) -> Result<(), String> {
    if source == target || source.is_empty() || target.is_empty() {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO edges (source, target, rtype) VALUES (?1, ?2, ?3)
         ON CONFLICT(source, target, rtype) DO NOTHING",
        params![source, target, rtype],
    )
    .map_err(|e| format!("写边失败: {}", e))?;
    Ok(())
}

pub fn list_nodes_in(conn: &Connection, search: &str) -> Result<Vec<NodeRow>, String> {
    let mut stmt = conn
        .prepare("SELECT name, etype, source FROM nodes WHERE name LIKE ?1 ORDER BY created_at DESC LIMIT 200")
        .map_err(|e| e.to_string())?;
    let like = format!("%{}%", search);
    let rows = stmt
        .query_map(params![like], |r| {
            Ok(NodeRow {
                name: r.get(0)?,
                etype: r.get(1)?,
                source: r.get(2)?,
            })
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn edges_of_in(conn: &Connection, name: &str) -> Result<Vec<EdgeRow>, String> {
    let mut stmt = conn
        .prepare("SELECT source, target, rtype FROM edges WHERE source = ?1 OR target = ?1 ORDER BY id DESC LIMIT 200")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![name], |r| {
            Ok(EdgeRow {
                source: r.get(0)?,
                target: r.get(1)?,
                rtype: r.get(2)?,
            })
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn all_edges_in(conn: &Connection) -> Result<Vec<EdgeRow>, String> {
    let mut stmt = conn
        .prepare("SELECT source, target, rtype FROM edges ORDER BY id DESC LIMIT 500")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(EdgeRow {
                source: r.get(0)?,
                target: r.get(1)?,
                rtype: r.get(2)?,
            })
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn counts_in(conn: &Connection) -> Result<(i64, i64), String> {
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM nodes", [], |r| r.get(0)).unwrap_or(0);
    let e: i64 = conn.query_row("SELECT COUNT(*) FROM edges", [], |r| r.get(0)).unwrap_or(0);
    Ok((n, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_upsert_node_dedup() {
        let conn = test_conn();
        ensure_tables_in(&conn).unwrap();
        upsert_node_in(&conn, "南京大学", "Org", "test").unwrap();
        upsert_node_in(&conn, "南京大学", "Other", "test").unwrap();
        let nodes = list_nodes_in(&conn, "").unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].etype, "Org"); // 首次类型保留
    }

    #[test]
    fn test_edge_dedup() {
        let conn = test_conn();
        ensure_tables_in(&conn).unwrap();
        upsert_node_in(&conn, "A", "Org", "test").unwrap();
        upsert_node_in(&conn, "B", "Org", "test").unwrap();
        add_edge_in(&conn, "A", "B", "related_to").unwrap();
        add_edge_in(&conn, "A", "B", "related_to").unwrap();
        let edges = edges_of_in(&conn, "A").unwrap();
        assert_eq!(edges.len(), 1);
    }

    #[test]
    fn test_search_filter() {
        let conn = test_conn();
        ensure_tables_in(&conn).unwrap();
        upsert_node_in(&conn, "南京大学", "Org", "test").unwrap();
        upsert_node_in(&conn, "工商银行", "Org", "test").unwrap();
        assert_eq!(list_nodes_in(&conn, "南京").unwrap().len(), 1);
        assert_eq!(list_nodes_in(&conn, "").unwrap().len(), 2);
    }
}

// ─── 内部辅助：按名字去重计数 ───
fn upsert_count(conn: &Connection, name: &str, etype: &str, source: &str) -> bool {
    conn.execute(
        "INSERT INTO nodes (name, etype, source) VALUES (?1, ?2, ?3)
         ON CONFLICT(name) DO NOTHING",
        params![name, etype, source],
    )
    .map(|n| n > 0)
    .unwrap_or(false)
}

fn store_extraction(conn: &Connection, result: &crate::deepseek_client::ExtractionResult, source: &str) -> usize {
    let mut added = 0;
    for e in &result.entities {
        if upsert_count(conn, &e.name, &e.etype, source) { added += 1; }
    }
    for r in &result.relations {
        let _ = add_edge_in(conn, &r.source, &r.target, &r.rtype);
    }
    added
}

fn read_clipboard_texts() -> Result<Vec<String>, String> {
    let db = crate::ai_db::app_data_dir().join("efficiency.db");
    let conn = rusqlite::Connection::open(&db).map_err(|e| format!("打开剪贴板库: {}", e))?;
    let mut stmt = conn
        .prepare("SELECT content FROM clipboard_items WHERE type = 'text' ORDER BY timestamp DESC LIMIT 200")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).filter(|s| !s.trim().is_empty()).collect())
}

fn store_recon_nodes(conn: &Connection) -> Result<usize, String> {
    let mut added = 0usize;

    // 1) 灵犀对账：对方单位（book_counterparty 优先，否则 bank_counterparty）
    let aconn = crate::ai_db::get_ai_conn()?;
    {
        let mut stmt = aconn
            .prepare(
                "SELECT DISTINCT COALESCE(NULLIF(book_counterparty,''), bank_counterparty) AS cp
                 FROM match_history
                 WHERE COALESCE(NULLIF(book_counterparty,''), bank_counterparty) != ''
                 LIMIT 500",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
        for r in rows {
            if let Ok(cp) = r {
                if !cp.trim().is_empty() && upsert_count(conn, &cp, "Org", "recon") { added += 1; }
            }
        }
    }

    // 2) 发票：对方单位 + 项目
    for inv in crate::invoice_db::get_all_invoices("all".into()).unwrap_or_default() {
        if !inv.counterparty.trim().is_empty() && upsert_count(conn, &inv.counterparty, "Org", "recon") { added += 1; }
        if !inv.project_name.trim().is_empty() && upsert_count(conn, &inv.project_name, "Project", "recon") { added += 1; }
    }
    for p in crate::invoice_db::get_projects("all".into()).unwrap_or_default() {
        if !p.name.trim().is_empty() && upsert_count(conn, &p.name, "Project", "recon") { added += 1; }
    }

    Ok(added)
}

// ─── 命令 ───
#[tauri::command]
pub async fn kg_status() -> Result<serde_json::Value, String> {
    let conn = get_conn()?;
    let (n, e) = counts_in(&conn)?;
    let has_key = !crate::deepseek_client::load_ai_config().api_key.is_empty();
    let last = std::fs::read_to_string(crate::ai_db::app_data_dir().join("kg_last_sync.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
    Ok(serde_json::json!({
        "node_count": n,
        "edge_count": e,
        "has_api_key": has_key,
        "last_sync": last,
    }))
}

#[tauri::command]
pub async fn kg_sync() -> Result<serde_json::Value, String> {
    let conn = get_conn()?;
    let config = crate::deepseek_client::load_ai_config();
    let mut node_added = 0usize;
    let mut processed = 0usize;

    // 剪贴板：逐条抽取（无 key 时正则兜底，有 key 时走 DeepSeek）
    for text in read_clipboard_texts()? {
        let result = crate::deepseek_client::extract_entities_relations(&config, &text).await?;
        node_added += store_extraction(&conn, &result, "clipboard");
        processed += 1;
    }

    // 对账：确定性建节点
    node_added += store_recon_nodes(&conn)?;
    processed += 1;

    let (n, e) = counts_in(&conn)?;
    let meta = serde_json::json!({
        "at": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        "processed": processed,
        "node_added": node_added,
        "node_count": n,
        "edge_count": e,
    });
    std::fs::write(
        crate::ai_db::app_data_dir().join("kg_last_sync.json"),
        serde_json::to_string_pretty(&meta).unwrap_or_default(),
    )
    .ok();
    Ok(meta)
}
