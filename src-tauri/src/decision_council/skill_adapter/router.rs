//! Skill 路由：按议题选出 2—4 个适用方法，**不把 25 个全塞进提示词**。
//!
//! # 为什么分两步
//!
//! 口令 §3.1 明确要求「不得每次把 25 个 Skill 全部塞进提示词」，
//! 而 §10 又要求「某个非关键辅助角色失败时，保留其他阶段真实成果」。
//!
//! 因此这里：
//! 1. 先用**本地关键词打分**收敛出候选（纯 Rust，零网络、零额度）；
//! 2. 再让模型在候选里做最终选择（短提示，省上下文）；
//! 3. 模型失败 / 返回非 JSON / 超时 → **直接采用本地打分结果**，绝不阻断。
//!
//! 本地打分不是摆设：它是模型不可用时的真实降级路径，测试里单独锁定。

use super::registry::{self, SkillMeta};

/// 每个 Skill 的触发词。取自各 `SKILL.md` 的 `A2 — 触发场景` 与 `tags`，
/// 不是凭名字猜的。
const TRIGGERS: &[(&str, &[&str])] = &[
    ("diaocha-yanjiu", &["调查", "不了解", "不清楚实情", "没摸清", "信息不足", "听说", "据说", "走访", "一线"]),
    ("shishiqiushi-sigao", &["信息", "数据", "材料", "真假", "可靠", "传闻", "口径", "甄别", "去伪"]),
    ("maodun-fenxi", &["优先级", "太多问题", "不知道先做哪个", "瓶颈", "卡脖子", "抓手", "破局", "什么都重要", "无从下手"]),
    ("maodun-techuxing", &["照搬", "套用", "别家经验", "不适用", "特殊性", "因地制宜", "情况不同"]),
    ("neiyin-juedinglun", &["归因", "根本原因", "内因", "外因", "怪环境", "自身问题"]),
    ("qunzhong-luxian", &["一线反馈", "员工意见", "用户反馈", "听不到真话", "上下脱节", "群众路线"]),
    ("shijian-renshilun", &["试错", "迭代", "验证", "认识", "复盘", "实践", "摸着石头"]),
    ("chijiuzhan-san-jieduan", &["长期", "持久", "阶段", "熬", "时间换空间", "三阶段", "战略防御", "相持"]),
    ("buduicheng-zhanlue", &["资源不如", "以弱对强", "大厂", "巨头", "打不过", "差异化", "换赛道", "不对称"]),
    ("xingxingzhihuo-genjudi", &["根据地", "边缘", "细分", "站稳", "立足", "逐步扩张", "聚焦一个点"]),
    ("jianmiezhan-jizhong-bingli", &["集中", "聚焦资源", "all in", "全力", "单点突破", "分散"]),
    ("shiliuzijue", &["节奏", "进退", "游击", "敌进我退", "灵活机动", "打不过就跑"]),
    ("zhanlue-zhanshu-bianzheng", &["战略", "战术", "全局被动", "主动权", "攻守"]),
    ("zhanlue-miaoshi-zhanshu-zhongshi", &["畏难", "害怕", "信心", "心态", "轻视", "重视", "纸老虎"]),
    ("cong-zhanzheng-xuexi-zhanzheng", &["边做边学", "先干起来", "没有经验", "摸着过河", "行动优先"]),
    ("fangxia-baofu-kaidong-jiqi", &["包袱", "思维定式", "放不下", "重启", "换个思路", "认知"]),
    ("zhudongxing-linghuoxing-jihuaxing", &["计划", "执行", "灵活", "主动", "落地", "推进"]),
    ("lianglei-maodun", &["冲突", "矛盾性质", "敌我", "内部矛盾", "对立", "对抗"]),
    ("chengqianbihou-zhibing-jiuren", &["纠错", "批评", "整改", "治病救人", "揭发错误", "改正"]),
    ("zuzhi-jiupian-zhenduan", &["组织", "部门", "权责", "流程失灵", "机制", "协同", "内耗", "推不动"]),
    ("yiban-gebie-zhidao", &["试点", "推广", "先行先试", "小范围", "复制", "铺开"]),
    ("tongyi-zhanxian-duli", &["合作", "合伙", "联盟", "结盟", "利益分配", "独立性", "被吞并", "站队"]),
    ("tan-gangqin", &["多任务", "协调", "统筹", "中心工作", "兼顾", "资源分配"]),
    ("bianzheng-pingheng", &["平衡", "兼顾", "多目标", "两难", "零和", "取舍"]),
    ("youxiao-goutong-wenti-jiuej", &["沟通", "谈不拢", "说不通", "传达", "汇报", "开会", "协调会"]),
];

/// 本地关键词打分：命中一个触发词记 1 分，再按命中次数归一化。
///
/// 返回按分数降序的 `(skill_id, score)`。
pub fn keyword_rank(issue: &str) -> Vec<(String, f32)> {
    let mut out: Vec<(String, f32)> = TRIGGERS
        .iter()
        .map(|(id, words)| {
            let hits = words.iter().filter(|w| issue.contains(**w)).count();
            ((*id).to_string(), hits as f32)
        })
        .collect();
    out.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// 本地打分收敛出的候选（至多 `limit` 个，且分数 > 0）。
///
/// 分数全是 0 时（议题没命中任何触发词），退回一套**通用兜底组合**：
/// 先看清事实 → 再找主要矛盾 → 再定路径。这套组合适用于绝大多数陌生议题。
pub fn candidates(issue: &str, limit: usize) -> Vec<String> {
    let ranked = keyword_rank(issue);
    let mut v: Vec<String> = ranked
        .into_iter()
        .filter(|(_, s)| *s > 0.0)
        .take(limit)
        .map(|(id, _)| id.to_string())
        .collect();
    if v.is_empty() {
        v = vec![
            "diaocha-yanjiu".to_string(),
            "maodun-fenxi".to_string(),
            "shijian-renshilun".to_string(),
        ];
    }
    v
}

/// 给模型看的候选清单（紧凑，不含正文）。
///
/// 每行：`id | 中文名 | 什么情况下用（截断到 60 字）`。
pub fn candidate_brief(ids: &[String]) -> String {
    let mut out = String::new();
    for id in ids {
        match registry::find(id) {
            Some(m) => {
                let desc: String = m.when_to_use.chars().take(60).collect();
                out.push_str(&format!("- {} | {} | {}\n", m.skill_id, m.display_name, desc));
            }
            None => out.push_str(&format!("- {id} | （未注册）\n")),
        }
    }
    out
}

/// 路由提示词：让模型在候选里挑 2—4 个。
pub fn route_prompt(issue: &str, ids: &[String]) -> String {
    format!(
        "下面是若干可选的分析方法，请你根据议题挑出最合适的 2—4 个。\n\n\
         【议题】\n{issue}\n\n\
         【可选方法】\n{brief}\n\
         只输出一个 JSON 数组，不要解释，例如：[\"maodun-fenxi\", \"diaocha-yanjiu\"]\n\
         规则：最多选 4 个，最少选 2 个；不合适就少选，不要为了凑数选不相关的。",
        issue = issue.chars().take(400).collect::<String>(),
        brief = candidate_brief(ids),
    )
}

/// 解析路由结果。
///
/// 三级处理（口令 §10）：
/// 1. 合法 JSON 数组 → 取其中**已注册**的项；
/// 2. 文本里能抠出引号包裹的 id → 也算成功；
/// 3. 都不行 → 返回 `None`，调用方回退到本地打分结果。
pub fn parse_route(text: &str) -> Option<Vec<String>> {
    let t = text.trim();
    // 1) 直接 JSON
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(t) {
        if let Some(arr) = v.as_array() {
            let picked: Vec<String> = arr
                .iter()
                .filter_map(|x| x.as_str())
                .filter(|id| registry::find(id).is_some())
                .map(|s| s.to_string())
                .collect();
            if !picked.is_empty() {
                return Some(clamp(picked));
            }
        }
    }
    // 2) 从文本里抠出被引号包裹的已知 id
    let mut picked: Vec<String> = Vec::new();
    for (id, _) in TRIGGERS {
        if t.contains(&format!("\"{id}\"")) && !picked.contains(&id.to_string()) {
            picked.push((*id).to_string());
        }
    }
    if !picked.is_empty() {
        return Some(clamp(picked));
    }
    None
}

/// 限制在 2—4 个：多了截断，只有 1 个时补一个通用兜底。
fn clamp(mut v: Vec<String>) -> Vec<String> {
    v.truncate(4);
    if v.len() < 2 {
        v.push("diaocha-yanjiu".to_string());
        v.push("maodun-fenxi".to_string());
    }
    v.dedup();
    v.truncate(4);
    v
}

/// 选出最终要加载的 Skill 元数据。
pub fn resolve(issue: &str, model_pick: Option<&str>) -> Vec<SkillMeta> {
    let cands = candidates(issue, 6);
    let ids = match model_pick.and_then(parse_route) {
        Some(p) => p,
        None => clamp(cands), // 模型不可用 → 本地打分兜底，不阻断
    };
    ids.iter().filter_map(|id| registry::find(id)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyword_rank_finds_relevant_skills() {
        let r = keyword_rank("公司问题太多，不知道先做哪个，资源有限必须取舍");
        assert_eq!(r[0].0, "maodun-fenxi", "应命中矛盾分析法：{:?}", &r[..3]);
    }

    #[test]
    fn unknown_issue_falls_back_to_generic_trio() {
        let c = candidates("外星人明天来访", 6);
        assert_eq!(c.len(), 3);
        assert!(c.contains(&"diaocha-yanjiu".to_string()));
        assert!(c.contains(&"maodun-fenxi".to_string()));
    }

    #[test]
    fn candidates_never_exceed_limit() {
        let c = candidates(
            "调查 信息 优先级 瓶颈 长期 集中 合作 组织 试点 沟通 平衡 冲突 归因 计划",
            6,
        );
        assert!(c.len() <= 6);
    }

    #[test]
    fn parse_route_accepts_json_array() {
        let got = parse_route(r#"["maodun-fenxi", "diaocha-yanjiu"]"#).unwrap();
        assert_eq!(got.len(), 2);
        assert!(got.contains(&"maodun-fenxi".to_string()));
    }

    #[test]
    fn parse_route_rejects_unregistered_ids() {
        let got = parse_route(r#"["not-a-skill", "maodun-fenxi"]"#).unwrap();
        // 未注册的 id 必须被丢弃；剩下的不足 2 个时由 clamp 补兜底方法。
        assert!(!got.contains(&"not-a-skill".to_string()), "未注册 id 必须丢弃");
        assert!(got.contains(&"maodun-fenxi".to_string()));
        assert!(got.len() >= 2 && got.len() <= 4);
    }

    #[test]
    fn parse_route_recovers_from_prose_around_json() {
        // 模型经常在 JSON 前后加话，必须抠出来，不能直接判失败。
        let got = parse_route("我的建议如下：\n[\"tan-gangqin\"]\n希望有用。").unwrap();
        assert!(got.contains(&"tan-gangqin".to_string()));
    }

    #[test]
    fn parse_route_returns_none_on_garbage() {
        assert!(parse_route("这个问题我无法回答").is_none());
    }

    #[test]
    fn clamp_keeps_between_two_and_four() {
        let got = parse_route(r#"["a","maodun-fenxi","diaocha-yanjiu","tan-gangqin","qunzhong-luxian","shiliuzijue"]"#).unwrap();
        assert!(got.len() >= 2 && got.len() <= 4, "{got:?}");
    }

    #[test]
    fn resolve_works_without_model_at_all() {
        // 模型完全不可用时的真实降级路径
        let v = resolve("合伙人之间利益分配谈不拢，要不要继续合作", None);
        assert!(v.len() >= 2 && v.len() <= 4);
        for m in &v {
            assert!(registry::find(&m.skill_id).is_some());
        }
    }

    #[test]
    fn resolve_prefers_model_pick_when_valid() {
        let v = resolve(
            "随便什么议题",
            Some(r#"["shiliuzijue", "buduicheng-zhanlue"]"#),
        );
        let ids: Vec<&str> = v.iter().map(|m| m.skill_id.as_str()).collect();
        assert_eq!(ids, vec!["shiliuzijue", "buduicheng-zhanlue"]);
    }

    #[test]
    fn route_prompt_is_short_enough_for_free_models() {
        let c = candidates("优先级 瓶颈 取舍", 6);
        let p = route_prompt("测试议题", &c);
        assert!(p.chars().count() < 1500, "路由提示词过长：{} 字", p.chars().count());
    }
}
