# 语义知识库（嵌入 Semantica）Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在「效率锦囊」新增「语义知识库」入口，用本机 Python 运行 Semantica 本体，把剪贴板历史、对账数据、导入的 Excel/Word 文件、以及粘贴文本四类数据汇聚成一张可浏览、可溯源的知识图谱。

**Architecture:** 新增 Rust 模块 `semantica.rs`（Python 检测/安装、子进程管理、数据导出、命令入口）+ Python 桥脚本 `semantica_bridge.py`（抽取/建图/落盘，经 `include_str!` 内嵌到二进制）+ 新前端窗口 `semantica.html`/`semantica-app.tsx`（控制台，四个数据源 tab）。数据导出为 JSON → 桥脚本用 Semantica 库 API 建图并写 `graph.json` → `semantica-explorer` 在浏览器可视化。

**Tech Stack:** Tauri 2 + Rust（rusqlite、reqwest、serde、子进程）+ React 19/TypeScript（Vite）+ Python 3.11+（semantica、openpyxl）+ DeepSeek（可选 LLM 抽取）。

---

## 关键约定与依赖顺序

- 本计划的任务必须**按顺序**执行：Task 1（spike）确认 Semantica 的确切调用方式后，Task 2–8 的代码才是最终版。Task 1 的产出是一段「桥接要点」笔记，后续任务里所有标 `⚠️ spike` 的位置都按它落地。
- 桥脚本通过 Rust 的 `include_str!` 内嵌到二进制，运行时写到 `%APPDATA%/com.xiaomishu.efficiency-tools/semantica/semantica_bridge.py`，避免 Tauri resource 打包配置差异。
- 剪贴板数据在 `efficiency.db`（路径 `crate::ai_db::app_data_dir().join("efficiency.db")`），表 `clipboard_items` 与 `src/lib/db.ts` 同 schema。
- 对账数据：`ai_db.rs` 的 `match_history` 表 + `invoice_db.rs` 的 `get_all_invoices` / `get_all_bank_transactions` / `get_match_results` / `get_projects`。

---

## Task 1: Spike — 确认 Semantica 运行时调用方式

**Files:**
- 无源码产出；产出写入 `docs/superpowers/specs/2026-08-17-semantica-knowledge-graph-design.md` 第 10 节作为结论。

- [ ] **Step 1: 检查本机 Python**

Run: `python --version`
Expected: `Python 3.11.x`（或更高）。若报错，则本机无 Python，后续 `install_semantica` 需先引导装 Python。

- [ ] **Step 2: 安装 semantica**

Run:
```bash
pip install "semantica[explorer]"
```
Expected: 安装成功，`semantica doctor` 显示 `python / semantica / faiss vector store / Config file` 全部 `pass`。

- [ ] **Step 3: 确认服务与可视化入口**

Run（两条都试，记录哪条能出界面）:
```bash
python -m semantica.server
semantica-explorer --graph /tmp/probe_graph.json
```
Expected: 记录「哪个命令在 8000 端口提供界面」「健康检查端点是什么」（如 `GET /health` 或 `/api/...`），以及 `server` 和 `explorer` 是否冲突端口。**这是 `semantica.rs::ensure_server` 的命令与健康检查 URL 的唯一依据。**

- [ ] **Step 4: 确认库 API：建图 + 抽取 + 落盘**

在一个临时 Python 脚本里验证以下三条，记录确切函数名与参数：
```python
from semantica.context import ContextGraph
from semantica.ingest import FileIngestor

g = ContextGraph(advanced_analytics=True)
g.add_node("n1", "Organization", name="Acme")
g.add_edge("n1", "n2", edge_type="related_to")
# 1) 抽取：NER / 关系抽取的确切 import 与函数签名
# 2) 落盘：graph.to_dict() → json.dump 后能否被 semantica-explorer --graph 读取
# 3) docx/xlsx 摄取：FileIngestor 是否支持 .xlsx；.xlsx 是否需 openpyxl 自读
```
Expected: 记录「抽取 API 名」「图 JSON 格式能否被 explorer 读」「xlsx 需不需要自己解析」。**这三条是 `semantica_bridge.py` 三个子命令的唯一依据。**

- [ ] **Step 5: 确认 DeepSeek 环境变量名**

对照 Semantica / LiteLLM 文档，确认 OpenAI 兼容端点用哪几个环境变量（`OPENAI_API_KEY`、`OPENAI_BASE_URL`、模型名）。记录到「桥接要点」。

- [ ] **Step 6: 提交「桥接要点」**

把第 3/4/5 步结论写回设计文档第 10 节，提交：
```bash
git add docs/superpowers/specs/2026-08-17-semantica-knowledge-graph-design.md
git commit -m "docs: record semantica runtime spike findings"
```

---

## Task 2: Rust 模块骨架 + Python/semantica 检测 + status 命令

**Files:**
- Create: `src-tauri/resources/semantica_bridge.py`（先放空占位，Task 3 填）
- Create: `src-tauri/src/semantica.rs`
- Modify: `src-tauri/src/lib.rs`（`mod semantica;` + 注册命令）

- [ ] **Step 1: 写失败测试**

Create `src-tauri/src/semantica_test.rs`:
```rust
// 仅在未装 Python 的机器上这些断言语义不同；测试聚焦纯函数与目录
use crate::semantica;

#[test]
fn test_ensure_dirs_creates_expected_layout() {
    let dir = semantica::semantica_dir_for_test();
    // 用临时目录，避免污染真实 APPDATA
    std::fs::remove_dir_all(&dir).ok();
    semantica::ensure_dirs_in(&dir).unwrap();
    assert!(dir.join("export").exists());
    assert!(dir.join("import").exists());
    assert!(dir.join("semantica_bridge.py").exists());
}

#[test]
fn test_sanitize_filename() {
    assert_eq!(semantica::sanitize_filename("a/b\\c.xlsx"), "a_b_c.xlsx");
    assert_eq!(semantica::sanitize_filename("票据 2024.xlsx"), "票据 2024.xlsx");
}

#[test]
fn test_is_allowed_ext() {
    assert!(semantica::is_allowed_ext("a.xlsx"));
    assert!(semantica::is_allowed_ext("a.docx"));
    assert!(!semantica::is_allowed_ext("a.pdf"));
}
```

- [ ] **Step 2: 运行测试确认失败**

Run: `cd src-tauri && cargo test semantica_test`
Expected: 编译失败（`semantica` 模块不存在）。

- [ ] **Step 3: 实现 `semantica.rs` 骨架**

```rust
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

const BRIDGE_PY: &str = include_str!("../resources/semantica_bridge.py");

static SERVER_CHILD: Mutex<Option<Child>> = Mutex::new(None);

pub fn semantica_dir() -> PathBuf { crate::ai_db::app_data_dir().join("semantica") }
pub fn export_dir() -> PathBuf { semantica_dir().join("export") }
pub fn import_dir() -> PathBuf { semantica_dir().join("import") }
pub fn bridge_path() -> PathBuf { semantica_dir().join("semantica_bridge.py") }
pub fn graph_path() -> PathBuf { semantica_dir().join("graph.json") }

pub fn ensure_dirs_in(dir: &PathBuf) -> Result<(), String> {
    for sub in ["", "export", "import"] {
        let d = dir.join(sub);
        std::fs::create_dir_all(&d).map_err(|e| format!("创建目录失败: {}", e))?;
    }
    std::fs::write(dir.join("semantica_bridge.py"), BRIDGE_PY)
        .map_err(|e| format!("写入桥脚本失败: {}", e))?;
    Ok(())
}

pub fn ensure_dirs() -> Result<(), String> { ensure_dirs_in(&semantica_dir()) }

pub fn sanitize_filename(name: &str) -> String {
    name.chars().map(|c| if c == '/' || c == '\\' || c == ':' { '_' } else { c }).collect()
}

pub fn is_allowed_ext(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.ends_with(".xlsx") || lower.ends_with(".docx")
}

fn run_python(args: &[&str]) -> Result<String, String> {
    let out = Command::new("python")
        .args(args)
        .output()
        .map_err(|e| format!("未找到 Python: {}", e))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub fn python_version() -> Option<String> { run_python(&["--version"]).ok() }
pub fn semantica_version() -> Option<String> {
    run_python(&["-c", "import semantica; print(semantica.__version__)"]).ok()
}

#[derive(Debug, Serialize, Clone)]
pub struct SemanticaStatus {
    pub python_installed: bool,
    pub python_version: Option<String>,
    pub semantica_installed: bool,
    pub semantica_version: Option<String>,
    pub server_running: bool,
    pub explorer_url: String,
    pub last_sync: Option<serde_json::Value>,
}

#[tauri::command]
pub async fn semantica_status() -> Result<SemanticaStatus, String> {
    let py = python_version();
    let sv = semantica_version();
    let running = SERVER_CHILD.lock().map(|g| g.is_some()).unwrap_or(false);
    let last = std::fs::read_to_string(semantica_dir().join("last_sync.json"))
        .ok().and_then(|s| serde_json::from_str(&s).ok());
    Ok(SemanticaStatus {
        python_installed: py.is_some(),
        python_version: py,
        semantica_installed: sv.is_some(),
        semantica_version: sv,
        server_running: running,
        explorer_url: "http://127.0.0.1:8000".into(),
        last_sync: last,
    })
}
```

- [ ] **Step 4: 注册模块与命令**

In `src-tauri/src/lib.rs`, add `mod semantica;` near other `mod` lines, and add `semantica::semantica_status` to `generate_handler![...]`.

- [ ] **Step 5: 运行测试通过**

Run: `cd src-tauri && cargo test semantica_test`
Expected: 3 个测试全 PASS。

- [ ] **Step 6: Commit**

```bash
git add src-tauri/src/semantica.rs src-tauri/src/semantica_test.rs src-tauri/src/lib.rs src-tauri/resources/semantica_bridge.py
git commit -m "feat(semantica): add module skeleton with python detection and status"
```

---

## Task 3: Python 桥脚本（extract / import / import-file）

**Files:**
- Modify: `src-tauri/resources/semantica_bridge.py`（从占位填完整）
- Create: `src-tauri/resources/test_bridge.py`（冒烟测试，不进二进制）

> 本任务的 semantica 调用名严格按 Task 1 的「桥接要点」落地；下列代码以 Task 1 预期结论为基准，若 spike 结果不同，只改对应 import 与函数名，不改结构。

- [ ] **Step 1: 写桥脚本**

`src-tauri/resources/semantica_bridge.py`:
```python
#!/usr/bin/env python3
"""小秘书 → Semantica 桥脚本。

子命令:
  extract   从 stdin 读文本，输出 {"entities":[...], "relations":[...]}
  import    读导出的剪贴板/对账 JSON，建图落盘 graph.json
  import-file  摄取一个 .docx/.xlsx 文件入图
  add       把确认的实体/关系追加进 graph.json
"""
import argparse, json, sys, os
from pathlib import Path

# ⚠️ spike: 以下三行 import 名以 Task 1 结论为准
from semantica.context import ContextGraph
from semantica.semantic_extract import extract_entities, extract_relations  # 占位，spike 确认

def load_graph(path):
    if Path(path).exists():
        with open(path, "r", encoding="utf-8") as f:
            d = json.load(f)
            nodes = {n["id"]: n for n in d.get("nodes", [])}
            edges = d.get("edges", [])
            return nodes, edges
    return {}, []

def save_graph(path, nodes, edges):
    with open(path, "w", encoding="utf-8") as f:
        json.dump({"nodes": list(nodes.values()), "edges": edges}, f, ensure_ascii=False, indent=2)

def add_entity(nodes, name, etype):
    nid = name
    if nid not in nodes:
        nodes[nid] = {"id": nid, "type": etype, "content": name}

def cmd_extract(args):
    text = sys.stdin.read()
    # ⚠️ spike: 抽取 API 确认后替换为真实调用；无 LLM 时回退到简单规则
    entities = extract_entities(text) or []
    relations = extract_relations(text) or []
    print(json.dumps({"entities": entities, "relations": relations}, ensure_ascii=False))

def cmd_import(args):
    nodes, edges = load_graph(args.out)
    with open(args.clipboard, encoding="utf-8") as f:
        for it in json.load(f):
            if it.get("type") == "text" and it.get("content"):
                add_entity(nodes, it["content"][:80], "ClipboardItem")
    if args.recon:
        with open(args.recon, encoding="utf-8") as f:
            recon = json.load(f)
        for m in recon.get("matches", []):
            cp = m.get("bank_counterparty") or m.get("book_counterparty") or ""
            if cp:
                add_entity(nodes, cp, "Counterparty")
        for inv in recon.get("invoices", []):
            if inv.get("counterparty"):
                add_entity(nodes, inv["counterparty"], "Counterparty")
    save_graph(args.out, nodes, edges)
    print(json.dumps({"nodes": len(nodes), "edges": len(edges)}))

def cmd_import_file(args):
    nodes, edges = load_graph(args.out)
    p = Path(args.path)
    if p.suffix.lower() == ".docx":
        from semantica.ingest import FileIngestor
        docs = FileIngestor().ingest_directory(str(p.parent), recursive=False)
        text = "\n".join(getattr(d, "text", str(d)) for d in docs)
    elif p.suffix.lower() == ".xlsx":
        import openpyxl
        wb = openpyxl.load_workbook(p, read_only=True, data_only=True)
        rows = []
        for ws in wb.worksheets:
            for r in ws.iter_rows(values_only=True):
                rows.append("\t".join("" if c is None else str(c) for c in r))
        text = "\n".join(rows)
    else:
        raise SystemExit("unsupported file type")
    add_entity(nodes, p.stem, "Document")
    save_graph(args.out, nodes, edges)
    print(json.dumps({"file": p.name, "chars": len(text), "nodes": len(nodes)}))

def cmd_add(args):
    nodes, edges = load_graph(args.out)
    payload = json.loads(sys.stdin.read())
    for e in payload.get("entities", []):
        add_entity(nodes, e.get("name"), e.get("type", "Entity"))
    for r in payload.get("relations", []):
        edges.append({"source": r.get("source"), "target": r.get("target"), "type": r.get("type", "related_to")})
    save_graph(args.out, nodes, edges)
    print(json.dumps({"nodes": len(nodes), "edges": len(edges)}))

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=str(Path.home()/".semantica" if False else "graph.json"))
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("extract").set_defaults(fn=cmd_extract)
    sp = sub.add_parser("import"); sp.add_argument("--clipboard", required=True); sp.add_argument("--recon", required=False); sp.set_defaults(fn=cmd_import)
    fp = sub.add_parser("import-file"); fp.add_argument("--path", required=True); fp.set_defaults(fn=cmd_import_file)
    sub.add_parser("add").set_defaults(fn=cmd_add)
    args = ap.parse_args()
    args.fn(args)

if __name__ == "__main__":
    main()
```

- [ ] **Step 2: 写冒烟测试**

`src-tauri/resources/test_bridge.py`:
```python
import json, subprocess, sys, tempfile, os
from pathlib import Path

BRIDGE = Path(__file__).with_name("semantica_bridge.py")

def run(args, stdin=""):
    p = subprocess.run([sys.executable, str(BRIDGE), *args], input=stdin, capture_output=True, text=True)
    if p.returncode != 0:
        raise AssertionError(p.stderr)
    return p.stdout

def test_extract():
    out = run(["extract"], stdin="Acme 公司向 南京大学 支付了 120 万元")
    d = json.loads(out)
    assert "entities" in d and "relations" in d

def test_import_roundtrip():
    with tempfile.TemporaryDirectory() as td:
        clip = Path(td)/"c.json"; clip.write_text(json.dumps([{"type":"text","content":"合同 2024-001 甲方 南京大学"}]), encoding="utf-8")
        out = Path(td)/"graph.json"
        run(["import", "--clipboard", str(clip), "--out", str(out)])
        g = json.loads(out.read_text(encoding="utf-8"))
        assert len(g["nodes"]) >= 1

if __name__ == "__main__":
    test_extract(); test_import_roundtrip(); print("bridge smoke OK")
```

- [ ] **Step 3: 运行冒烟测试**

Run: `cd src-tauri/resources && python test_bridge.py`
Expected: `bridge smoke OK`。若因 Task 1 spike 尚未装 semantica，先完成 Task 1 再跑。

- [ ] **Step 4: Commit**

```bash
git add src-tauri/resources/semantica_bridge.py src-tauri/resources/test_bridge.py
git commit -m "feat(semantica): add python bridge for extract/import"
```

---

## Task 4: 数据导出 + sync_semantica_graph 命令

**Files:**
- Modify: `src-tauri/src/semantica.rs`

- [ ] **Step 1: 写导出函数与命令**

追加到 `semantica.rs`（在现有 `semantica_status` 之后）:
```rust
use std::io::Write;

fn export_clipboard() -> Result<Vec<serde_json::Value>, String> {
    let db = crate::ai_db::app_data_dir().join("efficiency.db");
    let conn = rusqlite::Connection::open(&db).map_err(|e| format!("打开剪贴板库: {}", e))?;
    let mut stmt = conn.prepare(
        "SELECT id, content, type, timestamp, pinned, file_path, file_name, file_size, smart_form
         FROM clipboard_items ORDER BY timestamp DESC LIMIT 1000")
        .map_err(|e| format!("查询剪贴板: {}", e))?;
    let rows = stmt.query_map([], |row| {
        Ok(serde_json::json!({
            "id": row.get::<_,String>(0)?,
            "content": row.get::<_,String>(1)?,
            "type": row.get::<_,String>(2)?,
            "timestamp": row.get::<_,i64>(3)?,
            "pinned": row.get::<_,i64>(4)? == 1,
            "file_path": row.get::<_,Option<String>>(5)?,
            "file_name": row.get::<_,Option<String>>(6)?,
            "file_size": row.get::<_,Option<i64>>(7)?,
            "smart_form": row.get::<_,Option<String>>(8)?,
        }))
    }).map_err(|e| format!("读取剪贴板行: {}", e))?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

fn export_recon() -> Result<serde_json::Value, String> {
    let conn = crate::ai_db::get_ai_conn()?;
    let mut matches = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT bank_date, bank_amount, bank_direction, bank_summary, bank_counterparty,
                    book_counterparty, book_summary, match_type, confidence, reasoning
             FROM match_history ORDER BY id DESC LIMIT 2000")
            .map_err(|e| format!("查询对账: {}", e))?;
        let rows = stmt.query_map([], |row| {
            Ok(serde_json::json!({
                "bank_date": row.get::<_,String>(0)?,
                "bank_amount": row.get::<_,f64>(1)?,
                "bank_direction": row.get::<_,String>(2)?,
                "bank_summary": row.get::<_,String>(3)?,
                "bank_counterparty": row.get::<_,String>(4)?,
                "book_counterparty": row.get::<_,Option<String>>(5)?,
                "book_summary": row.get::<_,Option<String>>(6)?,
                "match_type": row.get::<_,String>(7)?,
                "confidence": row.get::<_,f64>(8)?,
                "reasoning": row.get::<_,String>(9)?,
            }))
        }).map_err(|e| format!("读取对账行: {}", e))?;
        matches = rows.filter_map(|r| r.ok()).collect();
    }
    let invoices = crate::invoice_db::get_all_invoices("all".into())
        .unwrap_or_default().iter().map(|i| serde_json::json!({
            "date": i.date, "invoice_no": i.invoice_no, "counterparty": i.counterparty,
            "summary": i.summary, "amount": i.amount, "direction": i.direction,
        })).collect::<Vec<_>>();
    let bank_txns = crate::invoice_db::get_all_bank_transactions()
        .unwrap_or_default().iter().map(|t| serde_json::json!({
            "date": t.date, "amount": t.amount, "direction": t.direction,
            "counterparty": t.counterparty, "summary": t.summary,
        })).collect::<Vec<_>>();
    let invoice_matches = crate::invoice_db::get_match_results()
        .unwrap_or_default().iter().map(|m| serde_json::json!({
            "invoice_no": m.invoice_no, "counterparty": m.counterparty,
            "amount": m.amount, "match_type": m.match_type, "confidence": m.confidence,
        })).collect::<Vec<_>>();
    let projects = crate::invoice_db::get_projects("all".into())
        .unwrap_or_default().iter().map(|p| serde_json::json!({
            "name": p.name, "status": p.status, "accountant": p.accountant,
        })).collect::<Vec<_>>();
    Ok(serde_json::json!({
        "matches": matches, "invoices": invoices,
        "bank_transactions": bank_txns, "invoice_matches": invoice_matches,
        "projects": projects,
    }))
}

fn write_json(path: &PathBuf, value: &serde_json::Value) -> Result<(), String> {
    let mut f = std::fs::File::create(path).map_err(|e| format!("写文件: {}", e))?;
    f.write_all(serde_json::to_string(value).unwrap_or_default().as_bytes()).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sync_semantica_graph() -> Result<serde_json::Value, String> {
    if semantica_version().is_none() {
        return Err("semantica 未安装，请先在控制台点击「安装」".into());
    }
    let _ = ensure_dirs();
    let clip = export_clipboard()?;
    let recon = export_recon()?;
    write_json(&export_dir().join("clipboard.json"), &serde_json::json!(clip))?;
    write_json(&export_dir().join("recon.json"), &recon)?;
    let out = Command::new("python")
        .args(["semantica_bridge.py", "import",
               "--clipboard", "export/clipboard.json", "--recon", "export/recon.json",
               "--out", "graph.json"])
        .current_dir(semantica_dir())
        .output()
        .map_err(|e| format!("运行桥脚本失败: {}", e))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let counts: serde_json::Value = serde_json::from_str(
        String::from_utf8_lossy(&out.stdout).trim()).unwrap_or(serde_json::json!({}));
    let meta = serde_json::json!({
        "at": chrono::Local::now().to_rfc3339(),
        "clipboard_items": clip.len(),
        "counts": counts,
    });
    write_json(&semantica_dir().join("last_sync.json"), &meta)?;
    Ok(meta)
}
```

> 注意：`chrono` 若不在 `Cargo.toml` 依赖里，改用 `std::time::SystemTime::now().duration_since(UNIX_EPOCH)` 生成时间戳字符串，避免新增依赖。

- [ ] **Step 2: 注册命令**

In `lib.rs` 的 `generate_handler![...]` 加 `semantica::sync_semantica_graph`。

- [ ] **Step 3: 编译检查**

Run: `cd src-tauri && cargo check`
Expected: 无错误（若 `get_all_invoices`/`get_projects` 签名与此不符，按实际签名调整参数）。

- [ ] **Step 4: Commit**

```bash
git add src-tauri/src/semantica.rs src-tauri/src/lib.rs
git commit -m "feat(semantica): export clipboard and recon data and sync into graph"
```

---

## Task 5: 服务生命周期（ensure_server / 健康检查 / 打开图谱）

**Files:**
- Modify: `src-tauri/src/semantica.rs`

- [ ] **Step 1: 实现服务管理**

追加到 `semantica.rs`:
```rust
fn spawn_server() -> Result<(), String> {
    let mut guard = SERVER_CHILD.lock().unwrap();
    if guard.is_some() { return Ok(()); }
    // ⚠️ spike: 命令与 --graph 参数按 Task 1 结论
    let cfg = crate::deepseek_client::load_ai_config();
    let child = Command::new("python")
        .args(["-m", "semantica.explorer", "--graph", "graph.json"])  // ⚠️ spike
        .current_dir(semantica_dir())
        .env("OPENAI_API_KEY", &cfg.api_key)
        .env("OPENAI_BASE_URL", &cfg.base_url)
        .env("SEMANTICA_LLM_MODEL", &cfg.model)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("启动 semantica 服务失败: {}", e))?;
    *guard = Some(child);
    Ok(())
}

async fn wait_ready(url: &str) -> Result<(), String> {
    let client = reqwest::Client::new();
    for _ in 0..30 {
        if client.get(url).timeout(std::time::Duration::from_secs(2)).send().await.is_ok() {
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    Err("semantica 服务未在预期时间内就绪".into())
}

#[tauri::command]
pub async fn open_semantica_explorer() -> Result<(), String> {
    if semantica_version().is_none() {
        return Err("semantica 未安装".into());
    }
    let _ = ensure_dirs();
    spawn_server()?;
    let url = "http://127.0.0.1:8000";  // ⚠️ spike: 健康端点确认
    wait_ready(&format!("{}/health", url)).await?;  // ⚠️ spike
    #[cfg(target_os = "windows")]
    {
        Command::new("cmd").args(["/c", "start", "", url]).spawn().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub async fn install_semantica() -> Result<(), String> {
    if python_version().is_none() {
        return Err("未检测到 Python，请先安装 Python 3.11+（python.org）".into());
    }
    let out = Command::new("python")
        .args(["-m", "pip", "install", "semantica[explorer]"])
        .output()
        .map_err(|e| format!("pip 安装失败: {}", e))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(())
}
```

- [ ] **Step 2: 确认 tokio/reqwest 可用**

Run: `cd src-tauri && cargo check`
Expected: 通过。`reqwest`、`tokio` 已在 `Cargo.toml`（deepseek_client 已用）。若缺 `tokio::time`，加 `tokio = { version="1", features=["time"] }`。

- [ ] **Step 3: 注册命令**

In `lib.rs` 加 `semantica::open_semantica_explorer, semantica::install_semantica`。

- [ ] **Step 4: Commit**

```bash
git add src-tauri/src/semantica.rs src-tauri/src/lib.rs
git commit -m "feat(semantica): manage server lifecycle and open explorer"
```

---

## Task 6: 前端窗口 + 控制台界面 + 锦囊入口

**Files:**
- Create: `semantica.html`
- Create: `src/semantica-main.tsx`
- Create: `src/semantica-app.tsx`
- Modify: `vite.config.ts`（rollup input 加 `semantica`）
- Modify: `src-tauri/src/lib.rs`（`open_semantica` 打开窗口）
- Modify: `src/components/main-app.tsx`（锦囊入口一行）

- [ ] **Step 1: 建 HTML 入口**

`semantica.html`（复制 `bank-recon.html`，改 title 与脚本路径）:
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
  <script type="module" src="/src/semantica-main.tsx"></script>
</body>
</html>
```

- [ ] **Step 2: 建 bootstrap**

`src/semantica-main.tsx`:
```tsx
import React from 'react'
import ReactDOM from 'react-dom/client'
import SemanticaApp from './semantica-app'
ReactDOM.createRoot(document.getElementById('root')!).render(<React.StrictMode><SemanticaApp /></React.StrictMode>)
```

- [ ] **Step 3: 建控制台组件**

`src/semantica-app.tsx`:
```tsx
import React, { useState, useEffect } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'

type Status = { python_installed: boolean; python_version?: string; semantica_installed: boolean; semantica_version?: string; server_running: boolean; explorer_url: string; last_sync?: any }
type Extracted = { entities: {name:string;type:string}[]; relations: {source:string;target:string;type:string}[] }

const Tab = ({ active, label, onClick }: any) => (
  <button onClick={onClick} className={`px-3 py-1.5 text-xs rounded-lg ${active ? 'bg-blue-600 text-white' : 'text-gray-600 hover:bg-gray-100'}`}>{label}</button>
)

export default function SemanticaApp() {
  const [status, setStatus] = useState<Status | null>(null)
  const [tab, setTab] = useState('sync')
  const [text, setText] = useState('')
  const [extracted, setExtracted] = useState<Extracted | null>(null)
  const [busy, setBusy] = useState('')
  const [msg, setMsg] = useState('')

  const refresh = () => invoke<Status>('semantica_status').then(setStatus).catch(e => setMsg(String(e)))
  useEffect(() => { refresh() }, [])

  const sync = () => { setBusy('同步中…'); invoke('sync_semantica_graph').then(r => { setMsg('同步完成 ' + JSON.stringify(r)); refresh() }).catch(e => setMsg(String(e))).finally(() => setBusy('')) }
  const install = () => { setBusy('安装中…'); invoke('install_semantica').then(() => { setMsg('安装完成'); refresh() }).catch(e => setMsg(String(e))).finally(() => setBusy('')) }
  const openExplorer = () => invoke('open_semantica_explorer').catch(e => setMsg(String(e)))
  const importFiles = async () => {
    const sel = await open({ multiple: true, filters: [{ name: '文档', extensions: ['xlsx', 'docx'] }] })
    if (!sel) return
    const paths = Array.isArray(sel) ? sel : [sel]
    setBusy('导入中…'); invoke('import_semantica_files', { paths }).then(r => { setMsg('导入完成 ' + JSON.stringify(r)); refresh() }).catch(e => setMsg(String(e))).finally(() => setBusy(''))
  }
  const extract = () => { setBusy('识别中…'); invoke<Extracted>('semantica_extract_text', { text }).then(setExtracted).catch(e => setMsg(String(e))).finally(() => setBusy('')) }
  const addToGraph = () => invoke('add_extracted_to_graph', { payload: extracted }).then(r => { setMsg('已加入图谱'); setExtracted(null) }).catch(e => setMsg(String(e)))

  return (
    <div className="flex flex-col h-full p-3 gap-3 bg-[#F8F9FA] text-sm">
      <div className="flex items-center justify-between">
        <h1 className="text-base font-semibold">语义知识库</h1>
        <div className="text-xs text-gray-500">
          {status ? (status.semantica_installed ? `semantica ${status.semantica_version}` : 'semantica 未装') : '检测中…'}
        </div>
      </div>

      <div className="flex gap-2">
        <Tab active={tab==='sync'} onClick={()=>setTab('sync')} label="剪贴板+对账" />
        <Tab active={tab==='file'} onClick={()=>setTab('file')} label="文件导入" />
        <Tab active={tab==='paste'} onClick={()=>setTab('paste')} label="粘贴识别" />
      </div>

      {tab === 'sync' && (
        <div className="flex flex-col gap-2">
          <div className="text-xs text-gray-500">
            {status?.last_sync ? `上次同步：${status.last_sync.at} · 剪贴板 ${status.last_sync.clipboard_items} 条` : '尚未同步'}
          </div>
          {!status?.semantica_installed && (
            <button onClick={install} className="px-3 py-2 bg-amber-500 text-white rounded-lg text-xs">安装 semantica</button>
          )}
          <button onClick={sync} disabled={!!busy} className="px-3 py-2 bg-blue-600 text-white rounded-lg text-xs disabled:opacity-50">{busy || '同步入图'}</button>
        </div>
      )}

      {tab === 'file' && (
        <div className="flex flex-col gap-2">
          <button onClick={importFiles} className="px-3 py-2 bg-blue-600 text-white rounded-lg text-xs">导入 Excel / Word</button>
          <div className="text-xs text-gray-400">支持 .xlsx、.docx，导入后自动入图</div>
        </div>
      )}

      {tab === 'paste' && (
        <div className="flex flex-col gap-2 flex-1">
          <textarea value={text} onChange={e => setText(e.target.value)} placeholder="粘贴一段文本或 Excel 表格…" className="flex-1 p-2 text-xs border border-gray-200 rounded-lg resize-none" />
          <button onClick={extract} disabled={!text || !!busy} className="px-3 py-2 bg-blue-600 text-white rounded-lg text-xs disabled:opacity-50">{busy || '识别'}</button>
          {extracted && (
            <div className="flex flex-col gap-1 border rounded-lg p-2">
              <div className="text-xs font-medium">识别结果</div>
              {extracted.entities.map((e, i) => <div key={i} className="text-xs">▪ {e.name} <span className="text-gray-400">({e.type})</span></div>)}
              {extracted.relations.map((r, i) => <div key={i} className="text-xs text-gray-500">→ {r.source} —{r.type}→ {r.target}</div>)}
              <button onClick={addToGraph} className="px-3 py-2 bg-green-600 text-white rounded-lg text-xs mt-1">加入图谱</button>
            </div>
          )}
        </div>
      )}

      <div className="mt-auto flex flex-col gap-2">
        <button onClick={openExplorer} className="px-3 py-2 bg-gray-800 text-white rounded-lg text-xs">打开知识图谱（浏览器）</button>
        {msg && <div className="text-xs text-red-500 break-all">{msg}</div>}
      </div>
    </div>
  )
}
```

- [ ] **Step 4: 注册 vite 入口**

In `vite.config.ts` 的 `rollupOptions.input` 加：
```ts
'semantica': resolve(__dirname, 'semantica.html'),
```

- [ ] **Step 5: 加 open_semantica 窗口命令**

In `lib.rs` 加：
```rust
#[tauri::command]
async fn open_semantica(app: tauri::AppHandle) -> Result<(), String> {
    let label = "semantica";
    if let Some(w) = app.get_webview_window(label) { let _ = w.set_focus(); return Ok(()); }
    tauri::WebviewWindowBuilder::new(&app, label, tauri::WebviewUrl::App("semantica.html".into()))
        .title("语义知识库").inner_size(720.0, 640.0).min_inner_size(500.0, 420.0).center()
        .build().map_err(|e| format!("{}", e))?;
    Ok(())
}
```
并注册 `open_semantica` 到 handler。

- [ ] **Step 6: 锦囊入口**

In `src/components/main-app.tsx` 的「效率锦囊」卡片里，在「发票对账」之后加：
```tsx
<div onClick={() => invoke("open_semantica").catch(console.error)} className="px-4 py-2.5 flex items-center justify-between cursor-pointer hover:bg-secondary/30 transition-colors">
  <span className="flex items-center gap-1.5 text-[11px]"><Sparkles className="h-3 w-3 text-amber-500" />语义知识库</span>
  <ChevronRight className="h-3 w-3 text-muted-foreground/30" />
</div>
```
（`Sparkles`、`ChevronRight` 已在 main-app.tsx 顶部 import。）

- [ ] **Step 7: 构建前端验证**

Run: `npm run build`
Expected: 构建成功，`dist/semantica.html` 生成。

- [ ] **Step 8: Commit**

```bash
git add semantica.html src/semantica-main.tsx src/semantica-app.tsx vite.config.ts src-tauri/src/lib.rs src/components/main-app.tsx
git commit -m "feat(semantica): add control console window and pouch entry"
```

---

## Task 7: 文件导入 + 粘贴识别的 Rust 命令

**Files:**
- Modify: `src-tauri/src/semantica.rs`

- [ ] **Step 1: 实现三个命令**

追加到 `semantica.rs`:
```rust
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ExtractedEntity { pub name: String, #[serde(rename = "type", default)] pub etype: String }

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ExtractedRelation { pub source: String, pub target: String, #[serde(rename = "type", default)] pub rtype: String }

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ExtractionResult { pub entities: Vec<ExtractedEntity>, pub relations: Vec<ExtractedRelation> }

fn run_bridge_with_stdin(args: &[&str], stdin: &str) -> Result<String, String> {
    use std::io::Write;
    let mut child = Command::new("python")
        .args(args)
        .current_dir(semantica_dir())
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|e| format!("启动桥脚本失败: {}", e))?;
    child.stdin.as_mut().unwrap().write_all(stdin.as_bytes()).map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).trim().to_string()) }
    else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

#[tauri::command]
pub async fn semantica_extract_text(text: String) -> Result<ExtractionResult, String> {
    if semantica_version().is_none() { return Err("semantica 未安装".into()); }
    let _ = ensure_dirs();
    let raw = run_bridge_with_stdin(&["semantica_bridge.py", "extract", "--out", "graph.json"], &text)?;
    serde_json::from_str(&raw).map_err(|e| format!("解析抽取结果失败: {}", e))
}

#[tauri::command]
pub async fn add_extracted_to_graph(payload: ExtractionResult) -> Result<serde_json::Value, String> {
    let _ = ensure_dirs();
    let raw = run_bridge_with_stdin(
        &["semantica_bridge.py", "add", "--out", "graph.json"],
        &serde_json::to_string(&payload).unwrap_or_default())?;
    serde_json::from_str(&raw).map_err(|e| format!("解析结果失败: {}", e))
}

#[tauri::command]
pub async fn import_semantica_files(paths: Vec<String>) -> Result<Vec<serde_json::Value>, String> {
    if semantica_version().is_none() { return Err("semantica 未安装".into()); }
    let _ = ensure_dirs();
    let mut results = Vec::new();
    for p in paths {
        let src = std::path::PathBuf::from(&p);
        let name = src.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
        if !is_allowed_ext(&name) {
            results.push(serde_json::json!({"file": name, "ok": false, "error": "不支持的文件类型"}));
            continue;
        }
        let dst = import_dir().join(sanitize_filename(&name));
        if let Err(e) = std::fs::copy(&src, &dst) {
            results.push(serde_json::json!({"file": name, "ok": false, "error": e.to_string()}));
            continue;
        }
        match run_bridge_with_stdin(&["semantica_bridge.py", "import-file", "--path", dst.to_str().unwrap(), "--out", "graph.json"], "") {
            Ok(raw) => results.push(serde_json::json!({"file": name, "ok": true, "detail": raw})),
            Err(e) => results.push(serde_json::json!({"file": name, "ok": false, "error": e})),
        }
    }
    Ok(results)
}
```

- [ ] **Step 2: 注册命令**

In `lib.rs` 加 `semantica::semantica_extract_text, semantica::add_extracted_to_graph, semantica::import_semantica_files`。

- [ ] **Step 3: 编译检查**

Run: `cd src-tauri && cargo check`
Expected: 无错误。

- [ ] **Step 4: Commit**

```bash
git add src-tauri/src/semantica.rs src-tauri/src/lib.rs
git commit -m "feat(semantica): file import and paste extract commands"
```

---

## Task 8: 错误处理打磨 + 端到端验证 + 回归

**Files:**
- Modify: `src-tauri/src/semantica.rs`（如有边角）
- Modify: `src/components/main-app.tsx`（如需文案）

- [ ] **Step 1: 空数据与失败路径自查**

确认以下场景均有明确提示而非静默成功：
- Python 缺失 → `semantica_status` 里 `python_installed=false`，控制台显示「未检测到 Python」。
- semantica 缺失 → 控制台出现「安装 semantica」按钮，`install_semantica` 失败返回 stderr。
- 无剪贴板/对账数据 → `sync_semantica_graph` 仍返回 `clipboard_items: 0`，控制台显示「0 条」。
- 端口占用 / 服务崩溃 → `open_semantica_explorer` 的 `wait_ready` 超时返回错误文案。

- [ ] **Step 2: 端到端验证（在用户机器）**

Run: `npm run tauri dev`（或 `start_dev.ps1`）
逐项验证：
1. 打开锦囊 → 语义知识库 → 控制台出现，状态正确。
2. 首次点击「安装 semantica」成功。
3. 「同步入图」返回剪贴板/对账条数。
4. 「打开知识图谱」弹出浏览器，能看到图节点。
5. 粘贴一段文本 → 「识别」→ 出现实体/关系 → 「加入图谱」→ 图里出现新节点。
6. 「导入 Excel / Word」选一个 .xlsx 和一个 .docx → 导入成功，图里出现 Document 节点。

- [ ] **Step 3: 回归**

Run: `cd src-tauri && cargo test`
Expected: 现有测试全通过。手动确认剪贴板、灵犀对账、发票对账功能不受影响。

- [ ] **Step 4: Commit（如有改动）**

```bash
git add -A src-tauri/src/semantica.rs src/components/main-app.tsx
git commit -m "chore(semantica): polish error handling and verify e2e"
```

---

## Self-Review 结果（已内联修正）

- **Spec 覆盖**：四类数据源（剪贴板/对账 Task 4、文件 Task 7、粘贴 Task 7）、控制台窗口与锦囊入口 Task 6、Python 检测/安装 Task 2+5、DeepSeek 复用 Task 5、存储位置 Task 2 `semantica_dir`、错误处理 Task 8、测试 Task 2/3/8、spike 风险 Task 1 —— 全部有对应任务。
- **占位扫描**：桥脚本里 `extract_entities`/`extract_relations` 与 explorer 命令标了 `⚠️ spike`，这是 Task 1 的明确产出点，非遗漏；其余均为完整代码。
- **类型一致**：`ExtractionResult` / `ExtractedEntity` 在 Task 7 定义，前端 `semantica-app.tsx` 的 `Extracted` 结构与之字段一致（`entities[].name/type`、`relations[].source/target/type`）；`SemanticaStatus` 在 Task 2 定义，前端 `Status` 一致；桥脚本 JSON 的 `nodes/edges`、`entities/relations` 键与 Rust 序列化一致。
