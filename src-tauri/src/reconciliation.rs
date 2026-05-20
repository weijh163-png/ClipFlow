use calamine::{open_workbook, Reader, Xlsx};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

fn load_sheet(fp: &str) -> Result<Vec<Vec<String>>, String> {
    let p = std::path::Path::new(fp);
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    if ext == "csv" {
        let c = std::fs::read_to_string(fp).map_err(|e| format!("CSV:{}", e))?;
        let c = c.strip_prefix('\u{FEFF}').unwrap_or(&c);
        let mut r = csv::ReaderBuilder::new().has_headers(false).flexible(true).from_reader(c.as_bytes());
        let mut rows = Vec::new();
        for rec in r.records() {
            let row: Vec<String> = rec.map_err(|e| format!("CSV:{}", e))?.iter().map(|s| s.trim().to_string()).collect();
            if row.iter().any(|v| !v.is_empty()) { rows.push(row); }
        }
        return Ok(rows);
    }
    let mut wb: Xlsx<_> = open_workbook(fp).map_err(|e| format!("Excel:{}", e))?;
    let sheets = wb.sheet_names().to_vec();
    if sheets.is_empty() { return Err("No sheets".into()); }
    let range = wb.worksheet_range(&sheets[0]).map_err(|e| format!("Sheet:{}", e))?;
    let mut rows = Vec::new();
    for r in range.rows() { let row: Vec<String> = r.iter().map(|c| c.to_string().trim().to_string()).collect(); if row.iter().any(|v| !v.is_empty()) { rows.push(row); } }
    Ok(rows)
}
fn parse_amount(s: &str) -> f64 { s.trim().replace(",","").replace("¥","").replace("$","").replace("￥","").parse().unwrap_or(0.0) }
fn parse_date(s: &str) -> i64 {
    let s = s.trim(); let parts: Vec<&str> = s.split(&['-','/','.','年','月','日'][..]).collect();
    if parts.len() >= 3 { let y:i32 = parts[0].parse().unwrap_or(0); let m:u32 = parts.get(1).and_then(|p| p.parse().ok()).unwrap_or(1); let d:u32 = parts.get(2).and_then(|p| p.split_whitespace().next().unwrap_or("").parse().ok()).unwrap_or(1);
        if y>2000 && m<=12 && d<=31 { return chrono::NaiveDate::from_ymd_opt(y,m,d).and_then(|dt| dt.and_hms_opt(0,0,0)).map(|dt| dt.and_utc().timestamp_millis()).unwrap_or(0); } }
    0
}
fn days_between(a: i64, b: i64) -> i64 { if a==0||b==0 {999} else {(a-b).abs()/86400000} }
fn similarity(a: &str, b: &str) -> f64 {
    let (a,b) = (a.trim().to_lowercase(), b.trim().to_lowercase()); if a==b {return 1.0;} if a.is_empty()||b.is_empty() {return 0.0;}
    let (ca,cb):(Vec<char>,Vec<char>) = (a.chars().collect(), b.chars().collect()); let (n,m) = (ca.len(),cb.len());
    let mut dp = vec![vec![0usize;m+1];n+1]; for i in 0..=n {dp[i][0]=i;} for j in 0..=m {dp[0][j]=j;}
    for i in 1..=n { for j in 1..=m { dp[i][j] = (dp[i-1][j]+1).min(dp[i][j-1]+1).min(dp[i-1][j-1]+if ca[i-1]==cb[j-1]{0}else{1}); } }
    1.0 - dp[n][m] as f64 / n.max(m) as f64
}
fn auto_detect(h: &[String], cand: &[&str]) -> usize { for c in cand { for (i,x) in h.iter().enumerate() { if x.to_lowercase().contains(c) {return i;} } } 0 }

// ─── 智能备注提取 ──────────────────────────────────

fn extract_remark_info(summary: &str) -> String {
    if summary.is_empty() { return String::new(); }
    let s = summary.trim();
    // 提取中文公司名/人名：连续2-8个汉字
    let chars: Vec<char> = s.chars().collect();
    let mut names: Vec<String> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] >= '\u{4e00}' && chars[i] <= '\u{9fff}' {
            let start = i; while i < chars.len() && chars[i] >= '\u{4e00}' && chars[i] <= '\u{9fff}' { i += 1; }
            let seg: String = chars[start..i].iter().collect();
            if seg.len() >= 2 && seg.len() <= 10 { names.push(seg); }
        } else { i += 1; }
    }
    // 去重取前2个
    let mut seen = HashSet::new(); names.retain(|n| seen.insert(n.clone()));
    names.truncate(2);
    names.join(" ")
}

fn is_refund_related(summary: &str) -> bool { let s = summary; s.contains("退")||s.contains("返")||s.contains("冲")||s.contains("回")||s.contains("refund") }

// ─── 类型 ──────────────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct ReconOptions { pub key_col: Option<usize>, pub amount_col: Option<usize>, pub date_col: Option<usize>, pub tolerance: Option<f64>, pub date_tolerance: Option<i64> }

#[derive(Debug, Serialize, Clone)]
pub struct MatchResult {
    pub summary: MatchSummary,
    pub matched: Vec<MatchRecord>,
    pub unmatched_book: Vec<UnmatchedItem>,
    pub unmatched_bank: Vec<UnmatchedItem>,
    pub same_amount_groups: Vec<SameAmountGroup>,
    pub refund_alerts: Vec<RefundAlert>,
}

#[derive(Debug, Serialize, Clone)]
pub struct MatchSummary { pub total_book: usize, pub total_bank: usize, pub matched_count: usize, pub unmatched_book: usize, pub unmatched_bank: usize, pub match_rate: f64 }

#[derive(Debug, Serialize, Clone)]
pub struct MatchRecord { pub confidence: f64, pub match_type: String, pub details: String, pub book_amount: f64, pub bank_amount: f64, pub diff: f64, pub book_row: Vec<String>, pub bank_row: Vec<String> }

#[derive(Debug, Serialize, Clone)]
pub struct UnmatchedItem { pub date: String, pub voucher_no: String, pub summary: String, pub amount: f64, pub counterparty: String, pub extracted_remark: String, pub warn_label: String, pub raw: Vec<String> }

#[derive(Debug, Serialize, Clone)]
pub struct SameAmountGroup { pub amount: f64, pub book_items: Vec<UnmatchedItem>, pub bank_items: Vec<UnmatchedItem>, pub diagnosis: String, pub cause: String, pub suggestion: String }

#[derive(Debug, Serialize, Clone)]
pub struct RefundAlert { pub book_items: Vec<UnmatchedItem>, pub bank_items: Vec<UnmatchedItem>, pub diagnosis: String }

// ─── 引擎 ──────────────────────────────────────────

#[tauri::command]
pub fn run_recon(file_book: String, file_bank: String, opts: ReconOptions) -> Result<MatchResult, String> {
    let rb = load_sheet(&file_book)?; let rbk = load_sheet(&file_bank)?;
    if rb.len()<2 || rbk.len()<2 { return Err("数据不足".into()); }
    let hb = &rb[0]; let hbk = &rbk[0];
    let mb = rb[1..].iter().map(|r| r.len()).max().unwrap_or(0); let mbk = rbk[1..].iter().map(|r| r.len()).max().unwrap_or(0);
    let ab = opts.amount_col.unwrap_or_else(|| auto_detect(hb,&["价税合计","含税金额","金额","amount"]));
    let abk = opts.amount_col.unwrap_or_else(|| auto_detect(hbk,&["金额","amount"]));
    let db = opts.date_col.unwrap_or_else(|| auto_detect(hb,&["日期","date"])); let dbk = opts.date_col.unwrap_or_else(|| auto_detect(hbk,&["日期","date"]));
    let nb = auto_detect(hb,&["购买方","客户","名称","buyer","对方"]); let nbk = auto_detect(hbk,&["对方户名","对方","户名","counterparty","付款方"]);
    let sb = auto_detect(hb,&["摘要","备注","描述"]); let sbk = auto_detect(hbk,&["摘要","备注","summary","remark"]);
    let vb = auto_detect(hb,&["凭证号","凭证","voucher"]); // voucher number
    let (ab,db,nb,sb,vb) = (ab.min(mb-1),db.min(mb-1),nb.min(mb-1),sb.min(mb-1),vb.min(mb-1));
    let (abk,dbk,nbk,sbk) = (abk.min(mbk-1),dbk.min(mbk-1),nbk.min(mbk-1),sbk.min(mbk-1));
    let tol = opts.tolerance.unwrap_or(0.5); let dtol = opts.date_tolerance.unwrap_or(30);

    #[derive(Clone)]
    struct Row { idx:usize,amount:f64,date_ts:i64,name:String,summary:String,voucher_no:String,raw:Vec<String> }
    let to_row = |i:usize, rows:&[Vec<String>],ac:usize,dc:usize,nc:usize,sc:usize,vc:usize| -> Row {
        let r = &rows[i]; Row { idx:i, amount:r.get(ac).map(|s|parse_amount(s)).unwrap_or(0.0),
            date_ts: if dc<r.len() {parse_date(&r[dc])}else{0}, name: r.get(nc).map(|s|s.trim().to_string()).unwrap_or_default(),
            summary: r.get(sc).map(|s|s.clone()).unwrap_or_default(), voucher_no: r.get(vc).map(|s|s.clone()).unwrap_or_default(), raw: r.clone() }
    };

    let br:Vec<Row> = (1..rb.len()).map(|i| to_row(i,&rb,ab,db,nb,sb,vb)).collect();
    let bkr:Vec<Row> = (1..rbk.len()).map(|i| to_row(i,&rbk,abk,dbk,nbk,sbk,0)).collect();

    let mut matched = Vec::new(); let mut ub = HashSet::new(); let mut ubk = HashSet::new();

    // R1: Exact
    for (bi,row_b) in br.iter().enumerate() { for (bki,row_bk) in bkr.iter().enumerate() { if ub.contains(&row_b.idx)||ubk.contains(&row_bk.idx) {continue;}
        if (row_b.amount-row_bk.amount).abs()>0.001 {continue;} if days_between(row_b.date_ts,row_bk.date_ts)>dtol {continue;} if similarity(&row_b.name,&row_bk.name)<0.5 {continue;}
        matched.push(MatchRecord{confidence:1.0,match_type:"exact".into(),details:"精确匹配".into(),book_amount:row_b.amount,bank_amount:row_bk.amount,diff:0.0,book_row:row_b.raw.clone(),bank_row:row_bk.raw.clone()});
        ub.insert(row_b.idx); ubk.insert(row_bk.idx); break; }}

    // R2: Tolerance
    for (bi,row_b) in br.iter().enumerate() { if ub.contains(&row_b.idx) {continue;} let mut best=None;
        for (bki,row_bk) in bkr.iter().enumerate() { if ubk.contains(&row_bk.idx) {continue;} if (row_b.amount-row_bk.amount).abs()>tol {continue;} if days_between(row_b.date_ts,row_bk.date_ts)>dtol {continue;} if similarity(&row_b.name,&row_bk.name)<0.5 {continue;} best=Some(bki); break; }
        if let Some(bki)=best { let row_bk=&bkr[bki]; let d=row_b.amount-row_bk.amount; matched.push(MatchRecord{confidence:0.95,match_type:"tolerance".into(),details:format!("容差¥{:.2}",d.abs()),book_amount:row_b.amount,bank_amount:row_bk.amount,diff:d,book_row:row_b.raw.clone(),bank_row:row_bk.raw.clone()}); ub.insert(row_b.idx); ubk.insert(row_bk.idx); }}

    // R3: Cross-period
    for (bi,row_b) in br.iter().enumerate() { if ub.contains(&row_b.idx) {continue;} for (bki,row_bk) in bkr.iter().enumerate() { if ubk.contains(&row_bk.idx) {continue;} if (row_b.amount-row_bk.amount).abs()>tol {continue;} let days=days_between(row_b.date_ts,row_bk.date_ts); if days<=dtol||days>90 {continue;} if similarity(&row_b.name,&row_bk.name)<0.5 {continue;} let d=row_b.amount-row_bk.amount; matched.push(MatchRecord{confidence:0.85,match_type:"cross-period".into(),details:format!("跨期{}天",days),book_amount:row_b.amount,bank_amount:row_bk.amount,diff:d,book_row:row_b.raw.clone(),bank_row:row_bk.raw.clone()}); ub.insert(row_b.idx); ubk.insert(row_bk.idx); break; }}

    // R4: Summary
    for (bi,row_b) in br.iter().enumerate() { if ub.contains(&row_b.idx) {continue;} for (bki,row_bk) in bkr.iter().enumerate() { if ubk.contains(&row_bk.idx) {continue;} if row_b.summary.is_empty()||row_bk.summary.is_empty() {continue;} let s=similarity(&row_b.summary,&row_bk.summary); if s<0.6 {continue;} if (row_b.amount-row_bk.amount).abs()>row_b.amount*0.15 {continue;} if days_between(row_b.date_ts,row_bk.date_ts)>60 {continue;} let d=row_b.amount-row_bk.amount; matched.push(MatchRecord{confidence:0.70+s*0.1,match_type:"summary".into(),details:format!("备注相似{:.0}%",s*100.0),book_amount:row_b.amount,bank_amount:row_bk.amount,diff:d,book_row:row_b.raw.clone(),bank_row:row_bk.raw.clone()}); ub.insert(row_b.idx); ubk.insert(row_bk.idx); break; }}

    // Build unmatched items
    let to_item = |r: &Row, is_book: bool| -> UnmatchedItem {
        let date = r.raw.get(if is_book {db} else {dbk}).cloned().unwrap_or_default();
        let remark = if is_book { String::new() } else { extract_remark_info(&r.summary) };
        let warn = String::new(); // will be filled later
        UnmatchedItem { date, voucher_no: r.voucher_no.clone(), summary: r.summary.clone(), amount: r.amount, counterparty: r.name.clone(), extracted_remark: remark, warn_label: warn, raw: r.raw.clone() }
    };

    let mut ub_items: Vec<UnmatchedItem> = br.iter().filter(|r| !ub.contains(&r.idx)).map(|r| to_item(r, true)).collect();
    let mut ubk_items: Vec<UnmatchedItem> = bkr.iter().filter(|r| !ubk.contains(&r.idx)).map(|r| to_item(r, false)).collect();

    // ─── 同金额组分析 ──────────────────────────────
    let mut same_groups = Vec::new();
    let amounts_b: HashMap<i64, Vec<usize>> = ub_items.iter().enumerate().filter_map(|(i,it)| { let k = (it.amount*100.0) as i64; if k>0 {Some((k,i))} else {None} }).fold(HashMap::new(), |mut m,(k,i)| {m.entry(k).or_default().push(i); m});
    let amounts_bk: HashMap<i64, Vec<usize>> = ubk_items.iter().enumerate().filter_map(|(i,it)| { let k = (it.amount*100.0) as i64; if k>0 {Some((k,i))} else {None} }).fold(HashMap::new(), |mut m,(k,i)| {m.entry(k).or_default().push(i); m});

    for (amt, b_indices) in &amounts_b {
        if let Some(bk_indices) = amounts_bk.get(amt) {
            let n = b_indices.len(); let m = bk_indices.len();
            if n == m { continue; } // equal count, no anomaly
            let diff = (n as i32 - m as i32).unsigned_abs() as usize;
            let (diag, cause, sugg) = if n > m {
                (format!("企业{}笔 vs 银行{}笔，多做{}笔", n, m, diff), "发票/账务摘要不匹配,或同一业务多张开票", "核对摘要和凭证号,确认是否重复记账,多余做冲销")
            } else {
                (format!("企业{}笔 vs 银行{}笔，漏做{}笔", n, m, diff), "银行流水已收付,企业未做凭证,或打款失败退回重付", "逐笔核对银行流水收付款人,补录遗漏凭证")
            };
            let mut book_items: Vec<UnmatchedItem> = b_indices.iter().map(|&i| ub_items[i].clone()).collect();
            let mut bank_items: Vec<UnmatchedItem> = bk_indices.iter().map(|&i| ubk_items[i].clone()).collect();
            // Sort: least likely to match first (different names)
            book_items.sort_by(|a,b| similarity(&a.summary,&b.summary).partial_cmp(&1.0).unwrap_or(std::cmp::Ordering::Equal));
            bank_items.sort_by(|a,b| similarity(&a.summary,&b.summary).partial_cmp(&1.0).unwrap_or(std::cmp::Ordering::Equal));
            // Mark warn labels
            let amt_str = format!("¥{:.0}", *amt as f64 / 100.0);
            for it in book_items.iter_mut() {
                it.warn_label = if n > m { format!("可能多做 {}", amt_str) } else { format!("可能漏做 {}", amt_str) };
            }
            for it in bank_items.iter_mut() {
                it.warn_label = if n > m { format!("多做 {}→点击排查", amt_str) } else { format!("漏做 {}→点击排查", amt_str) };
            }
            same_groups.push(SameAmountGroup { amount: *amt as f64 / 100.0, book_items, bank_items, diagnosis: diag, cause: cause.to_string(), suggestion: sugg.to_string() });
        }
    }

    // ─── 退款重付检测 ──────────────────────────────
    let mut refund_alerts = Vec::new();
    for bk_idx in (0..ubk_items.len()).collect::<Vec<_>>() {
        let it = &ubk_items[bk_idx];
        if !is_refund_related(&it.summary) && !is_refund_related(&it.counterparty) { continue; }
        // Look for ± same amount pattern nearby
        let mut related: Vec<usize> = vec![bk_idx];
        for (j, other) in ubk_items.iter().enumerate() {
            if j == bk_idx { continue; }
            if (it.amount - other.amount).abs() < 0.01 { related.push(j); }
        }
        if related.len() >= 2 {
            // Check if book side has fewer items
            let book_match = ub_items.iter().filter(|bi| (bi.amount - it.amount).abs() < 0.01).count();
            if book_match < related.len() {
                let items: Vec<UnmatchedItem> = related.iter().map(|&i| ubk_items[i].clone()).collect();
                let book_rel: Vec<UnmatchedItem> = ub_items.iter().filter(|bi| (bi.amount - it.amount).abs() < 0.01).cloned().collect();
                refund_alerts.push(RefundAlert { book_items: book_rel, bank_items: items, diagnosis: "银行流水有一进一出多笔,企业只做了一笔→可能打款失败退款重付".into() });
                // Mark items
                for i in related { ubk_items[i].warn_label = "重付未做回单→补凭证".into(); }
                break; // one alert per run
            }
        }
    }

    let total = matched.len() + ub_items.len();
    Ok(MatchResult {
        summary: MatchSummary { total_book: br.len(), total_bank: bkr.len(), matched_count: matched.len(), unmatched_book: ub_items.len(), unmatched_bank: ubk_items.len(),
            match_rate: if total>0 {(matched.len() as f64/total as f64*1000.0).round()/10.0}else{0.0} },
        matched, unmatched_book: ub_items, unmatched_bank: ubk_items, same_amount_groups: same_groups, refund_alerts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn w(path: &std::path::Path, rows: &[&[&str]]) {
        let mut wtr = csv::Writer::from_path(path).unwrap();
        for r in rows { wtr.write_record(r.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap(); }
        wtr.flush().unwrap();
    }
    fn opts() -> ReconOptions { ReconOptions{key_col:None,amount_col:None,date_col:None,tolerance:Some(0.5),date_tolerance:Some(30)} }

    #[test] fn t1_remark() { assert!(!extract_remark_info("北京科技 货款").is_empty()); assert!(is_refund_related("退款")); }

    #[test] fn t2_same_amount() {
        let d=std::env::temp_dir();let bf=d.join("sa_b.csv");let bkf=d.join("sa_bk.csv");
        w(&bf,&[&["金额","日期","摘要"],&["5000","2024-01-01","A"],&["5000","2024-01-01","B"],&["5000","2024-01-01","C"]]);
        w(&bkf,&[&["金额","日期","对方"],&["5000","2024-01-01","X"],&["5000","2024-01-01","Y"]]);
        let r=run_recon(bf.to_str().unwrap().into(),bkf.to_str().unwrap().into(),opts()).unwrap();
        assert!(r.same_amount_groups.len()>=1);let _=std::fs::remove_file(&bf);let _=std::fs::remove_file(&bkf);
    }

    #[test] fn t3_matching() {
        let d=std::env::temp_dir();let bf=d.join("m_b.csv");let bkf=d.join("m_bk.csv");
        w(&bf,&[&["日期","摘要","金额"],&["2024-01-10","货款A","5000"],&["2024-01-12","货款B","3000"]]);
        w(&bkf,&[&["日期","摘要","金额"],&["2024-01-10","货款A","5000"],&["2024-01-12","货款B","3000"]]);
        let r=run_recon(bf.to_str().unwrap().into(),bkf.to_str().unwrap().into(),opts()).unwrap();
        assert_eq!(r.summary.matched_count,2);let _=std::fs::remove_file(&bf);let _=std::fs::remove_file(&bkf);
    }

    #[test] fn t4_stability() {
        for run in 1..=3 {let d=std::env::temp_dir();let bf=d.join(format!("r{}_b.csv",run));let bkf=d.join(format!("r{}_bk.csv",run));
        w(&bf,&[&["日期","摘要","金额"],&["2024-01-10","货款A","5000"],&["2024-01-12","货款B","3000"]]);
        w(&bkf,&[&["日期","摘要","金额"],&["2024-01-10","货款A","5000"],&["2024-01-12","货款B","3000"]]);
        let r=run_recon(bf.to_str().unwrap().into(),bkf.to_str().unwrap().into(),opts()).unwrap();
        assert_eq!(r.summary.matched_count,2);let _=std::fs::remove_file(&bf);let _=std::fs::remove_file(&bkf);}
    }
}
