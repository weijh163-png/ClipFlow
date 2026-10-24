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
{{\n  \"triage\": \"SIMPLE|DATA_CHECK|COUNCIL|MAJOR\",\n  \"triage_reason\": \"为什么归入该档，一句话\",\n  \"contract\": {{\n    \"goal\": \"用户真正想要的产出\",\n    \"scope\": \"时间/地域/组织范围\",\n    \"known_facts\": [\"已确认的事实\"],\n    \"success_criteria\": [\"怎样算解决了\"],\n    \"resources\": \"预算、人力、时间\",\n    \"hard_constraints\": [\"不可违反的约束\"],\n    \"missing_info\": [\"缺失且影响结论的信息\"]\n  }},\n  \"angles\": [\n    {{\"angle\": \"分析角度的实质描述\", \"role_id\": \"finance_tax|tech_arch|cost_benefit|legal|business|supply_market|general\"}}\n  ],\n  \"must_verify\": [\"结论成立前必须核实的具体事实\"]\n}}\n\
规则：angles 至少 2 项且实质不同（SIMPLE 档可 1 项）；不要输出 JSON 以外的任何文字。"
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
{{\n  \"title\": \"方案名称（12 字内）\",\n  \"angle\": \"本条路径的核心角度\",\n  \"summary\": \"200 字内说清做什么、为什么可行\",\n  \"steps\": [{{\"action\": \"具体动作\", \"owner\": \"责任角色\", \"checkpoint\": \"完成判据\"}}],\n  \"claims\": [{{\"text\": \"一条关键论断\", \"type\": \"FACT|ASSUMPTION|INFERENCE\", \"importance\": \"HIGH|MEDIUM|LOW\", \"evidence_refs\": [\"引用的证据编号，如 ev_xxx\"]}}],\n  \"expected_effect\": \"预期效果，含口径\",\n  \"cost\": \"投入与成本口径\",\n  \"risks\": [\"真实风险，不要空话\"],\n  \"conditions\": [\"什么情况下这条路会失效\"],\n  \"first_verify\": \"最值得先验证的一项事实\"\n}}\n\
注意：claims 中的 FACT 必须能在证据包里找到对应编号，否则请标为 ASSUMPTION 或 INFERENCE。"
    )
}

pub fn audit_prompt(brief: &str, plans: &str, role_name: &str, focus: &str) -> String {
    format!(
        "{brief}\n\n【待审查候选方案】\n{plans}\n\n【你的角色】{role_name}\n【审查重点】{focus}\n\n\
只输出一个 JSON 对象：\n\
{{\n  \"reviews\": [\n    {{\"plan_key\": \"被审查方案的 plan_key\", \"claim_ref\": \"被质疑的论断原文（没有则空字符串）\", \"verdict\": \"PASS|CONCERN|BLOCK\", \"severity\": \"HIGH|MEDIUM|LOW\", \"issue\": \"具体问题\", \"basis\": \"你的依据（证据编号/计算/业务常识）\", \"suggested_fix\": \"可执行的修正建议\", \"verify_action\": \"如何用低成本方式验证\"}}\n  ],\n  \"disputes\": [\n    {{\"topic\": \"需要裁决的争议点\", \"plan_key\": \"相关方案\", \"offense\": \"质疑方观点\", \"defense\": \"可预期的辩护\", \"how_to_verify\": \"核验办法\"}}\n  ],\n  \"failure_modes\": [\"决定性失效条件\"],\n  \"missing_alternatives\": [\"被遗漏但真实存在的替代路径\"]\n}}\n\
规则：没有实质问题的方案给 PASS，不要为凑数量硬造质疑；每条 review 必须绑定 plan_key。"
    )
}

pub fn challenge_prompt(brief: &str, plans: &str, disputes: &str, role_name: &str) -> String {
    format!(
        "{brief}\n\n【候选方案】\n{plans}\n\n【待裁决争议】\n{disputes}\n\n【你的角色】{role_name}\n\n\
针对上述争议逐条回应，只输出一个 JSON 对象：\n\
{{\n  \"responses\": [\n    {{\"dispute_topic\": \"对应争议点\", \"position\": \"你的判断\", \"basis\": \"依据\", \"concede\": true/false, \"what_would_change_my_mind\": \"什么证据会让你改口\"}}\n  ],\n  \"conclusion\": \"针对本议题的一句话结论\"\n}}\n\
规则：不能仅因多数人赞成而改口；只有新证据、经验证的计算或更强推理才构成改口理由。"
    )
}

pub fn revise_prompt(brief: &str, own_plan: &str, reviews: &str, resolved: &str, role_name: &str) -> String {
    format!(
        "{brief}\n\n【你上一版方案】\n{own_plan}\n\n【针对它的审查意见】\n{reviews}\n\n【已核验/已裁决的信息】\n{resolved}\n\n【你的角色】{role_name}\n\n\
请修订你的方案，只输出一个 JSON 对象：\n\
{{\n  \"title\": \"方案名称\",\n  \"summary\": \"修订后摘要\",\n  \"steps\": [{{\"action\": \"\", \"owner\": \"\", \"checkpoint\": \"\"}}],\n  \"claims\": [{{\"text\": \"\", \"type\": \"FACT|ASSUMPTION|INFERENCE\", \"importance\": \"HIGH|MEDIUM|LOW\", \"evidence_refs\": []}}],\n  \"changes\": [{{\"from\": \"上一版怎么说\", \"to\": \"现在怎么说\", \"why\": \"为什么改\", \"trigger\": \"NEW_EVIDENCE|VERIFIED_CALC|STRONGER_REASONING|NOT_CHANGED\"}}],\n  \"retained_concerns\": [\"仍然坚持的分歧与成立条件\"],\n  \"conditions\": [\"失效条件\"]\n}}\n\
规则：如果审查意见不成立，明确写 NOT_CHANGED 并说明理由，不要为了和谐而改口。"
    )
}

pub fn synthesize_prompt(brief: &str, plans: &str, reviews: &str, disputes: &str, evidence_note: &str) -> String {
    format!(
        "{brief}\n\n【候选方案（含修订版）】\n{plans}\n\n【审查意见】\n{reviews}\n\n【争议与裁决状态】\n{disputes}\n\n【证据可靠性】\n{evidence_note}\n\n\
作为议长，在统一目标下作出取舍。只输出一个 JSON 对象：\n\
{{\n  \"recommended\": {{\n    \"title\": \"首选方案名称\",\n    \"summary\": \"300 字内：推荐做什么、为什么、怎么做\",\n    \"steps\": [{{\"step\": 1, \"action\": \"\", \"owner\": \"\", \"checkpoint\": \"\"}}],\n    \"why_this\": \"为什么选它（对齐成功标准）\",\n    \"why_not_others\": [{{\"plan\": \"方案名\", \"reason\": \"不选的具体理由\"}}],\n    \"conditions\": [\"建议成立的前提\"],\n    \"warning_thresholds\": [\"什么指标到什么水平就该调整\"],\n    \"confidence\": \"HIGH|MEDIUM|LOW\"\n  }},\n  \"alternatives\": [{{\"title\": \"次优方案\", \"when_to_choose\": \"什么情况下改选它\", \"main_risk\": \"主要风险\"}}],\n  \"strongest_dissent\": {{\"text\": \"最强反对意见原文意思\", \"held_by\": \"哪个角色\", \"valid_when\": \"它在什么条件下成立\"}},\n  \"unverified\": [\"尚未核实的项\"],\n  \"risks\": [\"主要风险\"],\n  \"failure_conditions\": [\"决定性失效条件\"],\n  \"pilot\": {{\"action\": \"最小验证实验\", \"metric\": \"看什么指标\", \"decision_rule\": \"什么结果继续、什么结果停止\"}},\n  \"most_worth_verifying\": {{\"fact\": \"最值得先验证的一项事实\", \"method\": \"怎么验证\", \"impact\": \"若被推翻会怎样改变建议\"}},\n  \"open_questions\": [\"留给用户的决定项\"]\n}}\n\
规则：不得把各角色答案拼接或投票定案；证据不足时给有条件推荐 + 试点方案，不要写\"无法判断\"。"
    )
}

pub fn report_review_prompt(report: &str) -> String {
    format!(
        "【待复核报告】\n{report}\n\n\
只输出一个 JSON 对象：\n\
{{\n  \"verdict\": \"PASS|FAIL\",\n  \"issues\": [{{\"area\": \"goal_coverage|evidence_mapping|calculation|dissent|conditions|format\", \"detail\": \"具体缺陷\", \"severity\": \"HIGH|MEDIUM|LOW\"}}],\n  \"notes\": \"一句话结论\"\n}}\n\
只要存在 HIGH 缺陷即判 FAIL。"
    )
}

pub fn direct_answer_prompt(brief: &str) -> String {
    format!(
        "{brief}\n\n请直接给出你的分析与建议。只输出一个 JSON 对象：\n\
{{\n  \"recommended\": {{\"title\": \"\", \"summary\": \"\", \"steps\": [{{\"step\": 1, \"action\": \"\", \"owner\": \"\", \"checkpoint\": \"\"}}], \"why_this\": \"\", \"why_not_others\": [], \"conditions\": [], \"warning_thresholds\": [], \"confidence\": \"MEDIUM\"}},\n  \"alternatives\": [],\n  \"strongest_dissent\": {{\"text\": \"\", \"held_by\": \"\", \"valid_when\": \"\"}},\n  \"unverified\": [],\n  \"risks\": [],\n  \"failure_conditions\": [],\n  \"pilot\": {{\"action\": \"\", \"metric\": \"\", \"decision_rule\": \"\"}},\n  \"most_worth_verifying\": {{\"fact\": \"\", \"method\": \"\", \"impact\": \"\"}},\n  \"open_questions\": []\n}}"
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
