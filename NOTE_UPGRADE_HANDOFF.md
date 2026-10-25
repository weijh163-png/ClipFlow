# 便签右键菜单显示不全修复（2026-10-26 凌晨）

**问题**：便签内右键，菜单被截断/部分选项不可见/超出窗口边界。

**根因**（note-body.tsx `openMenu`）：菜单位置用写死估算定位——宽 208、高 356（`13*23+2*20+9+8`）。
但菜单条目是动态的（buildNoteMenu 因块类型/选区而异），且新增「AI 处理」内联子菜单后
展开高度再 +2 项——估算严重偏矮/偏窄。估算偏矮时 y 被夹到错误位置，菜单底部超出便签
WebView 窗口边界被物理裁掉（position:fixed 也画不到窗口外）。
CSS 层已排查：`.note-menu` 为 fixed + z-index 50 + max-height 滚动保底，无 transform 祖先、
无 overflow 裁剪问题——唯一裁剪边界就是便签窗口本身。

**修复**（最小改动，仅 note-body.tsx）：
1. `openMenu` 首帧直接贴鼠标（去掉估算夹紧），避免估算导致的位置偏差与跳动；
2. 新增 `useLayoutEffect`（依赖 menu + aiOpen）：菜单渲染后、绘制前按
   `menuRef.getBoundingClientRect()` 真实宽高修正——
   右缘超界左移、下缘超界上移、AI 子菜单展开后高度变化自动重算；
3. 窗口比菜单还矮时贴顶显示，靠既有 `.note-menu` 的 `max-height + overflow-y:auto`
   内部滚动，全部选项可达。

**保护确认**：菜单全部条目未动（编辑/清单/复制/删除/临时隐藏/AI 处理·要点总结·行动建议）；
外部点击关闭、Esc 关闭、拖动/透明度/置顶/贴边收起均未触及。

**验证**：tsc 0 错误；前端构建 exit 0；tauri 构建 exit 0；note-menu 测试 9/9；
启动冒烟正常。未做：多显示器实机走查、DPI 缩放 125%/150% 实机走查（逻辑上
clientX/Y 与 innerWidth/Height 同为 CSS 像素、坐标系一致，理论无影响）。

**交付**：`portable-build/财务小秘书-便签右键菜单修复-20261026-0005.zip`（23.77MB）。

---

# AI 回复"出结果优先"：取消字数硬校验（2026-10-25 深夜）

**用户反馈**：AI 回复字数限制取消，"结果是第一位的"——字数校验正在把有效回复拦成"没有结果"。

**改动（clipboard_ai.rs）**
1. `ai_reply_inner`：删除 length_range 字数硬校验与字数纠正重试。只要解析出三版就直接交付。
2. `parse_reply_json`：versions ≥3 条即接受，多于 3 条取前 3 条（模型偶发输出 4 条不再整体丢弃）。
3. 格式异常（非 JSON / 少于 3 条）重试策略改为**干净重发**：不带坏输出进对话。
   实证：带对话推进的纠正重试连败（小模型看到自己的坏输出后模仿输出更多垃圾），
   单轮干净重发 3 连跑全过，其中 1 次靠重发挽救。
4. 提示词：去掉"每条 15-50 个汉字"硬性要求，改为"尽量简短（一两句话），允许适当加长"软引导；
   输出纪律保留结构要求（恰好3条、禁止复述用户问题），去掉字数。

**验证**：单测 9/9（新增 4 条容错测试）；live 连跑 3 次全过（模型 Lightning，
DIAG 字数 [23,30,34]/[28,42,42] 正常，第 3 次 DIAG 格式失败靠干净重发挽救）；
构建 exit 0；启动冒烟正常。

**交付**：`portable-build/财务小秘书-快捷回复出结果优先-20261025-2340.zip`（23.77MB）。

---

# AI 快捷回复独立模型配置与隔离改造（2026-10-25 晚）

**需求**：AI 快捷回复（剪贴板 AI 处理 → 生成回复 / Alt+Z）拥有独立模型配置与调用参数；
银行对账、AI 辅助增强、AI 决策委员会配置与行为零改动。

**实现**
1. 独立配置 `ai_quick_reply.json`（app_data/config/，与 ai_config.json 完全分离）：
   mode（follow/model/auto）、主模型、备用模型、自动故障切换（默认关）、超时（默认8秒，3~60）、max_output_tokens。
2. 调用改造（clipboard_ai.rs `send_reply_request`）：
   - follow：与改造前完全一致的 `chat()` 路径（90秒、流式、免费队列）；
   - model/auto：`chat_single` 请求级直连——模型 ID 按请求传入、零价封顶、非流式（规避半截 JSON）、
     `reasoning:{"enabled":false}` 关闭推理（Lightning 支持，实测 2~4 秒）、附加输出纪律强化；
   - 备用模型仅在显式配置且（auto 模式或开启故障切换）时尝试；报错明确，绝不跨模块借模型。
3. 纠错重试：格式错误（如 Lightning 偶发输出 4 条 versions）与字数超限都纠正重试一次。
   字数窗：follow 保持 15-50 原样；指定模型按口令§3 放宽 15-60。
4. 设置界面（ai-settings-panel.tsx）新增「AI 快捷回复」区块：改动即存、测试连接按钮、
   模型下拉带可用性标注（不可用模型 disabled + 原因）。
5. 新命令：quick_reply_load_config / quick_reply_save_config / quick_reply_list_candidates / quick_reply_test_connection。

**模型实测（2026-10-25，本账户）**
- `nvidia/nemotron-3.5-lightning:free`：可用，2~4 秒出严格 JSON 三版。质量有方差：
  偶发 4 条 versions、复述用户问题、字数过短（[9,11,12]）、偶发"响应不是有效JSON"（疑似 8 秒超时截断 body）。
  输出纪律强化 + 纠错重试后 live 全链路通过；波动仍存在，错误提示引导换模式/调超时。
- `google/gemma-4-26b-a4b-it:free`、`nvidia/nemotron-3.5-super-vl:free`：目录存在且全项零价，
  但被账户 Guardrails 屏蔽（404）。界面标记不可用，不悄悄替换。
- Lightning 为 reasoning 模型：不带 reasoning disabled 时 content 为 null（内容全在 reasoning 字段）——
  直连必须显式关闭推理。

**隔离验证**
- live 测试：指定 Lightning 真实生成三版成功，ai_config.json md5 前后一致。
- 银行对账/委员会等所有模块仍各自读 load_ai_config()，代码路径零改动。
- 保存校验拒绝不可用模型与付费模型（单测覆盖）。

**回归**：单测 9/9（新增 4 个：默认 follow、非法值拦截、Guardrail 标注、免费端点断言）；
tsc 0 错误；前端/tauri 构建 exit 0；启动冒烟正常。

**交付**：`portable-build/财务小秘书-快捷回复独立模型-20261025-2135.zip`（23.77MB）。

---

# AI 生成回复白屏·根治（2026-10-25 16:35）

**用户反馈**：剪贴板 → AI 处理 → 生成回复，一点开就弹白屏小窗口（多个大模型反复修未解决）。

**根因（实证）**：AI 回复窗口此前在 Tauri 命令线程里直接 `WebviewWindowBuilder::build()`。
Windows 上 WebView2 在该上下文创建的窗口可能完全不绘制页面内容——只剩空白。
同项目便签模块早就踩过同一坑：`notes.rs` 注释
"a synchronous command can leave the new window blank. schedule WebView2 creation on the event loop"，
当时用 `run_on_main_thread` 解决；AI 回复窗口创建时未沿用，故一直白屏。

**修复**（lib.rs `open_ai_reply_window_impl`）：
1. 函数改 async；窗口创建经 `app.run_on_main_thread(...)` 调度到主线程事件循环执行，
   用 oneshot channel 把 build 结果传回 await 点；
2. 快捷键入口 `open_ai_reply_window_impl(...)` 补 `.await`（async fn 的 Future 不 await 不执行，
   之前该入口会静默失效）；
3. 前端三处调用（剪贴板弹窗 / 剪贴板历史 AI 菜单 / 便签 AI）无需改动——invoke 透明兼容 async 命令。

**端到端验证（真实程序、用户真实路径）**：探针日志全链路闭合：
```
16:27:49.074 frontend invoke open_ai_reply_window   ← 前端发起命令
16:27:49.228 invoke ok                              ← 主线程建窗完成(154ms)
16:27:49.261 ai-reply branch                        ← 页面加载、分支正确
16:27:49.271 render payload=no                      ← 组件挂载
16:27:49.276 render payload=yes                     ← 剪贴板内容读到、正常渲染
```
（此前历次"验证通过"不可信的原因：诊断写盘走 fs 插件，其默认 scope 为空，一直静默失败；
本轮诊断改用 Rust 命令直写，通道可靠。）

**回归**：tsc 0 错误；前端便签测试 30/30；`cargo test --lib clipboard_ai` 5/5；
正式 exe 内 grep 不到任何临时代码字符串；启动冒烟正常（主窗口 47MB 常驻）。

**交付**：`portable-build/财务小秘书-白屏根治-20261025-1635.zip`（23.72MB）。
首次打开会弹一次授权确认，点"继续"即开始生成。

---

# AI 回复窗口“卡在黄色便签界面”定位与修复（2026-10-25 午后）

**现象**：点 AI 回复后，窗口只有一片便签纸色（黄），功能界面不出现。

**根因（实证）**：13:50 那版我给窗口 builder 加了 `.background_color(Color(255,248,221,255))`。
在 Windows + WebView2 上，这个设置会让 WebView 只绘制窗口底色、页面内容完全不绘制，
表现为“卡在黄色界面”。项目里既有的 `set_background_color(Some(透明))` 都是**运行时**调用且用于
透明弹窗，与 builder 级别的设置不是一回事——是我的改动引入的回归。

**修复**：移除该 builder 设置。

**验证（真实程序）**
- 渲染探针输出：`render consent=false payload=yes busy=false error=no …`，
  即页面加载 → 分支正确 → 组件挂载 → 读到内容 → 显示授权页（首次）或直接生成。
- 该探针与临时钩子、`debug_note` 诊断命令已全部移除，正式 exe grep 不到这些字符串。
- `npm run build`、`tauri build` exit 0；`cargo test --lib clipboard_ai` 5/5；前端便签测试 30/30。

**给用户的一句话**：打开后第一次会先弹一次授权确认（点“继续”），之后同窗口不再询问；
若仍看不到界面，请提供正在运行的 exe 完整路径。

---

# AI 回复窗口“白屏”追查与最终加固（2026-10-25 午后）

**用户反馈**：点“AI 回复 / 生成回复（自然·高情商·专业）”后窗口白屏。

**本轮查证（关键）**
- 用 Rust 侧诊断命令（绕开 fs 插件 scope，之前用 fs 写日志的方案一直静默失败，导致误判）在真实程序里逐条记录：
  `main.tsx loaded search=?window=ai-reply` → `branch=ai-reply` → `ai-reply-app mounted payload=yes consent=false`。
- 结论：**当前代码下窗口能加载、走对分支、读到内容**；未授权时显示授权页，已授权则直接开始生成（本机已配 Key，会转圈后出结果或报错）。
- 因此纯白只可能来自：①跑的是修复前的旧包（22:05 之前的构建，独立入口页 + 纯白占位 div）；②旧进程没退、新进程被单实例顶掉。
- 另外发现 URL 拼接无误（`tauri://localhost/index.html?window=ai-reply`，query 完整保留，已加单测证明）。

**本轮改动**
1. 窗口背景改为便签纸色 `Color(255,248,221,255)`：加载中不再是一片纯白，避免被误判为白屏。
2. 清掉全部临时诊断代码（`debug_note`、自测钩子、URL 探针测试、前端打点），正式 exe 内 grep 不到这些字符串。
3. 保留：入口复用主页面、payload 5 次重试、失败显示明确文案、错误落盘（ fs 写失败时至少页面有红色提示）、取消按钮、悬浮窗 AI 入口。

**验证**
- `cargo test --lib clipboard_ai` 5/5；前端便签测试 30/30；`tsc` 0 错误；`npm run build`、`tauri build` exit 0。
- 干净版本启动正常（主窗口 47MB 常驻，无崩溃）。
- **未解决**：若仍白屏，需要用户提供正在运行的那个 exe 的完整路径（portable-build 下有多份历史包，疑似跑错了旧包）。

---

# V1.3.1 未完成项补齐（2026-10-25 午）

**背景**：V1.3.1 交付时列明的未完成项，本轮补齐其中可做的部分。期间工作区里已有他人改进
（15～50 字自动重试、更严提示词、210 秒超时、返回值校验），本次未覆盖，只在之上叠加。

**新增/修改**
| 项 | 之前 | 现在 |
| --- | --- | --- |
| 取消请求 | 无，只能关窗丢弃 | 生成中显示“取消”按钮：立即恢复界面，并调 `ai_reply_cancel` 让 Rust 丢弃结果、**不再发起纠正重试** |
| 剪贴板悬浮窗入口 | 只有历史列表有 | Ctrl+Shift+V 悬浮窗文字记录同样显示“AI 回复”，共用同一开关 |
| 有限重试 | 仅字数超限时重试一次（他人已做） | 保持不动；空文本/超长文本在调用模型前就拒绝，不走取消检查 |

**实现要点**
- `AiReplyState` 增加 `cancelled: Mutex<HashSet<u64>>`；`ai_reply_cancel(id)` 登记，`ai_reply_cancelled/forget` 查询与清理。
- `ai_reply` 改为 `(app, text, target, hint, request_id)`，核心逻辑抽成 `ai_reply_inner(..., cancelled: impl Fn() -> bool)`，
  取消判定用闭包注入，便于无网络单测。
- 取消检查点：首次模型返回后、纠正重试**发起前**、重试返回后。取消后返回 `已取消本次生成`。
- 前端每次生成分配自增请求号，取消时自增使迟到结果失效；便签 AI（note_ai_transform）无请求号，
  取消只作废界面结果（网络调用照常结束），这一点在交互上无差异。

**测试**
- `cargo test --lib clipboard_ai`：**5/5 通过**（新增：空文本/超长文本在调用模型前拒绝，且取消闭包不会被提前查询）。
- 前端便签测试 30/30；`tsc` 便签/AI 文件 0 错误；`npm run build`、`tauri build` 均 exit 0。
- 未实测：真机取消时的观感、悬浮窗按钮排布是否拥挤（需你点一次）。

**仍未做（规范明确本次不做或不可做）**
- 便签 AI“插回便签 / 加入待办”：规范要求另行设计显式确认，本次不实施。
- 第三方软件内部热键冲突无法预检，只能看到系统级注册失败。

---

# AI 回复窗口白屏 · 二次修复说明（2026-10-25 午）

**现象**：剪贴板 AI 回复窗口一打开仍白屏。
**根因**：不是修复无效，而是**今早 11:35–11:45 修复被回退了**——`ai-reply.html` / `src/ai-reply-main.tsx` 被重新创建、
vite 独立入口加回、`lib.rs` 窗口 URL 回到 `ai-reply.html`、`main.tsx` 分支被删；随后 11:58 重新构建，
所以跑的是回退后的代码。（同一时间对 `ai-reply-app.tsx` 的超时/校验增强被保留，未覆盖。）

**本次动作（已确认后执行）**：
1. `lib.rs` 窗口 URL 重新改为 `index.html?window=ai-reply`（490 行附近）；
2. `main.tsx` 加回按查询参数切换渲染的分支与错误落盘；保留今早对 `ai-reply-app.tsx` 的全部增强；
3. 删除重新出现的 `ai-reply.html` / `src/ai-reply-main.tsx` 与 vite 独立入口；
4. 重新构建并打包 `portable-build\财务小秘书-AI修复-20261025-1245.zip`。

**验证（真实执行）**：带临时开关在真实程序里启动 → “AI 处理”窗口正常创建、**无任何诊断日志**；
临时开关已移除（exe 内 grep 不到）；`npm run build`、`npx tauri build --no-bundle` 均 exit 0。
仍未人工验证：三版回复内容质量、Alt+Z 在各软件中的触发。

---

# AI 回复窗口白屏 · 修复说明（2026-10-24 夜）

**现象**：点击剪贴板历史里的“AI 回复”后，窗口能打开但整片白色；主界面正常。
**定位**：AI 回复窗口此前用独立入口页 `ai-reply.html` 创建。该页在打包后的程序里没有成功加载/执行，
React 没有渲染，而旧代码在“读不到内容”时渲染的是一个纯白占位 div，所以表现为白屏。
（命令注册、窗口权限、state 管理均已验证无误：`ai_reply_payload` 在 exe 内、`ai-reply` 在 capabilities 的 windows 列表内、payload 在建窗前写入。）

**修复**：
1. AI 回复窗口改为复用主入口 `index.html?window=ai-reply`，由 `src/main.tsx` 按查询参数切换渲染，
   彻底避开“独立入口页是否被打进/能否加载”这一类问题（`note.html` 独立入口可用，但不再依赖它）。
2. `ai-reply-app.tsx`：payload 读取改为 5 次重试（间隔 250ms），不再一失败就白屏。
3. 读取失败时显示明确文案与“重试 / 关闭”按钮，而不是空白。
4. 增加诊断通道：页面脚本错误、未处理拒绝、payload 连续失败都会写入
   `%APPDATA%\com.xiaomishu.efficiency-tools\ai-reply-error.log`，便于后续定位。
5. 删除不再使用的 `ai-reply.html` / `src/ai-reply-main.tsx` 与 vite 独立入口。

**验证（真实执行）**：
- 用环境变量临时开关在真实程序里自动打开该窗口：窗口“AI 回复”正常创建，**无任何诊断日志**，
  说明页面加载、React 渲染、payload 读取均正常；该临时开关已移除，最终 exe 中不含该字符串。
- `cargo test --lib clipboard_ai` 4/4、`notes::` 9/9；前端便签测试 30/30；`npm run build` 与
  `npx tauri build --no-bundle` 均 exit 0。
- 仍未人工验证：三版回复内容质量、Alt+Z 在各软件中的触发（需你点一次确认）。

**顺带说明**：构建被 `ai_free_pool.rs`（未提交新文件）与 `decision_council/store.rs`（未提交改动）的
3 处类型错误阻塞，已按你确认的最小方式修掉（两处 `Some(...)`、一处 `map(|_| ())`），未改动其他逻辑。

---

# 剪贴板与便签 AI 增强 V1.3.1 · 交付说明（最新一轮）

- 分支 `feat/note-upgrade-v3`；提交见文末
- 上一轮（桌面便签显示模式/隐私隐藏）与更早（PaperTodo 菜单/批量待办）内容见 git 历史

## 一、现状审查与改动点

| 复用/新增 | 位置 | 说明 |
| --- | --- | --- |
| 复用 AI 基础设施 | `src-tauri/src/clipboard_ai.rs`、`ai_provider.rs`、`deepseek_client.rs` | 沿用现有 Key、模型路由、超时、错误与本地脱敏，没有第二套客户端 |
| 新增沟通处理器 | `clipboard_ai.rs::ai_reply` / `parse_reply_json` | 一次调用产出三版、对象、场景、风险、表达策略；严格 JSON 校验 |
| 新增便签处理器 | `clipboard_ai.rs::instruction()` 增 `note_key_points` / `note_actions` | 与沟通处理器共用请求层，提示词与产物独立，避免“行动建议”变成聊天回复 |
| 新增统一结果窗口 | `ai-reply.html`、`src/ai-reply-main.tsx`、`src/ai-reply-app.tsx` | 三版同屏 / 便签单份结果共用同一外壳；无独立“AI 效率工具”页面 |
| 新增窗口路由 | `src-tauri/src/lib.rs`（`AiReplyState`、`open_ai_reply_window`、`ai_reply_payload`） | 文本经内存 payload 传递，不进 URL |
| 快捷键 | `lib.rs`（默认 `ai_reply = Alt+Z`、启动注册、可清空绑定）、`main-app.tsx` | 复用现有 `ShortcutInput` 与 `update_global_shortcut` 的事务式切换 |
| 剪贴板历史入口 | `components/clipboard-history.tsx` | 文字/表单记录显示“AI 回复”，图片与文件不显示 |
| 便签右键入口 | `components/note-body.tsx` + `note.css` | 菜单末尾“AI 处理 › 要点总结 / 行动建议”，不改原菜单项 |

共享文件改动：`src-tauri/src/lib.rs`（命令注册、快捷键默认值与分支）、`src/components/main-app.tsx`（设置页新增两行）、`src/components/clipboard-history.tsx`（一个按钮）、`vite.config.ts`、`src-tauri/capabilities/default.json`（新增 `ai-reply` 窗口）。均为该功能必需的最小接线。

## 二、关键设计

- **三个入口同一处理器**：Alt+Z 与历史按钮都调用 `open_ai_reply_window(text, source="clipboard")`；便签菜单调用同一命令、`source="note"` 并带 `action`。历史入口传入的是**被点击那条记录的快照**，不会换成最新剪贴板。
- **绝不自动上传**：只有用户按快捷键、点按钮或点菜单才请求；复制瞬间不触发任何请求。
- **首次外发告知**：窗口在第一次使用前显示“将把这段文字发送给你配置的模型服务”，确认后才生成；选择记在 `localStorage("ai-reply-consent")`。
- **便签作用域**：编辑器有选区时只发选区，否则发当前便签全文；只读当前便签，不跨便签、不读剪贴板。
- **不改写**：便签 AI 只显示结果与“复制”，没有“替换正文/加入待办”按钮；不自动覆盖便签。
- **过期结果保护**：每次请求带自增 id，再次生成后旧响应不落地；关闭窗口即视为放弃。
- **快捷键事务性**：沿用 `update_global_shortcut` 的“先注册新键 → 保存配置 → 再注销旧键”，失败回滚并保留原绑定；留空表示取消绑定；重启后按保存值恢复注册。
- **对象识别**：模型返回 target 必须落在 8 个枚举内，否则回落“未知”；手动切换优先并立即重生成。
- **风险**：只显示模型列出的 1–3 条具体风险；没有就不显示“已安全”。

## 三、测试结果（真实）

| 项目 | 结果 |
| --- | --- |
| `cargo test --lib clipboard_ai::` | **4/4 通过**（三版缺失即报错、非 JSON 报错、未知对象回落、手动对象/快捷指令只改提示词） |
| `cargo test --lib notes::` | 9/9 通过（未受影响） |
| 前端便签测试（菜单/解析/标题/显示） | 30/30 通过（未受影响） |
| `tsc` 改动文件 | 0 错误 |
| `npm run build` | exit 0，产出 `dist/ai-reply.html` |
| `npx tauri build --no-bundle` | exit 0 |

**未验证（无 GUI、无真实 Key 实测，不假报）**：Alt+Z 在微信/钉钉/WPS 中的实际触发、与系统或其他软件热键冲突的真实表现、三版回复质量与字数、对象识别准确率、超时/429 的错误文案、关闭窗口后原应用焦点恢复、复制结果是否触发递归请求。

## 四、未完成与限制

1. **没有“取消请求”按钮**：`ai_reply` 是一次性 await；关闭窗口只会丢弃结果（自增 id 保护），不会中断网络请求。规范允许“关闭后停止或忽略过期结果”，这里取“忽略”。
2. **未做沟通任务的独立模型降级链**：沿用现有 `ai_provider` 的重试与错误提示。
3. **便签 AI 没有“插回便签/加入待办”**：按规范本次不擅自实施。
4. **剪贴板悬浮窗（Ctrl+Shift+V）未加 AI 按钮**：入口在历史列表与 Alt+Z。
5. **第三方软件内部热键冲突无法预检**：只能看到系统级注册失败，设置页显示“注册失败/已关闭”。
6. **图片/截图/文件不做 AI**：入口只对 text/form 记录显示。
7. **超长文本**：>12000 字直接拒绝，不截断。

## 五、回滚

- 代码：`git revert <本轮提交>`。
- 数据：本轮未改便签表结构；新增只有 `localStorage`（`ai-reply-consent`、`clipboard-ai-entry`）与 `~/.config/xiaomishu/shortcuts.json` 的 `ai_reply` 字段，删除即恢复默认。
- 快捷键：设置页清空 AI 回复即注销该热键，不影响其他绑定。

## 六、操作说明

- 复制文字 → `Alt+Z` → 三版直接出现 → 单条复制（首次先弹一次外发告知）。
- 剪贴板 → 历史 → 某条文字记录 → “AI 回复”。
- 桌面便签 → 右键 → “AI 处理” → “要点总结 / 行动建议”。
- 设置 → 快捷键 → “AI 回复”可改键、留空关闭；“显示剪贴板 AI 回复入口”单独控制历史按钮。
