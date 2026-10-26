//! Skill 注册表：每个已引入 Skill 的可追溯元数据。
//!
//! 口令 §7.1 要求保存 Skill ID、显示名称、所属角色、来源仓库、Commit SHA、
//! 许可证、主入口、版本、适用场景、不适用场景、来源文件路径、是否启用。
//! 这里全部落库（`dc_skill_registry`），并且**从打包资产里真实解析**适用场景，
//! 而不是手写一段看似合理的说明。

use super::loader;

/// 毛选方法论镜鉴角色（稳定 ID，沿用既有角色体系）。
pub const ROLE_MAO: &str = "practice_strategy_advisor";
/// 历史抉择镜鉴角色（稳定 ID）。
pub const ROLE_HISTORY: &str = "historical_decision_researcher";

/// 毛选 Skill 包（主来源）。
pub const MAO_REPO: &str = "https://github.com/kangarooking/mao-selected-works-skill";
pub const MAO_SHA: &str = "5058fe41ad7acd8e04cc53de96a57a91938b67d1";
pub const MAO_LICENSE: &str = "MIT";

/// 历史核心 Skill（原文核验与证据分级）。
pub const SHIJI_REPO: &str = "https://github.com/zhuyep/shiji-tongjian-decisions";
pub const SHIJI_SHA: &str = "ecec599e743b40495f4d71452b902855cc72c816";
pub const SHIJI_LICENSE: &str = "MIT（原创代码与技能说明）；第三方古籍文本另按维基文库条款，未打包";

/// 历史推演增强 Skill（局面分类 + 沙盘推演）。
pub const LEARN_REPO: &str = "https://github.com/GreatXiaoRY/LearnFromHistory-skill";
pub const LEARN_SHA: &str = "1db6ec5cbc563cfed0ce2cbff0133a21bc227d40";
pub const LEARN_LICENSE: &str = "MIT";

/// 一个已注册的 Skill。
#[derive(Debug, Clone)]
pub struct SkillMeta {
    pub skill_id: String,
    pub display_name: String,
    pub owner_role: String,
    pub repo: String,
    pub commit_sha: String,
    pub license: String,
    /// 主入口相对路径（打包目录内）。
    pub entry_file: String,
    /// 附加载入的文件（方法细节、提示模板、案例库等）。
    pub aux_files: Vec<String>,
    pub version: String,
    /// 从 `SKILL.md` frontmatter 的 description 真实解析而来。
    pub when_to_use: String,
    /// 从正文「不要使用的场景 / 边界」段落截取；取不到则为明示的空说明。
    pub when_not_to_use: String,
    pub enabled: bool,
}

/// 毛选 25 个 Skill 的 slug 与中文名。
///
/// 中文名取自源仓库 `README.md` 的真实对照表（已逐条核对），
/// 不是按拼音或字面猜测。
const MAO_SKILLS: &[(&str, &str)] = &[
    ("bianzheng-pingheng", "辩证平衡"),
    ("buduicheng-zhanlue", "不对称战略"),
    ("chengqianbihou-zhibing-jiuren", "惩前毖后、治病救人"),
    ("chijiuzhan-san-jieduan", "三阶段持久战"),
    ("cong-zhanzheng-xuexi-zhanzheng", "在行动中学习"),
    ("diaocha-yanjiu", "调查研究法"),
    ("fangxia-baofu-kaidong-jiqi", "放下包袱开动机器"),
    ("jianmiezhan-jizhong-bingli", "集中优势兵力"),
    ("lianglei-maodun", "两类矛盾"),
    ("maodun-fenxi", "矛盾分析法"),
    ("maodun-techuxing", "矛盾特殊性原则"),
    ("neiyin-juedinglun", "内因决定论"),
    ("qunzhong-luxian", "群众路线循环"),
    ("shijian-renshilun", "实践认识论"),
    ("shiliuzijue", "十六字诀"),
    ("shishiqiushi-sigao", "实事求是信息加工法"),
    ("tan-gangqin", "弹钢琴工作法"),
    ("tongyi-zhanxian-duli", "统一战线中的独立自主"),
    ("xingxingzhihuo-genjudi", "星星之火与根据地建设"),
    ("yiban-gebie-zhidao", "一般号召与个别指导"),
    ("youxiao-goutong-wenti-jiuej", "有效沟通与问题解决"),
    ("zhanlue-miaoshi-zhanshu-zhongshi", "战略藐视、战术重视"),
    ("zhanlue-zhanshu-bianzheng", "战略战术辩证法"),
    ("zhudongxing-linghuoxing-jihuaxing", "主动性、灵活性、计划性"),
    ("zuzhi-jiupian-zhenduan", "组织纠偏诊断"),
];

/// 从正文里截「不要用 / 边界」那一段，最多 200 字。
///
/// 取不到就返回明示的空说明 —— **不允许**为了让字段好看而编造一句边界。
fn extract_boundary(body: &str) -> String {
    let markers = ["## B — 边界", "### 不要使用的场景", "## 安全边界", "在下列场景不要触发"];
    for m in markers {
        if let Some(pos) = body.find(m) {
            let after = &body[pos + m.len()..];
            let end = after.find("\n## ").unwrap_or(after.len().min(600));
            let seg = after[..end].trim();
            if !seg.is_empty() {
                return seg.chars().take(200).collect();
            }
        }
    }
    String::new()
}

/// 从入口路径里取文件名（去掉扩展名），用于在 `INDEX.md` 里查说明。
fn display_slug_of(entry: &str) -> &str {
    entry
        .rsplit('/')
        .next()
        .unwrap_or("")
        .trim_end_matches(".md")
}

fn build(entry: &str, display: &str, role: &str, repo: &str, sha: &str, lic: &str, ver: &str, aux: Vec<String>) -> SkillMeta {
    let raw = loader::get(entry).unwrap_or("");
    let fm = loader::frontmatter(raw);
    // 三级回退，覆盖源仓库格式不统一的情况（实测仅 11/25 带 frontmatter）：
    // 1) SKILL.md 的 description 折叠块
    // 2) SKILL.md 的 description 单行
    // 3) INDEX.md 的统一一句话说明
    let when_to_use = fm
        .and_then(|f| loader::block_field(f, "description"))
        .or_else(|| fm.and_then(|f| loader::scalar_field(f, "description")))
        .or_else(|| loader::index_description(display_slug_of(entry)))
        .unwrap_or_default();
    let when_not_to_use = extract_boundary(loader::body_without_frontmatter(raw));
    SkillMeta {
        skill_id: display.to_string(), // 占位，调用方覆盖
        display_name: display.to_string(),
        owner_role: role.to_string(),
        repo: repo.to_string(),
        commit_sha: sha.to_string(),
        license: lic.to_string(),
        entry_file: entry.to_string(),
        aux_files: aux,
        version: ver.to_string(),
        when_to_use,
        when_not_to_use,
        enabled: true,
    }
}

/// 毛选角色的全部 Skill（25 个）。
pub fn mao_skills() -> Vec<SkillMeta> {
    MAO_SKILLS
        .iter()
        .map(|(slug, name)| {
            let mut m = build(
                &format!("mao/{slug}.md"),
                name,
                ROLE_MAO,
                MAO_REPO,
                MAO_SHA,
                MAO_LICENSE,
                "2026-05-02",
                vec![],
            );
            m.skill_id = (*slug).to_string();
            m
        })
        .collect()
}

/// 历史角色的 Skill（核心核验 + 推演增强，共 2 个）。
pub fn history_skills() -> Vec<SkillMeta> {
    let mut shiji = build(
        "history/shiji/SKILL.md",
        "史鉴人生抉择（原文核验与证据分级）",
        ROLE_HISTORY,
        SHIJI_REPO,
        SHIJI_SHA,
        SHIJI_LICENSE,
        "v0.1.0",
        vec![
            "history/shiji/references/method.md".into(),
            "history/shiji/references/record.md".into(),
            "history/shiji/references/sources.md".into(),
            "history/shiji/references/case-index.md".into(),
            "history/shiji/references/library.json".into(),
        ],
    );
    shiji.skill_id = "shiji-tongjian-decisions".to_string();

    let mut learn = build(
        "history/learn/SKILL.md",
        "以史为鉴（局面分类与沙盘推演）",
        ROLE_HISTORY,
        LEARN_REPO,
        LEARN_SHA,
        LEARN_LICENSE,
        "0.1.4",
        vec![
            "history/learn/prompts/classify_situation.md".into(),
            "history/learn/prompts/retrieve_cases.md".into(),
            "history/learn/prompts/compare_cases.md".into(),
            "history/learn/prompts/sandbox_simulation.md".into(),
            "history/learn/prompts/synthesize_advice.md".into(),
            "history/learn/prompts/safety_boundary.md".into(),
            "history/learn/data/historical_cases.json".into(),
        ],
    );
    learn.skill_id = "yi-shi-wei-jian".to_string();

    vec![shiji, learn]
}

/// 全部已注册 Skill。
pub fn all() -> Vec<SkillMeta> {
    let mut v = mao_skills();
    v.extend(history_skills());
    v
}

/// 按 ID 查找。
pub fn find(skill_id: &str) -> Option<SkillMeta> {
    all().into_iter().find(|m| m.skill_id == skill_id)
}

/// 某角色名下启用的 Skill。
pub fn for_role(role: &str) -> Vec<SkillMeta> {
    all().into_iter().filter(|m| m.owner_role == role && m.enabled).collect()
}

// ── 旧七张方法卡的兼容映射 ────────────────────────────────────────────
//
// 口令 §5：旧七张方法卡只作兼容分类和界面导航，映射到新 Skill。
// 映射依据是**读过的真实 Skill 内容**，不是按名字机械对应。

/// 旧卡 ID → 新 Skill ID 列表（按优先级排序）。
pub const LEGACY_CARD_MAP: &[(&str, &str, &[&str])] = &[
    // (旧卡 ID, 旧卡显示名, 候选新 Skill)
    ("investigation", "调查研究", &["diaocha-yanjiu", "shishiqiushi-sigao"]),
    ("main_contradiction", "主要矛盾", &["maodun-fenxi", "maodun-techuxing"]),
    ("practice_test", "实践检验", &["shijian-renshilun", "yiban-gebie-zhidao"]),
    ("stage_strategy", "阶段策略", &["chijiuzhan-san-jieduan", "zhanlue-zhanshu-bianzheng"]),
    ("interest_relation", "利益关系", &["tongyi-zhanxian-duli", "lianglei-maodun", "buduicheng-zhanlue"]),
    ("frontline_feedback", "一线反馈", &["qunzhong-luxian", "diaocha-yanjiu"]),
    ("org_execution", "组织执行", &["tan-gangqin", "zuzhi-jiupian-zhenduan", "chengqianbihou-zhibing-jiuren"]),
];

/// 旧卡 ID → 新 Skill（取首选）。
pub fn legacy_card_to_skill(card_id: &str) -> Option<&'static str> {
    LEGACY_CARD_MAP
        .iter()
        .find(|(id, _, _)| *id == card_id)
        .and_then(|(_, _, list)| list.first().copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twenty_five_mao_skills_are_registered() {
        let v = mao_skills();
        assert_eq!(v.len(), 25, "毛选 Skill 数量应为 25，实际 {}", v.len());
        for m in &v {
            assert!(!m.skill_id.is_empty());
            assert!(!m.display_name.is_empty());
            // 适用场景必须真的从资产里解析出来，不能是空壳。
            assert!(
                !m.when_to_use.is_empty(),
                "{} 没能从资产解析出适用场景",
                m.skill_id
            );
            assert!(
                loader::get(&m.entry_file).is_some(),
                "{} 的入口文件不存在：{}",
                m.skill_id,
                m.entry_file
            );
        }
    }

    #[test]
    fn history_skills_carry_real_provenance() {
        let v = history_skills();
        assert_eq!(v.len(), 2);
        for m in &v {
            assert!(m.commit_sha.len() == 40, "Commit SHA 不是完整 40 位：{}", m.commit_sha);
            assert!(m.repo.starts_with("https://github.com/"));
            assert!(!m.aux_files.is_empty());
            for aux in &m.aux_files {
                assert!(loader::get(aux).is_some(), "附属文件缺失：{aux}");
            }
        }
    }

    #[test]
    fn legacy_cards_map_to_real_skills() {
        for (card, _, targets) in LEGACY_CARD_MAP {
            let primary = legacy_card_to_skill(card).expect("旧卡未映射");
            assert!(find(primary).is_some(), "旧卡 {card} 映射到了不存在的 Skill：{primary}");
            for t in *targets {
                assert!(find(t).is_some(), "旧卡 {card} 的候选 Skill 不存在：{t}");
            }
        }
        // 七张卡全部覆盖
        assert_eq!(LEGACY_CARD_MAP.len(), 7);
    }

    #[test]
    fn mao_and_history_roles_are_distinct() {
        let mao = for_role(ROLE_MAO);
        let his = for_role(ROLE_HISTORY);
        assert_eq!(mao.len(), 25);
        assert_eq!(his.len(), 2);
        // 两个角色的 Skill 不得交叉
        for m in &mao {
            assert_eq!(m.owner_role, ROLE_MAO);
        }
        for h in &his {
            assert_eq!(h.owner_role, ROLE_HISTORY);
        }
    }
}
