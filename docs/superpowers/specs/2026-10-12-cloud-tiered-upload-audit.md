# 分层上传方案审计与完善建议

对象：`docs/superpowers/specs/2026-10-12-cloud-tiered-upload.md`。方法：逐条把方案断言对回最新代码，重点验证三项可行性——"本地评分是否真的可得""A 层不传证据是否真的可被 AI 按需拉取""放开 B 层锁定会不会破坏既有冲突检测"。结论：**方向成立、可落地，但原方案有 3 处会导致功能回归的缺口和 1 处会削弱安全设计的表述，必须先补再实施。**

## 一、方案中站得住的部分

1. **评分确实可得**：本地引擎产出 `score/confidence/match_type`（`reconciliation.rs:438`、`959/979/994/1016/1032`），只是在转 `LocalPair` 时被丢弃（`cloud_reconciliation.rs:314-318`）。透传即可，不写新算法。
2. **A 层不传原始证据在技术上可行**：`read_source_rows` 工具直接读 `s.originals` 工作簿快照，按 sheet + 行号区间取数（`cloud_recon_tools.rs:111`、`160-172`），**不依赖分片 scope**。`search_transactions` 同样作用于全量工作会话（`:179-189`）。因此"按需拉取"机制现成。
3. **银行侧无法按簇切分的判断成立**：bank 行无凭证号，聚簇 key 退化为 id（`cloud_recon_tools.rs:275`），`split_weighted_bounded` 找不到 key 边界，只能等分二分（`ai_batch.rs:20-33`）。
4. **A 层摘要约 0.1 KB/条的估算合理**（id + 金额分 + 方向 + 日期 + match_type）。

## 二、会导致功能回归的缺口（必须先补）

### 缺口1：A 层摘要没有坐标，AI 无法按需拉证据

`read_source_rows` 的入参是 `side / sheet / start_row / count`。A 层若只给金额与日期，AI 无法推断行号，"按需拉取"落空。

**修正**：A 层摘要补 `source_sheet` 与 `source_row` 两个整数，约 +30 字节/条，即可让 AI 精确拉取。原表行号在 `SourceRecord.source` 中已有，取之即得。

### 缺口2：候选池与锁定范围强耦合，放开 B 层会把省下的量吃回去

- `find_combinations` 默认候选池排除 `local_locked` 行（`cloud_recon_tools.rs:212`）；
- `cross_chunk_candidates` 只对未锁定行生成，且每片最多 40 个 target（`:314`）；
- 候选超过 30 条时直接返回"请先搜索"，拒绝执行（`:218-222`）。

放开 B 层锁定后，这两个集合同时膨胀：本地 DFS 次数上升（便宜），但 `cross_chunk_candidates` 的载荷回升、`limited` 分支更易触发 → **分层省下的传输量可能被候选生成吃回去**。

**修正**：把"是否参与候选生成"与"是否锁定"**解耦**成两个独立判定。A 层不参与候选生成、保持锁定；B 层允许被重配，但默认也不参与候选生成，只在 AI 主动提供 `candidate_ids` 时纳入（工具本就支持该入参）。

### 缺口3：B 层被 AI 替代后，原配对不会作废

AI 用 B 层行组成新匹配并 applied 后，原 `local_pairs` 里的 B 配对仍存在、且未被 flag——而 `cloud_recon_local_matches` 只过滤 `flagged_local`（`cloud_reconciliation.rs:1078`）。结果：**同一批行同时出现在原本地匹配和 AI 匹配两组里**，界面重复展示，人工确认时更无法判断该信哪个。

**修正**：引入 `superseded`（被替代）状态。AI 建议应用时，凡与其占用同一批行的未锁定本地配对，标记 superseded，从 `local_pairs` 展示与锁定集合中移除，仅在审计中留痕。`cloud_recon_local_matches` 同步过滤 superseded。

### 缺口4：人工确认路径存在占用冲突盲区

`update_decision` 的 confirm 分支用 `local_locked` 加 decisions 内其他 applied/confirmed 的占用做冲突检测（`:914-937`）；`restore_local` 也只查 decisions（`:883-895`）。B 层放开后，未锁定的 B 原配对**既不进 `local_locked`，也不在 decisions 中** → 人工确认一条 B 配对时，冲突检测漏判，可能产生双占用。

**修正**：把"未锁定的 B 层配对"也纳入 `confirm_local` / `restore_local` / `confirm` 三条路径的占用检测集合。

## 三、一处会削弱安全设计的表述（必须改写）

原方案第 4 项写"取消 `parser_errors` 导致的全量 flag"。但 `:830-835` 有明确安全语义：**解析争议未解决时禁止 `confirm_local` / `forget_local`，防止用人工确认绕过原始字段校验**。这条闸门必须保留。

**修正表述**：只把"parser_errors 非空 → 全部本地匹配 flag 送 AI 重审"改为"按受影响 sheet/行范围精确 flag"（`:548-552` 已有按 `parse_findings` 定位受影响行的逻辑可复用）；**"parser_errors 非空时禁止人工确认"这条一律不动**。

## 四、方案未覆盖的两件事

### 1. 会话持久化兼容

`LocalPair` 是 `Session` 的字段（`:145`），`cloud_recon_load` 从 SQLite 反序列化（`:1049-1055`）。新增 `score`、`match_type`、`superseded` 等字段**必须带反序列化默认值**，否则历史会话加载直接失败。

### 2. 人工确认的本地匹配必须归入 A 层

`confirm_local` 落库的 `confirmed_local`（`:849-857`）是最高价值信号，且被别名学习直接消费（`cloud_alias_learning.rs:143`）。这些配对应归入 A 层、保持锁定、绝不允许被 AI 推翻——原方案未提。

### 3. 发票/联合云端是另一套代码，不在本方案射程内

银行云端走 `review_tools::request`（`cloud_reconciliation.rs:1006`）；发票/联合云端是独立实现 `joint_ai.rs`（`:108-170`），自带 `chunk_payload`、`request_batched`、复用同一 `packet_limit` 与 600 秒超时，并把 `payload_bytes` 记入 `ai_audit`（`:129`）。**同样的 3 MB/160 KB 上限与同样的"整表优先"逻辑，但不共享本方案的任何改动。** 发票侧大数据量场景需另立一份对应方案，不能默认被本方案覆盖。

## 五、修订后的改动清单（八项，按依赖顺序）

| # | 改动 | 依赖 | 风险 |
|---|---|---|---|
| 1 | `LocalPair` 透传 `score`、`match_type`（带反序列化默认值） | 无 | 低 |
| 2 | A 层摘要补 `source_sheet` + `source_row` | 1 | 低 |
| 3 | `confirmed_local` 命中的配对归 A 层并锁定 | 1 | 低 |
| 4 | 候选生成范围与锁定范围解耦（新增独立判定） | 1 | 中 |
| 5 | B 层不锁定 + `superseded` 状态 + 展示过滤 | 1、4 | 中 |
| 6 | 三条人工路径的占用检测纳入未锁定 B 配对 | 5 | 中 |
| 7 | parser_errors 改为按范围精确 flag，保留"禁止人工确认"闸门 | 无 | 中 |
| 8 | 银行侧聚簇 key 改为 `年-月+金额段` 或对手方 | 无 | 中 |

原方案中的灰度开关与"匹配结论零回退"验收标准**不变**，且因缺口 3、4 的存在，这两条标准比原方案更重要：superseded 与占用检测写错，会直接体现为"结论变化"。

## 六、结论

- 方案可以实施，但**不是原方案那样 5 项、互不干扰**。缺口 2 与缺口 3 是硬依赖：不做候选解耦，分层收益会被候选生成抵消；不做 superseded，放开 B 层会直接产生双占用展示。
- 实施顺序必须是 1 → 2/3/4 → 5 → 6，最后 7、8。**不要先放开 B 层锁定**，那是在没有冲突检测保护的情况下释放自由度。
- 前置门槛不变：先读 `MatchSummary.match_rate`（`reconciliation.rs:436`）确认真实本地命中率。命中率不足 50% 时，分层收益不足以覆盖缺口 2–4 的改造风险，应优先补本地规则覆盖率而不是做本方案。
- 发票/联合云端路径需另行立项，不在本方案范围内。
