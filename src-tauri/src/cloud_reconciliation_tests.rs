use super::*;

#[tokio::test] async fn bank_retries_literal_dataset_placeholder_without_accepting_it(){
    use crate::ai_batch::test_http;use serde_json::{json,Value};
    let mut s=session();let book=s.book.len();let bank=s.bank.len();
    let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();let address=listener.local_addr().unwrap();
    let server=std::thread::spawn(move||{
        for attempt in 0..2 {
            let (mut stream,_)=listener.accept().unwrap();let body=test_http::read(&mut stream);
            let template:Value=serde_json::from_str(body["messages"][2]["content"].as_str().unwrap()).unwrap();assert_eq!(template["response_template"]["dataset_id"],"fingerprint");
            if attempt==1{assert!(body["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().contains("fingerprint"));}
            test_http::write(&mut stream,json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":json!({"dataset_id":if attempt==0{"原样回传"}else{"fingerprint"},"book_count":book,"bank_count":bank,"matches":[],"flagged_local_match_ids":[],"parse_findings":[],"issues":[]}).to_string()}}]}));
        }
    });
    let config=deepseek_client::AIConfig{provider:"mock".into(),api_key:"identity-repair".into(),base_url:format!("http://{address}"),model:"mock".into()};
    let payload=build_payload(&s,&[]);let result=review_tools::request(&config,&mut s,payload,|_|{}).await.unwrap();server.join().unwrap();
    assert_eq!(result.dataset_id,"fingerprint");assert!(s.tool_audit.iter().any(|a|a["name"]=="rejected_final"));assert_eq!(s.sent_book,book);assert_eq!(s.sent_bank,bank);
}

#[tokio::test] async fn bank_chunks_preserve_cross_boundary_match_and_partial_completion(){
    use crate::ai_batch::test_http;
    for fail_later in [false,true]{
        let mut s=session();s.book=vec![source("B1",10000)];s.bank=(0..610).map(|i|source(&format!("F{i}"),777777)).collect();
        let mut last=source("KLAST",10000);last.date="2026-06-01".into();s.bank.push(last);
        let before=serde_json::to_value((&s.book,&s.bank)).unwrap();
        let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();listener.set_nonblocking(true).unwrap();let address=listener.local_addr().unwrap();
        let done=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));let stop=done.clone();
        let server=std::thread::spawn(move||{let mut requests=0;let mut coverage=HashSet::new();while !stop.load(std::sync::atomic::Ordering::Relaxed){
            let (mut stream,_)=match listener.accept(){Ok(s)=>s,Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>{std::thread::sleep(std::time::Duration::from_millis(5));continue;},Err(e)=>panic!("{e}")};
            let body=test_http::read(&mut stream);let p:serde_json::Value=serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
            assert!(p.to_string().len()<=160000);assert!(p["scope_ids"].as_array().unwrap().len()<=500);
            assert!(p.get("text_dictionary").is_none());
            for row in p["book"].as_array().unwrap().iter().chain(p["bank"].as_array().unwrap()) {
                assert!(row["date"].as_str().unwrap().starts_with("2026-"));
                assert!(row["original_summary"].is_string());assert!(row["amount_cents"].is_i64());
            }
            for id in p["scope_ids"].as_array().unwrap(){coverage.insert(id.as_str().unwrap().to_string());}
            if requests==0{assert!(!p["scope_ids"].as_array().unwrap().contains(&serde_json::json!("KLAST")));}
            let response=if fail_later&&requests>0{serde_json::json!({"error":{"message":"simulated unavailable"}})}else{
                serde_json::json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":serde_json::json!({"dataset_id":"fingerprint","book_count":1,"bank_count":611,"matches":[{"book_ids":["B1"],"bank_ids":["KLAST"],"confidence":0.99,"reason":"相同项目跨片跨月精确相等"}],"flagged_local_match_ids":[],"parse_findings":[],"issues":[]}).to_string()}}]})
            };requests+=1;test_http::write(&mut stream,response);
        }coverage});
        let config=deepseek_client::AIConfig{provider:"mock".into(),api_key:format!("synthetic-{fail_later}"),base_url:format!("http://{address}"),model:"mock".into()};
        let p=build_payload(&s,&[]);let result=review_tools::request(&config,&mut s,p,|_|{}).await;
        done.store(true,std::sync::atomic::Ordering::Relaxed);let coverage=server.join().unwrap();let r=result.unwrap();assert_eq!(r.matches.len(),1);assert_eq!(r.matches[0].bank_ids,vec!["KLAST"]);
        assert_eq!(s.tool_audit.last().unwrap()["complete"],!fail_later);
        if fail_later{assert!(s.sent_book+s.sent_bank<612);}else{assert_eq!(s.sent_book+s.sent_bank,612);assert_eq!(coverage.len(),612);}
        assert_eq!(before,serde_json::to_value((&s.book,&s.bank)).unwrap());
    }
}

fn source(id: &str, cents: i64) -> SourceRecord {
    SourceRecord {
        id: id.into(),
        date: "2026-09-22".into(),
        cents,
        direction: "out".into(),
        summary: "支付南通师专7月材料费".into(),
        voucher: "记-5172".into(),
        counterparty: "材料供应有限公司".into(),
        source: None,
    }
}
fn session() -> Session {
    let book = vec![source("B1", 10000), source("B2", 3000), source("B3", 4000)];
    let bank = vec![source("K1", 6000), source("K2", 4000), source("K3", 7000)];
    let baseline = MatchResult {
        engine_version: 2,
        summary: recon::MatchSummary {
            total_book: 3,
            total_bank: 3,
            matched_count: 0,
            unmatched_book: 3,
            unmatched_bank: 3,
            match_rate: 0.0,
        },
        matched: vec![],
        unmatched_book: book.iter().map(SourceRecord::ui).collect(),
        unmatched_bank: bank.iter().map(SourceRecord::ui).collect(),
        same_amount_groups: vec![],
        refund_alerts: vec![],
        cross_period_alerts: vec![],
        split_candidates: vec![],
    };
    Session {
        id: "test-session".into(),
        dataset_id: "fingerprint".into(),
        scope: "account".into(),
        created_at: "2026-10-07".into(),
        book,
        bank,
        baseline,
        local_pairs: vec![],
        decisions: vec![],
        flagged_local: vec![],
        issues: vec![],
        status: "prepared".into(),
        error: None,
        provider: "test".into(),
        model: "test".into(),
        date_tolerance: 30,
        sent_book: 0,
        sent_bank: 0,
        originals: vec![],
        parser_errors: vec![],
        parse_findings: vec![],
        tool_audit: vec![],
        confirmed_local: vec![],
    }
}
fn proposal(b: &[&str], k: &[&str], confidence: f64) -> Proposal {
    Proposal {
        book_ids: b.iter().map(|v| v.to_string()).collect(),
        bank_ids: k.iter().map(|v| v.to_string()).collect(),
        confidence,
        reason: "双方材料款，金额及主体依据一致".into(),
        aliases: vec![],
    }
}
fn response(s: &Session, matches: Vec<Proposal>) -> CloudResponse {
    CloudResponse {
        dataset_id: s.dataset_id.clone(),
        book_count: s.book.len(),
        bank_count: s.bank.len(),
        matches,
        flagged_local_match_ids: vec![],
        issues: vec![],
        parse_findings: vec![],
    }
}

fn alias() -> alias_learning::AliasInput {
    alias_learning::AliasInput {
        full_name: "安徽工业大学".into(),
        alias: "安工大".into(),
        kind: "party_alias".into(),
    }
}
fn alias_session(id: &str, dataset: &str) -> Session {
    let mut s = session();
    s.id = id.into();
    s.dataset_id = dataset.into();
    for r in s.book.iter_mut().chain(&mut s.bank) {
        r.counterparty = "安徽工业大学".into();
        r.summary = "安工大食堂项目材料费".into();
    }
    if ["month2", "b", "c"].contains(&dataset) {
        for r in s.book.iter_mut().chain(&mut s.bank) {
            r.date = if dataset == "c" {
                "2026-09-24"
            } else {
                "2026-09-23"
            }
            .into();
        }
    }
    let mut p = proposal(&["B1"], &["K1", "K2"], 0.8);
    p.aliases = vec![alias()];
    let r = response(&s, vec![p]);
    apply_response(&mut s, r).unwrap();
    s
}
#[test]
fn alias_requires_two_independent_confirmations_replays_and_undo_disables() {
    let mut c = Connection::open_in_memory().unwrap();
    init_store(&c).unwrap();
    let a = alias_session("a", "month1");
    save_session(&c, &a).unwrap();
    update_decision(&mut c, "a", "C0001", "confirm").unwrap();
    let r = rules(&c).unwrap();
    assert_eq!(r[0].full_name, "安徽工业大学");
    assert_eq!(r[0].replay_passes, 1);
    assert!(!r[0].enabled);
    let duplicate = alias_session("repeat", "month1");
    save_session(&c, &duplicate).unwrap();
    update_decision(&mut c, "repeat", "C0001", "confirm").unwrap();
    assert_eq!(rules(&c).unwrap()[0].replay_passes, 1);
    let resaved = alias_session("resaved", "different-file-fingerprint");
    save_session(&c, &resaved).unwrap();
    update_decision(&mut c, "resaved", "C0001", "confirm").unwrap();
    assert_eq!(rules(&c).unwrap()[0].replay_passes, 1);
    let mut b = alias_session("b", "month2");
    b.book[0].date = "2026-11-01".into();
    save_session(&c, &b).unwrap();
    update_decision(&mut c, "b", "C0001", "confirm").unwrap();
    let r = rules(&c).unwrap();
    assert_eq!(r[0].replay_passes, 2);
    assert!(r[0].enabled);
    assert_eq!(
        build_payload(&b, &r)["confirmed_rules"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let mut other = b.clone();
    other.scope = "另一企业".into();
    assert!(build_payload(&other, &r)["confirmed_rules"]
        .as_array()
        .unwrap()
        .is_empty());
    update_decision(&mut c, "b", "C0001", "undo").unwrap();
    assert!(!rules(&c).unwrap()[0].enabled);
}
#[test]
fn one_manual_confirmation_teaches_scoped_local_alias_then_undo_removes_it(){
    let mut c=Connection::open_in_memory().unwrap();init_store(&c).unwrap();
    let mut s=alias_session("one","month1");s.decisions[0].proposal.aliases.clear();
    save_session(&c,&s).unwrap();update_decision(&mut c,"one","C0001","confirm").unwrap();
    let rules=alias_learning::replay(&c).unwrap();
    let alias=rules.iter().find(|r|r.alias=="安工大"&&r.full_name=="安徽工业大学").unwrap();
    assert!(alias.narrow_enabled);assert!(!alias.enabled);
    update_decision(&mut c,"one","C0001","undo").unwrap();
    assert!(alias_learning::replay(&c).unwrap().iter().all(|r|!r.narrow_enabled));
}
#[test]
fn alias_conflict_and_explicit_disable_are_not_overridden() {
    let mut c = Connection::open_in_memory().unwrap();
    init_store(&c).unwrap();
    for (id, full) in [
        ("a", "安徽工业大学"),
        ("b", "安徽工业大学"),
        ("c", "安徽工程大学"),
    ] {
        let mut s = alias_session(id, id);
        for row in s.book.iter_mut().chain(&mut s.bank) {
            row.counterparty = full.into()
        }
        s.decisions[0].proposal.aliases.clear();
        save_session(&c, &s).unwrap();
        update_decision(&mut c, id, "C0001", "confirm").unwrap();
    }
    let s = load_session(&c, "a").unwrap();
    alias_learning::save_candidate(&c, &s, &s.decisions[0], &alias()).unwrap();
    let r = alias_learning::replay(&c).unwrap();
    let original=r.iter().find(|rule|rule.full_name=="安徽工业大学").unwrap();
    assert_eq!(original.replay_conflicts, 1);
    assert!(!original.enabled);
    update_decision(&mut c, "c", "C0001", "undo").unwrap();
    let mut r = rules(&c).unwrap().into_iter().find(|rule|rule.full_name=="安徽工业大学").unwrap();
    assert!(r.enabled);
    r.user_disabled = true;
    save_rule(&c, &r).unwrap();
    assert!(!alias_learning::replay(&c).unwrap()[0].enabled);
}
#[test]
fn fabricated_alias_and_summary_only_name_are_rejected() {
    let mut s = alias_session("a", "a");
    s.decisions[0].status = "confirmed".into();
    let mut a = alias();
    a.alias = "安理工".into();
    assert!(alias_learning::candidate(&s, &s.decisions[0], &a).is_err());
    for r in s.bank.iter_mut().chain(&mut s.book) {
        r.counterparty.clear()
    }
    assert!(alias_learning::candidate(&s, &s.decisions[0], &alias()).is_err());
}
#[test]
fn tools_compute_splits_and_cannot_mutate_or_read_external_files() {
    let mut s = session();
    s.book[0].date = "2026-11-01".into();
    let before = serde_json::to_string(&s).unwrap();
    let result = review_tools::run(
        &s,
        "find_combinations",
        &serde_json::json!({"target_id":"B1"}),
    )
    .unwrap();
    assert!(result["matches"]
        .as_array()
        .unwrap()
        .iter()
        .any(|g| g["bank_ids"] == serde_json::json!(["K1", "K2"])));
    let valid = review_tools::run(
        &s,
        "check_match",
        &serde_json::json!({"book_ids":["B1"],"bank_ids":["K1","K2"]}),
    )
    .unwrap();
    assert_eq!(valid["valid"], true);
    let bad = review_tools::run(
        &s,
        "check_match",
        &serde_json::json!({"book_ids":["B1"],"bank_ids":["K1","K1"]}),
    )
    .unwrap();
    assert_eq!(bad["valid"], false);
    assert!(review_tools::run(&s, "exec", &serde_json::json!({"path":"C:/secret"})).is_err());
    assert_eq!(before, serde_json::to_string(&s).unwrap());
}
fn add_originals(s: &mut Session) {
    use recon::source_workbook::SheetSnapshot;
    s.originals = (0..2)
        .map(|i| WorkbookSnapshot {
            filename: format!("synthetic{i}.xlsx"),
            sha256: "test".into(),
            sheets: vec![SheetSnapshot {
                name: "流水".into(),
                row_start: 3,
                column_start: 2,
                rows: vec![
                    vec!["交易日期".into(), "交易金额".into()],
                    vec!["20260922".into(), "-100".into()],
                ],
            }],
        })
        .collect();
}
#[test]
fn row_findings_do_not_flag_unrelated_local_matches() {
    let mut s=session();add_originals(&mut s);
    s.book[0].source=Some(RowEvidence{sheet:"流水".into(),row:4,column_start:2,headers:vec![],cells:vec![],direction_basis:"贷方".into()});
    s.local_pairs=vec![LocalPair{id:"L1".into(),book_ids:vec!["B1".into()],bank_ids:vec!["K1".into(),"K2".into()]},LocalPair{id:"L2".into(),book_ids:vec!["B2".into(),"B3".into()],bank_ids:vec!["K3".into()]}];
    let mut r=response(&s,vec![]);
    r.parse_findings.push(ParseFinding{side:"book".into(),sheet:"流水".into(),row:4,reason:"该行待核实".into()});
    apply_response(&mut s,r).unwrap();assert_eq!(s.flagged_local,vec!["L1"]);
    s.parser_errors.push("全表解析失败".into());
    let r=response(&s,vec![]);apply_response(&mut s,r).unwrap();assert_eq!(s.flagged_local,vec!["L1","L2"]);
}
#[test]
fn raw_coordinates_and_parse_findings_block_confirmation() {
    let mut s = session();
    add_originals(&mut s);
    let raw = review_tools::run(
        &s,
        "read_source_rows",
        &serde_json::json!({"side":"bank","sheet":"流水","start_row":4,"count":5}),
    )
    .unwrap();
    assert_eq!(raw["rows"][0]["row"], 4);
    assert_eq!(raw["column_start"], 2);
    let mut r = response(&s, vec![proposal(&["B1"], &["K1", "K2"], 0.99)]);
    r.parse_findings = vec![ParseFinding {
        side: "bank".into(),
        sheet: "流水".into(),
        row: 4,
        reason: "疑似漏行".into(),
    }];
    apply_response(&mut s, r).unwrap();
    assert_eq!(s.decisions[0].status, "pending");
    let mut c = Connection::open_in_memory().unwrap();
    init_store(&c).unwrap();
    save_session(&c, &s).unwrap();
    assert!(update_decision(&mut c, &s.id, "C0001", "confirm").is_err());
    let mut r = response(&s, vec![]);
    r.parse_findings = vec![ParseFinding {
        side: "bank".into(),
        sheet: "不存在".into(),
        row: 999,
        reason: "猜测".into(),
    }];
    assert!(apply_response(&mut s, r).is_err());
}
#[test]
fn old_session_and_rules_deserialize_without_claiming_alias_validation() {
    let mut raw = serde_json::to_value(session()).unwrap();
    for key in ["originals", "parser_errors", "parse_findings", "tool_audit"] {
        raw.as_object_mut().unwrap().remove(key);
    }
    let s: Session = serde_json::from_value(raw).unwrap();
    assert!(s.originals.is_empty());
    let r:LearnedRule=serde_json::from_value(serde_json::json!({"id":"old","scope":"account","direction":"out","book_summary":"支付旧摘要","bank_parties":["旧公司"],"source_session":"x","source_match":"y","enabled":true,"version":1})).unwrap();
    assert!(!alias_learning::relevant(&r, &s));
}
#[test]
fn independent_source_audit_finds_unparsed_rows() {
    let mut s = session();
    add_originals(&mut s);
    let findings = review_tools::audit_coverage(&s.originals, &[], &[]);
    assert_eq!(findings.len(), 2);
    assert!(findings.iter().all(|f| f.row == 4));
    s.book[0].source = Some(RowEvidence {
        sheet: "流水".into(),
        row: 4,
        column_start: 2,
        headers: vec![],
        cells: vec![],
        direction_basis: "test".into(),
    });
    assert_eq!(
        review_tools::audit_coverage(&s.originals, &s.book, &[]).len(),
        1
    );
}
#[test]
fn confirmed_local_matches_can_teach_alias_without_changing_reconciliation() {
    let mut s = alias_session("local", "local");
    s.decisions.clear();
    s.book.truncate(1);
    s.book[0].cents = 6000;
    s.bank.truncate(1);
    s.local_pairs = vec![LocalPair {
        id: "L1".into(),
        book_ids: vec!["B1".into()],
        bank_ids: vec!["K1".into()],
    }];
    let mut c = Connection::open_in_memory().unwrap();
    init_store(&c).unwrap();
    save_session(&c, &s).unwrap();
    update_decision(&mut c, &s.id, "L1", "confirm_local").unwrap();
    let s = load_session(&c, &s.id).unwrap();
    assert!(s.flagged_local.is_empty());
    assert!(s.decisions.is_empty());
    assert_eq!(s.confirmed_local.len(), 1);
    alias_learning::save_candidate(&c, &s, &s.confirmed_local[0], &alias()).unwrap();
    assert_eq!(alias_learning::replay(&c).unwrap()[0].replay_passes, 1);
    update_decision(&mut c, &s.id, "L1", "forget_local").unwrap();
    assert_eq!(rules(&c).unwrap()[0].replay_passes, 0);
}
#[tokio::test]
#[ignore = "configured provider smoke test; synthetic data only, no private files or database writes"]
async fn live_synthetic_tool_review() {
    use recon::source_workbook::SheetSnapshot;
    let mut s = alias_session("synthetic-only", "synthetic-only");
    s.book.truncate(1);
    s.bank.truncate(2);
    s.decisions.clear();
    s.baseline.summary.total_book = 1;
    s.baseline.summary.total_bank = 2;
    s.originals.clear();
    for (side, records) in [&mut s.book, &mut s.bank].into_iter().enumerate() {
        let headers: Vec<String> = if side == 0 {
            vec!["日期", "凭证号", "摘要", "借方", "贷方", "对方户名"]
        } else {
            vec!["交易日期", "凭证号", "摘要", "交易金额", "对方户名"]
        }
        .into_iter()
        .map(str::to_string)
        .collect();
        let mut rows = vec![headers.clone()];
        for (i, r) in records.iter_mut().enumerate() {
            let cells = if side == 0 {
                vec![
                    r.date.clone(),
                    r.voucher.clone(),
                    r.summary.clone(),
                    "0".into(),
                    format!("{:.2}", r.cents as f64 / 100.0),
                    r.counterparty.clone(),
                ]
            } else {
                vec![
                    r.date.clone(),
                    r.voucher.clone(),
                    r.summary.clone(),
                    format!("-{:.2}", r.cents as f64 / 100.0),
                    r.counterparty.clone(),
                ]
            };
            r.source = Some(RowEvidence {
                sheet: "合成测试".into(),
                row: i + 2,
                column_start: 1,
                headers: headers.clone(),
                cells: cells.clone(),
                direction_basis: if side == 0 {
                    "企业贷方=支出"
                } else {
                    "负金额=支出"
                }
                .into(),
            });
            rows.push(cells);
        }
        s.originals.push(WorkbookSnapshot {
            filename: format!("synthetic-{side}.xlsx"),
            sha256: "synthetic-only".into(),
            sheets: vec![SheetSnapshot {
                name: "合成测试".into(),
                row_start: 1,
                column_start: 1,
                rows,
            }],
        });
    }
    let config = deepseek_client::load_ai_config();
    s.provider = config.provider.clone();
    s.model = config.model.clone();
    let payload = build_payload(&s, &[]);
    let r = review_tools::request(&config, &mut s, payload, |m| println!("{m}"))
        .await
        .unwrap();
    apply_response(&mut s, r).unwrap();
    assert!(
        s.parse_findings.is_empty(),
        "synthetic input must remain consistent"
    );
    assert!(s.decisions.iter().any(|d| d.proposal.book_ids == vec!["B1"]
        && d.proposal.bank_ids.len() == 2
        && d.status != "invalid"));
    println!(
        "Synthetic live review: tool_calls={}, groups={}, status={}",
        s.tool_audit.len(),
        s.decisions.len(),
        s.status
    );
    if let Ok(path) = std::env::var("RECON_SYNTHETIC_REPORT") {
        std::fs::write(path, serde_json::to_string_pretty(&envelope(&s)).unwrap()).unwrap();
    }
}
#[test]
fn parser_failure_still_keeps_originals_for_ai_review() {
    let root = std::env::temp_dir().join(format!("review-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    let b = root.join("book.csv");
    let k = root.join("bank.csv");
    std::fs::write(&b, "未知列,交易数额\n20260901,100\n").unwrap();
    std::fs::write(&k, "交易日期,交易金额\n20260901,100\n").unwrap();
    let opts = ReconOptions {
        key_col: None,
        amount_col: None,
        date_col: None,
        tolerance: Some(0.0),
        date_tolerance: Some(3),
    };
    let s = prepare(
        b.to_str().unwrap(),
        k.to_str().unwrap(),
        &opts,
        &deepseek_client::AIConfig::default(),
    )
    .unwrap();
    assert_eq!(s.originals.len(), 2);
    assert_eq!(s.parser_errors.len(), 1);
    assert_eq!(s.bank.len(), 1);
    assert!(s.book.is_empty());
    std::fs::remove_file(b).unwrap();
    std::fs::remove_file(k).unwrap();
    std::fs::remove_dir(root).unwrap();
}
#[tokio::test]
async fn mock_provider_exercises_real_tool_roundtrip_and_returns_ui_evidence() { mock_budget_provider(false).await; }
#[tokio::test]
async fn repeated_bank_queries_trigger_early_finalization() { mock_budget_provider(true).await; }
async fn mock_budget_provider(stalled: bool) {
    use serde_json::json;
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut s = alias_session("mock", "mock");
    s.decisions.clear();
    add_originals(&mut s);
    let mut p = proposal(&["B1"], &["K1", "K2"], 0.95);
    p.aliases = vec![alias()];
    let final_result = serde_json::to_string(&response(&s, vec![p])).unwrap();
    let server = std::thread::spawn(move || {
        for round in 0..if stalled {6} else {24} {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(15)))
                .unwrap();
            let mut bytes = vec![];
            let mut chunk = [0u8; 4096];
            let (end, length) = loop {
                let n = stream.read(&mut chunk).unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&chunk[..n]);
                if let Some(end) = bytes.windows(4).position(|x| x == b"\r\n\r\n") {
                    let h = String::from_utf8_lossy(&bytes[..end]);
                    let length = h
                        .lines()
                        .find_map(|l| {
                            l.to_lowercase()
                                .strip_prefix("content-length:")
                                .map(|s| s.trim().parse::<usize>().unwrap())
                        })
                        .unwrap();
                    break (end + 4, length);
                }
            };
            while bytes.len() < end + length {
                let n = stream.read(&mut chunk).unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&chunk[..n]);
            }
            let request: serde_json::Value =
                serde_json::from_slice(&bytes[end..end + length]).unwrap();
            assert_eq!(request["tools"].as_array().unwrap().len(), 4);
            assert_eq!(request["tool_choice"],if round>=if stalled {5} else {22} {"none"} else {"auto"});
            let body=if round==0 {
                let mut calls=vec![];for (i,side) in ["book","bank"].iter().enumerate(){calls.push(json!({"id":format!("call{i}"),"type":"function","function":{"name":"read_source_rows","arguments":json!({"side":side,"sheet":"流水","start_row":3,"count":2}).to_string()}}));}
                calls.push(json!({"id":"check","type":"function","function":{"name":"check_match","arguments":json!({"book_ids":["B1"],"bank_ids":["K1","K2"]}).to_string()}}));
                json!({"choices":[{"finish_reason":"tool_calls","message":{"role":"assistant","content":null,"tool_calls":calls}}]})
            }else if round<if stalled {5} else {22} {
                json!({"choices":[{"finish_reason":"tool_calls","message":{"role":"assistant","content":null,"tool_calls":[{"id":format!("search-{round}"),"type":"function","function":{"name":"search_transactions","arguments":json!({"query":format!("核实-{}",if stalled {1} else {round})}).to_string()}}]}}]})
            }else if !stalled && round==22 {
                let mut invalid:serde_json::Value=serde_json::from_str(&final_result).unwrap();
                invalid["parse_findings"]=json!([{"side":"book","sheet":"不存在的工作表","row":0,"reason":"必须纠正的无效坐标"}]);
                json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":invalid.to_string()}}]})
            }else{
                let messages=request["messages"].as_array().unwrap();assert_eq!(messages.iter().filter(|m|m["role"]=="tool").count(),if stalled {7} else {24});
                json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":final_result}}]})
            }.to_string();
            write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
        }
    });
    let config = deepseek_client::AIConfig {
        provider: "mock".into(),
        api_key: "synthetic-no-secret".into(),
        base_url: format!("http://127.0.0.1:{port}"),
        model: "mock".into(),
    };
    let payload = build_payload(&s, &[]);
    let result = review_tools::request(&config, &mut s, payload, |_| {})
        .await
        .unwrap();
    server.join().unwrap();
    assert_eq!(s.tool_audit.iter().filter(|a|a.get("name").is_some()&&a["name"]!="rejected_final").count(), if stalled {7} else {24});
    apply_response(&mut s, result).unwrap();
    assert!(envelope(&s).cloud.decisions[0].equation.contains("100.00"));
}

#[test]
fn invalid_final_retries_are_bounded_and_audited() {
    let mut s=session();let mut b=crate::ai_review_budget::Budget::default();let mut count=0;
    for round in 0..3 {
        let result=review_tools::rejected_final(&mut s,&mut b,round,&mut count,"协议字段错误",&serde_json::json!({"message":{"content":"bad"}}));
        assert_eq!(result.is_err(),round==2);
    }
    assert!(b.finalize(3));assert_eq!(s.tool_audit.len(),3);assert!(s.decisions.is_empty());
    assert_eq!(s.tool_audit[2]["round_progress"]["status"],"stalled");
}
#[test]
fn full_payload_keeps_every_record_and_original_fields() {
    let mut s = session();
    s.book = (0..65).map(|i| source(&format!("B{i}"), 100 + i)).collect();
    s.book[64].summary = "收退款 payment 20260922（摘要不能改变贷方）".into();
    s.book[64].source = Some(RowEvidence { sheet:"明细表".into(),row:70,column_start:2,headers:vec![],cells:vec![],direction_basis:"原表贷方列".into() });
    s.local_pairs.push(LocalPair{id:"L1".into(),book_ids:vec!["B0".into()],bank_ids:vec!["K1".into()]});
    let payload = build_payload(&s, &[]);
    assert_eq!(payload["book"].as_array().unwrap().len(), 65);
    assert_eq!(payload["book"][64][3], "out");
    assert_eq!(payload["text_dictionary"][payload["book"][64][4].as_u64().unwrap() as usize], s.book[64].summary);
    for (side,records) in [("book",&s.book),("bank",&s.bank)] {
        for (encoded,record) in payload[side].as_array().unwrap().iter().zip(records) {
            assert_eq!(encoded[0],record.id);
            assert_eq!(encoded[2],record.cents);
            assert_eq!(encoded[3],record.direction);
            for (col,text) in [(1,&record.date),(4,&record.summary),(5,&record.voucher),(6,&record.counterparty)] {
                assert_eq!(payload["text_dictionary"][encoded[col].as_u64().unwrap() as usize],*text);
            }
            if let Some(origin)=&record.source {
                assert_eq!(encoded[7],origin.sheet);
                assert_eq!(encoded[8],origin.row);
                assert_eq!(payload["direction_basis_dictionary"][encoded[9].as_u64().unwrap() as usize],origin.direction_basis);
            } else { assert!(encoded[7].is_null() && encoded[8].is_null() && encoded[9].is_null()); }
        }
    }
    assert_eq!(payload["local_matches"][0],serde_json::json!(["L1",["B0"],["K1"]]));
}
#[test]
fn one_to_many_and_many_to_one_consume_all_legs_once() {
    let mut s = session();
    let r = response(
        &s,
        vec![
            proposal(&["B1"], &["K1", "K2"], 0.95),
            proposal(&["B2", "B3"], &["K3"], 0.96),
        ],
    );
    apply_response(&mut s, r).unwrap();
    let e = envelope(&s);
    assert_eq!(e.result.summary.matched_count, 3);
    assert_eq!(e.result.summary.match_rate, 100.0);
    assert_eq!(e.result.matched.len(), 2);
    assert!(e.result.unmatched_bank.is_empty());
    assert_eq!(e.cloud.decisions[0].bank_items.len(), 2);
}
#[test]
fn stale_dataset_or_incomplete_coverage_is_rejected() {
    let mut s = session();
    let mut r = response(&s, vec![]);
    r.dataset_id = "old".into();
    assert!(apply_response(&mut s, r).is_err());
    let mut r = response(&s, vec![]);
    r.bank_count = 2;
    assert!(apply_response(&mut s, r).is_err());
    assert!(s.decisions.is_empty());
}
#[test]
fn direction_amount_date_and_duplicate_id_guards() {
    let p = proposal(&["B1"], &["K1", "K2"], 0.99);
    let mut s = session();
    s.bank[0].direction = "in".into();
    assert!(validate(&s, &p).is_err());
    let mut s = session();
    s.bank[0].cents += 1;
    assert!(validate(&s, &p).is_err());
    let mut s = session();
    s.bank[0].date = "2025-09-22".into();
    assert!(validate(&s, &p).is_ok());
    let mut s = session();
    s.bank[0].date = "".into();
    assert!(validate(&s, &p).is_err());
    let s = session();
    assert!(validate(&s, &proposal(&["B1"], &["K1", "K1"], 0.99)).is_err());
    assert!(validate(&s, &proposal(&["B1"], &["K999"], 0.99)).is_err());
}
#[test]
fn conflicts_and_low_confidence_remain_pending_without_learning() {
    let mut s = session();
    let p = proposal(&["B1"], &["K1", "K2"], 0.99);
    let r = response(&s, vec![p.clone(), p]);
    apply_response(&mut s, r).unwrap();
    assert!(s.decisions.iter().all(|d| d.status == "pending"));
    assert_eq!(envelope(&s).result.summary.matched_count, 0);
    let mut s = session();
    let r = response(&s, vec![proposal(&["B1"], &["K1", "K2"], 0.8)]);
    apply_response(&mut s, r).unwrap();
    let c = Connection::open_in_memory().unwrap();
    init_store(&c).unwrap();
    save_session(&c, &s).unwrap();
    assert!(rules(&c).unwrap().is_empty());
}
#[test]
fn persisted_confirmation_without_alias_does_not_learn_summary() {
    let mut s = session();
    let r = response(&s, vec![proposal(&["B1"], &["K1", "K2"], 0.8)]);
    apply_response(&mut s, r).unwrap();
    let mut c = Connection::open_in_memory().unwrap();
    init_store(&c).unwrap();
    save_session(&c, &s).unwrap();
    let e = update_decision(&mut c, &s.id, "C0001", "confirm").unwrap();
    assert_eq!(e.result.summary.matched_count, 1);
    assert!(rules(&c).unwrap().is_empty());
    assert_eq!(
        envelope(&load_session(&c, &s.id).unwrap())
            .result
            .summary
            .matched_count,
        1
    );
    let e = update_decision(&mut c, &s.id, "C0001", "undo").unwrap();
    assert_eq!(e.result.unmatched_bank.len(), 3);
    assert_eq!(e.result.unmatched_book.len(), 3);
    assert!(rules(&c).unwrap().is_empty());
    assert!(build_payload(&s, &rules(&c).unwrap())["confirmed_rules"]
        .as_array()
        .unwrap()
        .is_empty());
}
#[test]
fn sparse_summary_does_not_become_general_rule() {
    let mut s = session();
    s.book[0].summary = "支付".into();
    s.book[0].counterparty.clear();
    let d = Decision {
        id: "C1".into(),
        proposal: proposal(&["B1"], &["K1", "K2"], 0.99),
        status: "confirmed".into(),
        validation: "".into(),
    };
    assert!(alias_learning::candidate(
        &s,
        &d,
        &alias_learning::AliasInput {
            full_name: "材料供应有限公司".into(),
            alias: "支付".into(),
            kind: "party_alias".into()
        }
    )
    .is_err());
    let r = response(&s, vec![d.proposal]);
    apply_response(&mut s, r).unwrap();
    assert_eq!(s.decisions[0].status, "pending");
}
#[test]
fn truncated_or_malformed_provider_response_never_applies() {
    assert!(parse_response(
        &serde_json::json!({"choices":[{"finish_reason":"length","message":{"content":"{}"}}]})
    )
    .unwrap_err()
    .contains("截断"));
    assert!(parse_response(
        &serde_json::json!({"choices":[{"finish_reason":"stop","message":{"content":"not JSON"}}]})
    )
    .is_err());
}
#[test]
fn local_flag_can_be_restored_without_duplicate_consumption() {
    let mut s = session();
    s.book = vec![source("B1", 6000)];
    s.bank = vec![source("K1", 6000)];
    s.baseline.summary.total_book = 1;
    s.baseline.summary.total_bank = 1;
    s.local_pairs = vec![LocalPair {
        id: "L1".into(),
        book_ids: vec!["B1".into()],
        bank_ids: vec!["K1".into()],
    }];
    s.baseline.matched = vec![MatchRecord {
        confidence: 1.0,
        match_type: "local".into(),
        details: "".into(),
        book_amount: 60.0,
        bank_amount: 60.0,
        diff: 0.0,
        book_row: s.book[0].trace(),
        bank_row: s.bank[0].trace(),
        evidence: "".into(),
        score: 100,
    }];
    let mut r = response(&s, vec![]);
    r.flagged_local_match_ids = vec!["L1".into()];
    apply_response(&mut s, r).unwrap();
    assert_eq!(envelope(&s).result.unmatched_book.len(), 1);
    let mut c = Connection::open_in_memory().unwrap();
    init_store(&c).unwrap();
    save_session(&c, &s).unwrap();
    let e = update_decision(&mut c, &s.id, "L1", "restore_local").unwrap();
    assert_eq!(e.result.unmatched_book.len(), 0);
    let mut s = load_session(&c, &s.id).unwrap();
    let r = response(&s, vec![proposal(&["B1"], &["K1"], 0.99)]);
    apply_response(&mut s, r).unwrap();
    assert_eq!(s.decisions[0].status, "invalid");
}
#[test]
#[ignore = "replays authorized live response locally; no network"]
fn replay_live_response_through_final_guards() {
    let path = std::env::var("RECON_CLOUD_RESULT").unwrap();
    let mut s: Session =
        serde_json::from_str(&std::fs::read_to_string(format!("{path}.session.json")).unwrap())
            .unwrap();
    let proposals = s.decisions.iter().map(|d| d.proposal.clone()).collect();
    s.decisions.clear();
    s.flagged_local.clear();
    let r = response(&s, proposals);
    apply_response(&mut s, r).unwrap();
    let e = envelope(&s);
    assert_eq!(e.cloud.applied_groups, 1);
    assert_eq!(e.cloud.pending_groups, 1);
    assert_eq!(e.result.summary.matched_count, 1542);
    std::fs::write(
        format!("{path}.validated.json"),
        serde_json::to_string_pretty(&e).unwrap(),
    )
    .unwrap();
    let mut conn = Connection::open_in_memory().unwrap();
    init_store(&conn).unwrap();
    save_session(&conn, &s).unwrap();
    let confirmed = update_decision(&mut conn, &s.id, "C0001", "confirm").unwrap();
    assert_eq!(confirmed.result.summary.matched_count, 1543);
    assert!(confirmed.result.unmatched_bank.is_empty());
    assert!(rules(&conn).unwrap().is_empty());
    std::fs::write(
        format!("{path}.confirmed.json"),
        serde_json::to_string_pretty(&confirmed).unwrap(),
    )
    .unwrap();
    let learned = update_decision(&mut conn, &s.id, "C0002", "confirm").unwrap();
    assert!(rules(&conn).unwrap().is_empty());
    assert_eq!(
        build_payload(&s, &rules(&conn).unwrap())["confirmed_rules"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    std::fs::write(
        format!("{path}.learned.json"),
        serde_json::to_string_pretty(&learned).unwrap(),
    )
    .unwrap();
    std::fs::write(
        format!("{path}.rules.json"),
        serde_json::to_string_pretty(&rules(&conn).unwrap()).unwrap(),
    )
    .unwrap();
    let undone = update_decision(&mut conn, &s.id, "C0001", "undo").unwrap();
    assert_eq!(undone.result.unmatched_bank.len(), 2);
    std::fs::write(
        format!("{path}.undone.json"),
        serde_json::to_string_pretty(&undone).unwrap(),
    )
    .unwrap();
}
#[tokio::test]
#[ignore = "explicitly authorized live provider test, uses configured key and full source files"]
async fn live_full_september_cloud() {
    assert_eq!(std::env::var("RECON_LIVE_CLOUD").as_deref(), Ok("1"));
    let config = deepseek_client::load_ai_config();
    let opts = ReconOptions {
        key_col: None,
        amount_col: None,
        date_col: None,
        tolerance: Some(0.5),
        date_tolerance: Some(30),
    };
    let mut s = prepare(
        &std::env::var("RECON_BOOK_FILE").unwrap(),
        &std::env::var("RECON_BANK_FILE").unwrap(),
        &opts,
        &config,
    )
    .unwrap();
    let payload = build_payload(&s, &[]);
    println!(
        "Full payload: book={}, bank={}, bytes={}",
        s.book.len(),
        s.bank.len(),
        serde_json::to_vec(&payload).unwrap().len()
    );
    let r = request_cloud(&config, &payload).await.unwrap();
    s.sent_book = s.book.len();
    s.sent_bank = s.bank.len();
    apply_response(&mut s, r).unwrap();
    let e = envelope(&s);
    println!(
        "Live result: applied={}, pending={}, flagged={}, unmatched_book={}, unmatched_bank={}",
        e.cloud.applied_groups,
        e.cloud.pending_groups,
        e.cloud.flagged_local_groups,
        e.result.unmatched_book.len(),
        e.result.unmatched_bank.len()
    );
    if let Ok(path) = std::env::var("RECON_CLOUD_RESULT") {
        std::fs::write(&path, serde_json::to_string_pretty(&e).unwrap()).unwrap();
        std::fs::write(
            format!("{path}.session.json"),
            serde_json::to_string_pretty(&s).unwrap(),
        )
        .unwrap();
    }
    assert_eq!(e.cloud.sent_book, 1543);
    assert_eq!(e.cloud.sent_bank, 1545);
    assert!(
        !e.cloud.decisions.is_empty(),
        "cloud should propose the known residual splits"
    );
}
#[tokio::test]
#[ignore = "explicitly authorized full pasted Yonyou cloud test, no user database writes"]
async fn live_full_pasted_yonyou_cloud() {
    assert_eq!(std::env::var("RECON_LIVE_CLOUD").as_deref(),Ok("1"));
    let config=deepseek_client::load_ai_config();
    let opts=ReconOptions{key_col:None,amount_col:None,date_col:None,tolerance:Some(0.5),date_tolerance:Some(30)};
    let mut s=prepare(&std::env::var("RECON_BOOK_FILE").unwrap(),&std::env::var("RECON_BANK_FILE").unwrap(),&opts,&config).unwrap();
    assert!(s.parser_errors.is_empty());assert_eq!(s.book.len(),1543);assert_eq!(s.bank.len(),1545);
    let payload=build_payload(&s,&[]);
    println!("PASTED BANK CLOUD book={} bank={} bytes={}",s.book.len(),s.bank.len(),serde_json::to_vec(&payload).unwrap().len());
    if std::env::var("RECON_PAYLOAD_ONLY").as_deref()==Ok("1") {
        for (key,value) in payload.as_object().unwrap(){println!("FIELD {} bytes={}",key,value.to_string().len());}
        std::fs::write(std::env::var("RECON_CLOUD_RESULT").unwrap(),serde_json::to_vec(&payload).unwrap()).unwrap();return;
    }
    let response=tokio::time::timeout(std::time::Duration::from_secs(3600),review_tools::request(&config,&mut s,payload,|m|println!("{m}"))).await.unwrap();
    if let Err(ref e)=response {if let Ok(path)=std::env::var("RECON_CLOUD_RESULT"){std::fs::write(path,serde_json::to_vec_pretty(&serde_json::json!({"error":e,"tool_audit":s.tool_audit})).unwrap()).unwrap();}}
    let response=response.unwrap();
    apply_response(&mut s,response).unwrap();let result=envelope(&s);
    println!("PASTED BANK CLOUD completed applied={} pending={} flagged={} parse_findings={} tools={}",result.cloud.applied_groups,result.cloud.pending_groups,result.cloud.flagged_local_groups,s.parse_findings.len(),s.tool_audit.len());
    if let Ok(path)=std::env::var("RECON_CLOUD_RESULT"){std::fs::write(&path,serde_json::to_vec_pretty(&result).unwrap()).unwrap();std::fs::write(format!("{path}.session.json"),serde_json::to_vec(&s).unwrap()).unwrap();}
    assert_eq!(s.sent_book,s.book.len());assert_eq!(s.sent_bank,s.bank.len());
    assert!(!s.decisions.is_empty());
    assert!(s.parse_findings.is_empty(),"Known-valid source rows must not produce false parsing alarms");
    for (book,bank) in [(vec!["B000157"],vec!["K000371","K000372"]),(vec!["B000705"],vec!["K001123","K001125"])] {
        assert!(s.decisions.iter().any(|d|d.status!="invalid"&&d.proposal.book_ids.iter().map(String::as_str).collect::<HashSet<_>>()==book.iter().copied().collect()&&d.proposal.bank_ids.iter().map(String::as_str).collect::<HashSet<_>>()==bank.iter().copied().collect()),"Expected real split missing");
    }
}
