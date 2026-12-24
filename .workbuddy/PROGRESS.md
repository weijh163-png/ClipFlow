# 进度台账

唯一进度文件。状态即时更新。
`- [x]` 已验证 / `- [ ]` 未达 / HOLD 挂起（见文末表）。

## 任务块 B1：通用 AI 服务商 + 便携 exe（已收口 2026-12-23 21:19）

目标：在 Codex 最新代码上内置常用国产大模型与通用 OpenAI 兼容通道，并出一版便携 exe。
完成定义：24 预设可编译可用、OpenRouter 免费护栏与 DeepSeek 收费路径不变、设置页可选、便携 exe 与 zip 生成且含新代码。

- [x] `ai_provider.rs` 24 个 `ProviderPreset`，`group` 分组，`preset()` 单一数据源
- [x] `is_custom_provider()` 改排除法；`chat_completions_url()` 兼容 /v1~/v9、/api/v3、/api/paas/v4、/v2
- [x] `deepseek_client.rs` 保留 custom 服务保存的 base_url 与 model
- [x] `fast_ai.rs` 普通 AI 来源可跟随默认服务；快捷回复仍独立免费队列
- [x] `ai_match_engine.rs` + `lib.rs` 注册 `ai_provider_presets`
- [x] `decision_council/model_selection.rs` 去掉 provider 白名单
- [x] `ai-settings-panel.tsx` 分组下拉、动态模型输入、地址输入、通用收费提示
- [x] 验证 `ai_provider::` 27/27、`fast_ai::` 6/6、`model_selection::` 3/3、前端 42/42、`npm run build` 通过
- [x] 便携构建 `scripts/build-portable.ps1` 一次通过（2m52s），MSIX 签名校验通过
- [x] 产物 exe / zip / launcher / README 齐全，SHA256 已记录
- [x] exe 二进制特征串校验：豆包 / 蚂蚁百灵 / 通义千问 / MiniMax / TokenHub / 智谱 GLM / 自定义中转站 均在

收口结论：达成完成定义，停止动作。交付目录 `portable-build/finance-assistant-portable-20261223-211934/`。
未达项全部进 HOLD，不宣称「全验证完毕」。

## 任务块 B2：协作协议落地（已收口 2026-12-24 00:18）

目标：把用户 6 条规则固化成可执行载体，不扩范围、不追问。
完成定义：协议文件 + 进度文件存在；6 条各有可执行定义；HOLD 表收录现有挂起项；本次不派单且说明原因。

- [x] `WORK_PROTOCOL.md` 六条逐条可执行化，含派单价值自检模板与载体边界
- [x] `PROGRESS.md` 建立逐项打勾台账
- [x] B1 清单按可验证条目逐项补齐
- [x] HOLD 表录入 4 项现存阻塞，含阻塞原因 / 已尝试 / 解除条件 / 时间
- [x] 派单价值自答：本次无派单，单线程写 2 文件即达标，并行无增量价值

收口结论：达成完成定义，停止动作。不新增规范文件，不改造既有 memory 文件。

## 任务块 B3：大改前安全点（已收口 2026-12-24 19:55）

目标：把当前可用状态完整存成一个可一键回退的版本。
完成定义：源码、测试、文档、本地依赖全部入账；大文件与临时垃圾排除；生成带清晰标记的提交与回退标记。

- [x] `.gitignore` 排除 outputs（1.1G）、CICPA-Learning、obj、缓存、agent 临时目录
- [x] 63 个已改文件 + 未跟踪源码/测试/文档 + 本地依赖 `third_party/qrcodegen-1.8.0` 全部纳入
- [x] 协议与进度台账随版本一起保存，换智能体可读
- [x] 创建提交并打回退标记 `checkpoint-20261224-before-refactor`

收口结论：达成完成定义，停止动作。未推送远端。
回退方法：对智能体说「退回到 checkpoint-20261224-before-refactor」。

## 任务块 S1：股票分析模块 V2.0 升级（进行中）

目标：按《股票分析模块 V2.0》施工指令升级，不碰其他模块；保持轻量，不引入 Python 新环境，不部署本地模型。

总完成定义：CZSC 价格结构接入 + 统一观察/买入/卖出信号 + 四段真实历史验证 + 选股与个股研判页优化 + 交易明细与施工报告。

### S1.1 现有模块审计（已完成）
- [x] 股票模块现状：Rust `stock_research/*` 约 8300 行，旧算法族 `structure-5-confirmed`（B1/B2/B3 + 日线回放）
- [x] 数据源：全市场前复权日线 `market-library/daily.sqlite3`（腾讯证券，约 5581 只，覆盖到 2026-12-22），另有 `structures.sqlite3` 旧结构缓存
- [x] 值博率：既有「净值博率」公式与分位逻辑在 `market_odds.rs` 与前端 `stock-odds.tsx`；本次不改公式
- [x] 现有 Python sidecar（tradingagents / a-stock-data）保留不动；新算法全部 Rust 实现
- [x] CZSC 1.0.3 核实：MIT 许可，Rust workspace 9 个 crate，核心 `czsc-core`（FX/BI/ZS/CZSC）；强制依赖 `polars 0.52`，重量待实测

### S1.2 CZSC 接入（已完成 2026-12-24 21:20）
- [x] 引入 `czsc-core` 1.0.3（MIT），Cargo.toml 已加；依赖树拉动 `polars 0.52` 全家桶（24 个 polars crate），首次 `cargo check` 2m5s
- [x] 适配层 `stock_research/czsc_engine.rs`：本地 `Bar` → `RawBar` → `CZSC::new` → 笔/中枢摘要（可序列化）
- [x] 修复依赖引入触发的既有类型推断错误：`decision_council/quality_gate.rs` `out` 标注 `Vec<f64>`（一行，不涉逻辑）
- [x] 合成序列单测通过：`stock_research::czsc_engine` 2/2（空/单根返回 None；锯齿序列识别出笔）
- [x] 构建镜像落盘：`src-tauri/.cargo/config.toml` 使用 rsproxy（因 crates.io 直连 502）
- [x] 轻量化：`polars` 已彻底移除，Cargo.lock 中 0 条 polars；改为 `third_party/czsc-core` 精简副本（MIT，保留 CZSC/FX/BI/ZS 与 `get_zs_seq`，剔除 polars、python 绑定、Position/Event/Signal/Operate/State；结构判定源码与默认参数未改）
- [x] 真实日线结构识别通过：读取 `market-library/daily.sqlite3` 样本 600000/000001/300750/000926（各 260 根）→ 16~23 笔、2~5 中枢
- [ ] 包体 / 运行耗时实测（release 构建后记录）

### S1.3 统一信号引擎（未开始）
- [ ] 状态机：空仓 / 观察中 / 买入待执行 / 模拟持仓 / 卖出待执行 / 冷却
- [ ] 两条退出路径：CZSC 结构退出 + Chandelier Exit（22/22/3 基线）
- [ ] 信号唯一 ID、时间、价格、原因、算法版本、数据版本

### S1.4 真实历史验证（未开始）
- [ ] 时间切分 60/20/20，禁止重排
- [ ] V0~V4 递进对照 + 两个参考策略
- [ ] T+1、涨跌停、停牌、费用（佣金万三最低5元、双边滑点0.1%、印花税）
- [ ] 验收指标与上线门槛核对，报告 + 是否替换旧算法

### S1.5 选股与研判页（未开始）
- [ ] 选股：沿用默认条件（回撤≥30%、估值分位≤30%、值博率≥1.2、买点质量、无重大风险）
- [ ] 研判页：顶部结论、K线信号（黄观察/红买入/绿卖出）、价格吸引力、行业/公司/政策/公告研究、历史验证区
- [ ] 界面精简与性能（缓存、增量、分阶段展示）

## HOLD 挂起项

| 项 | 阻塞原因 | 已尝试 | 解除条件 | 记录时间 |
| --- | --- | --- | --- | --- |
| 24 个服务商预设真实 Key 联调 | 无用户 API Key，无法发起真实请求 | 设置页「测试连接」入口已做；离线单测 `ai_provider::` 27/27 | 用户提供 Key，或自行在设置页点「测试连接」 | 2026-12-23 |
| Rust lib 6 项既有测试失败 | 位于本次未改文件（clipboard_ai.rs / decision_council/models.rs / joint_ai.rs / shot_line.rs 陈旧断言），按最小侵入不修 | 单线程复核 573 passed / 6 failed，确认无新增回归 | 用户单独派「修遗留测试」块 | 2026-12-23 |
| `ai-settings-panel.tsx` eslint 严格规则报错（set-state-in-effect、no-explicit-any） | 与本次目标无关，属既有局部规范问题 | `npm run build` 与 `tsc -b` 本次改动文件 0 错误 | 用户派「lint 规范化」块 | 2026-12-23 |
| 便携 exe 真实 GUI 启动冒烟 | 未执行；环境未要求交互验证 | 构建脚本自带包完整性、MSIX 签名校验已过；exe 特征串校验通过 | 用户要求，或给出可确认的运行环境 | 2026-12-23 |
