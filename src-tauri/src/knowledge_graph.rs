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

    #[test]
    fn test_store_extraction_pipeline() {
        let conn = test_conn();
        ensure_tables_in(&conn).unwrap();
        let result = crate::deepseek_client::ExtractionResult {
            entities: vec![
                crate::deepseek_client::ExtractedEntity { name: "南京大学".into(), etype: "Org".into() },
                crate::deepseek_client::ExtractedEntity { name: "12.5万元".into(), etype: "Amount".into() },
            ],
            relations: vec![crate::deepseek_client::ExtractedRelation {
                source: "南京大学".into(),
                target: "12.5万元".into(),
                rtype: "pays_to".into(),
            }],
        };
        let added = store_extraction(&conn, &result, "clipboard");
        assert_eq!(added, 2);
        let (n, e) = counts_in(&conn).unwrap();
        assert_eq!(n, 2);
        assert_eq!(e, 1);
    }

    #[test]
    fn test_regex_to_graph() {
        let conn = test_conn();
        ensure_tables_in(&conn).unwrap();
        let ents = crate::deepseek_client::extract_entities_regex("收到南京大学 12.5万元，2024年3月15日");
        assert!(!ents.is_empty());
        let result = crate::deepseek_client::ExtractionResult { entities: ents, relations: vec![] };
        store_extraction(&conn, &result, "clipboard");
        let (n, _) = counts_in(&conn).unwrap();
        assert!(n >= 1);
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
    let mut node_added = 0usize;
    let mut processed = 0usize;

    // 剪贴板：批量正则抽取（快、确定性，不逐条调 LLM，避免数百次 API 调用拖慢同步）
    for text in read_clipboard_texts()? {
        let result = crate::deepseek_client::ExtractionResult {
            entities: crate::deepseek_client::extract_entities_regex(&text),
            relations: vec![],
        };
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

fn xlsx_to_text(path: &std::path::Path) -> Result<String, String> {
    use calamine::Reader;
    let mut workbook = calamine::open_workbook_auto(path)
        .map_err(|e| format!("打开 xlsx 失败: {}", e))?;
    let mut parts = Vec::new();
    for sheet_name in workbook.sheet_names().to_vec() {
        if let Ok(range) = workbook.worksheet_range(&sheet_name) {
            for row in range.rows() {
                let cells: Vec<String> = row.iter().map(|c| c.to_string()).collect();
                if cells.iter().any(|c| !c.trim().is_empty()) {
                    parts.push(cells.join("\t"));
                }
            }
        }
    }
    Ok(parts.join("\n"))
}

fn docx_to_text(path: &std::path::Path) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("打开 docx 失败: {}", e))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("解压 docx 失败: {}", e))?;
    let mut xml = String::new();
    {
        let mut f = archive
            .by_name("word/document.xml")
            .map_err(|e| format!("读取 document.xml: {}", e))?;
        use std::io::Read;
        f.read_to_string(&mut xml).map_err(|e| e.to_string())?;
    }
    // 段落边界换行，再按字符状态机剥标签（保留标签间正文）
    let with_breaks = xml.replace("</w:p>", "\n");
    let mut out = String::new();
    let mut in_tag = false;
    for c in with_breaks.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    Ok(out)
}

fn is_allowed_ext(name: &str) -> bool {
    let l = name.to_lowercase();
    l.ends_with(".xlsx") || l.ends_with(".docx")
}

#[tauri::command]
pub async fn kg_import_files(paths: Vec<String>) -> Result<Vec<serde_json::Value>, String> {
    let conn = get_conn()?;
    let config = crate::deepseek_client::load_ai_config();
    let mut results = Vec::new();
    for p in paths {
        let path = std::path::PathBuf::from(&p);
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .to_string();
        if !is_allowed_ext(&name) {
            results.push(serde_json::json!({"file": name, "ok": false, "error": "不支持的文件类型"}));
            continue;
        }
        let text = if name.to_lowercase().ends_with(".xlsx") {
            xlsx_to_text(&path)
        } else {
            docx_to_text(&path)
        };
        match text {
            Err(e) => results.push(serde_json::json!({"file": name, "ok": false, "error": e})),
            Ok(t) => {
                let result = crate::deepseek_client::extract_entities_relations(&config, &t).await?;
                let added = store_extraction(&conn, &result, "file");
                results.push(serde_json::json!({"file": name, "ok": true, "chars": t.len(), "node_added": added}));
            }
        }
    }
    Ok(results)
}

#[tauri::command]
pub async fn kg_extract_text(text: String) -> Result<crate::deepseek_client::ExtractionResult, String> {
    let config = crate::deepseek_client::load_ai_config();
    crate::deepseek_client::extract_entities_relations(&config, &text).await
}

#[tauri::command]
pub async fn kg_add_extracted(payload: crate::deepseek_client::ExtractionResult) -> Result<serde_json::Value, String> {
    let conn = get_conn()?;
    let added = store_extraction(&conn, &payload, "paste");
    let (n, e) = counts_in(&conn)?;
    Ok(serde_json::json!({"node_added": added, "node_count": n, "edge_count": e}))
}

#[tauri::command]
pub async fn kg_search(query: String) -> Result<serde_json::Value, String> {
    let conn = get_conn()?;
    let nodes = list_nodes_in(&conn, &query)?;
    let mut out = Vec::new();
    for n in nodes {
        let edges = edges_of_in(&conn, &n.name)?;
        out.push(serde_json::json!({"node": n, "edges": edges}));
    }
    Ok(serde_json::json!(out))
}

#[tauri::command]
pub async fn kg_get_graph() -> Result<serde_json::Value, String> {
    let conn = get_conn()?;
    let nodes = list_nodes_in(&conn, "")?;
    let edges = all_edges_in(&conn)?;
    Ok(serde_json::json!({"nodes": nodes, "edges": edges}))
}
