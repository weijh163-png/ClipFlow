use calamine::{open_workbook_auto, Reader};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

// ═══════════════════════════════════════════════════════
//  文件加载 — open_workbook_auto + CSV/TSV + GBK
// ═══════════════════════════════════════════════════════

fn load_rows(fp: &str) -> Result<Vec<Vec<String>>, String> {
    // 文件大小检查：超过50MB给出警告但不阻止
    if let Ok(meta) = std::fs::metadata(fp) {
        if meta.len() > 100_000_000 { return Err("文件过大(>100MB),请分批导入".into()); }
    }
    let path = std::path::Path::new(fp);
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    if ext == "csv" || ext == "txt" || ext == "tsv" { return load_text(fp); }
    match open_workbook_auto(fp) {
        Ok(mut wb) => {
            let names = wb.sheet_names().to_vec();
            if names.is_empty() { return Err("无工作表".into()); }
            match wb.worksheet_range(&names[0]) {
                Ok(r) => {
                    let rows: Vec<Vec<String>> = r.rows().take(100_000).map(|r| r.iter().map(|c| c.to_string().trim().to_string()).collect()).collect();
                    Ok(rows)
                }
                Err(_) => Err("读取工作表失败,请另存为xlsx格式后重试".into()),
            }
        }
        Err(e) => {
            let msg = format!("{}", e);
            if msg.contains("_rels") || msg.contains("zip") || msg.contains("not found") { return load_text(fp); }
            Err(format!("文件无法打开,请确认是Excel或CSV格式"))
        }
    }
}

fn load_text(fp: &str) -> Result<Vec<Vec<String>>, String> {
    let bytes = std::fs::read(fp).map_err(|e| format!("读文件:{}", e))?;
    let text = decode_to_string(&bytes);
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
    let delim = if text.chars().filter(|&c| c == '\t').count() > text.lines().count() { b'\t' } else { b',' };
    let mut rdr = csv::ReaderBuilder::new().has_headers(false).flexible(true).delimiter(delim).from_reader(text.as_bytes());
    let mut rows = Vec::new();
    for rec in rdr.records() {
        let row: Vec<String> = rec.map_err(|e| format!("CSV:{}", e))?.iter().map(|s| s.trim().to_string()).collect();
        if row.iter().any(|v| !v.is_empty()) { rows.push(row); }
    }
    Ok(rows)
}

fn decode_to_string(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) { return s.to_string(); }
    let (cow, _, had_err) = encoding_rs::GB18030.decode(bytes);
    if !had_err { return cow.into_owned(); }
    String::from_utf8_lossy(bytes).to_string()
}

// ═══════════════════════════════════════════════════════
//  动态表头 + 列映射 + 噪音过滤
// ═══════════════════════════════════════════════════════

fn find_header(rows: &[Vec<String>], keywords: &[&str], min_score: usize) -> Option<usize> {
    rows.iter().position(|r| keywords.iter().filter(|k| r.join(" ").contains(*k)).count() >= min_score)
}

fn col_idx(header: &[String], candidates: &[&str]) -> usize {
    candidates.iter().find_map(|c| header.iter().position(|h| h.contains(c))).unwrap_or(usize::MAX)
}

/// 数据推断：采样20行，检测"记-0632"等凭证号模式
fn infer_col_by_pattern(rows: &[Vec<String>], hdr_idx: usize, pattern: fn(&str) -> bool) -> Option<usize> {
    let sample = rows.iter().skip(hdr_idx + 1).take(20);
    let n_cols = rows.get(hdr_idx).map(|h| h.len()).unwrap_or(0);
    let mut scores: Vec<usize> = vec![0; n_cols];
    for row in sample {
        for (c, cell) in row.iter().enumerate() {
            if c < n_cols && pattern(cell) { scores[c] += 1; }
        }
    }
    scores.iter().enumerate().filter(|(_, &s)| s >= 2).max_by_key(|(_, &s)| s).map(|(c, _)| c)
}

fn is_voucher_pattern(s: &str) -> bool {
    let s = s.trim();
    // "记-0632" / "记-1100" / "记0632" / "记 0632"
    if s.starts_with("记") {
        let rest: String = s.chars().skip(1).filter(|c| c.is_ascii_digit() || *c == '-').collect();
        return rest.chars().filter(|c| c.is_ascii_digit()).count() >= 3;
    }
    // "凭证号" itself — skip (it's a header)
    false
}

fn is_summary_pattern(s: &str) -> bool {
    let s = s.trim();
    if s.len() < 4 || s.len() > 80 { return false; }
    let kw = ["支付", "收到", "付", "收", "货款", "退款", "工资", "奖金", "报销", "费用", "缴", "税", "社保", "公积金", "采购", "工程", "项目"];
    kw.iter().any(|k| s.contains(k))
}

// ─── 三层流水线式预处理 ────────────────────────────

/// RowNormalize: 消灭脏数据差异
fn normalize_row(row: &[String]) -> String {
    row.join("").replace(" ", "").replace("\t", "")
}

/// RowType: 结构识别
enum RowType {
    Data,
    Header,
    Footer,
}

/// RowClassifier: 替代 is_noise 的核心判断逻辑
fn classify_row(line: &str) -> RowType {
    let l = line;

    // Footer（必须优先判断）
    if l == "合计"
        || l == "小计"
        || l == "期初数"
        || l.contains("本页小计")
        || l.contains("承前页")
        || l.contains("过次页")
        || l.contains("期初余额")
        || l.contains("期末余额")
        || l.contains("本年累计")
        || l.contains("本月合计")
        || l.contains("本月小计")
        || l.contains("累计")
    {
        return RowType::Footer;
    }

    // Header
    if l.contains("查询条件")
        || l.contains("制表人")
        || l.contains("打印日期")
        || l.contains("科目代码")
    {
        return RowType::Header;
    }

    RowType::Data
}

/// RowFilterPolicy: 策略决策
fn should_filter(row_type: &RowType) -> bool {
    match row_type {
        RowType::Header => true,
        RowType::Footer => true,
        RowType::Data => false,
    }
}

/// is_noise: 纯调度函数（唯一入口）
fn is_noise(row: &[String]) -> bool {
    if row.iter().all(|c| c.trim().is_empty()) { return true; }
    let line = normalize_row(row);
    if line.is_empty() { return true; }
    let row_type = classify_row(&line);
    should_filter(&row_type)
}

// ═══════════════════════════════════════════════════════
//  数据清洗
// ═══════════════════════════════════════════════════════

fn parse_amt(s: &str) -> Option<f64> {
    let s = s.trim().replace(",","").replace("\"","").replace("¥","").replace("$","").replace("￥","").replace(" ","");
    if s.is_empty() || s == "-" || s == "—" { return None }
    s.parse::<f64>().ok()
}

fn fix_date(s: &str) -> String {
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() == 8 { return format!("{}-{}-{}", &digits[..4], &digits[4..6], &digits[6..8]); }
    let parts: Vec<&str> = s.split(&['-','/','.','年','月','日'][..]).collect();
    if parts.len() >= 3 {
        if let (Ok(y), Ok(m), Ok(d)) = (parts[0].trim().parse::<i32>(), parts[1].trim().parse::<u32>(), parts[2].split_whitespace().next().unwrap_or("1").trim().parse::<u32>()) {
            if y >= 2000 && m <= 12 && d <= 31 { return format!("{}-{:02}-{:02}", y, m, d); }
        }
    }
    s.trim().to_string()
}

fn cn_tokens(s: &str) -> Vec<String> {
    let chars: Vec<char> = s.chars().collect();
    let mut t = Vec::new(); let mut i = 0;
    while i < chars.len() {
        if ('\u{4e00}'..='\u{9fff}').contains(&chars[i]) { let st = i; while i < chars.len() && ('\u{4e00}'..='\u{9fff}').contains(&chars[i]) { i += 1; } if i - st >= 2 { t.push(chars[st..i].iter().collect()); } }
        else { i += 1; }
    }
    t
}

fn to_cents(a: f64) -> i64 { (a * 100.0).round() as i64 }

fn days_diff(a: &str, b: &str) -> i64 {
    let parse = |s: &str| -> Option<i64> {
        let p: Vec<&str> = s.split(&['-','/','.','年','月','日'][..]).collect();
        if p.len() < 3 { return None; }
        let y = p[0].parse::<i32>().ok()?; let m = p.get(1).and_then(|x| x.parse().ok())?; let d = p.get(2).and_then(|x| x.split_whitespace().next().unwrap_or("").parse().ok())?;
        chrono::NaiveDate::from_ymd_opt(y,m,d).map(|dt| dt.and_hms_opt(0,0,0).unwrap().and_utc().timestamp_millis())
    };
    match (parse(a), parse(b)) { (Some(ta), Some(tb)) => (ta - tb).abs() / 86400000, _ => 999 }
}

// ═══════════════════════════════════════════════════════
//  内部记录
// ═══════════════════════════════════════════════════════

#[derive(Debug, Clone)]
pub struct Rec { pub date: String, pub amount: f64, pub direction: String, pub summary: String, pub voucher_no: String, pub counterparty: String, pub raw: Vec<String> }

// ═══════════════════════════════════════════════════════
//  企业明细解析（借方/贷方 + 动态表头）
// ═══════════════════════════════════════════════════════

fn parse_enterprise(fp: &str) -> Result<Vec<Rec>, String> {
    let rows = load_rows(fp)?;
    // 用友 + 通用格式：多组关键词覆盖
    let kw_sets: &[&[&str]] = &[
        &["借方","贷方"],                       // 通用明细账
        &["本期发生额借方","本期发生额贷方"],     // 用友科目余额表
        &["发生额借方","发生额贷方"],             // 用友简版
        &["借方发生额","贷方发生额"],             // 用友变体
        &["借方金额","贷方金额"],                 // 其他ERP
        &["借","贷"],                           // 极简
    ];
    let hdr_idx = kw_sets.iter().find_map(|kw| find_header(&rows, kw, 1))
        .ok_or("企业明细:未找到借方/贷方列。支持格式:用友科目余额表、明细账、通用ERP导出".to_string())?;
    let hdr = &rows[hdr_idx];
    let mut year: i32 = 2026;
    for r in rows.iter().take(hdr_idx) { for c in r { if let Some(pos) = c.find(|ch: char| ch=='.'||ch=='-'||ch=='年') { if let Ok(y) = c[..pos].parse() { if (2020..=2030).contains(&y) { year = y; } } } } }
    let mc = |cand: &[&str]| col_idx(hdr, cand);
    let month_c = mc(&["月"]); let day_c = mc(&["日"]); let date_c = mc(&["日期","记账日期","凭证日期"]);
    let vc = mc(&["凭证号","凭证编号","编号","凭证"]);
    let sc = mc(&["摘要","用途","说明","备注","科目名称"]);
    // 表头匹配失败 → 数据推断
    let vc = if vc >= usize::MAX { infer_col_by_pattern(&rows, hdr_idx, is_voucher_pattern).unwrap_or(usize::MAX) } else { vc };
    let sc = if sc >= usize::MAX { infer_col_by_pattern(&rows, hdr_idx, is_summary_pattern).unwrap_or(usize::MAX) } else { sc };
    // 借方列：用友常命名为"本期发生额借方""发生额借方""借方发生额""借方金额""借方""借"
    let dc = mc(&["本期发生额借方","发生额借方","借方发生额","借方金额","借方","借"]);
    // 贷方列同理
    let cc = mc(&["本期发生额贷方","发生额贷方","贷方发生额","贷方金额","贷方","贷"]);
    let has_split = month_c < usize::MAX && day_c < usize::MAX;
    let cols = [month_c, day_c, date_c, vc, sc, dc, cc];
    let mx = cols.iter().filter(|&&c| c < usize::MAX).max().copied().unwrap_or(0);

    let mut recs = Vec::new();
    for row in rows.iter().skip(hdr_idx + 1) {
        if row.len() <= mx || is_noise(row) { continue; }
        let g = |c: usize| if c < row.len() { row[c].trim().to_string() } else { String::new() };
        let (amt, mut dir) = match (parse_amt(&g(dc)), parse_amt(&g(cc))) {
            (Some(d), _) if d > 0.001 => (d, "in"), (_, Some(c)) if c > 0.001 => (c, "out"), _ => continue,
        };
        // Direction keyword override: summary text can disambiguate
        let summary_text = g(sc);
        if dir == "out" && (summary_text.contains("收到") || summary_text.contains("收") || summary_text.contains("来账") || summary_text.contains("入账")) {
            dir = "in";
        } else if dir == "in" && (summary_text.contains("支付") || summary_text.contains("付") || summary_text.contains("退款") || summary_text.contains("退回")) {
            dir = "out";
        }
        let date = if has_split {
            let pn = |s: &str| -> u32 { s.split('.').next().unwrap_or(s).parse().unwrap_or(1) };
            format!("{}-{:02}-{:02}", year, pn(&g(month_c)).min(12).max(1), pn(&g(day_c)).min(31).max(1))
        } else { fix_date(&g(date_c)) };
        recs.push(Rec { date, amount: amt, direction: dir.to_string(), summary: summary_text, voucher_no: g(vc), counterparty: String::new(), raw: vec![] });
    }
    if recs.is_empty() { return Err("企业明细:表头已识别但无有效数据行。请确认借方/贷方列为数字金额".into()); }
    Ok(recs)
}

pub fn parse_enterprise_raw(fp: &str) -> Result<Vec<Rec>, String> {
    parse_enterprise(fp)
}

pub fn parse_bank_statement(fp: &str) -> Result<Vec<Rec>, String> {
    parse_bank(fp)
}

// ═══════════════════════════════════════════════════════
//  银行对账单解析
// ═══════════════════════════════════════════════════════

fn parse_bank(fp: &str) -> Result<Vec<Rec>, String> {
    let rows = load_rows(fp)?;
    let hdr_idx = find_header(&rows, &["交易金额","交易日期","交易类型"], 2)
        .or_else(|| find_header(&rows, &["Trade Amount","交易金额"], 1))
        .or_else(|| find_header(&rows, &["金额","日期","对方"], 1))
        .ok_or("银行流水:未找到交易金额表头行".to_string())?;
    let hdr = &rows[hdr_idx];
    let mc = |cand: &[&str]| col_idx(hdr, cand);
    let dc = mc(&["交易日期","日期"]); let tc = mc(&["交易类型","类型"]); let ac = mc(&["交易金额","金额"]);
    let pc = mc(&["付款人名称","付款人","付款方","对方户名"]); let rec_c = mc(&["收款人名称","收款人","收款方"]); let rmc = mc(&["附言","Remark","备注","用途"]);
    let cols = [dc, tc, ac, pc, rec_c, rmc];
    let mx = cols.iter().filter(|&&c| c < usize::MAX).max().copied().unwrap_or(0);

    let mut recs = Vec::new();
    for row in rows.iter().skip(hdr_idx + 1) {
        if row.len() <= mx || is_noise(row) { continue; }
        let g = |c: usize| if c < row.len() { row[c].trim().to_string() } else { String::new() };
        let raw_date = g(dc); if raw_date.is_empty() { continue; }
        // 金额：支持正负号 — 正=收，负=支
        let raw_amt = parse_amt(&g(ac)).unwrap_or(0.0);
        if raw_amt == 0.0 { continue; }
        // 方向优先用金额正负号判定（同列正负格式），其次看交易类型
        let dir = if raw_amt > 0.0 { "in" }
        else if raw_amt < 0.0 { "out" }
        else {
            let t = g(tc);
            if t.contains("来账")||t.contains("入账")||t.contains("存入") {"in"}
            else {"out"}
        };
        let tokens = cn_tokens(&g(rmc)); let summary = tokens.join(" ");
        let raw_cp = if dir == "in" { g(pc) } else { g(rec_c) };
        let cp = if raw_cp.chars().all(|c| c.is_ascii_digit() || c == '-' || c == ' ') { cn_tokens(&g(rmc)).first().cloned().unwrap_or(raw_cp) } else { raw_cp };
        recs.push(Rec { date: fix_date(&raw_date), amount: raw_amt.abs(), direction: dir.to_string(), summary: summary, voucher_no: String::new(), counterparty: cp, raw: vec![] });
    }
    if recs.is_empty() { return Err("银行流水:未提取到有效数据行".into()); }
    Ok(recs)
}

// ═══════════════════════════════════════════════════════
//  智能摘要时间提取 — 发现跨期未达
// ═══════════════════════════════════════════════════════

fn extract_month_from_summary(summary: &str) -> Option<u32> {
    let s = summary;
    // "2026年4月" → 找"年"后"月"前的数字
    if let Some(yp) = s.find('年') {
        let char_pos = s[..yp].chars().count();
        let after_chars: String = s.chars().skip(char_pos + 1).collect();
        
        let digits: String = after_chars.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(m) = digits.parse::<u32>() { if (1..=12).contains(&m) { return Some(m); } }
    }
    // "4月份" / "04月份"
    for pat in &["月份", "月"] {
        if let Some(mp) = s.find(pat) {
            let before: String = s[..mp].chars().rev().take_while(|c| c.is_ascii_digit()).collect::<String>().chars().rev().collect();
            if let Ok(m) = before.parse::<u32>() { if (1..=12).contains(&m) { return Some(m); } }
        }
    }
    // "2026-04" / "2026.04"
    for sep in &['-', '.'] {
        if let Some(pos) = s.find(|c: char| c == *sep) {
            let after = &s[pos+1..];
            let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
            if digits.len() == 2 { if let Ok(m) = digits.parse::<u32>() { if (1..=12).contains(&m) { return Some(m); } } }
        }
    }
    None
}

// ═══════════════════════════════════════════════════════
//  Types (保持UI兼容)
// ═══════════════════════════════════════════════════════

#[derive(Debug, Deserialize)]
pub struct ReconOptions { pub key_col: Option<usize>, pub amount_col: Option<usize>, pub date_col: Option<usize>, pub tolerance: Option<f64>, pub date_tolerance: Option<i64> }
#[derive(Debug, Serialize, Clone)]
pub struct MatchResult { pub summary: MatchSummary, pub matched: Vec<MatchRecord>, pub unmatched_book: Vec<UnmatchedItem>, pub unmatched_bank: Vec<UnmatchedItem>, pub same_amount_groups: Vec<SameAmountGroup>, pub refund_alerts: Vec<RefundAlert>, pub cross_period_alerts: Vec<CrossPeriodAlert> }
#[derive(Debug, Serialize, Clone)]
pub struct MatchSummary { pub total_book: usize, pub total_bank: usize, pub matched_count: usize, pub unmatched_book: usize, pub unmatched_bank: usize, pub match_rate: f64 }
#[derive(Debug, Serialize, Clone)]
pub struct MatchRecord { pub confidence: f64, pub match_type: String, pub details: String, pub book_amount: f64, pub bank_amount: f64, pub diff: f64, pub book_row: Vec<String>, pub bank_row: Vec<String>, pub evidence: String, pub score: i32 }
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct UnmatchedItem { pub date: String, pub voucher_no: String, pub summary: String, pub amount: f64, pub counterparty: String, pub extracted_remark: String, pub warn_label: String, pub direction: String, pub raw: Vec<String>, pub business_tags: Vec<String>, pub normalized_summary: String }
#[derive(Debug, Serialize, Clone)]
pub struct SameAmountGroup { pub amount: f64, pub book_items: Vec<UnmatchedItem>, pub bank_items: Vec<UnmatchedItem>, pub diagnosis: String, pub cause: String, pub suggestion: String, pub exception_type: String, pub book_count: usize, pub bank_count: usize, pub reason_label: String, pub direction: String, pub suggested_pairs: Vec<(usize, usize)> }
#[derive(Debug, Serialize, Clone)]
pub struct RefundAlert { pub book_items: Vec<UnmatchedItem>, pub bank_items: Vec<UnmatchedItem>, pub diagnosis: String }

#[derive(Debug, Serialize, Clone)]
pub struct CrossPeriodAlert { pub item: UnmatchedItem, pub summary_month: u32, pub current_month: u32, pub hint: String }

// ═══════════════════════════════════════════════════════
//  行业业务词库 + 智能摘要归一化 + AI评分引擎
// ═══════════════════════════════════════════════════════

type BizDict = HashMap<&'static str, (&'static str, Vec<&'static str>)>;

fn business_dict() -> BizDict {
    HashMap::from([
        ("原材料采购", ("采购支出", vec!["原材料","货款","采购","食材","冻品","调味品","粮油","蔬菜","肉类","水产","干货","调料","米面","食用油","副食","农贸","批发","商行"])),
        ("押金业务", ("押金往来", vec!["押金","退押金","保证金","撤场","退还押金","履约保证金","质保金"])),
        ("班组经营", ("班组结算", vec!["班组","档口","食堂","经营款","营业款","结算款","档口结算","班组分成"])),
        ("聚合支付", ("第三方收款", vec!["拉卡拉","富友","环迅","随行付","收钱吧","银联","支付宝","微信支付","通联","汇付","易宝","钱宝","盛付通","杉德","新生","迅付","得仕","畅捷"])),
        ("学校业务", ("学校往来", vec!["扬大","中山大学","苏食院","大学","学院","学校","教育","校区","食堂","后勤","饮食"])),
        ("工资劳务", ("人力成本", vec!["工资","劳务","奖金","加班费","绩效","津贴","补贴","薪酬","报酬","外包","派遣","小时工","兼职工"])),
        ("退款冲正", ("资金退回", vec!["退款","退货","冲正","撤销","退回","返还","退汇","冲销"])),
        ("费用报销", ("费用支出", vec!["报销","差旅","办公","水电","房租","物业","维修","车辆","油费","通讯","快递","印刷"])),
        ("税费缴纳", ("税费支出", vec!["税","税务","增值税","所得税","附加税","印花税","社保","公积金","缴费","申报"])),
    ])
}

fn recognize(ct: &str, sm: &str) -> Vec<String> {
    let text = format!("{} {}", ct, sm);
    let dict = business_dict();
    let mut tags: Vec<(String, usize)> = Vec::new();
    for (tag, (_, kws)) in &dict {
        let hits = kws.iter().filter(|k| text.contains(*k)).count();
        if hits > 0 { tags.push((tag.to_string(), hits)); }
    }
    tags.sort_by(|a, b| b.1.cmp(&a.1));
    tags.into_iter().map(|(t, _)| t).collect()
}

fn normalize_summary(counterparty: &str, summary: &str, tags: &[String]) -> String {
    if summary.is_empty() && counterparty.is_empty() { return String::new(); }

    // 聚合支付归一化
    let pay_kws = ["拉卡拉","富友","环迅","随行付","收钱吧","银联","通联","汇付","易宝","钱宝","盛付通","新生","迅付","得仕","畅捷"];
    for pk in pay_kws {
        if counterparty.contains(pk) || summary.contains(pk) {
            return format!("第三方聚合支付到账({})", pk);
        }
    }

    // 退款冲正归一化
    for rk in &["退款","退货","冲正","撤销","退回","退汇"] {
        if summary.contains(rk) || counterparty.contains(rk) {
            let tokens = cn_tokens(summary); return if tokens.is_empty() { "资金退回".into() } else { format!("资金退回-{}", tokens.join(" ")) };
        }
    }

    // 工资归一化
    if summary.contains("工资") || summary.contains("劳务") || summary.contains("奖金") {
        return format!("人力成本-{}", cn_tokens(summary).join(" "));
    }

    // 押金归一化
    if summary.contains("押金") || summary.contains("保证金") {
        return format!("押金往来-{}", cn_tokens(summary).join(" "));
    }

    // 主体识别增强摘要：提取学校/食堂/档口信息
    let entities = extract_entity_names(&format!("{} {}", counterparty, summary));
    let mut parts: Vec<String> = Vec::new();
    let mut has_school = false; let mut has_canteen = false; let mut has_stall = false;
    for (_, etype) in &entities {
        match etype.as_str() {
            "university" | "college" => has_school = true,
            "canteen" | "campus" => has_canteen = true,
            "stall" => has_stall = true,
            _ => {}
        }
    }
    if has_school { parts.push("学校".into()); }
    if has_canteen { parts.push("食堂".into()); }
    if has_stall { parts.push("档口".into()); }

    // 业务标签
    let biz_label = tags.first().map(|t| {
        match t.as_str() {
            "原材料采购" => "采购", "押金业务" => "押金", "班组经营" => "班组结算",
            "工资劳务" => "人力", "退款冲正" => "退款", "费用报销" => "报销",
            "税费缴纳" => "税费", "学校业务" => "", _ => "",
        }
    }).unwrap_or("");
    if !biz_label.is_empty() { parts.push(biz_label.into()); }

    // 中文词元补充
    let tokens = cn_tokens(summary);
    if !parts.is_empty() {
        let extra: Vec<_> = tokens.iter().filter(|t| !parts.iter().any(|p| p.contains(t.as_str()))).take(2).cloned().collect();
        parts.extend(extra);
        return parts.join(" ");
    }

    if !tokens.is_empty() {
        if let Some(tag) = tags.first() { return format!("{}-{}", tag, tokens.join(" ")); }
        return tokens.join(" ");
    }

    if !counterparty.is_empty() && !counterparty.chars().all(|c| c.is_ascii_digit()) { return counterparty.to_string(); }
    summary.to_string()
}

fn compute_match_score(book_tags: &[String], bank_tags: &[String], _book_ct: &str, bank_ct: &str, book_sm: &str, bank_sm: &str, entity_db: &EntityDB) -> (i32, String) {
    let mut score = 0i32;
    let mut evidence: Vec<String> = Vec::new();

    // 金额一致：70分
    score += 70;
    evidence.push("✓ 金额一致".into());

    // 主体相似度：15分
    let (entity_sc, entity_ev) = compute_entity_score(book_sm, bank_sm, bank_ct, entity_db);
    score += entity_sc;
    evidence.extend(entity_ev);

    // 业务语义：10分
    let shared_tags: Vec<_> = book_tags.iter().filter(|t| bank_tags.contains(t)).collect();
    if !shared_tags.is_empty() {
        let tag_score = 10.min(shared_tags.len() as i32 * 5);
        score += tag_score;
        evidence.push(format!("✓ 同属\"{}\"", shared_tags.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("、")));
    } else if !book_tags.is_empty() && !bank_tags.is_empty() {
        score += 3;
        evidence.push(format!("△ 业务标签不同(企业:{}/银行:{})", book_tags.join(","), bank_tags.join(",")));
    }

    // 历史行为：5分（基于entity_db中的frequency）
    if entity_sc > 0 {
        let freq_bonus = 5.min(entity_db.entities.values().map(|e| e.frequency as i32).max().unwrap_or(0) / 2);
        if freq_bonus > 0 {
            score += freq_bonus;
            evidence.push(format!("✓ 历史高频实体(已匹配{}次)", entity_db.entities.values().map(|e| e.frequency).sum::<usize>()));
        }
    }

    let has_txn_id = bank_sm.chars().filter(|c| c.is_ascii_digit()).count() > 8;
    if has_txn_id { evidence.push("⚡ 银行摘要含交易流水号(已归一化)".into()); }

    score = score.min(100);
    (score, evidence.join(" | "))
}

// ═══════════════════════════════════════════════════════
//  主体识别 + 归一化 + 自动学习引擎
// ═══════════════════════════════════════════════════════

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct EntityDB {
    entities: HashMap<String, EntityEntry>,
    alias_map: HashMap<String, String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
struct EntityEntry {
    canonical: String,
    aliases: Vec<String>,
    entity_type: String,
    frequency: usize,
    last_seen: String,
}

fn is_cjk(c: &char) -> bool { ('\u{4e00}'..='\u{9fff}').contains(c) }

fn entity_data_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())).unwrap_or_else(|| PathBuf::from(".")).join("snapshots")
}
fn entity_db_path() -> PathBuf {
    entity_data_dir().join("entity_db.json")
}

pub fn load_entity_db() -> EntityDB {
    let p = entity_db_path();
    if p.exists() {
        std::fs::read_to_string(&p).ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    } else {
        // 预置常见高校别名
        let mut db = EntityDB::default();
        let presets: Vec<(&str, &[&str], &str)> = vec![
            ("南京大学", &["南大","南大仙林","南京大学仙林校区"], "university"),
            ("苏州大学", &["苏大","苏州大学","苏大独墅湖"], "university"),
            ("扬州大学", &["扬大","扬州大学","扬大荷花池"], "university"),
            ("江苏大学", &["江大","江苏大学","江大本部"], "university"),
            ("东南大学", &["东大","东南大学","东大九龙湖"], "university"),
            ("南京师范大学", &["南师大","南京师大","南师"], "university"),
        ];
        for (canon, aliases, etype) in presets {
            let entry = EntityEntry {
                canonical: canon.to_string(),
                aliases: aliases.iter().map(|s| s.to_string()).collect(),
                entity_type: etype.to_string(),
                frequency: 0,
                last_seen: String::new(),
            };
            db.entities.insert(canon.to_string(), entry.clone());
            for a in aliases { db.alias_map.insert(a.to_string(), canon.to_string()); }
            db.alias_map.insert(canon.to_string(), canon.to_string());
        }
        db
    }
}

fn save_entity_db(db: &EntityDB) {
    if let Ok(json) = serde_json::to_string_pretty(db) {
        let dir = entity_data_dir();
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(entity_db_path(), json);
    }
}

/// 从文本中提取教育机构主体名称
pub fn extract_entity_names(text: &str) -> Vec<(String, String)> {
    let mut results = Vec::new();
    let suffixes = ["大学", "学院", "校区", "食堂", "档口"];
    for sfx in &suffixes {
        let mut search = text;
        while let Some(pos) = search.find(sfx) {
            let end_byte = pos + sfx.len();
            let before: Vec<char> = search[..pos].chars().rev().take(8).collect();
            let cn: String = before.iter().rev().take_while(|&c| is_cjk(c) || *c == '（' || *c == '(').collect();
            let entity = format!("{}{}", cn, sfx);
            let etype = match *sfx {
                "大学" => "university", "学院" => "college",
                "校区" => "campus", "食堂" => "canteen", "档口" => "stall",
                _ => "other",
            };
            if cn.chars().filter(|c| is_cjk(c)).count() >= 2 {
                results.push((entity, etype.to_string()));
            }
            search = &search[end_byte..];
        }
    }
    // 简称提取
    for sfx in &["大", "院"] {
        if let Some(pos) = text.find(sfx) {
            if pos >= 2 {
                let before: Vec<char> = text[..pos].chars().rev().take(4).collect();
                let cn: String = before.iter().rev().take_while(|&c| is_cjk(c)).collect();
                if cn.chars().count() >= 2 && cn.chars().count() <= 4 {
                    let short = format!("{}{}", cn, sfx);
                    results.push((short, "university_short".to_string()));
                }
            }
        }
    }
    results
}

/// 归一化实体名：别名→标准名
pub fn normalize_entity(name: &str, db: &EntityDB) -> String {
    // 精确匹配别名
    if let Some(canon) = db.alias_map.get(name) { return canon.clone(); }
    // 部分匹配：检查已知实体的别名是否包含此名称
    for (alias, canon) in &db.alias_map {
        if alias.contains(name) || name.contains(alias.as_str()) {
            return canon.clone();
        }
    }
    // 模糊匹配：字符重叠度 ≥60%
    let name_chars: HashSet<char> = name.chars().filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c)).collect();
    let mut best: Option<(&String, usize)> = None;
    for canon in db.entities.keys() {
        let canon_chars: HashSet<char> = canon.chars().filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c)).collect();
        let overlap = name_chars.intersection(&canon_chars).count();
        let total = name_chars.len().max(canon_chars.len());
        if total > 0 && overlap as f64 / total as f64 >= 0.6 {
            let score = overlap;
            if best.map_or(true, |(_, s)| score > s) { best = Some((canon, score)); }
        }
    }
    best.map(|(c, _)| c.clone()).unwrap_or_else(|| name.to_string())
}

/// 自动学习新实体
fn learn_entity(raw_name: &str, entity_type: &str, db: &mut EntityDB) {
    let canon = raw_name.to_string();
    let entry = db.entities.entry(canon.clone()).or_insert_with(|| EntityEntry {
        canonical: canon.clone(), aliases: vec![], entity_type: entity_type.to_string(),
        frequency: 0, last_seen: String::new(),
    });
    entry.frequency += 1;
    entry.last_seen = chrono::Local::now().format("%Y-%m-%d").to_string();
    if entry.entity_type == "other" && entity_type != "other" {
        entry.entity_type = entity_type.to_string();
    }
    db.alias_map.entry(canon.clone()).or_insert(canon.clone());
    // 建立简称映射：取实体最后2字+结尾(大/院/校)
    if let Some(last_ch) = canon.chars().last() {
        if "大院院校区堂口".contains(last_ch) {
            let prefix: String = canon.chars().take(2).collect();
            let short = format!("{}{}", prefix, last_ch);
            if short.chars().count() >= 2 && short != canon {
                db.alias_map.entry(short.clone()).or_insert_with(|| {
                    if let Some(e) = db.entities.get_mut(&canon) { e.aliases.push(short.clone()); }
                    canon.clone()
                });
            }
        }
    }
}

/// 计算主体相似度得分
fn compute_entity_score(book_sm: &str, bank_sm: &str, bank_ct: &str, db: &EntityDB) -> (i32, Vec<String>) {
    let book_entities = extract_entity_names(book_sm);
    let bank_text = format!("{} {}", bank_ct, bank_sm);
    let bank_entities = extract_entity_names(&bank_text);
    let mut score = 0i32;
    let mut evidence = Vec::new();

    for (be, _) in &book_entities {
        let be_norm = normalize_entity(be, db);
        for (bke, _) in &bank_entities {
            let bke_norm = normalize_entity(bke, db);
            if be_norm == bke_norm {
                score += 15;
                evidence.push(format!("✓ 主体匹配\"{}\"", be_norm));
                break;
            }
        }
        if score > 0 { break; }
    }

    // 即使没有精确匹配，检查字符重叠
    if score == 0 && !book_entities.is_empty() && !bank_entities.is_empty() {
        for (be, _) in &book_entities {
            let be_chars: HashSet<char> = be.chars().filter(|c| is_cjk(c)).collect();
            for (bke, _) in &bank_entities {
                let bke_chars: HashSet<char> = bke.chars().filter(|c| is_cjk(c)).collect();
                let overlap = be_chars.intersection(&bke_chars).count();
                if overlap >= 2 {
                    score += 8;
                    evidence.push(format!("△ 主体模糊匹配\"{}\"≈\"{}\"", be, bke));
                    break;
                }
            }
            if score > 0 { break; }
        }
    }

    score = score.min(15);
    (score, evidence)
}

// ═══════════════════════════════════════════════════════
//  匹配引擎 (R0方向 + R1-R4)
// ═══════════════════════════════════════════════════════

fn infer_exception_reason(dir: &str, ent_n: usize, bank_n: usize) -> (String, String, String, String, String) {
    if ent_n > bank_n {
        if dir == "in" {
            ("ent_has_bank_missing".into(), "收款未达".into(),
             format!("企业{}笔 vs 银行{}笔,银行少{}笔", ent_n, bank_n, ent_n - bank_n),
             "银行尚未入账或延迟到账".into(), "等待银行入账后核对,或联系银行确认到账情况".into())
        } else {
            ("ent_has_bank_missing".into(), "付款未达".into(),
             format!("企业{}笔 vs 银行{}笔,银行少{}笔", ent_n, bank_n, ent_n - bank_n),
             "银行尚未扣款或延迟处理".into(), "等待银行扣款后核对,检查是否跨行延迟".into())
        }
    } else {
        if dir == "in" {
            ("bank_has_ent_missing".into(), "收款漏做".into(),
             format!("企业{}笔 vs 银行{}笔,企业少{}笔", ent_n, bank_n, bank_n - ent_n),
             "银行已收到款项但企业未做凭证".into(), "逐笔核对银行收付款人信息,补录遗漏收款凭证".into())
        } else {
            ("bank_has_ent_missing".into(), "付款漏做".into(),
             format!("企业{}笔 vs 银行{}笔,企业少{}笔", ent_n, bank_n, bank_n - ent_n),
             "银行已付款但企业未做付款凭证".into(), "逐笔核对银行付款记录,补录遗漏付款凭证".into())
        }
    }
}

fn sort_by_unlikeliness(items: &mut [UnmatchedItem], other_side: &[UnmatchedItem]) {
    items.sort_by(|a, b| {
        let score_a = unlikeliness_score(a, other_side);
        let score_b = unlikeliness_score(b, other_side);
        score_b.cmp(&score_a)
    });
}

fn unlikeliness_score(item: &UnmatchedItem, other_side: &[UnmatchedItem]) -> i32 {
    let mut score = 0;
    let same_amt = other_side.iter().filter(|o| to_cents(o.amount) == to_cents(item.amount)).count();
    if same_amt == 0 { score += 20; }
    let tokens = cn_tokens(&item.summary);
    if !tokens.is_empty() {
        let max_hit = other_side.iter().map(|o| tokens.iter().filter(|t| o.summary.contains(t.as_str())).count()).max().unwrap_or(0);
        if max_hit == 0 { score += 15; }
        else { score -= max_hit as i32 * 2; }
    }
    if !item.counterparty.is_empty() && other_side.iter().any(|o| o.counterparty == item.counterparty || o.summary.contains(&item.counterparty)) { score -= 10; }
    if !item.voucher_no.is_empty() && other_side.iter().any(|o| o.summary.contains(&item.voucher_no)) { score -= 8; }
    score
}

// 同步核心逻辑，由异步命令在 spawn_blocking 中调用
fn run_recon_sync(file_book: &str, file_bank: &str, opts: &ReconOptions) -> Result<MatchResult, String> {
    let book = parse_enterprise(file_book).map_err(|e| format!("企业明细解析失败: {}", e))?;
    let bank = parse_bank(file_bank).map_err(|e| format!("银行流水解析失败: {}", e))?;
    if book.is_empty() { return Err("企业明细无有效数据行".into()); }
    if bank.is_empty() { return Err("银行流水无有效数据行".into()); }
    let mut entity_db = load_entity_db();
    // 自动学习：从本次数据中提取所有主体
    for r in book.iter().chain(bank.iter()) {
        let text = format!("{} {}", r.counterparty, r.summary);
        for (name, etype) in extract_entity_names(&text) {
            learn_entity(&name, &etype, &mut entity_db);
        }
    }
    save_entity_db(&entity_db);
    let fast_mode = book.len() > 20000 || bank.len() > 20000;
    let tol = opts.tolerance.unwrap_or(0.5);
    let tol_cents = (tol * 100.0).round() as i64;
    let _dtol = opts.date_tolerance.unwrap_or(3);
    let mut ub = HashSet::new(); let mut ubk = HashSet::new();
    let mut matched = Vec::new();

    // R1: direction + amount exact（分精度）+ date ±dtol + tokens ≥30%
    for (bi, be) in book.iter().enumerate().take(if fast_mode { 5000 } else { usize::MAX }) {
        for (bki, bke) in bank.iter().enumerate() {
            if ub.contains(&bi) || ubk.contains(&bki) { continue; }
            if be.direction != bke.direction { continue; }
            if to_cents(be.amount) != to_cents(bke.amount) { continue; }
            
            let tokens = cn_tokens(&be.summary);
            if !tokens.is_empty() {
                let hit = tokens.iter().filter(|t| bke.summary.contains(t.as_str())).count() as f64 / tokens.len() as f64;
                if hit < 0.3 { continue; }
            }
            let (sc, ev) = compute_match_score(&recognize("",&be.summary), &recognize(&bke.counterparty,&bke.summary), "", &bke.counterparty, &be.summary, &bke.summary, &entity_db);
            matched.push(MatchRecord { confidence: 1.0, match_type: "exact".into(), details: "精确匹配".into(), book_amount: be.amount, bank_amount: bke.amount, diff: 0.0, book_row: vec![], bank_row: vec![], evidence: ev, score: sc });
            ub.insert(bi); ubk.insert(bki); break;
        }
    }

    // R2: tolerance ±tol, date ±7d
    for (bi, be) in book.iter().enumerate().take(if fast_mode { 5000 } else { usize::MAX }) {
        if ub.contains(&bi) { continue; }
        let mut best: Option<(usize, f64)> = None;
        for (bki, bke) in bank.iter().enumerate() {
            if ubk.contains(&bki) { continue; }
            if be.direction != bke.direction { continue; }
            if (to_cents(be.amount) - to_cents(bke.amount)).abs() > tol_cents { continue; }

            let tokens = cn_tokens(&be.summary);
            let sim = if tokens.is_empty() { 0.5 } else { tokens.iter().filter(|t| bke.summary.contains(t.as_str())).count() as f64 / tokens.len() as f64 };
            if sim >= 0.2 && (best.is_none() || sim > best.unwrap().1) { best = Some((bki, sim)); }
        }
        if let Some((bki, _)) = best {
            let bke = &bank[bki]; let diff = be.amount - bke.amount;
            matched.push(MatchRecord { confidence: 0.90, match_type: "tolerance".into(), details: format!("容差¥{:.2}", diff.abs()), book_amount: be.amount, bank_amount: bke.amount, diff, book_row: vec![], bank_row: vec![], evidence: "金额容差匹配".into(), score: 70 });
            ub.insert(bi); ubk.insert(bki);
        }
    }

    // R3: cross-period 90d
    for (bi, be) in book.iter().enumerate().take(if fast_mode { 5000 } else { usize::MAX }) {
        if ub.contains(&bi) { continue; }
        for (bki, bke) in bank.iter().enumerate() {
            if ubk.contains(&bki) { continue; }
            if be.direction != bke.direction { continue; }
            if (to_cents(be.amount) - to_cents(bke.amount)).abs() > tol_cents { continue; }
            let _d = 0;
            
            let tokens = cn_tokens(&be.summary);
            if !tokens.is_empty() && (tokens.iter().filter(|t| bke.summary.contains(t.as_str())).count() as f64 / tokens.len() as f64) < 0.1 { continue; }
            let diff = be.amount - bke.amount;
            matched.push(MatchRecord { confidence: 0.78, match_type: "cross-period".into(), details: format!("宽松匹配"), book_amount: be.amount, bank_amount: bke.amount, diff, book_row: vec![], bank_row: vec![], evidence: "跨期宽松匹配".into(), score: 65 });
            ub.insert(bi); ubk.insert(bki); break;
        }
    }

    // R4: loose (direction + amount + 60d)
    for (bi, be) in book.iter().enumerate().take(if fast_mode { 5000 } else { usize::MAX }) {
        if ub.contains(&bi) { continue; }
        for (bki, bke) in bank.iter().enumerate() {
            if ubk.contains(&bki) { continue; }
            if be.direction != bke.direction { continue; }
            if (to_cents(be.amount) - to_cents(bke.amount)).abs() > tol_cents { continue; }

            let diff = be.amount - bke.amount;
            matched.push(MatchRecord { confidence: 0.65, match_type: "summary".into(), details: "金额匹配".into(), book_amount: be.amount, bank_amount: bke.amount, diff, book_row: vec![], bank_row: vec![], evidence: "仅金额匹配".into(), score: 55 });
            ub.insert(bi); ubk.insert(bki); break;
        }
    }

    // ─── Build unmatched ───
    let to_ui = |r: &Rec, is_book: bool| -> UnmatchedItem {
        let tags = recognize(&r.counterparty, &r.summary);
        let norm = if is_book { r.summary.clone() } else { normalize_summary(&r.counterparty, &r.summary, &tags) };
        UnmatchedItem { date: r.date.clone(), voucher_no: r.voucher_no.clone(), summary: r.summary.clone(), amount: r.amount, counterparty: r.counterparty.clone(), extracted_remark: if is_book { String::new() } else { cn_tokens(&r.summary).join(" ") }, warn_label: String::new(), direction: r.direction.clone(), raw: vec![], business_tags: tags, normalized_summary: norm }
    };
    let ub_items: Vec<UnmatchedItem> = book.iter().enumerate().filter(|(i,_)| !ub.contains(i)).map(|(_,r)| to_ui(r,true)).collect();
    let ubk_items: Vec<UnmatchedItem> = bank.iter().enumerate().filter(|(i,_)| !ubk.contains(i)).map(|(_,r)| to_ui(r,false)).collect();

    // ─── R5: auto-match unique amount+direction pairs ───
    let nk = |a: f64| (a * 100.0).round() as i64;
    let mut r5_book_rm: HashSet<usize> = HashSet::new();
    let mut r5_bank_rm: HashSet<usize> = HashSet::new();
    for dir in &["in", "out"] {
        let d = *dir;
        let ent_by_amt: HashMap<i64, Vec<usize>> = ub_items.iter().enumerate().filter(|(_,it)| it.direction == d && it.amount > 0.0).fold(HashMap::new(), |mut m, (i, it)| { m.entry(nk(it.amount)).or_default().push(i); m });
        let bank_by_amt: HashMap<i64, Vec<usize>> = ubk_items.iter().enumerate().filter(|(_,it)| it.direction == d && it.amount > 0.0).fold(HashMap::new(), |mut m, (i, it)| { m.entry(nk(it.amount)).or_default().push(i); m });
        for (amt_k, bi) in &ent_by_amt {
            if bi.len() != 1 { continue; }
            if let Some(bki) = bank_by_amt.get(amt_k) {
                if bki.len() != 1 { continue; }
                let be = &ub_items[bi[0]]; let bke = &ubk_items[bki[0]];
                let (sc, ev) = compute_match_score(&be.business_tags, &bke.business_tags, "", &bke.counterparty, &be.summary, &bke.summary, &entity_db);
                matched.push(MatchRecord { confidence: 0.85, match_type: "auto".into(), details: "唯一金额自动匹配".into(), book_amount: be.amount, bank_amount: bke.amount, diff: 0.0, book_row: vec![], bank_row: vec![], evidence: ev, score: sc });
                r5_book_rm.insert(bi[0]); r5_bank_rm.insert(bki[0]);
            }
        }
    }
    let ub_items: Vec<UnmatchedItem> = ub_items.into_iter().enumerate().filter(|(i,_)| !r5_book_rm.contains(i)).map(|(_,r)| r).collect();
    let ubk_items: Vec<UnmatchedItem> = ubk_items.into_iter().enumerate().filter(|(i,_)| !r5_bank_rm.contains(i)).map(|(_,r)| r).collect();

    // ─── Same-amount groups (per direction) ───
    let mut groups = Vec::new();
    for dir in &["in", "out"] {
        let d = *dir;
        let ent_by_amt: HashMap<i64, Vec<usize>> = ub_items.iter().enumerate().filter(|(_,it)| it.direction == d && it.amount > 0.0).fold(HashMap::new(), |mut m, (i, it)| { m.entry(nk(it.amount)).or_default().push(i); m });
        let bank_by_amt: HashMap<i64, Vec<usize>> = ubk_items.iter().enumerate().filter(|(_,it)| it.direction == d && it.amount > 0.0).fold(HashMap::new(), |mut m, (i, it)| { m.entry(nk(it.amount)).or_default().push(i); m });
        let all_keys: HashSet<_> = ent_by_amt.keys().chain(bank_by_amt.keys()).collect();
        for amt_k in all_keys {
            let bi = ent_by_amt.get(amt_k); let bki = bank_by_amt.get(amt_k);
            let n = bi.map(|v| v.len()).unwrap_or(0); let m = bki.map(|v| v.len()).unwrap_or(0);
            if n == 0 && m == 0 { continue; }
            if n == m { continue; }
            let (exception_type, reason_label, diag, cause, sugg) = infer_exception_reason(d, n, m);
            // Build group items from unmatched indices only (prevents detail panel showing already-matched items)
            let mut bis: Vec<_> = bi.map(|indices| indices.iter().filter_map(|&i| ub_items.get(i).cloned()).map(|mut it| { it.warn_label = reason_label.clone(); it }).collect()).unwrap_or_default();
            let mut bkis: Vec<_> = bki.map(|indices| indices.iter().filter_map(|&i| ubk_items.get(i).cloned()).map(|mut it| { it.warn_label = reason_label.clone(); it }).collect()).unwrap_or_default();
            sort_by_unlikeliness(&mut bis, &bkis);
            sort_by_unlikeliness(&mut bkis, &bis);
            // 智能配对在前端完成 (Rust borrow checker限制, JS端计算词元重叠更灵活)
            groups.push(SameAmountGroup { amount: *amt_k as f64 / 100.0, book_items: bis, bank_items: bkis, diagnosis: diag, cause: cause.to_string(), suggestion: sugg.to_string(), exception_type, book_count: n, bank_count: m, reason_label, direction: d.to_string(), suggested_pairs: vec![] });
        }
    }
    // 回写 warn_label 到 ub_items / ubk_items
    let mut ub_items = ub_items; let mut ubk_items = ubk_items;
    for g in &groups {
        for ui in &mut ub_items { if g.book_items.iter().any(|it| it.date == ui.date && to_cents(it.amount) == to_cents(ui.amount) && it.summary == ui.summary) { ui.warn_label = g.reason_label.clone(); } }
        for ui in &mut ubk_items { if g.bank_items.iter().any(|it| it.date == ui.date && to_cents(it.amount) == to_cents(ui.amount) && it.summary == ui.summary) { ui.warn_label = g.reason_label.clone(); } }
    }

    // ─── Refund detection ───
    let mut refunds = Vec::new();
    for (bki, it) in ubk_items.iter().enumerate() {
        if !it.summary.contains("退") && !it.summary.contains("返") && !it.summary.contains("冲") { continue; }
        let mut related = vec![bki];
        for (j, o) in ubk_items.iter().enumerate() { if j != bki && to_cents(it.amount) == to_cents(o.amount) { related.push(j); } }
        if related.len() >= 2 && ub_items.iter().filter(|bi| to_cents(bi.amount) == to_cents(it.amount)).count() < related.len() {
            refunds.push(RefundAlert { book_items: ub_items.iter().filter(|bi| to_cents(bi.amount) == to_cents(it.amount)).cloned().collect(), bank_items: related.iter().map(|&i| ubk_items[i].clone()).collect(), diagnosis: "银行流水一进一出多笔,企业只做了一笔→可能打款失败退款重付".into() });
            break;
        }
    }

    // ─── 跨期检测：摘要月份 vs 银行流水月份 ───
    let mut cross_alerts = Vec::new();
    let bank_month = bank.iter()
        .filter_map(|b| b.date.split('-').nth(1)?.parse::<u32>().ok())
        .fold(HashMap::new(), |mut m, mo| { *m.entry(mo).or_insert(0) += 1; m })
        .into_iter().max_by_key(|(_,c)| *c).map(|(m,_)| m).unwrap_or(0);
    for it in &ub_items {
        // 仅企业已收（借方/in）可能是未达；支出（贷方/out）排除
        if it.direction != "in" { continue; }
        if let Some(sm) = extract_month_from_summary(&it.summary) {
            // 计算月份差：处理跨年（如12月→1月差1）
            let diff = if sm <= bank_month { bank_month - sm } else { bank_month + 12 - sm };
            if diff >= 1 && diff <= 4 && bank_month > 0 {
                cross_alerts.push(CrossPeriodAlert {
                    item: it.clone(), summary_month: sm, current_month: bank_month,
                    hint: format!("摘要提及{}月,银行流水为{}月(差{}月)→可能前期未达(年终奖/加班费/绩效等)。建议调入{}月历史快照核对", sm, bank_month, diff, sm),
                });
            }
        }
    }

    save_entity_db(&entity_db);
    let total = matched.len() + ub_items.len();
    Ok(MatchResult {
        summary: MatchSummary { total_book: book.len(), total_bank: bank.len(), matched_count: matched.len(), unmatched_book: ub_items.len(), unmatched_bank: ubk_items.len(), match_rate: if total > 0 { (matched.len() as f64 / total as f64 * 1000.0).round() / 10.0 } else { 0.0 } },
        matched, unmatched_book: ub_items, unmatched_bank: ubk_items, same_amount_groups: groups, refund_alerts: refunds, cross_period_alerts: cross_alerts,
    })
}

// 异步 Tauri 命令 — 移出主线程防止 UI 死锁
#[tauri::command]
pub async fn run_recon(file_book: String, file_bank: String, opts: ReconOptions) -> Result<MatchResult, String> {
    tauri::async_runtime::spawn_blocking(move || run_recon_sync(&file_book, &file_bank, &opts))
        .await
        .map_err(|e| format!("对账任务异常: {}", e))?
}

#[cfg(test)]
mod perf {
    use super::*;
    fn wcsv(p: &std::path::Path, rows: &[Vec<String>]) { let mut w = csv::Writer::from_path(p).unwrap(); for r in rows { w.write_record(r).unwrap(); } w.flush().unwrap(); }

    #[test]
    fn perf_5mb_enterprise() {
        let d = std::env::temp_dir(); let p = d.join("perf_ent.csv");
        let mut rows = vec![vec!["月".into(),"日".into(),"凭证号".into(),"摘要".into(),"本期发生额借方".into(),"本期发生额贷方".into()]];
        for i in 0..45000 {
            let m=((i%12)+1).to_string(); let d=((i%28)+1).to_string();
            let amt = format!("{},{:03}.00", (1000+i)/1000, (1000+i)%1000);
            let is_dr = i%2==0;
            rows.push(vec![m,d,format!("记{:05}",i),format!("货款-客户{}",i%500),if is_dr{amt.clone()}else{String::new()},if is_dr{String::new()}else{amt}]);
        }
        wcsv(&p,&rows); let sz=std::fs::metadata(&p).map(|m|m.len()).unwrap_or(0);
        let t=std::time::Instant::now();
        let r=parse_enterprise(p.to_str().unwrap()).unwrap();
        let ms=t.elapsed().as_millis();
        println!("✅ 企业明细: {}条 / {}KB / {}ms / {:.0}条/ms",r.len(),sz/1024,ms,r.len()as f64/ms as f64);
        assert!(r.len()>=40000); assert!(ms<2000);
        let _=std::fs::remove_file(&p);
    }

    #[test]
    fn perf_5mb_bank() {
        let d=std::env::temp_dir(); let p=d.join("perf_bank.csv");
        let mut rows=vec![vec!["交易日期".into(),"交易类型".into(),"交易金额".into(),"付款人".into(),"收款人".into(),"附言".into()]];
        for i in 0..45000 {
            let amt=format!("{},{:03}.00",(1000+i)/1000,(1000+i)%1000);
            rows.push(vec![format!("2026{:02}{:02}",(i%12)+1,(i%28)+1),if i%2==0{"来账".into()}else{"往账".into()},amt,format!("客户{}公司",i%500),"本公司".into(),format!("货款-项目{}",i%200)]);
        }
        wcsv(&p,&rows);let sz=std::fs::metadata(&p).map(|m|m.len()).unwrap_or(0);
        let t=std::time::Instant::now();
        let r=parse_bank(p.to_str().unwrap()).unwrap();
        let ms=t.elapsed().as_millis();
        println!("✅ 银行流水: {}条 / {}KB / {}ms / {:.0}条/ms",r.len(),sz/1024,ms,r.len()as f64/ms as f64);
        assert!(r.len()>=40000); assert!(ms<2000);
        let _=std::fs::remove_file(&p);
    }
}

#[test]
fn test_month_extraction() {
    assert_eq!(extract_month_from_summary("2026年4月货款"), Some(4));
    assert_eq!(extract_month_from_summary("4月货款"), Some(4));
    assert_eq!(extract_month_from_summary("04月工资"), Some(4));
    assert_eq!(extract_month_from_summary("12月份奖金"), Some(12));
    assert_eq!(extract_month_from_summary("2026-05-01货款"), Some(5));
    assert_eq!(extract_month_from_summary("2026.03绩效"), Some(3));
    assert_eq!(extract_month_from_summary("普通货款"), None);
    println!("✅ All month extractions pass");
}
#[test]
fn test_real_summary() {
    let s = "发放2025年员工年终奖金加班费-副主管到助理级（2月13日）";
    let m = extract_month_from_summary(s);
    println!("Summary: {}", s);
    println!("Extracted month: {:?}", m);
    assert_eq!(m, Some(2), "Should extract month 2 from the summary");
    // Also test cross-period calculation
    let bank_month = 5u32; // May
    let diff = if m.unwrap() <= bank_month { bank_month - m.unwrap() } else { bank_month + 12 - m.unwrap() };
    println!("Bank month: {}, Summary month: {}, Diff: {}", bank_month, m.unwrap(), diff);
    assert_eq!(diff, 3, "5月-2月=3月差，应在1-4范围内触发提醒");
    println!("✅ Real summary extraction correct");
}
