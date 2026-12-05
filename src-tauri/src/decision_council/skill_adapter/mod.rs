//! 开源 Skill 适配层。
//!
//! # 为什么需要这一层
//!
//! 在 Codex / Claude Code 里装好 Skill，**不等于**财务小秘书能调用。
//! 那些 Skill 是给「会自己读文件的 agent 宿主」设计的；本应用是 Windows 桌面程序，
//! 必须自己完成三件事：
//!
//! 1. **注册** —— 记录每个 Skill 的来源、Commit SHA、许可证、适用与不适用场景；
//! 2. **路由** —— 按议题挑 2—4 个方法，不把 25 个全塞给模型；
//! 3. **加载** —— 把选中 Skill 的真实正文送进提示词，而不是只送一个名字。
//!
//! # 不做的事
//!
//! - 不在运行时联网下载或更新 Skill（版本固定，更新需重新审查）；
//! - 不把 Skill 里的命令行示例当系统命令执行；
//! - 不引入第二套模型配置或另建 API 服务。

pub mod loader;
pub mod prompt;
pub mod registry;
pub mod router;

use registry::SkillMeta;

/// 一次「准备完毕」的调用上下文。
#[derive(Debug, Clone)]
pub struct PreparedContext {
    /// 完整系统提示词（已含全局规则 / 角色职责 / 模式约束 / Skill 正文）。
    pub system: String,
    /// 实际加载的 Skill（用于落库与界面展示「用到了哪些方法」）。
    pub skills: Vec<SkillMeta>,
    /// 路由是否由模型决定。false 表示走了本地关键词降级。
    pub routed_by_model: bool,
}

/// 为某个镜鉴角色准备一次调用。
///
/// `model_pick` 是模型路由返回的原始文本（可为 `None`，表示模型不可用或未调用）。
/// 模型返回垃圾时自动回退到本地关键词打分 —— **不阻断**（口令 §10）。
pub fn prepare(
    role: &str,
    issue: &str,
    mode_constraint: &str,
    model_pick: Option<&str>,
) -> PreparedContext {
    let routed_by_model = model_pick.and_then(router::parse_route).is_some();
    let skills = if role == registry::ROLE_MAO {
        router::resolve(issue, model_pick)
    } else if role == registry::ROLE_HISTORY {
        // 历史侧只有两个 Skill，且它们互补（一个管核验、一个管推演），
        // 全部加载并不浪费：合计约 17 KB，远小于毛选单个方法的量级。
        registry::history_skills()
    } else {
        Vec::new()
    };

    let system = if role == registry::ROLE_MAO {
        prompt::mao_system(mode_constraint, &skills)
    } else {
        prompt::history_system(mode_constraint, &skills)
    };

    PreparedContext {
        system,
        skills,
        routed_by_model,
    }
}

/// 毛选角色：只做路由（先把候选清单给模型，拿到结果后再调 `prepare`）。
pub fn mao_candidates(issue: &str, limit: usize) -> Vec<String> {
    router::candidates(issue, limit)
}

/// 毛选角色：路由提示词。
pub fn mao_route_prompt(issue: &str, ids: &[String]) -> String {
    router::route_prompt(issue, ids)
}

/// 供界面展示：某角色启用了哪些 Skill。
pub fn enabled_skill_names(role: &str) -> Vec<String> {
    registry::for_role(role)
        .iter()
        .map(|m| format!("{}（{}）", m.display_name, m.skill_id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepare_mao_loads_real_skill_body() {
        let ctx = prepare(registry::ROLE_MAO, "团队内耗严重，项目推不动", "", None);
        assert!(!ctx.skills.is_empty());
        assert!(ctx.skills.len() <= 4, "不得超过 4 个：{}", ctx.skills.len());
        // 系统提示词里必须有真实正文
        assert!(ctx.system.contains("【本次实际加载的分析方法"));
        assert!(ctx.system.len() > 8000);
        assert!(!ctx.routed_by_model, "未给模型结果时应标记为本地降级");
    }

    #[test]
    fn prepare_never_loads_all_twenty_five() {
        let ctx = prepare(registry::ROLE_MAO, "随便一个议题", "", None);
        assert!(ctx.skills.len() < 25, "不得全量加载");
    }

    #[test]
    fn prepare_history_loads_both_complementary_skills() {
        let ctx = prepare(registry::ROLE_HISTORY, "要不要辞职创业", "", None);
        assert_eq!(ctx.skills.len(), 2);
        let ids: Vec<&str> = ctx.skills.iter().map(|m| m.skill_id.as_str()).collect();
        assert!(ids.contains(&"shiji-tongjian-decisions"));
        assert!(ids.contains(&"yi-shi-wei-jian"));
    }

    #[test]
    fn prepare_marks_model_routing_when_pick_is_valid() {
        let ctx = prepare(
            registry::ROLE_MAO,
            "议题",
            "",
            Some(r#"["tan-gangqin", "zuzhi-jiupian-zhenduan"]"#),
        );
        assert!(ctx.routed_by_model);
        let ids: Vec<&str> = ctx.skills.iter().map(|m| m.skill_id.as_str()).collect();
        assert_eq!(ids, vec!["tan-gangqin", "zuzhi-jiupian-zhenduan"]);
    }

    #[test]
    fn prepare_survives_garbage_model_pick() {
        let ctx = prepare(registry::ROLE_MAO, "合伙人利益分配", "", Some("我无法回答"));
        assert!(!ctx.routed_by_model);
        assert!(!ctx.skills.is_empty(), "模型路由失败必须回退到本地打分");
    }

    #[test]
    fn unknown_role_yields_empty_skills_but_still_safe_prompt() {
        let ctx = prepare("someone_else", "议题", "", None);
        assert!(ctx.skills.is_empty());
        assert!(ctx.system.contains("【应用全局规则"));
    }
}
