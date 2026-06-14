# 发票对账工具 — 10项优化设计文档

> 日期: 2026-06-14 | 版本: v1 | 状态: 设计定案

---

## 概述

对发票对账工具（`invoice_db.rs` + `invoice-recon-app.tsx`）进行 10 项优化，覆盖匹配精度、数据模型、AI 集成、统计准确性四个维度。

---

## 一、快速修复项（4项）

### #1 & #7 — R3 跨期匹配增加语义检查

**影响范围**: `run_invoice_recon()` R3 循环 / `run_tax_recon()` R3 循环

**当前行为**: R3 只检查方向 + 金额容差 + 日期容差，无语义过滤

**目标行为**: R3 增加词元重叠阈值 **≥ 0.10**（10%），低于 10% 的跨期匹配被拒绝

**实现**:
```rust
// R3 中新增（发票vs银行 和 税额vs用友 两处）：
let inv_tokens = cn_tokens(inv_sum);
let bk_text = format!("{} {}", bk_cp, bk_sum);
let bk_tokens = cn_tokens(&bk_text);
if !inv_tokens.is_empty() && !bk_tokens.is_empty() {
    let hits = inv_tokens.iter().filter(|t| bk_tokens.contains(t)).count();
    if hits as f64 / inv_tokens.len().max(bk_tokens.len()) as f64 < 0.10 {
        continue;
    }
}
```

---

### #6 — 数据库路径迁移至 %APPDATA%

**影响范围**: `db_path()` 函数

**当前行为**: `current_exe().parent()/invoice_recon.db`

**目标行为**: `%APPDATA%/com.xiaomishu.efficiency-tools/invoice_recon.db`

**实现**:
```rust
fn db_path() -> PathBuf {
    if let Some(data_dir) = dirs_next::data_dir() {
        let dir = data_dir.join("com.xiaomishu.efficiency-tools");
        let _ = std::fs::create_dir_all(&dir);
        return dir.join("invoice_recon.db");
    }
    // 回退
    std::env::current_exe().ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("invoice_recon.db")
}
```

---

### #9 — 匹配率双指标

**影响范围**: `ReconSummary` / `TaxReconSummary` 结构体 + 前端展示

**当前行为**: `matched*2/(inv+bank)*100` 单指标

**目标行为**:
- `发票匹配率 = matched_inv / total_invoices * 100`
- `银行匹配率 = matched_bank / total_bank_txns * 100`
- `综合匹配率 = matched / (matched + unmatched_inv + unmatched_bank) * 100`

**变更**:
- `ReconSummary` 增加 `invoice_match_rate` 和 `bank_match_rate` 字段
- 前端 StatCard 展示三个指标替代原来的单一 `match_rate`

---

## 二、中难度项（3项）

### #2 — 客户别名归一化

**影响范围**: `run_invoice_recon()` / `run_tax_recon()` 匹配循环

**当前行为**: 纯词元匹配，南京大学 ≠ 南大

**目标行为**: 在 R1/R2 匹配前，先用灵犀对账引擎的实体归一化处理摘要和对方单位

**复用模块**: `reconciliation.rs` 的以下函数需要改为 `pub`:
- `load_entity_db()` → 加载 `snapshots/entity_db.json`
- `extract_entity_names(text: &str)` → 提取实体名称
- `normalize_entity(name: &str)` → 归一化到标准名称

**匹配流程变更**:
```
1. 引擎启动时加载 entity_db
2. 对每条发票/银行/税额条目：
   a. 从 summary + counterparty 中 extract_entity_names
   b. normalize_entity 归一化
   c. 归一化后的实体名追加到匹配文本中
3. 执行常规 cn_tokens 匹配（现在能匹配到归一化后的别名）
```

**entity_db 路径**: 随 #6 一并迁移到 `%APPDATA%` 目录

---

### #5 — matched 布尔值 → 到账金额

**影响范围**: Invoice 结构体 / DB 表 / 匹配逻辑 / AR 统计 / 前端

**DB 迁移**:
```sql
ALTER TABLE invoices ADD COLUMN paid_amount REAL NOT NULL DEFAULT 0;
```

**Invoice 结构体增加**:
```rust
pub paid_amount: f64,  // 累计到账金额
```

**匹配后更新逻辑**:
```rust
// 替代原来的 SET matched=1
// 改为累加到账金额
UPDATE invoices SET paid_amount = paid_amount + matched_bank_amount
  WHERE id = ?1;
// 完全核销时
UPDATE invoices SET matched = 1, status = 'paid'
  WHERE id = ?1 AND paid_amount >= amount;
// 部分核销时
UPDATE invoices SET status = 'partial'
  WHERE id = ?1 AND paid_amount > 0 AND paid_amount < amount;
```

**AR 统计调整**:
- `get_ar_aging`: `WHERE matched=0` → `WHERE paid_amount < amount`
- `get_invoice_stats_by_counterparty`: unpaid 计算改为 `amount - paid_amount`

**前端变更**:
- 发票列表状态列增加「部分到账」（黄色标签）
- 增加「到账金额」列显示 `paid_amount`

---

### #8 — 红冲发票匹配（R0 预处理）

**影响范围**: `run_invoice_recon()` 开头新增 R0 阶段

**目标行为**:
```
R0 红冲预处理（R1 之前执行）
  ┌─ 筛选 status='cancelled' + direction='out' 的发票
  └─ 对每张红冲发票，在正常发票中匹配：
     金额精确相等（分位）+ 对方单位相同 + 日期差≤90天
     → match_type = "红冲核销"
     → 双方同时标记 matched
     → 不需要银行流水参与
     置信度：0.95
```

**匹配类型标签**: 前端用灰色标签展示「红冲核销」

---

## 三、大难度项（2项）

### #3 — AI 辅助匹配

**影响范围**: `ai_match_engine.rs` + `invoice_db.rs` + 前端

**复用策略**: `ai_match_engine.rs` 已有 A1(知识库)/A2(DeepSeek)/A3(金额组合) 三级引擎

**新增入口函数**:

```rust
// 发票 vs 银行流水
pub async fn ai_further_match_invoice(
    unmatched_invoices: Vec<Invoice>,
    unmatched_bank: Vec<BankTransaction>,
    session_id: String,
) -> Result<AiMatchOutput, String>

// 发票税额 vs 用友税额
pub async fn ai_further_match_tax(
    unmatched_tax: Vec<TaxEntry>,
    unmatched_invoices: Vec<Invoice>,
    session_id: String,
) -> Result<AiMatchOutput, String>
```

**内部流程**（复用现有 A1→A2→A3）:
1. 数据适配：`Invoice`/`TaxEntry`/`BankTransaction` → 统一中间格式
2. A1 知识库：FTS5 全文搜索 `summary_aliases` + `customer_aliases`
3. A2 DeepSeek：语义匹配推荐
4. A3 金额组合：拆分合并尝试
5. 返回推荐列表 + 未匹配项统计

**Tauri 命令**:
```
ai_match_invoice   → 发票vs银行 AI 补配
ai_match_tax       → 税额vs发票 AI 补配
```

**前端交互**:
- 对账结果页底部增加「🤖 AI 智能补配」按钮
- 点击后显示 loading 态，返回推荐列表
- 每条推荐有「确认」/「拒绝」按钮
- 确认的推荐写入知识库（学习）

---

### #4 — 一对多/多对一拆分合并匹配（R5）

**影响范围**: `run_invoice_recon()` + `run_tax_recon()` 的 R4 之后新增 R5

**目标行为**:
```
R5 组合金额匹配
  按对方单位分组未匹配项（N≤5 的组才处理）
  
  N对1（多发票→一流水）：
    同对方 + 同方向的 N 张发票金额之和 = 某流水金额（精确到分）
    + 发票日期跨度 ≤ 30天
    → 合并匹配，confidence: 0.75, type: "合并匹配(N合1)"
  
  1对M（一发票→多流水）：
    同对方 + 同方向的 M 笔流水金额之和 = 某发票金额（精确到分）
    + 流水日期跨度 ≤ 30天
    → 拆分匹配，confidence: 0.75, type: "拆分匹配(1拆M)"
```

**实现策略**:
- 按 `(counterparty, direction)` 分组
- 每组 ≤5 条才执行 subset-sum（DFS 搜索）
- 组合数 ≥2 且 ≤5
- 超限组跳过，避免组合爆炸

**DB 变更**: `match_results` 的 `invoice_id` / `bank_txn_id` 改为支持一对多关联：

方案：N对1 时，为每张发票各创建一条 match_result（共享同一个 bank_txn_id）；不改变表结构，复用现有外键。`match_type` 字段标识为「合并匹配(3合1)」等。

**前端展示**: DataTable 中「合并匹配」行可展开，显示参与组合的所有子条目明细。

---

## 四、实施顺序

```
Phase 1 ─ 快速修复（预估 1h）
  #1  R3 语义检查
  #7  税额 R3 语义检查
  #6  DB 路径迁移
  #9  match_rate 双指标

Phase 2 ─ 中难度项（预估 3h）
  #2  客户别名归一化
  #8  红冲发票匹配
  #5  matched→到账金额

Phase 3 ─ 大难度项（预估 5h）
  #4  拆分合并匹配 R5
  #3  AI 辅助匹配

Phase 4 ─ 联调测试（预估 2h）
  端到端测试 + 便携版打包
```

---

## 五、涉及文件

| 文件 | Phase 1 | Phase 2 | Phase 3 |
|------|---------|---------|---------|
| `src-tauri/src/invoice_db.rs` | ✓ | ✓ | ✓ |
| `src-tauri/src/lib.rs` | — | — | ✓ (命令注册) |
| `src-tauri/src/ai_match_engine.rs` | — | — | ✓ |
| `src-tauri/src/reconciliation.rs` | — | ✓ (pub export) | — |
| `src/invoice-recon-app.tsx` | ✓ (指标) | ✓ (部分回款) | ✓ (AI按钮) |
