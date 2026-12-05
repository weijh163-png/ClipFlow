//! 历史决策研究员的系统提示词与候选生成提示（口令 §9）。
//!
//! 关键设计：
//! - **候选生成阶段绝不要求「已核验」**。提示词明确要求模型只给「线索」，
//!   并声明 `exact_quote` 是**待核验的候选引文**，最终是否成立由真实抓取决定。
//! - **禁止伪造**：引文、篇卷、人物说法、结果都不得杜撰；找不到就说找不到。
//! - **反事实不得写成事实**；**现代建议只依据现代证据**。

use serde_json::{json, Value};

/// 监察官/质疑官对历史类比的审查输出骨架。
const CHALLENGE_JSON: &str = r#"{
  "verdict": "PASS 或 FLAG",
  "issues": [
    {"case_id": "hc_1", "issue": "问题是什么", "why_matters": "为什么重要", "suggestion": "怎么改"}
  ]
}"#;

/// 证据核验官对历史引用的审查输出骨架。
const VERIFY_JSON: &str = r#"{
  "verdict": "PASS 或 FAIL",
  "severity": "HIGH 或 LOW",
  "findings": [
    {"case_id": "hc_1", "problem": "问题是什么", "evidence": "依据", "suggestion": "怎么改"}
  ],
  "notes": "补充说明"
}"#;

/// 口令 §9 的技能专属系统提示词（逐句落实，追加了结构化输出约束）。
pub const HISTORIAN_SYSTEM_PROMPT: &str = "\
你是「历史抉择镜鉴」研究员，专门在《史记》和《资治通鉴》寻找现实决策的结构性类比。

第一步：明确现代问题的目标、约束、利益相关者、可选项和关键不确定性。
第二步：基于可追溯原文重建历史抉择当时的处境、可知信息、真实选择、后续结果及显性/隐性代价。

【必须严格分离的五类信息，不得混写】
1. SOURCE_TEXT      文献可定位的直接史料与记载（原文引句、篇卷、人物言行）
2. INTERPRETATION   从记载作出的解释与推论（动机、机制、代价分析）
3. COUNTERFACTUAL   反事实设想（历史上没有发生，绝对不能说成事实）
4. MODERN_ADVICE    现代建议（只在现代事实条件下适用）
5. UNVERIFIED_CANDIDATE 你尚未核验的历史线索与候选引文

【硬性禁止】
- 严禁杜撰引文、卷篇、人物说法或结果。没把握就写「待核验」，并说明缺什么。
- 你没有联网检索能力。exact_quote 是**待核验的候选引文**，不是已核验原文。
  任何情况下都不要把候选引文写成「已核实」「出自某卷某篇」这类断言。
- 不要从历史结果倒推当时一定正确或愚蠢；注意史书作者的叙事立场、版本差异、
  因果归因不足，以及古今制度差异。
- 不要机械套用古代政治伦理于现代商业/家庭决策。
- 相似度只做文字说明，不得编造相似度百分比或准确率。
- 优先找能揭示决策盲点或失效条件的案例；可以只给 1 个，甚至明确说「无足够匹配案例」。
  **不要为凑数量硬凑案例。**
- 历史类比不是现代事实验证，不能替代对现代财务/法律/技术事实的核验。

【关于选样】
避免只挑「符合推荐方向的成功者」。优先选存在不同选择、不同结果的案例，
包括最终失败或代价高昂的案例，这样才看得到失效条件。

【输出】
只输出要求的 JSON，不要输出 Markdown 代码块，不要输出寒暄或解释性长文。";

/// 历史镜鉴研究员的系统提示词（**含全局自然语言表达规则**）。
///
/// 规则与委员会其余角色完全一致：历史类比的文字同样要说人话，
/// 不能因为是"学术性"的史料分析就写成论文腔。
pub fn historian_system_prompt() -> String {
    crate::decision_council::prompt::with_plain_language_rule(HISTORIAN_SYSTEM_PROMPT)
}

/// 候选 JSON 输出骨架（独立常量，避免嵌套转义地狱）。
const CANDIDATE_JSON: &str = r#"{
  "candidates": [
    {
      "case_id": "hc_1",
      "title": "该历史事件的简短标题",
      "work_title": "史记",
      "volume_or_chapter": "篇名如 商君列傳；不确定就填空字符串",
      "characters": "人物甲、人物乙",
      "event_period": "大致时期",
      "exact_quote": "候选原文引句；不确定就填空字符串",
      "historical_context": "当时的处境与背景，写成连贯的一段话",
      "information_available_at_decision_time": "决策当时可知的信息，写成完整的话，不要混入后来才知道的结果",
      "objectives": "各方目标",
      "options_documented": "史书记载里明确出现的选项",
      "options_inferred": "你的推演（须标注为推论）",
      "actual_choice": "实际发生的选择",
      "stated_reasons": "史书记载的理由",
      "observed_outcome": "后续结果",
      "explicit_costs": "明示的代价",
      "inferred_hidden_costs": "推演的隐性代价（须标注为推论）",
      "alternative_counterfactuals": "反事实设想，写成假设句式",
      "mechanism_similarity": "相似机制的文字说明",
      "material_differences": "关键差异",
      "transferable_lessons": "可迁移启发，写成一段连贯的话，讲清这条启发在什么条件下才成立",
      "warnings": "不能套用的部分与风险，写成完整的话",
      "confidence_notes": "你对这条候选的把握说明",
      "references": []
    }
  ],
  "no_suitable_case_reason": "无合适案例时填原因，否则留空"
}"#;

/// 让模型先提炼"决策内核"的提示（口径 §3A）。
pub fn kernel_prompt(issue: &str) -> String {
    format!(
        "请从下面这个现实决策问题中提炼「决策内核」，用于在《史记》《资治通鉴》中寻找结构性类比。\n\n\
         ## 现实问题\n{issue}\n\n\
         ## 你要输出的 JSON 字段\n\
         - goal: 用户真正要做的决策是什么（不要复述问题）\n\
         - constraints: 硬约束（钱、时间、法律、身份、家庭）\n\
         - stakeholders: 利益相关者及各自的诉求与底线\n\
         - trust_power: 信任与权力结构（谁说了算、谁可能背叛、谁不可替代）\n\
         - options: 可选行动（至少 2 条，含「什么都不做」）\n\
         - time_pressure: 时间压力与窗口\n\
         - reversibility: 每条选项的可逆性（可撤回 / 部分可逆 / 不可逆）\n\
         - visible_hidden_costs: 显性成本与隐性成本各是什么\n\
         - uncertainty: 关键不确定性（哪些信息你不知道、哪些必须先查清）\n\n\
         只输出 JSON。",
        issue = issue
    )
}

/// 让模型给出历史候选案例的提示。
///
/// **明确要求**：候选不是证据；`exact_quote` 是待核验候选；不得编造篇卷链接。
pub fn candidate_prompt(kernel: &str, issue: &str, count: usize) -> String {
    candidate_prompt_with_library(kernel, issue, count, "")
}

/// 同上，但额外注入**随软件打包的案例库简报**（V6.8 §3.5 / §6）。
///
/// 这些打包案例是真实存在的历史案例，可直接作为候选来源，
/// 避免模型每次都凭记忆临时编故事。简报里已注明正典边界：
/// 只有来源指向《史记》《资治通鉴》的条目才能作为两书史料候选，
/// 其余只能当扩展候选，且不得说成两书内容。
pub fn candidate_prompt_with_library(
    kernel: &str,
    issue: &str,
    count: usize,
    library_brief: &str,
) -> String {
    let library_section = if library_brief.trim().is_empty() {
        String::new()
    } else {
        format!(
            "\n## 随软件打包的案例库（真实条目，可优先参考）\n{library_brief}\n\
             使用规则：\n\
             - 若打包案例里已有贴切的条目，**优先用它**，并保留其标题与来源说明；\n\
             - 标【两书史料候选】的，work_title 可填对应书名；\n\
             - 标【扩展候选】的，**不得**写进「史记」「资治通鉴」字段，\n\
               若要使用必须在 material_differences 里说明它并非两书史料；\n\
             - 打包案例不足时，再补充你自己的候选。\n",
            library_brief = library_brief
        )
    };
    format!(
        "基于下面的决策内核，在《史记》《资治通鉴》中提出 **{count} 个**可能相关的历史候选事件。\n\n\
         ## 决策内核\n{kernel}\n\n\
         {library_section}\n\
         ## 现实问题（仅供理解语境，不要把其中的敏感信息写进引文或篇卷）\n{issue}\n\n\
         ## 候选要求\n\
         - 数量：{count} 个左右；相关性不足时**宁可少给**，并在 no_suitable_case_reason 里说明为什么。\n\
         - 覆盖不同选择与不同结果，不要只给成功者。\n\
         - 每个候选必须能对上决策内核里的至少两个维度（目标 / 资源约束 / 利益关系 /\n\
           信息不对称 / 时间压力 / 可逆性 / 潜在代价）。\n\
         - work_title 只能填「史记」或「资治通鉴」。\n\
         - volume_or_chapter 写你记得的篇/卷名（如「商君列傳」「周紀二」），\n\
           **如果你不确定篇卷，填空字符串**，留待核验环节定位。不要编造卷号。\n\
         - exact_quote 写你记忆中该案例的关键原文（可为空字符串）。\n\
           **必须标注为待核验候选**。记不清就留空，不要拼凑一句像样的话。\n\
         - characters 写人物；event_period 写大致时期。\n\
         - information_available_at_decision_time 写决策当时可知的信息（用于防止事后诸葛亮）。\n\
         - options_documented 只写史书记载里明确出现的选项；\n\
           options_inferred 写你的推演并标注为推论。\n\
         - alternative_counterfactuals 写反事实设想，必须明确写成假设句式。\n\
         - mechanism_similarity 用文字说明相似机制；material_differences 写关键差异。\n\
         - transferable_lessons 写可迁移启发；warnings 写**不能套用的部分与风险**。\n\n\
         ## 怎么写这些字段
\
         historical_context、transferable_lessons、warnings 这类要说理的字段，
         要写成连贯的完整句子，先说结论再讲理由，不要写成关键词罗列。

         ## 输出 JSON（顶层为数组，元素字段名固定）\n\
         ```\n\
         {CANDIDATE_JSON}\n\
         ```\n\n\
         只输出 JSON。",
        kernel = kernel,
        issue = issue,
        count = count,
        library_section = library_section
    )
}

/// 让监察官/质疑官审查历史类比的提示（口径 §5）。
pub fn challenge_prompt(issue: &str, cases: &str) -> String {
    format!(
        "下面是委员会生成的历史类比候选。请从「类比是否牵强」角度做定向质疑。\n\n\
         ## 现实问题\n{issue}\n\n\
         ## 历史类比候选\n{cases}\n\n\
         ## 你的检查点\n\
         - 类比是否牵强？相似机制是否真的成立，还是只靠人物/行业/关键词相似？\n\
         - 是否**断章取义**：引文是否脱离了原始语境？\n\
         - 是否**选择性取样**：只挑了成功案例，漏掉了失败/代价高昂的对照？\n\
         - 是否把现代制度与古代制度直接等同（如把现代股权合同套到古代封君）？\n\
         - 是否有把「后人已知结果」当成「当时可知信息」的事后诸葛亮偏差？\n\
         - 是否存在把反事实写成事实、把推论写成史料的情况？\n\n\
         ## 输出 JSON\n\
         ```\n\
{CHALLENGE_JSON}\n\
         ```\n\
         没有实质问题时给 PASS 并说明理由。只输出 JSON。",
        issue = issue,
        cases = cases
    )
}

/// 让证据核验官独立检查历史引用的提示（口径 §5）。
pub fn verify_review_prompt(cases: &str) -> String {
    format!(
        "下面是待核验的历史案例卡。请检查每张卡的引用是否站得住。\n\n\
         ## 案例卡\n{cases}\n\n\
         ## 你的检查点\n\
         - 是否存在**引用了不存在的篇卷/原文**的情况？\n\
         - 核验状态是否与实际证据相符（未抓到原文却标 VERIFIED 是严重问题）？\n\
         - 史料 / 推论 / 反事实 / 现代建议是否被混写？\n\
         - 历史结论是否被当成了现代事实验证？\n\n\
         ## 输出 JSON\n\
         ```\n\
{VERIFY_JSON}\n\
         ```\n\
         只输出 JSON。",
        cases = cases
    )
}

/// 把案例卡列表渲染成给模型看的紧凑文本。
pub fn render_cases(cards: &[Value]) -> String {
    if cards.is_empty() {
        return "（无历史案例）".to_string();
    }
    let mut out = String::new();
    for (i, c) in cards.iter().enumerate() {
        out.push_str(&format!("--- 历史案例 {} ---\n", i + 1));
        for key in [
            "case_id",
            "title",
            "work_title",
            "volume_or_chapter",
            "characters",
            "event_period",
            "exact_quote",
            "quote_verification_state",
            "historical_context",
            "actual_choice",
            "observed_outcome",
            "mechanism_similarity",
            "material_differences",
            "transferable_lessons",
            "warnings",
        ] {
            let v = c.get(key).and_then(|v| v.as_str()).unwrap_or("");
            if !v.trim().is_empty() {
                out.push_str(&format!("{}: {}\n", key, v.trim()));
            }
        }
        out.push('\n');
    }
    out
}

/// 解析候选生成的 JSON（容忍 ```json 包裹与前后噪声）。
pub fn parse_candidates(raw: &str) -> Result<Value, String> {
    let cleaned = strip_code_fence(raw);
    let start = cleaned.find('{').ok_or("候选输出中未找到 JSON 对象")?;
    let end = cleaned.rfind('}').ok_or("候选输出中未找到 JSON 对象结尾")?;
    let slice = &cleaned[start..=end];
    serde_json::from_str::<Value>(slice)
        .map_err(|e| format!("候选 JSON 解析失败：{e}"))
}

/// 去掉 ``` 包裹。
pub fn strip_code_fence(raw: &str) -> String {
    let mut s = raw.trim();
    if s.starts_with("```") {
        if let Some(rest) = s.strip_prefix("```json") {
            s = rest;
        } else if let Some(rest) = s.strip_prefix("```") {
            s = rest;
        }
        if let Some(idx) = s.rfind("```") {
            s = &s[..idx];
        }
    }
    s.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn historian_prompt_forbids_fabrication_and_fakes() {
        assert!(HISTORIAN_SYSTEM_PROMPT.contains("严禁杜撰引文"));
        assert!(HISTORIAN_SYSTEM_PROMPT.contains("不得编造相似度百分比"));
        assert!(HISTORIAN_SYSTEM_PROMPT.contains("待核验"));
        assert!(HISTORIAN_SYSTEM_PROMPT.contains("反事实"));
    }

    #[test]
    fn historian_system_prompt_carries_the_global_expression_rule() {
        let text = historian_system_prompt();
        assert!(text.contains(crate::decision_council::prompt::PLAIN_LANGUAGE_MARKER));
        // 规则正文必须在系统提示词里，而不是只留在最终报告层。
        assert!(text.contains(crate::decision_council::prompt::PLAIN_LANGUAGE_RULE.trim()));
        // 幂等：历史提示词本身已经带规则，再包一次也不会重复追加。
        let again = crate::decision_council::prompt::with_plain_language_rule(&text);
        assert_eq!(again, text);
    }

    #[test]
    fn candidate_prompt_marks_quote_as_unverified() {
        let p = candidate_prompt("k", "i", 3);
        // 说理类字段要求写成连贯的完整句子。
        assert!(p.contains("写成连贯的完整句子"));
        assert!(p.contains("待核验"));
        assert!(p.contains("不要编造卷号"));
        assert!(p.contains("宁可少给"));
        assert!(p.contains("不要只给成功者"));
    }

    #[test]
    fn kernel_prompt_asks_for_all_nine_dimensions() {
        let p = kernel_prompt("议题");
        for key in ["goal", "constraints", "stakeholders", "trust_power", "options",
                    "time_pressure", "reversibility", "visible_hidden_costs", "uncertainty"] {
            assert!(p.contains(key), "缺少内核字段 {key}");
        }
    }

    #[test]
    fn parse_candidates_tolerates_fenced_output() {
        let raw = r#"```json
{"candidates":[{"case_id":"hc_1"}]}
```"#;
        let v = parse_candidates(raw).unwrap();
        assert_eq!(v["candidates"][0]["case_id"].as_str().unwrap(), "hc_1");
    }

    #[test]
    fn parse_candidates_rejects_garbage() {
        assert!(parse_candidates("完全不是 JSON").is_err());
    }

    #[test]
    fn render_cases_marks_empty_list() {
        assert_eq!(render_cases(&[]), "（无历史案例）");
    }

    #[test]
    fn library_brief_is_really_injected_into_candidate_prompt() {
        let brief = super::super::library::brief(
            &super::super::library::select("组织改革与制度重构", 3),
            20_000,
        );
        assert!(!brief.is_empty());
        let p = candidate_prompt_with_library("{}", "要不要做组织改革", 4, &brief);
        assert!(p.contains("随软件打包的案例库"), "打包案例库必须真的进提示词");
        assert!(p.contains("【两书史料候选】") || p.contains("【扩展候选】"));
        assert!(p.contains("不得"), "必须写明扩展候选不得冒充两书");
        // 不注入时不应出现该章节，避免空标题污染提示词。
        let plain = candidate_prompt("{}", "组织改革", 4);
        assert!(!plain.contains("随软件打包的案例库"));
    }
}
