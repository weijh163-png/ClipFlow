//! 各阶段的提示词构造与结构化输出解析。
//!
//! 输出契约都是"严格 JSON"，解析失败只做有限修复（去除代码围栏、截取首个对象），
//! 不做猜测性补全；失败会保留原始内容以便审计（§5.8）。

use serde_json::{json, Value};

/// 从模型文本里提取第一个完整 JSON 对象。
pub fn parse_json(raw: &str) -> Result<Value, String> {
    let trimmed = raw.trim();
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        if value.is_object() {
            return Ok(value);
        }
    }
    // 围栏 ```json ... ```
    let unfenced = if let Some(start) = trimmed.find("```") {
        let after = &trimmed[start + 3..];
        let after = after.strip_prefix("json").unwrap_or(after);
        after.split("```").next().unwrap_or(after).trim().to_string()
    } else {
        trimmed.to_string()
    };
    if let Ok(value) = serde_json::from_str::<Value>(&unfenced) {
        if value.is_object() {
            return Ok(value);
        }
    }
    // 退一步：截取第一个 { 到最后一个 }，容忍前后夹带说明文字。
    let start = raw.find('{').ok_or_else(|| "结构不符合要求（未找到 JSON 对象）".to_string())?;
    let end = raw.rfind('}').ok_or_else(|| "结构不符合要求（JSON 未闭合）".to_string())?;
    if end <= start {
        return Err("结构不符合要求（JSON 区间无效）".into());
    }
    let slice = &raw[start..=end];
    serde_json::from_str::<Value>(slice)
        .map_err(|e| format!("结构不符合要求（JSON 解析失败：{e}）"))
}

/// 把可能缺失字符串的字段统一成 String。
pub fn s(value: &Value, key: &str) -> String {
    match &value[key] {
        Value::String(text) => text.trim().to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

pub fn arr(value: &Value, key: &str) -> Vec<Value> {
    match &value[key] {
        Value::Array(items) => items.clone(),
        Value::String(text) if !text.trim().is_empty() => {
            vec![json!(text)]
        }
        _ => Vec::new(),
    }
}

pub fn str_list(value: &Value, key: &str) -> Vec<String> {
    arr(value, key)
        .into_iter()
        .map(|v| match v {
            Value::String(text) => text.trim().to_string(),
            other => other.to_string(),
        })
        .filter(|text| !text.is_empty() && text != "null")
        .collect()
}

fn lines(items: &[String], empty: &str) -> String {
    if items.is_empty() {
        empty.to_string()
    } else {
        items
            .iter()
            .enumerate()
            .map(|(i, text)| format!("{}. {text}", i + 1))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

// ── 自然语言表达规则（全局最高规则）──────────────────────────────
//
// 用户的原话要求：「所有 AI 专家发言、讨论总结、决策报告及历史镜鉴分析，
// 都必须使用自然、通顺、连贯、通俗易懂的中文」，并明确
// 「不得只在最终报告阶段进行表面改写，而应从专家发言开始统一执行」。
//
// 因此这条规则**注入到每一次模型调用的 system 位置**（而不是只改报告模板）：
// 策论家、监察官、质疑官、议长、证据核验官、记录员、报告审核官，
// 以及历史镜鉴研究员，从第一次开口就按同一套标准说话。
// 用户在角色管理里自定义的角色同样覆盖到。
//
// 规则正文放在独立文本文件里，便于直接对照用户原话逐条维护。

/// 表达规则全文。
pub const PLAIN_LANGUAGE_RULE: &str = include_str!("plain_language_rule.txt");

/// 规则标记。用于**幂等检测**，避免同一段规则被重复追加。
pub const PLAIN_LANGUAGE_MARKER: &str = "【表达要求（最高优先级";

/// 给任意 system 提示词追加表达规则（幂等）。
///
/// 幂等很关键：`ask_inner` 是最终兜底点，各阶段提示词可能已经带了规则，
/// 不做检测就会重复注入同一段文字，白白吃掉 token 预算。
pub fn with_plain_language_rule(system: &str) -> String {
    if system.contains(PLAIN_LANGUAGE_MARKER) {
        return system.to_string();
    }
    format!("{system}\n\n{PLAIN_LANGUAGE_RULE}")
}

/// 各阶段共用的「输出形态」要求。
///
/// 全局规则（`PLAIN_LANGUAGE_RULE`）放在 system 里管"说什么"，
/// 这一段放在 user 提示词里管"怎么写"，因为它直接约束字段的写法：
/// 用户第 3、4、5 条要求「不要把完整意思拆成碎片短句」「不要滥用标题、
/// 编号、冒号和列表」「先说建议怎么做再解释原因」。
///
/// 写得短是有意的：免费模型上下文有限，长指令会被稀释。
const OUTPUT_STYLE_RULE: &str = "\
【怎么写这些话】
summary、conclusion、issue、position 这类要说理的字段，写成连贯的完整句子，
先说结论或建议怎么做，再自然地接上理由、条件和下一步，不要写成关键词罗列。
数组里的每一项（steps、risks、conditions 等）本身也要是一句完整的话。
不要用「首先其次最后」「综上所述」「赋能」「抓手」这类套话，也不要给每句话单独加编号。";

pub struct Briefing<'a> {
    pub issue: &'a str,
    pub goal: &'a str,
    pub scope: &'a str,
    pub known_facts: &'a [String],
    pub success_criteria: &'a [String],
    pub resources: &'a str,
    pub hard_constraints: &'a [String],
    pub missing_info: &'a [String],
    pub evidence_pack: &'a str,
}

impl Briefing<'_> {
    pub fn render(&self) -> String {
        format!(
            "【原始问题（不可篡改）】\n{}\n\n【真实目标】\n{}\n\n【范围】\n{}\n\n【已知事实】\n{}\n\n【成功标准】\n{}\n\n【预算与资源】\n{}\n\n【硬约束】\n{}\n\n【缺失信息】\n{}\n\n【证据包（唯一事实口径）】\n{}",
            self.issue,
            or_dash(self.goal),
            or_dash(self.scope),
            lines(self.known_facts, "（用户未提供，需视为假设）"),
            lines(self.success_criteria, "（未定义，建议先定义）"),
            or_dash(self.resources),
            lines(self.hard_constraints, "（无）"),
            lines(self.missing_info, "（无）"),
            self.evidence_pack
        )
    }
}

fn or_dash(text: &str) -> String {
    if text.trim().is_empty() {
        "（未填写）".to_string()
    } else {
        text.trim().to_string()
    }
}

pub fn triage_prompt(brief: &str) -> String {
    format!(
        "{brief}\n\n请完成分诊与决策契约初拟，只输出一个 JSON 对象：\n\
{{\n  \"triage\": \"SIMPLE|DATA_CHECK|COUNCIL|MAJOR\",\n  \"triage_reason\": \"用一句自然的话说你为什么归入这一档，讲清复杂在哪，不要写成标签\",\n  \"contract\": {{\n    \"goal\": \"用户真正想要的产出\",\n    \"scope\": \"时间/地域/组织范围\",\n    \"known_facts\": [\"已确认的事实\"],\n    \"success_criteria\": [\"怎样算解决了\"],\n    \"resources\": \"预算、人力、时间\",\n    \"hard_constraints\": [\"不可违反的约束\"],\n    \"missing_info\": [\"缺失且影响结论的信息\"]\n  }},\n  \"angles\": [\n    {{\"angle\": \"这个角度要回答的具体问题，写成一句完整的话\", \"role_id\": \"finance_tax|tech_arch|cost_benefit|legal|business|supply_market|general\"}}\n  ],\n  \"must_verify\": [\"结论成立前必须核实的具体事实\"]\n}}\n\
规则：angles 至少 2 项且实质不同（SIMPLE 档可 1 项）；不要输出 JSON 以外的任何文字。\n\
{OUTPUT_STYLE_RULE}"
    )
}

pub fn proposal_prompt(brief: &str, angle: &str, role_name: &str, variant: usize) -> String {
    let stance = if variant == 0 {
        "请提出你认为最可行的主路径。"
    } else {
        "请从与主路径实质不同的角度提出一条候选路径（例如更保守、更慢但更稳、或用外部资源替代自建），并说明它为何值得比较。"
    };
    format!(
        "{brief}\n\n【你的分析角度】{angle}\n【你的角色】{role_name}\n{stance}\n\n\
只输出一个 JSON 对象：\n\
{{\n  \"title\": \"方案名称（12 字内）\",\n  \"angle\": \"本条路径的核心角度\",\n  \"summary\": \"300 字以内写成连贯的一段话：先说你建议怎么做，再说为什么这样做可行、有什么前提。不要写成条目，不要把一句话拆成几段短句。\",\n  \"steps\": [{{\"action\": \"具体动作，写成一句完整的话\", \"owner\": \"责任角色\", \"checkpoint\": \"完成判据，写成一句完整的话\"}}],\n  \"claims\": [{{\"text\": \"一条关键论断\", \"type\": \"FACT|ASSUMPTION|INFERENCE\", \"importance\": \"HIGH|MEDIUM|LOW\", \"evidence_refs\": [\"引用的证据编号，如 ev_xxx\"]}}],\n  \"expected_effect\": \"预期效果，含口径，写成一句完整的话\",\n  \"cost\": \"投入与成本口径，写成一句完整的话\",\n  \"risks\": [\"真实风险，每条写成一句完整的话，不要空话\"],\n  \"conditions\": [\"什么情况下这条路会失效，每条写成一句完整的话\"],\n  \"first_verify\": \"最值得先验证的一项事实，写成一句完整的话\"\n}}\n\
注意：claims 中的 FACT 必须能在证据包里找到对应编号，否则请标为 ASSUMPTION 或 INFERENCE。\
输出规模限制：steps 最多 6 条、claims 最多 6 条、risks 最多 3 条、conditions 最多 3 条。\
每条字段写实即可（action/checkpoint 各不超过 40 字），总输出务必在 3000 token 以内完成，不要铺陈。\n\
{OUTPUT_STYLE_RULE}"
    )
}

pub fn audit_prompt(brief: &str, plans: &str, role_name: &str, focus: &str) -> String {
    format!(
        "{brief}\n\n【待审查候选方案】\n{plans}\n\n【你的角色】{role_name}\n【审查重点】{focus}\n\n\
只输出一个 JSON 对象：\n\
{{\n  \"reviews\": [\n    {{\"plan_key\": \"被审查方案的 plan_key\", \"claim_ref\": \"被质疑的论断原文（没有则空字符串）\", \"verdict\": \"PASS|CONCERN|BLOCK\", \"severity\": \"HIGH|MEDIUM|LOW\", \"issue\": \"说清哪里不对、会导致什么后果，写成一句完整的话\", \"basis\": \"你的依据（证据编号/计算/业务常识），写成一句完整的话\", \"suggested_fix\": \"可执行的修正建议，写成一句完整的话\", \"verify_action\": \"如何用低成本方式验证，写成一句完整的话\"}}\n  ],\n  \"disputes\": [\n    {{\"topic\": \"需要裁决的争议点\", \"plan_key\": \"相关方案\", \"offense\": \"质疑方观点\", \"defense\": \"可预期的辩护\", \"how_to_verify\": \"核验办法\"}}\n  ],\n  \"failure_modes\": [\"决定性失效条件，每条写成一句完整的话\"],\n  \"missing_alternatives\": [\"被遗漏但真实存在的替代路径\"]\n}}\n\
规则：没有实质问题的方案给 PASS，不要为凑数量硬造质疑；每条 review 必须绑定 plan_key。\
输出规模限制：reviews 最多 4 条、disputes 最多 3 条、failure_modes 最多 3 条、missing_alternatives 最多 2 条。\
每条字段写实即可（issue/basis/suggested_fix 各不超过 60 字），总输出务必在 3000 token 以内完成，不要铺陈。\
\
{OUTPUT_STYLE_RULE}"
    )
}

pub fn challenge_prompt(brief: &str, plans: &str, disputes: &str, role_name: &str) -> String {
    format!(
        "{brief}\n\n【候选方案】\n{plans}\n\n【待裁决争议】\n{disputes}\n\n【你的角色】{role_name}\n\n\
针对上述争议逐条回应，只输出一个 JSON 对象：\n\
{{\n  \"responses\": [\n    {{\"dispute_topic\": \"对应争议点\", \"position\": \"你对这个争议点的判断和理由，要正面回应争议里对方说的具体那一点，不要泛泛表态，写成完整的话\", \"basis\": \"依据，写成一句完整的话\", \"concede\": true/false, \"what_would_change_my_mind\": \"什么证据会让你改口\"}}\n  ],\n  \"conclusion\": \"像顾问当面给建议那样，用连贯的几句话说清你最终怎么判断、接下来该怎么做，不要写成条目\"\n}}\n\
规则：不能仅因多数人赞成而改口；只有新证据、经验证的计算或更强推理才构成改口理由。\
\
{OUTPUT_STYLE_RULE}"
    )
}

pub fn revise_prompt(brief: &str, own_plan: &str, reviews: &str, resolved: &str, role_name: &str) -> String {
    format!(
        "{brief}\n\n【你上一版方案】\n{own_plan}\n\n【针对它的审查意见】\n{reviews}\n\n【已核验/已裁决的信息】\n{resolved}\n\n【你的角色】{role_name}\n\n\
请修订你的方案，只输出一个 JSON 对象（字段一个都不能少）：\n\
{{\n  \"title\": \"方案名称\",\n  \"summary\": \"300 字以内写成连贯的一段话：说清你改了什么、为什么这么改、改完还剩什么条件没解决\",\n  \"steps\": [{{\"action\": \"\", \"owner\": \"\", \"checkpoint\": \"\"}}],\n  \"claims\": [{{\"text\": \"\", \"type\": \"FACT|ASSUMPTION|INFERENCE\", \"importance\": \"HIGH|MEDIUM|LOW\", \"evidence_refs\": []}}],\n  \"changes\": [{{\"from\": \"上一版怎么说\", \"to\": \"现在怎么说\", \"why\": \"为什么改，写成一句完整的话\", \"trigger\": \"NEW_EVIDENCE|VERIFIED_CALC|STRONGER_REASONING|NOT_CHANGED\"}}],\n  \"retained_concerns\": [\"仍然坚持的分歧与成立条件\"],\n  \"conditions\": [\"失效条件，每条写成一句完整的话\"],\n  \"first_verify\": \"修订后最该先验证的一件事\"\n}}\n\
规则：\n\
1. changes 至少一条。若你认为审查意见不成立，写 trigger=NOT_CHANGED 并在 why 里说明理由，不要为了和谐而改口。\n\
2. 不得删除 steps / claims / conditions；没有内容时也要给出空数组，不要省略整个字段。\
\
{OUTPUT_STYLE_RULE}"
    )
}

/// 契约缺字段时的一次定向修复（V6.1 P0-1：允许一次定向修复，重试有上限）。
/// 只让模型补齐缺失字段，不重跑整个阶段，避免重复消耗与内容漂移。
pub fn contract_repair_prompt(
    original: &str,
    missing: &[&str],
    schema_hint: &str,
) -> String {
    let list = missing
        .iter()
        .map(|f| format!("  \"{f}\": ..."))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "【你上一条 JSON 输出】\n{}\n\n\
【缺失的字段】\n{}\n\n\
【这些字段的格式要求】\n{}\n\n\
只输出一个 JSON 对象，且只包含上面这些缺失字段（不要重复已给出的内容）。\
字段值必须具体：数组至少一条，字符串不得为空。若某项确实没有依据，写明\"无\"并说明理由。\\n\\n{OUTPUT_STYLE_RULE}",
        original.chars().take(4000).collect::<String>(),
        list,
        schema_hint
    )
}

pub fn synthesize_prompt(brief: &str, plans: &str, reviews: &str, disputes: &str, evidence_note: &str) -> String {
    format!(
        "{brief}\n\n【候选方案（含修订版）】\n{plans}\n\n【审查意见】\n{reviews}\n\n【争议与裁决状态】\n{disputes}\n\n【证据可靠性】\n{evidence_note}\n\n\
作为议长，在统一目标下作出取舍。只输出一个 JSON 对象：\n\
{{\n  \"recommended\": {{\n    \"title\": \"首选方案名称\",\n    \"summary\": \"300 字以内写成连贯的两三句话：先直接说你建议怎么做，再自然地接上为什么、有什么前提、接下来先做什么。不要写成条目。\",\n    \"steps\": [{{\"step\": 1, \"action\": \"\", \"owner\": \"\", \"checkpoint\": \"\"}}],\n    \"why_this\": \"为什么选它，写成一段连贯的话，对齐成功标准\",\n    \"why_not_others\": [{{\"plan\": \"方案名\", \"reason\": \"不选的具体理由，写成一句完整的话\"}}],\n    \"conditions\": [\"建议成立的前提\"],\n    \"warning_thresholds\": [\"什么指标到什么水平就该调整\"],\n    \"confidence\": \"HIGH|MEDIUM|LOW\"\n  }},\n  \"alternatives\": [{{\"title\": \"次优方案\", \"when_to_choose\": \"什么情况下改选它\", \"main_risk\": \"主要风险\"}}],\n  \"strongest_dissent\": {{\"text\": \"最强反对意见原文意思\", \"held_by\": \"哪个角色\", \"valid_when\": \"它在什么条件下成立\"}},\n  \"unverified\": [\"尚未核实的项\"],\n  \"risks\": [\"主要风险\"],\n  \"failure_conditions\": [\"决定性失效条件\"],\n  \"action_flow\": {{\"nodes\": [{{\"id\": \"A1\", \"title\": \"简短步骤名\", \"type\": \"action|decision|continue|pause|adjust|stop\", \"action\": \"具体操作\", \"prerequisite\": \"前置条件\", \"outcome\": \"预期成果\", \"checkpoint\": \"完成标准\", \"risk\": \"主要风险\", \"stop_condition\": \"暂停或停止条件\", \"evidence\": \"关联的真实证据编号\"}}], \"edges\": [{{\"from\": \"A1\", \"to\": \"A2\", \"condition\": \"仅在确有条件分支时填写\"}}]}},\n  \"pilot\": {{\"action\": \"最小验证实验\", \"metric\": \"看什么指标\", \"decision_rule\": \"什么结果继续、什么结果停止\"}},\n  \"most_worth_verifying\": {{\"fact\": \"最值得先验证的一项事实\", \"method\": \"怎么验证\", \"impact\": \"若被推翻会怎样改变建议\"}},\n  \"open_questions\": [\"留给用户的决定项\"]\n}}\n\
规则：行动流程只使用本次建议里真实出现的步骤和条件；没有分支就按步骤顺序连线，不得编造条件或证据。不得把各角色答案拼接或投票定案；证据不足时给有条件推荐 + 试点方案，不要写\"无法判断\"。\
\
{OUTPUT_STYLE_RULE}"
    )
}

pub fn report_review_prompt(report: &str) -> String {
    format!(
        "【待复核报告】\n{report}\n\n\
只输出一个 JSON 对象：\n\
{{\n  \"verdict\": \"PASS|FAIL\",\n  \"issues\": [{{\"area\": \"goal_coverage|evidence_mapping|calculation|dissent|conditions|format\", \"detail\": \"说清哪里不对、会有什么后果，写成一句完整的话\", \"severity\": \"HIGH|MEDIUM|LOW\"}}],\n  \"notes\": \"一句话说清报告能不能交付，不要罗列小标题\"\n}}\n\
只要存在 HIGH 缺陷即判 FAIL。\\n\\n{OUTPUT_STYLE_RULE}"
    )
}

pub fn direct_answer_prompt(brief: &str) -> String {
    format!(
        "{brief}\n\n请直接给出你的分析与建议。只输出一个 JSON 对象：\n\
{{\n  \"recommended\": {{\"title\": \"\", \"summary\": \"300 字以内写成连贯的一段话：先说建议怎么做，再讲为什么和前提\", \"steps\": [{{\"step\": 1, \"action\": \"\", \"owner\": \"\", \"checkpoint\": \"\"}}], \"why_this\": \"\", \"why_not_others\": [], \"conditions\": [], \"warning_thresholds\": [], \"confidence\": \"MEDIUM\"}},\n  \"alternatives\": [],\n  \"strongest_dissent\": {{\"text\": \"\", \"held_by\": \"\", \"valid_when\": \"\"}},\n  \"unverified\": [],\n  \"risks\": [],\n  \"failure_conditions\": [],\n  \"action_flow\": {{\"nodes\": [{{\"id\": \"A1\", \"title\": \"步骤名\", \"type\": \"action|decision|continue|pause|adjust|stop\", \"action\": \"具体操作\", \"prerequisite\": \"\", \"outcome\": \"\", \"checkpoint\": \"完成标准\", \"risk\": \"\", \"stop_condition\": \"\", \"evidence\": \"\"}}], \"edges\": []}},\n  \"pilot\": {{\"action\": \"\", \"metric\": \"\", \"decision_rule\": \"\"}},\n  \"most_worth_verifying\": {{\"fact\": \"\", \"method\": \"\", \"impact\": \"\"}},\n  \"open_questions\": []\n}}\n行动流程只记录本次建议中的真实步骤与条件。若建议存在明确条件分支，在 action_flow.edges 中写明 from、to、condition；没有分支就按步骤顺序连线。不要编造事实、证据或完成状态。\\n\\n{OUTPUT_STYLE_RULE}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_json_accepts_fenced_and_noisy_output() {
        assert_eq!(parse_json("{\"a\":1}").unwrap()["a"], 1);
        assert_eq!(parse_json("```json\n{\"a\":2}\n```").unwrap()["a"], 2);
        assert_eq!(parse_json("好的，结果如下：\n{\"a\":3}\n以上。").unwrap()["a"], 3);
        assert!(parse_json("完全不是 JSON").is_err());
        assert!(parse_json("{未闭合").is_err());
    }

    #[test]
    fn triage_prompt_asks_for_two_distinct_angles_and_no_extra_text() {
        let prompt = triage_prompt("【原始问题】测试");
        assert!(prompt.contains("angles 至少 2 项"));
        assert!(prompt.contains("不要输出 JSON 以外的任何文字"));
        assert!(prompt.contains("contract"));
    }

    // ── 自然语言表达最高规则（V6.2 收尾）───────────────────────────
    //
    // 用户要求「不得只在最终报告阶段进行表面改写，而应从专家发言开始统一执行」。
    // 因此这里逐条锁死两件事：
    // 1) 全局规则常量存在且非空；
    // 2) **每一个**阶段提示词都带输出形态要求，不允许有阶段漏掉。

    #[test]
    fn plain_language_rule_is_present_and_covers_all_ten_points() {
        assert!(!PLAIN_LANGUAGE_RULE.trim().is_empty());
        assert!(PLAIN_LANGUAGE_RULE.contains(PLAIN_LANGUAGE_MARKER));
        // 用户原规则的 10 条要点逐条能在规则正文里找到对应抓手。
        for keyword in [
            "说人话",
            "日常能听懂的词",
            "完整、连贯、有逻辑",
            "少用标题、编号、冒号和列表",
            "不能重复啰嗦",
            "油腻",
            "像真的专业人士在开会",
            "通俗不等于简单",
            "改变结论强度",
        ] {
            assert!(PLAIN_LANGUAGE_RULE.contains(keyword), "规则缺少要点：{keyword}");
        }
    }

    #[test]
    fn with_plain_language_rule_is_idempotent() {
        let once = with_plain_language_rule("你是策论家。");
        assert!(once.contains(PLAIN_LANGUAGE_MARKER));
        let twice = with_plain_language_rule(&once);
        assert_eq!(once, twice, "同一条规则不能被重复追加");
        assert_eq!(twice.matches(PLAIN_LANGUAGE_MARKER).count(), 1);
    }

    #[test]
    fn every_stage_prompt_carries_the_output_style_rule() {
        let brief = "【原始问题】测试";
        let prompts: Vec<(&str, String)> = vec![
            ("triage", triage_prompt(brief)),
            ("proposal", proposal_prompt(brief, "角度", "策论家", 0)),
            ("audit", audit_prompt(brief, "方案", "监察官", "重点")),
            ("challenge", challenge_prompt(brief, "方案", "争议", "证据核验官")),
            ("revise", revise_prompt(brief, "原方案", "意见", "已核验", "策论家")),
            ("synthesize", synthesize_prompt(brief, "方案", "意见", "争议", "证据")),
            ("report_review", report_review_prompt("报告正文")),
            ("direct_answer", direct_answer_prompt(brief)),
            ("contract_repair", contract_repair_prompt("{}", &["claims"], "claims: [...]")),
        ];
        for (name, text) in prompts {
            assert!(
                text.contains("【怎么写这些话】"),
                "阶段 {name} 的提示词没有带上输出形态要求"
            );
        }
    }

    #[test]
    fn stage_prompts_ask_for_connected_prose_not_tag_lists() {
        // 提案摘要：要求写成连贯的一段话，而不是罗列关键词。
        assert!(proposal_prompt("b", "a", "策论家", 0)
            .contains("写成连贯的一段话"));
        // 审查意见：要求说清后果。
        assert!(audit_prompt("b", "p", "监察官", "f").contains("会导致什么后果"));
        // 质询结论：要求像顾问当面给建议。
        assert!(challenge_prompt("b", "p", "d", "证据核验官").contains("像顾问当面给建议那样"));
        // 综合摘要：要求先说建议怎么做。
        assert!(synthesize_prompt("b", "p", "r", "d", "e").contains("先直接说你建议怎么做"));
        // 分诊理由：要求讲清复杂在哪。
        assert!(triage_prompt("b").contains("讲清复杂在哪"));
    }

    #[test]
    fn synthesize_prompt_demands_single_pick_and_dissent() {
        let prompt = synthesize_prompt("b", "p", "r", "d", "e");
        assert!(prompt.contains("why_not_others"));
        assert!(prompt.contains("strongest_dissent"));
        assert!(prompt.contains("不得把各角色答案拼接或投票定案"));
    }

    /// 手工探针：验证"提案"契约能否被真实免费模型完整填满。
    #[test]
    #[ignore]
    fn probe_free_model_returns_parseable_proposal_json() {
        let config = crate::deepseek_client::load_ai_config();
        assert!(!config.api_key.trim().is_empty(), "需要本机已配置 API Key");
        let brief = concat!(
            "【原始问题】客户要求账期从 30 天延到 90 天，200 万的单要不要接？\n",
            "【已知事实】可用现金 80 万\n",
            "【证据包】[ev_1] 用户自述：现金 80 万"
        );
        let user = proposal_prompt(brief, "现金流可行性", "策论家", 0);
        let body = json!({
            "messages": [
                {"role": "system", "content": "你是策论家，只输出 JSON。"},
                {"role": "user", "content": user}
            ],
            "max_tokens": 3600, "temperature": 0.3
        });
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let value = runtime.block_on(crate::ai_provider::chat(&config, body, 240)).expect("免费模型调用失败");
        let text = value["choices"][0]["message"]["content"].as_str().unwrap_or("");
        println!("实际模型：{}", value["routed_model"]);
        println!("usage：{}", value["usage"]);
        println!("finish_reason：{}", value["choices"][0]["finish_reason"]);
        println!("原始输出前 300 字：{}", text.chars().take(300).collect::<String>());
        let parsed = parse_json(text).expect("模型输出必须能被 parse_json 解析");
        for field in ["title", "summary", "steps", "claims", "conditions", "first_verify"] {
            assert!(parsed.get(field).is_some(), "缺少字段：{field}");
        }
        let steps = parsed["steps"].as_array().cloned().unwrap_or_default();
        let claims = parsed["claims"].as_array().cloned().unwrap_or_default();
        assert!(!steps.is_empty(), "steps 为空");
        assert!(!claims.is_empty(), "claims 为空");
        assert!(claims[0].get("type").is_some(), "claim 缺少 type 字段");
    }

    /// 手工探针：验证"综合"契约能否被真实免费模型完整填满。
    #[test]
    #[ignore]
    fn probe_free_model_returns_parseable_synthesis_json() {
        let config = crate::deepseek_client::load_ai_config();
        assert!(!config.api_key.trim().is_empty(), "需要本机已配置 API Key");
        let brief = concat!(
            "【原始问题】客户要求账期从 30 天延到 90 天，200 万的单要不要接？\n",
            "【真实目标】给出可执行的接单条件与现金测算"
        );
        let plans = concat!(
            "【P1】有条件接单\n摘要：担保 + 分批交付\n",
            "【P2】压到 60 天并让价\n摘要：以 3% 价格换账期压缩"
        );
        let reviews = "- 监察官 针对 P1：现金测算未计入担保执行成本";
        let disputes = "- 争议：担保是否能实际降低坏账风险（状态：需要用户确认）";
        let evidence_note = "共 3 条证据：已核验 1 条，未核验 2 条";
        let user = synthesize_prompt(brief, plans, reviews, disputes, evidence_note);
        let body = json!({
            "messages": [
                {"role": "system", "content": "你是议长，只输出 JSON。"},
                {"role": "user", "content": user}
            ],
            "max_tokens": 4200, "temperature": 0.3
        });
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let value = runtime.block_on(crate::ai_provider::chat(&config, body, 240)).expect("免费模型调用失败");
        let text = value["choices"][0]["message"]["content"].as_str().unwrap_or("");
        println!("实际模型：{}", value["routed_model"]);
        println!("usage：{}", value["usage"]);
        println!("finish_reason：{}", value["choices"][0]["finish_reason"]);
        println!("原始输出前 300 字：{}", text.chars().take(300).collect::<String>());
        let parsed = parse_json(text).expect("模型输出必须能被 parse_json 解析");
        assert!(parsed["recommended"].is_object(), "缺少 recommended 对象");
        for field in ["title", "summary", "steps", "why_this", "why_not_others", "confidence"] {
            assert!(parsed["recommended"].get(field).is_some(), "recommended 缺少字段：{field}");
        }
        for field in ["alternatives", "strongest_dissent", "unverified", "failure_conditions", "pilot", "most_worth_verifying"] {
            assert!(parsed.get(field).is_some(), "顶层缺少字段：{field}");
        }
        let steps = parsed["recommended"]["steps"].as_array().cloned().unwrap_or_default();
        assert!(!steps.is_empty(), "steps 为空");
        for step in &steps {
            assert!(step.get("action").is_some(), "step 缺少 action");
        }
        let dissent = &parsed["strongest_dissent"];
        assert!(dissent.get("text").is_some(), "strongest_dissent 缺少 text（反对意见必须保留）");
    }

    /// 手工探针：验证真实免费模型是否遵守本模块的严格 JSON 契约。
    /// 默认忽略（不进入常规测试、不消耗额度），需要时显式运行：
    ///   cargo test --lib decision_council::prompt::tests::probe_free_model -- --ignored --nocapture
    #[test]
    #[ignore]
    fn probe_free_model_returns_parseable_triage_json() {
        let config = crate::deepseek_client::load_ai_config();
        assert_eq!(config.provider, "openrouter", "探针只在免费 OpenRouter 路径下有意义");
        assert!(!config.api_key.trim().is_empty(), "需要本机已配置 API Key");
        let body = json!({
            "messages": [
                {"role": "system", "content": "你是编排官。只输出 JSON。"},
                {"role": "user", "content": triage_prompt("【原始问题】客户要求账期从30天延到90天，200万的单要不要接？\n【证据包】用户自述：可用现金80万。")}
            ],
            "max_tokens": 4000,
            "temperature": 0.3
        });
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let value = runtime.block_on(crate::ai_provider::chat(&config, body, 180)).expect("免费模型调用失败");
        let text = value["choices"][0]["message"]["content"].as_str().unwrap_or("");
        println!("实际模型：{}", value["routed_model"]);
        println!("原始输出前 400 字：{}", text.chars().take(400).collect::<String>());
        let parsed = parse_json(text).expect("模型输出必须能被 parse_json 解析");
        assert!(parsed.get("triage").is_some(), "缺少 triage 字段");
        assert!(parsed["contract"].is_object(), "缺少 contract 对象");
        let angles = parsed["angles"].as_array().cloned().unwrap_or_default();
        println!("usage：{}", value["usage"]);
        println!("finish_reason：{}", value["choices"][0]["finish_reason"]);
        println!("angles 数量：{}", angles.len());
        assert!(angles.len() >= 2, "复杂议题必须给出至少 2 个分析角度");
    }
}
