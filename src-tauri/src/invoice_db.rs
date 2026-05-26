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
pub fn run_invoice_recon() -> Result<(Vec<MatchResult>, ReconSummary), String> {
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
                if hits as f64 / inv_tokens.len() as f64 < 0.25 {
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
    for (inv_id, _, _, _, _, inv_amt, inv_dir) in &invoices {
        if used_invoices.contains(inv_id) { continue; }
        let key = (inv_amt * 100.0).round() as i64;
        let dir_key = format!("{}_{}", inv_dir, key);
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

    Ok((matched_results, summary))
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
        let (id, date_str, inv_no, cp, summary, amount) = r.map_err(|e| format!("{}", e))?;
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
//  Parse Excel/CSV (thin wrapper around reconciliation.rs)
// ═══════════════════════════════════════════════════════

#[tauri::command]
pub fn parse_invoice_file(fp: String) -> Result<Vec<Invoice>, String> {
    // Reuse existing reconciliation.rs parser for enterprise data
    let recs = crate::reconciliation::parse_enterprise_raw(&fp)
        .map_err(|e| format!("解析发票文件失败: {}", e))?;
    Ok(recs
        .into_iter()
        .map(|r| Invoice {
            id: None,
            date: r.date,
            invoice_no: r.voucher_no,
            counterparty: r.counterparty,
            summary: r.summary,
            amount: r.amount,
            direction: r.direction,
            category: String::new(),
            status: "unpaid".to_string(),
            matched: false,
        })
        .collect())
}

#[tauri::command]
pub fn parse_bank_file(fp: String) -> Result<Vec<BankTransaction>, String> {
    let recs = crate::reconciliation::parse_bank_statement(&fp)
        .map_err(|e| format!("解析银行流水文件失败: {}", e))?;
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
