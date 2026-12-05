//! 三种决策模式（口令 §8）。
//!
//! 模式决定「谁参与、按什么顺序」，不决定分析质量。
//! 默认永远是 `STANDARD_EXPERT` —— 用户不选就不该多花钱、多等时间。

use serde_json::Value;

/// 模式 A：标准专家决策。**默认**。
pub const STANDARD_EXPERT: &str = "STANDARD_EXPERT";
/// 模式 B：专家决策 + 双镜鉴复议。用户主动选择。
pub const EXPERT_PLUS_DUAL_REVIEW: &str = "EXPERT_PLUS_DUAL_REVIEW";
/// 模式 C：双镜鉴独立决策。用户主动选择，跳过专家完整流程。
pub const DUAL_LENS_ONLY: &str = "DUAL_LENS_ONLY";

/// 默认模式。
pub const DEFAULT_MODE: &str = STANDARD_EXPERT;

/// 全部合法模式。
pub const ALL_MODES: &[&str] = &[STANDARD_EXPERT, EXPERT_PLUS_DUAL_REVIEW, DUAL_LENS_ONLY];

/// 模式显示名（给界面用，说人话）。
pub fn display_name(mode: &str) -> &'static str {
    match mode {
        STANDARD_EXPERT => "标准专家决策",
        EXPERT_PLUS_DUAL_REVIEW => "专家 + 双镜鉴复议",
        DUAL_LENS_ONLY => "双镜鉴独立决策",
        _ => "标准专家决策",
    }
}

/// 一句话说明。界面上直接展示，不写技术术语。
pub fn one_line(mode: &str) -> &'static str {
    match mode {
        STANDARD_EXPERT => "由常规专家委员会讨论，最快出结论。",
        EXPERT_PLUS_DUAL_REVIEW => "先由专家委员会拿出方案，再让毛选方法论和历史抉择两个视角分别复审、互相挑刺，最后合并成一份建议。",
        DUAL_LENS_ONLY => "跳过常规专家流程，直接由毛选方法论和历史抉择两个视角独立分析、交叉讨论后给出方案。",
        _ => "",
    }
}

/// 模式是否启用双镜鉴。
pub fn uses_lens(mode: &str) -> bool {
    matches!(mode, EXPERT_PLUS_DUAL_REVIEW | DUAL_LENS_ONLY)
}

/// 模式是否需要先跑完整专家委员会。
pub fn needs_expert_committee(mode: &str) -> bool {
    matches!(mode, STANDARD_EXPERT | EXPERT_PLUS_DUAL_REVIEW)
}

/// 归一化：未知值一律退回默认模式，**不报错、不阻断**。
pub fn normalize(mode: &str) -> &'static str {
    if ALL_MODES.contains(&mode) {
        match mode {
            STANDARD_EXPERT => STANDARD_EXPERT,
            EXPERT_PLUS_DUAL_REVIEW => EXPERT_PLUS_DUAL_REVIEW,
            DUAL_LENS_ONLY => DUAL_LENS_ONLY,
            _ => DEFAULT_MODE,
        }
    } else {
        DEFAULT_MODE
    }
}

/// 给镜鉴角色的模式约束描述。不同模式下镜鉴的任务不同。
pub fn lens_constraint(mode: &str, lens_role: &str) -> String {
    match mode {
        EXPERT_PLUS_DUAL_REVIEW => {
            if lens_role == crate::decision_council::skill_adapter::registry::ROLE_MAO {
                "本轮是复议：专家委员会已经给出过一版方案。\
                 你要独立看这份方案，指出它漏掉了什么、哪条建议在当前资源下执行不了，\
                 然后给出你的修订意见。不要为了附和而附和，也不要为反对而反对。"
                    .to_string()
            } else {
                "本轮是复议：专家委员会已经给出过一版方案。\
                 你要从历史结构相似的选择里，指出这份方案可能忽略的长期代价、\
                 利益变化和时机问题。找不到贴切案例就直说，不要硬套。"
                    .to_string()
            }
        }
        DUAL_LENS_ONLY => {
            "本轮没有专家委员会的前置结论，你要独立成案。\
             另一位镜鉴角色会独立给出他的方案，你们会在下一轮互相质询。\
             现在不要猜测他的结论，先按你自己的方法把问题分析透。"
                .to_string()
        }
        _ => "标准专家模式不启用镜鉴。".to_string(),
    }
}

/// 四轮审议的轮次（口令 §9）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Round {
    /// 第一轮：完全独立。两个镜鉴互不知道对方结论。
    Independent,
    /// 第二轮：交叉质询。
    CrossChallenge,
    /// 第三轮：定向修订。
    Revision,
    /// 第四轮：综合决策。
    Synthesis,
}

impl Round {
    pub fn label(&self) -> &'static str {
        match self {
            Round::Independent => "独立初稿",
            Round::CrossChallenge => "交叉质询",
            Round::Revision => "定向修订",
            Round::Synthesis => "综合决策",
        }
    }
    /// 模式 B 与 C 都要走全四轮；顺序固定。
    pub fn order() -> Vec<Round> {
        vec![
            Round::Independent,
            Round::CrossChallenge,
            Round::Revision,
            Round::Synthesis,
        ]
    }
}

/// 一次镜鉴运行的落库记录骨架。
#[derive(Debug, Clone)]
pub struct LensRun {
    pub id: String,
    pub session_id: String,
    pub mode: String,
    pub round: String,
    pub role_id: String,
    /// 本次实际加载的 Skill ID 列表。
    pub skill_ids: Vec<String>,
    /// 提示词快照（完整 system，可回溯）。
    pub prompt_snapshot: String,
    /// 模型原始回答，一字不改。
    pub raw_reply: String,
    /// 解析降级状态：STRUCTURED / REPAIRED / PROSE_KEPT / EMPTY
    pub parse_state: String,
    /// 结构化结果（可能为 null）。
    pub parsed: Value,
    /// 路由是否由模型决定。
    pub routed_by_model: bool,
    pub created_at: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_mode_is_standard() {
        assert_eq!(DEFAULT_MODE, STANDARD_EXPERT);
        assert_eq!(normalize("乱写的"), STANDARD_EXPERT);
        assert_eq!(normalize(""), STANDARD_EXPERT);
    }

    #[test]
    fn standard_mode_does_not_use_lens() {
        assert!(!uses_lens(STANDARD_EXPERT), "标准模式不得启用镜鉴");
        assert!(uses_lens(EXPERT_PLUS_DUAL_REVIEW));
        assert!(uses_lens(DUAL_LENS_ONLY));
    }

    #[test]
    fn dual_lens_only_skips_expert_committee() {
        assert!(!needs_expert_committee(DUAL_LENS_ONLY));
        assert!(needs_expert_committee(STANDARD_EXPERT));
        assert!(needs_expert_committee(EXPERT_PLUS_DUAL_REVIEW));
    }

    #[test]
    fn every_mode_has_a_plain_language_description() {
        for m in ALL_MODES {
            assert!(!display_name(m).is_empty());
            assert!(!one_line(m).is_empty(), "{m} 缺一句话说明");
        }
    }

    #[test]
    fn lens_constraint_differs_between_modes() {
        let b = lens_constraint(EXPERT_PLUS_DUAL_REVIEW, "practice_strategy_advisor");
        let c = lens_constraint(DUAL_LENS_ONLY, "practice_strategy_advisor");
        assert!(b.contains("复议"), "模式 B 应说明是复议");
        assert!(c.contains("独立成案"), "模式 C 应说明独立成案");
        assert_ne!(b, c);
    }

    #[test]
    fn independent_round_must_not_leak_the_other_side() {
        // 第一轮约束里不能出现对方内容
        let c = lens_constraint(DUAL_LENS_ONLY, "historical_decision_researcher");
        assert!(c.contains("不要猜测他的结论"), "第一轮必须明确禁止猜测对方结论");
    }

    #[test]
    fn four_rounds_in_fixed_order() {
        let o = Round::order();
        assert_eq!(o.len(), 4);
        assert_eq!(o[0], Round::Independent);
        assert_eq!(o[3], Round::Synthesis);
    }
}
