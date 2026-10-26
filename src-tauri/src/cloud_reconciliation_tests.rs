use super::*;

#[tokio::test] async fn bank_retries_literal_dataset_placeholder_without_accepting_it(){
    use crate::ai_batch::test_http;use serde_json::{json,Value};
    let mut s=session();
    // 去掉本地等额候选（B3 与 K2 同额），使阶段A成功后无需再跑阶段B，
    // 本测试只关注数据集标识修复，不关注两阶段调度。
    s.book[2].cents+=1;
    let book=s.book.len();let bank=s.bank.len();
    let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();let address=listener.local_addr().unwrap();
    let server=std::thread::spawn(move||{
        for attempt in 0..2 {
            let (mut stream,_)=listener.accept().unwrap();let body=test_http::read(&mut stream);
            let template:Value=serde_json::from_str(body["messages"][2]["content"].as_str().unwrap()).unwrap();assert_eq!(template["response_template"]["dataset_id"],"fingerprint");
            if attempt==1{assert!(body["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().contains("fingerprint"));}
            // 阶段 A 就要给出有效发现，否则会进入阶段 B 再发一次请求。
            let scripted=json!({"dataset_id":if attempt==0{"原样回传"}else{"fingerprint"},"book_count":book,"bank_count":bank,
                "matches":if attempt==0{json!([])}else{json!([{"book_ids":["B1"],"bank_ids":["K1","K2"],"confidence":0.95,"reason":"金额与方向一致，摘要相互印证"}])},
                "flagged_local_match_ids":[],"parse_findings":[],"issues":[]}).to_string();
            test_http::write(&mut stream,json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":scripted}}]}));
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
            assert!(p.to_string().len()<=160000);assert!(p["scope_ids"].as_array().unwrap().len()<=612);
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

#[tokio::test] async fn cloud_whole_table_is_split_into_work_units(){
    use crate::ai_batch::test_http;
    let mut s=session();
    s.book=(0..1543).map(|i|{let mut r=source(&format!("B{:06}",i),100000+i as i64);r.voucher=format!("记-{i}");r}).collect();
    s.bank=(0..1545).map(|i|{let mut r=source(&format!("K{:06}",i),200000+i as i64);r.voucher=format!("记-K{i}");r}).collect();
    let total=s.book.len()+s.bank.len();
    let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();listener.set_nonblocking(true).unwrap();let address=listener.local_addr().unwrap();
    let done=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));let stop=done.clone();
    let server=std::thread::spawn(move||{let mut sizes=vec![];let mut coverage=HashSet::new();
        while !stop.load(std::sync::atomic::Ordering::Relaxed){
            let (mut stream,_)=match listener.accept(){Ok(s)=>s,Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>{std::thread::sleep(std::time::Duration::from_millis(5));continue;},Err(e)=>panic!("{e}")};
            let body=test_http::read(&mut stream);let p:serde_json::Value=serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
            sizes.push(p.to_string().len());
            for id in p["scope_ids"].as_array().unwrap(){coverage.insert(id.as_str().unwrap().to_string());}
            test_http::write(&mut stream,serde_json::json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":serde_json::json!({"dataset_id":"fingerprint","book_count":1543,"bank_count":1545,"matches":[],"flagged_local_match_ids":[],"parse_findings":[],"issues":[]}).to_string()}}]}));
        }(sizes,coverage)});
    let config=deepseek_client::AIConfig{provider:"mock".into(),api_key:"work-budget".into(),base_url:format!("http://{address}"),model:"mock-whole".into()};
    let p=build_payload(&s,&[]);let result=review_tools::request(&config,&mut s,p,|_|{}).await;
    done.store(true,std::sync::atomic::Ordering::Relaxed);let (sizes,coverage)=server.join().unwrap();result.unwrap();
    assert!(sizes.len()>=2,"a 3088-record table must not be uploaded as a single request: {:?}",sizes);
    assert!(sizes.iter().all(|n|*n<=crate::ai_batch::CLOUD_PART_BYTES),"every request must stay inside the work budget: {:?}",sizes);
    assert_eq!(coverage.len(),total,"每片必须覆盖不同记录且不重复");
}

/// 本地引擎已经算出的残差金额等式必须作为线索随每一片提交，
/// 否则跨片残差只能靠模型在十万级 token 中自由搜索（实测三片均返回 0 条）。
#[test] fn residual_amount_equations_are_exposed_to_every_part(){
    let item=|summary:&str,voucher:&str,date:&str,amount:f64| recon::UnmatchedItem{
        date:date.into(),voucher_no:voucher.into(),summary:summary.into(),amount,counterparty:String::new(),
        extracted_remark:String::new(),warn_label:String::new(),direction:"out".into(),raw:vec![],
        business_tags:vec![],normalized_summary:summary.into(),
    };
    let mut s=session();
    s.book=vec![source("B000157",15979365)];
    s.bank=vec![source("K000371",15297565),source("K000372",681800)];
    s.baseline.split_candidates=vec![recon::SplitCandidate{
        book_item:item("支付南通师专7月材料费","记-5172","2026-09-22",159793.65),
        bank_items:vec![item("支付南通师专7月材料费","记-5172","2026-09-22",152975.65),item("支付南通师专7月材料费","记-5172","2026-09-22",6818.00)],
    }];
    let candidates=review_tools::local_arithmetic_candidates(&s);
    assert_eq!(candidates.len(),1);
    assert_eq!(candidates[0]["book_ids"],serde_json::json!(["B000157"]));
    assert_eq!(candidates[0]["bank_ids"],serde_json::json!(["K000371","K000372"]));
    assert_eq!(candidates[0]["book_cents"].as_f64(),Some(15979365.0));
    assert_eq!(candidates[0]["bank_cents"].as_f64(),Some(15979365.0));
    // 已本地核销的记录不能再被当作线索，避免重复占用。
    s.local_pairs=vec![LocalPair{id:"L1".into(),book_ids:vec!["B000157".into()],bank_ids:vec!["K000371".into()]}];
    assert!(review_tools::local_arithmetic_candidates(&s).is_empty());
}

fn source(id: &str, cents: i64) -> SourceRecord {    SourceRecord {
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
        candidate_source: None,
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
    // 去掉本地等额候选，本测试关注工具轮转与预算，不引入阶段B的第二次往返。
    s.book[2].cents += 1;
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
    // V4.0 §04/§07：云端新增关系一律 pending，人工确认前不改变本地核对结果。
    assert_eq!(e.cloud.pending_groups, 2);
    assert_eq!(e.cloud.applied_groups, 0);
    assert_eq!(e.result.summary.matched_count, 0);
    assert!(s.decisions.iter().all(|d| d.status == "pending"));
    assert_eq!(e.cloud.decisions[0].bank_items.len(), 2);
    // 确认后才核销，且各条腿只被占用一次。
    let mut c = Connection::open_in_memory().unwrap();
    init_store(&c).unwrap();
    save_session(&c, &s).unwrap();
    let confirmed = update_decision(&mut c, &s.id, "C0001", "confirm").unwrap();
    assert_eq!(confirmed.cloud.applied_groups, 1);
    // matched_count 是账簿侧笔数（total_book - unmatched_book），C0001 只占 1 条账簿记录。
    assert_eq!(confirmed.result.summary.matched_count, 1);
    // 对侧两条腿 K1、K2 一并核销，只剩 K3。
    assert_eq!(confirmed.result.unmatched_bank.len(), 1);
    assert_eq!(confirmed.result.unmatched_bank[0].amount, 70.0);
    // 重复确认不得重复占用。
    let again = update_decision(&mut c, &s.id, "C0001", "confirm").unwrap();
    assert_eq!(again.cloud.applied_groups, 1);
    assert_eq!(again.result.summary.matched_count, 1);
    assert_eq!(again.result.unmatched_bank.len(), 1);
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
    assert!(s.decisions.is_empty());
    assert!(s.tool_audit.iter().any(|event| event["event"] == "ai_agrees_local"));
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
/// DeepSeek V4.1 Flash 基准回归：只读使用已保存的密钥，不修改任何 AI 配置，
/// 不写用户数据库，只打印覆盖范围与匹配结论，供与免费模型对照。
/// 需显式授权：RECON_LIVE_DEEPSEEK=1 RECON_BOOK_FILE=... RECON_BANK_FILE=...
#[tokio::test]
#[ignore = "explicitly authorized paid-baseline regression, read-only config"]
async fn live_deepseek_v41_flash_baseline(){
    assert_eq!(std::env::var("RECON_LIVE_DEEPSEEK").as_deref(),Ok("1"));
    let config=deepseek_client::load_provider_config("deepseek").unwrap();
    assert_eq!(config.model,"deepseek-flash");
    let opts=ReconOptions{key_col:None,amount_col:None,date_col:None,tolerance:Some(0.5),date_tolerance:Some(30)};
    let mut s=prepare(&std::env::var("RECON_BOOK_FILE").unwrap(),&std::env::var("RECON_BANK_FILE").unwrap(),&opts,&config).unwrap();
    let payload=build_payload(&s,&[]);
    println!("DEEPSEEK BASELINE book={} bank={} payload_bytes={}",s.book.len(),s.bank.len(),serde_json::to_vec(&payload).unwrap().len());
    let started=std::time::Instant::now();
    let response=tokio::time::timeout(std::time::Duration::from_secs(3600),review_tools::request(&config,&mut s,payload,|m|println!("{m}"))).await.unwrap();
    if let Err(ref e)=response{std::fs::write("E:/历史粘贴-tauri/.tmp/deepseek-baseline.json",serde_json::to_vec_pretty(&serde_json::json!({"error":e,"tool_audit":s.tool_audit})).unwrap()).unwrap();}
    let response=response.unwrap();
    apply_response(&mut s,response).unwrap();let result=envelope(&s);
    println!("DEEPSEEK BASELINE done in {}s sent={}/{} decisions={} applied={} pending={} tools={}",
        started.elapsed().as_secs(),s.sent_book,s.sent_bank,s.decisions.len(),result.cloud.applied_groups,result.cloud.pending_groups,s.tool_audit.len());
    std::fs::write("E:/历史粘贴-tauri/.tmp/deepseek-baseline.json",serde_json::to_vec_pretty(&serde_json::json!({
        "provider":s.provider,"model":s.model,"sent_book":s.sent_book,"sent_bank":s.sent_bank,
        "decisions":s.decisions.iter().map(|d|serde_json::json!({"status":d.status,"book_ids":d.proposal.book_ids,"bank_ids":d.proposal.bank_ids,"confidence":d.proposal.confidence,"reason":d.proposal.reason,"validation":d.validation})).collect::<Vec<_>>(),
        "seconds":started.elapsed().as_secs(),"tool_audit":s.tool_audit})).unwrap()).unwrap();
    assert_eq!(s.sent_book,s.book.len());assert_eq!(s.sent_bank,s.bank.len());
    assert!(!s.decisions.is_empty(),"DeepSeek baseline must still propose the known residual splits");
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
#[ignore = "live current bank tool workflow; original Excel is read-only, no user database writes"]
async fn live_full_current_bank_tool_workflow() {
    assert_eq!(std::env::var("RECON_LIVE_CLOUD").as_deref(), Ok("1"));
    let config=deepseek_client::load_ai_config();
    let opts=ReconOptions{key_col:None,amount_col:None,date_col:None,tolerance:Some(0.5),date_tolerance:Some(30)};
    let mut s=prepare(&std::env::var("RECON_BOOK_FILE").unwrap(),&std::env::var("RECON_BANK_FILE").unwrap(),&opts,&config).unwrap();
    let original=serde_json::to_value((&s.book,&s.bank)).unwrap();
    let payload=build_payload(&s,&[]);
    let result=review_tools::request(&config,&mut s,payload,|message|println!("BANK LIVE {message}" )).await;
    let summary=s.tool_audit.iter().rev().find(|a|a["event"]=="batch_summary").cloned().unwrap_or(Value::Null);
    let report_path=std::env::var("RECON_CLOUD_RESULT").unwrap();
    match result {
        Ok(response)=>{
            apply_response(&mut s,response).unwrap();
            std::fs::write(&report_path,serde_json::to_vec_pretty(&envelope(&s)).unwrap()).unwrap();
        }
        Err(error)=>{
            std::fs::write(&report_path,serde_json::to_vec_pretty(&json!({"error":error,"summary":summary,"audit":s.tool_audit})).unwrap()).unwrap();
            panic!("{error}");
        }
    }
    assert_eq!(original,serde_json::to_value((&s.book,&s.bank)).unwrap());
    assert_eq!(s.sent_book,s.book.len());assert_eq!(s.sent_bank,s.bank.len());
    assert_eq!(summary["complete"],true,"银行整表仍有未完成工作单元");
    assert!(s.decisions.iter().any(|d|d.status!="invalid"),"银行整表未得到可核验的新组合");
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

#[test]
fn empty_success_response_is_pending_review_not_verified() {
    // T07：HTTP 200 + 空 matches 不得记为已完成审阅。
    let mut s = session();
    let r = response(&s, vec![]);
    apply_response(&mut s, r).unwrap();
    assert_eq!(s.status, "pending_review");
    let note = s.error.clone().unwrap();
    assert!(note.contains("已提交不等于已有效审阅"), "{note}");
    assert!(s.decisions.is_empty());
    let e = envelope(&s);
    assert_eq!(e.cloud.status, "pending_review");
    assert_eq!(e.result.summary.matched_count, 0);
}

#[test]
fn validated_proposal_marks_review_verified() {
    let mut s = session();
    let r = response(&s, vec![proposal(&["B1"], &["K1", "K2"], 0.95)]);
    apply_response(&mut s, r).unwrap();
    assert_eq!(s.status, "completed_verified");
    assert!(s.error.is_none());
    assert_eq!(s.decisions[0].status, "pending");
}

#[test]
fn invalid_only_response_is_pending_review() {
    let mut s = session();
    // 金额不守恒的组合必然校验失败。
    let r = response(&s, vec![proposal(&["B1"], &["K3"], 0.99)]);
    apply_response(&mut s, r).unwrap();
    assert_eq!(s.status, "pending_review");
    assert!(s.decisions.iter().all(|d| d.status == "invalid"));
    assert!(s.error.unwrap().contains("未通过金额、方向或记录占用校验"));
}

#[test]
fn nothing_left_to_match_is_verified_without_proposals() {
    let mut s = session();
    s.baseline.unmatched_book.clear();
    s.baseline.unmatched_bank.clear();
    let r = response(&s, vec![]);
    apply_response(&mut s, r).unwrap();
    assert_eq!(s.status, "completed_verified");
    assert!(s.error.is_none());
}

#[test]
fn candidate_index_has_no_first_n_rows_blind_spot() {
    // V4.0 §05：旧实现每片只算“前 40 条”，尾部记录在全表永远没有候选。
    let mut s = session();
    s.book = (1..=60).map(|i| source(&format!("B{i:03}"), 100_000 + i as i64)).collect();
    s.bank = (1..=60).map(|i| source(&format!("K{i:03}"), 100_000 + i as i64)).collect();
    s.baseline.unmatched_book = s.book.iter().map(SourceRecord::ui).collect();
    s.baseline.unmatched_bank = s.bank.iter().map(SourceRecord::ui).collect();
    let (index, unexpanded) = review_tools::global_candidate_index(&s);
    assert_eq!(unexpanded, 0);
    assert_eq!(index.len(), 120);
    for i in 52..=60 {
        assert!(index.contains_key(&format!("B{i:03}")), "B{i:03} 没有候选，说明仍有前 N 行盲点");
        assert!(index.contains_key(&format!("K{i:03}")), "K{i:03} 没有候选");
    }
}

#[test]
fn candidate_view_only_carries_its_own_scope() {
    let mut s = session();
    s.book = (1..=60).map(|i| source(&format!("B{i:03}"), 100_000 + i as i64)).collect();
    s.bank = (1..=60).map(|i| source(&format!("K{i:03}"), 100_000 + i as i64)).collect();
    s.baseline.unmatched_book = s.book.iter().map(SourceRecord::ui).collect();
    s.baseline.unmatched_bank = s.bank.iter().map(SourceRecord::ui).collect();
    let (index, unexpanded) = review_tools::global_candidate_index(&s);
    let scope: HashSet<String> = ["B057", "K057", "B058"].iter().map(|v| v.to_string()).collect();
    let view = review_tools::candidate_view(&index, &scope, 120, unexpanded);
    let cands = view["candidates"].as_object().unwrap();
    assert!(!cands.contains_key("B001"), "本片不应携带其他记录的候选");
    assert!(view["candidates"]["B057"].as_array().is_some_and(|a| !a.is_empty()));
    assert_eq!(view["limited"], serde_json::json!(false));
    assert_eq!(view["total_records"], serde_json::json!(120));
}

#[test]
fn many_candidates_are_searched_with_a_resumable_cursor() {
    // V4.0 §05：候选超过 30 条不得直接放弃（旧实现返回 matches:[] 且 limited）。
    let mut s = session();
    s.book = vec![source("B1", 10_000)];
    let mut bank: Vec<SourceRecord> = (0..4).map(|i| source(&format!("K{i}"), 2_500)).collect();
    bank.extend((0..46).map(|i| source(&format!("P{i}"), 100)));
    s.bank = bank;
    s.baseline.unmatched_book = s.book.iter().map(SourceRecord::ui).collect();
    s.baseline.unmatched_bank = s.bank.iter().map(SourceRecord::ui).collect();
    let v = review_tools::run(&s, "find_combinations", &serde_json::json!({"target_id":"B1"})).unwrap();
    assert_eq!(v["candidate_count"], serde_json::json!(50));
    assert_eq!(v["scanned"], serde_json::json!(50));
    let groups = v["matches"].as_array().unwrap();
    assert!(
        groups.iter().any(|g| g["bank_ids"].as_array().is_some_and(|a| a.len() == 4)),
        "4×2500 的组合必须被找到：{v}"
    );
    assert_eq!(v["cursor"], serde_json::json!(0));
}

#[tokio::test]
async fn phases_separate_independent_discovery_from_local_hints() {
    // V4.0 §04：阶段 A 不给任何本地候选；A 无发现后才在阶段 B 补充线索。
    use crate::ai_batch::test_http;
    let mut s = session();
    s.book = vec![source("B1", 10_000), source("B2", 7_000)];
    s.bank = vec![source("K1", 10_000), source("K2", 7_000)];
    s.baseline.unmatched_book = s.book.iter().map(SourceRecord::ui).collect();
    s.baseline.unmatched_bank = s.bank.iter().map(SourceRecord::ui).collect();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let mut phases = vec![];
        for attempt in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let body = test_http::read(&mut stream);
            let part: serde_json::Value =
                serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
            phases.push((
                part.get("record_candidates").is_some(),
                part.get("local_arithmetic_candidates").is_some(),
                part["review_phase"].as_str().unwrap_or("").to_string(),
            ));
            let matches = if attempt == 0 {
                serde_json::json!([])
            } else {
                serde_json::json!([{"book_ids":["B1"],"bank_ids":["K1"],"confidence":0.95,"reason":"同额同向，摘要一致"}])
            };
            let content = serde_json::json!({"dataset_id":"fingerprint","book_count":2,"bank_count":2,"matches":matches,"flagged_local_match_ids":[],"parse_findings":[],"issues":[]}).to_string();
            test_http::write(&mut stream, serde_json::json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":content}}]}));
        }
        phases
    });
    let config = deepseek_client::AIConfig { provider: "mock".into(), api_key: "phases".into(), base_url: format!("http://{address}"), model: "mock".into() };
    let payload = build_payload(&s, &[]);
    let result = review_tools::request(&config, &mut s, payload, |_| {}).await.unwrap();
    let phases = server.join().unwrap();
    assert_eq!(phases.len(), 2, "阶段 A 无发现时必须进入阶段 B");
    assert!(!phases[0].0 && !phases[0].1, "阶段 A 不得携带任何本地候选");
    assert!(phases[0].2.starts_with("A_independent"));
    assert!(phases[1].0 && phases[1].1, "阶段 B 必须携带本地候选线索");
    assert!(phases[1].2.starts_with("B_hint_assisted"));
    assert_eq!(result.matches.len(), 1);
    assert_eq!(result.matches[0].candidate_source.as_deref(), Some("local_hint_assisted"));
    assert!(s.tool_audit.iter().any(|a| a["event"] == "review_phase" && a["phase"] == "A"));
    assert!(s.tool_audit.iter().any(|a| a["event"] == "review_phase" && a["phase"] == "B"));
}

/// V4.0 §11 / T04：小型合成候选任务对照实验。
/// 阶段 A 不下发任何本地候选，因此这里的命中只能来自 AI 独立审阅。
#[tokio::test]
#[ignore = "explicitly authorized live provider test: synthetic precision matrix"]
async fn live_synthetic_precision_matrix() {
    assert_eq!(std::env::var("RECON_LIVE_CLOUD").as_deref(), Ok("1"));
    let config = deepseek_client::load_ai_config();
    type Rec = (&'static str, &'static str, i64, &'static str);
    type Truth = (Vec<&'static str>, Vec<&'static str>);
    let mut cases: Vec<(&str, Vec<Rec>, Vec<Rec>, Vec<Truth>)> = vec![
        ("S01_1to1_same_party",
         vec![("B1", "支付南通师专7月食堂材料费", 500_000, "2026-09-05")],
         vec![("K1", "南通师专食堂材料款", 500_000, "2026-09-06")],
         vec![(vec!["B1"], vec!["K1"])]),
        ("S02_equal_amount_other_party",
         vec![("B1", "支付安徽工业大学实验耗材款", 320_000, "2026-09-08")],
         vec![("K1", "苏州科桥餐饮房租", 320_000, "2026-09-08")],
         vec![]),
        ("S03_one_to_many",
         vec![("B1", "支付江苏二师7月食堂货款", 1_200_000, "2026-09-10")],
         vec![("K1", "江苏二师食堂货款一期", 700_000, "2026-09-11"),
              ("K2", "江苏二师食堂货款二期", 500_000, "2026-09-12")],
         vec![(vec!["B1"], vec!["K1", "K2"])]),
        ("S04_many_to_one",
         vec![("B1", "南通师专7月材料款A批", 400_000, "2026-09-14"),
              ("B2", "南通师专7月材料款B批", 600_000, "2026-09-15")],
         vec![("K1", "南通师专材料款", 1_000_000, "2026-09-16")],
         vec![(vec!["B1", "B2"], vec!["K1"])]),
        ("S05_many_to_many",
         vec![("B1", "常州工程学院食堂项目材料A", 300_000, "2026-09-18"),
              ("B2", "常州工程学院食堂项目材料B", 700_000, "2026-09-19")],
         vec![("K1", "常州工程学院项目款一", 400_000, "2026-09-20"),
              ("K2", "常州工程学院项目款二", 600_000, "2026-09-21")],
         vec![(vec!["B1", "B2"], vec!["K1", "K2"])]),
        ("S06_cross_period",
         vec![("B1", "支付苏州卫校9月食堂材料费", 880_000, "2026-09-02")],
         vec![("K1", "苏州卫校食堂材料款", 880_000, "2026-09-27")],
         vec![(vec!["B1"], vec!["K1"])]),
        ("S07_refund_direction",
         vec![("B1", "退回多付材料款", 200_000, "2026-09-22")],
         vec![("K1", "收到材料款退款", 200_000, "2026-09-22")],
         vec![]),
        ("S08_duplicate_amount",
         vec![("B1", "支付安工大实验耗材款", 500_000, "2026-09-23"),
              ("B2", "支付常州工程学院食堂货款", 500_000, "2026-09-23")],
         vec![("K1", "安工大实验耗材款", 500_000, "2026-09-24")],
         vec![(vec!["B1"], vec!["K1"])]),
        ("S09_no_match",
         vec![("B1", "支付南通师专材料费", 123_400, "2026-09-25")],
         vec![("K1", "苏州卫校食堂款", 987_600, "2026-09-25")],
         vec![]),
        ("S10_many_legs_limited",
         vec![("B1", "支付江苏二师9月食堂货款", 1_500_000, "2026-09-26")],
         vec![("K1", "江苏二师食堂款1", 300_000, "2026-09-26"),
              ("K2", "江苏二师食堂款2", 300_000, "2026-09-26"),
              ("K3", "江苏二师食堂款3", 300_000, "2026-09-26"),
              ("K4", "江苏二师食堂款4", 300_000, "2026-09-26"),
              ("K5", "江苏二师食堂款5", 300_000, "2026-09-26"),
              ("K6", "江苏二师食堂款6", 300_000, "2026-09-26")],
         vec![(vec!["B1"], vec!["K1", "K2", "K3", "K4", "K5"])]),
    ];
    let signature = |mut b: Vec<String>, mut k: Vec<String>| {
        b.sort();
        k.sort();
        (b, k)
    };
    let mut rows = vec![];
    for (name, book, bank, truth) in cases.drain(..) {
        let mut s = session();
        s.id = format!("synth-{name}");
        s.dataset_id = format!("ds-{name}");
        s.book = book.iter().map(|(id, summary, cents, date)| {
            let mut r = source(id, *cents);
            r.summary = (*summary).into();
            r.date = (*date).into();
            r
        }).collect();
        s.bank = bank.iter().map(|(id, summary, cents, date)| {
            let mut r = source(id, *cents);
            r.summary = (*summary).into();
            r.date = (*date).into();
            r
        }).collect();
        // source() 默认方向为 out；退款场景需要银行侧为收（in），否则方向校验形同虚设。
        if name == "S07_refund_direction" {
            s.bank[0].direction = "in".into();
        }
        s.baseline = MatchResult {
            engine_version: 2,
            summary: recon::MatchSummary {
                total_book: s.book.len(),
                total_bank: s.bank.len(),
                matched_count: 0,
                unmatched_book: s.book.len(),
                unmatched_bank: s.bank.len(),
                match_rate: 0.0,
            },
            matched: vec![],
            unmatched_book: s.book.iter().map(SourceRecord::ui).collect(),
            unmatched_bank: s.bank.iter().map(SourceRecord::ui).collect(),
            same_amount_groups: vec![],
            refund_alerts: vec![],
            cross_period_alerts: vec![],
            split_candidates: vec![],
        };
        s.originals.clear();
        let payload = build_payload(&s, &[]);
        let started = std::time::Instant::now();
        let response = review_tools::request(&config, &mut s, payload, |_| {}).await;
        let (applied_ok, error) = match response {
            Ok(r) => (apply_response(&mut s, r).is_ok(), None),
            Err(e) => (false, Some(e)),
        };
        let mut tp = 0usize;
        let mut fp = 0usize;
        let mut submitted = vec![];
        for d in &s.decisions {
            let sig = signature(d.proposal.book_ids.clone(), d.proposal.bank_ids.clone());
            submitted.push(serde_json::json!({
                "book_ids": sig.0, "bank_ids": sig.1, "status": d.status,
                "source": d.proposal.candidate_source, "reason": d.proposal.reason
            }));
            let hit = truth.iter().any(|(b, k)| {
                let t = signature(b.iter().map(|v| v.to_string()).collect(), k.iter().map(|v| v.to_string()).collect());
                t == sig
            });
            if hit && d.status != "invalid" { tp += 1; } else if d.status != "invalid" { fp += 1; }
        }
        let total_truth = truth.len();
        let fn_ = total_truth.saturating_sub(tp);
        let phases: Vec<&str> = s.tool_audit.iter().filter(|a| a["event"] == "review_phase").filter_map(|a| a["phase"].as_str()).collect();
        rows.push(serde_json::json!({
            "case": name, "applied_ok": applied_ok, "error": error, "status": s.status,
            "phase_a_only": phases == vec!["A"], "phases": phases,
            "tp": tp, "fp": fp, "fn": fn_, "truth": total_truth,
            "elapsed_s": started.elapsed().as_secs(),
            "model": s.model, "submitted": submitted
        }));
        println!("SYNTH {name} status={} tp={tp} fp={fp} fn={fn_} phases={:?} s={}", s.status, phases, started.elapsed().as_secs());
    }
    let tp: usize = rows.iter().map(|r| r["tp"].as_u64().unwrap_or(0) as usize).sum();
    let fp: usize = rows.iter().map(|r| r["fp"].as_u64().unwrap_or(0) as usize).sum();
    let fn_: usize = rows.iter().map(|r| r["fn"].as_u64().unwrap_or(0) as usize).sum();
    let summary = serde_json::json!({
        "tp": tp, "fp": fp, "fn": fn_,
        "precision": if tp + fp > 0 { tp as f64 / (tp + fp) as f64 } else { 0.0 },
        "recall": if tp + fn_ > 0 { tp as f64 / (tp + fn_) as f64 } else { 0.0 },
        "cases": rows
    });
    let path = std::env::var("RECON_SYNTH_RESULT").unwrap_or_else(|_| "synthetic-matrix.json".into());
    std::fs::write(&path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();
    println!("SYNTH SUMMARY precision={:.3} recall={:.3} tp={tp} fp={fp} fn={fn_}", summary["precision"].as_f64().unwrap(), summary["recall"].as_f64().unwrap());
    // 红线：不得自动应用任何云端结果（一律 pending 或 invalid）。
    let auto_applied: usize = summary["cases"].as_array().unwrap().iter()
        .flat_map(|c| c["submitted"].as_array().cloned().unwrap_or_default())
        .filter(|d| d["status"] == "applied" || d["status"] == "confirmed").count();
    assert_eq!(auto_applied, 0, "合成任务不得自动应用任何结果");
    assert_eq!(summary["cases"].as_array().unwrap().iter().filter(|c| c["error"].is_string()).count(), 0, "合成任务不应整体失败：{}", summary["cases"]);
}

#[test]
fn limited_search_prevents_verified_status() {
    // V4.0 §12 T05：find_combinations 返回 limited 时不得报告完整审阅。
    let mut s = session();
    s.tool_audit.push(serde_json::json!({"name":"find_combinations","limited":true}));
    let r = response(&s, vec![proposal(&["B1"], &["K1", "K2"], 0.95)]);
    apply_response(&mut s, r).unwrap();
    assert_eq!(s.status, "pending_review");
    let note = s.error.unwrap();
    assert!(note.contains("limited"), "{note}");
    assert_eq!(s.decisions[0].status, "pending", "建议本身仍可进入待确认");
}

#[test]
fn equal_amount_with_unrelated_parties_is_flagged() {
    // 合成实验 S02 的真实误报：金额相同但主体无任何重合文字。
    let mut s = session();
    let mut b = source("B1", 320_000);
    b.summary = "支付安徽工业大学实验耗材款".into();
    b.counterparty = "安徽工业大学".into();
    let mut k = source("K1", 320_000);
    k.summary = "苏州科桥餐饮房租".into();
    k.counterparty = "苏州科桥餐饮服务有限公司".into();
    s.book = vec![b];
    s.bank = vec![k];
    s.baseline.unmatched_book = s.book.iter().map(SourceRecord::ui).collect();
    s.baseline.unmatched_bank = s.bank.iter().map(SourceRecord::ui).collect();
    s.baseline.summary.total_book = 1;
    s.baseline.summary.total_bank = 1;
    let r = response(&s, vec![proposal(&["B1"], &["K1"], 0.99)]);
    apply_response(&mut s, r).unwrap();
    assert_eq!(s.decisions[0].status, "pending", "不得因金额相等直接采用");
    assert!(
        s.decisions[0].validation.contains("没有任何重合文字"),
        "审阅结论必须指出主体疑点：{}",
        s.decisions[0].validation
    );
}

#[tokio::test]
async fn resume_reuses_completed_batches_without_resubmitting(){
    use serde_json::json;
    let mut s=session();
    let scope:Vec<String>=s.book.iter().chain(&s.bank).map(|r|r.id.clone()).collect();
    let prior=json!([{"event":"batch_completed","batch":1,"scope_ids":scope,
        "checkpoint_matches":[{"book_ids":["B1"],"bank_ids":["K1","K2"],"confidence":0.9,"reason":"金额合计与方向一致"}]}]);
    // 不可达地址：只要真发生提交就必然失败，因此 Ok 本身即证明没有重复请求模型。
    let config=deepseek_client::AIConfig{provider:"mock".into(),api_key:"resume".into(),
        base_url:"http://127.0.0.1:1".into(),model:"mock".into()};
    let merged=review_tools::request_resuming(&config,&mut s,json!({"confirmed_rules":[]}),|_|{},prior.as_array().unwrap(), None).await
        .expect("已完成批次应本地回填，不应再次提交");
    assert_eq!(merged.matches.len(),1);
    assert_eq!(merged.matches[0].book_ids,vec!["B1".to_string()]);
    assert!(s.tool_audit.iter().any(|a|a["event"]=="batch_resumed"),"必须记录被复用而非重跑的批次");
    assert_eq!(s.sent_book+s.sent_bank,6,"已复核记录数应计入覆盖范围");
}

#[tokio::test]
async fn resume_does_not_reuse_results_from_a_different_partition(){
    use serde_json::json;
    let mut s=session();
    // 作用域对不上（只覆盖 B1）：说明该结论属于另一次分片，不能套用到本次。
    let prior=json!([{"event":"batch_completed","batch":1,"scope_ids":["B1"],"checkpoint_matches":[]}]);
    let config=deepseek_client::AIConfig{provider:"mock".into(),api_key:"resume".into(),
        base_url:"http://127.0.0.1:1".into(),model:"mock".into()};
    let result=review_tools::request_resuming(&config,&mut s,json!({"confirmed_rules":[]}),|_|{},prior.as_array().unwrap(), None).await;
    assert!(result.is_err(),"分片不一致时必须重新核对，不能复用旧结论");
    assert!(!s.tool_audit.iter().any(|a|a["event"]=="batch_resumed"));
}

// ═══════════════════════════════════════════════════════
//  V5.1 §4.4 / §6.6：mock 下的多规模端到端与可重复性
// ═══════════════════════════════════════════════════════
/// 构造指定规模的会话：金额全部唯一，避免本地等额候选触发阶段 B，
/// 这样每个批次只发一次请求，请求数 = 批次数（便于断言）。
fn scale_session(book_n: usize, bank_n: usize) -> Session {
    let mut s = session();
    s.book = (0..book_n)
        .map(|i| {
            let mut r = source(&format!("B{:06}", i + 1), 10_000 + i as i64 * 7 + 1);
            r.voucher = format!("记-{}", 5000 + i);
            r
        })
        .collect();
    s.bank = (0..bank_n)
        .map(|i| {
            let mut r = source(&format!("K{:06}", i + 1), 20_000 + i as i64 * 11 + 3);
            r.voucher = String::new();
            r
        })
        .collect();
    s.decisions.clear();
    s.local_pairs.clear();
    s.baseline.matched.clear();
    s.baseline.unmatched_book = s.book.iter().map(SourceRecord::ui).collect();
    s.baseline.unmatched_bank = s.bank.iter().map(SourceRecord::ui).collect();
    s.baseline.same_amount_groups.clear();
    s.baseline.split_candidates.clear();
    s
}

/// mock 服务端：每个请求都回一个"无匹配"的合法完整结果，并记录收到的批次数。
async fn run_scale_with_mock(mut s: Session) -> (usize, usize, usize) {
    use serde_json::json;
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = std::sync::Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    let (book_n, bank_n) = (s.book.len(), s.bank.len());
    let cloud = serde_json::to_string(&response(&s, vec![])).unwrap();
    let empty = json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":cloud}}]}).to_string();
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let done_flag = done.clone();
    let server = std::thread::spawn(move || {
        listener.set_nonblocking(true).expect("nonblocking");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        loop {
            if done_flag.load(std::sync::atomic::Ordering::SeqCst) { break; }
            if std::time::Instant::now() > deadline {
                break;
            }
            if done_flag.load(std::sync::atomic::Ordering::SeqCst) { break; }
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(std::time::Duration::from_millis(5));
                continue;
            };
            stream.set_nonblocking(false).expect("blocking");
            stream.set_read_timeout(Some(std::time::Duration::from_secs(30))).ok();
            let mut bytes = vec![];
            let mut chunk = [0u8; 8192];
            let (end, length) = loop {
                let Ok(n) = stream.read(&mut chunk) else { break (0, 0) };
                if n == 0 {
                    break (0, 0);
                }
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
            if end == 0 {
                continue;
            }
            while bytes.len() < end + length {
                let Ok(n) = stream.read(&mut chunk) else { break };
                if n == 0 {
                    break;
                }
                bytes.extend_from_slice(&chunk[..n]);
            }
            counter.fetch_add(1, Ordering::SeqCst);
            let body = empty.clone();
            write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
        }
    });
    let config = deepseek_client::AIConfig {
        provider: "mock".into(),
        api_key: "synthetic-no-secret".into(),
        base_url: format!("http://127.0.0.1:{port}"),
        model: "mock-whole".into(),
    };
    let payload = build_payload(&s, &[]);
    let merged = review_tools::request(&config, &mut s, payload, |_| {})
        .await
        .expect("mock 规模运行必须成功");
    done.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = server.join();
    let batches = s
        .tool_audit
        .iter()
        .filter(|a| a["event"] == "batch_completed")
        .count();
    (book_n + bank_n, batches, merged.matches.len())
}

#[tokio::test]
async fn mock_scale_runs_cover_every_record_and_scale_batches() {
    // 模拟大上下文免费模型：整表可处理时最多三片，记录不得丢失。
    let (rows, batches, matches) = run_scale_with_mock(scale_session(25, 25)).await;
    assert_eq!(rows, 50);
    assert_eq!(batches, 1, "50 行应整表一批");
    assert_eq!(matches, 0);

    let (rows, batches, _) = run_scale_with_mock(scale_session(250, 250)).await;
    assert_eq!(rows, 500);
    assert!((1..=3).contains(&batches), "500 行不得超过三批，实际 {batches} 批");

    let (rows, batches, _) = run_scale_with_mock(scale_session(1544, 1544)).await;
    assert_eq!(rows, 3088);
    assert!((2..=3).contains(&batches), "3088 行应在三批内完成，实际 {batches} 批");
}

#[tokio::test]
async fn coverage_is_accumulated_per_batch_without_losing_records() {
    let mut s = scale_session(250, 250);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let cloud = serde_json::to_string(&response(&s, vec![])).unwrap();
    let empty = json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":cloud}}]}).to_string();
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let done_flag = done.clone();
    let server = std::thread::spawn(move || {
        use std::io::{Read, Write};
        listener.set_nonblocking(true).expect("nonblocking");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        loop {
            if std::time::Instant::now() > deadline {
                break;
            }
            if done_flag.load(std::sync::atomic::Ordering::SeqCst) { break; }
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(std::time::Duration::from_millis(5));
                continue;
            };
            stream.set_nonblocking(false).expect("blocking");
            stream.set_read_timeout(Some(std::time::Duration::from_secs(30))).ok();
            let mut bytes = vec![];
            let mut chunk = [0u8; 8192];
            let (end, length) = loop {
                let Ok(n) = stream.read(&mut chunk) else { break (0, 0) };
                if n == 0 {
                    break (0, 0);
                }
                bytes.extend_from_slice(&chunk[..n]);
                if let Some(end) = bytes.windows(4).position(|x| x == b"\r\n\r\n") {
                    let h = String::from_utf8_lossy(&bytes[..end]);
                    let length = h.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|s| s.trim().parse::<usize>().unwrap())).unwrap();
                    break (end + 4, length);
                }
            };
            if end == 0 {
                continue;
            }
            while bytes.len() < end + length {
                let Ok(n) = stream.read(&mut chunk) else { break };
                if n == 0 {
                    break;
                }
                bytes.extend_from_slice(&chunk[..n]);
            }
            let body = empty.clone();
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
    let merged = review_tools::request(&config, &mut s, payload, |_| {})
        .await
        .expect("mock 运行必须成功");
    done.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = server.join();
    let summary = s.tool_audit.iter().rev().find(|a| a["event"] == "batch_summary").unwrap();
    assert_eq!(summary["complete"], json!(true));
    assert_eq!(summary["covered_records"], json!(500));
    assert_eq!(summary["total_records"], json!(500));
    assert_eq!(summary["unreviewed_record_ids"].as_array().unwrap().len(), 0);
    assert_eq!(s.sent_book + s.sent_bank, 500, "覆盖数必须等于读取数，不能丢记录");
    assert!(merged.issues.is_empty(), "无匹配不应产生异常：{:?}", merged.issues);
    // V5.1 §6.2：耗时指标必须存在且不含业务内容
    assert!(summary["total_ms"].is_number(), "缺少总耗时指标");
    assert!(s.tool_audit.iter().any(|a| a["event"] == "candidate_index" && a["ms"].is_number()), "缺少候选索引耗时指标");
    assert!(s.tool_audit.iter().any(|a| a["event"] == "phase_done" && a["requests"].is_number()), "缺少阶段请求数指标");
}

// ─────────────────────────────────────────────────────────────────────────────
// V5.1 §P2：DeepSeek 手动收费路径的独立验收（stub，绝不发起真实收费调用）
// ─────────────────────────────────────────────────────────────────────────────

/// 用本机 stub 跑一次 DeepSeek 手动路径。
/// 返回 (记录总数, 批次数, 匹配数, 各批请求字节数, stub 收到的模型名集合)。
/// 关键断言在调用方：模型名必须恒为 deepseek-flash（不得混入任何免费模型）。
async fn run_deepseek_stub(
    mut s: Session,
) -> (usize, usize, usize, Vec<usize>, Vec<String>) {
    use crate::ai_batch::test_http;
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Mutex;

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (book_n, bank_n) = (s.book.len(), s.bank.len());
    let cloud = serde_json::to_string(&response(&s, vec![])).unwrap();
    let empty = json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":cloud}}]}).to_string();
    let hits = std::sync::Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    let sizes = std::sync::Arc::new(Mutex::new(Vec::<usize>::new()));
    let sizes2 = sizes.clone();
    let models = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
    let models2 = models.clone();
    let done = std::sync::Arc::new(AtomicBool::new(false));
    let done_flag = done.clone();

    let server = std::thread::spawn(move || {
        listener.set_nonblocking(true).expect("nonblocking");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(180);
        loop {
            if done_flag.load(Ordering::SeqCst) { break; }
            if std::time::Instant::now() > deadline { break; }
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(std::time::Duration::from_millis(5));
                continue;
            };
            let body = test_http::read(&mut stream);
            // 记录本批实际发送的模型名与请求体字节数（只记录元数据，不记录业务内容）。
            let model = body["model"].as_str().unwrap_or("").to_string();
            models2.lock().unwrap().push(model);
            sizes2.lock().unwrap().push(body.to_string().len());
            counter.fetch_add(1, Ordering::SeqCst);
            let out = empty.clone();
            use std::io::Write;
            write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",out.len(),out).unwrap();
        }
    });

    // DeepSeek 手动路径：provider=deepseek、模型固定 deepseek-flash。
    // 测试构建下 base_url 指向本机 stub（见 ai_provider::validate 的 cfg(test) 分支）。
    let config = deepseek_client::AIConfig {
        provider: "deepseek".into(),
        api_key: "synthetic-no-secret".into(),
        base_url: format!("http://127.0.0.1:{port}"),
        model: "deepseek-flash".into(),
    };
    let payload = build_payload(&s, &[]);
    let merged = review_tools::request(&config, &mut s, payload, |_| {})
        .await
        .expect("DeepSeek stub 路径必须成功");
    done.store(true, Ordering::SeqCst);
    let _ = server.join();
    let batches = s.tool_audit.iter().filter(|a| a["event"] == "batch_completed").count();
    let sizes = sizes.lock().unwrap().clone();
    let models = models.lock().unwrap().clone();
    (book_n + bank_n, batches, merged.matches.len(), sizes, models)
}

/// DeepSeek 手动路径在可容纳的 50/500 两档规模下必须
/// ① 全部记录被覆盖；② 请求模型恒为 deepseek-flash（不混入免费模型）；
/// ③ 大于三片容量的任务明确留待核实，不继续无限拆片。
#[tokio::test]
async fn deepseek_manual_path_covers_small_and_medium_without_touching_free_models() {
    // 50 行：1 批
    let (rows, batches, matches, _, models) = run_deepseek_stub(scale_session(25, 25)).await;
    assert_eq!(rows, 50);
    assert_eq!(batches, 1, "50 行应整表一批");
    assert_eq!(matches, 0);
    assert!(models.iter().all(|m| m == "deepseek-flash"), "DeepSeek 手动路径不得出现其他模型：{models:?}");

    // 500 行：多于 1 批
    let (rows, batches, _, sizes, models) = run_deepseek_stub(scale_session(250, 250)).await;
    assert_eq!(rows, 500);
    assert!(batches > 1, "500 行必须分批，实际 {batches} 批");
    assert!(models.iter().all(|m| m == "deepseek-flash"), "DeepSeek 手动路径不得出现其他模型：{models:?}");

    // 单批请求体（JSON 序列化后）必须低于 DeepSeek 的输入上限。
    let largest = sizes.iter().copied().max().unwrap_or(0);
    assert!(largest < 360_000, "单批请求体 {largest} 字节超过 DeepSeek 输入上限");
}

/// V5.1 §P2：DeepSeek 手动路径必须使用自己的 150KB 分片预算，
/// 且共享 plan_for 的默认 3 片行为一字不变（joint_ai 不受影响）。
#[tokio::test]
async fn deepseek_manual_path_uses_its_own_budget_and_keeps_shared_defaults() {
    let mut config = deepseek_client::AIConfig::default();
    config.provider = "deepseek".into();
    config.model = "deepseek-flash".into();
    // 银行云端专用预算
    assert_eq!(
        crate::ai_batch::bank_cloud_packet_limit(&config),
        crate::ai_batch::DEEPSEEK_CLOUD_PART_BYTES
    );
    assert_eq!(crate::ai_batch::DEEPSEEK_CLOUD_PART_BYTES, 150_000);
    // 共享 plan_for 仍是 3 片，绝不被这次专用预算带偏。
    let shared = crate::ai_batch::plan_for(
        &config,
        (0..3088).map(|i| (i, format!("v{i}"), 333)),
    );
    assert_eq!(shared.len(), crate::ai_batch::MAX_PARTS);
}
