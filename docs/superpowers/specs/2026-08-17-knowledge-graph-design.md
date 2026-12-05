# 语义知识库：锦囊入口（原生轻量实现）

> 日期：2026-08-17
> 状态：设计定稿（已从「嵌入 Semantica 本体」改为「原生轻量实现」）
> 目标：在「效率锦囊」新增「语义知识库」入口，把剪贴板历史、对账数据、导入的 Excel/Word 文件、粘贴文本四类数据汇聚成一张可搜索、可浏览关系的轻量知识图谱。

## 1. 背景与决策记录

最初方案是嵌入 Semantica（Python）本体。Spike 发现两个硬约束：

1. Semantica 核心依赖 `gensim` 在本机 Python 3.14 上编译失败（用了 3.14 已删除的 C API 内部字段），且 `gensim>=4.4.0` 是核心依赖，无法绕过。
2. Semantica 核心依赖包含 torch、transformers、spacy、faiss-cpu 等，总下载 2–4 GB，与「以简为道」的轻量桌面工具定位冲突。

因此改为**原生轻量实现**：复用已有 DeepSeek client 做实体/关系抽取 + SQLite 存图 + 前端自绘列表式浏览。产品需求（四类数据源 → 图谱）不变。

## 2. 目标

- 锦囊入口「语义知识库」打开一个专属控制台窗口，管理四类数据源。
- 剪贴板历史 + 对账历史一键同步入图。
- 可导入 `.xlsx`、`.docx` 文件入图。
- 粘贴文本/表格 → 点「识别」抽取实体与关系，预览后入图。
- 图谱以「可搜索实体列表 + 关系浏览」呈现，点击实体查看其邻居与关系边。

## 3. 架构与数据流

```
┌─ 四类数据源 ───────────────────────────────────────────┐
│ 剪贴板 SQLite · 对账 DB · 导入文件(xlsx/docx) · 粘贴文本 │
└───────────────────────┬───────────────────────────────┘
                        ▼
        Rust knowledge_graph.rs（读取/解析 → 喂抽取 → 写图）
                        │  DeepSeek（有 key）或正则（无 key）
                        ▼
             kg.db（nodes / edges 两表，SQLite）
                        ▼
        前端控制台（knowledge.html）：可搜索列表 + 关系浏览
```

## 4. 组件设计

### 4.1 前端「语义知识库」控制台窗口

- 状态栏：实体数、关系数、是否已配 API key、最近一次同步时间。
- 四个 tab：
  1. **剪贴板 + 对账**：显示可同步条数，「同步入图」按钮。
  2. **文件导入**：选 `.xlsx`/`.docx` → 导入并抽取入图，显示文件列表。
  3. **粘贴识别**：文本框 + 「识别」→ 预览实体/关系 → 「加入图谱」。
  4. **图谱浏览**：搜索框 + 实体列表；点击实体展开其邻居与关系边。

### 4.2 Rust 模块 `knowledge_graph.rs`

命令（在 `lib.rs` 注册）：

- `open_knowledge_graph()` → 打开控制台窗口（幂等）。
- `kg_status()` → 实体数/关系数/是否配 key/最近同步。
- `kg_sync()` → 剪贴板 + 对账 → 抽取 → 入图，返回统计。
- `kg_import_files(paths)` → 解析 xlsx/docx 文本 → 抽取 → 入图。
- `kg_extract_text(text)` → 抽取实体/关系，返回 JSON（不入库）。
- `kg_add_extracted(payload)` → 把确认后的实体/关系入库。
- `kg_search(query)` → 匹配实体及其邻居/关系。
- `kg_get_graph()` → 全部实体与关系（列表渲染用）。

### 4.3 DeepSeek 抽取扩展（`deepseek_client.rs`）

- `extract_entities_relations(config, text)` → 调 DeepSeek，返回 `{entities:[{name,type}], relations:[{source,target,type}]}`。
- `extract_entities_regex(text)` → 无 key 时的兜底：金额/日期/公司/机构名正则抽取，无关系。

### 4.4 文件解析

- `.xlsx`：纯 Rust `calamine` 库读所有 sheet → 摊平成制表符文本。
- `.docx`：`zip` 库解 `word/document.xml` → 去 XML 标签抽正文文本。

## 5. 数据模型（kg.db）

```sql
CREATE TABLE IF NOT EXISTS nodes (
  name TEXT PRIMARY KEY,            -- 实体名去重键
  etype TEXT NOT NULL DEFAULT '',   -- Person/Org/Amount/Date/Project/...
  source TEXT NOT NULL DEFAULT '',  -- clipboard/recon/file/paste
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
```

- 实体按 `name` 去重（同名只保留首次类型）。
- 边按 `(source,target,rtype)` 去重。

## 6. 数据源与字段映射

- 剪贴板：`efficiency.db` 的 `clipboard_items`（`content`/`type`/`smart_form`），文本逐条抽取。
- 对账：`ai_db.match_history`（对方单位/摘要）+ `invoice_db` 的发票/银行流水/匹配结果/项目；对方单位与项目名确定性建节点，摘要做抽取。
- 文件：xlsx/docx 解析文本 → 抽取。
- 粘贴：文本 → 抽取。

## 7. LLM 与兜底

- 复用 `deepseek_client::AIConfig`。有 key 走 DeepSeek 抽取（更准）；无 key 走 `extract_entities_regex` 兜底，保证功能可用。

## 8. 存储位置

`kg.db` 落 `%APPDATA%/com.xiaomishu.efficiency-tools/kg.db`，卸载不丢、可备份。

## 9. 错误处理

- 未配 API key → 状态栏提示，仍可用正则兜底。
- 抽取/解析失败 → 返回错误明细，逐文件报告，不静默丢弃。
- 空数据 → `kg_sync` 返回 0 时提示「没有可导入的数据」。
- 文件类型不符 / 解析失败 → 逐文件报错。

## 10. 测试与验收

- Rust 单测：正则兜底抽取、nodes/edges 去重、文件类型校验、kg.db CRUD。
- 端到端：打开入口 → 同步 → 浏览；粘贴识别 → 预览 → 入图；导入 xlsx/docx。
- 回归：剪贴板、灵犀对账、发票对账不受影响。

## 11. 第一版完成标准

- 锦囊入口出现「语义知识库」，点开进入控制台窗口。
- 剪贴板 + 对账一键同步入图，返回统计。
- 可导入 `.xlsx`、`.docx` 并抽取入图。
- 粘贴文本/表格可「识别」抽取实体/关系，预览后入图。
- 图谱可搜索、点击实体浏览关系。
- 未配 key 时正则兜底仍可用。
- 现有剪贴板、对账功能回归通过。
