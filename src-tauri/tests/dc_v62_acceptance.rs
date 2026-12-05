//! 「历史抉择镜鉴」V6.2 **离线验收测试**（口径 §8 必测案例）。
//!
//! 与 `dc_v62_history.rs` 的分工：
//! - `dc_v62_history.rs`：**真的联网**，提供真实来源命中与逐字比对的证据；
//! - 本文件：**不联网**，用假 Provider / 假模型覆盖口径 §8 列出的全部用例，
//!   包括必测议题判别、断网/429/超时、模型瞎编引文、四类信息分离、
//!   手动启闭、敏感信息不外发、以及既有七类审批动作不受影响。
//!
//! 全部用例都在内存库或假来源上运行，**不消耗模型额度、不依赖网络**。

use serde_json::{json, Value};

use app_lib::decision_council::history_lens::intent;
use app_lib::decision_council::history_lens::report;
use app_lib::decision_council::history_lens::runtime;
use app_lib::decision_council::history_lens::schema;
use app_lib::decision_council::history_lens::sources::{Anchor, Fetched};
use app_lib::decision_council::history_lens::store;
use app_lib::decision_council::history_lens::verify::{
    self, FetchFuture, QuoteTarget, VerifyOutcome,
};
use app_lib::decision_council::history_lens::{prompt, MODE_AUTO, MODE_OFF, MODE_ON};

fn main() {}

// ══════════════════════════════════════════════════════════════
// 一、口令 §8 必测案例：六类议题的自动启停判定
// ══════════════════════════════════════════════════════════════

/// §8 明确要求：「另外测试与历史无关的 Excel 对账问题（自动模式不应乱启用）」。
#[test]
fn case_excel_reconciliation_must_not_enable_history_lens() {
    let issue = "这个月仓库的 Excel 进销存对账表怎么写公式才能自动匹配供应商发票和回款单？";
    let verdict = intent::rule_verdict(issue).expect("应给出判定");
    assert!(
        !verdict.enabled,
        "Excel 技术故障类议题不得启用历史镜鉴，实际判定：{}",
        verdict.reason
    );
}

#[test]
fn case_excel_finance_reconciliation_is_also_disabled() {
    let issue = "公司 9 月份的银行流水和发票对不上，差额是 1247.36 元，请帮我核对一下";
    let verdict = intent::rule_verdict(issue).expect("应给出判定");
    assert!(
        !verdict.enabled,
        "财务对账类议题不得启用历史镜鉴，实际判定：{}",
        verdict.reason
    );
}

#[test]
fn case_pure_code_debug_is_disabled() {
    let issue = "这段 Rust 代码报 E0277 类型不满足，编译器该怎么改？";
    let verdict = intent::rule_verdict(issue).expect("应给出判定");
    assert!(!verdict.enabled, "纯代码调试类议题不得启用历史镜鉴");
}

/// §8 要求测试的五类决策议题都必须启用。
#[test]
fn case_five_required_decision_topics_are_enabled() {
    let cases: Vec<(&str, &str)> = vec![
        (
            "职业稳定与创业的取舍",
            "我在大厂做了八年产品经理，收入稳定但没有成长空间；现在有个创业项目邀请我加入，\
             给我 15% 股权但没有工资，我该怎么权衡是继续做职业稳定还是跳出去创业？",
        ),
        (
            "合伙人与利益结构",
            "我和朋友合伙开公司，他出 70% 的钱我出 30%，但我们各占 50% 股份，\
             决策权怎么分配才不会半路散伙？",
        ),
        (
            "用人与授权",
            "我刚升总监，下属是个能力很强但处处掣肘的老同事，我是该事事过问还是充分授权？",
        ),
        (
            "战略进退",
            "我们在细分市场已经做到第二名，要不要收缩战线all-in 头部客户，还是继续稳扎稳打？",
        ),
        (
            "商业谈判",
            "客户要求我们把账期从 30 天延长到 90 天，否则就换供应商，谈判时我该让步到什么程度？",
        ),
    ];
    for (label, issue) in cases {
        let verdict = intent::rule_verdict(issue)
            .unwrap_or_else(|| panic!("「{label}」应给出判定"));
        assert!(
            verdict.enabled,
            "「{label}」必须启用历史镜鉴，实际判定：{}",
            verdict.reason
        );
    }
}

/// 用户手动开启必须优先于自动判定（口径 §2）。
#[test]
fn manual_on_overrides_auto_disable() {
    // 议题本身是 Excel 类（自动应禁），但用户手动开了 → 必须启用。
    let issue = "Excel 透视表怎么汇总多个 sheet 的数据？";
    let rule = intent::rule_verdict(issue);
    let verdict = intent::resolve(MODE_ON, rule, None);
    assert!(verdict.enabled, "手动开启必须优先于自动判定");
    assert_eq!(verdict.origin, "user");

    // 用户手动关闭 → 即使议题明显该启用，也必须禁用。
    let issue = "我要不要离开稳定工作去创业？";
    let rule = intent::rule_verdict(issue);
    let verdict = intent::resolve(MODE_OFF, rule, None);
    assert!(!verdict.enabled, "手动关闭必须优先于自动判定");
    assert_eq!(verdict.origin, "user");
}

#[test]
fn auto_mode_follows_the_rule() {
    let rule = intent::rule_verdict("我要不要离开稳定工作去创业？");
    let verdict = intent::resolve(MODE_AUTO, rule, None);
    assert!(verdict.enabled);
    assert_ne!(verdict.origin, "user");
}

// ══════════════════════════════════════════════════════════════
// 二、边界：断网 / 429 / 超时 / 站点拒绝
// ══════════════════════════════════════════════════════════════

fn fake_fetch(
    kind: &'static str,
    url: &'static str,
    result: Result<Fetched, String>,
) -> impl Fn(&str, &str) -> FetchFuture + Send + Sync {
    let _ = (kind, url);
    move |_k: &str, _u: &str| {
        let r = result.clone();
        Box::pin(async move { r }) as FetchFuture
    }
}

fn target(urls: &[(&str, &str)]) -> QuoteTarget {
    QuoteTarget {
        source_kind: "ctext".into(),
        locator: "卷068".into(),
        candidates: urls
            .iter()
            .map(|(u, v)| (u.to_string(), v.to_string()))
            .collect(),
    }
}

fn fetched_with(text: &str) -> Fetched {
    Fetched {
        url: "https://ctext.org/shiji/shang-jun-lie-zhuan/zh".into(),
        title: "商君列傳".into(),
        locator: "shang-jun-lie-zhuan".into(),
        text: text.into(),
        html: String::new(),
        content_hash: "h".into(),
        http_status: 200,
        anchors: vec![Anchor {
            id: "n7615".into(),
            text: text.into(),
        }],
    }
}

fn run_verify(urls: &[(&str, &str)], quote: &str) -> VerifyOutcome {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let fetch = fake_fetch("ctext", "", Ok(fetched_with("公孫鞅者，衛之諸庶孽公子也。")));
    rt.block_on(async { verify::verify_case(quote, &target(urls), &fetch).await })
}

/// 断网 / 超时 / 429 / 站点拒绝 → 必须是 DEGRADED，且明确说未完成核对。
#[test]
fn network_failures_degrade_instead_of_faking_verification() {
    let failures = [
        "请求失败：连接被拒绝（模拟断网）",
        "请求失败：操作超时（模拟超时）",
        "来源 ctext.org 返回 HTTP 429（模拟限流）",
        "来源 zh.wikisource.org 的 robots.txt 不允许抓取该路径（模拟拒绝访问）",
    ];
    for err in failures {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let fetch = fake_fetch("ctext", "", Err(err.to_string()));
        let outcome = rt.block_on(async {
            verify::verify_case(
                "治世不一道，便國不法古。",
                &target(&[("https://ctext.org/x/zh", "zh")]),
                &fetch,
            )
            .await
        });
        assert_eq!(
            outcome.state,
            app_lib::decision_council::history_lens::VERIFY_DEGRADED,
            "「{err}」必须降级，不能伪装成已核验"
        );
        assert!(outcome.detail.contains("未完成原文核对"));
        assert!(outcome.detail.contains("不得视为已核验"));
        assert!(outcome.sources_count == 0);
        assert!(outcome.source_url.is_empty(), "降级态不得留伪链接");
    }
}

/// 模型瞎编引文：抓到了真实页面，但引文不存在 → NOT_FOUND，不得标已核验。
#[test]
fn fabricated_quote_is_never_marked_verified() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    // 真实页面里根本没有这句。
    let fetch = fake_fetch(
        "ctext",
        "",
        Ok(fetched_with("公孫鞅者，衛之諸庶孽公子也。甘龍曰：「夫仁者不憂。」")),
    );
    let fabricated = "甘龍曰：「夫仁者不憂。」秦孝公聞之，大悅，賜黃金百斤。";
    let outcome = rt.block_on(async {
        verify::verify_case(
            fabricated,
            &target(&[("https://ctext.org/x/zh", "zh")]),
            &fetch,
        )
        .await
    });
    assert_ne!(outcome.state, app_lib::decision_council::history_lens::VERIFY_VERIFIED);
    assert_eq!(
        outcome.state,
        app_lib::decision_council::history_lens::VERIFY_NOT_FOUND
    );
    assert!(outcome.source_url.is_empty(), "未命中不得留下来源链接");
    assert!(outcome.detail.contains("未逐字命中"));
}

/// 抓到了页面但引文不命中 → NOT_FOUND（不是 DEGRADED）。两者必须区分。
#[test]
fn fetched_but_not_matched_is_not_found_not_degraded() {
    let outcome = run_verify(&[("https://ctext.org/x/zh", "zh")], "这句话根本不在原文里");
    assert_eq!(
        outcome.state,
        app_lib::decision_council::history_lens::VERIFY_NOT_FOUND
    );
    assert!(outcome.detail.contains("已抓取 1 个来源"));
}

// ══════════════════════════════════════════════════════════════
// 三、模型自称已核验 → 强制降级；伪相似度 → 丢弃
// ══════════════════════════════════════════════════════════════

#[test]
fn model_claiming_verified_is_forced_down_to_pending() {
    let raw = json!({
        "case_id": "hc_1",
        "title": "假案例",
        "work_title": "史记",
        "volume_or_chapter": "卷001",
        "exact_quote": "模型自己编的引文",
        "quote_verification_state": "VERIFIED",
        "retrieval_time": "2099-01-01 00:00",
        "similarity_score": 0.97,
        "similarity_percent": 97,
        "match_percent": 95,
        "confidence_score": 0.99,
    });
    let card = schema::normalize("s1", &raw);
    assert_eq!(card["quote_verification_state"].as_str().unwrap(), "PENDING");
    assert_eq!(card["retrieval_time"].as_str().unwrap(), "");
    for bogus in ["similarity_score", "similarity_percent", "match_percent", "confidence_score"] {
        assert!(
            card.get(bogus).map(|v| v.is_null()).unwrap_or(true),
            "伪相似度字段 {bogus} 必须被丢弃或置空"
        );
    }
}

/// 四类信息必须物理分离并逐字段标记。
#[test]
fn four_information_kinds_are_physically_separated() {
    assert_eq!(schema::field_kind("exact_quote"), schema::KIND_SOURCE);
    assert_eq!(schema::field_kind("historical_context"), schema::KIND_SOURCE);
    assert_eq!(schema::field_kind("mechanism_similarity"), schema::KIND_INTERPRETATION);
    assert_eq!(
        schema::field_kind("alternative_counterfactuals"),
        schema::KIND_COUNTERFACTUAL
    );
    assert_eq!(schema::field_kind("warnings"), schema::KIND_MODERN_ADVICE);
    assert_eq!(schema::field_kind("confidence_notes"), schema::KIND_MODERN_ADVICE);
    // 可迁移启发是从记载推出的结论，属推论而非史料，也非现代建议。
    assert_eq!(
        schema::field_kind("transferable_lessons"),
        schema::KIND_INTERPRETATION
    );

    let card = schema::normalize("s1", &json!({ "case_id": "hc_1" }));
    let kinds = card["_field_kinds"].as_object().expect("应有逐字段标记");
    assert_eq!(kinds.len(), schema::FIELDS.len());
}

/// 检索词不得带上用户的原始财务/隐私资料（口径 §6）。
#[test]
fn search_terms_never_include_the_users_private_material() {
    let card = schema::normalize(
        "s1",
        &json!({
            "case_id": "hc_1",
            "title": "客户账期谈判",
            "work_title": "史记",
            "volume_or_chapter": "商君列傳",
            "characters": "商鞅",
            // 这些是用户的隐私/财务资料，**不得**进入检索词。
            "exact_quote": "客户 A 应付 1,247,368.00 元，税号 91310000MA1FL2XX",
        }),
    );
    let terms = schema::search_terms(&card);
    for t in &terms {
        assert!(!t.contains("1,247,368"), "检索词不得含金额：{t}");
        assert!(!t.contains("91310000MA1FL2XX"), "检索词不得含税号：{t}");
        assert!(!t.contains("客户 A"), "检索词不得含客户名：{t}");
    }
    // 历史侧关键词必须保留。
    assert!(terms.iter().any(|t| t.contains("商君列傳")));
}

// ══════════════════════════════════════════════════════════════
// 四、委员会审查：结论合成与权限边界
// ══════════════════════════════════════════════════════════════

#[test]
fn review_synthesis_blocks_case_when_any_role_fails() {
    let verdicts = vec![
        runtime::CaseVerdict {
            case_id: "hc_1".into(),
            verdict: "FAIL".into(),
            severity: "HIGH".into(),
            issue: "引用了不存在的篇卷".into(),
            detail: "《史记》里没有这一卷".into(),
        },
        runtime::CaseVerdict {
            case_id: "hc_1".into(),
            verdict: "PASS".into(),
            severity: String::new(),
            issue: String::new(),
            detail: String::new(),
        },
    ];
    let review = runtime::synthesize_review("hc_1", "VERIFIED", &verdicts, "");
    assert!(review.contains("FAIL"));
    assert!(review.contains("不建议写入报告"));
    assert!(review.contains("引用了不存在的篇卷"));
}

#[test]
fn review_synthesis_flags_case_when_any_role_flags() {
    let verdicts = vec![runtime::CaseVerdict {
        case_id: "hc_1".into(),
        verdict: "FLAG".into(),
        severity: "LOW".into(),
        issue: "类比牵强：只靠人物相似".into(),
        detail: "机制不成立".into(),
    }];
    let review = runtime::synthesize_review("hc_1", "VERIFIED", &verdicts, "");
    assert!(review.contains("可写入，但须附警示"));
    assert!(review.contains("类比牵强"));
}

#[test]
fn review_synthesis_never_lets_unverified_case_look_verified() {
    let review = runtime::synthesize_review("hc_1", "PENDING", &[], "");
    assert!(review.contains("未完成原文核对"));
    assert!(review.contains("只能作为待核验的思考线索"));
}

#[test]
fn unparsable_review_output_is_not_counted_as_pass() {
    let (verdicts, notes) = runtime::parse_verdicts("这不是 JSON", &["issues"]);
    assert!(verdicts.is_empty());
    assert!(notes.contains("不是合法 JSON"), "解析失败必须留痕：{notes}");
    let review = runtime::synthesize_review("hc_1", "VERIFIED", &verdicts, &notes);
    assert!(review.contains("不代表已实质审查"));
}

// ══════════════════════════════════════════════════════════════
// 五、报告集成：独立章节 + 不覆盖现代证据状态
// ══════════════════════════════════════════════════════════════

fn seeded_report() -> (rusqlite::Connection, Value) {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    // 主库迁移（同时会幂等创建 `dc_hist_*` 表）。
    app_lib::decision_council::store::migrate(&conn).unwrap();
    conn.execute(
        "INSERT INTO dc_sessions(id,title,status,stage,issue_text,entry_mode,created_at,updated_at)
         VALUES('s1','历史镜鉴验收','AWAIT_HUMAN','AWAIT_HUMAN','要不要离开稳定工作去创业','COUNCIL',1,1)",
        [],
    )
    .unwrap();
    let synth = json!({
        "recommended": {"title": "有条件创业", "summary": "先做 3 个月兼职验证", "confidence": "MEDIUM"},
        "alternatives": [],
        "strongest_dissent": {"text": "现金流只够 8 个月", "held_by": "监察官"},
        "unverified": ["合伙人真实出资流水"],
        "failure_conditions": ["融资不到位"],
        "pilot": {"action": "兼职跑 3 个月", "metric": "付费客户数", "decision_rule": "<3 个则回岗"}
    });
    (conn, synth)
}

#[test]
fn report_contains_standalone_history_chapter() {
    let (conn, synth) = seeded_report();
    conn.execute(
        "INSERT INTO dc_hist_cases(
            case_id,session_id,title,work_title,volume_or_chapter,exact_quote,
            quote_location,source_url,quote_verification_state,mechanism_similarity,
            material_differences,transferable_lessons,warnings,created_at,updated_at)
         VALUES('h1','s1','商鞅与甘龙论法','史记','卷068','治世不一道，便國不法古。',
            'n7618','https://zh.wikisource.org/wiki/史記/卷068','VERIFIED',
            '旧法在位者利益深厚','古代无退出机制','先换执行者','不可套用古代刑名',1,1)",
        [],
    )
    .unwrap();

    let evidence = vec![json!({
        "id": "ev_1", "title": "银行流水", "kind": "file", "status": "USER_ASSERTED",
        "source": "用户", "source_date": "2026-10-20", "limitations": "未核验", "hash": "abc"
    })];
    let payload =
        app_lib::decision_council::render::report_payload(&conn, "s1", &synth, &evidence).unwrap();
    let md = app_lib::decision_council::render::markdown(&payload);

    assert!(md.contains("历史抉择镜鉴"));
    assert!(md.contains("治世不一道，便國不法古。"));
    assert!(md.contains("已核验原文"));
    assert!(md.contains("不是现代事实验证"));
    // 现代证据状态不受历史章节影响。
    assert!(md.contains("未核验 1 条"));
    // V6.8 第十一章：报告生成即发布，不再挂在「待人工审批」上，
    // 也不得谎称已批准。审计记录（复核结论、质量闸门）照旧保留。
    assert!(!md.contains("DRAFT_PENDING_HUMAN_REVIEW"));
    assert!(!md.contains("已批准"));
    assert!(md.contains("已生成"));
}

#[test]
fn report_has_no_empty_history_chapter_without_cases() {
    let (conn, synth) = seeded_report();
    let payload = app_lib::decision_council::render::report_payload(&conn, "s1", &synth, &[]).unwrap();
    let md = app_lib::decision_council::render::markdown(&payload);
    assert!(!md.contains("历史抉择镜鉴"));
}

#[test]
fn history_module_never_writes_modern_evidence_state() {
    // 静态检查：历史模块不得出现对 dc_evidence 的写操作。
    // 只看**代码行**，忽略注释（注释里会提到这些名字以说明边界）。
    let src = include_str!("../src/decision_council/history_lens/runtime.rs");
    let code: String = src
        .lines()
        .map(|l| l.trim_start())
        .filter(|l| !l.starts_with("//") && !l.starts_with("///"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !code.contains("UPDATE dc_evidence"),
        "历史模块不得修改现代证据核验状态"
    );
    assert!(
        !code.contains("dc_evidence"),
        "历史模块不得直接访问现代证据表"
    );
    assert!(
        !code.contains("SOURCE_CHECKED") && !code.contains("CALC_VERIFIED"),
        "历史模块不得直接改写现代证据核验状态"
    );
    // 历史角色只能写历史案例表的 review_note。
    assert!(
        code.contains("schema::update_review"),
        "审查结论必须走历史案例表的专用写入函数"
    );
}

// ══════════════════════════════════════════════════════════════
// 六、既有七类审批动作不受影响
// ══════════════════════════════════════════════════════════════

/// 七类审批动作：接受 / 拒绝 / 补充信息 / 要求重做 / 暂停 / 恢复 / 终止。
#[test]
fn existing_seven_approval_actions_still_work_with_history_lens() {
    let (conn, synth) = seeded_report();
    // 先放一条历史案例，确认历史表存在也不影响审批动作。
    conn.execute(
        "INSERT INTO dc_hist_cases(case_id,session_id,title,work_title,volume_or_chapter,
            quote_verification_state,created_at,updated_at)
         VALUES('h1','s1','案例','史记','卷068','PENDING',1,1)",
        [],
    )
    .unwrap();

    let actions = [
        ("ACCEPT", "同意"),
        ("REJECT", "不同意"),
        ("REQUEST_INFO", "补充信息"),
        ("REQUEST_REDO", "要求重做"),
        ("PAUSE", "暂停"),
        ("RESUME", "恢复"),
        ("TERMINATE", "终止"),
    ];
    for (i, (action, comment)) in actions.iter().enumerate() {
        conn.execute(
            "INSERT INTO dc_approvals(id,session_id,report_id,action,comment,created_at)
             VALUES(?1,'s1','r1',?2,?3,?4)",
            rusqlite::params![format!("ap{}", i), action, comment, 1],
        )
        .unwrap();
    }

    let payload =
        app_lib::decision_council::render::report_payload(&conn, "s1", &synth, &[]).unwrap();
    let approvals = payload["approvals"].as_array().expect("审批列表");
    assert_eq!(approvals.len(), 7, "七类审批动作必须全部保留");
    for (action, _) in actions.iter() {
        assert!(
            approvals.iter().any(|a| a["action"].as_str() == Some(action)),
            "审批动作 {action} 丢失"
        );
    }
    let md = app_lib::decision_council::render::markdown(&payload);
    // 有审批记录时走审批清单分支，仍不得声称"已批准"；
    // 无审批记录时才出现 DRAFT_PENDING_HUMAN_REVIEW 字样。
    assert!(md.contains("审批"));
    assert!(!md.contains("已批准"));
    assert_eq!(
        payload["status"].as_str().unwrap(),
        "DRAFT_PENDING_HUMAN_REVIEW",
        "历史镜鉴不得改变报告的审批状态"
    );
}

// ══════════════════════════════════════════════════════════════
// 七、迁移幂等性与缓存可清除
// ══════════════════════════════════════════════════════════════

#[test]
fn history_migration_is_idempotent_and_creates_all_tables() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    store::migrate(&conn).unwrap();
    store::migrate(&conn).unwrap();
    store::migrate(&conn).unwrap();
    for table in [
        "dc_hist_lens_state",
        "dc_hist_cases",
        "dc_hist_fetch_cache",
        "dc_hist_verifications",
    ] {
        let n: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
                [table],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1, "缺少历史表：{table}");
    }
}

#[test]
fn fetch_cache_can_be_cleared() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    store::migrate(&conn).unwrap();
    store::cache_put(
        &conn,
        "k1",
        "s1",
        "ctext",
        "https://ctext.org/x",
        "n1",
        "标题",
        "片段",
        "h1",
        "c1",
        200,
    )
    .unwrap();
    assert!(store::cache_get(&conn, "k1").is_some());
    let removed = store::clear_fetch_cache(&conn, Some("s1")).unwrap();
    assert!(removed >= 1);
    assert!(store::cache_get(&conn, "k1").is_none());
}

// ══════════════════════════════════════════════════════════════
// 八、报告章节渲染的独立断言
// ══════════════════════════════════════════════════════════════

#[test]
fn report_chapter_renders_missing_core_fields_as_missing() {
    let md = report::render_markdown(&[json!({
        "case_id": "h1",
        "title": "案例",
        "work_title": "史记",
        "volume_or_chapter": "卷068",
        "quote_verification_state": "PENDING",
    })]);
    assert!(md.contains("相似机制**：（缺失"));
    assert!(md.contains("关键差异**：（缺失"));
    assert!(md.contains("可迁移启发**：（缺失"));
    assert!(md.contains("风险与不可套用之处**：（缺失"));
    assert!(!md.contains("已核验原文"));
}

#[test]
fn prompt_requires_separating_five_information_kinds() {
    let p = prompt::HISTORIAN_SYSTEM_PROMPT;
    for kind in [
        "SOURCE_TEXT",
        "INTERPRETATION",
        "COUNTERFACTUAL",
        "MODERN_ADVICE",
        "UNVERIFIED_CANDIDATE",
    ] {
        assert!(p.contains(kind), "系统提示词必须声明信息分类 {kind}");
    }
    // 必须写明历史类比不构成现代事实验证。
    assert!(
        p.contains("现代") || p.contains("事实"),
        "系统提示词必须声明与现代事实的关系"
    );
}
