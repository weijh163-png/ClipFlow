# 语义知识库：嵌入 Semantica 本体接入锦囊入口

> 日期：2026-08-17
> 状态：设计定稿
> 目标：把 [Semantica](https://github.com/semantica-agi/semantica) 本体的知识图谱能力接入「效率锦囊」，让剪贴板历史、对账数据、导入的 Excel/Word 文档、以及粘贴的表格文本都能汇聚成一张可浏览、可溯源的知识图谱。

## 1. 背景与目标

小秘书（Tauri + React + Rust）已经接入 DeepSeek AI，用于「灵犀对账」「发票对账」等财务场景。Semantica 是一个 Python 写的「图原生上下文与可问责 AI 基础设施」，核心是把零散数据变成可语义搜索、可溯源的知识图谱。

本次新增一个锦囊入口「语义知识库」，复用本机 Python 运行 Semantica 本体（不做 Rust 重写），把四种数据源导入同一张图谱，并用 Semantica 自带的 Knowledge Explorer 浏览。

目标：

- 点开入口进入「语义知识库控制台」窗口，管理四种数据源、一键入图、打开图谱。
- 剪贴板历史 + 对账历史可一键同步入图。
- 可导入 Excel(.xlsx)、Word(.docx) 文档入图。
- 复制一大张表格/文本粘贴进来，点「识别」自动抽取实体与关系入图。
- 全程本地运行，复用已有 DeepSeek 配置；图构建是确定性的，不强制要 LLM。

## 2. 范围

### 2.1 本次新增

- 前端新窗口：`semantica.html` + `src/semantica-app.tsx`（仿 `bank-recon-main.tsx` 模式）。
- 锦囊入口一行「语义知识库」（`src/components/main-app.tsx`）。
- Rust 新模块：`src-tauri/src/semantica.rs`。
- Python 桥脚本：`resources/semantica_bridge.py`。
- 命令注册：`src-tauri/src/lib.rs`。

### 2.2 明确不做（v1）

- 剪贴板增量自动同步（v1 仅手动「同步入图」）。
- 内嵌 Tauri webview 打开 Explorer（v1 用系统默认浏览器）。
- 捆绑 Python 运行时 / PyInstaller 打包（v1 用本机 Python，方案 A）。
- 图形界面编辑图谱（浏览、溯源只读，编辑交给 Semantica Explorer）。
- 多用户 / 云同步 / 在线文档接口。

## 3. 架构与数据流

```
┌─ 四种数据源 ─────────────────────────────────────────────┐
│ 剪贴板 SQLite(clipboard_items)                            │
│ 对账 DB(match_history + 发票/销项核销)                     │
│ 导入文件(.xlsx/.docx，暂存到 staging)                      │
│ 粘贴文本(文本框 → Rust 直传)                              │
└───────────────────────────┬───────────────────────────────┘
                            ▼
           Rust semantica.rs：导出/暂存 JSON、子进程管理
                            ▼
           semantica_bridge.py（import / import-file / extract）
                            ▼
           ContextGraph → Oxigraph 落盘（%APPDATA%/…/semantica/）
                            │  可选：DeepSeek 做实体/关系抽取
                            ▼
           Semantica 服务 ──► Knowledge Explorer 图谱界面（系统浏览器）
```

## 4. 组件设计

### 4.1 前端「语义知识库控制台」窗口

顶部状态栏：

- Python 是否安装、semantica 是否安装。
- 服务是否就绪（端口、版本）。
- 安装进度（pip 安装 semantica 时）。
- 最近一次同步时间与导入条数。

数据源区（四个 tab）：

1. **剪贴板 + 对账**：显示可同步条数，一个「同步入图」按钮。
2. **文件**：一个「导入文件」按钮（`.xlsx` / `.docx`），已导入文件列表（文件名、大小、状态）。
3. **粘贴识别**：一个大文本框 + 「识别」按钮；识别结果预览（实体列表 + 关系列表），「加入图谱」按钮。
4. **图谱**：一个「打开知识图谱」按钮，默认浏览器打开 Explorer 地址。

### 4.2 Rust 模块 `semantica.rs`

命令（在 `lib.rs` 注册）：

- `semantica_status()` → 返回 Python/semantica 版本、服务状态、最近同步时间。
- `open_semantica()` → 打开控制台窗口（幂等，复用已有窗口）。
- `install_semantica()` → 检测并 `pip install "semantica[explorer]"`，通过事件推送进度。
- `sync_semantica_graph()` → 导出剪贴板 + 对账数据为 JSON，调用桥 `import`，返回导入统计。
- `import_semantica_files(paths)` → 校验扩展名、拷贝到 staging，调用桥 `import-file`。
- `semantica_extract_text(text)` → 调用桥 `extract`，返回实体/关系 JSON。
- `add_extracted_to_graph(payload)` → 把确认后的抽取结果持久化入图。
- `open_semantica_explorer()` → 默认浏览器打开 Explorer 地址。

内部职责：

- Python 检测：`python --version`、`python -c "import semantica"`。
- 服务生命周期：拉起 `python -m semantica.server`（或 explorer）隐藏子进程；健康检查轮询 `http://127.0.0.1:8000`；进程崩溃捕获 stderr；退出软件时回收子进程。
- 数据导出：读 `clipboard_items`（`content`、`type`、`timestamp`、`smart_form`）与对账库（`match_history`、发票核销结果、销项核销结果）→ 写 `export/*.json`。
- 文件暂存：`import/` 目录，保留原始文件名，拒绝非 `.xlsx/.docx`。

### 4.3 Python 桥 `semantica_bridge.py`

子命令：

- `import --clipboard <json> --recon <json>`：读导出 JSON，喂 Semantica 抽取/建图，落盘。
- `import-file --path <staging>`：`.docx` 走 `FileIngestor`；`.xlsx` 用 `openpyxl`/`pandas` 读成结构化记录后抽取。
- `extract --text <...>`（或读 stdin）：对文本做 NER + 关系抽取，返回 JSON（实体 `[{type,text,attrs}]`、关系 `[{source,target,type}]`）。
- `serve`：薄封装，把存储路径与 DeepSeek 环境变量固定后拉起 Semantica 服务（若 `python -m semantica.server` 直接可用则不必自己写）。

抽取策略：

- 文本若以制表符分隔（TSV，Excel 粘贴而来），先按行列摊平成记录再抽取。
- LLM 抽取复用 DeepSeek（`deepseek_client.rs` 的 `api_key/base_url/model`，经环境变量传入）；未配 key 时回退到确定性抽取（正则/词典），保证无 LLM 也能用。

## 5. 数据源与字段映射

### 5.1 剪贴板历史

来源 `clipboard_items`（`src/lib/db.ts`）。导出字段：`id`、`content`、`type`、`timestamp`、`pinned`、`smart_form`。`type=text` 的 `content` 作为文本节点；`smart_form` 非空时作为结构化提示一并入图。图片/文件类型 v1 只记录元数据节点（文件名、大小），不解析内容。

### 5.2 对账历史

来源 `ai_match.db` 的 `match_history`（`bank_counterparty`、`book_counterparty`、`bank_summary`、`amount`、`confidence`、`reasoning`）以及 `invoice_db` 的发票/银行流水/项目认领结果。把「客户/对方单位」「项目」「金额」「摘要」作为实体，匹配关系作为边，形成客户—项目—流水关系图。

### 5.3 导入文件

- `.docx`：Semantica `FileIngestor` 直接解析文本。
- `.xlsx`：`openpyxl` 读每个 sheet，把表头+数据行摊平成结构化记录文本再抽取。

### 5.4 粘贴识别

用户粘贴文本（含 TSV 表格）→ 桥 `extract` 抽取实体与关系 → 前端预览 → 用户确认「加入图谱」。

## 6. LLM 复用

复用 `deepseek_client.rs` 的 `AIConfig`（`provider/api_key/base_url/model`）。通过环境变量传给 Semantica 与桥脚本（如 `SEMANTICA_LLM_PROVIDER`、`OPENAI_API_KEY`、`OPENAI_BASE_URL`，具体变量名在实现期对照 Semantica/LiteLLM 文档确认）。图构建、推理、溯源是确定性的，不依赖 LLM；LLM 仅增强实体/关系抽取与向量化。

## 7. 存储位置

全部落在 `%APPDATA%/com.xiaomishu.efficiency-tools/semantica/`：

- `config.yaml`：Semantica 配置，指向本地 Oxigraph 存储。
- `graph/`：Oxigraph 图谱落盘目录。
- `export/`：Rust 导出的剪贴板/对账 JSON。
- `import/`：文件导入 staging。
- `bridge.log`：桥脚本运行日志。

卸载不丢、可备份。

## 8. 错误处理

- Python 未装 → 控制台状态栏提示，提供安装引导（下载 python.org 或本机已有解释器路径）。
- semantica 未装 → 「安装」按钮触发 `pip install "semantica[explorer]"`，进度事件驱动。
- 端口占用（8000）→ 检测后换端口或提示关闭占用进程。
- 服务崩溃 → 捕获 stderr 显示到状态栏，提供「重启服务」。
- 数据为空 → 「同步入图」返回 0 条时提示「没有可导入的数据」。
- 文件类型不符 / 解析失败 → 逐文件报告失败原因，不静默丢弃。
- 抽取失败 → 返回错误明细，前端预览可回退到纯文本展示，不阻断流程。

## 9. 测试与验收

### 9.1 后端（Rust）

- 数据导出映射：剪贴板 + 对账字段齐全、类型正确（单测）。
- 文件校验：拒绝非 `.xlsx/.docx`；`.xlsx`/`.docx` 正确暂存。
- Python/semantica 检测在缺失与存在两种状态下返回正确。

### 9.2 桥脚本（Python）

- 冒烟：喂样例剪贴板/对账 JSON，`import` 能产出图谱文件。
- `extract` 对样例文本与 TSV 表格均能返回合法实体/关系 JSON。
- `import-file` 对样例 `.xlsx` 与 `.docx` 能跑通。

### 9.3 端到端（用户机器）

- 打开入口 → 安装 → 同步 → 打开图谱，完整闭环跑通一次。
- 粘贴一段 Excel 表格 → 识别 → 预览实体/关系 → 加入图谱。
- 导入一个 `.docx` 和一个 `.xlsx` 文件，都能在图谱中看到相应实体。

### 9.4 回归

现有剪贴板、灵犀对账、发票对账功能不受影响。

## 10. 已知风险与实现期 spike

1. **端口与进程形态**：Semantica 的 `server`(REST) 与 `explorer`(界面) 均默认 8000 端口，且「导入脚本落盘的图」如何被「正在运行的 Explorer」读取，需在实现第一步 spike 确认调用方式。
   - 首选：桥脚本用库 API 直接写同一份 Oxigraph 存储，explorer 直接读。
   - 回退：走 REST 摄入接口（`/api/enrich/extract`、`/api/graph/*`）逐条喂数据。
2. **DeepSeek 环境变量名**：对照 Semantica/LiteLLM 文档确认变量名后落地。
3. **Windows 下 Python 拉起**：确认 `python` 命令可用性、路径含空格、子进程回收。

## 11. 第一版完成标准

- 锦囊入口出现「语义知识库」，点开进入控制台窗口。
- 本机 Python + semantica 可自动检测，缺失可一键安装。
- 剪贴板历史 + 对账历史可一键同步入图，返回导入统计。
- 可导入 `.xlsx`、`.docx` 文件入图。
- 粘贴文本/表格可「识别」抽取实体与关系，预览后入图。
- 「打开知识图谱」在默认浏览器打开 Explorer，可浏览、溯源。
- 服务崩溃、端口占用、空数据、解析失败均有明确提示。
- 现有剪贴板、对账功能回归通过。
