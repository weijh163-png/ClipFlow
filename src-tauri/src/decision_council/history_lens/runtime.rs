//! 历史镜鉴的运行时接线：把「模型找线索 → 真实网页核原文」接到
//! 委员会既有引擎上。
//!
//! 复用原则（口径 §5「异步请求、阶段检查点、取消/暂停/恢复、
//! API 路由与错误冷却复用现有引擎，避免全新一套 HTTP API 或业务流程」）：
//! - 模型调用走委员会既有的 `ask`（同样的免费端点池、同样的 429 冷却、
//!   同样的看门狗）；
//! - 角色用既有角色表 + `model_override` 机制，用户可以给
//!   「历史决策研究员」单独指定模型；
//! - 历史技能是**补充分析**，不插入既有阶段机的主干 —— 独立阶段常量，
//!   插在 `TARGETED_CHALLENGE` 之后、`REVISE` 之前；
//! - **历史角色没有证据权限**：它产出的东西一律进 `dc_hist_*` 表，
//!   绝不写 `dc_evidence` 的 `verification_state`。

use serde_json::{json, Value};

use super::candidate::{self, HistorianModel};
use super::prompt;
use super::schema;
use super::sources::{self, Fetched, SearchProvider};
use super::store;
use super::verify::{self, FetchFuture};
use super::{intent, library, MODE_AUTO};

/// 历史技能阶段常量。
pub const STAGE_HISTORY: &str = "HISTORY_LENS";

/// 逻辑角色 id（可被用户指定模型覆盖）。
pub const ROLE_HISTORIAN: &str = "history_researcher";

/// 用委员会引擎发问的模型适配器。
///
/// 直接复用 `engine::ask` —— 因此端点池、429 冷却、看门狗、端点失败留痕
/// 全部自动继承，不需要另写一套。
pub struct EngineModel {
    pub session_id: String,
}

impl HistorianModel for EngineModel {
    fn call(&self, system: &str, user: &str) -> Result<String, String> {
        // 这里用阻塞等待，因为 `HistorianModel` 是同步 trait。
        // 引擎本身是异步的，所以这里在当前线程 runtime 上驱动。
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("构建历史镜鉴运行时失败：{e}"))?;
        rt.block_on(async {
            let sink = crate::decision_council::engine::Sink::Noop;
            let config = crate::decision_council::engine::load_free_config_for_lens()?;
            let (value, _model, _raw) = crate::decision_council::engine::ask_for_lens(
                &sink,
                &config,
                &self.session_id,
                STAGE_HISTORY,
                ROLE_HISTORIAN,
                system,
                user,
                2400,
            )
            .await?;
            Ok(value_to_text(&value))
        })
    }
}

/// 真实抓取适配器。
pub struct RealFetch;

impl RealFetch {
    /// 抓取回调。参数取 **owned** `String`，
    /// 否则返回的 boxed future 会借用调用方栈上的 `&str`，
    /// 无法满足 `FetchFuture` 要求的 `'static` 生命周期。
    pub fn call(&self, kind: &str, url: &str) -> FetchFuture {
        let kind = kind.to_string();
        let url = url.to_string();
        Box::pin(async move {
            match kind.as_str() {
                "wikisource" => sources::WikisourceProvider.fetch(&url).await,
                _ => sources::CtextProvider.fetch(&url).await,
            }
        })
    }
}

/// 对某个议题执行一次历史镜鉴分析。
///
/// 返回结构（供前端渲染历史案例子区域）：
/// ```json
/// {
///   "enabled": true,
///   "reason": "...",
///   "kernel": { ... },
///   "cases": [ { ...30 字段... } ],
///   "degraded": false,
///   "degraded_reason": "",
///   "verifications": [ ... ]
/// }
/// ```
/// 对某个议题执行一次历史镜鉴分析。
///
/// 返回结构（供前端渲染历史案例子区域）：
/// ```json
/// { "enabled": true, "reason": "...", "kernel": {}, "cases": [], "verifications": [] }
/// ```
///
/// 注意：`rusqlite::Connection` **不是 `Send`**，不能跨 `await` 持有。
/// 因此本函数分三段：同步判定落库、模型生成（阻塞线程内自建 runtime）、
/// 异步网络抓取，各自不跨 `await` 持有连接。
pub async fn run(session_id: &str, issue: &str) -> Result<Value, String> {
    // 1) 判定是否启用（用户手动优先于自动判定）—— 纯同步，放阻塞线程。
    let (mode, verdict) = {
        let sid = session_id.to_string();
        let iss = issue.to_string();
        tokio::task::spawn_blocking(move || {
            let conn = store::open()?;
            let state = intent::session_state(&conn, &sid)?;
            let mode = state["mode"].as_str().unwrap_or(MODE_AUTO).to_string();
            let rule = intent::rule_verdict(&iss);
            let verdict = intent::resolve(&mode, rule, None);
            intent::record_verdict(&conn, &sid, &verdict, &digest(&iss))?;
            Ok::<_, String>((mode, verdict))
        })
        .await
        .map_err(|e| format!("历史镜鉴判定任务失败：{e}"))??
    };

    if !verdict.enabled {
        return Ok(json!({
            "enabled": false,
            "mode": mode,
            "reason": verdict.reason,
            "category": verdict.category,
            "origin": verdict.origin,
            "cases": [],
            "verifications": [],
            "degraded": false,
        }));
    }

    // 2) 模型侧：提炼决策内核 → 提出历史候选（同步 trait，阻塞线程内跑）。
    let kernel = {
        let sid = session_id.to_string();
        let iss = issue.to_string();
        tokio::task::spawn_blocking(move || {
            let m = EngineModel { session_id: sid };
            // 历史研究员同样受全局「自然语言表达最高规则」约束。
            let system = prompt::historian_system_prompt();
            let text = m.call(&system, &prompt::kernel_prompt(&iss))?;
            candidate::parse_kernel(&text)
        })
        .await
        .map_err(|e| format!("历史内核生成任务失败：{e}"))??
    };

    let kernel_render = serde_json::to_string(&kernel).unwrap_or_default();

    // 2.5) 打包案例库：按议题选案 → 落库（带正典范围）→ 生成简报注入提示词。
    //      V6.8 §3.5：只有来源指向两书的案例才能作为两书史料候选，
    //      其余作为扩展候选，且任何一条都不得冒充已核验原文。
    let library_pick = library::select(issue, 4);
    let library_brief = library::brief(&library_pick, 6_000);
    let library_seeded = {
        let sid = session_id.to_string();
        let picked = library_pick.clone();
        tokio::task::spawn_blocking(move || -> Result<usize, String> {
            let conn = store::open()?;
            library::seed(&conn, &sid, &picked)
        })
        .await
        .unwrap_or(Ok(0))
        .unwrap_or(0)
    };

    let cand_raw = {
        let sid = session_id.to_string();
        let kr = kernel_render.clone();
        let iss = issue.to_string();
        let brief = library_brief.clone();
        tokio::task::spawn_blocking(move || {
            let m = EngineModel { session_id: sid };
            let system = prompt::historian_system_prompt();
            let text = m.call(
                &system,
                &prompt::candidate_prompt_with_library(&kr, &iss, 4, &brief),
            )?;
            prompt::parse_candidates(&text)
        })
        .await
        .map_err(|e| format!("历史候选生成任务失败：{e}"))??
    };

    // 3) 真实网页核验（异步抓取 + 阻塞线程落库）。
    let fetch = RealFetch;
    let outcome = verify_all(session_id, &cand_raw, &fetch).await?;

    let cases: Vec<Value> = outcome
        .cases
        .iter()
        .map(|c| {
            let mut v = c.clone();
            v["_kinds"] = c.get("_field_kinds").cloned().unwrap_or(json!({}));
            v
        })
        .collect();

    Ok(json!({
        "enabled": true,
        "mode": mode,
        "reason": verdict.reason,
        "category": verdict.category,
        "origin": verdict.origin,
        "kernel": kernel,
        "library": {
            "seeded": library_seeded,
            "total": library::bundled().len(),
            "canon_total": library::canon_cases().len(),
            "extended_total": library::extended_cases().len(),
            "picked": library_pick.iter().map(|c| json!({
                "id": c.id,
                "title": c.title,
                "source_note": c.source_note,
                "canon_scope": c.derived_scope(),
                "verification_state": super::VERIFY_PENDING,
            })).collect::<Vec<Value>>(),
        },
        "cases": cases,
        "verifications": outcome.verifications.iter().map(|v| json!({
            "state": v.state,
            "source_url": v.source_url,
            "quote_location": v.quote_location,
            "retrieval_time": v.retrieval_time,
            "edition_note": v.edition_note,
            "snippet_hash": v.snippet_hash,
            "detail": v.detail,
            "conflict_note": v.conflict_note,
        })).collect::<Vec<Value>>(),
        "degraded": outcome.degraded,
        "degraded_reason": outcome.degraded_reason,
    }))
}

/// 对候选 JSON 做真实抓取核验，并把结果落库。
async fn verify_all(
    session_id: &str,
    cand_raw: &Value,
    fetch: &RealFetch,
) -> Result<super::candidate::CandidateOutcome, String> {
    let raw_cases = cand_raw
        .get("candidates")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    if raw_cases.is_empty() {
        let reason = cand_raw
            .get("no_suitable_case_reason")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        return Ok(super::candidate::CandidateOutcome {
            kernel: json!({}),
            cases: Vec::new(),
            verifications: Vec::new(),
            degraded: false,
            degraded_reason: if reason.is_empty() {
                "模型未给出可用候选".into()
            } else {
                reason
            },
        });
    }

    // 为每张卡解析候选来源地址（需要抓目录页，属网络操作）。
    let mut targets: Vec<verify::QuoteTarget> = Vec::new();
    for raw in raw_cases.iter().take(4) {
        let card = schema::normalize(session_id, raw);
        let terms = schema::search_terms(&card);
        targets.push(candidate::resolve_target(&card, &terms).await);
    }

    // 逐张核验（网络抓取），结果先攒在内存里。
    //
    // 核验逻辑统一在 `verify::verify_case`（唯一实现），这里只负责编排与落库。
    let mut results: Vec<(Value, String, verify::VerifyOutcome)> = Vec::new();
    for (index, raw) in raw_cases.iter().take(4).enumerate() {
        let mut card = schema::normalize(session_id, raw);
        if card.get("case_id").and_then(|v| v.as_str()).unwrap_or("").is_empty() {
            card["case_id"] = json!(store::uid("hc"));
        }
        let quote = card
            .get("exact_quote")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let target = &targets[index];

        let mut outcome = if target.candidates.is_empty() {
            let mut o = verify::degraded_outcome("未能定位到该候选在公开古籍来源中的篇目地址");
            o.state = super::VERIFY_PENDING.into();
            o
        } else {
            let f = &fetch;
            verify::verify_case(&quote, target, &|k: &str, u: &str| f.call(k, u)).await
        };

        // 「抓到页面但没命中」与「完全没联网」要区分开：
        // 前者是核验失败（NOT_FOUND），后者才是降级（DEGRADED）。
        if outcome.state == super::VERIFY_DEGRADED
            && !outcome.detail.contains("未完成原文核对")
            && !outcome.detail.contains("未能定位")
        {
            outcome = verify::degraded_outcome(&outcome.detail);
        }

        results.push((card, quote, outcome));
    }

    // 落库（阻塞线程）。
    let sid = session_id.to_string();
    let payload = results
        .into_iter()
        .map(|(mut card, quote, outcome)| {
            card["quote_verification_state"] = json!(outcome.state);
            card["source_url"] = json!(outcome.source_url);
            card["quote_location"] = json!(outcome.quote_location);
            card["retrieval_time"] = json!(outcome.retrieval_time);
            card["edition_note"] = json!(outcome.edition_note);
            if !outcome.exact_quote.is_empty() {
                card["exact_quote"] = json!(outcome.exact_quote);
            }
            card["_verification_detail"] = json!(outcome.detail);
            card["_conflict_note"] = json!(outcome.conflict_note);
            card["_snippet_hash"] = json!(outcome.snippet_hash);
            (card, quote, outcome)
        })
        .collect::<Vec<_>>();

    tokio::task::spawn_blocking(move || {
        let conn = store::open()?;
        let mut cases = Vec::new();
        let mut verifications = Vec::new();
        let mut degraded = false;
        let mut degraded_reason = String::new();
        for (card, quote, outcome) in payload {
            let case_id = card["case_id"].as_str().unwrap_or("").to_string();
            schema::save(&conn, &card)?;
            verify::apply_outcome(&conn, &case_id, &outcome)?;
            let entry = json!({
                "session_id": sid,
                "case_id": case_id,
                "work_title": card["work_title"].as_str().unwrap_or(""),
                "query_term": quote,
                "source_kind": "web",
                "source_url": outcome.source_url,
                "quote_location": outcome.quote_location,
                "matched": outcome.state == super::VERIFY_VERIFIED,
                // 真实匹配比率，绝不硬编码 1.0（口径 §4）。
                "match_ratio": outcome.match_ratio,
                "conflict_note": outcome.conflict_note,
                "state": outcome.state,
                "detail": outcome.detail,
            });
            store::log_verification(&conn, &entry)?;
            if outcome.state == super::VERIFY_DEGRADED && !degraded {
                degraded = true;
                degraded_reason = outcome.detail.clone();
            }
            verifications.push(outcome);
            cases.push(card);
        }
        Ok::<_, String>(super::candidate::CandidateOutcome {
            kernel: json!({}),
            cases,
            verifications,
            degraded,
            degraded_reason,
        })
    })
    .await
    .map_err(|e| format!("历史案例落库任务失败：{e}"))?
}


/// 核验某一张已有卡片（用户手动触发"再核验一次"）。
pub async fn reverify(session_id: &str, case_id: &str) -> Result<Value, String> {
    // 取卡片（同步）。
    let (card, terms) = {
        let sid = session_id.to_string();
        let cid = case_id.to_string();
        tokio::task::spawn_blocking(move || {
            let conn = store::open()?;
            let cases = schema::list_for_session(&conn, &sid)?;
            let card = cases
                .iter()
                .find(|c| c["case_id"].as_str() == Some(cid.as_str()))
                .cloned()
                .ok_or_else(|| "历史案例不存在".to_string())?;
            let terms = schema::search_terms(&card);
            Ok::<_, String>((card, terms))
        })
        .await
        .map_err(|e| format!("读取历史案例失败：{e}"))??
    };

    let quote = card["exact_quote"].as_str().unwrap_or("").to_string();
    let target = candidate::resolve_target(&card, &terms).await;
    let fetch = RealFetch;

    // 抓取（异步）—— 走统一核验实现，保证与首次运行口径一致。
    let outcome = if target.candidates.is_empty() {
        let mut o = verify::degraded_outcome("未能定位到该候选在公开古籍来源中的篇目地址");
        o.state = super::VERIFY_PENDING.into();
        o
    } else {
        let f = &fetch;
        verify::verify_case(&quote, &target, &|k: &str, u: &str| f.call(k, u)).await
    };

    // 落库（阻塞线程）。
    let sid = session_id.to_string();
    let cid = case_id.to_string();
    let out = outcome.clone();
    tokio::task::spawn_blocking(move || {
        let conn = store::open()?;
        verify::apply_outcome(&conn, &cid, &out)?;
        Ok::<_, String>(())
    })
    .await
    .map_err(|e| format!("更新核验状态失败：{e}"))??;

    Ok(json!({
        "case_id": case_id,
        "state": outcome.state,
        "source_url": outcome.source_url,
        "quote_location": outcome.quote_location,
        "retrieval_time": outcome.retrieval_time,
        "edition_note": outcome.edition_note,
        "snippet_hash": outcome.snippet_hash,
        "detail": outcome.detail,
        "conflict_note": outcome.conflict_note,
    }))
}

/// 议题摘要（用于判断议题是否变化，避免重复判定）。
fn digest(issue: &str) -> String {
    sources::sha256_hex(issue.trim())
}

/// 供 UI 显示的检索缓存统计。
pub fn cache_stats() -> Result<Value, String> {
    let conn = store::open()?;
    store::cache_stats(&conn)
}

// ── 委员会审查链路（口径 §5）────────────────────────────────────

/// 审查角色 id。全部复用委员会既有角色，**不新建角色体系**。
pub const ROLE_EVIDENCE_REVIEWER: &str = "evidence_reviewer";
pub const ROLE_AUDITOR: &str = "auditor";
pub const ROLE_DEVIL: &str = "devil";

/// 单个角色对单个案例的审查结论。
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct CaseVerdict {
    pub case_id: String,
    /// `PASS` / `FLAG` / `FAIL`。
    pub verdict: String,
    /// 严重度（仅证据核验官给）。
    pub severity: String,
    /// 具体问题描述。
    pub issue: String,
    /// 为什么不重要 / 怎么改。
    pub detail: String,
}

/// 把角色返回的 JSON 解析成逐案例结论。
///
/// **容错原则**：解析失败 → 该角色视为"未提出异议"（PASS），
/// 但会在 `notes` 里记录解析失败，**不得**把解析失败当成"已通过审查"。
pub fn parse_verdicts(raw: &str, keys: &[&str]) -> (Vec<CaseVerdict>, String) {
    let cleaned = prompt::strip_code_fence(raw);
    let parsed: Value = match serde_json::from_str(&cleaned) {
        Ok(v) => v,
        Err(e) => {
            return (
                Vec::new(),
                format!("审查输出不是合法 JSON，未计入任何结论（{e}）"),
            )
        }
    };
    let mut out = Vec::new();
    for key in keys {
        let items = parsed.get(*key).and_then(|v| v.as_array()).cloned().unwrap_or_default();
        for item in items {
            let case_id = item
                .get("case_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if case_id.is_empty() {
                continue;
            }
            let issue = ["issue", "problem", "text"]
                .iter()
                .find_map(|k| item.get(*k).and_then(|v| v.as_str()))
                .unwrap_or("")
                .to_string();
            let detail = ["why_matters", "evidence", "suggestion", "detail"]
                .iter()
                .find_map(|k| item.get(*k).and_then(|v| v.as_str()))
                .unwrap_or("")
                .to_string();
            let verdict = item
                .get("verdict")
                .and_then(|v| v.as_str())
                .unwrap_or("FLAG")
                .to_string();
            let severity = item
                .get("severity")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            out.push(CaseVerdict {
                case_id,
                verdict,
                severity,
                issue,
                detail,
            });
        }
    }
    let notes = parsed
        .get("notes")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    (out, notes)
}

/// 合成某个案例的最终审查意见（议长口径）。
///
/// 规则（口径 §5「现代现实证据与可执行约束优先于历史类比」）：
/// - 任一角色判 `FAIL` → 结论为「不建议写入报告」，必须写明原因；
/// - 任一角色判 `FLAG` → 结论为「可写入但须附警示」；
/// - 全部 `PASS` → 结论为「可作为启发参考（仍不改变现代证据状态）」。
///
/// 另外：**未完成原文核对的案例一律不得作为"已核验历史案例"进入报告**，
/// 哪怕审查全部 PASS。
pub fn synthesize_review(
    case_id: &str,
    state: &str,
    verdicts: &[CaseVerdict],
    notes: &str,
) -> String {
    let mine: Vec<&CaseVerdict> = verdicts.iter().filter(|v| v.case_id == case_id).collect();
    let mut parts: Vec<String> = Vec::new();
    parts.push(format!("核验状态：{}", state));

    let has_fail = mine.iter().any(|v| v.verdict.eq_ignore_ascii_case("FAIL"));
    let has_flag = mine.iter().any(|v| v.verdict.eq_ignore_ascii_case("FLAG"));

    for v in &mine {
        let who = if v.severity.is_empty() {
            v.verdict.clone()
        } else {
            format!("{}/{}", v.verdict, v.severity)
        };
        let mut line = format!("[{}] {}", who, v.issue);
        if !v.detail.is_empty() {
            let detail = v.detail.clone();
            line.push_str(&format!("（{detail}）"));
        }
        parts.push(line);
    }

    let mut conclusion: String = if has_fail {
        "议长结论：不建议写入报告 —— 存在 FAIL 级异议".to_string()
    } else if has_flag {
        "议长结论：可写入，但须附警示".to_string()
    } else if mine.is_empty() {
        "议长结论：本轮无角色提出异议（不代表已实质审查）".to_string()
    } else {
        "议长结论：可作为启发参考（不改变现代证据状态）".to_string()
    };

    if state != super::VERIFY_VERIFIED {
        conclusion = format!(
            "{conclusion}；且该案例**未完成原文核对**，只能作为待核验的思考线索"
        );
    }
    if !notes.trim().is_empty() {
        parts.push(format!("审查备注：{}", notes.trim()));
    }
    parts.push(conclusion.to_string());
    parts.join("；")
}

/// 委员会审查历史案例（口径 §5）。
///
/// 三个角色**独立**审查，顺序固定：
/// 1. `evidence_reviewer`（证据核验官）—— 独立检查引用是否站得住；
/// 2. `auditor`（监察官）—— 审查类比牵强、断章取义、选择性取样；
/// 3. `devil`（质疑官）—— 提出反例与现代制度差异。
///
/// **权限边界（硬约束）**：本函数**只**写 `dc_hist_cases.review_note`，
/// 绝不触碰 `dc_evidence.verification_state` —— 历史角色无权授予或撤销
/// 现代证据的核验状态（口令 §5 明文要求）。
pub async fn review_cases(session_id: &str, issue: &str) -> Result<Value, String> {
    // 1) 读案例卡（同步段）。
    let cases = {
        let sid = session_id.to_string();
        tokio::task::spawn_blocking(move || {
            let conn = store::open()?;
            schema::list_for_session(&conn, &sid)
        })
        .await
        .map_err(|e| format!("读取历史案例任务失败：{e}"))??
    };
    if cases.is_empty() {
        return Ok(json!({
            "reviewed": 0,
            "cases": [],
            "note": "本会话没有历史案例可审查",
        }));
    }

    let rendered = prompt::render_cases(&cases);

    // 2) 三个角色依次审查（复用引擎的端点池、429 冷却与看门狗）。
    let config = crate::decision_council::engine::load_free_config_for_lens()?;
    let sink = crate::decision_council::engine::Sink::Noop;

    let mut all_verdicts: Vec<CaseVerdict> = Vec::new();
    let mut role_notes: Vec<String> = Vec::new();

    // 审查用的 system 提示词同样走统一表达规则（避免审查意见变成公文腔）。
    let historian_system = prompt::historian_system_prompt();

    // 证据核验官。
    match ask_review_role(
        &sink,
        &config,
        session_id,
        ROLE_EVIDENCE_REVIEWER,
        &historian_system,
        &prompt::verify_review_prompt(&rendered),
    )
    .await
    {
        Ok(text) => {
            let (v, notes) = parse_verdicts(&text, &["findings"]);
            all_verdicts.extend(v);
            if !notes.trim().is_empty() {
                role_notes.push(format!("证据核验官：{notes}"));
            }
        }
        Err(e) => role_notes.push(format!("证据核验官未完成审查（{e}）")),
    }

    // 监察官 + 质疑官合并为一次定向质疑（同属"找毛病"，避免重复消耗端点额度）。
    match ask_review_role(
        &sink,
        &config,
        session_id,
        ROLE_AUDITOR,
        &historian_system,
        &prompt::challenge_prompt(issue, &rendered),
    )
    .await
    {
        Ok(text) => {
            let (v, notes) = parse_verdicts(&text, &["issues"]);
            all_verdicts.extend(v);
            if !notes.trim().is_empty() {
                role_notes.push(format!("监察官/质疑官：{notes}"));
            }
        }
        Err(e) => role_notes.push(format!("监察官/质疑官未完成审查（{e}）")),
    }

    let notes_all = role_notes.join("；");

    // 3) 合成结论并落库（只写 review_note，绝不碰现代证据表）。
    let sid = session_id.to_string();
    let verdicts = all_verdicts.clone();
    let notes_clone = notes_all.clone();
    let payload = cases.clone();
    let reviewed = tokio::task::spawn_blocking(move || {
        let conn = store::open()?;
        let mut out = Vec::new();
        for case in payload {
            let case_id = case["case_id"].as_str().unwrap_or("").to_string();
            let state = case["quote_verification_state"].as_str().unwrap_or("");
            let review = synthesize_review(&case_id, state, &verdicts, &notes_clone);
            schema::update_review(&conn, &case_id, &review)?;
            out.push(json!({
                "case_id": case_id,
                "title": case["title"].as_str().unwrap_or(""),
                "quote_verification_state": state,
                "review_note": review,
            }));
        }
        Ok::<_, String>(out)
    })
    .await
    .map_err(|e| format!("写入历史审查结论任务失败：{e}"))??;

    Ok(json!({
        "reviewed": reviewed.len(),
        "cases": reviewed,
        "verdicts": all_verdicts,
        "notes": notes_all,
    }))
}

/// 生成一段历史镜鉴的 Markdown 片段（用于写入最终报告的独立章节）。
///
/// 实现已独立到 `report` 模块（纯函数，不牵动引擎与网络栈），
/// 这里只做转出，保证既有调用点不变。
pub use super::report::render_markdown;

/// 把模型的 JSON 回复转成可读文本。
pub fn value_to_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Object(map) => map
            .get("content")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .or_else(|| {
                map.get("choices")
                    .and_then(|v| v.as_array())
                    .and_then(|a| a.first())
                    .and_then(|c| c.get("message"))
                    .and_then(|m| m.get("content"))
                    .and_then(|c| c.as_str())
                    .map(|s| s.to_string())
            })
            .unwrap_or_else(|| value.to_string()),
        other => other.to_string(),
    }
}

/// 供 `mod.rs` 使用的提示词别名（含全局自然语言表达规则）。
pub fn historian_system_prompt() -> String {
    prompt::historian_system_prompt()
}

/// 未使用的导入保护：让 `Fetched` 在本模块可见（供 trait 实现使用）。
#[allow(dead_code)]
fn _assert_fetched_visible(_f: &Fetched) {}

/// 审查阶段调用委员会引擎发问（复用端点池、429 冷却与看门狗）。
///
/// 独立成函数而不是写成闭包：闭包返回 async block 会引入生命周期推断困难。
async fn ask_review_role(
    sink: &crate::decision_council::engine::Sink,
    config: &crate::deepseek_client::AIConfig,
    session_id: &str,
    role: &str,
    system: &str,
    user: &str,
) -> Result<String, String> {
    let (value, _model, _raw) = crate::decision_council::engine::ask_for_lens(
        sink,
        config,
        session_id,
        STAGE_HISTORY,
        role,
        system,
        user,
        1800,
    )
    .await?;
    Ok(value_to_text(&value))
}
