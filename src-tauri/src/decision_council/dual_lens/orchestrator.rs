//! 双镜鉴四轮审议编排（口令 §9）。
//!
//! ```text
//! 第一轮 独立初稿  → 两个角色互不知道对方结论
//! 第二轮 交叉质询  → 互相挑刺，必须针对具体论点
//! 第三轮 定向修订  → 依据有效意见改，不强制一致
//! 第四轮 综合决策  → 现实证据优先，形成可执行推荐
//! ```
//!
//! # 不阻断原则
//!
//! 任一角色在任一轮失败，**不**中断整场：另一方的成果照常保留，
//! 最终方案标注 `partial`。只有两边全废才报错，且报的是真实原因。

use serde_json::{json, Value};

use super::modes::{self, LensRun, Round};
use crate::decision_council::engine::Sink;
use crate::decision_council::lenient::{self, Outcome};
use crate::decision_council::skill_adapter::registry::{ROLE_HISTORY, ROLE_MAO};
use crate::decision_council::skill_adapter::{self, PreparedContext};
use crate::deepseek_client::AIConfig;

/// 一个角色在一轮里的产出。
#[derive(Debug, Clone)]
pub struct LensOutput {
    pub role: String,
    pub round: String,
    /// 给人看的文本（结构化时是紧凑 JSON，散文时是原文）。
    pub text: String,
    pub parsed: Value,
    /// STRUCTURED / REPAIRED / PROSE_KEPT / EMPTY / FAILED
    pub parse_state: String,
    pub skills: Vec<String>,
    pub routed_by_model: bool,
    pub error: Option<String>,
}

impl LensOutput {
    /// 是否拿到了可用成果。散文也算 —— 这是 §10 的核心。
    pub fn usable(&self) -> bool {
        self.error.is_none() && self.parse_state != "EMPTY" && !self.text.trim().is_empty()
    }
}

/// 整场双镜鉴的结果。
#[derive(Debug, Clone)]
pub struct DualLensResult {
    pub mode: String,
    pub rounds: Vec<LensOutput>,
    /// 最终综合结论文本。
    pub synthesis: String,
    /// 是否部分完成（有辅助角色失败，但主成果在）。
    pub partial: bool,
    /// 真实失败清单，不粉饰。
    pub failures: Vec<String>,
}

// ── 提示词 ───────────────────────────────────────────────────────────

fn stage_issue(issue: &str, extra: &str) -> String {
    if extra.is_empty() {
        issue.to_string()
    } else {
        format!("{issue}\n\n{extra}")
    }
}

/// 第一轮：独立初稿。
fn independent_prompt(issue: &str, expert: Option<&Value>) -> String {
    match expert {
        Some(p) => format!(
            "下面是本次的现实议题，以及专家委员会已经给出的一版方案。\n\n\
             【议题】\n{issue}\n\n\
             【专家委员会现有方案】\n{payload}\n\n\
             请你独立分析：这版方案漏掉了什么、哪一条在当前资源下其实执行不了、\
             还有没有更好的路径。用连贯的一段话写出来，先说你的判断，再说理由。",
            issue = issue,
            payload = p.to_string(),
        ),
        None => format!(
            "下面是本次的现实议题。请独立分析并给出你的判断。\n\n\
             【议题】\n{issue}\n\n\
             要求：先说清楚当前最关键的问题是什么，再列出可行的路径，\
             然后说明你建议哪一条、为什么，最后给出下一步具体做什么、\
             什么情况下要改变策略。用连贯的一段话写，不要罗列小标题。",
            issue = issue,
        ),
    }
}

/// 第二轮：交叉质询。**两个方向的挑刺重点不同**，按 §9 原文写死。
pub fn challenge_prompt(peer_role: &str, peer_text: &str) -> String {
    let focus = if peer_role == ROLE_MAO {
        // 历史角色去挑毛选方案
        "重点检查：这份建议是否忽略了长期代价；利益相关方的立场会不会随时间变化；\
         信任和承诺能否维持；时机是不是真的成熟。\
         如果发现它依赖的历史类比牵强，也一并指出。"
    } else {
        // 毛选角色去挑历史方案
        "重点检查：这些历史类比是否牵强；是不是过度依赖故事而没有落到现实行动；\
         有没有给出可执行的下一步；当前主要矛盾有没有被真正抓住。"
    };
    format!(
        "下面是另一位专家独立给出的分析。请你针对其中的**具体论点**提出质疑。\n\n\
         【对方的分析】\n{peer}\n\n\
         {focus}\n\n\
         要求：只质疑你真的认为有问题的地方，不要为了凑数硬找问题；\
         每条质疑都要说清楚「哪里不对、会导致什么后果」。\
         如果认为某部分确实成立，也直接说明，不要为反对而反对。\
         用连贯的话写，不要逐条罗列小标题。",
        peer = peer_text,
        focus = focus,
    )
}

/// 第三轮：定向修订。
fn revision_prompt(my_text: &str, challenges: &str) -> String {
    format!(
        "这是你上一轮的分析，以及对方提出的质疑。\n\n\
         【你原来的分析】\n{mine}\n\n\
         【对方提出的质疑】\n{chal}\n\n\
         请你逐条回应：哪些质疑成立、你打算怎么改；哪些不成立、为什么。\
         不强制你接受所有意见 —— 觉得不对就坚持，但要给出理由。\n\n\
         最后给出修订后的完整结论：现在建议怎么做、为什么、最主要的风险是什么、\
         下一步先做什么。用连贯的一段话写。",
        mine = my_text,
        chal = challenges,
    )
}

/// 第四轮：综合。
pub fn synthesis_prompt(issue: &str, mao: &str, hist: &str, expert: Option<&Value>) -> String {
    let expert_seg = match expert {
        Some(p) => format!("\n\n【原专家委员会方案】\n{}", p.to_string()),
        None => String::new(),
    };
    format!(
        "现在需要把两个视角的结论合成一份可执行的建议。\n\n\
         【议题】\n{issue}\n\n\
         【毛选方法论视角】\n{mao}\n\n\
         【历史抉择视角】\n{hist}{expert}\n\n\
         综合规则：\n\
         1. 两个视角一致的地方，直接写成建议；\n\
         2. 不一致的地方，**以现实证据和可执行约束为准**，并把分歧如实写出来；\n\
         3. 历史类比和方法论都不能凌驾于已经核实的现实事实；\n\
         4. 没有新增有效信息时，可以维持原专家方案，但要写明「维持」的理由。\n\n\
         输出要求（这一段会直接放在报告第一屏）：\n\
         先用一段连贯的话说清楚：现在建议怎么做、为什么这样建议、最主要的风险是什么、\
         下一步应该做什么。不要罗列小标题，不要堆术语。\n\n\
         然后用「分歧与保留」四个字起头，单独写一段说明两个视角的分歧在哪里、\
         哪些历史或方法意见没有被采纳、为什么。",
        issue = issue,
        mao = mao,
        hist = hist,
        expert = expert_seg,
    )
}

// ── 单次调用 ─────────────────────────────────────────────────────────

/// 调一个镜鉴角色。返回原始文本，**不做任何结构化判定**。
async fn ask_lens(
    sink: &Sink,
    config: &AIConfig,
    session_id: &str,
    role: &str,
    system: &str,
    user: &str,
    max_tokens: u32,
) -> Result<String, String> {
    let (value, raw) = crate::decision_council::engine::ask_for_lens(
        sink, config, session_id, "LENS", role, system, user, max_tokens,
    )
    .await?;
    // 优先用引擎给的规范化文本；拿不到就用原始回复。
    let text = match &value {
        Value::String(s) if !s.trim().is_empty() => s.clone(),
        Value::Object(m) => m
            .get("text")
            .or_else(|| m.get("content"))
            .and_then(|v| v.as_str())
            .unwrap_or(&raw)
            .to_string(),
        _ => raw.clone(),
    };
    if text.trim().is_empty() {
        return Err("模型没有返回任何内容".to_string());
    }
    Ok(text)
}

/// 准备某个角色：先让模型路由选方法，再组装系统提示词。
///
/// 路由失败不影响分析 —— 自动回退到本地关键词打分。
async fn prepare_role(
    sink: &Sink,
    config: &AIConfig,
    session_id: &str,
    role: &str,
    issue: &str,
    mode: &str,
) -> PreparedContext {
    let mut model_pick: Option<String> = None;
    if role == ROLE_MAO {
        let cands = skill_adapter::mao_candidates(issue, 6);
        let rp = skill_adapter::mao_route_prompt(issue, &cands);
        // 路由用的系统提示词保持极短：它只是个分类任务，不需要角色人设。
        match ask_lens(
            sink, config, session_id, role,
            "你是一个方法选择助手，只输出 JSON 数组，不解释。", &rp, 300,
        )
        .await
        {
            Ok(t) => model_pick = Some(t),
            Err(_) => model_pick = None, // 静默降级，不阻断
        }
    }
    skill_adapter::prepare(role, issue, &modes::lens_constraint(mode, role), model_pick.as_deref())
}

/// 跑一个角色的一轮，产出 `LensOutput`。**失败也不 panic**。
async fn run_one(
    sink: &Sink,
    config: &AIConfig,
    session_id: &str,
    role: &str,
    issue: &str,
    mode: &str,
    round: Round,
    extra_user: &str,
    max_tokens: u32,
) -> LensOutput {
    let ctx = prepare_role(sink, config, session_id, role, issue, mode).await;
    let user = stage_issue(issue, extra_user);
    let state_label = round.label().to_string();

    match ask_lens(sink, config, session_id, role, &ctx.system, &user, max_tokens).await {
        Ok(text) => {
            let outcome = lenient::parse_lenient(&text);
            LensOutput {
                role: role.to_string(),
                round: state_label,
                text: outcome.display_text(),
                parsed: outcome.as_value().cloned().unwrap_or(Value::Null),
                parse_state: outcome.state().to_string(),
                skills: ctx.skills.iter().map(|m| m.skill_id.clone()).collect(),
                routed_by_model: ctx.routed_by_model,
                error: None,
            }
        }
        Err(e) => LensOutput {
            role: role.to_string(),
            round: state_label,
            text: String::new(),
            parsed: Value::Null,
            parse_state: "FAILED".to_string(),
            skills: ctx.skills.iter().map(|m| m.skill_id.clone()).collect(),
            routed_by_model: ctx.routed_by_model,
            error: Some(e),
        },
    }
}

// ── 主流程 ───────────────────────────────────────────────────────────

/// 跑完整四轮。
///
/// `expert` 为 `Some` 时表示模式 B（已有专家草案），`None` 表示模式 C。
pub async fn run_dual_lens(
    sink: &Sink,
    config: &AIConfig,
    session_id: &str,
    issue: &str,
    mode: &str,
    expert: Option<&Value>,
) -> DualLensResult {
    let mode = modes::normalize(mode);
    let mut rounds: Vec<LensOutput> = Vec::new();
    let mut failures: Vec<String> = Vec::new();

    // ── 第一轮：完全独立 ──
    // 两个角色的调用互不传入对方内容，这就是「独立」的物理保证。
    let mao_r1 = run_one(sink, config, session_id, ROLE_MAO, issue, mode, Round::Independent,
        &independent_prompt(issue, expert), 2200).await;
    let hist_r1 = run_one(sink, config, session_id, ROLE_HISTORY, issue, mode, Round::Independent,
        &independent_prompt(issue, expert), 2200).await;

    let mao_side = mao_r1.clone();
    let hist_side = hist_r1.clone();
    for o in [&mao_r1, &hist_r1] {
        if let Some(e) = &o.error {
            failures.push(format!("{}（{}）第一轮失败：{}", o.role, o.round, e));
        }
    }
    rounds.push(mao_r1);
    rounds.push(hist_r1);

    // ── 第二轮：交叉质询 ──
    // 只有对方第一轮有可用成果时才质询；否则跳过，不制造空转。
    let mao_challenge = if hist_side.usable() {
        let p = challenge_prompt(ROLE_HISTORY, &hist_side.text);
        let o = run_one(sink, config, session_id, ROLE_MAO, issue, mode, Round::CrossChallenge, &p, 1500).await;
        if let Some(e) = &o.error {
            failures.push(format!("毛选质询失败：{e}"));
        }
        Some(o)
    } else {
        failures.push("历史角色第一轮无可用成果，跳过毛选质询".to_string());
        None
    };
    let hist_challenge = if mao_side.usable() {
        let p = challenge_prompt(ROLE_MAO, &mao_side.text);
        let o = run_one(sink, config, session_id, ROLE_HISTORY, issue, mode, Round::CrossChallenge, &p, 1500).await;
        if let Some(e) = &o.error {
            failures.push(format!("历史质询失败：{e}"));
        }
        Some(o)
    } else {
        failures.push("毛选角色第一轮无可用成果，跳过历史质询".to_string());
        None
    };

    // ── 第三轮：定向修订 ──
    // 把针对自己的质疑回传，让角色自己决定接受还是坚持。
    let mao_r3 = match &hist_challenge {
        Some(c) if c.usable() => {
            let p = revision_prompt(&mao_side.text, &c.text);
            Some(run_one(sink, config, session_id, ROLE_MAO, issue, mode, Round::Revision, &p, 2000).await)
        }
        _ => None,
    };
    let hist_r3 = match &mao_challenge {
        Some(c) if c.usable() => {
            let p = revision_prompt(&hist_side.text, &c.text);
            Some(run_one(sink, config, session_id, ROLE_HISTORY, issue, mode, Round::Revision, &p, 2000).await)
        }
        _ => None,
    };

    // 修订轮失败不覆盖初稿 —— 保住已有成果
    let mao_final_text = match &mao_r3 {
        Some(o) if o.usable() => { rounds.push(o.clone()); o.text.clone() }
        Some(o) => { failures.push(format!("毛选修订失败：{}", o.error.clone().unwrap_or_default())); mao_side.text.clone() }
        None => mao_side.text.clone(),
    };
    let hist_final_text = match &hist_r3 {
        Some(o) if o.usable() => { rounds.push(o.clone()); o.text.clone() }
        Some(o) => { failures.push(format!("历史修订失败：{}", o.error.clone().unwrap_or_default())); hist_side.text.clone() }
        None => hist_side.text.clone(),
    };
    if let Some(o) = &mao_challenge { rounds.push(o.clone()); }
    if let Some(o) = &hist_challenge { rounds.push(o.clone()); }

    // ── 第四轮：综合决策 ──
    let syn_prompt = synthesis_prompt(issue, &mao_final_text, &hist_final_text, expert);
    let synthesis = match ask_lens(
        sink, config, session_id, "chair",
        "你是本次讨论的议长，负责把两个视角合成一份可执行的建议。\
         你必须使用自然、连贯、通俗易懂的中文，先说建议怎么做，再解释为什么。",
        &syn_prompt, 2500,
    )
    .await
    {
        Ok(t) => {
            // 综合结论即使不是 JSON 也必须保留
            match lenient::parse_lenient(&t) {
                Outcome::Prose(p) => p,
                other => other.display_text(),
            }
        }
        Err(e) => {
            failures.push(format!("综合决策失败：{e}"));
            // 兜底：把两个视角的结论原样拼起来，绝不返回空白
            format!(
                "（综合环节未完成，以下是两个视角的原始结论）\n\n毛选方法论视角：\n{}\n\n历史抉择视角：\n{}",
                mao_final_text, hist_final_text
            )
        }
    };

    let partial = !failures.is_empty();

    // 落库（Connection 非 Send，放进 blocking 段）
    let session_owned = session_id.to_string();
    let mode_owned = mode.to_string();
    let runs: Vec<LensRun> = rounds
        .iter()
        .map(|o| LensRun {
            id: crate::decision_council::store::uid("lens"),
            session_id: session_owned.clone(),
            mode: mode_owned.clone(),
            round: o.round.clone(),
            role_id: o.role.clone(),
            skill_ids: o.skills.clone(),
            prompt_snapshot: String::new(),
            raw_reply: o.text.clone(),
            parse_state: o.parse_state.clone(),
            parsed: o.parsed.clone(),
            routed_by_model: o.routed_by_model,
            created_at: crate::decision_council::store::now(),
        })
        .collect();
    let synthesis_db = synthesis.clone();
    let failures_db: Vec<Value> = failures.iter().map(|f| Value::String(f.clone())).collect();
    let partial_db = partial;
    let _ = tokio::task::spawn_blocking(move || {
        if let Ok(conn) = crate::decision_council::store::open() {
            let _ = super::store::migrate_v4(&conn);
            for r in &runs {
                let _ = super::store::save_lens_run(&conn, r);
            }
            let _ = super::store::save_final_plan(
                &conn, &session_owned, &mode_owned,
                &json!({"synthesis": synthesis_db, "failures": failures_db}),
                partial_db,
            );
        }
    })
    .await;

    DualLensResult {
        mode: mode.to_string(),
        rounds,
        synthesis,
        partial,
        failures,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_prompt_never_leaks_peer() {
        let p = independent_prompt("要不要辞职创业", None);
        assert!(!p.contains("另一位"), "第一轮不得出现对方相关内容");
        assert!(p.contains("要不要辞职创业"));
    }

    #[test]
    fn independent_prompt_includes_expert_draft_for_mode_b() {
        let p = independent_prompt("议题", Some(&json!({"plan": "原方案"})));
        assert!(p.contains("专家委员会现有方案"));
        assert!(p.contains("原方案"));
    }

    #[test]
    fn challenge_focus_differs_by_peer_role() {
        let to_mao = challenge_prompt(ROLE_MAO, "毛选的分析");
        let to_hist = challenge_prompt(ROLE_HISTORY, "历史的分析");
        assert!(to_mao.contains("长期代价"), "挑毛选要看长期代价");
        assert!(to_mao.contains("信任"), "挑毛选要看信任与时机");
        assert!(to_hist.contains("牵强"), "挑历史要看类比是否牵强");
        assert!(to_hist.contains("现实行动"), "挑历史要看有没有现实行动路径");
    }

    #[test]
    fn challenge_demands_no_manufactured_dispute() {
        let p = challenge_prompt(ROLE_MAO, "x");
        assert!(p.contains("不要为了凑数硬找问题"));
        assert!(p.contains("不要为反对而反对"));
    }

    #[test]
    fn revision_allows_disagreement() {
        let p = revision_prompt("我的分析", "对方的质疑");
        assert!(p.contains("不强制你接受"), "修订不得强制一致");
        assert!(p.contains("觉得不对就坚持"));
    }

    #[test]
    fn synthesis_puts_reality_above_history() {
        let p = synthesis_prompt("议题", "毛选结论", "历史结论", None);
        assert!(p.contains("以现实证据和可执行约束为准"));
        assert!(p.contains("不能凌驾于已经核实的现实事实"));
        assert!(p.contains("维持"), "允许维持原方案");
    }

    #[test]
    fn synthesis_demands_the_four_first_screen_items() {
        let p = synthesis_prompt("议题", "a", "b", None);
        for k in ["现在建议怎么做", "为什么这样建议", "最主要的风险是什么", "下一步应该做什么"] {
            assert!(p.contains(k), "第一屏缺：{k}");
        }
    }

    #[test]
    fn lens_output_usability_rules() {
        let ok = LensOutput {
            role: "x".into(), round: "y".into(), text: "有内容".into(),
            parsed: Value::Null, parse_state: "PROSE_KEPT".into(),
            skills: vec![], routed_by_model: false, error: None,
        };
        assert!(ok.usable(), "散文也必须算可用成果");
        let failed = LensOutput { parse_state: "FAILED".into(), error: Some("超时".into()), ..ok.clone() };
        assert!(!failed.usable());
    }
}
