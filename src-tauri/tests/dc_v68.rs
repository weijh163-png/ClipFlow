//! 「AI 决策委员会 V6.8」验收测试。
//!
//! 分两类：
//! 1. **离线断言**（默认跑）：打包资产、Skill 路由不全量加载、正典分级、
//!    三级解析、三模式定义、报告第一屏与双镜鉴章节。
//!    这类断言检查的是"真实加载"，不是"文档里写了"。
//! 2. **真实网络端到端**（`#[ignore]`）：真的调用已配置的 OpenRouter 免费模型，
//!    让两个镜鉴角色**独立成案 → 交叉质询 → 定向修订 → 综合**跑完四轮，
//!    断言双方都产出了实质内容、都用到了具体的开源 Skill、质询方向确实不同。
//!
//! 运行真实端到端：
//! ```text
//! cargo test --test dc_v68 -- --ignored --test-threads=1 --nocapture
//! ```
//! 第十章要求「不因个别辅助角色异常而丢弃模型实际输出」，因此端到端断言
//! 允许 `partial == true`，但**不允许**综合结论为空。

use app_lib::decision_council::dual_lens::modes;
use app_lib::decision_council::dual_lens::orchestrator as orch;
use app_lib::decision_council::engine::Sink;
use app_lib::decision_council::history_lens::library;
use app_lib::decision_council::lenient;
use app_lib::decision_council::skill_adapter::{loader, registry, router};
use serde_json::json;

fn main() {}

// ── 一、开源 Skill 是否真的引入（第十四章 A）──────────────────────

#[test]
fn a1_open_source_skills_are_really_bundled() {
    // 资产必须编译进二进制，不是运行时下载。
    assert!(loader::count() >= 40, "打包资产过少：{}", loader::count());
    let mao = registry::mao_skills();
    assert_eq!(mao.len(), 25, "毛选 Skill 必须是 25 个，实际 {}", mao.len());
    // 每一个都必须能真的取到正文，不能只注册了名字。
    for m in &mao {
        let body = loader::get(&m.entry_file);
        assert!(body.is_some(), "{} 只注册了名字，正文没打包", m.skill_id);
        assert!(body.unwrap().len() > 200, "{} 正文过短，疑似空壳", m.skill_id);
    }
    let hist = registry::history_skills();
    assert!(!hist.is_empty());
    for m in &hist {
        assert!(loader::get(&m.entry_file).is_some(), "{} 正文缺失", m.skill_id);
    }
}

#[test]
fn a2_provenance_is_recorded_with_real_commit_sha() {
    for m in registry::all() {
        assert!(m.repo.starts_with("http"), "{} 仓库地址不合法", m.skill_id);
        assert_eq!(m.commit_sha.len(), 40, "{} 的 Commit SHA 不是完整 40 位", m.skill_id);
        assert!(m.license.to_uppercase().contains("MIT"), "{} 许可证不是 MIT：{}", m.skill_id, m.license);
        assert!(!m.version.is_empty());
    }
}

#[test]
fn a3_no_executable_third_party_assets_are_bundled() {
    for rel in loader::list("") {
        let lower = rel.to_lowercase();
        assert!(
            !lower.ends_with(".sh") && !lower.ends_with(".py")
                && !lower.ends_with(".js") && !lower.ends_with(".exe"),
            "打进了可执行第三方资产：{rel}"
        );
    }
}

#[test]
fn a4_routing_never_loads_all_twenty_five_skills() {
    for issue in [
        "要不要开第二家门店，现金流只够撑六个月",
        "合伙人想把他亲戚的公司加进供应商名单，我不同意",
        "35 岁，要不要从稳定的国企跳去创业公司",
        "这笔进项税额转出的分录怎么做，税率是 9% 还是 13%",
    ] {
        let picked = router::resolve(issue, None);
        assert!(
            picked.len() >= 2 && picked.len() <= 4,
            "「{issue}」选了 {} 个，应限制在 2—4 个",
            picked.len()
        );
        // 系统提示词里必须真的有选中 Skill 的正文，而不是只有名字。
        let ctx = app_lib::decision_council::skill_adapter::prepare(
            registry::ROLE_MAO, issue, "", None,
        );
        assert!(ctx.skills.len() <= 4);
        for s in &ctx.skills {
            let body = loader::get(&s.entry_file).expect("Skill 正文缺失");
            let real = loader::body_without_frontmatter(body);
            // 取正文里第一条有分量的行，断言它真的出现在系统提示词里。
            let marker = real
                .lines()
                .map(|l| l.trim())
                .find(|l| l.chars().count() > 12)
                .unwrap_or("");
            assert!(!marker.is_empty(), "{} 正文为空", s.skill_id);
            assert!(
                ctx.system.contains(marker),
                "{} 的正文没有真正注入提示词（缺：{}）",
                s.skill_id,
                &marker[..marker.chars().count().min(30)]
            );
            // 来源与版本必须一并给出，便于追溯
            assert!(ctx.system.contains(&s.commit_sha[..7]), "{} 未声明版本", s.skill_id);
        }
        assert!(ctx.system.len() > 2000, "系统提示词过短，疑似只拼了名字");
    }
}

#[test]
fn a5_legacy_seven_cards_map_to_real_skills_only() {
    assert_eq!(registry::LEGACY_CARD_MAP.len(), 7);
    for (card, name, targets) in registry::LEGACY_CARD_MAP {
        assert!(!name.is_empty());
        let primary = registry::legacy_card_to_skill(card).expect("旧卡未映射");
        assert!(registry::find(primary).is_some(), "旧卡 {card} 映射到不存在的 Skill");
        for t in *targets {
            assert!(registry::find(t).is_some(), "旧卡 {card} 的候选 {t} 不存在");
        }
    }
    // 两个镜鉴角色的 Skill 不允许交叉混用。
    let mao_all = registry::mao_skills();
    let mao_ids: Vec<String> = mao_all.iter().map(|m| m.skill_id.clone()).collect();
    let hist_all = registry::history_skills();
    for h in &hist_all {
        assert!(!mao_ids.contains(&h.skill_id), "历史 Skill 混进了毛选侧：{}", h.skill_id);
    }
}

// ── 二、历史案例库正典分级（第十四章 A / 第三章 §3.5）──────────────

#[test]
fn b1_case_library_is_split_by_real_source() {
    let all = library::bundled();
    assert_eq!(all.len(), 40);
    assert!(all.iter().all(|c| c.scope_consistent()), "canon 必须与来源一致，不允许抬升");
    let canon = library::canon_cases();
    let ext = library::extended_cases();
    assert_eq!(canon.len() + ext.len(), all.len());
    assert!(!canon.is_empty() && !ext.is_empty());
}

#[test]
fn b2_extended_cases_cannot_impersonate_the_two_books() {
    let brief = library::brief(
        &library::select("要不要扩张", 6),
        30_000,
    );
    assert!(brief.contains("【扩展候选】") || brief.contains("【两书史料候选】"));
    assert!(brief.contains("不得"), "必须写明扩展候选不得冒充两书史料");
    // 落库卡片一律待核验，不允许出现 VERIFIED。
    let card = library::to_card(&library::canon_cases()[0], "sess-v68");
    assert_eq!(card["quote_verification_state"], json!("PENDING"));
    assert_eq!(card["exact_quote"], json!(""));
}

// ── 三、无阻断三级解析（第十章）───────────────────────────────────

#[test]
fn c1_model_output_is_never_thrown_away() {
    // 合法 JSON
    assert_eq!(lenient::parse_lenient(r#"{"a":1}"#).state(), "STRUCTURED");
    // 可修复
    let broken = "{\"a\": 1, /* note */ \"b\": [1,2,],}";
    let out = lenient::parse_lenient(broken);
    assert_eq!(out.state(), "REPAIRED");
    assert!(out.display_text().contains("1"), "修复后内容不能丢");
    // 散文：原样保留，不判失败
    let prose = "我认为应该先小批量试单，理由有三点。\n第一，现金流只够六个月。";
    let out = lenient::parse_lenient(prose);
    assert_eq!(out.state(), "PROSE_KEPT");
    assert!(out.usable(), "有实质内容的散文必须可用");
    assert!(out.display_text().contains("小批量试单"), "原文必须原样保留");
    // 真空才判空
    assert_eq!(lenient::parse_lenient("   ").state(), "EMPTY");
}

#[test]
fn c2_lenient_parser_never_invents_content() {
    let raw = "这里完全没有 JSON，只是一段普通的分析说明文字。";
    let out = lenient::parse_lenient(raw);
    assert!(!out.display_text().contains("{"), "不得凭空造 JSON");
    assert_eq!(out.display_text(), raw, "散文必须一字不改地保留");
}

// ── 四、三模式与四轮（第八章 / 第九章）────────────────────────────

#[test]
fn d1_three_modes_have_different_contracts() {
    assert_eq!(modes::DEFAULT_MODE, modes::STANDARD_EXPERT);
    assert!(!modes::uses_lens(modes::STANDARD_EXPERT), "标准模式不调镜鉴");
    assert!(modes::uses_lens(modes::EXPERT_PLUS_DUAL_REVIEW));
    assert!(modes::uses_lens(modes::DUAL_LENS_ONLY));
    assert!(modes::needs_expert_committee(modes::EXPERT_PLUS_DUAL_REVIEW));
    assert!(
        !modes::needs_expert_committee(modes::DUAL_LENS_ONLY),
        "双镜鉴独立模式不得伪称有专家委员会参与"
    );
    // 未知输入归一到默认，不能崩
    assert_eq!(modes::normalize("乱写"), modes::STANDARD_EXPERT);
}

#[test]
fn d2_cross_challenge_directions_really_differ() {
    // 参数是被质询的一方：历史角色去挑毛选方案，毛选角色去挑历史方案。
    let to_mao = orch::challenge_prompt(registry::ROLE_MAO, "毛选视角的初稿");
    let to_hist = orch::challenge_prompt(registry::ROLE_HISTORY, "历史视角的初稿");
    assert_ne!(to_mao, to_hist, "两个方向的质询重点必须不同");
    assert!(to_mao.contains("长期代价") || to_mao.contains("利益变化") || to_mao.contains("时机"), "给毛选侧的质询应检查长期代价/利益变化/时机");
    assert!(to_hist.contains("牵强") || to_hist.contains("过度依赖") || to_hist.contains("行动路径"), "给历史侧的质询应检查类比牵强/无行动路径");
    // 综合必须要求第一屏四要素
    let syn = orch::synthesis_prompt("议题", "毛选意见", "历史意见", None);
    for item in ["现在建议怎么做", "最主要的风险", "下一步"] {
        assert!(syn.contains(item), "综合提示词缺第一屏要素：{item}");
    }
    assert!(syn.contains("分歧与保留"));
}

// ── 五、真实网络端到端（需显式运行）──────────────────────────────

/// 第十四章 D：经营扩张/创业类议题。
///
/// 这是**真的**调用模型：两个角色各跑四轮，断言双方都产出实质内容，
/// 且用到的 Skill 是具体某几个而不是全部 25 个。
#[tokio::test]
#[ignore = "真实网络调用，验收时显式运行"]
async fn e1_live_dual_lens_runs_four_real_rounds_on_expansion_issue() {
    let config = app_lib::deepseek_client::load_ai_config();
    assert_eq!(config.provider, "openrouter", "在线验收只在免费服务商下执行");
    assert!(!config.api_key.trim().is_empty(), "需要已保存的 OpenRouter Key");

    let issue = "我在二线城市开了两家餐饮店，年净利约 60 万。现在房东愿意给隔壁铺面，\
                 我想再开第三家，但装修加押金要一次性投入 45 万，手上的活钱只有 30 万。\
                 老婆希望稳一点，合伙人支持扩张。我该怎么决定？";
    let sid = format!("v68-live-{}", std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH).unwrap().as_secs());
    let sink = Sink::Noop;

    let out = orch::run_dual_lens(&sink, &config, &sid, issue, modes::DUAL_LENS_ONLY, None, None).await.unwrap();

    println!("=== 综合结论 ===\n{}\n", out.synthesis);
    println!("=== 失败清单 ===\n{:?}\n", out.failures);

    // 第十章：允许部分完成，但绝不允许综合结论为空。
    assert!(!out.synthesis.trim().is_empty(), "综合结论不得为空");
    assert!(out.synthesis.chars().count() > 60, "综合结论过于单薄：{}", out.synthesis);

    // 两个角色都必须真的说话了。
    let mao_rounds: Vec<_> = out.rounds.iter()
        .filter(|r| r.role == registry::ROLE_MAO).collect();
    let hist_rounds: Vec<_> = out.rounds.iter()
        .filter(|r| r.role == registry::ROLE_HISTORY).collect();
    assert!(!mao_rounds.is_empty(), "毛选侧没有产出");
    assert!(!hist_rounds.is_empty(), "历史侧没有产出");

    // 第一轮必须两个角色都有内容（完全独立成案）。
    let indep: Vec<_> = out.rounds.iter()
        .filter(|r| r.round == "独立初稿").collect();
    assert!(indep.len() >= 2, "第一轮两个角色都应独立成案，实际 {}", indep.len());

    // 用到的 Skill 必须是具体的某几个，且真的来自打包资产。
    let all_skills: Vec<String> = out.rounds.iter()
        .flat_map(|r| r.skills.iter().cloned())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter().collect();
    assert!(!all_skills.is_empty(), "本次没有加载任何 Skill");
    assert!(all_skills.len() <= 8, "一次议题不该用到这么多 Skill：{:?}", all_skills);
    for s in &all_skills {
        assert!(registry::find(s).is_some(), "用到了未注册的 Skill：{s}");
    }
    println!("=== 本次用到的 Skill ===\n{:?}\n", all_skills);

    // 第十二章：不得出现角色扮演与战争话术。
    for banned in ["同志", "敌人", "毛主席"] {
        assert!(!out.synthesis.contains(banned), "综合结论出现违禁表达：{banned}");
    }
    let conn = app_lib::decision_council::store::open().unwrap();
    let saved = app_lib::decision_council::store::query_json(
        &conn,
        "SELECT role_id, round, raw_reply, prompt_snapshot FROM dc_lens_run WHERE session_id=?1",
        &[&sid],
    ).unwrap();
    for round in out.rounds.iter().filter(|r| !r.raw_reply.is_empty()) {
        assert!(saved.iter().any(|row| {
            row["role_id"].as_str() == Some(round.role.as_str())
                && row["round"].as_str() == Some(round.round.as_str())
                && row["raw_reply"].as_str() == Some(round.raw_reply.as_str())
                && row["prompt_snapshot"].as_str().is_some_and(|s| !s.is_empty())
        }), "原始回答或提示词未按原样保存：{} {}", round.role, round.round);
    }
}

/// 第十四章 D：合伙人与利益冲突类议题。
#[tokio::test]
#[ignore = "真实网络调用，验收时显式运行"]
async fn e2_live_dual_lens_on_partnership_conflict() {
    let config = app_lib::deepseek_client::load_ai_config();
    assert_eq!(config.provider, "openrouter", "在线验收只在免费服务商下执行");

    let issue = "我和大学同学合伙做设备代理，我出技术他出钱，股权 50:50。\
                 最近他要把他小舅子的物流公司加进我们的供应商名单，报价比现供应商高 8%，\
                 他说'肥水不流外人田'。我担心成本和质量，但不想撕破脸。怎么办？";
    let sid = format!("v68-live2-{}", std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH).unwrap().as_secs());
    let sink = Sink::Noop;

    let out = orch::run_dual_lens(&sink, &config, &sid, issue, modes::DUAL_LENS_ONLY, None, None).await.unwrap();
    println!("=== 综合结论 ===\n{}\n", out.synthesis);
    println!("=== 失败清单 ===\n{:?}\n", out.failures);

    assert!(!out.synthesis.trim().is_empty(), "综合结论不得为空");
    // 必须真的进入第二轮交叉质询（第九章）。
    let challenges: Vec<_> = out.rounds.iter()
        .filter(|r| r.round == "交叉质询").collect();
    assert!(!challenges.is_empty(), "没有产生交叉质询记录");
    println!("=== 质询轮次 ===\n{:?}\n",
        challenges.iter().map(|r| (&r.role, &r.parse_state)).collect::<Vec<_>>());
}

/// 第十四章 D：与历史无关的纯技术/财务核算议题。
///
/// 关键断言：这类议题也必须能正常出结论，不能因为"没有历史类比"就空转；
/// 同时历史侧若判定不相关，应如实说明而不是硬凑。
#[tokio::test]
#[ignore = "真实网络调用，验收时显式运行"]
async fn e3_live_dual_lens_on_pure_accounting_issue() {
    let config = app_lib::deepseek_client::load_ai_config();
    assert_eq!(config.provider, "openrouter", "在线验收只在免费服务商下执行");

    let issue = "公司 9 月购进一批农产品，取得 9% 专用发票，其中 30% 用于职工福利。\
                 请计算可以抵扣的进项税额和需要转出的金额，并说明分录怎么做。\
                 金额合计 113,000 元（含税）。";
    let sid = format!("v68-live3-{}", std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH).unwrap().as_secs());
    let sink = Sink::Noop;

    let out = orch::run_dual_lens(&sink, &config, &sid, issue, modes::DUAL_LENS_ONLY, None, None).await.unwrap();
    println!("=== 综合结论 ===\n{}\n", out.synthesis);
    assert!(!out.synthesis.trim().is_empty(), "纯核算议题也必须给出结论");
}

// ── 六、模式 B 真实端到端：专家委员会先出方案，双镜鉴再复议 ──────────

use app_lib::decision_council::{engine, store as dc_store};
use app_lib::decision_council::dual_lens::store as lens_store;

fn new_session(issue: &str, goal: &str, scope: &str, constraints: &str) -> String {
    let id = app_lib::decision_council::dc_create_session(json!({
        "issue": issue, "goal": goal, "scope": scope,
        "constraints": constraints, "mode": "COUNCIL",
        "decision_mode": modes::EXPERT_PLUS_DUAL_REVIEW,
    }))
    .expect("创建会话失败");
    if let Ok(conn) = dc_store::open() {
        let _ = conn.execute(
            "UPDATE dc_sessions SET title='V68-E2E-' || substr(title,1,20), internal=1 WHERE id=?1",
            [&id],
        );
    }
    id
}

/// 第八章模式 B：原专家委员会先出完整方案，再由两个加载了开源 Skill 的
/// 镜鉴角色独立复议、交叉质询、修订、综合，最后**自动**生成新版本报告。
///
/// 断言重点：
/// - 专家流程照常跑完（不是被镜鉴取代）；
/// - 复议结果合并进新版本报告，原方案完整保留；
/// - 报告状态是自动发布，不再挂在"待人工审批"；
/// - 双镜鉴四轮都真的留下了记录。
#[tokio::test]
#[ignore = "真实网络整场会议，耗时较长"]
async fn e4_live_mode_b_full_meeting_then_lens_review() {
    let config = app_lib::deepseek_client::load_ai_config();
    assert_eq!(config.provider, "openrouter", "在线验收只在免费服务商下执行");

    let session_id = new_session(
        "我们是一家 60 人的机械配件厂，明年要不要上一条自动化产线？\
         设备加改造约 380 万，自有资金 200 万，剩下要贷款。\
         现在人工线年产 12 万件，毛利 22%。上了自动化产能能到 20 万件，\
         但订单能不能跟上没把握。",
        "给出上/不上/分步上的判断，以及决定前必须核实的三件事",
        "仅限本合成案例：现有产能、毛利、设备报价与贷款条件",
        "不虚构客户与供应商名称；贷款条件只给方向不给具体利率承诺",
    );

    // 模式必须真的写进了会话
    {
        let conn = dc_store::open().expect("开库失败");
        assert_eq!(
            lens_store::session_mode(&conn, &session_id),
            modes::EXPERT_PLUS_DUAL_REVIEW,
            "会话模式没有落库"
        );
    }

    engine::drive_full(&Sink::Noop, &session_id).await.expect("整场会议必须跑通");

    let data = app_lib::decision_council::dc_get_session(session_id.clone()).expect("读取会话失败");
    let report = data["report"].clone();
    assert!(!report.is_null(), "模式 B 必须产出报告");

    let status = report["status"].as_str().unwrap_or("");
    assert!(
        status.starts_with("PUBLISHED_AUTO"),
        "报告必须自动发布，不再等待人工审批，实际：{status}"
    );

    // 双镜鉴复议必须真的发生并合并进报告。
    let content: serde_json::Value = match report["content"].as_str() {
        Some(s) => serde_json::from_str(s).expect("报告内容不是合法 JSON"),
        None => report["content"].clone(),
    };
    let lens = &content["lens"];
    assert!(lens.is_object(), "报告里没有双镜鉴复议结果");
    let final_rec = lens["final_recommendation"].as_str().unwrap_or("");
    assert!(!final_rec.trim().is_empty(), "复议后的最终建议不能为空");
    println!("=== 复议后最终建议 ===\n{}\n", final_rec);
    println!(
        "=== 是否改动原方案 ===\nchanged={} keep_reason={}\n",
        lens["changed"], lens["keep_reason"]
    );

    // 原专家方案必须完整保留，供用户对比。
    assert!(
        !content["expert_original"].is_null(),
        "原专家方案必须保留在报告里"
    );

    // 四轮都要留痕。
    let rounds = lens["rounds"].as_array().cloned().unwrap_or_default();
    println!("=== 复议轮次 ===\n{:?}\n",
        rounds.iter().map(|r| (r["role"].as_str().unwrap_or(""), r["round"].as_str().unwrap_or(""), r["parse_state"].as_str().unwrap_or(""))).collect::<Vec<_>>());
    assert!(!rounds.is_empty(), "双镜鉴没有留下任何轮次记录");

    // 会话状态必须是"已完成"，而不是卡在等审批。
    let session_status = data["session"]["status"].as_str().unwrap_or("");
    assert_eq!(session_status, "COMPLETED", "会议结束状态应为已完成，实际 {session_status}");

    // 数据库里必须有原始回答留痕（第十章：先存原文再存解析结果）。
    let conn = dc_store::open().expect("开库失败");
    let runs = dc_store::query_json(
        &conn,
        "SELECT role_id, round, parse_state, length(raw_reply) AS n FROM dc_lens_run WHERE session_id=?1",
        &[&session_id],
    )
    .unwrap_or_default();
    println!("=== 镜鉴调用留痕 ===\n{:?}\n", runs.iter().map(|r| (r["role_id"].as_str().unwrap_or(""), r["round"].as_str().unwrap_or(""), r["parse_state"].as_str().unwrap_or(""), r["n"].as_i64().unwrap_or(0))).collect::<Vec<_>>());
    assert!(!runs.is_empty(), "镜鉴调用没有落库");
    for r in &runs {
        if r["parse_state"].as_str().unwrap_or("") != "FAILED" {
            assert!(r["n"].as_i64().unwrap_or(0) > 0, "原始回答没有保存：{:?}", r);
        }
    }
}

#[tokio::test]
#[ignore = "真实网络调用，验证独立模式的完整报告和审计链路"]
async fn e5_live_lens_only_report_keeps_rounds_and_evidence() {
    let config = app_lib::deepseek_client::load_ai_config();
    assert_eq!(config.provider, "openrouter");
    assert!(!config.api_key.trim().is_empty());
    let session_id = app_lib::decision_council::dc_create_session(json!({
        "issue": "两家餐饮店现金储备只有30万元，第三家新店需投入45万元，是否现在扩张？",
        "goal": "给出是否扩张的可执行判断",
        "decision_mode": modes::DUAL_LENS_ONLY,
    })).expect("创建双镜鉴会话失败");
    let conn = dc_store::open().unwrap();
    conn.execute("UPDATE dc_sessions SET title='V68-LENS-LIVE', internal=1 WHERE id=?1", [&session_id]).unwrap();
    drop(conn);
    app_lib::decision_council::dc_add_evidence(json!({
        "session_id": session_id,
        "title": "门店现金流（合成测试资料）",
        "content": "两家门店近三个月每月净现金流分别为3万元、2万元，现金储备30万元。",
    })).expect("登记合成证据失败");
    engine::drive_lens_only(&Sink::Noop, &session_id).await.expect("独立模式必须跑通");
    let data = app_lib::decision_council::dc_get_session(session_id.clone()).unwrap();
    assert_eq!(data["session"]["status"], "COMPLETED");
    let report = &data["report"];
    assert!(report["status"].as_str().unwrap_or("").starts_with("PUBLISHED_AUTO"));
    let content: serde_json::Value = report["content"].as_str()
        .map(|s| serde_json::from_str(s).unwrap()).unwrap_or_else(|| report["content"].clone());
    assert_eq!(content["lens"]["mode"], modes::DUAL_LENS_ONLY);
    assert!(!content["lens"]["rounds"].as_array().unwrap().is_empty());
    assert_eq!(content["evidence"]["summary"]["total"], 1);
    assert!(report["markdown"].as_str().unwrap_or("").contains("双镜鉴复议记录"));
}
