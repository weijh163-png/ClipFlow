use super::*;
pub(super) fn e(id: &str, side: &str, cents: i64, tax: i64) -> Entry {
    Entry {
        id: id.into(),
        side: side.into(),
        file: "test".into(),
        sheet: "sheet".into(),
        row: 1,
        cells: vec![],
        date: "2026-09-01".into(),
        voucher: id.into(),
        party: "测试大学".into(),
        project: "食堂".into(),
        period: "2026-09".into(),
        summary: "测试大学食堂款".into(),
        cents,
        tax,
        gross: cents + tax,
        debit: 0,
        credit: cents,
        account: String::new(),
        red_ref: String::new(),
        excluded: String::new(),
    }
}
pub(super) fn session(entries: Vec<Entry>) -> Review {
    Review {
        id: "test".into(),
        created: String::new(),
        entries,
        files: vec![],
        groups: vec![],
        notices: vec![],
        originals: vec![],
        ai_audit: vec![],
        subjects: vec![],
        learned_rules: vec![],
    }
}
fn group(dim: &str, ii: &[&str], bb: &[&str]) -> Group {
    Group {
        id: "g".into(),
        dimension: dim.into(),
        invoice_ids: ii.iter().map(|s| s.to_string()).collect(),
        ledger_ids: bb.iter().map(|s| s.to_string()).collect(),
        reason: "已核实同一业务".into(),
        status: "suggested".into(),
        origin: "test".into(),
    }
}
#[test]
fn exact_signed_money() {
    assert_eq!(money("- 4,000.00").unwrap(), -400000);
    assert_eq!(money("100.0100").unwrap(), 10001);
    assert!(money("1.001").is_err());
    assert!(money("NaN").is_err());
    assert!(money("1e6").is_err());
    assert!(money("--100").is_err());
}
fn comparison_fixture() -> WorkbookSnapshot {
    WorkbookSnapshot{filename:"普通文件.xlsx".into(),sha256:"0123456789abcdef0123".into(),sheets:vec![source_workbook::SheetSnapshot{name:"结果".into(),row_start:1,column_start:1,rows:vec![vec!["组号","匹配类型","账行凭证号","账侧摘要","账侧税额","票侧发票号","票侧购方","票侧税额"].into_iter().map(str::to_string).collect(),vec!["1","1:N","记-1","税额","100","12345","甲方","40"].into_iter().map(str::to_string).collect(),vec!["1","1:N","记-1","税额","100","67890","乙方","60"].into_iter().map(str::to_string).collect()]}]}
}
#[test]
fn comparison_result_is_not_treated_as_repeated_source_ledger() {
    let w=comparison_fixture();
    for side in ["tax","income","invoice"] {
        let error=parse(&w,side).unwrap_err();
        assert!(error.contains("差异比对报告")&&error.contains("原始明细"));
        assert!(error.contains(source_label(side)));
        assert!(!error.contains(&format!("{side}有效明细")));
    }
}
#[test]
fn raw_tax_sheet_is_accepted_even_when_filename_or_other_sheets_are_reports() {
    let mut w=comparison_fixture();w.filename="销项税额差异比对表.xlsx".into();
    let mut rows=vec![vec![String::new();17];4];
    rows[0][0]="22210101/应交税费/销项税额 2026.09-2026.09".into();
    rows[1][4]="期初".into();rows[1][14]="平".into();rows[1][15]="0".into();
    for (i,v) in [(0,"09"),(1,"01"),(2,"记-1"),(4,"测试销项税额"),(11,"600"),(14,"贷"),(15,"600")] {rows[2][i]=v.into();}
    rows[3][4]="本月合计".into();rows[3][11]="600".into();
    w.sheets.push(source_workbook::SheetSnapshot{name:"原始账套".into(),row_start:1,column_start:1,rows});
    let (entries,info)=parse(&w,"tax").unwrap();assert_eq!(entries.len(),1);assert_eq!(info.count,1);assert_eq!(info.cents,60000);assert_eq!(entries[0].credit,60000);assert_eq!(entries[0].debit,0);
}
#[test]
#[ignore = "explicit local private Excel format verification; no network or database"]
fn real_tax_source_formats_and_comparison_report() {
    for variable in ["JOINT_TAX_TEMPLATE","JOINT_TAX_PASTED"] {
        let path=std::env::var(variable).unwrap();let workbook=source_workbook::read(&path).unwrap();
        let (entries,info)=parse(&workbook,"tax").unwrap();assert_eq!(info.count,119);assert_eq!(info.cents,39733615);
        assert!(entries.iter().all(|e|e.cents==e.credit-e.debit));
        println!("{variable}: parsed={} cents={}",info.count,info.cents);
    }
    let workbook=source_workbook::read(&std::env::var("JOINT_TAX_REPORT").unwrap()).unwrap();
    let error=parse(&workbook,"tax").unwrap_err();assert!(error.contains("差异比对报告"));assert!(error.contains("销项税额明细.xls"));assert!(!error.contains("tax"));
    println!("Comparison report: correctly distinguished from raw tax ledger");
}
#[test]
fn all_four_cardinalities_and_lag() {
    for (iv, bk) in [
        (vec![100], vec![100]),
        (vec![100], vec![60, 40]),
        (vec![60, 40], vec![100]),
        (vec![70, 30], vec![60, 40]),
    ] {
        let mut rows = vec![];
        for (i, n) in iv.iter().enumerate() {
            rows.push(e(&format!("i{i}"), "invoice", *n, 0));
        }
        for (i, n) in bk.iter().enumerate() {
            let mut r = e(&format!("b{i}"), "income", *n, 0);
            r.date = "2025-01-01".into();
            rows.push(r);
        }
        let mut s = session(rows);
        local_rules::apply(&mut s);
        assert!(s
            .groups
            .iter()
            .any(|g| g.invoice_ids.len() == iv.len() && g.ledger_ids.len() == bk.len()));
        assert!(s.groups.iter().all(|g| g.status == "confirmed"));
    }
}
#[test]
fn dimension_occupancy_and_undo() {
    let mut s = session(vec![
        e("i", "invoice", 100, 6),
        e("b", "income", 100, 0),
        e("t", "tax", 6, 0),
    ]);
    let mut g = group("income", &["i"], &["b"]);
    assert!(check(&s, &g).is_ok());
    g.status = "confirmed".into();
    s.groups.push(g);
    let mut other = group("income", &["i"], &["b"]);
    other.id = "other".into();
    assert!(check(&s, &other).is_err());
    assert!(check(&s, &group("tax", &["i"], &["t"])).is_ok());
    s.groups[0].status = "suggested".into();
    assert!(check(&s, &other).is_ok());
}
#[test]
fn invalid_ids_sides_amounts_and_exclusions_rejected() {
    let mut s = session(vec![e("i", "invoice", 100, 0), e("b", "income", 99, 0)]);
    assert!(check(&s, &group("income", &["i"], &["b"])).is_err());
    s.entries[1].cents = 100;
    assert!(check(&s, &group("income", &["i", "i"], &["b"])).is_err());
    assert!(check(&s, &group("income", &["missing"], &["b"])).is_err());
    assert!(check(&s, &group("tax", &["i"], &["b"])).is_err());
    s.entries[1].excluded = "结转".into();
    assert!(check(&s, &group("income", &["i"], &["b"])).is_err());
}
#[test]
fn different_party_same_amount_is_automatically_passed() {
    let mut b = e("b", "income", 100, 0);
    b.party = "另一家公司".into();
    b.summary = "另一家公司".into();
    let mut s = session(vec![e("i", "invoice", 100, 0), b]);
    local_rules::apply(&mut s);
    assert_eq!(s.groups.len(),1);
    assert_eq!(s.groups[0].status,"confirmed");
}
#[test]
fn negative_credit_and_same_amount_are_allocated_once() {
    let mut s = session(vec![
        e("i", "invoice", -100, -6),
        e("b1", "income", -100, 0),
        e("b2", "income", -100, 0),
    ]);
    local_rules::apply(&mut s);
    assert_eq!(
        s.groups
            .iter()
            .filter(|g| g.invoice_ids == vec!["i"] && g.ledger_ids.len() == 1)
            .count(),
        1
    );
    assert!(s.groups.iter().all(|g| g.status == "confirmed"));
}
#[test]
#[ignore = "local private fixture, only run explicitly"]
fn real_four_workbooks() {
    let invoice = std::env::var("JOINT_INVOICE").unwrap();
    let income = vec![
        std::env::var("JOINT_INCOME1").unwrap(),
        std::env::var("JOINT_INCOME2").unwrap(),
    ];
    let tax = vec![std::env::var("JOINT_TAX").unwrap()];
    let s = prepare(invoice, income, tax).unwrap();
    for (side, count, sum) in [
        ("invoice", 404, 1653174292i64),
        ("income", 405, 1648750396),
        ("tax", 119, 39733615),
    ] {
        let r: Vec<_> = s
            .entries
            .iter()
            .filter(|e| e.side == side && e.excluded.is_empty())
            .collect();
        assert_eq!(r.len(), count);
        assert_eq!(r.iter().map(|e| e.cents).sum::<i64>(), sum);
    }
    assert_eq!(
        s.entries.iter().filter(|e| !e.excluded.is_empty()).count(),
        100
    );
    let invoice = s
        .entries
        .iter()
        .find(|e| e.voucher == std::env::var("JOINT_BATCH_INVOICE").expect("private fixture invoice number"))
        .unwrap();
    for dim in ["income", "tax"] {
        assert!(s.groups.iter().any(|g| g.dimension == dim
            && g.invoice_ids == vec![invoice.id.clone()]
            && g.ledger_ids.len() == 2
            && g.ledger_ids.iter().all(|id| s
                .entries
                .iter()
                .find(|e| e.id == *id)
                .unwrap()
                .voucher
                == "记-0494")));
    }
    // This export omits one revenue account row present in the pasted version.
    // Assert the actual residual, not incidental wording in an import notice.
    let unused:Vec<_>=s.entries.iter().filter(|e|e.excluded.is_empty()&&(e.side=="invoice"||e.side=="income")&&!s.groups.iter().any(|g|g.dimension=="income"&&g.status=="confirmed"&&(g.invoice_ids.contains(&e.id)||g.ledger_ids.contains(&e.id)))).collect();
    assert_eq!(unused.len(),1);
    assert_eq!(unused[0].side,"invoice");
    assert_eq!(unused[0].cents,4423896);
    println!(
        "records={} groups={} notices={}",
        s.entries.len(),
        s.groups.len(),
        s.notices.len()
    );
    if let Ok(path) = std::env::var("JOINT_REPORT") {
        std::fs::write(path, serde_json::to_vec(&s).unwrap()).unwrap();
    }
}

#[test]
fn template_sign_and_balance_regressions() {
    let rows = vec![
        vec![
            "科目：",
            "",
            "600102/主营业务收入/餐饮收入",
            "2026.09-2026.09",
        ],
        vec![
            "", "", "", "", "期初", "", "", "", "", "", "", "", "", "", "平", "", "",
        ],
        vec![
            "09",
            "01",
            "记-1",
            "记-1",
            "应收测试大学-食堂",
            "",
            "",
            "",
            "",
            "",
            "",
            "100.00",
            "",
            "",
            "贷",
            "100.00",
            "100.00",
        ],
        vec![
            "09",
            "02",
            "记-2",
            "记-2",
            "应收测试大学-食堂红冲",
            "",
            "",
            "",
            "",
            "",
            "",
            "- 20.00",
            "",
            "",
            "贷",
            "80.00",
            "80.00",
        ],
        vec![
            "09",
            "03",
            "记-3",
            "记-3",
            "应收测试大学-冲减收入",
            "",
            "",
            "10.00",
            "",
            "",
            "",
            "",
            "",
            "",
            "贷",
            "70.00",
            "70.00",
        ],
        vec![
            "",
            "",
            "",
            "",
            "本月合计",
            "",
            "",
            "10.00",
            "",
            "",
            "",
            "80.00",
        ],
    ];
    let mut w = WorkbookSnapshot {
        filename: "fixture.xls".into(),
        sha256: "0123456789abcdef0123".into(),
        sheets: vec![source_workbook::SheetSnapshot {
            name: "明细".into(),
            row_start: 1,
            column_start: 1,
            rows: rows
                .into_iter()
                .map(|r| r.into_iter().map(str::to_string).collect())
                .collect(),
        }],
    };
    let (rows, info) = parse(&w, "income").unwrap();
    assert_eq!(info.cents, 7000);
    assert_eq!(
        rows.iter().map(|e| e.cents).collect::<Vec<_>>(),
        vec![10000, -2000, -1000]
    );
    w.sheets[0].rows[3][15] = "81".into();
    assert!(parse(&w, "income").unwrap_err().contains("余额"));
}
#[test]
fn zero_vat_and_tax_only_cannot_claim_revenue() {
    let s = session(vec![e("i", "invoice", 100, 0), e("t", "tax", 0, 0)]);
    assert!(check(&s, &group("tax", &["i"], &["t"])).is_err());
}

#[test]
fn manual_confirmation_accepts_any_difference_and_preserves_source_amounts() {
    for (last_amount, difference) in [(27359, 0), (27358, -1), (10000, -17359), (50000, 22641)] {
        let mut s = session(vec![
            e("invoice", "invoice", 133019, 7981),
            e("book1", "income", 86792, 0),
            e("book2", "income", 18868, 0),
            e("book3", "income", last_amount, 0),
        ]);
        let source = serde_json::to_value(&s.entries).unwrap();
        let mut manual = group("income", &["invoice"], &["book1", "book2", "book3"]);
        manual.status = "confirmed".into();
        for origin in ["local_auto", "ai"] {
            manual.origin = origin.into();
            assert_eq!(check(&s, &manual).is_ok(), difference == 0);
        }

        manual.origin = "manual".into();
        add_manual_group(&mut s, manual.clone()).unwrap();
        let expected_origin = if difference == 0 { "manual" } else { MANUAL_AMOUNT_OVERRIDE };
        assert_eq!(s.groups[0].origin, expected_origin);
        if difference != 0 {
            let reason = &s.groups[0].reason;
            assert!(reason.contains("133019 分"));
            assert!(reason.contains(&format!("账套合计 {} 分", 133019 + difference)));
            assert!(reason.contains(&format!("账套减发票 {difference:+} 分")));
        }
        manual.id = "duplicate".into();
        assert!(add_manual_group(&mut s, manual).is_err());
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE sessions(id TEXT PRIMARY KEY, created TEXT, body TEXT)")
            .unwrap();
        save(&c, &s).unwrap();
        let mut restored = load(&c, &s.id).unwrap();
        rerun_local(&mut restored);
        assert_eq!(restored.groups.len(), 1);
        assert_eq!(restored.groups[0].origin, expected_origin);
        assert_eq!(restored.groups[0].status, "confirmed");
        assert_eq!(serde_json::to_value(&restored.entries).unwrap(), source);
    }
}

#[test]
fn explicit_red_reference_preserves_source_rows() {
    let mut red = e("r", "invoice", -100, -6);
    red.red_ref = "i".into();
    let mut s = session(vec![e("i", "invoice", 100, 6), red]);
    local_rules::apply(&mut s);
    assert_eq!(s.entries.len(), 2);
    assert_eq!(s.groups.len(),2);
    assert!(s.groups.iter().all(|g|g.origin=="invoice_offset" && g.ledger_ids.is_empty()));
}

#[test]
fn local_rerun_preserves_manual_confirmation_and_source_facts() {
    let mut s=session(vec![e("i1","invoice",100,6),e("i2","invoice",200,12),e("b1","income",100,0),e("b2","income",200,0)]);
    let mut manual=group("income",&["i1"],&["b1"]);manual.status="confirmed".into();manual.origin="manual".into();manual.id="manual-kept".into();s.groups.push(manual);
    let before=serde_json::to_value(&s.entries).unwrap();
    rerun_local(&mut s);
    assert_eq!(s.groups.iter().filter(|g|g.id=="manual-kept").count(),1);
    assert_eq!(s.groups.iter().filter(|g|g.status=="confirmed").count(),2);
    assert_eq!(serde_json::to_value(&s.entries).unwrap(),before);
    rerun_local(&mut s);
    assert_eq!(s.groups.len(),2);
    assert_eq!(s.groups.iter().flat_map(|g|&g.invoice_ids).collect::<HashSet<_>>().len(),2);
}
