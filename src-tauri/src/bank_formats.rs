//! Native statement adapters. Field conventions adapted from double-entry-generator
//! 97a4f653 (Apache-2.0); see third_party/bank-importers/NOTICE.md.
//! Bank debit means withdrawal, bank credit means deposit. Never consult narrative
//! text to decide direction and never silently net two populated money columns.
use super::{load_rows, load_text, normalized_date, parse_amt, Rec};
use calamine::{open_workbook_auto, Reader};
use serde::Serialize;

#[derive(Clone, Debug)]
enum Money {
    Split(usize, usize),
    Flag(usize, usize),
    Signed(usize),
}
#[derive(Clone, Debug)]
struct Layout {
    date: usize,
    money: Money,
    direction_flag: Option<usize>,
    summary: Vec<usize>,
    peer: Option<usize>,
    payer: Option<usize>,
    payee: Option<usize>,
    voucher: Option<usize>,
    currency: Option<usize>,
    name: String,
}
#[derive(Debug, Serialize)]
pub struct ImportPreview {
    pub format: String,
    pub sheet: String,
    pub count: usize,
    pub income_count: usize,
    pub expense_count: usize,
    pub income: f64,
    pub expense: f64,
    pub direction_basis: String,
}

fn norm(s: &str) -> String {
    s.split('[')
        .next()
        .unwrap_or(s)
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '\u{feff}')
        .collect::<String>()
        .replace('（', "(")
        .replace('）', ")")
        .replace("(元)", "")
        .replace("(人民币元)", "")
        .to_lowercase()
}
fn col(h: &[String], names: &[&str]) -> Option<usize> {
    names
        .iter()
        .find_map(|n| h.iter().position(|x| x == &norm(n)))
}
fn layout(row: &[String]) -> Option<Layout> {
    let h: Vec<_> = row.iter().map(|s| norm(s)).collect();
    let date = col(
        &h,
        &[
            "交易日期",
            "交易日",
            "交易时间",
            "记账日期",
            "记帐日期",
            "记账日",
            "入账日期",
            "发生日期",
            "日期",
            "transaction date",
            "trade date",
            "date",
        ],
    )?;
    let direction_flag = col(
        &h,
        &[
            "借贷标志",
            "借贷方向",
            "借贷",
            "借/贷",
            "收支方向",
            "收支标志",
            "收支",
            "收/付",
            "收付标志",
            "收入/支出",
            "dcflag",
            "debit/credit",
        ],
    );
    // Booked currency columns precede original transaction currency (ICBC).
    let pair = [
        (vec!["记账金额(收入)"], vec!["记账金额(支出)"]),
        (
            vec!["贷方发生额(收入)", "贷方金额(收入)"],
            vec!["借方发生额(支出)", "借方金额(支出)"],
        ),
        (
            vec![
                "收入金额",
                "收入(元)",
                "收入",
                "存入金额",
                "存入",
                "贷方发生额",
                "贷方金额",
                "贷方",
                "贷",
            ],
            vec![
                "支出金额",
                "支出(元)",
                "支出",
                "支取金额",
                "支取",
                "取出",
                "借方发生额",
                "借方金额",
                "借方",
                "借",
            ],
        ),
        (vec!["交易金额(收入)"], vec!["交易金额(支出)"]),
        (
            vec!["credit", "credit amount", "deposit"],
            vec!["debit", "debit amount", "withdrawal"],
        ),
    ]
    .iter()
    .find_map(|(i, o)| Some((col(&h, i)?, col(&h, o)?)));
    let money = if let Some((i, o)) = pair {
        Money::Split(i, o)
    } else {
        let amount = col(
            &h,
            &[
                "交易金额",
                "收入/支出金额",
                "收支金额",
                "发生额",
                "发生金额",
                "交易金额(元)",
                "交易金额(正收入负支出)",
                "trade amount",
                "transaction amount",
                "amount",
                "金额",
            ],
        )?;
        if let Some(flag) = direction_flag {
            Money::Flag(amount, flag)
        } else {
            Money::Signed(amount)
        }
    };
    let summary = [
        "摘要",
        "交易摘要",
        "用途",
        "附言",
        "交易附言",
        "备注",
        "客户摘要",
        "交易地点",
        "交易地点/附言",
        "description",
        "remark",
    ]
    .iter()
    .filter_map(|n| col(&h, &[*n]))
    .collect();
    let name = if h.contains(&norm("对方户名/账号")) && h.contains(&norm("现转标志")) {
        "民生银行账户明细格式"
    } else if h.contains(&norm("对方账号与户名")) {
        "建行借记卡明细格式"
    } else if h.contains(&norm("收入/支出金额")) {
        "工行收支金额格式"
    } else if h.contains(&norm("借方发生额(支出)")) {
        "交行对公分列格式"
    } else if h.contains(&norm("记账金额(收入)")) {
        "工行记账金额格式"
    } else if h.contains(&norm("日志号")) {
        "农行借记卡格式"
    } else if h.contains(&norm("联机余额")) {
        "招行借记卡格式"
    } else if h.contains(&norm("记账日")) && h.contains(&norm("支出")) && h.contains(&norm("收入"))
    {
        "建行收支分列格式"
    } else if h.contains(&norm("交易地点")) && h.contains(&norm("借贷")) {
        "交行借贷标志格式"
    } else {
        match money {
            Money::Split(..) => "通用收入/支出分列格式",
            Money::Flag(..) => "通用借贷/收支标志格式",
            Money::Signed(..) => "中行/通用正负金额格式",
        }
    }
    .to_string();
    Some(Layout {
        date,
        money,
        direction_flag,
        summary,
        currency: col(
            &h,
            &["记账币种", "币种", "币别", "货币", "交易货币", "currency"],
        ),
        peer: col(
            &h,
            &[
                "对方户名",
                "对方户名/账号",
                "对方户名/帐号",
                "对方账号与户名",
                "对方账户名称",
                "对方名称",
                "对手户名",
                "对手名称",
                "对手信息",
                "对手方",
                "对方单位",
                "收(付)方名称",
                "counterparty",
            ],
        ),
        payer: col(&h, &["付款人名称", "付款人", "付款方"]),
        payee: col(&h, &["收款人名称", "收款人", "收款方"]),
        voucher: col(
            &h,
            &[
                "凭证号",
                "凭证编号",
                "凭证号码",
                "交易流水号",
                "流水号",
                "日志号",
                "reference",
            ],
        ),
        name,
    })
}
fn value(row: &[String], col: usize) -> &str {
    row.get(col).map(|s| s.trim()).unwrap_or("")
}
pub(super) fn money_value(s: &str) -> Result<f64, String> {
    if ["", "-", "--", "—", "——"].contains(&s.trim()) {
        return Ok(0.0);
    }
    let s = s.replace('，', ",");
    let amount = parse_amt(&s)
        .filter(|v| v.is_finite())
        .ok_or("金额不是有效数字")?;
    if (amount * 100.0 - (amount * 100.0).round()).abs() > 0.0001 {
        return Err("金额超过两位小数，不能静默四舍五入".into());
    }
    Ok(amount)
}
fn flag(s: &str) -> Option<&'static str> {
    match norm(s).as_str() {
        "贷" | "贷方" | "贷cr" | "cr" | "c" | "收入" | "收" | "入" | "存入" | "贷方发生" => {
            Some("in")
        }
        "借" | "借方" | "借dr" | "dr" | "d" | "支出" | "付" | "出" | "支取" | "借方发生" => {
            Some("out")
        }
        _ => None,
    }
}
fn amount(row: &[String], m: &Money) -> Result<Option<(f64, String)>, String> {
    let (a, d) = match *m {
        Money::Split(i, o) => {
            let inc = money_value(value(row, i))?;
            let out = money_value(value(row, o))?;
            if inc < 0.0 || out < 0.0 {
                return Err("收入/支出分列存在负数冲正，请核实原表；不会擅自反转方向".into());
            }
            if inc > 0.0 && out > 0.0 {
                return Err("同一行收入和支出均有金额，请拆分或核实；不会取净额".into());
            }
            if inc > 0.0 {
                (inc, "in")
            } else {
                (out, "out")
            }
        }
        Money::Flag(a, f) => {
            let a = money_value(value(row, a))?;
            if a == 0.0 {
                return Ok(None);
            }
            let d = flag(value(row, f)).ok_or("借贷/收支标志无法识别，禁止根据摘要猜测")?;
            if a < 0.0 && d == "in" {
                return Err("负金额与收入标志冲突，请核实".into());
            }
            (a.abs(), d)
        }
        Money::Signed(a) => {
            let a = money_value(value(row, a))?;
            (a.abs(), if a < 0.0 { "out" } else { "in" })
        }
    };
    Ok(if a == 0.0 { None } else { Some((a, d.into())) })
}
fn footer(row: &[String]) -> bool {
    let first = row
        .iter()
        .find(|c| !c.trim().is_empty())
        .map(|c| norm(c))
        .unwrap_or_default();
    [
        "合计",
        "小计",
        "本页小计",
        "本月合计",
        "人民币合计",
        "人民币小计",
        "cny合计",
        "总计",
        "期初余额",
        "期末余额",
        "借方交易笔数",
        "交易笔数",
        "总笔数",
    ]
    .contains(&first.as_str())
}
fn rows_to_records(rows: &[Vec<String>], sheet: &str) -> Result<(Vec<Rec>, ImportPreview), String> {
    let (header, l) = rows
        .iter()
        .enumerate()
        .find_map(|(i, r)| layout(r).map(|l| (i, l)))
        .ok_or("未找到同时包含日期和金额结构的银行表头")?;
    if rows[..=header]
        .iter()
        .flatten()
        .any(|s| s.contains("信用卡"))
        || rows[header].iter().any(|s| norm(s) == "卡号末四位")
    {
        return Err("此文件为信用卡账单，请勿作为银行存款流水导入".into());
    }
    let mut recs = vec![];
    let mut control: Option<&Vec<String>> = None;
    let mut currencies = std::collections::HashSet::new();
    let date_header = norm(value(&rows[header], l.date));
    for (n, row) in rows.iter().enumerate().skip(header + 1) {
        if row.iter().all(|s| s.trim().is_empty()) || norm(value(row, l.date)) == date_header {
            continue;
        }
        let date = normalized_date(value(row, l.date));
        // Only structural footers are skipped. A real transaction whose summary
        // mentions “累计”/“本月合计” remains a transaction.
        if date.is_none() && footer(row) {
            if norm(value(row, 0)) == "借方交易笔数" {
                control = Some(row)
            }
            continue;
        }
        let (amt, dir) = amount(row, &l.money)
            .map_err(|e| format!("银行流水[{sheet}]第{}行：{e}", n + 1))?
            .unwrap_or((0.0, String::new()));
        if amt == 0.0 {
            continue;
        }
        if let (Money::Split(..), Some(f)) = (&l.money, l.direction_flag) {
            let direction = flag(value(row, f))
                .ok_or_else(|| format!("银行流水[{sheet}]第{}行借贷/收支标志无法识别", n + 1))?;
            if direction != dir {
                return Err(format!(
                    "银行流水[{sheet}]第{}行金额列与借贷/收支标志冲突，请核实原表",
                    n + 1
                ));
            }
        }
        if let Some(c) = l.currency {
            let currency = value(row, c).to_uppercase();
            if !currency.is_empty() {
                currencies.insert(
                    if ["人民币", "人民币元", "RMB", "CNY", "156"].contains(&currency.as_str())
                    {
                        "CNY".into()
                    } else {
                        currency
                    },
                );
            }
        }
        if currencies.len() > 1 {
            return Err("银行流水包含多种记账币种，请按币种分别导入，禁止跨币种合并金额".into());
        }
        let date = date
            .ok_or_else(|| format!("银行流水[{sheet}]第{}行日期无效，请检查后重新导入", n + 1))?;
        let summary = l
            .summary
            .iter()
            .map(|c| value(row, *c))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" | ");
        let cp = l
            .peer
            .map(|c| value(row, c))
            .filter(|s| !s.is_empty())
            .or_else(|| if dir == "in" { l.payer } else { l.payee }.map(|c| value(row, c)))
            .unwrap_or("");
        recs.push(Rec {
            date,
            amount: amt,
            direction: dir,
            summary,
            voucher_no: l.voucher.map(|c| value(row, c)).unwrap_or("").to_string(),
            counterparty: cp.to_string(),
            raw: vec![],
            source: Some(super::source_workbook::RowEvidence {sheet:sheet.into(),row:n+1,column_start:1,headers:rows[header].clone(),cells:row.clone(),direction_basis:match l.money {Money::Split(..)=>"银行：贷方/收入列=收入，借方/支出列=支出",Money::Flag(..)=>"原始借贷/收支标志",Money::Signed(..)=>"原始交易金额正负号"}.into()}),
        });
    }
    if recs.is_empty() {
        return Err(format!("银行流水[{sheet}]表头已识别，但无有效交易"));
    }
    let income_count = recs.iter().filter(|r| r.direction == "in").count();
    let expense_count = recs.len() - income_count;
    let cents = |dir: &str| {
        recs.iter()
            .filter(|r| r.direction == dir)
            .map(|r| (r.amount * 100.0).round() as i64)
            .sum::<i64>()
    };
    if let Some(c) = control {
        if value(c, 2) == "借方交易金额"
            && value(c, 4) == "贷方交易笔数"
            && value(c, 6) == "贷方交易金额"
        {
            let ok = money_value(value(c, 1)).ok() == Some(expense_count as f64)
                && money_value(value(c, 5)).ok() == Some(income_count as f64)
                && money_value(value(c, 3))
                    .ok()
                    .map(|v| (v * 100.0).round() as i64)
                    == Some(cents("out"))
                && money_value(value(c, 7))
                    .ok()
                    .map(|v| (v * 100.0).round() as i64)
                    == Some(cents("in"));
            if !ok {
                return Err("银行流水：解析笔数/金额与文件末尾借贷汇总不一致，已停止导入".into());
            }
        }
    }
    let report = ImportPreview {
        format: l.name,
        sheet: sheet.into(),
        count: recs.len(),
        income_count,
        expense_count,
        income: cents("in") as f64 / 100.0,
        expense: cents("out") as f64 / 100.0,
        direction_basis: match l.money {
            Money::Split(..) => "原始收入/支出列（银行贷方=收入，借方=支出）",
            Money::Flag(..) => "原始借贷/收支标志",
            Money::Signed(..) => "原始交易金额正负号（正收入、负支出）",
        }
        .into(),
    };
    Ok((recs, report))
}
pub fn read(fp: &str) -> Result<(Vec<Rec>, ImportPreview), String> {
    if std::fs::metadata(fp).map_err(|e| e.to_string())?.len() > 100_000_000 {
        return Err("文件超过100MB，请分批导入".into());
    }
    let mut tables = vec![];
    if let Ok(mut wb) = open_workbook_auto(fp) {
        for name in wb.sheet_names().to_vec() {
            let range = wb
                .worksheet_range(&name)
                .map_err(|e| format!("工作表[{name}]读取失败：{e}"))?;
            if range.height() > 100_000 {
                return Err(format!(
                    "工作表[{name}]超过100000行，请分批导入；未截断数据"
                ));
            }
            let rows: Vec<Vec<String>> = range
                .rows()
                .map(|r| r.iter().map(|c| c.to_string().trim().into()).collect())
                .collect();
            if rows.iter().any(|r| layout(r).is_some()) {
                tables.push((name, rows))
            }
        }
    } else {
        let rows = load_text(fp).or_else(|_| load_rows(fp))?;
        tables.push(("文本流水".into(), rows));
    }
    if tables.len() > 1 {
        return Err(format!(
            "检测到多个流水工作表（{}），请将目标账户工作表单独导出，避免混合账户或重复导入",
            tables
                .iter()
                .map(|(n, _)| n.as_str())
                .collect::<Vec<_>>()
                .join("、")
        ));
    }
    let (name, rows) = tables
        .pop()
        .ok_or("银行流水：未发现可识别的工作表；支持日期+收支分列、借贷标志、正负金额格式")?;
    let (mut records, report) = rows_to_records(&rows, &name)?;
    // Calamine ranges may begin after A1. Keep actual workbook coordinates and untrimmed cells.
    if let Ok(mut wb) = open_workbook_auto(fp) {
        let range = wb.worksheet_range(&name).map_err(|e|e.to_string())?;
        let (row_offset,col_offset)=range.start().unwrap_or((0,0));
        for r in &mut records { if let Some(source)=&mut r.source {
            source.cells=range.rows().nth(source.row-1).unwrap_or(&[]).iter().map(ToString::to_string).collect();
            source.row+=row_offset as usize; source.column_start+=col_offset as usize;
        }}
    }
    Ok((records, report))
}

#[cfg(test)]
#[path = "bank_formats_tests.rs"]
mod tests;
