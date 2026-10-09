//! Shared, evidence-preserving parser for Yonyou copied two-level ledger headers.
use crate::joint_reconciliation::money;
use crate::reconciliation::source_workbook::SheetSnapshot;
#[derive(Debug)]
pub(crate) struct LedgerRow {
    pub index: usize,
    pub date: String,
    pub voucher: String,
    pub summary: String,
    pub debit: i64,
    pub credit: i64,
}
#[derive(Debug)]
pub(crate) struct Ledger {
    pub rows: Vec<LedgerRow>,
    pub headers: Vec<String>,
    pub period: String,
    pub has_month_total: bool,
}
fn cell(r: &[String], i: usize) -> &str {
    r.get(i).map(|v| v.trim()).unwrap_or("")
}
fn position(r: &[String], s: &str) -> Option<usize> {
    r.iter().position(|v| v.trim() == s)
}
fn balance(r: &[String], dc: usize, bc: usize) -> Result<i64, String> {
    let amount = money(cell(r, bc))?;
    match cell(r, dc) {
        "借" => Ok(-amount),
        "贷" => Ok(amount),
        "平" if amount == 0 => Ok(0),
        _ => Err("余额方向无效或平衡行余额不为零".into()),
    }
}
pub(crate) fn parse(sheet: &SheetSnapshot) -> Result<Option<Ledger>, String> {
    let found = sheet.rows.windows(2).enumerate().find(|(_, p)| {
        ["借方", "贷方", "余额"]
            .iter()
            .all(|v| position(&p[0], v).is_some())
            && ["月", "日", "凭证号", "摘要", "方向"]
                .iter()
                .all(|v| position(&p[1], v).is_some())
    });
    let Some((h, pair)) = found else {
        return Ok(None);
    };
    let top = &pair[0];
    let bottom = &pair[1];
    let dc = position(top, "借方").unwrap();
    let cc = position(top, "贷方").unwrap();
    let bc = position(top, "余额").unwrap();
    let mc = position(bottom, "月").unwrap();
    let dayc = position(bottom, "日").unwrap();
    let vc = position(bottom, "凭证号").unwrap();
    let sc = position(bottom, "摘要").unwrap();
    let dirc = position(bottom, "方向").unwrap();
    if [dc, cc, bc].iter().any(|&c| cell(bottom, c) != "本币") {
        return Err("用友复制表需要借方、贷方和余额的本币列，不能猜测其他币种".into());
    }
    let years: Vec<i32> = [mc, dayc]
        .iter()
        .filter_map(|&c| cell(top, c).trim_end_matches('年').parse::<i32>().ok())
        .collect();
    let year = *years
        .first()
        .filter(|y| (1900..=2100).contains(*y))
        .ok_or("用友复制表缺少表头年份")?;
    if years.iter().any(|y| *y != year) {
        return Err("用友复制表年份表头不一致".into());
    }
    let headers = (0..top.len().max(bottom.len()))
        .map(|i| match (cell(top, i), cell(bottom, i)) {
            ("", b) => b.to_string(),
            (a, "") => a.to_string(),
            (a, b) => format!("{a}/{b}"),
        })
        .collect();
    let mut result = Ledger {
        rows: vec![],
        headers,
        period: String::new(),
        has_month_total: false,
    };
    let mut previous = None;
    let mut debits = 0i64;
    let mut credits = 0i64;
    for (index, row) in sheet.rows.iter().enumerate().skip(h + 2) {
        if row.iter().all(|v| v.trim().is_empty()) || row == top || row == bottom {
            continue;
        }
        let summary = cell(row, sc);
        let voucher = cell(row, vc);
        let fail =
            |message: String| format!("{}第{}行：{message}", sheet.name, sheet.row_start + index);
        if voucher.is_empty() && matches!(summary, "期初" | "期初余额" | "上月结转") {
            previous = Some(balance(row, dirc, bc).map_err(&fail)?);
            debits = 0;
            credits = 0;
            continue;
        }
        if voucher.is_empty() && matches!(summary, "本月合计" | "本月累计" | "本年累计")
        {
            let b = balance(row, dirc, bc).map_err(&fail)?;
            if previous != Some(b) {
                return Err(fail("合计行余额与明细不一致".into()));
            }
            if summary != "本年累计" {
                if money(cell(row, dc)).map_err(&fail)? != debits
                    || money(cell(row, cc)).map_err(&fail)? != credits
                {
                    return Err(fail("本月合计与逐行借贷发生额不一致".into()));
                }
                result.has_month_total = true;
            }
            continue;
        }
        if voucher.is_empty() {
            return Err(fail(
                "存在未识别的非空行，拒绝静默漏行；请保留完整表头和凭证号".into(),
            ));
        }
        let debit = money(cell(row, dc)).map_err(&fail)?;
        let credit = money(cell(row, cc)).map_err(&fail)?;
        let b = balance(row, dirc, bc).map_err(&fail)?;
        let expected = previous.and_then(|v: i64| v.checked_add(credit)?.checked_sub(debit));
        if expected != Some(b) {
            return Err(fail(
                "逐行余额不符或缺少期初，拒绝猜测借贷或遗漏记录".into(),
            ));
        }
        previous = Some(b);
        debits = debits.checked_add(debit).ok_or("借方合计溢出")?;
        credits = credits.checked_add(credit).ok_or("贷方合计溢出")?;
        let month = cell(row, mc)
            .parse::<u32>()
            .map_err(|_| fail("月份无效".into()))?;
        let day = cell(row, dayc)
            .parse::<u32>()
            .map_err(|_| fail("日无效".into()))?;
        let date = chrono::NaiveDate::from_ymd_opt(year, month, day)
            .ok_or_else(|| fail("日期无效".into()))?
            .format("%Y-%m-%d")
            .to_string();
        let period = date[..7].to_string();
        if !result.period.is_empty() && result.period != period {
            return Err(fail("复制明细跨月，请按单月分别导入".into()));
        }
        result.period = period;
        result.rows.push(LedgerRow {
            index,
            date,
            voucher: voucher.into(),
            summary: summary.into(),
            debit,
            credit,
        });
    }
    if result.rows.is_empty() {
        return Err("用友复制表中没有凭证记录".into());
    }
    Ok(Some(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> SheetSnapshot {
        let rows = vec![
            vec!["2026", "2026", "", "", "", "借方", "贷方", "", "余额", ""],
            vec![
                "月",
                "日",
                "凭证号",
                "摘要",
                "对方科目",
                "本币",
                "本币",
                "方向",
                "本币",
                "来源系统",
            ],
            vec!["", "", "", "期初", "", "0", "0", "贷", "100", ""],
            vec![
                "09",
                "01",
                "记-1",
                "支付文字不能翻转负数贷方",
                "100201/银行存款",
                "0",
                "-20",
                "贷",
                "80",
                "总账",
            ],
            vec!["", "", "", "本月合计", "", "0", "-20", "贷", "80", ""],
        ];
        SheetSnapshot {
            name: "Sheet1".into(),
            row_start: 3,
            column_start: 2,
            rows: rows
                .into_iter()
                .map(|r| r.into_iter().map(str::to_string).collect())
                .collect(),
        }
    }
    #[test]
    fn two_level_header_preserves_signs_positions_and_year() {
        let sheet = fixture();
        let p = parse(&sheet).unwrap().unwrap();
        assert_eq!(p.rows.len(), 1);
        assert_eq!(p.rows[0].credit, -2000);
        assert_eq!(p.rows[0].debit, 0);
        assert_eq!(p.rows[0].index + sheet.row_start, 6);
        assert_eq!(p.rows[0].date, "2026-09-01");
        assert_eq!(p.headers[5], "借方/本币");
        assert!(p.has_month_total);
    }
    #[test]
    fn wrong_balance_total_and_missing_date_cannot_pass() {
        for (row, col, value) in [
            (3, 8, "81"),
            (4, 6, "20"),
            (3, 0, ""),
            (0, 0, "2027"),
            (3, 2, ""),
            (1, 5, "美元"),
        ] {
            let mut sheet = fixture();
            sheet.rows[row][col] = value.into();
            assert!(parse(&sheet).is_err(), "case {row}/{col}");
        }
        let mut sheet = fixture();
        sheet.rows.remove(2);
        assert!(parse(&sheet).is_err());
    }
    #[test]
    fn no_footer_copy_is_supported_without_claiming_total_check() {
        let mut s = fixture();
        s.rows.pop();
        let p = parse(&s).unwrap().unwrap();
        assert!(!p.has_month_total);
        assert_eq!(p.rows.len(), 1);
    }
    #[test]
    #[ignore = "private pasted Excel fixtures, explicit only, no network or user database writes"]
    fn actual_three_pasted_workbooks() {
        use crate::{joint_reconciliation as joint, reconciliation as recon};
        let folder = std::env::var("PASTED_FIXTURE_DIR").unwrap();
        let path = |kind: &str| {
            format!("{folder}/2026.9月用友软件科目余额表数据直接复制出来的{kind}明细.xlsx")
        };
        let invoice = std::env::var("JOINT_INVOICE").unwrap();
        let s = joint::prepare(invoice, vec![path("收入")], vec![path("销项税额")]).unwrap();
        for (side, count, cents) in [("income", 406, 1653174292i64), ("tax", 119, 39733615)] {
            let rows: Vec<_> = s
                .entries
                .iter()
                .filter(|e| e.side == side && e.excluded.is_empty())
                .collect();
            assert_eq!(rows.len(), count);
            assert_eq!(rows.iter().map(|e| e.cents).sum::<i64>(), cents);
        }
        let added = s
            .entries
            .iter()
            .find(|e| e.side == "income" && e.voucher == "记-2029")
            .unwrap();
        assert_eq!(added.row, 508);
        assert_eq!(added.cents, 4423896);
        assert_eq!(
            s.entries.iter().filter(|e| !e.excluded.is_empty()).count(),
            100
        );
        assert_eq!(s.originals.len(), 3);
        assert_eq!(s.entries.len(), 1029);
        let bank = recon::parse_enterprise_raw(&path("银行流水")).unwrap();
        assert_eq!(bank.len(), 1543);
        for (dir, cents) in [("in", 2422291317i64), ("out", 2206179668i64)] {
            assert_eq!(
                bank.iter()
                    .filter(|r| r.direction == dir)
                    .map(|r| (r.amount * 100.0).round() as i64)
                    .sum::<i64>(),
                cents
            );
        }
        let refund = bank
            .iter()
            .find(|r| r.source.as_ref().unwrap().row == 1546)
            .unwrap();
        assert_eq!(refund.direction, "in");
        assert_eq!(refund.amount, 2500.0);
        assert_eq!(bank[0].source.as_ref().unwrap().headers[5], "借方/本币");
        assert_eq!(bank[0].source.as_ref().unwrap().row, 4);
        let opts = recon::ReconOptions {
            key_col: None,
            amount_col: None,
            date_col: None,
            tolerance: Some(0.5),
            date_tolerance: Some(30),
        };
        let cloud = crate::cloud_reconciliation::prepare(
            &path("银行流水"),
            &std::env::var("RECON_BANK_FILE").unwrap(),
            &opts,
            &crate::deepseek_client::AIConfig::default(),
        )
        .unwrap();
        assert!(cloud.parser_errors.is_empty());
        assert_eq!(cloud.book.len(), 1543);
        assert_eq!(cloud.originals[0].sheets[0].rows.len(), 1548);
        assert_eq!(cloud.book[0].source.as_ref().unwrap().cells.len(), 10);
        if let Ok(report) = std::env::var("JOINT_REPORT") {
            std::fs::write(report, serde_json::to_vec(&s).unwrap()).unwrap();
        }
        println!("PASTED PASS income=406/16531742.92 tax=119/397336.15 excluded=100 bank=1543 incoming=24222913.17 outgoing=22061796.68 cloud_rows=1543");
    }
}
