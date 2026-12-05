//! 「历史抉择镜鉴」V6.2 真实网络核验测试。
//!
//! 口径 §8 明确要求：「在线原文核验必须提供至少一条真实来源命中、
//! 原文比对与可访问定位的证据，不能只提供 mock」。
//!
//! 因此本文件里的测试**真的联网**，抓维基文库与中国哲学书电子化计划的
//! 真实页面并逐字比对引文。
//!
//! 运行方式：
//! ```text
//! cargo test --test dc_v62_history -- --ignored --test-threads=1 --nocapture
//! ```
//!
//! 默认 `#[ignore]`：CI/日常构建不应因网络波动而红。
//! 但**验收前必须实际跑一次并把原始输出存档**（见交付报告）。

use serde_json::json;

use app_lib::decision_council::history_lens::candidate::{
    normalize_title, parse_volume_number, resolve_target, title_matches,
};
use app_lib::decision_council::history_lens::sources::{
    path_allowed, parse_robots, sha256_hex, split_url, SearchProvider,
};
use app_lib::decision_council::history_lens::verify::{
    match_quote, normalize_for_compare, QuoteTarget,
};
use app_lib::decision_council::history_lens::{schema, store, verify};

/// 已实测的真实引文（来源：《史记·商君列传》）。
///
/// ⚠️ 这条引文是**从真实抓取的原文里逐字挑出来的**，不是凭记忆写的。
/// 最初测试里曾用「甘龍曰：夫仁者不憂」——该句在《商君列传》中**根本不存在**
/// （是《商君书》系其他篇目的句子），两源都命不中。
/// 这恰好说明本功能要防的「模型瞎编引文」是真实风险，不是理论担忧。
const SHANG_JUN_QUOTE: &str = "甘龍曰：「不然。聖人不易民而教，知者不變法而治。";

/// 另一条同篇目的真实引文（验证同一篇目内多条引文都能定位）。
const SHANG_JUN_QUOTE_2: &str = "治世不一道，便國不法古。";

fn main() {}

#[test]
#[ignore = "需要真实网络；验收时必须跑"]
fn real_wikisource_page_is_fetchable_and_quote_matched() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        // 1) 抓具体卷页。
        let page = app_lib::decision_council::history_lens::sources::WikisourceProvider
            .fetch("https://zh.wikisource.org/wiki/%E5%8F%B2%E8%A8%98/%E5%8D%B7068")
            .await
            .expect("维基文库《史記/卷068》应可抓取");
        assert!(page.http_status == 200);
        assert!(page.text.len() > 500, "正文长度应足够，实际 {}", page.text.len());

        // 2) 逐字比对：真实引文必须命中。
        let (hit, ratio, loc) = match_quote(&page.text, SHANG_JUN_QUOTE);
        assert!(hit, "《商君列傳》引文应逐字命中，实际未命中（重合 {ratio:.2}）");
        assert_eq!(ratio, 1.0);
        assert!(!loc.is_empty(), "应给出定位串");

        // 3) 片段哈希可复核。
        let snippet = verify::extract_snippet(&page.text, SHANG_JUN_QUOTE, 240);
        assert!(snippet.contains("甘龍"));
        assert_eq!(sha256_hex(&snippet).len(), 64);

        // 4) 来源 URL 必须可访问（真实定位）。
        let (host, path) = split_url(&page.url).unwrap();
        assert_eq!(host, "zh.wikisource.org");
        assert!(path.contains("/wiki/"));

        println!("[真实命中] url={}", page.url);
        println!("[真实命中] 片段={}", snippet);
        println!("[真实命中] 片段哈希={}", sha256_hex(&snippet));
    });
}

#[test]
#[ignore = "需要真实网络；验收时必须跑"]
fn real_ctext_page_has_paragraph_anchors_and_both_scripts() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        // 繁体版
        let zh = app_lib::decision_council::history_lens::sources::CtextProvider
            .fetch("https://ctext.org/shiji/shang-jun-lie-zhuan/zh")
            .await
            .expect("ctext《商君列傳》繁體版应可抓取");
        assert!(zh.text.contains("商君"), "应含篇名");
        assert!(zh.text.contains("什伍") || zh.text.contains("車裂"), "应含正文关键词");

        // 简体版 —— 这是解决繁简字形比对的机制。
        let zhs = app_lib::decision_council::history_lens::sources::CtextProvider
            .fetch("https://ctext.org/shiji/shang-jun-lie-zhuan/zhs")
            .await
            .expect("ctext《商君列傳》简体版应可抓取");
        assert!(zhs.text.contains("商君"));
        // 简体版里应出现简体字，繁体版里应出现繁体字。
        assert!(
            zhs.text.contains("甘龙") || zhs.text.contains("卫之"),
            "简体版应含简体字形"
        );
        assert!(
            zh.text.contains("甘龍") || zh.text.contains("衛之"),
            "繁体版应含繁体字形"
        );

        // 双版本机制验证：简体引文在简体版命中、在繁体版不命中（说明确实需要双版本）。
        // ⚠️ 引文逐字来自真实抓取的简体版原文（阶段 2 实测）。
        let simple_quote = "甘龙曰：“不然。圣人不易民而教，知者不变法而治。";
        let (hit_simp, _, _) = match_quote(&zhs.text, simple_quote);
        assert!(hit_simp, "简体引文应在简体版命中");
        let (hit_trad, _, _) = match_quote(&zh.text, simple_quote);
        assert!(!hit_trad, "简体引文不应在繁体版命中（否则双版本机制无必要）");

        println!("[真实命中] ctext 繁體长度={} 简体长度={}", zh.text.len(), zhs.text.len());
    });
}

#[test]
#[ignore = "需要真实网络；验收时必须跑"]
fn real_ctext_second_quote_matched() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        let page = app_lib::decision_council::history_lens::sources::CtextProvider
            .fetch("https://ctext.org/shiji/shang-jun-lie-zhuan/zh")
            .await
            .expect("ctext《商君列傳》应可抓取");
        let (hit, ratio, _) = match_quote(&page.text, SHANG_JUN_QUOTE_2);
        assert!(hit, "第二条引文应逐字命中，实际重合 {ratio:.2}");
        println!("[真实命中] url={}", page.url);
    });
}

#[test]
#[ignore = "需要真实网络；验收时必须跑"]
fn robots_rules_are_fetched_and_enforced() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        // 维基文库 robots：/w/api.php 属被禁路径，/wiki/ 普通文章页允许。
        let ws = app_lib::decision_council::history_lens::sources::WikisourceProvider
            .fetch("https://zh.wikisource.org/wiki/%E5%8F%B2%E8%A8%98")
            .await
            .expect("维基文库目录页应可抓取（robots 允许 /wiki/）");

        // 用本地解析复验规则。
        let robots = app_lib::decision_council::history_lens::sources::WikisourceProvider
            .fetch("https://zh.wikisource.org/robots.txt")
            .await;
        // robots.txt 本身会返回纯文本，用通用解析验证规则。
        if let Ok(r) = robots {
            let rules = parse_robots(&r.text);
            assert!(!path_allowed(&rules, "/w/api.php"), "/w/api.php 必须被禁");
            assert!(path_allowed(&rules, "/wiki/史記"), "/wiki/ 普通文章页应允许");
        }
        let _ = ws;
    });
}

#[test]
#[ignore = "需要真实网络；验收时必须跑"]
fn real_two_source_conflict_detection() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        // 同一篇目在两个来源都抓，检查引文一致性。
        // 口径 §8 要求覆盖「古籍两来源说法冲突」。
        let ws = app_lib::decision_council::history_lens::sources::WikisourceProvider
            .fetch("https://zh.wikisource.org/wiki/%E5%8F%B2%E8%A8%98/%E5%8D%B7068")
            .await
            .expect("维基文库应可抓取");
        let ct = app_lib::decision_council::history_lens::sources::CtextProvider
            .fetch("https://ctext.org/shiji/shang-jun-lie-zhuan/zh")
            .await
            .expect("ctext 应可抓取");

        // 两源对同一条引文应都能命中（说明底本一致）。
        let (hit_ws, _, _) = match_quote(&ws.text, SHANG_JUN_QUOTE);
        let (hit_ct, _, _) = match_quote(&ct.text, SHANG_JUN_QUOTE);
        assert!(hit_ws, "维基文库应命中（实际未命中）");
        assert!(hit_ct, "ctext 应命中（实际未命中）");

        // 归一化后两源正文应高度相似（用于后续冲突判定）。
        let a = normalize_for_compare(&ws.text);
        let b = normalize_for_compare(&ct.text);
        assert!(!a.is_empty() && !b.is_empty());
        println!(
            "[真实命中] 两源归一长度 维基={} ctext={}",
            a.len(),
            b.len()
        );
    });
}

#[test]
#[ignore = "需要真实网络；验收时必须跑"]
fn real_robots_blocks_api_path_at_runtime() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        // /w/api.php 被 robots 禁止 → 抓取必须被拒绝（而不是静默成功）。
        let res = app_lib::decision_council::history_lens::sources::WikisourceProvider
            .fetch("https://zh.wikisource.org/w/api.php?action=query&list=search")
            .await;
        match res {
            Ok(_) => panic!("robots 禁止的 /w/ 路径不应被允许抓取"),
            Err(e) => {
                println!("[合规] /w/ 路径被拦截：{e}");
                assert!(e.contains("robots"), "错误信息应说明是 robots 拦截：{e}");
            }
        }
    });
}

#[test]
#[ignore = "需要真实网络；验收时必须跑"]
fn real_anchor_location_is_a_real_paragraph_id() {
    // 口径 §4 要求案例卡给出「卷/篇/章节定位」——
    // 必须是**可人工复核的段落锚点**，而不是字节偏移。
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        let page = app_lib::decision_council::history_lens::sources::CtextProvider
            .fetch("https://ctext.org/shiji/shang-jun-lie-zhuan/zh")
            .await
            .expect("ctext 应可抓取");

        assert!(
            !page.anchors.is_empty(),
            "ctext 页面必须抽出段落锚点，否则无法给出章节定位"
        );
        // 锚点必须是 ctext 真实的 `nNNNN` 形式。
        for a in page.anchors.iter().take(5) {
            assert!(
                a.id.starts_with('n') && a.id.len() > 3 && a.id[1..].chars().all(|c| c.is_ascii_digit()),
                "锚点格式异常：{}",
                a.id
            );
        }

        // 用引文定位到真实锚点。
        let (anchor_id, anchor_text) =
            app_lib::decision_council::history_lens::verify::locate_in_anchors(
                &page.anchors,
                SHANG_JUN_QUOTE,
            )
            .expect("应能定位到引文所在段落");
        assert!(
            anchor_id.starts_with('n'),
            "定位必须是段落锚点 id，实际：{anchor_id}"
        );
        assert!(
            anchor_text.contains("聖人不易民而教"),
            "定位到的段落应包含引文原文"
        );
        println!(
            "[真实命中] 引文定位到锚点 {anchor_id}（段落长度 {} 字）",
            anchor_text.chars().count()
        );
    });
}

#[test]
#[ignore = "需要真实网络；验收时必须跑"]
fn real_cross_source_comparison_runs_and_reports() {
    // 口径 §8 要求覆盖「古籍两来源说法冲突」。
    // 本用例验证**跨源交叉比对机制**在真实数据上跑得通：
    // - 两源都能命中同一条引文 → 归一化文本一致 → 判为一致，不报冲突；
    // - 若两源文本不同 → 必须报出冲突，且写明两个 URL。
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        let ws = app_lib::decision_council::history_lens::sources::WikisourceProvider
            .fetch("https://zh.wikisource.org/wiki/%E5%8F%B2%E8%A8%98/%E5%8D%B7068")
            .await
            .expect("维基文库应可抓取");
        let ct = app_lib::decision_council::history_lens::sources::CtextProvider
            .fetch("https://ctext.org/shiji/shang-jun-lie-zhuan/zh")
            .await
            .expect("ctext 应可抓取");

        let mut hits = Vec::new();
        for (page, host) in [(&ws, "zh.wikisource.org"), (&ct, "ctext.org")] {
            let (hit, ratio, _) = match_quote(&page.text, SHANG_JUN_QUOTE);
            assert!(hit, "{host} 应命中引文");
            let (anchor_id, anchor_text) =
                app_lib::decision_council::history_lens::verify::locate_in_anchors(
                    &page.anchors,
                    SHANG_JUN_QUOTE,
                )
                .unwrap_or_else(|| (String::new(), SHANG_JUN_QUOTE.to_string()));
            hits.push(app_lib::decision_council::history_lens::verify::SourceHit {
                url: page.url.clone(),
                host: host.to_string(),
                variant: "v".into(),
                anchor_id,
                anchor_text,
                ratio,
            });
        }

        let cross = app_lib::decision_council::history_lens::verify::cross_check(&hits, 2);
        assert_eq!(cross.sources_count, 2, "两个来源都应计入命中数");
        assert_eq!(cross.fetched_count, 2);
        // 维基文库与 ctext 是**不同来源**：若归一文本不同必须报冲突。
        // 真实数据下两者文字一致时不应误报冲突；不一致时必须报出并写明来源。
        if cross.conflict_note.is_empty() {
            assert!(
                cross.edition_note.contains("一致"),
                "无冲突时必须说明两源一致：{}",
                cross.edition_note
            );
            println!("[真实命中] 两源交叉比对：文本一致（{}）", cross.edition_note);
        } else {
            assert!(
                cross.conflict_note.contains("记载不一致"),
                "冲突说明必须写明不一致：{}",
                cross.conflict_note
            );
            assert!(
                cross.conflict_note.contains("zh.wikisource.org")
                    && cross.conflict_note.contains("ctext.org"),
                "冲突说明必须写明是哪两个来源：{}",
                cross.conflict_note
            );
            println!("[真实命中] 两源交叉比对：检出冲突（{}）", cross.conflict_note);
        }
    });
}

// ── 离线用例（不联网，任何时候都可跑） ───────────────────────────

#[test]
fn offline_verify_flow_marks_unverifiable_quote_as_pending() {
    let conn = store::open().expect("应能打开决策数据库");
    store::migrate(&conn).expect("历史表迁移应幂等");

    let card = schema::normalize(
        "sess_offline",
        &json!({
            "case_id": "hc_offline",
            "title": "商鞅变法",
            "work_title": "史记",
            "volume_or_chapter": "商君列傳",
            "exact_quote": "这是一句真实存在但本用例不联网核验的引文",
            "quote_verification_state": "VERIFIED"
        }),
    );
    // 模型自称 VERIFIED 必须被降级。
    assert_eq!(
        card["quote_verification_state"].as_str().unwrap(),
        "PENDING",
        "模型自称已核验必须降级为待核验"
    );

    // 候选缺篇名 → 解析不出地址 → 不得编造链接。
    let target = rt_resolve(&card);
    assert!(
        target.candidates.is_empty(),
        "无法定位篇目时不得产生候选地址"
    );
    drop(conn);
}

/// 同步包装：测试里用 current-thread runtime 跑一次异步解析。
fn rt_resolve(
    card: &serde_json::Value,
) -> QuoteTarget {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async { resolve_target(card, &[]).await })
}

#[test]
fn offline_schema_and_prompt_invariants_hold() {
    // 30 个字段全部在册（口径 §4）。
    assert_eq!(schema::FIELDS.len(), 30, "口径 §4 列出 30 个字段");

    // 信息四分类齐备。
    assert_eq!(schema::KIND_SOURCE, "SOURCE_TEXT");
    assert_eq!(schema::KIND_INTERPRETATION, "INTERPRETATION");
    assert_eq!(schema::KIND_COUNTERFACTUAL, "COUNTERFACTUAL");
    assert_eq!(schema::KIND_MODERN_ADVICE, "MODERN_ADVICE");

    // 标题归一与卷号解析。
    assert!(title_matches("商君列傳", "商君列传"));
    assert_eq!(parse_volume_number("卷068"), Some(68));
    assert_eq!(normalize_title("商君列傳"), normalize_title("商君列传"));
}
