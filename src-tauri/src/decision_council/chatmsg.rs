//! 群聊气泡的排版层（纯函数，不碰数据库、不发网络请求）。
//!
//! # 为什么要单独抽一层
//!
//! 委员会里每位专家的发言最终都要变成一条聊天消息。如果把 JSON 字段
//! 直接拼成「标签：值」的模板，界面上读起来就是一份提纲，而不是一场讨论。
//! 用户在《AI 决策委员会 · 自然语言表达最高规则》里明确要求：
//!
//! - 「不要为了突出重点，把每句话都单独成段，也不要滥用标题、编号、冒号和列表，
//!   使文章读起来像提纲」；
//! - 「专家群聊要像真正的专业人士在开会，有自然的承接、回应和讨论，
//!   不要机械地逐条输出模板答案」。
//!
//! 所以这里只做**排版**：把模型写好的内容重新组织成自然段落的形态。
//!
//! # 边界（不可越过的三条）
//!
//! 1. **不改内容**。每一句话仍然由模型自己写，本模块不生成任何判断。
//! 2. **不删内容**。依据、修正建议、失效条件、最值得先验证的事，
//!    一个都不许丢；只是从「标签：值」变成自然句子。
//! 3. **不改强度**。`PASS` / `CONCERN` / `BLOCK` / `HIGH` / `MEDIUM` / `LOW`
//!    的中文说法与原义一一对应，不做美化也不做淡化。
//!
//! 机器可读的那一份（`plan_key`、`verdict`、`confidence` 等）仍然原样写进
//! 消息的 `meta`，前端结构化视图照常使用；这里只负责人读的那一段。

use serde_json::Value;

/// 去掉首尾空白。
fn trim(text: &str) -> String {
    text.trim().to_string()
}

/// 去掉末尾的句末标点。
///
/// 拼接时如果不去掉，会出现「做完的标志是法务出具确认意见。。」这种脏输出。
fn strip_end(text: &str) -> String {
    let mut out = trim(text);
    while let Some(last) = out.chars().last() {
        if "。！？!?；;，,、".contains(last) {
            out.pop();
        } else {
            break;
        }
    }
    out.trim().to_string()
}

/// 让文本以句号收尾；空文本返回空串。
fn terminate(text: &str) -> String {
    let t = strip_end(text);
    if t.is_empty() {
        String::new()
    } else {
        format!("{t}。")
    }
}

/// 把若干条模型写的小句合成一句话：去掉每条末尾的句末标点，
/// 用「；」连接，最后统一收一个句号。
///
/// 不这样做的话，模型自己带句号的句子接上模板的句号就会出现「。。」。
fn join_sentences(items: &[String]) -> String {
    let parts: Vec<String> = items
        .iter()
        .map(|item| strip_end(item))
        .filter(|item| !item.is_empty())
        .collect();
    if parts.is_empty() {
        String::new()
    } else {
        format!("{}。", parts.join("；"))
    }
}

/// 把若干段拼成一条气泡文本：段落之间空一行，空段直接丢掉。
fn join_paragraphs(parts: Vec<String>) -> String {
    parts
        .into_iter()
        .map(|p| trim(&p))
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// 结论枚举 → 中文说法。映射必须与原义一一对应，不得美化。
fn verdict_word(verdict: &str) -> Option<&'static str> {
    match verdict.trim().to_ascii_uppercase().as_str() {
        "PASS" => Some("没有发现实质问题"),
        "CONCERN" => Some("有疑问"),
        "BLOCK" => Some("不能通过"),
        _ => None,
    }
}

/// 置信度枚举 → 中文说法。
fn confidence_word(confidence: &str) -> String {
    match confidence.trim().to_ascii_uppercase().as_str() {
        "HIGH" => "高".to_string(),
        "MEDIUM" => "中".to_string(),
        "LOW" => "低".to_string(),
        other => trim(other),
    }
}

/// 触发原因枚举 → 中文说法。
fn trigger_word(trigger: &str) -> String {
    match trigger.trim().to_ascii_uppercase().as_str() {
        "NEW_EVIDENCE" => "出现了新证据".to_string(),
        "VERIFIED_CALC" => "相关计算已经验算过".to_string(),
        "STRONGER_REASONING" => "推理比原来更站得住".to_string(),
        "NOT_CHANGED" => "我没有接受这条意见".to_string(),
        other => trim(other),
    }
}

/// 分诊发言（编排官）。
///
/// 原文是「议题分诊：COUNCIL（复杂议题）\n分析角度：…\n需要先核实：…」，
/// 三行标签读起来像工单。改写成一段编排官真的会说出口的话。
pub fn triage(triage: &str, reason: &str, angles: &[String], must_verify: &[String]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let level = trim(triage);
    let reason = trim(reason);
    if !level.is_empty() {
        parts.push(if reason.is_empty() {
            format!("我把这个问题定为 {}。", level)
        } else {
            format!("我把这个问题定为 {}：{}", level, reason)
        });
    }
    let angles: Vec<String> = angles.iter().map(|a| trim(a)).filter(|a| !a.is_empty()).collect();
    if !angles.is_empty() {
        parts.push(format!(
            "接下来请各位从这几个方向各看一遍：{}",
            join_sentences(&angles)
        ));
    }
    let verify: Vec<String> = must_verify
        .iter()
        .map(|m| trim(m))
        .filter(|m| !m.is_empty())
        .collect();
    if !verify.is_empty() {
        parts.push(format!(
            "结论出来之前，有几件事得先查清楚：{}",
            join_sentences(&verify)
        ));
    }
    join_paragraphs(parts)
}

/// 提案发言（策论家）。
///
/// 步骤按用户规则第 4 条允许分条，但**每一条本身是一句完整的话**：
/// 「1. 先让法务过一遍保函文本。做完的标志是法务出具确认意见。」
pub fn proposal(
    plan_key: &str,
    title: &str,
    summary: &str,
    steps: &[(String, String)],
    conditions: &[String],
    first_verify: &str,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    let key = trim(plan_key);
    let title = trim(title);
    let head = match (key.is_empty(), title.is_empty()) {
        (false, false) => format!("【{}】{}", key, title),
        (false, true) => key,
        (true, false) => title,
        (true, true) => String::new(),
    };
    if !head.is_empty() {
        parts.push(head);
    }
    let summary = trim(summary);
    if !summary.is_empty() {
        parts.push(summary);
    }
    let items: Vec<String> = steps
        .iter()
        .enumerate()
        .filter_map(|(index, (action, checkpoint))| {
            let action = trim(action);
            if action.is_empty() {
                return None;
            }
            let checkpoint = trim(checkpoint);
            if checkpoint.is_empty() {
                Some(format!("{}. {}", index + 1, terminate(&action)))
            } else {
                Some(format!(
                    "{}. {}做完的标志是{}",
                    index + 1,
                    terminate(&action),
                    terminate(&checkpoint)
                ))
            }
        })
        .collect();
    if !items.is_empty() {
        parts.push(format!("落地要分几步走：\n{}", items.join("\n")));
    }
    let conditions: Vec<String> = conditions
        .iter()
        .map(|c| trim(c))
        .filter(|c| !c.is_empty())
        .collect();
    if !conditions.is_empty() {
        parts.push(format!(
            "这条路在什么情况下走不通：{}",
            join_sentences(&conditions)
        ));
    }
    let first = trim(first_verify);
    if !first.is_empty() {
        parts.push(format!("最值得先查清的一件事：{}", terminate(&first)));
    }
    join_paragraphs(parts)
}

/// 审查意见（监察官 / 质疑官 / 领域专家）。
///
/// 三段式保留：说清问题 → 给依据 → 给修正建议，一样都不少。
pub fn review(
    plan_key: &str,
    verdict: &str,
    issue: &str,
    basis: &str,
    suggested_fix: &str,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    let issue = trim(issue);
    let key = trim(plan_key);
    if !issue.is_empty() {
        let lead = match (key.is_empty(), verdict_word(verdict)) {
            (false, Some(word)) => format!("针对 {}，我的意见是{}：{}", key, word, issue),
            (false, None) => format!("针对 {}：{}", key, issue),
            (true, Some(word)) => format!("我的意见是{}：{}", word, issue),
            (true, None) => issue.clone(),
        };
        parts.push(lead);
    }
    let basis = trim(basis);
    if !basis.is_empty() {
        parts.push(format!("依据：{}", basis));
    }
    let fix = trim(suggested_fix);
    if !fix.is_empty() {
        parts.push(fix);
    }
    join_paragraphs(parts)
}

/// 决定性失效条件。
pub fn failure_modes(items: &[String]) -> String {
    let items: Vec<String> = items.iter().map(|m| trim(m)).filter(|m| !m.is_empty()).collect();
    if items.is_empty() {
        return String::new();
    }
    format!(
        "这条路径有 {} 个决定性的失效条件：{}",
        items.len(),
        join_sentences(&items)
    )
}

/// 争议处置（证据核验官）。
pub fn challenge(topic: &str, position: &str, basis: &str, status: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let topic = trim(topic);
    let position = trim(position);
    if !position.is_empty() {
        if topic.is_empty() {
            parts.push(position);
        } else {
            parts.push(format!("关于「{}」，{}", topic, position));
        }
    }
    let basis = trim(basis);
    if !basis.is_empty() {
        parts.push(format!("依据：{}", basis));
    }
    let status = trim(status);
    if !status.is_empty() {
        parts.push(format!("这条争议目前的处置是{}。", status));
    }
    join_paragraphs(parts)
}

/// 修订说明。
///
/// 原来是「X → Y（原因：Z｜触发：NEW_EVIDENCE）」，箭头和竖线像日志。
/// 改写成「从「X」改成「Y」，因为 Z（出现了新证据）。」
pub fn revision(plan_key: &str, version: i64, changes: &[(String, String, String, String)]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let key = trim(plan_key);
    let head = if key.is_empty() {
        format!("我把它修订到 v{}。", version)
    } else {
        format!("{} 修订到 v{}。", key, version)
    };
    parts.push(head);
    let items: Vec<String> = changes
        .iter()
        .enumerate()
        .filter_map(|(index, (from, to, why, trigger))| {
            let from = trim(from);
            let to = trim(to);
            let why = trim(why);
            let trigger = trim(trigger);
            let mut line = format!("{}. ", index + 1);
            match (from.is_empty(), to.is_empty()) {
                (false, false) => line.push_str(&format!("从「{}」改成「{}」", from, to)),
                (false, true) => line.push_str(&format!("「{}」这条不再成立", from)),
                (true, false) => line.push_str(&format!("改成「{}」", to)),
                (true, true) => return None,
            }
            if !why.is_empty() {
                line.push_str(&format!("，因为{}", why));
            }
            if !trigger.is_empty() {
                line.push_str(&format!("（{}）", trigger_word(&trigger)));
            }
            line.push('。');
            Some(line)
        })
        .collect();
    if !items.is_empty() {
        parts.push(format!("改动如下：\n{}", items.join("\n")));
    }
    join_paragraphs(parts)
}

/// 综合结论（议长）。
pub fn synthesis(title: &str, summary: &str, confidence: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let title = trim(title);
    let summary = trim(summary);
    if !title.is_empty() {
        parts.push(format!("我的建议是「{}」。", title));
    }
    if !summary.is_empty() {
        parts.push(summary);
    }
    let confidence = trim(confidence);
    if !confidence.is_empty() {
        parts.push(format!(
            "我对这个建议的把握是{}。",
            confidence_word(&confidence)
        ));
    }
    join_paragraphs(parts)
}

/// 报告复核结论（报告审核官）。
pub fn report_review(verdict: &str, attempt: i32, notes: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let word = match verdict.trim().to_ascii_uppercase().as_str() {
        "PASS" => "可以交付".to_string(),
        "FAIL" => "不能交付".to_string(),
        "UNREVIEWED" => "未经独立复核".to_string(),
        other => trim(other),
    };
    parts.push(format!("这是第 {} 次复核，结论是{}。", attempt, word));
    let notes = trim(notes);
    if !notes.is_empty() {
        parts.push(notes);
    }
    join_paragraphs(parts)
}

/// 从模型 JSON 里读出一个字符串字段。
fn field(data: &Value, key: &str) -> String {
    data.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

/// 从模型 JSON 里读出一个字符串数组。
fn fields(data: &Value, key: &str) -> Vec<String> {
    data.get(key)
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// 提案发言（直接吃模型 JSON）。
pub fn proposal_from_json(plan_key: &str, data: &Value) -> String {
    let steps: Vec<(String, String)> = data
        .get("steps")
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .map(|s| (field(s, "action"), field(s, "checkpoint")))
                .collect()
        })
        .unwrap_or_default();
    proposal(
        plan_key,
        &field(data, "title"),
        &field(data, "summary"),
        &steps,
        &fields(data, "conditions"),
        &field(data, "first_verify"),
    )
}

/// 审查意见（直接吃模型 JSON）。
pub fn review_from_json(plan_key: &str, data: &Value) -> String {
    review(
        plan_key,
        &field(data, "verdict"),
        &field(data, "issue"),
        &field(data, "basis"),
        &field(data, "suggested_fix"),
    )
}

/// 综合结论（直接吃模型 JSON）。
pub fn synthesis_from_json(recommended: &Value) -> String {
    synthesis(
        &field(recommended, "title"),
        &field(recommended, "summary"),
        &field(recommended, "confidence"),
    )
}

/// 修订说明（直接吃模型 JSON）。
pub fn revision_from_json(plan_key: &str, version: i64, changes: &[Value]) -> String {
    let items: Vec<(String, String, String, String)> = changes
        .iter()
        .map(|c| {
            (
                field(c, "from"),
                field(c, "to"),
                field(c, "why"),
                field(c, "trigger"),
            )
        })
        .collect();
    revision(plan_key, version, &items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn proposal_reads_like_prose_not_a_template() {
        let data = json!({
            "title": "有条件接单",
            "summary": "建议先接这一单，但要把付款拆开做，否则 80 万现金扛不住 90 天账期。",
            "steps": [
                {"action": "先让法务过一遍保函文本", "checkpoint": "法务出具确认意见"},
                {"action": "首批控制在 50 万以内", "checkpoint": ""}
            ],
            "conditions": ["客户拒绝提供担保", "首批货到 60 天仍未回款"],
            "first_verify": "保函手续费的实际比例"
        });
        let text = proposal_from_json("P1", &data);
        // 摘要整段出现，不被拆成碎片
        assert!(text.contains("建议先接这一单，但要把付款拆开做，否则 80 万现金扛不住 90 天账期。"));
        // 步骤成句，不是「action checkpoint」拼接
        assert!(text.contains("1. 先让法务过一遍保函文本。做完的标志是法务出具确认意见。"));
        assert!(text.contains("2. 首批控制在 50 万以内。"));
        // 不出现旧版的标签式模板
        assert!(!text.contains("执行步骤："));
        assert!(!text.contains("成立条件："));
        assert!(!text.contains("最值得先验证："));
        // 依据、失效条件、待验证项一个都没丢
        assert!(text.contains("客户拒绝提供担保"));
        assert!(text.contains("保函手续费的实际比例"));
    }

    #[test]
    fn proposal_does_not_produce_double_punctuation() {
        let data = json!({
            "title": "T",
            "summary": "S",
            "steps": [{"action": "做一件事。", "checkpoint": "看到结果。"}],
            "conditions": [], "first_verify": ""
        });
        let text = proposal_from_json("P1", &data);
        assert!(text.contains("做一件事。做完的标志是看到结果。"));
        assert!(!text.contains("。。"));
    }

    #[test]
    fn review_keeps_issue_basis_and_fix() {
        let text = review(
            "P1", "CONCERN",
            "这条账期测算没有把第二批货占用现金算进去，按 90 天账期 80 万现金扛不住。",
            "证据包 ev_3 显示可用现金 80 万",
            "建议把付款拆成首批 20% 预付、尾款 60 天，否则这一单接不了。",
        );
        assert!(text.contains("针对 P1，我的意见是有疑问："));
        assert!(text.contains("80 万现金扛不住"));
        assert!(text.contains("依据：证据包 ev_3 显示可用现金 80 万"));
        assert!(text.contains("建议把付款拆成首批 20% 预付"));
        // 三段都在，不能被合并成一段
        assert_eq!(text.matches("\n\n").count(), 2);
    }

    #[test]
    fn verdict_words_do_not_change_strength() {
        assert_eq!(verdict_word("PASS"), Some("没有发现实质问题"));
        assert_eq!(verdict_word("concern"), Some("有疑问"));
        assert_eq!(verdict_word("BLOCK"), Some("不能通过"));
        assert_eq!(verdict_word("WHATEVER"), None);
    }

    #[test]
    fn synthesis_reads_as_advice() {
        let text = synthesis(
            "有条件接单",
            "建议先接这一单，但要把付款拆开做，并让法务把保函文本过一遍。",
            "HIGH",
        );
        assert!(text.starts_with("我的建议是「有条件接单」。"));
        assert!(text.contains("我对这个建议的把握是高。"));
        assert!(!text.contains("首选："));
        assert!(!text.contains("置信度："));
    }

    #[test]
    fn triage_talks_like_a_chair() {
        let text = triage(
            "COUNCIL",
            "这个问题牵涉现金、税务和交付三条线，单一角度看不全",
            &["现金流可行性".to_string(), "税务合规".to_string()],
            &["客户真实账期".to_string()],
        );
        assert!(text.starts_with("我把这个问题定为 COUNCIL："));
        assert!(text.contains("接下来请各位从这几个方向各看一遍"));
        assert!(text.contains("结论出来之前，有几件事得先查清楚"));
        assert!(!text.contains("议题分诊："));
    }

    #[test]
    fn revision_reads_as_prose() {
        let text = revision(
            "P1", 2,
            &[(
                "首批 100 万".to_string(),
                "首批 50 万".to_string(),
                "现金流只够覆盖一批货".to_string(),
                "NEW_EVIDENCE".to_string(),
            )],
        );
        assert!(text.contains("P1 修订到 v2。"));
        assert!(text.contains("1. 从「首批 100 万」改成「首批 50 万」，因为现金流只够覆盖一批货（出现了新证据）。"));
        assert!(!text.contains("→"));
        assert!(!text.contains("｜"));
    }

    #[test]
    fn challenge_keeps_topic_basis_and_status() {
        let text = challenge(
            "担保能否真的降低坏账",
            "我查过证据包，没有看到实际坏账率数据，所以不能认定担保有效。",
            "证据包只提供了客户注册资本",
            "需要用户确认",
        );
        assert!(text.starts_with("关于「担保能否真的降低坏账」，"));
        assert!(text.contains("依据：证据包只提供了客户注册资本"));
        assert!(text.contains("这条争议目前的处置是需要用户确认。"));
    }

    #[test]
    fn empty_fields_never_leave_dangling_labels() {
        let data = json!({"title": "", "summary": "", "steps": [], "conditions": [], "first_verify": ""});
        let text = proposal_from_json("", &data);
        assert_eq!(text.trim(), "");
    }

    #[test]
    fn failure_modes_lists_all_items() {
        let text = failure_modes(&["客户违约".to_string(), "政策变化".to_string()]);
        assert!(text.contains("客户违约"));
        assert!(text.contains("政策变化"));
        assert!(text.starts_with("这条路径有 2 个决定性的失效条件："));
    }

    /// 人工核对用：把几条真实气泡打印出来，方便肉眼确认排版。
    /// 默认忽略（不进常规测试、不消耗额度）：
    ///   cargo test --lib decision_council::chatmsg::tests::print_sample_bubbles -- --ignored --nocapture
    #[test]
    #[ignore]
    fn print_sample_bubbles() {
        let proposal = proposal_from_json(
            "P1",
            &serde_json::json!({
                "title": "有条件接单",
                "summary": "建议先接这一单，但要把付款拆开做，否则 80 万现金扛不住 90 天账期。第一批控制在 50 万以内，法务把保函文本过一遍之后再签。",
                "steps": [
                    {"action": "先让法务过一遍保函文本", "checkpoint": "法务出具确认意见"},
                    {"action": "首批发货控制在 50 万以内", "checkpoint": "首批订单金额不超过 50 万"}
                ],
                "conditions": ["客户拒绝提供担保", "首批货到 60 天仍未回款"],
                "first_verify": "保函手续费的实际比例"
            }),
        );
        println!("<<<PROPOSAL>>>\n{}\n<<<END>>>", proposal);

        let review = review_from_json(
            "P1",
            &serde_json::json!({
                "plan_key": "P1",
                "verdict": "CONCERN",
                "issue": "这条账期测算没有把第二批货占用现金算进去，按 90 天账期，80 万现金扛不住两批货，但它只算了首批。",
                "basis": "证据包 ev_3 显示可用现金 80 万，首批铺货 50 万已经用掉大半",
                "suggested_fix": "建议把付款拆成首批 20% 预付、尾款 60 天，否则这一单接不了。"
            }),
        );
        println!("<<<REVIEW>>>\n{}\n<<<END>>>", review);

        let synth = synthesis_from_json(&serde_json::json!({
            "title": "有条件接单",
            "summary": "先接这一单，但必须把付款拆开做：首批 20% 预付、尾款 60 天，同时让法务把保函文本过一遍。之所以这样建议，是因为账期从 30 天拖到 90 天，80 万现金扛不住全量铺货；下一步最该先做的是让法务确认保函文本，再让财务按新账期重跑一遍现金流。",
            "confidence": "HIGH"
        }));
        println!("<<<SYNTH>>>\n{}\n<<<END>>>", synth);

        let triage = triage(
            "COUNCIL",
            "这个问题牵涉现金流、税务合规和交付节奏三条线，单一角度看不全",
            &["现金流可行性".to_string(), "税务与开票口径".to_string()],
            &["客户去年的真实回款天数".to_string(), "保函手续费的实际比例".to_string()],
        );
        println!("<<<TRIAGE>>>\n{}\n<<<END>>>", triage);

        let revision = revision_from_json(
            "P1", 2,
            &[serde_json::json!({
                "from": "首批 100 万",
                "to": "首批 50 万",
                "why": "现金流只够覆盖一批货",
                "trigger": "NEW_EVIDENCE"
            })],
        );
        println!("<<<REVISION>>>\n{}\n<<<END>>>", revision);
    }

    #[test]
    fn report_review_states_attempt_and_verdict() {
        let text = report_review("FAIL", 2, "关键风险没有保留下来。");
        assert!(text.starts_with("这是第 2 次复核，结论是不能交付。"));
        assert!(text.contains("关键风险没有保留下来。"));
    }
}
