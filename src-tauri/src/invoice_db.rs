use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;

// ═══════════════════════════════════════════════════════
//  Types
// ═══════════════════════════════════════════════════════

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Invoice {
    pub id: Option<i64>,
    pub date: String,
    pub invoice_no: String,
    pub counterparty: String,
    pub summary: String,
    pub amount: f64,
    pub direction: String,
    pub category: String,
    pub status: String,
    pub matched: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct BankTransaction {
    pub id: Option<i64>,
    pub date: String,
    pub amount: f64,
    pub direction: String,
    pub counterparty: String,
    pub summary: String,
    pub matched: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct MatchResult {
    pub invoice_id: i64,
    pub bank_txn_id: i64,
    pub invoice_date: String,
    pub bank_date: String,
    pub invoice_no: String,
    pub invoice_summary: String,
    pub bank_summary: String,
    pub counterparty: String,
    pub amount: f64,
    pub diff: f64,
    pub match_type: String,
    pub confidence: f64,
}

#[derive(Debug, Serialize, Clone)]
pub struct InvoiceStats {
    pub month: String,
    pub count: i64,
    pub total_amount: f64,
    pub tax_amount: f64,
}

#[derive(Debug, Serialize, Clone)]
pub struct ARAgingItem {
    pub counterparty: String,
    pub invoice_no: String,
    pub date: String,
    pub amount: f64,
    pub days_outstanding: i64,
    pub aging_bucket: String,
    pub summary: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct ARAgingSummary {
    pub bucket: String,
    pub count: i64,
    pub total_amount: f64,
}

#[derive(Debug, Serialize, Clone)]
pub struct ReconResultData {
    pub matches: Vec<MatchResult>,
    pub summary: ReconSummary,
}

#[derive(Debug, Serialize, Clone)]
pub struct ReconSummary {
    pub total_invoices: i64,
    pub total_bank_txns: i64,
    pub matched_count: i64,
    pub unmatched_invoice_count: i64,
    pub unmatched_bank_count: i64,
    pub match_rate: f64,
    pub total_invoice_amount: f64,
    pub total_matched_amount: f64,
}

// ═══════════════════════════════════════════════════════
//  Database
// ═══════════════════════════════════════════════════════

static DB_INIT: std::sync::OnceLock<Mutex<bool>> = std::sync::OnceLock::new();

fn db_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("invoice_recon.db")
}

fn get_conn() -> Result<rusqlite::Connection, String> {
    let path = db_path();
    let conn = rusqlite::Connection::open(&path).map_err(|e| format!("打开数据库失败: {}", e))?;
    conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")
        .map_err(|e| format!("数据库配置失败: {}", e))?;
    Ok(conn)
}

fn ensure_tables() -> Result<(), String> {
    let conn = get_conn()?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS invoices (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            date TEXT NOT NULL,
            invoice_no TEXT NOT NULL DEFAULT '',
            counterparty TEXT NOT NULL DEFAULT '',
            summary TEXT NOT NULL DEFAULT '',
            amount REAL NOT NULL DEFAULT 0,
            direction TEXT NOT NULL DEFAULT 'in',
            category TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'unpaid',
            matched INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
        );
        CREATE TABLE IF NOT EXISTS bank_transactions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            date TEXT NOT NULL,
            amount REAL NOT NULL DEFAULT 0,
            direction TEXT NOT NULL DEFAULT 'in',
            counterparty TEXT NOT NULL DEFAULT '',
            summary TEXT NOT NULL DEFAULT '',
            matched INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
        );
        CREATE TABLE IF NOT EXISTS match_results (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            invoice_id INTEGER NOT NULL,
            bank_txn_id INTEGER NOT NULL,
            match_type TEXT NOT NULL DEFAULT 'auto',
            confidence REAL NOT NULL DEFAULT 1.0,
            diff REAL NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL DEFAULT (datetime('now','localtime')),
            FOREIGN KEY (invoice_id) REFERENCES invoices(id) ON DELETE CASCADE,
            FOREIGN KEY (bank_txn_id) REFERENCES bank_transactions(id) ON DELETE CASCADE
        );
        CREATE INDEX IF NOT EXISTS idx_invoices_date ON invoices(date);
        CREATE INDEX IF NOT EXISTS idx_invoices_status ON invoices(status);
        CREATE INDEX IF NOT EXISTS idx_invoices_counterparty ON invoices(counterparty);
        CREATE INDEX IF NOT EXISTS idx_bank_txns_date ON bank_transactions(date);
        CREATE INDEX IF NOT EXISTS idx_match_invoice ON match_results(invoice_id);
        CREATE INDEX IF NOT EXISTS idx_match_bank ON match_results(bank_txn_id);",
    )
    .map_err(|e| format!("创建表失败: {}", e))?;
    Ok(())
}

fn init_db_once() {
    DB_INIT.get_or_init(|| Mutex::new(true));
    let _ = ensure_tables();
}

// ═══════════════════════════════════════════════════════
//  CRUD Commands
// ═══════════════════════════════════════════════════════

#[tauri::command]
pub fn init_invoice_db() -> Result<(), String> {
    init_db_once();
    Ok(())
}

#[tauri::command]
pub fn import_invoices(invoices: Vec<Invoice>) -> Result<i64, String> {
    init_db_once();
    let conn = get_conn()?;
    let mut count: i64 = 0;
    let mut stmt = conn
        .prepare(
            "INSERT INTO invoices (date, invoice_no, counterparty, summary, amount, direction, category, status, matched)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )
        .map_err(|e| format!("准备语句失败: {}", e))?;

    for inv in &invoices {
        stmt.execute(rusqlite::params![
            inv.date,
            inv.invoice_no,
            inv.counterparty,
            inv.summary,
            inv.amount,
            inv.direction,
            inv.category,
            inv.status,
            inv.matched,
        ])
        .map_err(|e| format!("插入发票失败: {}", e))?;
        count += 1;
    }
    Ok(count)
}

#[tauri::command]
pub fn import_bank_transactions(txns: Vec<BankTransaction>) -> Result<i64, String> {
    init_db_once();
    let conn = get_conn()?;
    let mut count: i64 = 0;
    let mut stmt = conn
        .prepare(
            "INSERT INTO bank_transactions (date, amount, direction, counterparty, summary, matched)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )
        .map_err(|e| format!("准备语句失败: {}", e))?;

    for txn in &txns {
        stmt.execute(rusqlite::params![
            txn.date,
            txn.amount,
            txn.direction,
            txn.counterparty,
            txn.summary,
            txn.matched,
        ])
        .map_err(|e| format!("插入银行交易失败: {}", e))?;
        count += 1;
    }
    Ok(count)
}

#[tauri::command]
pub fn get_all_invoices(status_filter: String) -> Result<Vec<Invoice>, String> {
    init_db_once();
    let conn = get_conn()?;
    let query = if status_filter.is_empty() || status_filter == "all" {
        "SELECT id, date, invoice_no, counterparty, summary, amount, direction, category, status, matched FROM invoices ORDER BY date DESC".to_string()
    } else {
        format!(
            "SELECT id, date, invoice_no, counterparty, summary, amount, direction, category, status, matched FROM invoices WHERE status = '{}' ORDER BY date DESC",
            status_filter.replace('\'', "")
        )
    };
    let mut stmt = conn.prepare(&query).map_err(|e| format!("查询失败: {}", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(Invoice {
                id: Some(row.get(0)?),
                date: row.get(1)?,
                invoice_no: row.get(2)?,
                counterparty: row.get(3)?,
                summary: row.get(4)?,
                amount: row.get(5)?,
                direction: row.get(6)?,
                category: row.get(7)?,
                status: row.get(8)?,
                matched: row.get::<_, i32>(9)? != 0,
            })
        })
        .map_err(|e| format!("查询失败: {}", e))?;
    let mut invoices = Vec::new();
    for r in rows {
        invoices.push(r.map_err(|e| format!("读取行失败: {}", e))?);
    }
    Ok(invoices)
}

#[tauri::command]
pub fn get_all_bank_transactions() -> Result<Vec<BankTransaction>, String> {
    init_db_once();
    let conn = get_conn()?;
    let mut stmt = conn
        .prepare("SELECT id, date, amount, direction, counterparty, summary, matched FROM bank_transactions ORDER BY date DESC")
        .map_err(|e| format!("查询失败: {}", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(BankTransaction {
                id: Some(row.get(0)?),
                date: row.get(1)?,
                amount: row.get(2)?,
                direction: row.get(3)?,
                counterparty: row.get(4)?,
                summary: row.get(5)?,
                matched: row.get::<_, i32>(6)? != 0,
            })
        })
        .map_err(|e| format!("查询失败: {}", e))?;
    let mut txns = Vec::new();
    for r in rows {
        txns.push(r.map_err(|e| format!("读取行失败: {}", e))?);
    }
    Ok(txns)
}

#[tauri::command]
pub fn clear_all_data() -> Result<(), String> {
    init_db_once();
    let conn = get_conn()?;
    conn.execute_batch(
        "DELETE FROM match_results; DELETE FROM invoices; DELETE FROM bank_transactions;",
    )
    .map_err(|e| format!("清空数据失败: {}", e))?;
    Ok(())
}

#[tauri::command]
pub fn delete_invoice(id: i64) -> Result<(), String> {
    init_db_once();
    let conn = get_conn()?;
    conn.execute("DELETE FROM match_results WHERE invoice_id = ?1", rusqlite::params![id])
        .map_err(|e| format!("删除匹配记录失败: {}", e))?;
    conn.execute("DELETE FROM invoices WHERE id = ?1", rusqlite::params![id])
        .map_err(|e| format!("删除发票失败: {}", e))?;
    Ok(())
}

// ═══════════════════════════════════════════════════════
//  Matching Engine (TypeScript equivalent logic in Rust)
// ═══════════════════════════════════════════════════════

fn cn_tokens(s: &str) -> Vec<String> {
    let chars: Vec<char> = s.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if ('\u{4e00}'..='\u{9fff}').contains(&chars[i]) {
            let start = i;
            while i < chars.len() && ('\u{4e00}'..='\u{9fff}').contains(&chars[i]) {
                i += 1;
            }
            if i - start >= 2 {
                tokens.push(chars[start..i].iter().collect());
            }
        } else {
            i += 1;
        }
    }
    tokens
}

fn days_between(a: &str, b: &str) -> i64 {
    let parse_date = |s: &str| -> Option<chrono::NaiveDate> {
        let s = s.trim();
        if s.len() >= 10 {
            if let Ok(d) = chrono::NaiveDate::parse_from_str(&s[..10], "%Y-%m-%d") {
                return Some(d);
            }
        }
        let parts: Vec<&str> = s.split(&['-', '/', '.', '年', '月', '日'][..]).collect();
        if parts.len() >= 3 {
            let y: i32 = parts[0].trim().parse().ok()?;
            let m: u32 = parts[1].trim().parse().ok()?;
            let d: u32 = parts[2].trim().split_whitespace().next()?.parse().ok()?;
            chrono::NaiveDate::from_ymd_opt(y, m, d)
        } else {
            None
        }
    };
    match (parse_date(a), parse_date(b)) {
        (Some(da), Some(db)) => {
            let dur = da.signed_duration_since(db);
            dur.num_days().abs()
        }
        _ => 999,
    }
}

#[tauri::command]
pub fn run_invoice_recon() -> Result<ReconResultData, String> {
    init_db_once();
    let conn = get_conn()?;

    // Load all data
    let mut inv_stmt = conn
        .prepare("SELECT id, date, invoice_no, counterparty, summary, amount, direction FROM invoices WHERE matched = 0")
        .map_err(|e| format!("查询发票失败: {}", e))?;
    let invoices: Vec<(i64, String, String, String, String, f64, String)> = inv_stmt
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
            ))
        })
        .map_err(|e| format!("读取发票失败: {}", e))?
        .filter_map(|r| r.ok())
        .collect();

    let mut txn_stmt = conn
        .prepare("SELECT id, date, amount, direction, counterparty, summary FROM bank_transactions WHERE matched = 0")
        .map_err(|e| format!("查询银行交易失败: {}", e))?;
    let bank_txns: Vec<(i64, String, f64, String, String, String)> = txn_stmt
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })
        .map_err(|e| format!("读取银行交易失败: {}", e))?
        .filter_map(|r| r.ok())
        .collect();

    let mut matched_results: Vec<MatchResult> = Vec::new();
    let mut used_invoices = std::collections::HashSet::new();
    let mut used_bank = std::collections::HashSet::new();

    // R1: Exact match — same direction, same amount (tolerance 0.01), date within 3 days
    for (inv_id, inv_date, inv_no, inv_cp, inv_sum, inv_amt, inv_dir) in &invoices {
        if used_invoices.contains(inv_id) { continue; }
        for (bk_id, bk_date, bk_amt, bk_dir, bk_cp, bk_sum) in &bank_txns {
            if used_bank.contains(bk_id) { continue; }
            if inv_dir != bk_dir { continue; }
            if (inv_amt - bk_amt).abs() > 0.01 { continue; }
            if days_between(inv_date, bk_date) > 3 { continue; }

            // Token overlap check
            let inv_tokens = cn_tokens(inv_sum);
            let bk_text = format!("{} {}", bk_cp, bk_sum);
            let bk_tokens = cn_tokens(&bk_text);
            if !inv_tokens.is_empty() && !bk_tokens.is_empty() {
                let hits = inv_tokens.iter().filter(|t| bk_tokens.contains(t)).count();
                let ratio = hits as f64 / inv_tokens.len() as f64;
                if ratio < 0.25 {
                    continue;
                }
            }

            matched_results.push(MatchResult {
                invoice_id: *inv_id,
                bank_txn_id: *bk_id,
                invoice_date: inv_date.clone(),
                bank_date: bk_date.clone(),
                invoice_no: inv_no.clone(),
                invoice_summary: inv_sum.clone(),
                bank_summary: bk_sum.clone(),
                counterparty: bk_cp.clone(),
                amount: *inv_amt,
                diff: (inv_amt - bk_amt).abs(),
                match_type: "精确匹配".into(),
                confidence: 1.0,
            });
            used_invoices.insert(*inv_id);
            used_bank.insert(*bk_id);
            break;
        }
    }

    // R2: Tolerance match — same direction, amount within 0.5, date within 7 days
    for (inv_id, inv_date, inv_no, inv_cp, inv_sum, inv_amt, inv_dir) in &invoices {
        if used_invoices.contains(inv_id) { continue; }
        let mut best: Option<(i64, f64, String, String, String, String, f64)> = None;
        for (bk_id, bk_date, bk_amt, bk_dir, bk_cp, bk_sum) in &bank_txns {
            if used_bank.contains(bk_id) { continue; }
            if inv_dir != bk_dir { continue; }
            if (inv_amt - bk_amt).abs() > 0.5 { continue; }
            if days_between(inv_date, bk_date) > 7 { continue; }

            let inv_tokens = cn_tokens(inv_sum);
            let bk_text = format!("{} {}", bk_cp, bk_sum);
            let bk_tokens = cn_tokens(&bk_text);
            let sim = if inv_tokens.is_empty() || bk_tokens.is_empty() {
                0.5
            } else {
                let hits = inv_tokens.iter().filter(|t| bk_tokens.contains(t)).count();
                hits as f64 / inv_tokens.len().max(bk_tokens.len()) as f64
            };
            if sim >= 0.15 && (best.is_none() || sim > best.as_ref().unwrap().6) {
                best = Some((*bk_id, *bk_amt, bk_date.clone(), bk_dir.clone(), bk_cp.clone(), bk_sum.clone(), sim));
            }
        }
        if let Some((bk_id, bk_amt, bk_date, _bk_dir, bk_cp, bk_sum, _sim)) = best {
            matched_results.push(MatchResult {
                invoice_id: *inv_id,
                bank_txn_id: bk_id,
                invoice_date: inv_date.clone(),
                bank_date: bk_date,
                invoice_no: inv_no.clone(),
                invoice_summary: inv_sum.clone(),
                bank_summary: bk_sum,
                counterparty: bk_cp,
                amount: *inv_amt,
                diff: (inv_amt - bk_amt).abs(),
                match_type: "容差匹配".into(),
                confidence: 0.85,
            });
            used_invoices.insert(*inv_id);
            used_bank.insert(bk_id);
        }
    }

    // R3: Cross-period — same direction, amount within 2.0, date within 30 days
    for (inv_id, inv_date, inv_no, inv_cp, inv_sum, inv_amt, inv_dir) in &invoices {
        if used_invoices.contains(inv_id) { continue; }
        for (bk_id, bk_date, bk_amt, bk_dir, bk_cp, bk_sum) in &bank_txns {
            if used_bank.contains(bk_id) { continue; }
            if inv_dir != bk_dir { continue; }
            if (inv_amt - bk_amt).abs() > 2.0 { continue; }
            if days_between(inv_date, bk_date) > 30 { continue; }

            matched_results.push(MatchResult {
                invoice_id: *inv_id,
                bank_txn_id: *bk_id,
                invoice_date: inv_date.clone(),
                bank_date: bk_date.clone(),
                invoice_no: inv_no.clone(),
                invoice_summary: inv_sum.clone(),
                bank_summary: bk_sum.clone(),
                counterparty: bk_cp.clone(),
                amount: *inv_amt,
                diff: (inv_amt - bk_amt).abs(),
                match_type: "跨期匹配".into(),
                confidence: 0.65,
            });
            used_invoices.insert(*inv_id);
            used_bank.insert(*bk_id);
            break;
        }
    }

    // R5: Unique amount auto-match — same direction, unique amount on both sides
    let mut amt_inv_map: std::collections::HashMap<i64, Vec<i64>> = std::collections::HashMap::new();
    let mut amt_bank_map: std::collections::HashMap<i64, Vec<i64>> = std::collections::HashMap::new();
    for (inv_id, _, _, _, _, inv_amt, _inv_dir) in &invoices {
        if used_invoices.contains(inv_id) { continue; }
        let key = (inv_amt * 100.0).round() as i64;
        amt_inv_map.entry(key).or_default().push(*inv_id);
    }
    for (bk_id, _, bk_amt, bk_dir, _, _) in &bank_txns {
        if used_bank.contains(bk_id) { continue; }
        let key = (bk_amt * 100.0).round() as i64;
        amt_bank_map.entry(key).or_default().push(*bk_id);
    }

    for (amt_k, inv_ids) in &amt_inv_map {
        if inv_ids.len() != 1 { continue; }
        if let Some(bk_ids) = amt_bank_map.get(amt_k) {
            if bk_ids.len() != 1 { continue; }
            let inv_id = inv_ids[0];
            let bk_id = bk_ids[0];
            let inv = invoices.iter().find(|(id, _, _, _, _, _, _)| *id == inv_id).unwrap();
            let bk = bank_txns.iter().find(|(id, _, _, _, _, _)| *id == bk_id).unwrap();
            if inv.6 != bk.3 { continue; } // direction must match

            matched_results.push(MatchResult {
                invoice_id: inv_id,
                bank_txn_id: bk_id,
                invoice_date: inv.1.clone(),
                bank_date: bk.1.clone(),
                invoice_no: inv.2.clone(),
                invoice_summary: inv.4.clone(),
                bank_summary: bk.5.clone(),
                counterparty: bk.4.clone(),
                amount: inv.5,
                diff: (inv.5 - bk.2).abs(),
                match_type: "唯一金额匹配".into(),
                confidence: 0.80,
            });
            used_invoices.insert(inv_id);
            used_bank.insert(bk_id);
        }
    }

    // Save match results and update matched flags
    let mut ins_stmt = conn
        .prepare("INSERT INTO match_results (invoice_id, bank_txn_id, match_type, confidence, diff) VALUES (?1, ?2, ?3, ?4, ?5)")
        .map_err(|e| format!("准备插入匹配结果失败: {}", e))?;
    for mr in &matched_results {
        ins_stmt
            .execute(rusqlite::params![mr.invoice_id, mr.bank_txn_id, mr.match_type, mr.confidence, mr.diff])
            .map_err(|e| format!("保存匹配结果失败: {}", e))?;
    }
    // Update matched flags
    for inv_id in &used_invoices {
        conn.execute("UPDATE invoices SET matched = 1, status = 'paid' WHERE id = ?1", rusqlite::params![inv_id])
            .ok();
    }
    for bk_id in &used_bank {
        conn.execute("UPDATE bank_transactions SET matched = 1 WHERE id = ?1", rusqlite::params![bk_id])
            .ok();
    }

    let total_invoices = invoices.len() as i64;
    let total_bank_txns = bank_txns.len() as i64;
    let matched_count = matched_results.len() as i64;
    let total_invoice_amount: f64 = invoices.iter().map(|(_, _, _, _, _, amt, _)| amt).sum();
    let total_matched_amount: f64 = matched_results.iter().map(|m| m.amount).sum();
    let total = total_invoices + total_bank_txns;
    let match_rate = if total > 0 { (matched_count as f64 * 2.0 / total as f64 * 1000.0).round() / 10.0 } else { 0.0 };

    let summary = ReconSummary {
        total_invoices,
        total_bank_txns,
        matched_count,
        unmatched_invoice_count: total_invoices - used_invoices.len() as i64,
        unmatched_bank_count: total_bank_txns - used_bank.len() as i64,
        match_rate,
        total_invoice_amount,
        total_matched_amount,
    };

    Ok(ReconResultData { matches: matched_results, summary })
}

#[tauri::command]
pub fn get_match_results() -> Result<Vec<MatchResult>, String> {
    init_db_once();
    let conn = get_conn()?;
    let mut stmt = conn
        .prepare(
            "SELECT mr.invoice_id, mr.bank_txn_id, i.date, b.date, i.invoice_no, i.summary, b.summary, b.counterparty, i.amount, mr.diff, mr.match_type, mr.confidence
             FROM match_results mr
             JOIN invoices i ON i.id = mr.invoice_id
             JOIN bank_transactions b ON b.id = mr.bank_txn_id
             ORDER BY i.date DESC",
        )
        .map_err(|e| format!("查询匹配结果失败: {}", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(MatchResult {
                invoice_id: row.get(0)?,
                bank_txn_id: row.get(1)?,
                invoice_date: row.get(2)?,
                bank_date: row.get(3)?,
                invoice_no: row.get(4)?,
                invoice_summary: row.get(5)?,
                bank_summary: row.get(6)?,
                counterparty: row.get(7)?,
                amount: row.get(8)?,
                diff: row.get(9)?,
                match_type: row.get(10)?,
                confidence: row.get(11)?,
            })
        })
        .map_err(|e| format!("读取匹配结果失败: {}", e))?;
    let mut results = Vec::new();
    for r in rows {
        results.push(r.map_err(|e| format!("读取行失败: {}", e))?);
    }
    Ok(results)
}

// ═══════════════════════════════════════════════════════
//  Statistics
// ═══════════════════════════════════════════════════════

#[tauri::command]
pub fn get_invoice_stats() -> Result<Vec<InvoiceStats>, String> {
    init_db_once();
    let conn = get_conn()?;
    let mut stmt = conn
        .prepare(
            "SELECT substr(date, 1, 7) as month, COUNT(*) as cnt, SUM(amount) as total_amt, 0 as tax
             FROM invoices
             GROUP BY month ORDER BY month DESC",
        )
        .map_err(|e| format!("查询发票统计失败: {}", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(InvoiceStats {
                month: row.get(0)?,
                count: row.get(1)?,
                total_amount: row.get(2)?,
                tax_amount: row.get(3)?,
            })
        })
        .map_err(|e| format!("读取发票统计失败: {}", e))?;
    let mut stats = Vec::new();
    for r in rows {
        stats.push(r.map_err(|e| format!("读取行失败: {}", e))?);
    }
    Ok(stats)
}

#[tauri::command]
pub fn get_ar_aging(today_override: Option<String>) -> Result<(Vec<ARAgingItem>, Vec<ARAgingSummary>), String> {
    init_db_once();
    let today_str = today_override.unwrap_or_else(|| chrono::Local::now().format("%Y-%m-%d").to_string());
    let today = chrono::NaiveDate::parse_from_str(&today_str, "%Y-%m-%d")
        .unwrap_or_else(|_| chrono::Local::now().date_naive());

    let conn = get_conn()?;
    let mut stmt = conn
        .prepare(
            "SELECT id, date, invoice_no, counterparty, summary, amount
             FROM invoices WHERE matched = 0 AND status = 'unpaid'
             ORDER BY date ASC",
        )
        .map_err(|e| format!("查询应收款失败: {}", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, f64>(5)?,
            ))
        })
        .map_err(|e| format!("读取应收款失败: {}", e))?;

    let mut items = Vec::new();
    for r in rows {
        let (_id, date_str, inv_no, cp, summary, amount) = r.map_err(|e| format!("{}", e))?;
        let inv_date = chrono::NaiveDate::parse_from_str(&date_str, "%Y-%m-%d")
            .unwrap_or(today);
        let days_outstanding = today.signed_duration_since(inv_date).num_days();
        let bucket = if days_outstanding <= 30 {
            "0-30天"
        } else if days_outstanding <= 60 {
            "31-60天"
        } else if days_outstanding <= 90 {
            "61-90天"
        } else {
            "90天以上"
        };
        items.push(ARAgingItem {
            counterparty: cp,
            invoice_no: inv_no,
            date: date_str,
            amount,
            days_outstanding,
            aging_bucket: bucket.to_string(),
            summary,
        });
    }

    // Summary by bucket
    let mut bucket_map: std::collections::HashMap<String, (i64, f64)> = std::collections::HashMap::new();
    for item in &items {
        let entry = bucket_map.entry(item.aging_bucket.clone()).or_insert((0, 0.0));
        entry.0 += 1;
        entry.1 += item.amount;
    }
    let bucket_order = ["0-30天", "31-60天", "61-90天", "90天以上"];
    let summary = bucket_order
        .iter()
        .filter_map(|b| {
            bucket_map.get(*b).map(|(count, amt)| ARAgingSummary {
                bucket: b.to_string(),
                count: *count,
                total_amount: *amt,
            })
        })
        .collect();

    Ok((items, summary))
}

#[tauri::command]
pub fn get_invoice_stats_by_counterparty() -> Result<Vec<serde_json::Value>, String> {
    init_db_once();
    let conn = get_conn()?;
    let mut stmt = conn
        .prepare(
            "SELECT counterparty, COUNT(*) as cnt, SUM(amount) as total,
                    SUM(CASE WHEN matched = 1 THEN amount ELSE 0 END) as paid,
                    SUM(CASE WHEN matched = 0 THEN amount ELSE 0 END) as unpaid
             FROM invoices GROUP BY counterparty ORDER BY total DESC",
        )
        .map_err(|e| format!("查询客户统计失败: {}", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(serde_json::json!({
                "counterparty": row.get::<_, String>(0)?,
                "count": row.get::<_, i64>(1)?,
                "total": row.get::<_, f64>(2)?,
                "paid": row.get::<_, f64>(3)?,
                "unpaid": row.get::<_, f64>(4)?
            }))
        })
        .map_err(|e| format!("读取客户统计失败: {}", e))?;
    let mut stats = Vec::new();
    for r in rows {
        stats.push(r.map_err(|e| format!("读取行失败: {}", e))?);
    }
    Ok(stats)
}

#[tauri::command]
pub fn get_recon_summary() -> Result<ReconSummary, String> {
    init_db_once();
    let conn = get_conn()?;
    let total_invoices: i64 = conn
        .query_row("SELECT COUNT(*) FROM invoices", [], |row| row.get(0))
        .unwrap_or(0);
    let total_bank_txns: i64 = conn
        .query_row("SELECT COUNT(*) FROM bank_transactions", [], |row| row.get(0))
        .unwrap_or(0);
    let matched_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM match_results", [], |row| row.get(0))
        .unwrap_or(0);
    let total_invoice_amount: f64 = conn
        .query_row("SELECT COALESCE(SUM(amount), 0) FROM invoices", [], |row| {
            row.get(0)
        })
        .unwrap_or(0.0);
    let total_matched_amount: f64 = conn
        .query_row(
            "SELECT COALESCE(SUM(i.amount), 0) FROM match_results mr JOIN invoices i ON i.id = mr.invoice_id",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0.0);
    let unmatched_inv: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM invoices WHERE matched = 0",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let unmatched_bank: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM bank_transactions WHERE matched = 0",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let total = total_invoices + total_bank_txns;
    let match_rate = if total > 0 {
        (matched_count as f64 * 2.0 / total as f64 * 1000.0).round() / 10.0
    } else {
        0.0
    };

    Ok(ReconSummary {
        total_invoices,
        total_bank_txns,
        matched_count,
        unmatched_invoice_count: unmatched_inv,
        unmatched_bank_count: unmatched_bank,
        match_rate,
        total_invoice_amount,
        total_matched_amount,
    })
}

// ═══════════════════════════════════════════════════════
//  File Parsers — 银行:灵犀对账引擎 / 发票:电子税务局格式
// ═══════════════════════════════════════════════════════

use calamine::{open_workbook_auto, Reader};

// ─── CSV/Excel 文件加载 ─────────────────────────────────

fn load_rows(fp: &str) -> Result<Vec<Vec<String>>, String> {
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

/// 加载指定名称的工作表（用于多Sheet Excel）
fn load_sheet_by_name(fp: &str, sheet_name: &str) -> Result<Vec<Vec<String>>, String> {
    let path = std::path::Path::new(fp);
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    if ext == "csv" || ext == "txt" || ext == "tsv" { return load_rows(fp); }
    match open_workbook_auto(fp) {
        Ok(mut wb) => {
            let names = wb.sheet_names().to_vec();
            // 优先精确匹配，其次包含匹配
            let target = names.iter().find(|n| *n == sheet_name)
                .or_else(|| names.iter().find(|n| n.contains(sheet_name)))
                .or_else(|| names.first());
            match target {
                Some(name) => match wb.worksheet_range(name) {
                    Ok(r) => {
                        let rows: Vec<Vec<String>> = r.rows().take(100_000).map(|r| r.iter().map(|c| c.to_string().trim().to_string()).collect()).collect();
                        Ok(rows)
                    }
                    Err(_) => Err(format!("读取工作表[{}]失败", name)),
                },
                None => Err("工作簿无可用工作表".into()),
            }
        }
        Err(e) => Err(format!("文件无法打开: {}", e)),
    }
}

fn load_text(fp: &str) -> Result<Vec<Vec<String>>, String> {
    let bytes = std::fs::read(fp).map_err(|e| format!("读文件失败:{}", e))?;
    let text = decode_to_string(&bytes);
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
    let delim = if text.chars().filter(|&c| c == '\t').count() > text.lines().count() { b'\t' } else { b',' };
    let mut rdr = csv::ReaderBuilder::new().has_headers(false).flexible(true).delimiter(delim).from_reader(text.as_bytes());
    let mut rows = Vec::new();
    for rec in rdr.records() {
        let row: Vec<String> = rec.map_err(|e| format!("CSV解析失败:{}", e))?.iter().map(|s| s.trim().to_string()).collect();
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

fn find_col(header: &[String], candidates: &[&str]) -> Option<usize> {
    candidates.iter().find_map(|c| header.iter().position(|h| h.contains(c)))
}

fn clean_amount(s: &str) -> Option<f64> {
    let s = s.trim().replace(',', "").replace('"', "").replace('¥', "").replace('$', "").replace('￥', "").replace(' ', "");
    if s.is_empty() || s == "-" || s == "—" { return None; }
    s.parse::<f64>().ok()
}

fn clean_date(s: &str) -> String {
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() == 8 { return format!("{}-{}-{}", &digits[..4], &digits[4..6], &digits[6..8]); }
    let parts: Vec<&str> = s.split(&['-', '/', '.', '年', '月', '日'][..]).collect();
    if parts.len() >= 3 {
        if let (Ok(y), Ok(m), Ok(d)) = (parts[0].trim().parse::<i32>(), parts[1].trim().parse::<u32>(), parts[2].split_whitespace().next().unwrap_or("1").trim().parse::<u32>()) {
            if y >= 2000 && m <= 12 && d <= 31 { return format!("{}-{:02}-{:02}", y, m, d); }
        }
    }
    s.trim().to_string()
}

// ═══════════════════════════════════════════════════════
//  发票解析 — 电子税务局 全量发票查询 导出格式
//  支持: Sheet1"发票基础信息" / Sheet2"货物清单" / Sheet3"信息汇总表"
//  也兼容: 税控盘导出发票明细、通用CSV发票格式、ERP借方/贷方格式
// ═══════════════════════════════════════════════════════

#[tauri::command]
pub fn parse_invoice_file(fp: String) -> Result<Vec<Invoice>, String> {
    // 尝试多个Sheet名称，优先匹配电子税务局标准格式
    let sheet_names = ["发票基础信息", "开具发票", "销项发票", "发票明细", "Sheet1"];
    let mut rows = None;
    let mut used_sheet = "";
    for name in &sheet_names {
        if let Ok(r) = load_sheet_by_name(&fp, name) {
            if r.len() > 1 {
                let header_line = r[0].join(" ");
                // 检查是否包含发票关键字段
                let kw_hits = ["发票号码","数电票号码","开票日期","购方名称","金额","价税合计"]
                    .iter().filter(|k| header_line.contains(*k)).count();
                if kw_hits >= 2 {
                    rows = Some(r);
                    used_sheet = name;
                    break;
                }
            }
        }
    }
    // Fallback: 加载第一个Sheet
    if rows.is_none() {
        rows = Some(load_rows(&fp).map_err(|e| format!("文件加载失败: {}", e))?);
        used_sheet = "Sheet1";
    }
    let rows = rows.unwrap();
    if rows.len() < 2 { return Err("文件为空或只有表头".into()); }

    let hdr = &rows[0];

    // ── 电子税务局格式列检测 ──
    // 发票号码列
    let no_col = find_col(hdr, &["数电票号码","发票号码","发票号","发票代码","发票编号","凭证号"]);
    // 购方名称列
    let cp_col = find_col(hdr, &["购方名称","购买方名称","客户名称","对方单位","客户","纳税人名称"]);
    // 销方名称（如果购方为空，用销方作为counterparty）
    let seller_col = find_col(hdr, &["销方名称","销售方名称","开票方名称"]);
    // 开票日期列
    let date_col = find_col(hdr, &["开票日期","发票日期","日期","开具日期"]);
    // 金额列（不含税）
    let amt_col = find_col(hdr, &["金额"]);
    // 税额列
    let tax_col = find_col(hdr, &["税额"]);
    // 价税合计列
    let total_col = find_col(hdr, &["价税合计","总金额","发票金额","含税金额"]);
    // 发票状态
    let status_col = find_col(hdr, &["发票状态","状态"]);
    // 备注
    let remark_col = find_col(hdr, &["备注","摘要","货物或应税劳务名称","品名"]);

    // ── 兼容ERP格式（借方/贷方分列） ──
    let debit_col = find_col(hdr, &["借方金额","借方发生额","本期发生额借方","发生额借方","借方"]);
    let credit_col = find_col(hdr, &["贷方金额","贷方发生额","本期发生额贷方","发生额贷方","贷方"]);
    // ERP月/日分列
    let month_col = find_col(hdr, &["月"]);
    let day_col = find_col(hdr, &["日"]);

    let is_erp = debit_col.is_some() || credit_col.is_some();

    // Try to determine the year
    let current_year = chrono::Local::now().format("%Y").to_string().parse::<i32>().unwrap_or(2026);

    // Determine the effective counterparty column
    let effective_cp_col = cp_col.or(seller_col);

    if !is_erp && amt_col.is_none() && total_col.is_none() {
        return Err(format!(
            "未识别到金额列。\n工作表: {}\n检测到的表头: {}\n\n支持的格式:\n· 电子税务局全量发票查询导出\n· 税控盘发票明细导出\n· 通用CSV(日期/发票号/对方/金额)\n· ERP明细账(借方/贷方)",
            used_sheet,
            hdr.iter().take(12).map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
        ));
    }

    let all_cols = [no_col, effective_cp_col, seller_col, date_col, amt_col, tax_col, total_col,
                    status_col, remark_col, debit_col, credit_col, month_col, day_col];
    let max_col = all_cols.iter().filter_map(|&c| c).max().unwrap_or(0);

    let mut invoices = Vec::new();
    for row in rows.iter().skip(1) {
        if row.iter().all(|c| c.trim().is_empty()) { continue; }
        if row.len() <= max_col { continue; }

        let get = |c: Option<usize>| -> String {
            c.and_then(|i| row.get(i)).map(|s| s.trim().to_string()).unwrap_or_default()
        };

        // ── Date ──
        let date = if date_col.is_some() {
            clean_date(&get(date_col))
        } else if let (Some(mc), Some(dc)) = (month_col, day_col) {
            let m: u32 = get(Some(mc)).split('.').next().unwrap_or("0").parse().unwrap_or(0);
            let d: u32 = get(Some(dc)).split('.').next().unwrap_or("0").parse().unwrap_or(0);
            if m >= 1 && m <= 12 && d >= 1 && d <= 31 {
                format!("{}-{:02}-{:02}", current_year, m, d)
            } else { String::new() }
        } else { String::new() };

        if date.is_empty() || !date.starts_with(|c: char| c.is_ascii_digit()) { continue; }

        // ── Amount + Direction ──
        let (amount, direction) = if is_erp {
            let d = clean_amount(&get(debit_col)).unwrap_or(0.0);
            let c = clean_amount(&get(credit_col)).unwrap_or(0.0);
            if d > 0.001 { (d, "in".to_string()) }
            else if c > 0.001 { (c, "out".to_string()) }
            else { continue; }
        } else {
            // 优先使用价税合计，其次金额
            let amt = clean_amount(&get(total_col))
                .or_else(|| clean_amount(&get(amt_col)))
                .unwrap_or(0.0);
            if amt < 0.001 { continue; }
            // 检查发票状态排除红冲/作废
            let st = get(status_col);
            let is_out = st.contains("红冲") || st.contains("作废") || st.contains("负数");
            (amt, if is_out { "out".to_string() } else { "in".to_string() })
        };

        // ── Invoice No ──
        let invoice_no = get(no_col);

        // ── Counterparty ──
        let counterparty = get(effective_cp_col);

        // ── Summary (备注 或 货物名称) ──
        let summary = get(remark_col);

        // ── Status ──
        let st = get(status_col);
        let status = if st.contains("作废") || st.contains("红冲") { "cancelled" } else { "unpaid" };

        invoices.push(Invoice {
            id: None,
            date,
            invoice_no,
            counterparty,
            summary,
            amount,
            direction,
            category: String::new(),
            status: status.to_string(),
            matched: false,
        });
    }

    if invoices.is_empty() {
        return Err(format!(
            "未解析到有效数据行。\n工作表: {}\n表头: {}\n\n请确认文件为电子税务局【全量发票查询】→【导出】的Excel文件",
            used_sheet,
            hdr.iter().take(12).map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
        ));
    }
    Ok(invoices)
}

// ═══════════════════════════════════════════════════════
//  银行流水解析 — 直接调用灵犀对账成熟引擎
// ═══════════════════════════════════════════════════════

#[tauri::command]
pub fn parse_bank_file(fp: String) -> Result<Vec<BankTransaction>, String> {
    let recs = crate::reconciliation::parse_bank_statement(&fp)
        .map_err(|e| format!("银行流水解析失败: {}", e))?;
    Ok(recs
        .into_iter()
        .map(|r| BankTransaction {
            id: None,
            date: r.date,
            amount: r.amount,
            direction: r.direction,
            counterparty: r.counterparty,
            summary: r.summary,
            matched: false,
        })
        .collect())
}

// ═══════════════════════════════════════════════════════
//  Tests
// ═══════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_full_flow() {
        let _ = ensure_tables();
        let _ = clear_all_data(); // Ensure clean state

        // Import test invoices
        let invoices = vec![
            Invoice { id: None, date: "2026-05-01".into(), invoice_no: "FP001".into(), counterparty: "南京大学".into(), summary: "蔬菜采购".into(), amount: 15000.0, direction: "in".into(), category: "".into(), status: "unpaid".into(), matched: false },
            Invoice { id: None, date: "2026-05-03".into(), invoice_no: "FP002".into(), counterparty: "苏州大学".into(), summary: "冻品采购".into(), amount: 28000.0, direction: "in".into(), category: "".into(), status: "unpaid".into(), matched: false },
            Invoice { id: None, date: "2026-05-05".into(), invoice_no: "FP003".into(), counterparty: "扬大".into(), summary: "粮油采购".into(), amount: 12000.0, direction: "in".into(), category: "".into(), status: "unpaid".into(), matched: false },
        ];
        let count = import_invoices(invoices).unwrap();
        assert_eq!(count, 3);

        // Import test bank transactions
        let txns = vec![
            BankTransaction { id: None, date: "2026-05-02".into(), amount: 15000.0, direction: "in".into(), counterparty: "南京大学".into(), summary: "蔬菜款".into(), matched: false },
            BankTransaction { id: None, date: "2026-05-04".into(), amount: 28000.0, direction: "in".into(), counterparty: "苏州大学".into(), summary: "冻品货款".into(), matched: false },
            BankTransaction { id: None, date: "2026-05-10".into(), amount: 35000.0, direction: "in".into(), counterparty: "镇江公司".into(), summary: "预付款".into(), matched: false },
        ];
        let count = import_bank_transactions(txns).unwrap();
        assert_eq!(count, 3);

        // Run reconciliation
        let result = run_invoice_recon().unwrap();
        assert!(result.summary.matched_count >= 2);
        // FP001 should match 南京大学 15000
        // FP002 should match 苏州大学 28000
        // FP003 (扬大 12000) has no match
        // Bank 镇江公司 35000 has no match

        // Verify invoices
        let all_inv = get_all_invoices("all".into()).unwrap();
        let paid: Vec<_> = all_inv.iter().filter(|i| i.matched).collect();
        let unpaid: Vec<_> = all_inv.iter().filter(|i| !i.matched).collect();
        assert!(paid.len() >= 2, "Expected >=2 paid, got {}", paid.len());
        assert_eq!(unpaid.len(), 1); // FP003 unmatched

        // Verify match results
        let matches = get_match_results().unwrap();
        assert!(matches.len() >= 2);

        // Verify AR aging
        let (ar_items, _ar_summary) = get_ar_aging(Some("2026-05-26".into())).unwrap();
        assert_eq!(ar_items.len(), 1); // Only FP003 is unpaid
        assert_eq!(ar_items[0].invoice_no, "FP003");
        assert_eq!(ar_items[0].aging_bucket, "0-30天");

        // Verify stats
        let stats = get_invoice_stats().unwrap();
        assert_eq!(stats.len(), 1); // All in 2026-05
        assert_eq!(stats[0].month, "2026-05");
        assert_eq!(stats[0].count, 3);

        let cp_stats = get_invoice_stats_by_counterparty().unwrap();
        assert_eq!(cp_stats.len(), 3);

        // Clean up
        clear_all_data().unwrap();
    }

    #[test]
    fn test_cn_tokens() {
        let tokens = cn_tokens("支付原材料采购货款");
        assert!(tokens.contains(&"原材料采购".to_string()) || tokens.contains(&"支付原材料采购货款".to_string()));
    }

    #[test]
    fn test_days_between() {
        assert_eq!(days_between("2026-05-01", "2026-05-03"), 2);
        assert_eq!(days_between("2026-05-01", "2026-05-01"), 0);
        assert!(days_between("2026-05-01", "2026-06-01") > 30);
    }

    #[test]
    fn test_recon_unique_amount() {
        let _ = ensure_tables();
        clear_all_data().unwrap();

        let invoices = vec![
            Invoice { id: None, date: "2026-05-10".into(), invoice_no: "UQ001".into(), counterparty: "测试公司A".into(), summary: "唯一金额测试".into(), amount: 9999.99, direction: "in".into(), category: "".into(), status: "unpaid".into(), matched: false },
        ];
        import_invoices(invoices).unwrap();

        let txns = vec![
            BankTransaction { id: None, date: "2026-05-12".into(), amount: 9999.99, direction: "in".into(), counterparty: "测试公司A".into(), summary: "唯一金额银行".into(), matched: false },
        ];
        import_bank_transactions(txns).unwrap();

        let result = run_invoice_recon().unwrap();
        assert_eq!(result.summary.matched_count, 1);
        assert_eq!(result.summary.unmatched_invoice_count, 0);

        clear_all_data().unwrap();
    }

    #[test]
    fn test_parse_invoice_csv() {
        // Write test CSV to temp file
        let dir = std::env::temp_dir();
        let fp = dir.join("test_inv_parse.csv");
        let csv_content = "日期,发票号,对方单位,摘要,金额\n2026-05-01,FP001,南京大学,蔬菜采购,15000\n2026-05-03,FP002,苏州大学,冻品采购,28000\n";
        std::fs::write(&fp, csv_content).unwrap();

        let invoices = parse_invoice_file(fp.to_str().unwrap().to_string()).unwrap();
        assert_eq!(invoices.len(), 2);
        assert_eq!(invoices[0].invoice_no, "FP001");
        assert_eq!(invoices[0].amount, 15000.0);
        assert_eq!(invoices[1].counterparty, "苏州大学");
        let _ = std::fs::remove_file(&fp);
    }

    #[test]
    fn test_parse_bank_csv() {
        let dir = std::env::temp_dir();
        let fp = dir.join("test_bank_parse.csv");
        let csv_content = "交易日期,交易金额,付款人名称,附言\n2026-05-02,15000,南京大学,蔬菜款\n2026-05-04,-5000,某公司,退款\n";
        std::fs::write(&fp, csv_content).unwrap();

        let txns = parse_bank_file(fp.to_str().unwrap().to_string()).unwrap();
        assert_eq!(txns.len(), 2);
        assert_eq!(txns[0].amount, 15000.0);
        assert_eq!(txns[0].direction, "in");
        assert_eq!(txns[1].direction, "out"); // negative amount → out
        let _ = std::fs::remove_file(&fp);
    }

    #[test]
    fn test_parse_invoice_erp_format() {
        let dir = std::env::temp_dir();
        let fp = dir.join("test_erp_inv.csv");
        let csv_content = "月,日,凭证号,摘要,本期发生额借方,本期发生额贷方\n5,1,记-0001,原材料采购,15000,\n5,3,记-0002,退款给客户,,8000\n";
        std::fs::write(&fp, csv_content).unwrap();

        let invoices = parse_invoice_file(fp.to_str().unwrap().to_string()).unwrap();
        assert_eq!(invoices.len(), 2);
        assert_eq!(invoices[0].amount, 15000.0);
        assert_eq!(invoices[0].direction, "in");
        assert_eq!(invoices[1].amount, 8000.0);
        assert_eq!(invoices[1].direction, "out");
        let _ = std::fs::remove_file(&fp);
    }
}
