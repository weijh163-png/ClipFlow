use super::*;

struct Fixture(std::path::PathBuf);
impl Fixture {
    fn csv(rows: &[&[&str]]) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!("2026-09-recon-regression-{}-{}.csv", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let mut writer = csv::WriterBuilder::new().flexible(true).from_path(&path).unwrap();
        for row in rows { writer.write_record(*row).unwrap(); }
        writer.flush().unwrap();
        Self(path)
    }
    fn path(&self) -> &str { self.0.to_str().unwrap() }
}
impl Drop for Fixture { fn drop(&mut self) { let _ = std::fs::remove_file(&self.0); } }

fn rec(date: &str, amount: f64, direction: &str, summary: &str) -> Rec {
    Rec { date: date.into(), amount, direction: direction.into(), summary: summary.into(), voucher_no: "记-0001".into(), counterparty: String::new(), raw: vec![], source:None }
}
#[test]
fn enterprise_narrative_cumulative_is_not_a_footer_and_keeps_evidence() {
    let f=Fixture::csv(&[&["日期","凭证号","摘要","借方","贷方","付款人名称"],&["20260901","记-1","累计收到安工大项目款","100","","安徽工业大学"]]);
    let rows=parse_enterprise(f.path()).unwrap();assert_eq!(rows.len(),1);assert_eq!(rows[0].counterparty,"安徽工业大学");
    let origin=rows[0].source.as_ref().unwrap();assert_eq!(origin.row,2);assert_eq!(origin.cells[2],"累计收到安工大项目款");
}
#[test]
fn enterprise_conflicting_or_invalid_money_cannot_be_silently_selected() {
    for (debit,credit) in [("10","20"),("NaN",""),("bad",""),("-10",""),("1.001","")] {
        let f=Fixture::csv(&[&["日期","凭证号","摘要","借方","贷方"],&["20260901","记-1","收款",debit,credit]]);
        assert!(parse_enterprise(f.path()).is_err());
    }
}
fn options(days: i64) -> ReconOptions {
    ReconOptions { key_col: None, amount_col: None, date_col: None, tolerance: Some(0.5), date_tolerance: Some(days) }
}
fn reconcile(book: &[Rec], bank: &[Rec], days: i64) -> MatchResult {
    reconcile_records(book, bank, &options(days), &EntityDB::default()).unwrap()
}

#[test]
fn debit_credit_overrides_payment_names_and_refund_words() {
    let input = Fixture::csv(&[
        &["月", "日", "凭证号", "摘要", "借方", "贷方"],
        &["9", "1", "记-0341", "拉卡拉支付股份有限公司20260901", "13014.64", ""],
        &["9", "1", "记-0342", "收到迅付信息", "727", ""],
        &["9", "1", "记-0343", "收到随行付支付有限公司", "1251.74", ""],
        &["9", "11", "记-5130", "支付工资失败退回", "1878.38", ""],
        &["9", "15", "记-5126", "电信托收监控网费", "", "4827.23"],
        &["9", "20", "记-4027", "健康证报销（财政电子收据）", "", "85"],
        &["9", "3", "记-1519", "采购收碗车", "", "15000"],
        &["9", "30", "记-3007", "收到保险赔款，部分支付给员工", "", "14056.36"],
    ]);
    let book = parse_enterprise(input.path()).unwrap();
    assert_eq!(book.iter().map(|r| r.direction.as_str()).collect::<Vec<_>>(), vec!["in","in","in","in","out","out","out","out"]);
    let bank = book.iter().cloned().collect::<Vec<_>>();
    assert_eq!(reconcile(&book, &bank, 0).summary.matched_count, 8);
}

#[test]
fn unlabeled_month_day_columns_are_inferred_without_changing_posting_date() {
    let input = Fixture::csv(&[
        &["", "", "凭证号", "", "", "借方", "贷方"],
        &["09", "29", "记-0341", "记-0341", "拉卡拉支付股份有限公司20260901", "13014.64", ""],
        &["09", "30.0", "记-0342", "记-0342", "收到随行付支付有限公司", "727", ""],
    ]);
    let book = parse_enterprise(input.path()).unwrap();
    assert_eq!(book[0].date, "2026-09-29");
    assert_eq!(book[1].date, "2026-09-30");
    assert_eq!(book[0].summary, "拉卡拉支付股份有限公司20260901");
    assert_eq!(book[0].voucher_no, "记-0341");
}

#[test]
fn invalid_or_ambiguous_dates_are_not_silently_replaced() {
    for day in ["31", "", "2.5"] {
        let input = Fixture::csv(&[
            &["月", "日", "凭证号", "摘要", "借方", "贷方"],
            &["9", day, "记-0001", "收到货款", "100", ""],
        ]);
        assert!(parse_enterprise(input.path()).unwrap_err().contains("第2行日期无效"));
    }
    let input = Fixture::csv(&[
        &["", "", "凭证号", "摘要", "借方", "贷方"],
        &["101", "200", "记-0001", "收到货款", "100", ""],
        &["102", "201", "记-0002", "收到货款", "200", ""],
    ]);
    assert!(parse_enterprise(input.path()).unwrap_err().contains("未能识别日期列"));
}

#[test]
fn complete_date_column_and_excel_serial_dates_are_supported() {
    let input = Fixture::csv(&[
        &["凭证日期", "摘要", "借方", "贷方"],
        &["2026/9/1", "收到货款", "100", ""],
        &["2026-09-02", "支付采购款", "", "200"],
    ]);
    let book = parse_enterprise(input.path()).unwrap();
    assert_eq!(book[0].date, "2026-09-01");
    assert_eq!(book[1].date, "2026-09-02");
    assert_eq!(normalized_date("46266").as_deref(), Some("2026-09-01"));
    assert_eq!(normalized_date("20260230"), None);
}

#[test]
fn bank_dates_are_validated_and_signed_amounts_are_preserved() {
    let input = Fixture::csv(&[
        &["交易日期", "交易类型", "交易金额", "付款人", "收款人", "附言"],
        &["20260901", "来账", "100", "支付公司", "企业", "借贷支付退款"],
        &["20260902", "来账", "-200", "企业", "供应商", "收到款项入账"],
    ]);
    let bank = parse_bank(input.path()).unwrap();
    assert_eq!(bank[0].direction, "in");
    assert_eq!(bank[1].direction, "out");
    assert_eq!(bank[1].date, "2026-09-02");
    let invalid = Fixture::csv(&[
        &["交易日期", "交易类型", "交易金额"],
        &["", "来账", "100"],
    ]);
    assert!(parse_bank(invalid.path()).unwrap_err().contains("第2行日期无效"));
}

#[test]
fn amount_only_matching_obeys_date_window() {
    for (summary, bank_summary, amount) in [("货款","货款",100.3), ("甲乙丙","丁戊己",100.0), ("","",100.0)] {
        let book = [rec("2026-09-01", 100.0, "in", summary)];
        let bank = [rec("2026-09-05", amount, "in", bank_summary)];
        let result = reconcile(&book, &bank, 3);
        assert_eq!(result.summary.matched_count, 0);
        assert_eq!(result.summary.unmatched_book, 1);
        assert_eq!(result.summary.unmatched_bank, 1);
        if amount == 100.0 {
            assert_eq!(result.same_amount_groups.len(), 1);
            assert_eq!(result.same_amount_groups[0].exception_type, "needs_review");
        }
    }
    assert_eq!(reconcile(&[rec("2026-09-01",100.0,"in","货款")], &[rec("2026-09-04",100.0,"in","货款")],3).summary.matched_count,1);
    assert_eq!(reconcile(&[rec("",100.0,"in","")], &[rec("2026-09-01",100.0,"in","")],i64::MAX).summary.matched_count,0);
}

#[test]
fn exact_amounts_are_reserved_before_tolerance_matches() {
    let book = [rec("2026-09-01", 100.3, "in", "货款"), rec("2026-09-01", 100.0, "in", "不同摘要")];
    let bank = [rec("2026-09-01", 100.0, "in", "货款"), rec("2026-09-01", 100.3, "in", "另一摘要")];
    let result = reconcile(&book, &bank, 3);
    assert_eq!(result.summary.matched_count,2);
    assert!(result.matched.iter().all(|m| m.diff == 0.0));
    assert_eq!(result.matched[0].book_row[0], "2026-09-01");
    assert_eq!(result.matched[0].bank_row[0], "2026-09-01");
}

#[test]
fn approximate_amount_without_summary_evidence_stays_unmatched() {
    let result = reconcile(&[rec("2026-09-01",100.0,"in","")], &[rec("2026-09-01",100.3,"in","")],3);
    assert_eq!(result.summary.matched_count,0);
}

#[test]
fn opposite_cash_flow_directions_never_match() {
    let result = reconcile(&[rec("2026-09-01",100.0,"in","货款")], &[rec("2026-09-01",100.0,"out","货款")],30);
    assert_eq!(result.summary.matched_count,0);
}

#[test]
fn split_payments_are_suggestions_not_automatic_writeoffs() {
    let book = [rec("2026-09-22",17713.62,"out","材料费")];
    let bank = [rec("2026-09-22",4943.52,"out","货款"),rec("2026-09-22",12770.10,"out","货款")];
    let result = reconcile(&book,&bank,30);
    assert_eq!(result.summary.matched_count,0);
    assert_eq!(result.summary.unmatched_book,1);
    assert_eq!(result.summary.unmatched_bank,2);
    assert_eq!(result.split_candidates.len(),1);
    assert_eq!(result.split_candidates[0].bank_items.len(),2);
    assert_eq!(reconcile(&[rec("2026-01-01",17713.62,"out","材料费")],&bank,30).split_candidates.len(),0);
    let mut different_direction = bank.clone(); different_direction[1].direction = "in".into();
    assert_eq!(reconcile(&book,&different_direction,30).split_candidates.len(),0);
    let mut different_day = bank.clone(); different_day[1].date = "2026-09-23".into();
    assert_eq!(reconcile(&book,&different_day,30).split_candidates.len(),0);
    assert_eq!(reconcile(&[rec("2026-09-22",9887.04,"out","材料费")],&bank[..1],30).split_candidates.len(),0);
}

// Opt-in source replay: never checks private workbooks into the repository.
#[test]
#[ignore = "Set RECON_BOOK_FILE and RECON_BANK_FILE to the September regression workbooks"]
fn september_source_workbooks() {
    let book = parse_enterprise(&std::env::var("RECON_BOOK_FILE").expect("RECON_BOOK_FILE")).unwrap();
    let bank = parse_bank(&std::env::var("RECON_BANK_FILE").expect("RECON_BANK_FILE")).unwrap();
    let cloud=crate::cloud_reconciliation::prepare(&std::env::var("RECON_BOOK_FILE").unwrap(),&std::env::var("RECON_BANK_FILE").unwrap(),&options(30),&crate::deepseek_client::AIConfig::default()).unwrap();
    assert!(cloud.parser_errors.is_empty(),"{:?}",cloud.parser_errors);
    assert!(cloud.parse_findings.is_empty(),"{:?}",cloud.parse_findings);
    assert!(cloud.book.iter().chain(&cloud.bank).all(|r|r.source.is_some()));
    assert_eq!((book.len(),bank.len()),(1543,1545));
    assert!(book.iter().all(|r| r.date.starts_with("2026-09-")));
    assert_eq!(book.iter().filter(|r|r.direction=="in").count(),773);
    assert_eq!(book.iter().filter(|r|r.direction=="in").map(|r|to_cents(r.amount)).sum::<i64>(),2_422_291_317);
    let result = reconcile(&book,&bank,30);
    assert_eq!(result.summary.matched_count,1541);
    assert_eq!((result.unmatched_book.len(),result.unmatched_bank.len()),(2,4));
    assert!(result.unmatched_bank.iter().all(|r|r.direction=="out"));
    assert_eq!(result.split_candidates.len(),2);
    assert!(result.matched.iter().all(|r|r.diff == 0.0 && within_date_tolerance(&r.book_row[0], &r.bank_row[0],30)));
    println!("September replay: {}",serde_json::to_string(&result.summary).unwrap());
    if let Ok(path) = std::env::var("RECON_RESULT_FILE") {
        std::fs::write(path, serde_json::to_string_pretty(&result).unwrap()).unwrap();
    }
}

#[test]
fn semantic_exact_matching_allows_booking_lag_without_changing_dates() {
    let result = reconcile(&[rec("2026-10-01",100.0,"in","安徽工业大学食堂服务款")], &[rec("2026-08-01",100.0,"in","安徽工业大学食堂服务款")],3);
    assert_eq!(result.summary.matched_count,1);
    assert_eq!(result.matched[0].match_type,"l0_semantic");
    assert_eq!(result.matched[0].book_row[0],"2026-10-01");
    assert_eq!(result.matched[0].bank_row[0],"2026-08-01");
}
#[test]
fn confirmed_alias_matches_exact_amount_across_dates_without_flipping_direction(){
    let book=rec("2026-10-01",100.0,"in","收到安工大项目款");
    let mut bank=rec("2026-08-01",100.0,"in","");bank.counterparty="安徽工业大学".into();
    let learned=vec![("安徽工业大学".into(),"安工大".into(),"in".into())];
    let result=reconcile_records_with_aliases(&[book.clone()],&[bank.clone()],&options(3),&EntityDB::default(),&learned).unwrap();
    assert_eq!(result.matched.len(),1);assert_eq!(result.matched[0].match_type,"learned_alias");
    bank.direction="out".into();
    let wrong=reconcile_records_with_aliases(&[book],&[bank],&options(3),&EntityDB::default(),&learned).unwrap();
    assert_eq!(wrong.matched.len(),0);
}
