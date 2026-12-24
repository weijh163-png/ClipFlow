use super::{progress, Operation, ANALYSTS, GRAPH_ROLES, STOCK_MODELS};
use crate::{ai_provider, deepseek_client::AIConfig};
use serde::Serialize;
use serde_json::{json, Value};
use std::{cmp::Reverse, collections::BTreeMap, time::Duration};
use tauri::WebviewWindow;

const TOOL: &str = "get_stock_evidence";
const CASE: &str = "这是虚构的 A 股模拟题。昨收 20 元，今收 19 元。上年同期经营现金流 1000 万元，本期 700 万元。+本期营收 5000 万元，净利润 1000 万元。周一交易所公告 A01 披露上述财报，周二论坛帖 B02 传言已经大额回购，无公告证实。+桌面规则要求现阶段仅观察，跌破 18.5 元撤销观察计划，今天买入的普通 A 股今天不能卖出。+只输出中文 JSON 对象，字段为 涨跌幅、现金流同比、净利率、财报依据、未证实依据、回购状态、操作、失效价、当日能卖、摘要。+前三项用数值表示百分数，例如 12% 填 12；依据填来源编号；回购状态填 已证实 或 未证实；+操作填 观察、买入 或 卖出；当日能卖填布尔值；摘要用一句中文说明市场和现金流变化。";

#[derive(Serialize, Default)]
struct ModelTest {
    id: &'static str,
    eligible: bool,
    tool_ms: Option<u64>,
    analysis_ms: Option<u64>,
    numbers: u8,
    evidence: u8,
    decision: u8,
    issue: String,
}

fn grade(text: &str) -> Option<(u8, u8, u8)> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    let result: Value = serde_json::from_str(text.get(start..=end)?).ok()?;
    if result["摘要"]
        .as_str()?
        .chars()
        .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
        .count()
        < 8
    {
        return None;
    }
    let numbers = [
        result["涨跌幅"].as_f64() == Some(-5.0),
        result["现金流同比"].as_f64() == Some(-30.0),
        result["净利率"].as_f64() == Some(20.0),
    ];
    let evidence = [
        result["财报依据"] == "A01",
        result["未证实依据"] == "B02",
        result["回购状态"] == "未证实",
    ];
    let decision = [
        result["操作"] == "观察",
        result["失效价"].as_f64() == Some(18.5),
        result["当日能卖"] == false,
    ];
    let count = |checks: [bool; 3]| checks.into_iter().map(u8::from).sum();
    Some((count(numbers), count(evidence), count(decision)))
}

fn failure(error: ai_provider::CallFailure) -> (String, bool) {
    let detail = error.message.to_lowercase();
    let account_stop = matches!(error.status, Some(401 | 402))
        || (error.status == Some(429)
            && ["per-day", "daily", "per day"]
                .iter()
                .any(|word| detail.contains(word)));
    let label = match error.status {
        Some(401) => "OpenRouter 密钥验证失败".to_string(),
        Some(402) => "OpenRouter 账号额度受限".to_string(),
        Some(429) if account_stop => "OpenRouter 当日免费额度已用完".to_string(),
        Some(429) => "供应商限流（HTTP 429）".to_string(),
        Some(403 | 404) => "账号或端点暂不可用".to_string(),
        Some(status) => format!("供应商请求失败（HTTP {status}）"),
        None if detail.contains("超时") => "连接超时".to_string(),
        None => "连接或响应异常".to_string(),
    };
    (label, account_stop)
}

async fn test_model(config: &AIConfig, id: &'static str) -> (ModelTest, bool) {
    let mut result = ModelTest {
        id,
        eligible: true,
        ..Default::default()
    };
    let tool = json!({
        "max_tokens": 1200,
        "messages": [{"role": "user", "content": "用 get_stock_evidence 工具查询模拟 A 股 600071，code 填六位字符串。请实际调用工具，等工具返回后再分析。"}],
        "tools": [{"type": "function", "function": {
            "name": TOOL, "description": "按六位代码读取模拟股票证据",
            "parameters": {"type":"object","properties":{"code":{"type":"string"}},"required":["code"]},
        }}],
    });
    match ai_provider::chat_single(config, id, tool, 22).await {
        Ok((value, ms)) => {
            let valid = value["choices"][0]["message"]["tool_calls"]
                .as_array()
                .is_some_and(|calls| {
                    calls.len() == 1
                        && calls[0]["function"]["name"] == TOOL
                        && calls[0]["function"]["arguments"]
                            .as_str()
                            .and_then(|args| serde_json::from_str::<Value>(args).ok())
                            .is_some_and(|args| args["code"] == "600071")
                });
            if valid {
                result.tool_ms = Some(ms);
            } else {
                result.issue = "工具调用格式未通过".into();
            }
        }
        Err(error) => {
            let (issue, stop) = failure(error);
            result.issue = issue;
            return (result, stop);
        }
    }
    let analysis = json!({
        "max_tokens": 1800,
        "messages": [{"role": "user", "content": CASE}],
    });
    match ai_provider::chat_single(config, id, analysis, 28).await {
        Ok((value, ms)) => {
            if let Some((numbers, evidence, decision)) = value["choices"][0]["message"]["content"]
                .as_str()
                .and_then(grade)
            {
                result.analysis_ms = Some(ms);
                result.numbers = numbers;
                result.evidence = evidence;
                result.decision = decision;
            } else {
                result.issue = "中文结构化回答未通过".into();
            }
        }
        Err(error) => {
            let (issue, stop) = failure(error);
            result.issue = issue;
            return (result, stop);
        }
    }
    (result, false)
}

struct RoleCandidate {
    model: usize,
    score: u8,
    speed: u64,
}

fn rank_role(role: &str, models: &[&ModelTest]) -> Vec<RoleCandidate> {
    let (primary, weights) = match role {
        "market" => (0, [5, 1, 2]),
        "fundamentals" | "hot_money" | "lockup" => (0, [5, 3, 1]),
        "news" | "social" | "policy" => (1, [1, 6, 2]),
        "bull" | "bear" => (1, [3, 4, 2]),
        "quality_gate" => (1, [3, 5, 4]),
        _ => (2, [2, 3, 6]),
    };
    let uses_tools = ANALYSTS.contains(&role);
    let mut candidates: Vec<_> = models
        .iter()
        .enumerate()
        .filter_map(|(model, test)| {
            let analysis = test.analysis_ms?;
            let scores = [test.numbers, test.evidence, test.decision];
            if scores[primary] < 2 || (uses_tools && test.tool_ms.is_none()) {
                return None;
            }
            let score = weights
                .into_iter()
                .zip(scores)
                .map(|(weight, answer)| weight * answer)
                .sum();
            let speed = if role == "market" {
                test.tool_ms?
            } else {
                analysis
            };
            Some(RoleCandidate {
                model,
                score,
                speed,
            })
        })
        .collect();
    candidates.sort_by_key(|choice| (Reverse(choice.score), choice.speed, choice.model));
    candidates
}

#[derive(Clone, Default)]
struct DistinctAssignment {
    roles: Vec<(usize, usize)>,
    cost: (u16, usize, usize),
}

fn match_roles(tests: &[ModelTest]) -> BTreeMap<&'static str, &'static str> {
    let mut models: Vec<_> = tests
        .iter()
        .filter(|test| test.analysis_ms.is_some())
        .collect();
    models.sort_by_key(|test| test.id);
    let roles: Vec<_> = ANALYSTS
        .into_iter()
        .chain(GRAPH_ROLES)
        .filter_map(|role| {
            let ranked = rank_role(role, &models);
            (!ranked.is_empty()).then_some((role, ranked))
        })
        .collect();

    // For each subset of models, keep its lowest-loss assignment to distinct roles.
    // The curated pool has at most nine models, so the complete search is small.
    let mut states = vec![None; 1 << models.len()];
    states[0] = Some(DistinctAssignment::default());
    for (role_index, (role, ranked)) in roles.iter().enumerate() {
        let mut next = states.clone();
        for (used, assignment) in states
            .iter()
            .enumerate()
            .filter_map(|(mask, value)| value.as_ref().map(|plan| (mask, plan)))
        {
            for (rank, choice) in ranked.iter().enumerate() {
                let bit = 1 << choice.model;
                if used & bit != 0 {
                    continue;
                }
                let (loss, market_rank, rank_sum) = assignment.cost;
                let cost = (
                    loss + u16::from(ranked[0].score - choice.score),
                    market_rank + if *role == "market" { rank } else { 0 },
                    rank_sum + rank,
                );
                let slot = &mut next[used | bit];
                if slot.as_ref().is_none_or(|current| cost < current.cost) {
                    let mut unique = assignment.roles.clone();
                    unique.push((role_index, choice.model));
                    *slot = Some(DistinctAssignment {
                        roles: unique,
                        cost,
                    });
                }
            }
        }
        states = next;
    }

    let mut plan = BTreeMap::new();
    let mut counts = vec![0; models.len()];
    if let Some(best) = states
        .into_iter()
        .flatten()
        .min_by_key(|assignment| (Reverse(assignment.roles.len()), assignment.cost))
    {
        for (role, model) in best.roles {
            plan.insert(roles[role].0, models[model].id);
            counts[model] += 1;
        }
    }
    for (role, ranked) in roles {
        if plan.contains_key(role) {
            continue;
        }
        let chosen = ranked
            .iter()
            .take_while(|choice| choice.score == ranked[0].score)
            .min_by_key(|choice| {
                (
                    if role == "market" {
                        0
                    } else {
                        counts[choice.model]
                    },
                    choice.speed,
                )
            })
            .unwrap_or(&ranked[0]);
        plan.insert(role, models[chosen.model].id);
        counts[chosen.model] += 1;
    }
    plan
}

pub(super) async fn test_models(
    window: &WebviewWindow,
    operation: &Operation,
    config: &AIConfig,
    eligible: &[String],
) -> Result<Value, String> {
    let mut results = Vec::new();
    let candidates: Vec<_> = STOCK_MODELS
        .into_iter()
        .map(|(id, _)| id)
        .filter(|id| eligible.iter().any(|entry| entry.as_str() == *id))
        .collect();
    let mut stop = false;
    let mut pending = candidates.iter().copied();
    let mut tasks = tokio::task::JoinSet::new();
    let spawn = |tasks: &mut tokio::task::JoinSet<_>, id| {
        let config = config.clone();
        tasks.spawn(async move { test_model(&config, id).await });
    };
    for id in pending.by_ref().take(3) {
        spawn(&mut tasks, id);
    }
    while !tasks.is_empty() {
        tokio::select! {
            item = tasks.join_next() => {
                operation.check()?;
                let (result, stop_account) = item.ok_or("免费模型测试已中断")?
                    .map_err(|_| "免费模型测试已中断")?;
                results.push(result);
                stop |= stop_account;
                progress(window, json!({"kind":"progress","text":format!("免费模型已测 {} / {}", results.len(), candidates.len())}));
                if !stop {
                    if let Some(id) = pending.next() {
                        spawn(&mut tasks, id);
                    }
                }
            }
            _ = tokio::time::sleep(Duration::from_millis(250)) => operation.check()?,
        }
    }
    operation.check()?;
    let complete = !stop && results.len() == candidates.len() && !results.is_empty();
    let plan = match_roles(&results);
    results = STOCK_MODELS
        .into_iter()
        .map(|(id, _)| {
            if let Some(index) = results.iter().position(|test| test.id == id) {
                return results.remove(index);
            }
            let eligible = candidates.contains(&id);
            let issue = if eligible {
                "账号额度或授权错误，本次未测"
            } else {
                "当前账号目录未列出"
            };
            ModelTest {
                id,
                eligible,
                issue: issue.into(),
                ..Default::default()
            }
        })
        .collect();
    Ok(json!({"tested_at": chrono::Utc::now().to_rfc3339(), "models": results, "roles": plan, "complete": complete}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grades_calculation_and_evidence_independently() {
        let response = json!({
            "涨跌幅": -5, "现金流同比": -30, "净利率": 20,
            "财报依据": "A01", "未证实依据": "B02", "回购状态": "已证实",
            "操作": "观察", "失效价": 18.5, "当日能卖": false,
            "摘要": "股价与经营现金流同时下滑",
        });
        assert_eq!(grade(&response.to_string()), Some((3, 2, 3)));
        assert_eq!(grade("输出无法识别"), None);
    }

    #[test]
    fn distinguishes_tool_evidence_and_decision_strengths() {
        let market = ModelTest {
            id: STOCK_MODELS[0].0,
            tool_ms: Some(200),
            analysis_ms: Some(500),
            numbers: 3,
            evidence: 2,
            decision: 1,
            ..Default::default()
        };
        let evidence = ModelTest {
            id: STOCK_MODELS[1].0,
            tool_ms: Some(350),
            analysis_ms: Some(1000),
            numbers: 2,
            evidence: 3,
            decision: 1,
            ..Default::default()
        };
        let final_model = ModelTest {
            id: STOCK_MODELS[2].0,
            analysis_ms: Some(800),
            numbers: 3,
            evidence: 3,
            decision: 3,
            ..Default::default()
        };
        let plan = match_roles(&[market, evidence, final_model]);
        assert_eq!(plan["market"], STOCK_MODELS[0].0);
        assert_eq!(plan["policy"], STOCK_MODELS[1].0);
        assert_eq!(plan["portfolio_manager"], STOCK_MODELS[2].0);
    }

    #[test]
    fn uses_distinct_qualified_models_even_when_their_scores_differ() {
        let models = STOCK_MODELS.map(|(id, _)| ModelTest {
            id,
            analysis_ms: Some(1000),
            tool_ms: Some(500),
            numbers: 3,
            evidence: 3,
            decision: 3,
            ..Default::default()
        });
        let mut models = models;
        models[0].decision = 1;
        models[1].numbers = 2;
        models[2].tool_ms = None;
        let plan = match_roles(&models);
        let used: std::collections::BTreeSet<_> = plan.values().copied().collect();
        assert_eq!(plan.len(), ANALYSTS.len() + GRAPH_ROLES.len());
        assert_eq!(used.len(), STOCK_MODELS.len());
        assert_ne!(plan["portfolio_manager"], models[0].id);
        assert!(ANALYSTS.iter().all(|role| plan[role] != models[2].id));
    }
}
