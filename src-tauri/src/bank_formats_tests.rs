use super::*;
fn rows(data: &[&[&str]]) -> Vec<Vec<String>> {
    data.iter()
        .map(|r| r.iter().map(|s| s.to_string()).collect())
        .collect()
}
// Synthetic Excel field contracts, not real customer Minsheng statements.
#[test]
fn minsheng_fields_preserve_signed_amount_and_original_peer() {
    let data = rows(&[
        &["民生银行个人账户对账单"],
        &[
            "凭证类型",
            "凭证号码",
            "交易时间",
            "摘要",
            "交易金额",
            "账户余额",
            "现转标志",
            "交易渠道",
            "交易机构",
            "对方户名/账号",
            "对方行名",
        ],
        &[
            "",
            "V001",
            "20260901121030",
            "收到退款",
            "-1,234.56",
            "",
            "转",
            "",
            "",
            "甲公司/001234",
            "",
        ],
        &[
            "",
            "V002",
            "2026-09-02T13:00:00",
            "支付借款",
            "2000",
            "",
            "转",
            "",
            "",
            "乙公司/005678",
            "",
        ],
    ]);
    let (r, p) = rows_to_records(&data, "民生测试").unwrap();
    assert_eq!(p.format, "民生银行账户明细格式");
    assert_eq!((p.income, p.expense), (2000.0, 1234.56));
    assert_eq!(r[0].date, "2026-09-01");
    assert_eq!(r[0].direction, "out");
    assert_eq!(r[0].voucher_no, "V001");
    assert_eq!(r[0].counterparty, "甲公司/001234");
    assert_eq!(r[1].direction, "in");
}
#[test]
fn excel_contracts_from_china_bean_preserve_currency_and_attachments() {
    let data = rows(&[
        &[
            "序号",
            "摘要",
            "币别",
            "钞汇",
            "交易日期",
            "交易金额",
            "账户余额",
            "交易地点/附言",
            "对方账号与户名",
        ],
        &[
            "1",
            "收款",
            "人民币元",
            "",
            "20260901",
            "-90",
            "",
            "附言原文",
            "001/甲",
        ],
        &["2", "付款", "CNY", "", "20260902", "80", "", "", "002/乙"],
    ]);
    let (r, _) = rows_to_records(&data, "建行").unwrap();
    assert_eq!(r[0].summary, "收款 | 附言原文");
    assert_eq!(r[0].counterparty, "001/甲");
    assert_eq!(r[0].direction, "out");
    let icbc = rows(&[
        &["交易日期", "收入/支出金额", "对方户名"],
        &["20260901", "-123", "甲"],
    ]);
    assert_eq!(
        rows_to_records(&icbc, "工行").unwrap().0[0].direction,
        "out"
    );
}
#[test]
fn split_columns_and_flags_must_agree() {
    let mut data = rows(&[
        &["日期", "收入", "支出", "借/贷", "摘要"],
        &["20260901", "20", "0", "贷", "支付"],
    ]);
    assert_eq!(
        rows_to_records(&data, "sheet").unwrap().0[0].direction,
        "in"
    );
    data[1][3] = "借".into();
    assert!(rows_to_records(&data, "sheet")
        .unwrap_err()
        .contains("冲突"));
    data[1][3] = "未知".into();
    assert!(rows_to_records(&data, "sheet").is_err());
}
#[test]
fn minsheng_credit_card_schema_is_not_deposit_statement() {
    let data = rows(&[
        &["交易日", "记账日", "卡号末四位", "授权码", "金额", "摘要"],
        &["0104", "20260104", "1234", "", "-88.88", "消费"],
    ]);
    assert!(rows_to_records(&data, "sheet")
        .unwrap_err()
        .contains("信用卡"));
}
#[test]
fn compact_timestamp_checks_calendar_and_time() {
    assert_eq!(normalized_date("20260930125959"), Some("2026-09-30".into()));
    assert_eq!(normalized_date("20260230125959"), None);
    assert_eq!(normalized_date("20260930255959"), None);
}
#[test]
fn bocom_split_keeps_direction_despite_summary_and_checks_footer() {
    let data = rows(&[
        &["查询账号:", "0000"],
        &[
            "交易时间",
            "借方发生额（支出）",
            "贷方发生额（收入）",
            "对方户名",
            "摘要",
        ],
        &["2026-09-01 14:12:23", "100", "0", "甲", "收到货款"],
        &["2026-09-02 14:12:23", "0", "200", "乙", "支付累计款"],
        &[
            "借方交易笔数",
            "1",
            "借方交易金额",
            "100",
            "贷方交易笔数",
            "1",
            "贷方交易金额",
            "200",
        ],
    ]);
    let (r, p) = rows_to_records(&data, "sheet").unwrap();
    assert_eq!(r.len(), 2);
    assert_eq!(r[0].direction, "out");
    assert_eq!(r[1].direction, "in");
    assert_eq!(r[1].summary, "支付累计款");
    assert_eq!(p.income, 200.0);
    let mut bad = data;
    bad[4][3] = "99".into();
    assert!(rows_to_records(&bad, "sheet")
        .unwrap_err()
        .contains("汇总不一致"));
}
#[test]
fn icbc_uses_booked_amount_not_original_currency() {
    let data = rows(&[
        &[
            "交易日期",
            "交易金额(收入)",
            "交易金额(支出)",
            "记账金额(收入)",
            "记账金额(支出)",
            "摘要",
        ],
        &["2026-09-01", "", "20", "", "140", "退回"],
    ]);
    let (r, _) = rows_to_records(&data, "sheet").unwrap();
    assert_eq!(r[0].amount, 140.0);
    assert_eq!(r[0].direction, "out");
}
#[test]
fn icbc_corporate_statement_uses_transaction_day_with_separate_time() {
    let data = rows(&[
        &["记录条数", "2"],
        &[],
        &[
            "交易日", "交易时间", "起息日", "借方金额", "贷方金额", "收(付)方名称", "流水号",
        ],
        &["2026-11-02", "08:34:04", "2026-11-03", "10.25", "", "甲公司", "0001"],
        &["2026-11-04", "13:10:05", "2026-11-04", "", "20.50", "乙公司", "0002"],
    ]);

    let (records, preview) = rows_to_records(&data, "Sheet1").unwrap();
    assert_eq!((preview.expense_count, preview.expense), (1, 10.25));
    assert_eq!((preview.income_count, preview.income), (1, 20.50));
    assert_eq!(records[0].date, "2026-11-02");
    assert_eq!(records[0].counterparty, "甲公司");
    assert_eq!(records[0].voucher_no, "0001");
}

#[test]
fn explicit_flags_take_priority_over_unsigned_amounts() {
    let data = rows(&[
        &["交易日期", "借贷", "交易金额", "摘要"],
        &["20260901", "借 Dr", "300", "收到"],
        &["20260902", "贷 Cr", "200", "支付"],
    ]);
    let (r, _) = rows_to_records(&data, "sheet").unwrap();
    assert_eq!(r[0].direction, "out");
    assert_eq!(r[1].direction, "in");
    let mut bad = data.clone();
    bad[1][1] = "未知".into();
    assert!(rows_to_records(&bad, "sheet").is_err());
    let mut bad = data;
    bad[2][2] = "-200".into();
    assert!(rows_to_records(&bad, "sheet").is_err());
}
#[test]
fn invalid_or_ambiguous_money_is_not_silently_dropped() {
    for (i, o) in [
        ("1", "2"),
        ("abc", "0"),
        ("NaN", "0"),
        ("-1", "0"),
        ("1.001", "0"),
    ] {
        let data = rows(&[&["日期", "收入", "支出"], &["2026-09-01", i, o]]);
        assert!(rows_to_records(&data, "sheet").is_err());
    }
}
#[test]
fn repeated_header_and_exact_footer_are_not_transactions() {
    let data = rows(&[
        &["日期", "收入", "支出", "摘要"],
        &["2026-09-01", "10", "0", "本月合计支付"],
        &["日期", "收入", "支出", "摘要"],
        &["合计", "10", "0", ""],
    ]);
    assert_eq!(rows_to_records(&data, "sheet").unwrap().0.len(), 1);
}
#[test]
fn upstream_fixtures_parse_all_declared_data_rows() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../third_party/bank-importers/fixtures");
    for (file, count) in [
        ("abc.csv", 4),
        ("bocom.csv", 6),
        ("cmb.csv", 5),
        ("icbc-v1.csv", 11),
        ("icbc-v2.csv", 11),
    ] {
        let (r, _) = read(root.join(file).to_str().unwrap()).unwrap();
        assert_eq!(r.len(), count, "{file}");
        assert!(r.iter().any(|r| r.direction == "in"));
        assert!(r.iter().any(|r| r.direction == "out"));
    }
    let (r, p) = read(root.join("ccb.xls").to_str().unwrap()).unwrap();
    assert_eq!(r.len(), 6);
    assert_eq!(p.expense_count, 6);
    assert_eq!(p.expense, 703.26);
}
#[test]
fn bilingual_units_and_multiple_currencies() {
    let data = rows(&[
        &[
            "交易日期[Transaction Date]",
            "收入金额（元）",
            "支出金额（元）",
            "币种",
        ],
        &["2026-09-01", "100", "0", "人民币"],
        &["2026-09-02", "0", "20", "CNY"],
    ]);
    assert_eq!(rows_to_records(&data, "sheet").unwrap().0.len(), 2);
    let mut bad = data;
    bad[2][3] = "USD".into();
    assert!(rows_to_records(&bad, "sheet")
        .unwrap_err()
        .contains("多种记账币种"));
}
#[test]
fn utf16_tab_export_disguised_as_xls_is_supported() {
    let path = std::env::temp_dir().join(format!("bank-test-{}.xls", uuid::Uuid::new_v4()));
    let mut bytes = vec![0xff, 0xfe];
    for v in "交易日期\t交易金额\t摘要\n2026-09-01\t-120\t收到退回\n".encode_utf16() {
        bytes.extend_from_slice(&v.to_le_bytes())
    }
    std::fs::write(&path, bytes).unwrap();
    let result = read(path.to_str().unwrap());
    let _ = std::fs::remove_file(&path);
    let (r, _) = result.unwrap();
    assert_eq!(r[0].direction, "out");
    assert_eq!(r[0].amount, 120.0);
}
#[test]
fn workbook_cover_sheet_is_skipped_but_two_data_sheets_are_rejected() {
    use std::io::Write;
    fn workbook(two: bool) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("bank-sheets-{}.xlsx", uuid::Uuid::new_v4()));
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        let data="<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData><row r=\"1\"><c r=\"A1\" t=\"inlineStr\"><is><t>交易日期</t></is></c><c r=\"B1\" t=\"inlineStr\"><is><t>交易金额</t></is></c></row><row r=\"2\"><c r=\"A2\" t=\"inlineStr\"><is><t>2026-09-01</t></is></c><c r=\"B2\"><v>100</v></c></row></sheetData></worksheet>";
        let cover="<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData><row r=\"1\"><c r=\"A1\" t=\"inlineStr\"><is><t>封面</t></is></c></row></sheetData></worksheet>";
        for (name,content) in [
            ("[Content_Types].xml","<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>"),
            ("xl/workbook.xml","<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets><sheet name=\"封面\" sheetId=\"1\" r:id=\"rId1\"/><sheet name=\"流水\" sheetId=\"2\" r:id=\"rId2\"/></sheets></workbook>"),
            ("xl/_rels/workbook.xml.rels","<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Target=\"worksheets/sheet1.xml\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\"/><Relationship Id=\"rId2\" Target=\"worksheets/sheet2.xml\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\"/></Relationships>"),
            ("xl/worksheets/sheet1.xml",if two{data}else{cover}),("xl/worksheets/sheet2.xml",data)] {zip.start_file(name,options).unwrap();zip.write_all(content.as_bytes()).unwrap()}
        zip.finish().unwrap();
        path
    }
    let cover = workbook(false);
    let result = read(cover.to_str().unwrap());
    let _ = std::fs::remove_file(cover);
    assert_eq!(result.unwrap().1.sheet, "流水");
    let multi = workbook(true);
    let result = read(multi.to_str().unwrap());
    let _ = std::fs::remove_file(multi);
    assert!(result.unwrap_err().contains("多个流水工作表"));
}
#[test]
#[ignore = "requires user supplied workbook path"]
fn real_bocom_workbook_matches_bank_footer() {
    let (r, p) = read(&std::env::var("RECON_BOCOM_FILE").unwrap()).unwrap();
    assert_eq!(r.len(), 45);
    assert_eq!(p.income_count, 16);
    assert_eq!(p.expense_count, 29);
    assert_eq!(p.income, 304835.97);
    assert_eq!(p.expense, 307130.82);
    println!(
        "{}: {} rows, income {} / {}, expense {} / {}",
        p.format, p.count, p.income_count, p.income, p.expense_count, p.expense
    );
    if let Ok(path) = std::env::var("RECON_BOCOM_REPORT") {
        std::fs::write(path, serde_json::to_string(&p).unwrap()).unwrap();
    }
}
