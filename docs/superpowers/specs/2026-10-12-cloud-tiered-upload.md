# 云端对账分层上传最终方案（银行 + 发票/联合）

版本：v3 合并最终版。第一部分为银行云端（已并入 `2026-10-12-cloud-tiered-upload-audit.md` 全部审计修订）；第二部分为本次新增的发票/联合云端。两份审计文档均保留为决策记录，**本文档为唯一实施依据**。未改动任何源码。

## 0. 一页结论

两条云端路径犯的是同一个错：**把本地已经算清楚的结果，连同原始证据一起全量传给云端**。银行路径把已确认的本地匹配全量上传（3,088 条、2 片、470.92 秒）；发票路径把已被 `confirmed` 组覆盖、以及明确 `excluded` 的记录同样全量上传。

解法一致、分层键不同：**银行按本地评分分层，发票/联合按"confirmed 覆盖 + 项目级平衡"分层**。A 层只传摘要不传原始证据，3 MB 单片额度留给真正需要 AI 判断的记录。

三条不可跳过的配套机制：候选生成与锁定解耦（银行）、superseded 作废（银行）、占用检测补盲（银行）。发票路径的候选池已按 `confirmed` 过滤，不存在银行那样的耦合问题，但有三处它独有的新风险（见 §15）。

## 第一部分 银行云端

### 1. 目标与非目标

目标：降低上云载荷与分片数，摆脱"数据量大时免费版不稳"；匹配结论零回退。

非目标：不新增匹配算法；不替换本地引擎；不改变"AI 提案 → 本地 validate → 人工确认"闭环；不改金额判定口径（整数分、方向、日期）。

### 2. 根因（均已定位）

1. **全量上传**：上传计划覆盖 book + bank 全部行，本地已匹配行照样上传，仅被标记"不可占用"（`cloud_recon_tools.rs:272`、`290`、`296`）。
2. **分片时关闭压缩**：分片路径显式移除 `text_dictionary`，改发完整字面原文，并附加 `source_evidence`（每行完整原始单元格）与 `source_schemas`（`:298`、`307-312`）。数据越大越不压缩，传输量超线性增长。
3. **评分被丢弃**：本地引擎早已产出 `score / confidence / match_type`（`reconciliation.rs:438`、`959/979/994/1016/1032`），转 `LocalPair` 时全部丢失（`cloud_reconciliation.rs:314-318`）。`local_locked` 因此把 score=100 与 score=55 一视同仁锁死，两种行又一视同仁全量上传。
4. **解析告警推翻全部**：`parser_errors` 非空时所有本地匹配被 flag 送 AI 重审（`:350-352`、`545-546`）。

字节量反推：openrouter 单片上限 3,000,000 字节（`ai_batch.rs:packet_limit`），3,088 行一片装不下、两片装得下 ⇒ 每行约 1.0–1.9 KB（含原始单元格证据），取中位 1.2 KB。

### 3. 现状事实基线（改动不得破坏）

| 事实 | 位置 |
|---|---|
| 本地先跑确定性基线再上云 | `cloud_reconciliation.rs:284` |
| validate：置信度合法 + 方向一致 + 金额分合计相等 + 日期有效 + ID≤12 去重 | `cloud_reconciliation.rs:465-497` |
| 占用检查在 apply_response（`local_locked` / `reserved`），不在 validate | `:555`、`569` |
| confidence < 0.90 → pending 人工确认 | `:601` |
| 本地 match_type 分级：learned_alias 100 / exact 70–100 / tolerance 70 / cross-period 65 / summary 55 | `reconciliation.rs:959/979/994/1016/1032` |
| MAX_PARTS=3、MAX_ROWS=500、TARGET_BYTES=96_000、packet_limit 160 KB（非 openrouter）/ 3 MB（openrouter） | `ai_batch.rs` |
| 轮次上限 = MAX_ROUNDS(24) × 路由模型数 | `ai_review_budget.rs:8`、`cloud_recon_tools.rs:403` |
| `find_combinations` 本地 DFS：最多 5 条、30 候选、50,000 次搜索 | `cloud_recon_tools.rs:114` |
| 分片已按 `年-月:凭证号` 聚簇；bank 侧无凭证号时 key 退化为 id | `ai_batch.rs:20-33`、`cloud_recon_tools.rs:275` |
| `read_source_rows` 读工作簿快照，不依赖分片 scope | `cloud_recon_tools.rs:111`、`160-172` |
| 解析争议未解决时禁止 `confirm_local` / `forget_local`（安全闸门，必须保留） | `cloud_reconciliation.rs:830-835` |
| `LocalPair` 属 `Session`，经 SQLite 持久化 | `:145`、`:1049-1055` |
| 每片字节数已落入 `tool_audit.payload_bytes` | `cloud_recon_tools.rs:324` |

### 4. 最终架构

#### 4.1 三层分级

| 层 | 判定条件 | 上传内容 | 锁定 | AI 权限 |
|---|---|---|---|---|
| **A 高置信** | `score ≥ 90`，或命中 `confirmed_local`（人工已确认） | **极简摘要**：id、金额分、方向、日期、match_type、`source_sheet`、`source_row`。**不传原始单元格** | 锁定 | 仅在有明确反证时以 `flagged_local_match_ids` 质疑；质疑后用 `read_source_rows` 按需拉证据 |
| **B 待判** | `score < 90` 的本地匹配（tolerance 70 / cross-period 65 / summary 55）+ 全部未匹配行 | 完整字段 + source_evidence | **不锁定** | 可推翻重配，须给出更高置信替代组并通过 validate |
| **C 信息不足** | 缺金额、缺日期、格式异常 | 不上传 | — | 直接转人工队列 |

A 层摘要必须带 `source_sheet` 与 `source_row`：`read_source_rows` 按 sheet + 行号区间取数，没有坐标 AI 无从按需拉取。

#### 4.2 两个必须解耦的判定

原实现把三件事绑在 `local_locked` 一个集合上，放开 B 层会同时改变三处行为。分层后拆成两个独立判定：

| 判定 | 含义 | A 层 | B 层 |
|---|---|---|---|
| **锁定** | 不可被 AI 重配 | 是 | 否 |
| **参与候选生成** | 是否进入 `find_combinations` 默认候选池（`:212`）与 `cross_chunk_candidates` 目标集（`:314`） | 否 | 否 |

B 层默认也不参与候选生成，仅在 AI 主动传 `candidate_ids` 时纳入（工具已支持该入参）。不解耦的后果：候选集合膨胀 → `cross_chunk_candidates` 载荷回升、`候选超过30条拒绝执行`（`:218-222`）更易触发，**分层省下的量被吃回去**。

#### 4.3 superseded（被替代）状态

AI 建议应用时，凡与其占用同一批行的未锁定本地配对，标记 `superseded`：从 `local_pairs` 展示集合与锁定集合中移除，仅在审计中留痕。`cloud_recon_local_matches` 同步过滤 superseded。不做此状态的后果：同一批行同时出现在原本地匹配和 AI 匹配两组，界面双占用展示。

### 5. 载荷与提示词策略

- A 层条目在载荷中单独成段，注明"已本地确认，仅在发现明确反证时质疑，不得为凑匹配率推翻"。
- `scope_policy` 增加：A 层记录不在本片范围内，如需核对请用 `read_source_rows` 按需调取，不要断言其无对应。
- B 层沿用现有"金额精确相等、方向一致、不凑数、信息不足留待核实"口径，补一句：推翻 B 层原配必须给出更高置信的替代组。
- `cross_chunk_candidates` 只对 B 层未匹配行生成。

### 6. 八项改动（按依赖顺序）

| # | 改动 | 依赖 | 风险 | 验收 |
|---|---|---|---|---|
| 1 | `LocalPair` 透传 `score`、`match_type`，**新字段带反序列化默认值** | 无 | 低 | 加载改造前的历史会话成功 |
| 2 | A 层摘要补 `source_sheet` + `source_row` | 1 | 低 | 对任一 A 层条目成功调起 `read_source_rows` |
| 3 | `confirmed_local` 命中的配对归 A 层并锁定 | 1 | 低 | 人工确认过的配对永不被 AI 重配 |
| 4 | 候选生成范围与锁定范围解耦（§4.2） | 1 | 中 | `cross_chunk_candidates` 目标数与改造前同量级 |
| 5 | B 层不锁定 + `superseded` 状态 + 展示过滤 | 1、4 | 中 | 被替代的原配对不再出现在本地匹配列表 |
| 6 | `confirm_local` / `restore_local` / `confirm` 三条路径的占用检测纳入未锁定 B 配对 | 5 | 中 | 构造双占用场景，三条路径均被拒绝 |
| 7 | `parser_errors` 改为按受影响 sheet/行精确 flag；**保留 `:830-835` 禁止人工确认闸门** | 无 | 中 | 单行解析告警不再 flag 全量；争议未解决时 `confirm_local` 仍被拒 |
| 8 | 银行侧聚簇 key 改为 `年-月+金额段` 或对手方 | 无 | 中 | 银行侧出现真实簇边界切分，跨片候选回归通过 |

**实施红线：第 5 项不得早于第 4、6 项完成。**

### 7. 定量目标与验收标准（银行）

| 指标 | 现状 | 目标 | 验收方式 |
|---|---|---|---|
| 上云载荷总量 | ≈3.7 MB（3,088 行反推） | ≤1.0 MB | `tool_audit.payload_bytes` 求和 |
| 分片数 | 2 片 | 1 片 | `batch_summary.completed_batches` |
| 端到端耗时 | 470.92 s | ≤200 s | 同数据同通道复跑 |
| 匹配结论 | 记-5070 待确认 / 记-5172 应用 / 解析误报 0 / 原匹配误报 0 | **必须完全一致** | 逐条比对原验收记录 |

### 8. 灰度与回退（银行）

- 灰度开关：分层上传与全量上传并存，默认沿用旧模式，验证通过再切默认。
- 回退条件：`completed_batches` 未下降；或匹配结论不一致；或 B 层被推翻后无更高置信替代（空转）；或出现双占用展示。
- 回退动作：关闭开关即回现状；分层不改变已落库数据，`superseded` 仅作展示过滤。

---

## 第二部分 发票/联合云端

### 9. 与银行路径的关键差异（先读这张表，不要照抄第一部分）

| 维度 | 银行云端 | 发票/联合云端 |
|---|---|---|
| 入口 | `review_tools::request`（`cloud_reconciliation.rs:1006`） | `joint_ai::request_progress` → `request_batched`（`joint_ai.rs:171-208`、`108-169`） |
| 分层键 | 数值评分 `score`（0–100） | **布尔覆盖**：`remaining_dimensions(entry)` 是否为空（`joint_ai.rs:45-52`） |
| 已确认的载体 | `local_pairs` + `flagged_local` | `Group{status="confirmed"}`，来源 `local_auto` / `invoice_netting` / `ledger_offset` / `manual` / `ai_batch_reservation` |
| AI 结果落地方式 | 直接 applied/confirmed | **一律 `status="suggested"` 需人工确认**（`joint_ai.rs:147`、`560-568`），不存在自动核销 |
| 候选池耦合 | **有**（`find_combinations` 按 `local_locked` 过滤，`:212`） | **无**（`search_invoices` 按 `free()` 只排除 confirmed 组，`joint_amount_engine.rs:74`、`317`） |
| 字典压缩 | 分片路径**关闭**（`:298`） | **全程保留**（`cell_dictionary`，`joint_ai.rs:29-44`、`209-227`） |
| 原始证据 | `source_evidence.cells` 每行全量 | 同样每行全量（`joint_ai.rs:84`），**但未走字典** |
| 传输 ID 压缩 | 无 | 长 ID 映射为 `J0001` 短号（`:179-184`） |
| 跨片占用预留 | `reserved` 集合 | 已接受组写入 `working.groups` 为 `ai_batch_reservation`（`:147`） |
| 已知容量基线 | 3,088 条 2 片 470.92 s | 1,026 条整表 1 批 46.97 s；1,029 条 1 批 90.25 s |

### 10. 根因（发票/联合）

1. **已确认与已排除记录全量上传**：`request_batched` 的排序把"待复核的收入/税分录→待复核发票→其余"排为 0/1/2 三档（`:110`），**第 2 档仍然进分片计划**。已被 `confirmed` 组覆盖、以及 `excluded` 非空的记录，照样占用 3 MB 额度与分片数。
2. **原始证据未走字典**：`source_evidence` 的 `cells` 是原始字符串数组（`:84`），而 `entries` 与 `original_excel` 都走了 `cell_dictionary`。证据部分是载荷里**唯一未压缩的大块**。
3. **发票侧无法聚簇**：聚簇 key 对非 invoice 侧取 `年月:凭证号`，**invoice 侧退化为 id**（`:112`、`:116`）→ 发票每张自成一单元，只能等分二分。
4. **项目级平衡信息未被用于减载**：`Subject` 已按 `维度+名称` 汇总 `invoice_cents / book_cents / invoice_count / book_count`（`joint_amount_engine.rs:307-308`），但只在本地规则里用，没有参与上传决策。一个已经"票额=账额"且记录全被 confirmed 覆盖的项目，整块都在白传。

### 11. 三层分级（发票/联合）

| 层 | 判定条件 | 上传内容 | AI 权限 |
|---|---|---|---|
| **A 已确认** | `remaining_dimensions(e)` 为空**且** `excluded` 为空（所有维度均被 confirmed 组覆盖）；或所属 `Subject` 票额=账额且全部记录已被 confirmed 覆盖 | **极简摘要**：id、side、已确认维度、cents、tax、voucher、file/sheet/row。**不传 cells** | 仅可提疑（issues），不可重配；需要时用 `read_rows`（≤20 条）或 `read_original`（≤20 行）按需拉取 |
| **B 待判** | `remaining_dimensions` 非空 | 完整字段 + source_evidence（含 cells） | 完整复核，`submit_groups` / `review_candidates` 提交，一律 suggested 待人工确认 |
| **C 已排除** | `excluded` 非空 | **只传 id 与排除原因**，不进分片、不占额度 | 不得匹配（与 SYSTEM 中"excluded 记录不可匹配"一致） |

`Subject` 级摘要化是本路径独有的减载手段：按 `维度+名称` 汇总后，整个项目可折叠为一条摘要（含票额、账额、张数、笔数），AI 需要细节时按 id 拉取。

### 12. 载荷与提示词策略

- A 层摘要单独成段，注明"已由本地整数分核对并人工可撤销，仅在发现明确反证时在 issues 提出，不得重配、不得写缺账结论"。
- `invoice_review_facts` 的 `already_confirmed_dimensions` 语义不变（收入未匹配不等于税额未匹配），A 层化不得削弱该区分。
- `scope_policy` 增加：A 层记录不在本片范围内，需要原文时用 `read_rows` / `read_original` 按需调取。
- `source_evidence` 的 cells **改为走 `cell_dictionary` 索引**（与 entries 同一字典，零信息损失）——这是纯压缩改动，不改变任何语义，是本路径性价比最高的一项。
- `calculated_cross_chunk_candidates` 继续只对 B 层 pending 生成（现有逻辑已限定，`joint_ai.rs:89-96`），不需要额外解耦。

### 13. 改动清单（发票/联合）

| # | 改动 | 依赖 | 风险 | 验收 |
|---|---|---|---|---|
| J1 | 分片计划剔除 A 层与 C 层；A 层以极简摘要入载荷，C 层只传 id+原因 | 无 | 中 | 3,000 条级数据不再拆到 3 片 |
| J2 | A 层摘要补 `file/sheet/row`（`read_rows`/`read_original` 的定位依据） | J1 | 低 | 对任一 A 层条目成功调起两个工具之一 |
| J3 | `source_evidence.cells` 改走 `cell_dictionary` 索引 | 无 | 低 | 同数据载荷字节下降；单元格内容逐项解码一致 |
| J4 | `Subject` 级摘要化（票额=账额且全覆盖的项目折叠为一条） | J1 | 中 | 折叠项目的解码摘要与展开数据逐项一致 |
| J5 | 发票侧聚簇 key 改为 `期间+项目`（项目为空时退化为 `期间+客商`，再为空才用 id） | 无 | 中 | 发票侧出现真实簇边界切分；组合场景回归通过 |
| J6 | 持久化字段扩展带 `#[serde(default)]`（沿用 `Review.subjects` / `learned_rules` 先例，`joint_reconciliation.rs:71-74`） | J1、J4 | 低 | 改造前的历史 Review 加载成功 |

**红线：J2 不得晚于 J1 上线**——没有坐标的 A 层摘要等于把已确认记录变成 AI 看不见的孤岛，只能提疑无法核证。

### 14. 定量目标与验收标准（发票/联合）

| 指标 | 现状 | 目标 | 验收方式 |
|---|---|---|---|
| 上云载荷总量 | 1,026–1,029 条整表 1 批 | 同等数据下载荷下降 ≥50% | `ai_audit` 中 `batch_start.payload_bytes` 求和 |
| 分片数 | 整表 1 批（1,000 条级） | 3,000 条级仍为 1 批 | `batch_summary.completed_batches` |
| 端到端耗时 | 46.97 s（1,026 条）/ 90.25 s（1,029 条组合） | 不劣化 | 同数据同通道复跑 |
| **关键场景必须仍成立** | 记-0594 一笔收入对应 31 张发票、26,699.11 元恢复成功；两张收入差异 20,568.62 / 44,238.96 正确列示；税额无剩余 | **必须完全一致** | 逐条比对原验收记录 |
| 已确认组不可更改 | SYSTEM 明令"已有 confirmed 组不可更改" | 不被任何分层改动破坏 | A 层化后 confirmed 组内容逐项不变 |

### 15. 发票/联合路径独有的新风险（第一部分没有）

1. **三处 group 状态机需同步**：`merge_answer` 的冲突标注只作用于 `origin=="ai" && status=="suggested"` 的组（`joint_ai.rs:582-592`）；`request_batched` 的候选回填只认 `status=="suggested"`（`:141`、`:151`）；`free()` 只排除 `status=="confirmed"`（`joint_amount_engine.rs:74`）。若分层引入新的组状态或新的来源标识，**这三处必须同步修改**，漏一处就会出现"本地认为已核销、候选池仍可占用"或反之。
2. **AI 结果本就要人工确认，分层不得让"提疑"变成"静默"**：A 层化之后，已确认记录若真有错，AI 只能在 issues 里提。必须保证 issues 里的每一条都能在界面定位到具体记录（现有 `mentions_id` / `source_label` 机制已做到，`:60-64`、`:198-206`，不要破坏）。
3. **`joint_review_ai` 的并发守卫只比 groups**（`:535-537`）：云端核对期间本地分组变化即拒绝。分层改变了载荷但不改变该语义；若顺手改了 groups 结构，此守卫的比较基准会变，需回归。

## 16. 统一验证方法（两条路径通用，无需改代码即可取数）

1. **先取基线再动手**：银行读 `MatchSummary.match_rate`（`reconciliation.rs:436`）；发票读 `Review.subjects` 与 `groups` 中各状态占比（`joint_reconciliation.rs:39-47`、`62-75`）。这两个数字直接决定收益上限：银行命中率低于 50% 应先补规则；发票侧若 confirmed 覆盖率低于 40%，分层收益同样不足以覆盖改造风险。
2. 跑一次现有真实任务，读 `tool_audit.payload_bytes`（银行，`cloud_recon_tools.rs:324`）与 `ai_audit.batch_start.payload_bytes`（发票，`joint_ai.rs:129`），校验 1.2 KB/行（银行）与发票侧实际每行字节。
3. 改造后跑同一份数据，对比总字节、分片数、耗时与**逐条匹配结论**。
4. 补回归：`packet_limit` / `MAX_PARTS` / `payload_bytes` 两条路径**均无任何测试断言**，容量上限路径无回归保护，改造时应各补一个。

## 17. 统一灰度策略

- 两条路径各自独立开关，互不耦合；默认沿用全量上传，验证通过再切默认。
- 任一路径出现"匹配结论变化"或"关键场景不再恢复"，立即回退该路径，不影响另一条。
- 回退均为纯配置动作，不改变任何已落库数据（银行的 `superseded`、发票的 A 层摘要均只影响传输与展示）。

## 18. 风险与未验证假设

- **85% 银行命中率、发票 confirmed 覆盖率均为假设**，须实测替换；不达标则优先补本地规则而非实施分层。
- **A 层不传原始证据** ⇒ "金额相同但主体错配"这类错误 AI 抓不到。两条路径皆是刻意权衡，不是疏漏。
- **放开银行 B 层锁定**可能让 AI 推翻本已正确的 tolerance 匹配；缓解手段是替换必须通过 validate 且置信度更高。发票路径无此风险（AI 结果一律 suggested）。
- **耗时目标均为外推值**，含"单片不再触发超时"这一乐观假设；免费版负载波动不受控。
- **未实测**：`source_evidence` 在两条路径真实大表中的字节占比；openrouter（3 MB）与 deepseek（160 KB，约 19 倍差）的实跑对比；发票侧 `cell_dictionary` 化后的实际压缩率。
- **J5 与银行第 8 项都会改变分片边界**，需重跑跨片/跨候选回归。

## 19. 落地顺序总览

银行：1 → 2/3/4 → 5 → 6 → 7/8。
发票：J3/J5/J6（纯压缩与聚簇，无状态机风险）→ J1 → J2 → J4。
两条路径可并行，但**不要在同一版本里同时放开银行 B 层锁定与发票分层**——一旦结论出现偏差，无法判断是哪一条路径引入的。
