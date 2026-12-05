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
use crate::decision_council::engine::{Runtime, Sink};
use crate::decision_council::lenient;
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
    pub raw_reply: String,
    pub model: String,
    pub prompt_snapshot: String,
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

fn completed_output(role: &str, round: &str, ctx: &PreparedContext, user: &str, raw: String, model: String) -> LensOutput {
    let outcome = lenient::parse_lenient(&raw);
    LensOutput {
        role: role.to_string(), round: round.to_string(), text: outcome.display_text(),
        raw_reply: raw, model,
        prompt_snapshot: format!("【系统提示】\n{}\n\n【本轮输入】\n{}",
            crate::decision_council::prompt::with_plain_language_rule(&ctx.system), user),
        parsed: outcome.as_value().cloned().unwrap_or(Value::Null),
        parse_state: outcome.state().to_string(),
        skills: ctx.skills.iter().map(|m| m.skill_id.clone()).collect(),
        routed_by_model: ctx.routed_by_model, error: None,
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
         输出一个 JSON 对象，字段为 title、summary、why_this、steps、action_flow、\
         warning_thresholds、unverified、dissent、keep_original（布尔值）、change_reason。\
         若确无实质改进，keep_original 设为 true，并明确写出保留原方案的理由。\
         summary 用一段连贯的话说清楚：\
         现在建议怎么做、为什么这样建议、最主要的风险是什么、下一步应该做什么。\
         dissent 写清两个视角的分歧与保留，不要堆术语。\n\
         steps 中每项写 action、owner、checkpoint。action_flow 使用\
         nodes（id、title、type、action、prerequisite、outcome、checkpoint、risk、\
         stop_condition、evidence）和 edges（from、to、condition）。\
         只有真实建议里出现的条件才画分支；没有足够信息时返回空数组，绝不编造。",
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
) -> Result<(String, String), String> {
    let (_value, model, raw) = crate::decision_council::engine::ask_for_lens(
        sink, config, session_id, "LENS", role, system, user, max_tokens,
    )
    .await?;
    if raw.trim().is_empty() {
        return Err("模型没有返回任何内容".to_string());
    }
    Ok((raw, model))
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
        let route_system = "你是一个方法选择助手，只输出 JSON 数组，不解释。";
        match ask_lens(
            sink, config, session_id, role,
            route_system, &rp, 300,
        )
        .await
        {
            Ok((t, model)) => {
                let parsed = lenient::parse_lenient(&t);
                persist_output(session_id, mode, &LensOutput {
                    role: role.to_string(), round: "方法路由".to_string(),
                    text: parsed.display_text(), raw_reply: t.clone(), model,
                    prompt_snapshot: format!("【系统提示】\n{}\n\n【本轮输入】\n{rp}", crate::decision_council::prompt::with_plain_language_rule(route_system)),
                    parsed: parsed.as_value().cloned().unwrap_or(Value::Null),
                    parse_state: parsed.state().to_string(), skills: Vec::new(),
                    routed_by_model: true, error: None,
                });
                model_pick = Some(t);
            }
            Err(error) => {
                persist_output(session_id, mode, &LensOutput {
                    role: role.to_string(), round: "方法路由".to_string(),
                    text: String::new(), raw_reply: String::new(), model: String::new(),
                    prompt_snapshot: format!("【系统提示】\n{}\n\n【本轮输入】\n{rp}", crate::decision_council::prompt::with_plain_language_rule(route_system)),
                    parsed: Value::Null, parse_state: "FAILED".to_string(),
                    skills: Vec::new(), routed_by_model: false, error: Some(error),
                });
                model_pick = None; // 路由失败不阻断分析
            }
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
    control: Option<&Runtime>,
) -> Result<LensOutput, String> {
    let ctx = prepare_role(sink, config, session_id, role, issue, mode).await;
    checkpoint(control, sink, session_id).await?;
    let user = if round == Round::Independent {
        extra_user.to_string()
    } else {
        stage_issue(issue, extra_user)
    };
    let state_label = round.label().to_string();

    let output = match ask_lens(sink, config, session_id, role, &ctx.system, &user, max_tokens).await {
        Ok((text, model)) => {
            completed_output(role, &state_label, &ctx, &user, text, model)
        }
        Err(e) => LensOutput {
            role: role.to_string(),
            round: state_label,
            text: String::new(),
            raw_reply: String::new(),
            model: String::new(),
            prompt_snapshot: format!("【系统提示】\n{}\n\n【本轮输入】\n{}", crate::decision_council::prompt::with_plain_language_rule(&ctx.system), user),
            parsed: Value::Null,
            parse_state: "FAILED".to_string(),
            skills: ctx.skills.iter().map(|m| m.skill_id.clone()).collect(),
            routed_by_model: ctx.routed_by_model,
            error: Some(e),
        },
    };
    persist_output(session_id, mode, &output);
    Ok(output)
}

fn persist_output(session_id: &str, mode: &str, output: &LensOutput) {
    if let Ok(conn) = crate::decision_council::store::open() {
        persist_output_in(&conn, session_id, mode, output);
    }
}

fn persist_output_in(conn: &rusqlite::Connection, session_id: &str, mode: &str, output: &LensOutput) {
    let run = LensRun {
        id: crate::decision_council::store::uid("lens"),
        session_id: session_id.to_string(),
        mode: mode.to_string(),
        round: output.round.clone(),
        role_id: output.role.clone(),
        skill_ids: output.skills.clone(),
        prompt_snapshot: output.prompt_snapshot.clone(),
        raw_reply: output.raw_reply.clone(),
        parse_state: output.parse_state.clone(),
        parsed: output.parsed.clone(),
        routed_by_model: output.routed_by_model,
        created_at: crate::decision_council::store::now(),
    };
    if super::store::save_lens_run(conn, &run).is_ok() {
        if let Some(error) = &output.error {
            let _ = conn.execute("UPDATE dc_lens_run SET error=?1 WHERE id=?2",
                rusqlite::params![error, run.id]);
        }
        // 审计记录保留原文；讨论流只显示这一轮给用户看的内容。
        // 方法路由是内部步骤，不作为专家发言显示。
        let stage = match output.round.as_str() {
            "独立初稿" => Some(("INDEPENDENT_PROPOSALS", "proposal")),
            "交叉质询" => Some(("TARGETED_CHALLENGE", "challenge")),
            "定向修订" => Some(("REVISE", "revision")),
            "综合决策" => Some(("SYNTHESIZE", "synthesis")),
            _ => None,
        };
        if let Some((phase, kind)) = stage {
            let discussion_run: Option<String> = conn.query_row(
                "SELECT id FROM dc_discussion_runs WHERE session_id=?1 AND status='RUNNING' ORDER BY started_at DESC LIMIT 1",
                [session_id], |row| row.get(0),
            ).ok();
            let reply_to_message_id: Option<String> = if output.round == "交叉质询" || output.round == "定向修订" {
                let peer = if output.role == ROLE_MAO { ROLE_HISTORY } else { ROLE_MAO };
                conn.query_row("SELECT id FROM dc_messages WHERE session_id=?1 AND role_id=?2 ORDER BY seq DESC LIMIT 1",
                    rusqlite::params![session_id, peer], |row| row.get(0)).ok()
            } else { None };
            let role_name = match output.role.as_str() {
                ROLE_MAO => "实践与战略决策顾问",
                ROLE_HISTORY => "历史抉择镜鉴",
                "chair" => "议长",
                _ => output.role.as_str(),
            };
            let content = if output.usable() {
                if output.raw_reply.trim().is_empty() { output.text.clone() } else { output.raw_reply.clone() }
            } else {
                format!("本轮未形成可用回复：{}", output.error.as_deref().unwrap_or("模型未返回内容"))
            };
            let _ = crate::decision_council::engine::add_message(
                conn, session_id, &output.role, role_name, phase,
                if output.usable() { kind } else { "error" }, &content, &output.model,
                json!({"lens_run_id": run.id, "lens_round": output.round,
                    "run_id": discussion_run, "reply_to_message_id": reply_to_message_id,
                    "parse_state": output.parse_state, "mode": mode,
                    "reply_to_role": if output.round == "交叉质询" || output.round == "定向修订" {
                        if output.role == ROLE_MAO { ROLE_HISTORY } else { ROLE_MAO }
                    } else { "" }}),
            );
        }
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
    control: Option<&Runtime>,
) -> Result<DualLensResult, String> {
    let mode = modes::normalize(mode);
    let mut rounds: Vec<LensOutput> = Vec::new();
    let mut failures: Vec<String> = Vec::new();

    // ── 第一轮：完全独立 ──
    // 两个角色的调用互不传入对方内容，这就是「独立」的物理保证。
    checkpoint(control, sink, session_id).await?;
    let mao_r1 = run_one(sink, config, session_id, ROLE_MAO, issue, mode, Round::Independent,
        &independent_prompt(issue, expert), 2200, control).await?;
    checkpoint(control, sink, session_id).await?;
    let hist_r1 = run_one(sink, config, session_id, ROLE_HISTORY, issue, mode, Round::Independent,
        &independent_prompt(issue, expert), 2200, control).await?;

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
        checkpoint(control, sink, session_id).await?;
        let p = challenge_prompt(ROLE_HISTORY, &hist_side.text);
        let o = run_one(sink, config, session_id, ROLE_MAO, issue, mode, Round::CrossChallenge, &p, 1500, control).await?;
        if let Some(e) = &o.error {
            failures.push(format!("毛选质询失败：{e}"));
        }
        Some(o)
    } else {
        failures.push("历史角色第一轮无可用成果，跳过毛选质询".to_string());
        None
    };
    let hist_challenge = if mao_side.usable() {
        checkpoint(control, sink, session_id).await?;
        let p = challenge_prompt(ROLE_MAO, &mao_side.text);
        let o = run_one(sink, config, session_id, ROLE_HISTORY, issue, mode, Round::CrossChallenge, &p, 1500, control).await?;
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
            checkpoint(control, sink, session_id).await?;
            let p = revision_prompt(&mao_side.text, &c.text);
            Some(run_one(sink, config, session_id, ROLE_MAO, issue, mode, Round::Revision, &p, 2000, control).await?)
        }
        _ => None,
    };
    let hist_r3 = match &mao_challenge {
        Some(c) if c.usable() => {
            checkpoint(control, sink, session_id).await?;
            let p = revision_prompt(&hist_side.text, &c.text);
            Some(run_one(sink, config, session_id, ROLE_HISTORY, issue, mode, Round::Revision, &p, 2000, control).await?)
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
    checkpoint(control, sink, session_id).await?;
    let synthesis_system = "你是本次讨论的议长，负责把两个视角合成一份可执行的建议。\
          你必须使用自然、连贯、通俗易懂的中文，先说建议怎么做，再解释为什么。";
    let synthesis_reply = ask_lens(
        sink, config, session_id, "chair",
        synthesis_system,
        &syn_prompt, 2500,
    ).await;
    let (synthesis, synthesis_raw, synthesis_model, synthesis_state, synthesis_parsed, synthesis_error) = match synthesis_reply {
        Ok((t, model)) => {
            let outcome = lenient::parse_lenient(&t);
            let display = outcome.as_value().and_then(|v| v["summary"].as_str())
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| outcome.display_text());
            (display, t, model, outcome.state().to_string(),
                outcome.as_value().cloned().unwrap_or(Value::Null), None)
        }
        Err(e) => {
            failures.push(format!("综合决策失败：{e}"));
            // 兜底：把两个视角的结论原样拼起来，绝不返回空白
            (format!(
                "（综合环节未完成，以下是两个视角的原始结论）\n\n毛选方法论视角：\n{}\n\n历史抉择视角：\n{}",
                mao_final_text, hist_final_text
            ), String::new(), String::new(), "FAILED".to_string(), Value::Null, Some(e))
        }
    };
    let synthesis_output = LensOutput {
        role: "chair".to_string(),
        round: Round::Synthesis.label().to_string(),
        text: synthesis.clone(),
        raw_reply: synthesis_raw,
        model: synthesis_model,
        prompt_snapshot: format!("【系统提示】\n{}\n\n【本轮输入】\n{syn_prompt}", crate::decision_council::prompt::with_plain_language_rule(synthesis_system)),
        parsed: synthesis_parsed,
        parse_state: synthesis_state,
        skills: Vec::new(),
        routed_by_model: false,
        error: synthesis_error,
    };
    persist_output(session_id, mode, &synthesis_output);
    rounds.push(synthesis_output);
    checkpoint(control, sink, session_id).await?;

    let partial = !failures.is_empty();

    // 落库（Connection 非 Send，放进 blocking 段）
    let session_owned = session_id.to_string();
    let mode_owned = mode.to_string();
    let synthesis_db = synthesis.clone();
    let failures_db: Vec<Value> = failures.iter().map(|f| Value::String(f.clone())).collect();
    let partial_db = partial;
    let _ = tokio::task::spawn_blocking(move || {
        if let Ok(conn) = crate::decision_council::store::open() {
            let _ = super::store::migrate_v4(&conn);
            let _ = super::store::save_final_plan(
                &conn, &session_owned, &mode_owned,
                &json!({"synthesis": synthesis_db, "failures": failures_db}),
                partial_db,
            );
        }
    })
    .await;

    Ok(DualLensResult {
        mode: mode.to_string(),
        rounds,
        synthesis,
        partial,
        failures,
    })
}

async fn checkpoint(control: Option<&Runtime>, sink: &Sink, session_id: &str) -> Result<(), String> {
    if let Some(rt) = control {
        crate::decision_council::engine::gate(rt, sink, session_id, "LENS").await?;
    }
    Ok(())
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
            raw_reply: "有内容".into(), model: String::new(), prompt_snapshot: String::new(),
            parsed: Value::Null, parse_state: "PROSE_KEPT".into(),
            skills: vec![], routed_by_model: false, error: None,
        };
        assert!(ok.usable(), "散文也必须算可用成果");
        let failed = LensOutput { parse_state: "FAILED".into(), error: Some("超时".into()), ..ok.clone() };
        assert!(!failed.usable());
    }

    #[test]
    fn lens_round_is_visible_in_chat_but_method_route_is_audit_only() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::decision_council::store::migrate(&conn).unwrap();
        let mut output = LensOutput {
            role: ROLE_MAO.into(), round: "独立初稿".into(), text: "建议先试点".into(),
            raw_reply: "建议先试点".into(), model: "mock-local".into(), prompt_snapshot: "提示词".into(),
            parsed: Value::Null, parse_state: "PROSE_KEPT".into(),
            skills: vec![], routed_by_model: false, error: None,
        };
        persist_output_in(&conn, "session-test", modes::DUAL_LENS_ONLY, &output);
        output.round = "方法路由".into();
        persist_output_in(&conn, "session-test", modes::DUAL_LENS_ONLY, &output);
        let chat_count: i64 = conn.query_row("SELECT COUNT(*) FROM dc_messages", [], |r| r.get(0)).unwrap();
        let (role, model): (String, String) = conn.query_row(
            "SELECT role_id, model FROM dc_messages LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?)),
        ).unwrap();
        let audit_count: i64 = conn.query_row("SELECT COUNT(*) FROM dc_lens_run", [], |r| r.get(0)).unwrap();
        assert_eq!(chat_count, 1);
        assert_eq!((role.as_str(), model.as_str()), (ROLE_MAO, "mock-local"));
        assert_eq!(audit_count, 2);
    }

    #[test]
    fn local_mao_reply_flows_from_loaded_skill_to_chat_and_challenge() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::decision_council::store::migrate(&conn).unwrap();
        let issue = "第三家门店是否先试点";
        let ctx = skill_adapter::prepare(ROLE_MAO, issue, "", None);
        assert!(!ctx.skills.is_empty());
        assert!(ctx.system.contains("【本次实际加载的分析方法"));
        let raw = "先核实现金流，再做四周试点。".to_string();
        let output = completed_output(ROLE_MAO, "独立初稿", &ctx, issue, raw.clone(), "local-fake".into());
        assert!(output.usable());
        assert_eq!(output.raw_reply, raw);
        assert_eq!(output.parse_state, "PROSE_KEPT");
        persist_output_in(&conn, "session-local", modes::DUAL_LENS_ONLY, &output);
        let (role, chat): (String, String) = conn.query_row(
            "SELECT role_id, content FROM dc_messages", [], |r| Ok((r.get(0)?, r.get(1)?)),
        ).unwrap();
        assert_eq!(role, ROLE_MAO);
        assert_eq!(chat, raw);
        assert!(challenge_prompt(ROLE_MAO, &output.text).contains(&raw));

        let malformed = completed_output(ROLE_MAO, "定向修订", &ctx, issue,
            "{\"recommendation\": \"先试点\",}".into(), "local-fake".into());
        assert!(malformed.usable());
        assert!(!malformed.raw_reply.is_empty());
    }

    #[tokio::test]
    async fn cancelled_checkpoint_stops_before_next_lens_call() {
        let runtime = Runtime::default();
        runtime.cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(checkpoint(Some(&runtime), &Sink::Noop, "test").await.unwrap_err(), "CANCELLED");
    }
}
