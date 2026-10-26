//! 历史视角意图判别（口令 §2）。
//!
//! 三种模式：
//! - `auto`（默认）：由本模块按议题文本自动判定是否启用；
//! - `on`：用户手动强制开启，**优先于自动判定**；
//! - `off`：用户手动强制关闭，**优先于自动判定**。
//!
//! 自动判定的设计原则（口径 §2 明列）：
//! - **应启用**：人生选择、职业变动、创业合伙、权衡进退、领导用人、
//!   竞争谈判、组织治理等有显著历史决策可比性的问题；
//! - **不应启用**：财务对账、Excel 技术故障、纯代码调试等。
//!
//! 自动判定采用**双层**：先跑本地确定性规则（快、免费、可测），
//! 再在规则不确定时交给模型判定（由上层 `candidate` 调用）。
//! 规则优先是为了让"Excel 对账不启用"这类边界有**可回归测试**的确定行为，
//! 而不是每次都靠模型心情。

use rusqlite::Connection;
use serde_json::{json, Value};

use super::{MODE_AUTO, MODE_OFF, MODE_ON};

/// 判定结果。
#[derive(Debug, Clone, PartialEq)]
pub struct IntentVerdict {
    /// 是否建议启用历史镜鉴。
    pub enabled: bool,
    /// 判据来源，便于用户理解与审计。
    pub reason: String,
    /// 命中的判据分类。
    pub category: String,
    /// 置信档位：`rule`（本地规则确定）/ `model`（模型判定）/ `user`（用户手动）。
    pub origin: String,
}

/// 强启用信号：人生/职业/创业/合伙/进退/用人/谈判/治理类。
///
/// 这些词是"决策类型"词，命中即高度可类比历史。
const STRONG_ENABLE: &[(&str, &[&str])] = &[
    (
        "career_choice",
        &[
            "跳槽", "辞职", "离职", "转行", "转岗", "换工作", "换行业", "职业选择",
            "职业发展", "要不要走", "留下还是走", "去大厂", "考公", "考编", "读研",
            "读博", "选专业", "offer", "跳槽还是", "创业还是", "稳定还是",
        ],
    ),
    (
        "entrepreneurship",
        &[
            "创业", "开公司", "自己干", "合伙", "合伙人", "股东", "入股", "融资",
            "天使轮", "被收购", "工商登记", "开店", "小生意", "个体户", "独立执业",
            "自由职业", "接单",
        ],
    ),
    (
        "strategic_pivot",
        &[
            "进退", "是否继续", "要不要放弃", "止损", "继续还是", "收缩还是扩张",
            "转型还是", "坚守还是", "退出市场", "关停", "砍掉", "收缩业务",
            "进还是退", "何时收手", "止损点",
            // 补充（2026-10-25 验收发现）："稳扎稳打 vs all-in"这类表述
            // 是最典型的战略进退问题，原词表覆盖不到，会被误判为"无法确定"。
            "稳扎稳打", "all-in", "all in", "allin", "收缩战线", "继续还是",
            "要不要收缩", "聚焦还是", "扩张还是", "是否扩张", "投入还是",
            "主攻还是", "二选一", "押注", "集中资源", "资源集中", "打法调整",
        ],
    ),
    (
        "people_management",
        &[
            "用人", "授权", "管人", "带团队", "团队管理", "下属", "员工去留",
            "提拔", "换人", "裁员", "招聘负责人", "任命", "放权", "集权", "分权",
            "空降", "接班人", "leader", "总监", "高管",
        ],
    ),
    (
        "negotiation_conflict",
        &[
            "谈判", "谈判桌", "议价", "压价", "合同条款", "分成", "利润分配",
            "股权比例", "竞标", "投标", "竞对", "竞争对手", "商业竞争", "抢单",
            "渠道争夺", "价格战", "反垄断", "独家",
        ],
    ),
    (
        "org_governance",
        &[
            "组织调整", "架构调整", "并购", "整合", "重组", "集团管控", "授权体系",
            "制度设计", "集权分权", "治理", "权责", "汇报线", "事业部", "分公司管控",
        ],
    ),
];

/// 强禁用信号：纯技术/账务/工程任务，没有"人如何抉择"的结构。
///
/// 口径 §8 明确要求："与历史无关的 Excel 对账问题（自动模式不应乱启用）"。
const STRONG_DISABLE: &[(&str, &[&str])] = &[
    (
        "excel_ops",
        &[
            "excel", "表格", "工作表", "透视表", "函数公式", "vlookup", "xlookup",
            "sumif", "sheet", "xlsx", "csv 导入", "单元格", "筛选", "冻结窗格",
            "合并单元格", "导入报错", "公式报错",
        ],
    ),
    (
        "reconciliation",
        &[
            "对账", "对帐", "账实不符", "差额", "勾稽", "流水核对", "往来核对",
            "开票金额", "发票核对", "税额核对", "余额核对", "试算平衡",
        ],
    ),
    (
        "code_debug",
        &[
            "报错", "编译失败", "编译错误", "调试", "debug", "崩溃", "死锁",
            "内存泄漏", "接口报错", "null", "undefined", "异常堆栈", "堆栈",
            "代码怎么写", "重构", "单元测试",
            // 补充（2026-10-25 验收发现）："编译器该怎么改"这类措辞
            // 原词表覆盖不到，会漏判为纯技术任务。
            "编译器", "类型不满足", "类型不匹配", "trait bound", "编译不过",
            "报错码", "报错信息", "这段代码", "函数怎么写", "e0277", "e0599",
            "e0308", "泛型", "生命周期", "所有权", "borrow checker", "怎么改代码",
        ],
    ),
    (
        "system_fault",
        &[
            "打不开", "白屏", "闪退", "安装失败", "启动不了", "连不上", "端口占用",
            "配置错了", "环境变量", "依赖装不上", "编译不通过",
        ],
    ),
];

/// 本地规则判定。
///
/// 返回 `None` 表示规则无法确定（需模型补充判定）。
pub fn rule_verdict(issue: &str) -> Option<IntentVerdict> {
    let text = issue.to_lowercase();
    if text.trim().is_empty() {
        return None;
    }

    let mut disable_hits: Vec<(&str, &str)> = Vec::new();
    for (category, words) in STRONG_DISABLE {
        for w in *words {
            if text.contains(w) {
                disable_hits.push((category, w));
                break;
            }
        }
    }
    let mut enable_hits: Vec<(&str, &str)> = Vec::new();
    for (category, words) in STRONG_ENABLE {
        for w in *words {
            if text.contains(w) {
                enable_hits.push((category, w));
                break;
            }
        }
    }

    // 禁用信号更具体（技术/账务词表窄），命中即直接禁用。
    // 但如果同时命中强启用信号（例如"创业要不要用 Excel 记账"），
    // 仍以强启用为准 —— 因为决策本身是人生抉择，Excel 只是背景。
    if !enable_hits.is_empty() && disable_hits.is_empty() {
        let (cat, w) = enable_hits[0];
        return Some(IntentVerdict {
            enabled: true,
            reason: format!("命中人生/经营决策类关键词「{w}」，与历史决策结构可类比"),
            category: cat.to_string(),
            origin: "rule".into(),
        });
    }
    if !disable_hits.is_empty() && enable_hits.is_empty() {
        let (cat, w) = disable_hits[0];
        return Some(IntentVerdict {
            enabled: false,
            reason: format!("命中纯技术/账务任务关键词「{w}」，无「人如何抉择」结构，不启用"),
            category: cat.to_string(),
            origin: "rule".into(),
        });
    }
    if !enable_hits.is_empty() && !disable_hits.is_empty() {
        let (ecat, ew) = enable_hits[0];
        let (_, dw) = disable_hits[0];
        return Some(IntentVerdict {
            enabled: true,
            reason: format!(
                "同时命中决策类「{ew}」与技术类「{dw}」；决策本身具备历史可比性，启用历史镜鉴"
            ),
            category: ecat.to_string(),
            origin: "rule".into(),
        });
    }
    // 两侧都没命中：交给模型判。
    None
}

/// 综合判定：用户手动优先，其次规则，最后模型（由上层传入）。
pub fn resolve(
    mode: &str,
    rule: Option<IntentVerdict>,
    model: Option<IntentVerdict>,
) -> IntentVerdict {
    if mode == MODE_ON {
        return IntentVerdict {
            enabled: true,
            reason: "用户手动开启历史镜鉴（优先于自动判定）".into(),
            category: "user_forced".into(),
            origin: "user".into(),
        };
    }
    if mode == MODE_OFF {
        return IntentVerdict {
            enabled: false,
            reason: "用户手动关闭历史镜鉴（优先于自动判定）".into(),
            category: "user_forced".into(),
            origin: "user".into(),
        };
    }
    rule.or(model).unwrap_or(IntentVerdict {
        enabled: false,
        reason: "自动判定未得出明确结论，且模型未给出可类比的历史决策结构，默认不启用".into(),
        category: "unknown".into(),
        origin: "rule".into(),
    })
}

// ── 会话状态持久化 ──────────────────────────────────────────────

/// 读取会话的模式与最近判定结果。
pub fn session_state(conn: &Connection, session_id: &str) -> Result<Value, String> {
    let mode: String = conn
        .query_row(
            "SELECT mode FROM dc_hist_lens_state WHERE session_id=?1",
            params![session_id],
            |r| r.get(0),
        )
        .unwrap_or_else(|_| MODE_AUTO.to_string());
    let last = conn
        .query_row(
            "SELECT enabled,reason,category,origin,issue_digest,decided_at
             FROM dc_hist_lens_state WHERE session_id=?1",
            params![session_id],
            |r| {
                Ok(json!({
                    "enabled": r.get::<_, i64>(0)? != 0,
                    "reason": r.get::<_, String>(1)?,
                    "category": r.get::<_, String>(2)?,
                    "origin": r.get::<_, String>(3)?,
                    "issue_digest": r.get::<_, String>(4)?,
                    "decided_at": r.get::<_, i64>(5)?,
                }))
            },
        )
        .ok();
    Ok(json!({
        "session_id": session_id,
        "mode": mode,
        "last_decision": last,
    }))
}

/// 设置会话模式。允许会话中途切换（口径 §2）。
pub fn set_mode(conn: &Connection, session_id: &str, mode: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO dc_hist_lens_state(session_id,mode,decided_at) VALUES(?1,?2,?3)
         ON CONFLICT(session_id) DO UPDATE SET mode=excluded.mode",
        rusqlite::params![session_id, mode, super::store::now()],
    )
    .map_err(|e| format!("保存历史镜鉴模式失败：{e}"))?;
    Ok(())
}

/// 记录一次自动判定结果。
pub fn record_verdict(
    conn: &Connection,
    session_id: &str,
    verdict: &IntentVerdict,
    issue_digest: &str,
) -> Result<(), String> {
    conn.execute(
        "UPDATE dc_hist_lens_state
         SET enabled=?2, reason=?3, category=?4, origin=?5, issue_digest=?6, decided_at=?7
         WHERE session_id=?1",
        rusqlite::params![
            session_id,
            verdict.enabled as i64,
            verdict.reason,
            verdict.category,
            verdict.origin,
            issue_digest,
            super::store::now()
        ],
    )
    .map_err(|e| format!("记录历史镜鉴判定失败：{e}"))?;
    Ok(())
}

use rusqlite::params;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excel_reconciliation_issue_is_not_enabled() {
        let v = rule_verdict("帮我核对一下这个月的银行流水和发票对账，差额对不上").unwrap();
        assert!(!v.enabled, "Excel/对账类议题不应启用历史镜鉴");
        assert_eq!(v.origin, "rule");
    }

    #[test]
    fn excel_formula_debug_issue_is_not_enabled() {
        let v = rule_verdict("这个 excel 表格的透视表刷新报错，vlookup 查不到值").unwrap();
        assert!(!v.enabled);
    }

    #[test]
    fn career_choice_issue_is_enabled() {
        let v = rule_verdict("要不要放弃现在稳定的工作去创业，我先纠结一下").unwrap();
        assert!(v.enabled, "职业/创业抉择应启用");
    }

    #[test]
    fn partnership_issue_is_enabled() {
        let v = rule_verdict("和朋友合伙开公司，股权比例和利润分配怎么谈").unwrap();
        assert!(v.enabled);
    }

    #[test]
    fn hiring_and_delegation_is_enabled() {
        let v = rule_verdict("要不要提拔下属当新部门负责人，授权范围怎么定").unwrap();
        assert!(v.enabled);
    }

    #[test]
    fn strategic_pivot_is_enabled() {
        let v = rule_verdict("这块业务连亏半年，是继续还是收缩退出").unwrap();
        assert!(v.enabled);
    }

    #[test]
    fn negotiation_is_enabled() {
        let v = rule_verdict("和大客户谈判合同条款，价格和分成都想争").unwrap();
        assert!(v.enabled);
    }

    #[test]
    fn user_override_beats_rule_in_both_directions() {
        let rule = Some(IntentVerdict {
            enabled: false,
            reason: "规则".into(),
            category: "c".into(),
            origin: "rule".into(),
        });
        let on = resolve(MODE_ON, rule.clone(), None);
        assert!(on.enabled && on.origin == "user");
        let off = resolve(MODE_OFF, Some(IntentVerdict { enabled: true, ..rule.unwrap() }), None);
        assert!(!off.enabled && off.origin == "user");
    }

    #[test]
    fn ambiguous_issue_defers_to_model() {
        assert!(rule_verdict("帮我看看这个方案").is_none());
        let model = IntentVerdict {
            enabled: true,
            reason: "模型判定".into(),
            category: "m".into(),
            origin: "model".into(),
        };
        let v = resolve(MODE_AUTO, None, Some(model));
        assert!(v.enabled && v.origin == "model");
    }

    #[test]
    fn ambiguous_without_model_defaults_to_disabled() {
        let v = resolve(MODE_AUTO, None, None);
        assert!(!v.enabled);
    }

    #[test]
    fn mixed_signal_prefers_decision_dimension() {
        let v = rule_verdict("创业要用的 excel 表格到底怎么设计").unwrap();
        assert!(v.enabled, "决策本质是创业，Excel 只是背景");
    }
}
