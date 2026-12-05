//! Invoice / revenue / output VAT review. Independent from bank receipt write-offs.
use crate::reconciliation::source_workbook::{self, WorkbookSnapshot};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;
#[path = "joint_ai.rs"]
pub(crate) mod ai;
#[path = "joint_amount_engine.rs"]
mod local_rules;
#[path = "joint_learning.rs"]
mod learning;
#[path = "joint_assignment.rs"]
pub(crate) mod assignment;
static STORE: Mutex<()> = Mutex::new(());
const MANUAL_AMOUNT_OVERRIDE: &str = "manual_amount_override";

fn is_manual_amount_override(origin: &str) -> bool {
    matches!(origin, MANUAL_AMOUNT_OVERRIDE | "manual_cent_adjustment")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub side: String,
    pub file: String,
    pub sheet: String,
    pub row: usize,
    pub cells: Vec<String>,
    pub date: String,
    pub voucher: String,
    pub party: String,
    pub project: String,
    pub period: String,
    pub summary: String,
    pub cents: i64,
    pub tax: i64,
    pub gross: i64,
    pub debit: i64,
    pub credit: i64,
    pub account: String,
    pub red_ref: String,
    pub excluded: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    pub dimension: String,
    pub invoice_ids: Vec<String>,
    pub ledger_ids: Vec<String>,
    pub reason: String,
    pub status: String,
    pub origin: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileInfo {
    pub name: String,
    pub side: String,
    pub hash: String,
    pub company: String,
    pub period: String,
    pub account: String,
    pub count: usize,
    pub excluded: usize,
    pub cents: i64,
    pub tax: i64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Review {
    pub id: String,
    pub created: String,
    pub files: Vec<FileInfo>,
    pub entries: Vec<Entry>,
    pub groups: Vec<Group>,
    pub notices: Vec<String>,
    pub originals: Vec<WorkbookSnapshot>,
    pub ai_audit: Vec<serde_json::Value>,
    #[serde(default)]
    pub subjects: Vec<local_rules::Subject>,
    #[serde(default)]
    pub learned_rules: Vec<learning::Rule>,
}
pub(super) fn money(v: &str) -> Result<i64, String> {
    let s: String = v
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, ',' | '，' | '￥' | '¥'))
        .collect();
    if s.is_empty() || s == "-" {
        return Ok(0);
    }
    let s = if s.starts_with('(') && s.ends_with(')') {
        format!("-{}", &s[1..s.len() - 1])
    } else {
        s
    };
    let neg = s.starts_with('-');
    let n = s
        .strip_prefix('-')
        .or_else(|| s.strip_prefix('+'))
        .unwrap_or(&s);
    let parts: Vec<_> = n.split('.').collect();
    if parts.len() > 2 || parts[0].is_empty() || !parts[0].bytes().all(|c| c.is_ascii_digit()) {
        return Err(format!("金额格式无效：{v}"));
    }
    let frac = parts.get(1).copied().unwrap_or("");
    if !frac.bytes().all(|c| c.is_ascii_digit())
        || (frac.len() > 2 && frac[2..].bytes().any(|c| c != b'0'))
    {
        return Err(format!("金额不是精确分值：{v}"));
    }
    let mut cents = parts[0]
        .parse::<i64>()
        .ok()
        .and_then(|n| n.checked_mul(100))
        .ok_or("金额溢出")?;
    let f = format!("{frac}00");
    cents = cents
        .checked_add(f[..2].parse::<i64>().unwrap())
        .ok_or("金额溢出")?;
    // JS UI also represents integer cents exactly within this range.
    if cents > 1_000_000_000_000 {
        return Err("单笔金额超过本工具上限".into());
    }
    Ok(if neg { -cents } else { cents })
}
fn val(row: &[String], col: usize) -> String {
    row.get(col).cloned().unwrap_or_default()
}
fn col(row: &[String], names: &[&str]) -> Option<usize> {
    row.iter().position(|v| names.contains(&v.trim()))
}
fn base(side: &str, w: &WorkbookSnapshot, s: &source_workbook::SheetSnapshot, i: usize) -> Entry {
    Entry {
        id: format!(
            "{}:{}:{}:{}",
            side,
            &w.sha256[..16],
            s.name,
            i + s.row_start
        ),
        side: side.into(),
        file: w.filename.clone(),
        sheet: s.name.clone(),
        row: i + s.row_start,
        cells: s.rows[i].clone(),
        date: String::new(),
        voucher: String::new(),
        party: String::new(),
        project: String::new(),
        period: String::new(),
        summary: String::new(),
        cents: 0,
        tax: 0,
        gross: 0,
        debit: 0,
        credit: 0,
        account: String::new(),
        red_ref: String::new(),
        excluded: String::new(),
    }
}
fn context(memo: &str) -> (String, String, String) {
    let period = regex::Regex::new(r"所属期(\d{4}-\d{2})")
        .unwrap()
        .captures(memo)
        .map(|c| c[1].to_string())
        .unwrap_or_default();
    let main = memo.trim_start_matches("应收");
    let parts: Vec<_> = main.split('-').collect();
    let markers=["转账","开票","预计","期初","消费","免税","冲销","红冲","收钱吧","好哒","卡机","云闪付","POS","已在"];
    let brackets=regex::Regex::new(r"【([^】]+)】").unwrap();
    let party=brackets.captures_iter(memo).filter_map(|c|{
        let p=c[1].split('+').next().unwrap_or("").trim().to_string();
        if p.is_empty() || markers.iter().any(|m|p.starts_with(m)){None}else{Some(p)}
    }).next().unwrap_or_else(||{
        let mut p=parts[0].trim();
        for prefix in ["红冲应收","冲回应收","冲销应收","红冲","冲回","应收"] {p=p.trim_start_matches(prefix).trim();}
        if markers.iter().any(|m|p.starts_with(m)) || ["结转","支付","收到","系统上线","其他"].iter().any(|m|p.starts_with(m)){String::new()}else{p.to_string()}
    });
    (
        party,
        parts.get(1).copied().unwrap_or("").to_string(),
        period,
    )
}
fn source_label(side: &str) -> &str {
    match side {"invoice"=>"发票", "income"=>"收入", "tax"=>"销项税额", _=>"账套"}
}
fn comparison_report(w:&WorkbookSnapshot)->bool {
    // Inspect structure, never the filename: users may rename raw workbooks.
    // Result reports repeat ledger rows for 1:N and invoice rows for N:1 and
    // omit matched project pools, so they are not complete source ledgers.
    w.sheets.iter().any(|s|s.rows.iter().any(|r|{
        col(r,&["组号"]).is_some() && col(r,&["匹配类型"]).is_some()
            && col(r,&["账侧金额","账侧税额"]).is_some()
            && col(r,&["票侧金额","票侧税额"]).is_some()
    })) || w.sheets.iter().any(|s|s.rows.iter().any(|r|{
        col(r,&["方向"]).is_some() && col(r,&["凭证号"]).is_some()
            && col(r,&["发票号码"]).is_some() && col(r,&["分类"]).is_some()
            && col(r,&["金额/税额"]).is_some()
    }))
}
fn parse_native(w: &WorkbookSnapshot, side: &str) -> Result<(Vec<Entry>, FileInfo), String> {
    let mut entries = vec![];
    let mut company = String::new();
    let mut period = String::new();
    let mut account = String::new();
    for s in &w.sheets {
        if side == "invoice" {
            let Some(hi) = s.rows.iter().position(|r| {
                col(r, &["发票号码", "数电票号码"]).is_some() && col(r, &["税额"]).is_some()
            }) else {
                continue;
            };
            let h = &s.rows[hi];
            let required =
                |names: &[&str]| col(h, names).ok_or_else(|| format!("缺少列{}", names[0]));
            let nc = required(&["发票号码", "数电票号码"])?;
            let ac = required(&["金额", "不含税金额"])?;
            let tc = required(&["税额"])?;
            let gc = required(&["价税合计"])?;
            let pc = required(&["购方企业名称", "购买方名称", "购方名称"])?;
            let dc = required(&["开票日期"])?;
            let mut footer = None;
            for (i, r) in s.rows.iter().enumerate().skip(hi + 1) {
                let no = val(r, nc);
                if no.trim().is_empty() {
                    let text = r.join(" ");
                    if text.contains("开票数量：") {
                        footer = Some(text);
                    }
                    continue;
                }
                if !no.chars().all(|c| c.is_ascii_digit()) {
                    return Err(format!("{} 第{}行票号无效", w.filename, i + s.row_start));
                }
                let mut e = base(side, w, s, i);
                e.voucher = no;
                e.cents = money(&val(r, ac))?;
                e.tax = money(&val(r, tc))?;
                e.gross = money(&val(r, gc))?;
                if e.cents + e.tax != e.gross {
                    return Err(format!("第{}行金额＋税额不等于价税合计", e.row));
                }
                e.date = crate::reconciliation::normalized_date(
                    &val(r, dc).chars().take(10).collect::<String>(),
                )
                .ok_or_else(|| format!("第{}行日期无效", e.row))?;
                e.party = val(r, pc);
                e.summary = col(h, &["备注", "摘要"])
                    .map(|c| val(r, c))
                    .unwrap_or_default();
                e.red_ref = regex::Regex::new(r"被红冲.*?发票号码[：:]\s*(\d{8,30})")
                    .unwrap()
                    .captures(&e.summary)
                    .map(|c| c[1].to_string())
                    .unwrap_or_default();
                if col(h, &["发票状态"])
                    .map(|c| val(r, c).contains("作废"))
                    .unwrap_or(false)
                {
                    e.excluded = "作废发票（保留原行）".into();
                }
                if let Some(c) = col(h, &["销方企业名称", "销方名称"]) {
                    let seller = val(r, c);
                    if !company.is_empty() && company != seller {
                        return Err("发票含多个销方，请分企业导入".into());
                    }
                    company = seller;
                }
                entries.push(e);
            }
            if let Some(f) = footer {
                for (label, actual) in [
                    (
                        "合计金额",
                        entries
                            .iter()
                            .filter(|e| e.sheet == s.name)
                            .map(|e| e.cents)
                            .sum::<i64>(),
                    ),
                    (
                        "合计税额",
                        entries
                            .iter()
                            .filter(|e| e.sheet == s.name)
                            .map(|e| e.tax)
                            .sum::<i64>(),
                    ),
                ] {
                    let re = regex::Regex::new(&format!(r"{}[：:]\s*([\d.,-]+)", label)).unwrap();
                    if let Some(c) = re.captures(&f) {
                        if money(&c[1])? != actual {
                            return Err(format!("{}与明细合计不一致", label));
                        }
                    }
                }
            }
        } else if let Some(ledger)=crate::yonyou_paste::parse(s)? {
            if !period.is_empty() && period!=ledger.period {return Err("多个复制工作表的期间不一致".into());}
            period=ledger.period;
            account=format!("{}（用友复制表，原表未提供本科目及企业名称{}）",if side=="income"{"收入"}else{"销项税额"},if ledger.has_month_total{""}else{"，无本月合计"});
            for row in ledger.rows {
                let mut e=base(side,w,s,row.index);
                e.date=row.date;e.voucher=row.voucher;e.summary=row.summary;
                e.debit=row.debit;e.credit=row.credit;e.cents=e.credit-e.debit;e.account=account.clone();
                (e.party,e.project,e.period)=context(&e.summary);
                if side=="income" && e.summary=="期末损益结转" {e.excluded="期末损益结转".into();}
                if side=="tax" && regex::Regex::new(r"^结转\d{1,2}月销项税额").unwrap().is_match(&e.summary) && e.debit>0 && e.credit==0 {e.excluded="上期销项税结转（非本月开票）".into();}
                entries.push(e);
            }
        } else {
            // This exporter has no header. Accept only the evidenced 17-column ledger template.
            let all = s
                .rows
                .iter()
                .take(12)
                .flatten()
                .cloned()
                .collect::<Vec<_>>()
                .join(" ");
            let re = regex::Regex::new(r"(\d{6,})/([^\s]+)").unwrap();
            let Some(cap) = re.captures(&all) else {
                continue;
            };
            let code = &cap[1];
            if (side == "income" && !code.starts_with("6001"))
                || (side == "tax" && !all.contains("销项税额"))
            {
                return Err(format!("{} 科目与入口不符", w.filename));
            }
            account = cap[0].into();
            let cp = regex::Regex::new(r"(\d{4})\.(\d{2})-(\d{4})\.(\d{2})").unwrap();
            let p = cp.captures(&all).ok_or("缺少账套期间")?;
            if p[1] != p[3] || p[2] != p[4] {
                return Err("请按单月导出账套明细".into());
            }
            period = format!("{}-{}", &p[1], &p[2]);
            if s.column_start != 1 {
                return Err("无法安全识别无表头账套列，请使用原始三栏式导出".into());
            }
            let mut prev = None;
            let mut debits = 0;
            let mut credits = 0;
            let mut footer = false;
            for (i, r) in s.rows.iter().enumerate() {
                let summary = val(r, 4);
                if val(r, 0) == "核算单位：" {
                    company = val(r, 3);
                }
                if summary == "期初" {
                    let balance = money(&val(r, 15))?;
                    prev = Some(if val(r, 14) == "借" {
                        -balance
                    } else {
                        balance
                    });
                    continue;
                }
                if summary == "本月合计" {
                    if money(&val(r, 7))? != debits || money(&val(r, 11))? != credits {
                        return Err("本月合计与逐行借贷发生额不一致".into());
                    }
                    footer = true;
                    continue;
                }
                if !val(r, 2).starts_with("记-") {
                    continue;
                }
                if r.len() < 17 {
                    return Err("账套列数不完整".into());
                }
                let mut e = base(side, w, s, i);
                e.voucher = val(r, 2);
                e.summary = summary;
                e.account = account.clone();
                e.debit = money(&val(r, 7))?;
                e.credit = money(&val(r, 11))?;
                e.cents = e.credit - e.debit;
                debits += e.debit;
                credits += e.credit;
                let balance = money(&val(r, 15))?;
                let balance = if val(r, 14) == "借" {
                    -balance
                } else {
                    balance
                };
                if !matches!(val(r, 14).as_str(), "借" | "贷" | "平")
                    || prev.map(|v| v + e.cents != balance).unwrap_or(true)
                {
                    return Err(format!(
                        "{}第{}行余额不符，拒绝猜测借贷列",
                        w.filename, e.row
                    ));
                }
                prev = Some(balance);
                let m = val(r, 0).parse::<u32>().map_err(|_| "月份无效")?;
                let d = val(r, 1).parse::<u32>().map_err(|_| "日期无效")?;
                e.date =
                    crate::reconciliation::normalized_date(&format!("{}-{m:02}-{d:02}", &p[1]))
                        .ok_or("账套日期无效")?;
                if !e.date.starts_with(&period) {
                    return Err("交易日期超出导出期间".into());
                }
                (e.party, e.project, e.period) = context(&e.summary);
                if side == "income" && e.summary == "期末损益结转" {
                    e.excluded = "期末损益结转".into();
                }
                if side == "tax"
                    && regex::Regex::new(r"^结转\d{1,2}月销项税额")
                        .unwrap()
                        .is_match(&e.summary)
                    && e.debit > 0
                    && e.credit == 0
                {
                    e.excluded = "上期销项税结转（非本月开票）".into();
                }
                entries.push(e);
            }
            if !footer {
                return Err("无表头账套缺少本月合计，不能验证完整性".into());
            }
        }
    }
    if entries.is_empty() {
        if comparison_report(w) {
            let source=if side=="invoice"{"税务局或开票系统导出的原始发票明细"}else if side=="tax"{"用友导出的“销项税额明细.xls”，或从账套直接复制的“销项税额明细.xlsx”"}else{"用友导出的收入明细，或从账套直接复制的收入明细"};
            return Err(format!("已识别为差异比对报告，不能作为{}原始明细导入。报告中的匹配行可能重复展开，也不包含完整的原始借贷发生额；直接导入会漏算或重复计算。请在此入口选择{}。这份差异报告可用于参考核查。",source_label(side),source));
        }
        return Err(format!("未识别到{}有效明细。请确认所选文件是{}。",source_label(side),if side=="invoice"{"包含发票号码、金额、税额和价税合计的原始发票表"}else{"包含凭证号、摘要、借方和贷方发生额的账套原始明细（支持用友导出或直接复制格式）"}));
    }
    // Same-number lines may be item-level or repeated invoice totals. Never guess/double-count.
    if side == "invoice" {
        let mut seen = HashSet::new();
        if entries.iter().any(|e| !seen.insert(e.voucher.clone())) {
            return Err(
                "同发票号出现多行，无法确定是商品行还是重复票级合计；请导出票级明细再导入".into(),
            );
        }
    }
    let info = FileInfo {
        name: w.filename.clone(),
        side: side.into(),
        hash: w.sha256.clone(),
        company,
        period,
        account,
        count: entries.iter().filter(|e| e.excluded.is_empty()).count(),
        excluded: entries.iter().filter(|e| !e.excluded.is_empty()).count(),
        cents: entries
            .iter()
            .filter(|e| e.excluded.is_empty())
            .map(|e| e.cents)
            .sum(),
        tax: entries
            .iter()
            .filter(|e| e.excluded.is_empty())
            .map(|e| e.tax)
            .sum(),
    };
    Ok((entries, info))
}

pub(crate) fn native_format_error(w:&WorkbookSnapshot,side:&str)->Option<String>{parse_native(w,side).err()}

pub(crate) fn parse(w:&WorkbookSnapshot,side:&str)->Result<(Vec<Entry>,FileInfo),String>{
    match parse_native(w,side){
        Ok(result)=>Ok(result),
        Err(original)=>{
            if !crate::format_adapter::recognition_error(&original){return Err(original);}
            let Some(mapping)=crate::format_adapter::lookup(w,side) else {return Err(original)};
            let (rows,_preview)=crate::format_adapter::parse(w,&mapping)?;
            let mut entries=Vec::new();let mut company=String::new();let mut period=String::new();
            let account=match side {"income"=>"收入（AI识别格式，本地逐行验证）","tax"=>"销项税额（AI识别格式，本地逐行验证）",_=>""}.to_string();
            for row in rows {
                let s=w.sheets.iter().find(|s|s.name==row.sheet).ok_or("来源工作表不存在")?;
                let index=row.row.checked_sub(s.row_start).ok_or("来源行号无效")?;
                let mut e=base(side,w,s,index);
                e.date=row.date;e.voucher=row.voucher;e.summary=row.summary;e.party=row.party;
                e.cents=row.cents;e.tax=row.tax;e.gross=row.gross;e.debit=row.debit;e.credit=row.credit;e.account=account.clone();
                if side=="invoice"{
                    if !company.is_empty()&&!row.seller.is_empty()&&company!=row.seller{return Err("发票含多个销方，请分企业导入".into());}
                    if !row.seller.is_empty(){company=row.seller;}
                    if row.status.contains("作废"){e.excluded="作废发票（保留原行）".into();}
                    e.red_ref=regex::Regex::new(r"被红冲.*?发票号码[：:]\s*(\d{8,30})").unwrap().captures(&e.summary).map(|c|c[1].to_string()).unwrap_or_default();
                }else{
                    let this_month=e.date.get(..7).unwrap_or("");
                    if !period.is_empty()&&period!=this_month{return Err("账套明细期间不一致，请按单月导入".into());}
                    period=this_month.into();
                    let (party,project,memo_period)=context(&e.summary);
                    if e.party.is_empty(){e.party=party;}e.project=project;e.period=memo_period;
                    if side=="income"&&e.summary=="期末损益结转"{e.excluded="期末损益结转".into();}
                    if side=="tax"&&regex::Regex::new(r"^结转\d{1,2}月销项税额").unwrap().is_match(&e.summary)&&e.debit>0&&e.credit==0{e.excluded="上期销项税结转（非本月开票）".into();}
                }
                entries.push(e);
            }
            let info=FileInfo{name:w.filename.clone(),side:side.into(),hash:w.sha256.clone(),company,period,account,
                count:entries.iter().filter(|e|e.excluded.is_empty()).count(),excluded:entries.iter().filter(|e|!e.excluded.is_empty()).count(),
                cents:entries.iter().filter(|e|e.excluded.is_empty()).map(|e|e.cents).sum(),tax:entries.iter().filter(|e|e.excluded.is_empty()).map(|e|e.tax).sum()};
            Ok((entries,info))
        }
    }
}
pub(super) fn prepare(
    invoice: String,
    income: Vec<String>,
    tax: Vec<String>,
) -> Result<Review, String> {
    let mut s = prepare_input(invoice, income, tax)?;
    s.learned_rules = learning::active_rules(&conn()?, &s)?;
    local_rules::apply(&mut s);
    Ok(s)
}

fn prepare_input(invoice: String, income: Vec<String>, tax: Vec<String>) -> Result<Review, String> {
    if income.is_empty() && tax.is_empty() {
        return Err("至少选择一份收入或销项税额明细".into());
    }
    let mut s = Review {
        id: uuid::Uuid::new_v4().to_string(),
        created: chrono::Local::now().to_rfc3339(),
        files: vec![],
        entries: vec![],
        groups: vec![],
        notices: vec![],
        originals: vec![],
        ai_audit: vec![],
        subjects: vec![],
        learned_rules: vec![],
    };
    let mut seen = HashSet::new();
    for (side, paths) in [("invoice", vec![invoice]), ("income", income), ("tax", tax)] {
        for path in paths {
            let w = source_workbook::read(&path)?;
            if !seen.insert(w.sha256.clone()) {
                s.notices.push(format!("已跳过重复文件：{}", w.filename));
                continue;
            }
            let (rows, info) = parse(&w, side).map_err(|e| format!("{}：{e}", w.filename))?;
            if info.account.contains("用友复制表") {
                s.notices.push(format!("{}：已按双层表头识别借方/贷方本币列并逐行验证余额；原表无本科目和企业名，类型取自所选入口，对方科目不作为本科目。请核实复制来源账套。",w.filename));
                if info.account.contains("无本月合计") {s.notices.push(format!("{}：原表没有本月合计，只能校验已复制行的余额连续性，无法证明复制范围完整。",w.filename));}
            }
            s.entries.extend(rows);
            s.files.push(info);
            s.originals.push(w);
        }
    }
    let companies: HashSet<_> = s
        .files
        .iter()
        .filter(|f| !f.company.is_empty())
        .map(|f| &f.company)
        .collect();
    if companies.len() > 1 {
        return Err("文件企业名称不一致，请按同一账套导入".into());
    }
    let periods: HashSet<_> = s
        .files
        .iter()
        .filter(|f| !f.period.is_empty())
        .map(|f| &f.period)
        .collect();
    if periods.len() > 1 {
        return Err("账套明细期间不一致，请按同一月份导入".into());
    }
    if let Some(period) = periods.iter().next() {
        if s.entries
            .iter()
            .any(|e| e.side == "invoice" && !e.date.starts_with(period.as_str()))
        {
            s.notices
                .push("发票包含账套期间外日期，已保留，按业务依据核实跨期关系".into());
        }
    }
    let mut fingerprints = HashSet::new();
    for e in &s.entries {
        if !fingerprints.insert((&e.side, &e.date, &e.voucher, &e.summary, e.cents, e.tax)) {
            s.notices.push(format!(
                "疑似重复来源记录：{} 第{}行；未静默删除",
                e.file, e.row
            ));
        }
    }
    Ok(s)
}
pub(super) fn check(s: &Review, g: &Group) -> Result<(), String> {
    if matches!(g.origin.as_str(),"invoice_offset"|"invoice_netting") {return local_rules::check_offset(s,g);}
    if g.origin=="ledger_offset" {return local_rules::check_ledger_offset(s,g);}
    let sums = checked_group_totals(s, g)?;
    check_group_amounts(g, sums)
}

fn checked_group_totals(s: &Review, g: &Group) -> Result<[i64; 2], String> {
    if !matches!(g.dimension.as_str(), "income" | "tax")
        || g.invoice_ids.is_empty()
        || g.ledger_ids.is_empty()
        || g.invoice_ids.len() > 200
        || g.ledger_ids.len() > 200
    {
        return Err("核对维度或分组数量无效".into());
    }
    if g.reason.trim().chars().count() < 4 {
        return Err("请填写具体业务依据".into());
    }
    let mut seen = HashSet::new();
    let mut sums = [0i64; 2];
    for (n, ids) in [&g.invoice_ids, &g.ledger_ids].into_iter().enumerate() {
        for id in ids {
            if !seen.insert(id) {
                return Err("同组记录重复".into());
            }
            let e = s
                .entries
                .iter()
                .find(|e| e.id == *id)
                .ok_or("未知原始记录")?;
            if !e.excluded.is_empty()
                || e.side
                    != if n == 0 {
                        "invoice"
                    } else {
                        g.dimension.as_str()
                    }
            {
                return Err("分组包含排除项或错误来源".into());
            }
            if g.dimension == "tax" && n == 0 && e.tax == 0 {
                return Err("零税票无需税额核销".into());
            }
            sums[n] = sums[n]
                .checked_add(if n == 0 && g.dimension == "tax" {
                    e.tax
                } else {
                    e.cents
                })
                .ok_or("合计溢出")?;
            if s.groups.iter().any(|x| {
                x.id != g.id
                    && x.dimension == g.dimension
                    && x.status == "confirmed"
                    && (x.invoice_ids.contains(id) || x.ledger_ids.contains(id))
            }) {
                return Err("记录已在同一维度核销，请先撤销原组".into());
            }
        }
    }
    Ok(sums)
}

fn check_group_amounts(g: &Group, [invoice, ledger]: [i64; 2]) -> Result<(), String> {
    if invoice != ledger && !((is_manual_amount_override(&g.origin) || g.origin == "manual_assignment") && g.status == "confirmed") {
        return Err(format!("金额不等：发票{invoice}分，账套{ledger}分"));
    }
    Ok(())
}

fn add_manual_group(s: &mut Review, mut group: Group) -> Result<(), String> {
    let [invoice, ledger] = checked_group_totals(s, &group)?;
    if invoice != ledger {
        group.origin = MANUAL_AMOUNT_OVERRIDE.into();
        let difference = i128::from(ledger) - i128::from(invoice);
        group.reason = format!(
            "人工确认账票对应。导入原值：发票合计 {invoice} 分，账套合计 {ledger} 分，账套减发票 {difference:+} 分。"
        );
    }
    s.groups.push(group);
    Ok(())
}
fn conn() -> Result<Connection, String> {
    let dir = crate::ai_db::app_data_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let c = Connection::open(dir.join("invoice_joint_review.db")).map_err(|e| e.to_string())?;
    c.execute_batch("CREATE TABLE IF NOT EXISTS sessions(id TEXT PRIMARY KEY, created TEXT NOT NULL, body TEXT NOT NULL); CREATE TABLE IF NOT EXISTS learned_rules(id TEXT PRIMARY KEY, body TEXT NOT NULL);").map_err(|e|e.to_string())?;
    Ok(c)
}
fn save(c: &Connection, s: &Review) -> Result<(), String> {
    c.execute(
        "INSERT OR REPLACE INTO sessions VALUES(?1,?2,?3)",
        params![
            s.id,
            s.created,
            serde_json::to_string(s).map_err(|e| e.to_string())?
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}
fn load(c: &Connection, id: &str) -> Result<Review, String> {
    let body: String = c
        .query_row("SELECT body FROM sessions WHERE id=?1", [id], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&body).map_err(|e| e.to_string())
}
fn rerun_local(s:&mut Review) {
    s.groups.retain(|g|g.status=="confirmed" && !matches!(g.origin.as_str(),"local_auto"|"local"|"invoice_offset"|"invoice_netting"|"ledger_offset"));
    s.subjects.clear();
    s.notices.retain(|n|!n.starts_with("本地凭证规则") && !n.starts_with("本地金额规则") && !n.starts_with("本地组合搜索"));
    local_rules::apply(s);
}
#[tauri::command]
pub async fn joint_rerun_local(id:String)->Result<Review,String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard=STORE.lock().map_err(|e|e.to_string())?;
        let c=conn()?;let mut s=load(&c,&id)?;
        s.learned_rules=learning::active_rules(&c,&s)?;
        rerun_local(&mut s);save(&c,&s)?;Ok(s)
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
pub async fn joint_review_create(
    invoice: String,
    income: Vec<String>,
    tax: Vec<String>,
) -> Result<Review, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let s = prepare(invoice, income, tax)?;
        let _guard = STORE.lock().map_err(|e| e.to_string())?;
        save(&conn()?, &s)?;
        Ok(s)
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub fn joint_review_load(id: Option<String>) -> Result<Option<Review>, String> {
    let _guard = STORE.lock().map_err(|e| e.to_string())?;
    let c = conn()?;
    let id = match id {
        Some(id) => id,
        None => {
            let mut st = c
                .prepare("SELECT id FROM sessions ORDER BY created DESC LIMIT 1")
                .map_err(|e| e.to_string())?;
            let mut rows = st.query([]).map_err(|e| e.to_string())?;
            match rows.next().map_err(|e| e.to_string())? {
                Some(r) => r.get::<_, String>(0).map_err(|e| e.to_string())?,
                None => return Ok(None),
            }
        }
    };
    load(&c, &id).map(Some)
}
#[tauri::command]
pub fn joint_review_decide(id: String, group_id: String, action: String) -> Result<Review, String> {
    let _guard = STORE.lock().map_err(|e| e.to_string())?;
    let c = conn()?;
    let mut s = load(&c, &id)?;
    let i = s
        .groups
        .iter()
        .position(|g| g.id == group_id)
        .ok_or("未找到分组")?;
    match action.as_str() {
        "confirm" => {
            check(&s, &s.groups[i])?;
            s.groups[i].status = "confirmed".into();
        }
        "reject" => s.groups[i].status = "rejected".into(),
        "undo" if is_manual_amount_override(&s.groups[i].origin) || s.groups[i].origin == "manual_assignment" => {
            s.groups[i].status = "rejected".into();
        }
        "undo" => s.groups[i].status = "suggested".into(),
        _ => return Err("未知操作".into()),
    };
    save(&c, &s)?;
    if matches!(action.as_str(),"confirm"|"undo"|"reject") {learning::replay(&c)?;}
    Ok(s)
}
#[tauri::command]
pub fn joint_review_manual(
    id: String,
    dimension: String,
    invoice_ids: Vec<String>,
    ledger_ids: Vec<String>,
    reason: String,
) -> Result<Review, String> {
    let _guard = STORE.lock().map_err(|e| e.to_string())?;
    let mut c = conn()?;
    let tx = c.transaction().map_err(|e| e.to_string())?;
    let mut s = load(&tx, &id)?;
    let g = Group {
        id: uuid::Uuid::new_v4().to_string(),
        dimension,
        invoice_ids,
        ledger_ids,
        reason,
        status: "confirmed".into(),
        origin: "manual".into(),
    };
    add_manual_group(&mut s, g)?;
    save(&tx, &s)?;
    learning::replay(&tx)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(s)
}

#[cfg(test)]
#[path = "joint_tests.rs"]
mod tests;
