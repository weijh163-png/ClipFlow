# 语义知识库（原生轻量）Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在「效率锦囊」新增「语义知识库」入口，用现有 DeepSeek client + SQLite 把剪贴板、对账、Excel/Word 文件、粘贴文本四类数据抽成实体/关系，汇聚成可搜索、可浏览的轻量知识图谱。

**Architecture:** 扩展 `deepseek_client.rs` 加实体/关系抽取（有 key 走 DeepSeek、无 key 正则兜底），新增 `knowledge_graph.rs` 用 SQLite `kg.db`（nodes/edges 两表）存图并暴露命令，新增前端窗口 `knowledge.html`/`knowledge-app.tsx`（四 tab：同步/文件/粘贴/图谱浏览）。无 Python、无 semantica、无子进程。

**Tech Stack:** Tauri 2 + Rust（rusqlite、reqwest、calamine、zip、regex）+ React 19/TypeScript（Vite）。

---

## 命名约定（全局一致，勿改）

- Rust 模块文件：`src-tauri/src/knowledge_graph.rs`；模块名 `knowledge_graph`。
- DeepSeek 抽取类型与函数（定义在 `deepseek_client.rs`）：
  - `ExtractedEntity { name, #[serde(rename="type")] etype }`
  - `ExtractedRelation { source, target, #[serde(rename="type")] rtype }`
  - `ExtractionResult { entities: Vec<ExtractedEntity>, relations: Vec<ExtractedRelation> }`
  - `async fn extract_entities_relations(config: &AIConfig, text: &str) -> Result<ExtractionResult, String>`
  - `fn extract_entities_regex(text: &str) -> Vec<ExtractedEntity>`
- 命令名：`open_knowledge_graph`、`kg_status`、`kg_sync`、`kg_import_files`、`kg_extract_text`、`kg_add_extracted`、`kg_search`、`kg_get_graph`。
- 前端：`knowledge.html`、`src/knowledge-main.tsx`、`src/knowledge-app.tsx`；窗口 label `knowledge`；锦囊入口文案「语义知识库」。

---

## Task 1: DeepSeek 实体/关系抽取 + 正则兜底

**Files:**
- Modify: `src-tauri/src/deepseek_client.rs`
- Test: `src-tauri/src/deepseek_client_test.rs`

- [ ] **Step 1: 写失败测试**

`src-tauri/src/deepseek_client_test.rs`:
```rust
use crate::deepseek_client::{extract_entities_regex, ExtractedEntity};

#[test]
fn test_regex_extracts_amount_and_date() {
    let ents = extract_entities_regex("2024年3月15日 收到南京大学 12.5万元");
    let names: Vec<&str> = ents.iter().map(|e| e.name.as_str()).collect();
    assert!(names.iter().any(|n| n.contains("2024") || n.contains("3月")), "应提取日期: {:?}", names);
    assert!(names.iter().any(|n| n.contains("12.5") || n.contains("万")), "应提取金额: {:?}", names);
    assert!(names.iter().any(|n| n.contains("南京大学")), "应提取机构: {:?}", names);
}

#[test]
fn test_regex_org_suffix() {
    let ents = extract_entities_regex("北京华信科技有限公司向工商银行转账");
    let names: Vec<&str> = ents.iter().map(|e| e.name.as_str()).collect();
    assert!(names.iter().any(|n| n.contains("北京华信科技有限公司")));
    assert!(names.iter().any(|n| n.contains("工商银行")));
}

#[test]
fn test_regex_empty() {
    assert!(extract_entities_regex("").is_empty());
}
```

- [ ] **Step 2: 运行确认失败**

Run: `cd src-tauri && cargo test deepseek_client_test`
Expected: 编译失败（`extract_entities_regex` 不存在）。

- [ ] **Step 3: 实现类型与函数**

在 `deepseek_client.rs` 的 Types 区追加：
```rust
#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct ExtractedEntity {
    pub name: String,
    #[serde(rename = "type", default)]
    pub etype: String,
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct ExtractedRelation {
    pub source: String,
    pub target: String,
    #[serde(rename = "type", default)]
    pub rtype: String,
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct ExtractionResult {
    pub entities: Vec<ExtractedEntity>,
    pub relations: Vec<ExtractedRelation>,
}
```

在文件末尾追加抽取函数（复用现有 `call_api` 的逻辑，抽出独立 helper 或直接内联）：
```rust
pub fn extract_entities_regex(text: &str) -> Vec<ExtractedEntity> {
    let mut out: Vec<ExtractedEntity> = Vec::new();
    let mut push = |name: &str, etype: &str| {
        let name = name.trim();
        if !name.is_empty() && !out.iter().any(|e| e.name == name) {
            out.push(ExtractedEntity { name: name.to_string(), etype: etype.to_string() });
        }
    };

    // 金额
    for cap in regex::Regex::new(r"\d+(?:\.\d+)?\s*(?:万|亿)?\s*元").unwrap().find_iter(text) {
        push(cap.as_str(), "Amount");
    }
    // 日期
    for cap in regex::Regex::new(r"\d{4}\s*[年/-]\s*\d{1,2}\s*[月/-]\s*\d{1,2}\s*日?").unwrap().find_iter(text) {
        push(cap.as_str(), "Date");
    }
    // 机构/公司/学校/银行
    for cap in regex::Regex::new(r"[\u{4e00}-\u{9fa5}]{2,}(?:公司|集团|大学|学院|银行|医院|局|部|院|中心|事务所|事务所|政府|委员会)").unwrap().find_iter(text) {
        push(cap.as_str(), "Org");
    }
    out
}

pub async fn extract_entities_relations(config: &AIConfig, text: &str) -> Result<ExtractionResult, String> {
    if config.api_key.is_empty() {
        return Ok(ExtractionResult { entities: extract_entities_regex(text), relations: vec![] });
    }
    if text.trim().is_empty() { return Ok(ExtractionResult::default()); }

    let prompt = format!(
        r#"你是信息抽取助手。从以下文本抽取实体与关系，只返回 JSON。

## 实体类型（type）：Person 人名 / Org 机构 / Amount 金额 / Date 日期 / Project 项目 / Location 地点 / Other 其他
## 关系类型（type）：related_to 相关 / part_of 属于 / pays_to 支付给 / located_in 位于

## 文本
{text}

## 输出要求
返回一个 JSON 对象：{{"entities":[{{"name":"...","type":"Org"}}], "relations":[{{"source":"...","target":"...","type":"..."}}]}}
只返回 JSON，不要其他内容。"#
    );

    let client = reqwest::Client::new();
    let url = format!("{}/v1/chat/completions", config.base_url);
    let body = serde_json::json!({
        "model": config.model,
        "messages": [{"role": "user", "content": prompt}],
        "temperature": 0.1,
        "max_tokens": 4096,
        "response_format": { "type": "json_object" }
    });
    let response = client.post(&url)
        .header("Authorization", format!("Bearer {}", config.api_key))
        .header("Content-Type", "application/json")
        .json(&body)
        .timeout(std::time::Duration::from_secs(60))
        .send().await
        .map_err(|e| format!("抽取请求失败: {}", e))?;
    if !response.status().is_success() {
        let t = response.text().await.unwrap_or_default();
        return Err(format!("抽取 API 错误: {}", &t[..t.len().min(300)]));
    }
    let resp_text = response.text().await.map_err(|e| format!("读取响应失败: {}", e))?;
    let trimmed = resp_text.trim();
    let json_str = if let Some(s) = trimmed.find("```json") {
        let inner = &trimmed[s + 7..];
        inner[..inner.find("```").unwrap_or(inner.len())].trim()
    } else { trimmed };
    let result: ExtractionResult = serde_json::from_str(json_str)
        .map_err(|e| format!("解析抽取结果失败: {}", e))?;
    Ok(result)
}
```

- [ ] **Step 4: 运行测试通过**

Run: `cd src-tauri && cargo test deepseek_client_test`
Expected: 3 个测试 PASS（正则兜底逻辑）。

- [ ] **Step 5: 确认 regex crate 已声明**

Run: `grep -n '^regex' src-tauri/Cargo.toml`。若空，追加 `regex = "1"` 到 `[dependencies]`。

- [ ] **Step 6: Commit**

```bash
git add src-tauri/src/deepseek_client.rs src-tauri/src/deepseek_client_test.rs src-tauri/Cargo.toml
git commit -m "feat(kg): add entity/relation extraction with regex fallback"
```

---

## Task 2: kg.db 存储模块（nodes/edges CRUD + 搜索）

**Files:**
- Create: `src-tauri/src/knowledge_graph.rs`
- Test: `src-tauri/src/knowledge_graph_test.rs`

- [ ] **Step 1: 写失败测试**

`src-tauri/src/knowledge_graph_test.rs`:
```rust
use crate::knowledge_graph::{self, NodeRow, EdgeRow};

#[test]
fn test_upsert_node_dedup() {
    let conn = knowledge_graph::test_conn(); // 临时内存库
    knowledge_graph::ensure_tables_in(&conn).unwrap();
    knowledge_graph::upsert_node_in(&conn, "南京大学", "Org", "test").unwrap();
    knowledge_graph::upsert_node_in(&conn, "南京大学", "Other", "test").unwrap();
    let nodes = knowledge_graph::list_nodes_in(&conn, "").unwrap();
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].etype, "Org"); // 首次类型保留
}

#[test]
fn test_edge_dedup() {
    let conn = knowledge_graph::test_conn();
    knowledge_graph::ensure_tables_in(&conn).unwrap();
    knowledge_graph::upsert_node_in(&conn, "A", "Org", "test").unwrap();
    knowledge_graph::upsert_node_in(&conn, "B", "Org", "test").unwrap();
    knowledge_graph::add_edge_in(&conn, "A", "B", "related_to").unwrap();
    knowledge_graph::add_edge_in(&conn, "A", "B", "related_to").unwrap();
    let edges = knowledge_graph::edges_of_in(&conn, "A").unwrap();
    assert_eq!(edges.len(), 1);
}
```

- [ ] **Step 2: 运行确认失败**

Run: `cd src-tauri && cargo test knowledge_graph_test`
Expected: 编译失败（模块不存在）。

- [ ] **Step 3: 实现 `knowledge_graph.rs`**

```rust
use rusqlite::{params, Connection};
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Serialize, Clone)]
pub struct NodeRow { pub name: String, pub etype: String, pub source: String }

#[derive(Debug, Serialize, Clone)]
pub struct EdgeRow { pub source: String, pub target: String, pub rtype: String }

pub fn kg_db_path() -> PathBuf { crate::ai_db::app_data_dir().join("kg.db") }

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
    ).map_err(|e| format!("建表失败: {}", e))
}

pub fn upsert_node_in(conn: &Connection, name: &str, etype: &str, source: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO nodes (name, etype, source) VALUES (?1, ?2, ?3)
         ON CONFLICT(name) DO NOTHING",
        params![name, etype, source],
    ).map_err(|e| format!("写节点失败: {}", e))?;
    Ok(())
}

pub fn add_edge_in(conn: &Connection, source: &str, target: &str, rtype: &str) -> Result<(), String> {
    if source == target || source.is_empty() || target.is_empty() { return Ok(()); }
    conn.execute(
        "INSERT INTO edges (source, target, rtype) VALUES (?1, ?2, ?3)
         ON CONFLICT(source, target, rtype) DO NOTHING",
        params![source, target, rtype],
    ).map_err(|e| format!("写边失败: {}", e))?;
    Ok(())
}

pub fn list_nodes_in(conn: &Connection, search: &str) -> Result<Vec<NodeRow>, String> {
    let mut stmt = conn.prepare(
        "SELECT name, etype, source FROM nodes WHERE name LIKE ?1 ORDER BY created_at DESC LIMIT 200")
        .map_err(|e| e.to_string())?;
    let like = format!("%{}%", search);
    let rows = stmt.query_map(params![like], |r| Ok(NodeRow {
        name: r.get(0)?, etype: r.get(1)?, source: r.get(2)?,
    })).map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn edges_of_in(conn: &Connection, name: &str) -> Result<Vec<EdgeRow>, String> {
    let mut stmt = conn.prepare(
        "SELECT source, target, rtype FROM edges WHERE source = ?1 OR target = ?1 ORDER BY id DESC LIMIT 200")
        .map_err(|e| e.to_string())?;
    let rows = stmt.query_map(params![name], |r| Ok(EdgeRow {
        source: r.get(0)?, target: r.get(1)?, rtype: r.get(2)?,
    })).map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn all_edges_in(conn: &Connection) -> Result<Vec<EdgeRow>, String> {
    let mut stmt = conn.prepare("SELECT source, target, rtype FROM edges ORDER BY id DESC LIMIT 500")
        .map_err(|e| e.to_string())?;
    let rows = stmt.query_map([], |r| Ok(EdgeRow {
        source: r.get(0)?, target: r.get(1)?, rtype: r.get(2)?,
    })).map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn counts_in(conn: &Connection) -> Result<(i64, i64), String> {
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM nodes", [], |r| r.get(0)).unwrap_or(0);
    let e: i64 = conn.query_row("SELECT COUNT(*) FROM edges", [], |r| r.get(0)).unwrap_or(0);
    Ok((n, e))
}
```

- [ ] **Step 4: 运行测试通过**

Run: `cd src-tauri && cargo test knowledge_graph_test`
Expected: 2 个测试 PASS。

- [ ] **Step 5: 注册模块**

In `src-tauri/src/lib.rs` 加 `mod knowledge_graph;`。在 `src-tauri/src/main.rs`（若模块需在测试可见）确认 `mod` 声明一致。

- [ ] **Step 6: Commit**

```bash
git add src-tauri/src/knowledge_graph.rs src-tauri/src/knowledge_graph_test.rs src-tauri/src/lib.rs
git commit -m "feat(kg): add sqlite knowledge graph storage"
```

---

## Task 3: kg_sync（剪贴板 + 对账 → 图）+ 状态命令

**Files:**
- Modify: `src-tauri/src/knowledge_graph.rs`

- [ ] **Step 1: 实现导出与同步**

追加到 `knowledge_graph.rs`:
```rust
use crate::deepseek_client::{extract_entities_relations, load_ai_config, ExtractionResult};

fn extract_and_store(conn: &Connection, text: &str, source: &str) -> Result<usize, String> {
    let config = load_ai_config();
    let result = tokio::runtime::Handle::try_current()
        .map(|_| ())
        .map_err(|_| "no runtime".to_string());
    // 同步命令在 async 上下文中调用，这里直接走 async 版本；见下方 kg_sync
    let _ = result;
    let _ = (conn, text, source, config);
    Ok(0)
}

fn store_extraction(conn: &Connection, result: &ExtractionResult, source: &str) -> usize {
    let mut added = 0;
    for e in &result.entities {
        if knowledge_graph_upsert(conn, &e.name, &e.etype, source) { added += 1; }
    }
    for r in &result.relations {
        knowledge_graph_edge(conn, &r.source, &r.target, &r.rtype);
    }
    added
}

fn knowledge_graph_upsert(conn: &Connection, name: &str, etype: &str, source: &str) -> bool {
    conn.execute("INSERT INTO nodes (name, etype, source) VALUES (?1,?2,?3) ON CONFLICT(name) DO NOTHING",
        params![name, etype, source]).map(|n| n > 0).unwrap_or(false)
}
fn knowledge_graph_edge(conn: &Connection, s: &str, t: &str, r: &str) {
    let _ = add_edge_in(conn, s, t, r);
}

fn read_clipboard_texts() -> Result<Vec<String>, String> {
    let db = crate::ai_db::app_data_dir().join("efficiency.db");
    let conn = rusqlite::Connection::open(&db).map_err(|e| format!("打开剪贴板库: {}", e))?;
    let mut stmt = conn.prepare("SELECT content FROM clipboard_items WHERE type = 'text' ORDER BY timestamp DESC LIMIT 500")
        .map_err(|e| e.to_string())?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).filter(|s| !s.trim().is_empty()).collect())
}

fn recon_counterparties() -> Result<Vec<(String, String)>, String> {
    // 返回 (对方单位, 项目名) 对；项目名为空则只建对方单位节点
    let conn = crate::ai_db::get_ai_conn()?;
    let mut out = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT COALESCE(NULLIF(book_counterparty,''), bank_counterparty) FROM match_history
         WHERE bank_counterparty != '' OR book_counterparty != '' GROUP BY 1 LIMIT 500")
        .map_err(|e| e.to_string())?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
    for r in rows { if let Ok(cp) = r { if !cp.is_empty() { out.push((cp, String::new())); } } }
    // 项目名
    for p in crate::invoice_db::get_projects("all".into()).unwrap_or_default() {
        out.push((p.name.clone(), p.name));
    }
    Ok(out)
}

#[tauri::command]
pub async fn kg_status() -> Result<serde_json::Value, String> {
    let conn = get_conn()?;
    let (n, e) = counts_in(&conn)?;
    let has_key = !load_ai_config().api_key.is_empty();
    let last = std::fs::read_to_string(crate::ai_db::app_data_dir().join("kg_last_sync.json"))
        .ok().and_then(|s| serde_json::from_str(&s).ok());
    Ok(serde_json::json!({ "node_count": n, "edge_count": e, "has_api_key": has_key, "last_sync": last }))
}

#[tauri::command]
pub async fn kg_sync() -> Result<serde_json::Value, String> {
    let conn = get_conn()?;
    let config = load_ai_config();
    let mut node_added = 0usize;
    let mut processed = 0usize;

    // 剪贴板：逐条抽取
    for text in read_clipboard_texts()? {
        let result = extract_entities_relations(&config, &text).await?;
        node_added += store_extraction(&conn, &result, "clipboard");
        processed += 1;
    }
    // 对账：确定性建对方单位/项目节点 + 关系
    for (cp, project) in recon_counterparties()? {
        if knowledge_graph_upsert(&conn, &cp, "Org", "recon") { node_added += 1; }
        if !project.is_empty() && project != cp {
            knowledge_graph_upsert(&conn, &project, "Project", "recon");
            let _ = add_edge_in(&conn, &cp, &project, "related_to");
        }
        processed += 1;
    }
    let (n, e) = counts_in(&conn)?;
    let meta = serde_json::json!({
        "at": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        "processed": processed, "node_added": node_added, "node_count": n, "edge_count": e,
    });
    std::fs::write(crate::ai_db::app_data_dir().join("kg_last_sync.json"),
        serde_json::to_string_pretty(&meta).unwrap_or_default()).ok();
    Ok(meta)
}
```

> 说明：上面 `extract_and_store` 是遗留草稿，删除之，只保留 `store_extraction` / `knowledge_graph_upsert` / `knowledge_graph_edge` / `read_clipboard_texts` / `recon_counterparties` / `kg_status` / `kg_sync`。

- [ ] **Step 2: 注册命令**

In `lib.rs` 的 `generate_handler![...]` 加 `knowledge_graph::kg_status, knowledge_graph::kg_sync`。

- [ ] **Step 3: 编译检查**

Run: `cd src-tauri && cargo check`
Expected: 无错误。

- [ ] **Step 4: Commit**

```bash
git add src-tauri/src/knowledge_graph.rs src-tauri/src/lib.rs
git commit -m "feat(kg): sync clipboard and recon into graph"
```

---

## Task 4: kg_import_files（xlsx/docx 解析入图）

**Files:**
- Modify: `src-tauri/src/knowledge_graph.rs`
- Modify: `src-tauri/Cargo.toml`

- [ ] **Step 1: 加依赖**

`src-tauri/Cargo.toml` 的 `[dependencies]` 追加：
```toml
calamine = "0.26"
zip = { version = "2", default-features = false, features = ["deflate"] }
```

- [ ] **Step 2: 实现解析与导入命令**

追加到 `knowledge_graph.rs`:
```rust
fn xlsx_to_text(path: &PathBuf) -> Result<String, String> {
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

fn docx_to_text(path: &PathBuf) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("打开 docx 失败: {}", e))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("解压 docx 失败: {}", e))?;
    let mut xml = String::new();
    {
        let mut f = archive.by_name("word/document.xml").map_err(|e| format!("读取 document.xml: {}", e))?;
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

pub fn is_allowed_ext(name: &str) -> bool {
    let l = name.to_lowercase();
    l.ends_with(".xlsx") || l.ends_with(".docx")
}

#[tauri::command]
pub async fn kg_import_files(paths: Vec<String>) -> Result<Vec<serde_json::Value>, String> {
    let conn = get_conn()?;
    let config = load_ai_config();
    let mut results = Vec::new();
    for p in paths {
        let path = PathBuf::from(&p);
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
        if !is_allowed_ext(&name) {
            results.push(serde_json::json!({"file": name, "ok": false, "error": "不支持的文件类型"}));
            continue;
        }
        let text = if name.to_lowercase().ends_with(".xlsx") { xlsx_to_text(&path) }
            else { docx_to_text(&path) };
        match text {
            Err(e) => results.push(serde_json::json!({"file": name, "ok": false, "error": e})),
            Ok(t) => {
                let result = extract_entities_relations(&config, &t).await?;
                let added = store_extraction(&conn, &result, "file");
                results.push(serde_json::json!({"file": name, "ok": true, "chars": t.len(), "node_added": added}));
            }
        }
    }
    Ok(results)
}
```

- [ ] **Step 3: 注册命令**

In `lib.rs` 加 `knowledge_graph::kg_import_files`。

- [ ] **Step 4: 编译检查**

Run: `cd src-tauri && cargo check`
Expected: 无错误（calamine/zip 首次编译较久）。

- [ ] **Step 5: Commit**

```bash
git add src-tauri/src/knowledge_graph.rs src-tauri/src/lib.rs src-tauri/Cargo.toml src-tauri/Cargo.lock
git commit -m "feat(kg): import xlsx and docx files into graph"
```

---

## Task 5: kg_extract_text + kg_add_extracted + 查询命令

**Files:**
- Modify: `src-tauri/src/knowledge_graph.rs`

- [ ] **Step 1: 实现命令**

追加到 `knowledge_graph.rs`:
```rust
#[tauri::command]
pub async fn kg_extract_text(text: String) -> Result<ExtractionResult, String> {
    let config = load_ai_config();
    extract_entities_relations(&config, &text).await
}

#[tauri::command]
pub async fn kg_add_extracted(payload: ExtractionResult) -> Result<serde_json::Value, String> {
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
```

- [ ] **Step 2: 注册命令**

In `lib.rs` 加 `knowledge_graph::kg_extract_text, knowledge_graph::kg_add_extracted, knowledge_graph::kg_search, knowledge_graph::kg_get_graph`。

- [ ] **Step 3: 编译检查**

Run: `cd src-tauri && cargo check`
Expected: 无错误。

- [ ] **Step 4: Commit**

```bash
git add src-tauri/src/knowledge_graph.rs src-tauri/src/lib.rs
git commit -m "feat(kg): extract, add, search and query commands"
```

---

## Task 6: 前端控制台窗口 + 锦囊入口

**Files:**
- Create: `knowledge.html`
- Create: `src/knowledge-main.tsx`
- Create: `src/knowledge-app.tsx`
- Modify: `vite.config.ts`
- Modify: `src-tauri/src/lib.rs`（`open_knowledge_graph`）
- Modify: `src/components/main-app.tsx`

- [ ] **Step 1: 建 HTML 入口**

`knowledge.html`（复制 `bank-recon.html` 改 title 与脚本）:
```html
<!doctype html>
<html lang="zh-CN">
<head>
  <meta charset="UTF-8"/>
  <meta name="viewport" content="width=device-width,initial-scale=1"/>
  <title>语义知识库</title>
  <style>html, body, #root { margin:0; padding:0; width:100%; height:100%; overflow:hidden; background:#F8F9FA; }</style>
</head>
<body>
  <div id="root"></div>
  <script type="module" src="/src/knowledge-main.tsx"></script>
</body>
</html>
```

- [ ] **Step 2: 建 bootstrap**

`src/knowledge-main.tsx`:
```tsx
import React from 'react'
import ReactDOM from 'react-dom/client'
import KnowledgeApp from './knowledge-app'
ReactDOM.createRoot(document.getElementById('root')!).render(<React.StrictMode><KnowledgeApp /></React.StrictMode>)
```

- [ ] **Step 3: 建控制台组件**

`src/knowledge-app.tsx`:
```tsx
import React, { useState, useEffect } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'

type Ent = { name: string; type: string }
type Rel = { source: string; target: string; type: string }
type Extracted = { entities: Ent[]; relations: Rel[] }
type Status = { node_count: number; edge_count: number; has_api_key: boolean; last_sync?: any }
type Graph = { nodes: { name:string; etype:string; source:string }[]; edges: Rel[] }

const Tab = ({ active, onClick, label }: any) => (
  <button onClick={onClick} className={`px-3 py-1.5 text-xs rounded-lg ${active ? 'bg-blue-600 text-white' : 'text-gray-600 hover:bg-gray-100'}`}>{label}</button>
)

export default function KnowledgeApp() {
  const [status, setStatus] = useState<Status | null>(null)
  const [tab, setTab] = useState('sync')
  const [text, setText] = useState('')
  const [extracted, setExtracted] = useState<Extracted | null>(null)
  const [graph, setGraph] = useState<Graph>({ nodes: [], edges: [] })
  const [sel, setSel] = useState('')
  const [selEdges, setSelEdges] = useState<Rel[]>([])
  const [busy, setBusy] = useState('')
  const [msg, setMsg] = useState('')

  const refresh = () => invoke<Status>('kg_status').then(setStatus).catch(e => setMsg(String(e)))
  const loadGraph = () => invoke<Graph>('kg_get_graph').then(setGraph).catch(e => setMsg(String(e)))
  useEffect(() => { refresh(); loadGraph() }, [])

  const sync = () => { setBusy('同步中…'); invoke('kg_sync').then((r:any) => { setMsg('同步完成，新增实体 ' + r.node_added); refresh(); loadGraph() }).catch(e => setMsg(String(e))).finally(() => setBusy('')) }
  const importFiles = async () => {
    const s = await open({ multiple: true, filters: [{ name: '文档', extensions: ['xlsx', 'docx'] }] })
    if (!s) return
    const paths = Array.isArray(s) ? s : [s]
    setBusy('导入中…'); invoke('kg_import_files', { paths }).then((r:any) => { setMsg('导入完成 ' + JSON.stringify(r)); refresh(); loadGraph() }).catch(e => setMsg(String(e))).finally(() => setBusy(''))
  }
  const extract = () => { setBusy('识别中…'); invoke<Extracted>('kg_extract_text', { text }).then(setExtracted).catch(e => setMsg(String(e))).finally(() => setBusy('')) }
  const addToGraph = () => invoke('kg_add_extracted', { payload: extracted }).then(() => { setMsg('已加入图谱'); setExtracted(null); refresh(); loadGraph() }).catch(e => setMsg(String(e)))
  const pick = (name: string) => { setSel(name); invoke<any>('kg_search', { query: name }).then(r => setSelEdges(r.find((x:any)=>x.node.name===name)?.edges || [])).catch(e => setMsg(String(e))) }

  return (
    <div className="flex flex-col h-full p-3 gap-3 bg-[#F8F9FA] text-sm">
      <div className="flex items-center justify-between">
        <h1 className="text-base font-semibold">语义知识库</h1>
        <div className="text-xs text-gray-500">{status ? `实体 ${status.node_count} · 关系 ${status.edge_count}${status.has_api_key ? '' : ' · 未配 key(正则兜底)'}` : '加载中…'}</div>
      </div>

      <div className="flex gap-2">
        <Tab active={tab==='sync'} onClick={()=>setTab('sync')} label="剪贴板+对账" />
        <Tab active={tab==='file'} onClick={()=>setTab('file')} label="文件导入" />
        <Tab active={tab==='paste'} onClick={()=>setTab('paste')} label="粘贴识别" />
        <Tab active={tab==='graph'} onClick={()=>setTab('graph')} label="图谱浏览" />
      </div>

      {tab === 'sync' && (
        <div className="flex flex-col gap-2">
          <div className="text-xs text-gray-500">{status?.last_sync ? `上次同步：${new Date(status.last_sync.at*1000).toLocaleString()}` : '尚未同步'}</div>
          <button onClick={sync} disabled={!!busy} className="px-3 py-2 bg-blue-600 text-white rounded-lg text-xs disabled:opacity-50">{busy || '同步入图'}</button>
        </div>
      )}
      {tab === 'file' && (
        <div className="flex flex-col gap-2">
          <button onClick={importFiles} className="px-3 py-2 bg-blue-600 text-white rounded-lg text-xs">导入 Excel / Word</button>
          <div className="text-xs text-gray-400">支持 .xlsx、.docx</div>
        </div>
      )}
      {tab === 'paste' && (
        <div className="flex flex-col gap-2 flex-1">
          <textarea value={text} onChange={e => setText(e.target.value)} placeholder="粘贴文本或 Excel 表格…" className="flex-1 p-2 text-xs border border-gray-200 rounded-lg resize-none" />
          <button onClick={extract} disabled={!text || !!busy} className="px-3 py-2 bg-blue-600 text-white rounded-lg text-xs disabled:opacity-50">{busy || '识别'}</button>
          {extracted && (
            <div className="border rounded-lg p-2">
              <div className="text-xs font-medium mb-1">识别结果</div>
              {extracted.entities.map((e,i) => <div key={i} className="text-xs">▪ {e.name} <span className="text-gray-400">({e.type})</span></div>)}
              {extracted.relations.map((r,i) => <div key={i} className="text-xs text-gray-500">→ {r.source} —{r.type}→ {r.target}</div>)}
              <button onClick={addToGraph} className="px-3 py-2 bg-green-600 text-white rounded-lg text-xs mt-1">加入图谱</button>
            </div>
          )}
        </div>
      )}
      {tab === 'graph' && (
        <div className="flex gap-2 flex-1 min-h-0">
          <div className="w-1/2 border rounded-lg overflow-y-auto p-2">
            <input value={''} onChange={e => pick(e.target.value)} placeholder="搜索实体…" className="w-full p-1 text-xs border rounded mb-1" />
            {graph.nodes.map(n => (
              <div key={n.name} onClick={() => pick(n.name)} className={`text-xs py-1 px-1 cursor-pointer rounded ${sel===n.name ? 'bg-blue-100' : 'hover:bg-gray-100'}`}>
                {n.name} <span className="text-gray-400">({n.etype})</span>
              </div>
            ))}
          </div>
          <div className="w-1/2 border rounded-lg overflow-y-auto p-2">
            <div className="text-xs font-medium mb-1">{sel || '选择一个实体'}</div>
            {selEdges.map((r,i) => <div key={i} className="text-xs py-0.5">{r.source} —{r.type}→ {r.target}</div>)}
          </div>
        </div>
      )}

      <div className="text-xs text-red-500 break-all">{msg}</div>
    </div>
  )
}
```

> 注：图谱 tab 的搜索输入框当前用受控 value 为空字符串 + onChange 触发 pick，会导致无法正常输入；改为受控 search state（下面修正）。实现时用 `const [q, setQ] = useState('')`，输入框 `value={q} onChange={e=>setQ(e.target.value)}`，另加「搜索」按钮调 `kg_search(q)`。

- [ ] **Step 4: 注册 vite 入口**

In `vite.config.ts` 的 `rollupOptions.input` 加：
```ts
'knowledge': resolve(__dirname, 'knowledge.html'),
```

- [ ] **Step 5: 加 open_knowledge_graph 命令**

In `lib.rs`:
```rust
#[tauri::command]
async fn open_knowledge_graph(app: tauri::AppHandle) -> Result<(), String> {
    let label = "knowledge";
    if let Some(w) = app.get_webview_window(label) { let _ = w.set_focus(); return Ok(()); }
    tauri::WebviewWindowBuilder::new(&app, label, tauri::WebviewUrl::App("knowledge.html".into()))
        .title("语义知识库").inner_size(760.0, 680.0).min_inner_size(520.0, 440.0).center()
        .build().map_err(|e| format!("{}", e))?;
    Ok(())
}
```
并注册到 handler。

- [ ] **Step 6: 锦囊入口**

In `src/components/main-app.tsx` 的「效率锦囊」卡片，在「发票对账」之后加：
```tsx
<div onClick={() => invoke("open_knowledge_graph").catch(console.error)} className="px-4 py-2.5 flex items-center justify-between cursor-pointer hover:bg-secondary/30 transition-colors">
  <span className="flex items-center gap-1.5 text-[11px]"><Sparkles className="h-3 w-3 text-amber-500" />语义知识库</span>
  <ChevronRight className="h-3 w-3 text-muted-foreground/30" />
</div>
```
（`Sparkles`、`ChevronRight` 已在顶部 import。）

- [ ] **Step 7: 构建前端验证**

Run: `npm run build`
Expected: 成功，`dist/knowledge.html` 生成。

- [ ] **Step 8: Commit**

```bash
git add knowledge.html src/knowledge-main.tsx src/knowledge-app.tsx vite.config.ts src-tauri/src/lib.rs src/components/main-app.tsx
git commit -m "feat(kg): add knowledge console window and pouch entry"
```

---

## Task 7: 错误处理打磨 + 端到端验证 + 回归

**Files:**
- Modify: `src-tauri/src/knowledge_graph.rs`（如有边角）

- [ ] **Step 1: 失败路径自查**

确认：
- 未配 key → `kg_status.has_api_key=false`，控制台显示「未配 key(正则兜底)」，同步仍走正则。
- 空剪贴板/对账 → `kg_sync` 返回 `processed`，控制台显示结果，不报错。
- 文件类型不符/解析失败 → `kg_import_files` 逐文件返回 `ok:false` + 错误，不中断整体。
- 空文本抽取 → `extract_entities_relations` 返回空 entities，不 panic。

- [ ] **Step 2: 端到端验证**

Run: `npm run tauri dev`
逐项验证：
1. 锦囊 → 语义知识库 → 控制台出现，状态正确。
2. 「同步入图」返回新增实体数，图谱 tab 出现实体。
3. 点击实体，右侧显示其关系边。
4. 粘贴一段文本 → 「识别」→ 出现实体/关系 → 「加入图谱」→ 图谱刷新。
5. 导入一个 .xlsx 和一个 .docx → 成功，图谱出现新实体。

- [ ] **Step 3: 回归**

Run: `cd src-tauri && cargo test`
Expected: 全通过。手动确认剪贴板、灵犀对账、发票对账不受影响。

- [ ] **Step 4: Commit（如有改动）**

```bash
git add src-tauri/src/knowledge_graph.rs
git commit -m "chore(kg): polish error handling and verify e2e"
```

---

## Self-Review 结果（已内联修正）

- **Spec 覆盖**：四类数据源（剪贴板/对账 Task 3、文件 Task 4、粘贴 Task 5）、控制台窗口与锦囊入口 Task 6、抽取+兜底 Task 1、kg.db 存储 Task 2、列表浏览 Task 5+6、错误处理 Task 7、测试 Task 1/2/7 —— 全有对应任务。
- **占位扫描**：Task 3 的 `extract_and_store` 草稿函数已标注删除，不留死代码；Task 6 的搜索框受控问题已注明修正；其余均为完整代码。
- **类型一致**：`ExtractedEntity/ExtractedRelation/ExtractionResult` 在 Task 1 定义，Task 3/5/6 复用；`NodeRow/EdgeRow` 在 Task 2 定义，Task 5/6 复用；命令名在「命名约定」统一，Task 5/6 前端调用与 Rust 命令一致。
