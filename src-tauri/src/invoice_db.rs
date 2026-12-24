use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;

// ═══════════════════════════════════════════════════════
//  Types
// ═══════════════════════════════════════════════════════

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Invoice {
    pub id: Option<i64>,
    #[serde(default)]
    pub source_batch: String,
    pub date: String,
    pub invoice_no: String,
    pub counterparty: String,
    pub summary: String,
    #[serde(default)]
    pub project_name: String,
    #[serde(default)]
    pub project_confirmed: bool,
    pub amount: f64,
    pub tax_amount: f64,
    pub paid_amount: f64,
    pub direction: String,
    pub category: String,
    pub status: String,
    pub matched: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct BankTransaction {
    pub id: Option<i64>,
    #[serde(default)]
    pub source_batch: String,
    #[serde(default)]
    pub bank_uid: String,
    #[serde(default)]
    pub transaction_time: String,
    #[serde(default)]
    pub bank_account: String,
    pub date: String,
    pub amount: f64,
    pub direction: String,
    pub counterparty: String,
    pub summary: String,
    pub matched: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Project {
    pub id: Option<i64>,
    pub name: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub accountant: String,
    #[serde(default)]
    pub contact_note: String,
    #[serde(default)]
    pub aliases: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub created_source: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct IncomeAllocationInput {
    pub month: String,
    pub amount: f64,
}

#[derive(Debug, Serialize, Clone)]
pub struct IncomeAllocation {
    pub id: i64,
    pub bank_txn_id: i64,
    pub month: String,
    pub amount: f64,
}

#[derive(Debug, Serialize, Clone)]
pub struct BankImportResult {
    pub run_id: String,
    pub source_batch: String,
    pub total_rows: i64,
    pub new_rows: i64,
    pub duplicate_rows: i64,
    pub conflict_rows: i64,
    pub imported_at: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct ReceiptLedgerItem {
    pub id: i64,
    pub source_batch: String,
    pub bank_uid: String,
    pub date: String,
    pub transaction_time: String,
    pub amount: f64,
    pub counterparty: String,
    pub summary: String,
    pub invoice_matched: bool,
    pub project_id: Option<i64>,
    pub project_name: String,
    pub project_master_status: String,
    pub accountant: String,
    pub contact_note: String,
    pub project_match_source: String,
    pub project_locked: bool,
    pub claim_status: String,
    pub reply_person: String,
    pub reply_at: String,
    pub reply_note: String,
    pub first_import_batch: String,
    pub last_seen_batch: String,
    pub allocations: Vec<IncomeAllocation>,
    pub allocation_total: f64,
    pub allocation_diff: f64,
    pub is_latest_new: bool,
}

#[derive(Debug, Serialize, Clone)]
pub struct ReceiptLedgerSummary {
    pub total_count: i64,
    pub total_amount: f64,
    pub project_matched_count: i64,
    pub project_unmatched_count: i64,
    pub pending_count: i64,
    pub confirmed_count: i64,
}

#[derive(Debug, Serialize, Clone)]
pub struct ReceiptLedgerData {
    pub view_mode: String,
    pub start_date: String,
    pub end_date: String,
    pub latest_run_id: String,
    pub items: Vec<ReceiptLedgerItem>,
    pub summary: ReceiptLedgerSummary,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct MatchResult {
    pub id: i64,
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
    pub manual: bool,
}

// ═══════════════════════════════════════════ Tax Recon Types ═══

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct TaxEntry {
    pub id: Option<i64>,
    #[serde(default)]
    pub source_batch: String,
    pub date: String,
    pub voucher_no: String,
    pub summary: String,
    pub amount: f64,
    pub counterparty: String,
    pub matched: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct TaxMatchResult {
    pub group_id: String,
    pub tax_entry_id: i64,
    pub invoice_id: i64,
    pub tax_date: String,
    pub invoice_date: String,
    pub voucher_no: String,
    pub invoice_no: String,
    pub tax_summary: String,
    pub invoice_summary: String,
    pub counterparty: String,
    pub tax_amount: f64,
    pub invoice_tax: f64,
    pub diff: f64,
    pub match_type: String,
    pub confidence: f64,
    pub group_tax_total: f64,
    pub group_invoice_total: f64,
    pub tax_count: i64,
    pub invoice_count: i64,
    pub manual: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RedMatchResult {
    pub id: i64,
    pub positive_invoice_id: i64,
    pub red_invoice_id: i64,
    pub positive_invoice_no: String,
    pub red_invoice_no: String,
    pub counterparty: String,
    pub project_name: String,
    pub amount: f64,
    pub match_type: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct ImportBatch {
    pub data_type: String,
    pub source_batch: String,
    pub row_count: i64,
    pub total_amount: f64,
    pub imported_at: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct TaxReconResult {
    pub matches: Vec<TaxMatchResult>,
    pub unmatched_tax: Vec<TaxEntry>,
    pub unmatched_invoices: Vec<Invoice>,
    pub summary: TaxReconSummary,
}

#[derive(Debug, Serialize, Clone)]
pub struct TaxReconSummary {
    pub total_tax_entries: i64,
    pub total_invoices_with_tax: i64,
    pub matched_count: i64,
    pub match_rate: f64,
    pub total_tax_amount: f64,
    pub total_invoice_tax: f64,
    pub total_matched_tax: f64,
    pub total_diff: f64,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProjectMapping {
    pub id: Option<i64>,
    pub customer_name: String,
    pub project_name: String,
    #[serde(default)]
    pub customer_alias: String,
    #[serde(default)]
    pub remark_keyword: String,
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
    pub red_matches: Vec<RedMatchResult>,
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
    pub invoice_match_rate: f64,
    pub bank_match_rate: f64,
    pub total_invoice_amount: f64,
    pub total_matched_amount: f64,
}

// ═══════════════════════════════════════════════════════
//  Database
// ═══════════════════════════════════════════════════════

static DB_INIT: std::sync::OnceLock<Mutex<bool>> = std::sync::OnceLock::new();

pub(crate) fn db_path() -> PathBuf {
    #[cfg(test)]
    {
        // 每个测试线程一个独立库文件，避免并行测试共享同一 SQLite 文件导致
        // "database is locked" / "table already exists" 等竞态（cargo test 默认并行）。
        return std::env::temp_dir().join(format!(
            "invoice_recon_test_{}_{:?}.db",
            std::process::id(),
            std::thread::current().id()
        ));
    }
    #[cfg(not(test))]
    if let Some(data_dir) = dirs_next::data_dir() {
        let dir = data_dir.join("com.xiaomishu.efficiency-tools");
        let _ = std::fs::create_dir_all(&dir);
        return dir.join("invoice_recon.db");
    }
    #[cfg(not(test))]
    // 回退：exe 所在目录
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

fn table_exists(conn: &rusqlite::Connection, table: &str) -> Result<bool, String> {
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
            rusqlite::params![table],
            |row| row.get(0),
        )
        .map_err(|e| format!("检查表结构失败: {}", e))?;
    Ok(count > 0)
}

fn column_exists(conn: &rusqlite::Connection, table: &str, column: &str) -> Result<bool, String> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({})", table))
        .map_err(|e| format!("检查字段失败: {}", e))?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|e| format!("读取字段失败: {}", e))?;
    for row in rows {
        if row.map_err(|e| format!("读取字段失败: {}", e))? == column {
            return Ok(true);
        }
    }
    Ok(false)
}

fn add_column_if_missing(
    conn: &rusqlite::Connection,
    table: &str,
    column: &str,
    definition: &str,
) -> Result<(), String> {
    if !table_exists(conn, table)? || column_exists(conn, table, column)? {
        return Ok(());
    }
    conn.execute_batch(&format!(
        "ALTER TABLE {} ADD COLUMN {} {}",
        table, column, definition
    ))
    .map_err(|e| format!("数据库迁移失败: {}", e))
}

fn ensure_legacy_columns_before_indexes(conn: &rusqlite::Connection) -> Result<(), String> {
    for (table, column, definition) in [
        ("invoices", "source_batch", "TEXT NOT NULL DEFAULT '历史数据'"),
        ("invoices", "project_name", "TEXT NOT NULL DEFAULT ''"),
        ("invoices", "project_confirmed", "INTEGER NOT NULL DEFAULT 0"),
        ("invoices", "tax_amount", "REAL NOT NULL DEFAULT 0"),
        ("invoices", "paid_amount", "REAL NOT NULL DEFAULT 0"),
        ("bank_transactions", "source_batch", "TEXT NOT NULL DEFAULT '历史数据'"),
        ("bank_transactions", "bank_uid", "TEXT NOT NULL DEFAULT ''"),
        ("bank_transactions", "transaction_time", "TEXT NOT NULL DEFAULT ''"),
        ("bank_transactions", "bank_account", "TEXT NOT NULL DEFAULT ''"),
        ("bank_transactions", "bank_fingerprint", "TEXT NOT NULL DEFAULT ''"),
        ("bank_transactions", "fingerprint_ordinal", "INTEGER NOT NULL DEFAULT 1"),
        ("bank_transactions", "first_import_batch", "TEXT NOT NULL DEFAULT '历史数据'"),
        ("bank_transactions", "last_seen_batch", "TEXT NOT NULL DEFAULT '历史数据'"),
        ("bank_transactions", "project_id", "INTEGER"),
        ("bank_transactions", "project_match_source", "TEXT NOT NULL DEFAULT ''"),
        ("bank_transactions", "project_locked", "INTEGER NOT NULL DEFAULT 0"),
        ("bank_transactions", "claim_status", "TEXT NOT NULL DEFAULT 'unmatched'"),
        ("bank_transactions", "reply_person", "TEXT NOT NULL DEFAULT ''"),
        ("bank_transactions", "reply_at", "TEXT NOT NULL DEFAULT ''"),
        ("bank_transactions", "reply_note", "TEXT NOT NULL DEFAULT ''"),
        ("tax_entries", "source_batch", "TEXT NOT NULL DEFAULT '历史数据'"),
        ("tax_match_results", "group_id", "TEXT NOT NULL DEFAULT ''"),
        ("tax_match_results", "manual", "INTEGER NOT NULL DEFAULT 0"),
        ("match_results", "manual", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        add_column_if_missing(conn, table, column, definition)?;
    }
    Ok(())
}

fn ensure_tables() -> Result<(), String> {
    let conn = get_conn()?;
    ensure_legacy_columns_before_indexes(&conn)?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS invoices (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            source_batch TEXT NOT NULL DEFAULT '历史数据',
            date TEXT NOT NULL,
            invoice_no TEXT NOT NULL DEFAULT '',
            counterparty TEXT NOT NULL DEFAULT '',
            summary TEXT NOT NULL DEFAULT '',
            project_name TEXT NOT NULL DEFAULT '',
            project_confirmed INTEGER NOT NULL DEFAULT 0,
            amount REAL NOT NULL DEFAULT 0,
            tax_amount REAL NOT NULL DEFAULT 0,
            direction TEXT NOT NULL DEFAULT 'in',
            category TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'unpaid',
            matched INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
        );
        CREATE TABLE IF NOT EXISTS bank_transactions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            source_batch TEXT NOT NULL DEFAULT '历史数据',
            bank_uid TEXT NOT NULL DEFAULT '',
            transaction_time TEXT NOT NULL DEFAULT '',
            bank_account TEXT NOT NULL DEFAULT '',
            bank_fingerprint TEXT NOT NULL DEFAULT '',
            fingerprint_ordinal INTEGER NOT NULL DEFAULT 1,
            first_import_batch TEXT NOT NULL DEFAULT '历史数据',
            last_seen_batch TEXT NOT NULL DEFAULT '历史数据',
            date TEXT NOT NULL,
            amount REAL NOT NULL DEFAULT 0,
            direction TEXT NOT NULL DEFAULT 'in',
            counterparty TEXT NOT NULL DEFAULT '',
            summary TEXT NOT NULL DEFAULT '',
            matched INTEGER NOT NULL DEFAULT 0,
            project_id INTEGER,
            project_match_source TEXT NOT NULL DEFAULT '',
            project_locked INTEGER NOT NULL DEFAULT 0,
            claim_status TEXT NOT NULL DEFAULT 'unmatched',
            reply_person TEXT NOT NULL DEFAULT '',
            reply_at TEXT NOT NULL DEFAULT '',
            reply_note TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
        );
        CREATE TABLE IF NOT EXISTS match_results (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            invoice_id INTEGER NOT NULL,
            bank_txn_id INTEGER NOT NULL,
            match_type TEXT NOT NULL DEFAULT 'auto',
            confidence REAL NOT NULL DEFAULT 1.0,
            manual INTEGER NOT NULL DEFAULT 0,
            diff REAL NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL DEFAULT (datetime('now','localtime')),
            FOREIGN KEY (invoice_id) REFERENCES invoices(id) ON DELETE CASCADE,
            FOREIGN KEY (bank_txn_id) REFERENCES bank_transactions(id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS tax_entries (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            source_batch TEXT NOT NULL DEFAULT '历史数据',
            date TEXT NOT NULL,
            voucher_no TEXT NOT NULL DEFAULT '',
            summary TEXT NOT NULL DEFAULT '',
            amount REAL NOT NULL DEFAULT 0,
            counterparty TEXT NOT NULL DEFAULT '',
            matched INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
        );
        CREATE TABLE IF NOT EXISTS tax_match_results (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            group_id TEXT NOT NULL DEFAULT '',
            tax_entry_id INTEGER NOT NULL,
            invoice_id INTEGER NOT NULL,
            match_type TEXT NOT NULL DEFAULT 'auto',
            confidence REAL NOT NULL DEFAULT 1.0,
            manual INTEGER NOT NULL DEFAULT 0,
            diff REAL NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL DEFAULT (datetime('now','localtime')),
            FOREIGN KEY (tax_entry_id) REFERENCES tax_entries(id) ON DELETE CASCADE,
            FOREIGN KEY (invoice_id) REFERENCES invoices(id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS project_mappings (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            customer_name TEXT NOT NULL,
            project_name TEXT NOT NULL,
            customer_alias TEXT NOT NULL DEFAULT '',
            remark_keyword TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL DEFAULT (datetime('now','localtime')),
            UNIQUE(customer_name, project_name, customer_alias, remark_keyword)
        );
        CREATE TABLE IF NOT EXISTS projects (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            normalized_name TEXT NOT NULL UNIQUE,
            status TEXT NOT NULL DEFAULT 'active',
            accountant TEXT NOT NULL DEFAULT '',
            contact_note TEXT NOT NULL DEFAULT '',
            aliases TEXT NOT NULL DEFAULT '',
            note TEXT NOT NULL DEFAULT '',
            created_source TEXT NOT NULL DEFAULT 'manual',
            created_at TEXT NOT NULL DEFAULT (datetime('now','localtime')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
        );
        CREATE TABLE IF NOT EXISTS bank_income_allocations (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            bank_txn_id INTEGER NOT NULL,
            income_month TEXT NOT NULL,
            amount_cents INTEGER NOT NULL,
            created_source TEXT NOT NULL DEFAULT 'manual',
            created_at TEXT NOT NULL DEFAULT (datetime('now','localtime')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now','localtime')),
            UNIQUE(bank_txn_id, income_month),
            FOREIGN KEY (bank_txn_id) REFERENCES bank_transactions(id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS bank_import_runs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            run_id TEXT NOT NULL UNIQUE,
            source_batch TEXT NOT NULL,
            total_rows INTEGER NOT NULL DEFAULT 0,
            new_rows INTEGER NOT NULL DEFAULT 0,
            duplicate_rows INTEGER NOT NULL DEFAULT 0,
            conflict_rows INTEGER NOT NULL DEFAULT 0,
            imported_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
        );
        CREATE TABLE IF NOT EXISTS bank_import_conflicts (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            run_id TEXT NOT NULL,
            bank_txn_id INTEGER,
            bank_uid TEXT NOT NULL DEFAULT '',
            old_value TEXT NOT NULL DEFAULT '',
            new_value TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'pending',
            created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
        );
        CREATE TABLE IF NOT EXISTS red_match_results (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            positive_invoice_id INTEGER NOT NULL,
            red_invoice_id INTEGER NOT NULL,
            match_type TEXT NOT NULL DEFAULT '红冲核销',
            created_at TEXT NOT NULL DEFAULT (datetime('now','localtime')),
            UNIQUE(positive_invoice_id, red_invoice_id),
            FOREIGN KEY (positive_invoice_id) REFERENCES invoices(id) ON DELETE CASCADE,
            FOREIGN KEY (red_invoice_id) REFERENCES invoices(id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS match_exclusions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            match_kind TEXT NOT NULL,
            left_id INTEGER NOT NULL,
            right_id INTEGER NOT NULL,
            created_at TEXT NOT NULL DEFAULT (datetime('now','localtime')),
            UNIQUE(match_kind, left_id, right_id)
        );
        CREATE INDEX IF NOT EXISTS idx_invoices_date ON invoices(date);
        CREATE INDEX IF NOT EXISTS idx_invoices_status ON invoices(status);
        CREATE INDEX IF NOT EXISTS idx_invoices_counterparty ON invoices(counterparty);
        CREATE INDEX IF NOT EXISTS idx_bank_txns_date ON bank_transactions(date);
        CREATE INDEX IF NOT EXISTS idx_bank_uid ON bank_transactions(bank_uid);
        CREATE INDEX IF NOT EXISTS idx_bank_fingerprint ON bank_transactions(bank_fingerprint, fingerprint_ordinal);
        CREATE INDEX IF NOT EXISTS idx_bank_first_import ON bank_transactions(first_import_batch);
        CREATE INDEX IF NOT EXISTS idx_bank_last_seen ON bank_transactions(last_seen_batch);
        CREATE INDEX IF NOT EXISTS idx_bank_project ON bank_transactions(project_id);
        CREATE INDEX IF NOT EXISTS idx_bank_claim_status ON bank_transactions(claim_status);
        CREATE INDEX IF NOT EXISTS idx_project_status ON projects(status);
        CREATE INDEX IF NOT EXISTS idx_allocation_bank ON bank_income_allocations(bank_txn_id);
        CREATE INDEX IF NOT EXISTS idx_bank_import_run_time ON bank_import_runs(imported_at);
        CREATE INDEX IF NOT EXISTS idx_match_invoice ON match_results(invoice_id);
        CREATE INDEX IF NOT EXISTS idx_match_bank ON match_results(bank_txn_id);
        CREATE INDEX IF NOT EXISTS idx_tax_entries_date ON tax_entries(date);
        CREATE INDEX IF NOT EXISTS idx_tax_match_tax ON tax_match_results(tax_entry_id);
        CREATE INDEX IF NOT EXISTS idx_tax_match_inv ON tax_match_results(invoice_id);
        CREATE INDEX IF NOT EXISTS idx_project_mapping_customer ON project_mappings(customer_name);
        CREATE INDEX IF NOT EXISTS idx_project_mapping_alias ON project_mappings(customer_alias);
        CREATE INDEX IF NOT EXISTS idx_exclusion_kind ON match_exclusions(match_kind);",
    )
    .map_err(|e| format!("创建表失败: {}", e))?;
    // Migration: add tax_amount column if it doesn't exist (for existing DBs)
    let has_col: bool = conn
        .prepare("SELECT tax_amount FROM invoices LIMIT 0")
        .is_ok();
    if !has_col {
        conn.execute_batch("ALTER TABLE invoices ADD COLUMN tax_amount REAL NOT NULL DEFAULT 0")
            .map_err(|e| format!("数据库迁移失败: {}", e))?;
    }
    // Migration: add paid_amount column if it doesn't exist
    let has_paid: bool = conn
        .prepare("SELECT paid_amount FROM invoices LIMIT 0")
        .is_ok();
    if !has_paid {
        conn.execute_batch("ALTER TABLE invoices ADD COLUMN paid_amount REAL NOT NULL DEFAULT 0")
            .map_err(|e| format!("数据库迁移失败: {}", e))?;
    }
    if conn.prepare("SELECT project_name FROM invoices LIMIT 0").is_err() {
        conn.execute_batch("ALTER TABLE invoices ADD COLUMN project_name TEXT NOT NULL DEFAULT ''")
            .map_err(|e| format!("数据库迁移失败: {}", e))?;
    }
    if conn.prepare("SELECT project_confirmed FROM invoices LIMIT 0").is_err() {
        conn.execute_batch("ALTER TABLE invoices ADD COLUMN project_confirmed INTEGER NOT NULL DEFAULT 0")
            .map_err(|e| format!("数据库迁移失败: {}", e))?;
    }
    if conn.prepare("SELECT group_id FROM tax_match_results LIMIT 0").is_err() {
        conn.execute_batch("ALTER TABLE tax_match_results ADD COLUMN group_id TEXT NOT NULL DEFAULT ''")
            .map_err(|e| format!("数据库迁移失败: {}", e))?;
    }
    for (table, column, definition) in [
        ("invoices", "source_batch", "TEXT NOT NULL DEFAULT '历史数据'"),
        ("bank_transactions", "source_batch", "TEXT NOT NULL DEFAULT '历史数据'"),
        ("bank_transactions", "bank_uid", "TEXT NOT NULL DEFAULT ''"),
        ("bank_transactions", "transaction_time", "TEXT NOT NULL DEFAULT ''"),
        ("bank_transactions", "bank_account", "TEXT NOT NULL DEFAULT ''"),
        ("bank_transactions", "bank_fingerprint", "TEXT NOT NULL DEFAULT ''"),
        ("bank_transactions", "fingerprint_ordinal", "INTEGER NOT NULL DEFAULT 1"),
        ("bank_transactions", "first_import_batch", "TEXT NOT NULL DEFAULT '历史数据'"),
        ("bank_transactions", "last_seen_batch", "TEXT NOT NULL DEFAULT '历史数据'"),
        ("bank_transactions", "project_id", "INTEGER"),
        ("bank_transactions", "project_match_source", "TEXT NOT NULL DEFAULT ''"),
        ("bank_transactions", "project_locked", "INTEGER NOT NULL DEFAULT 0"),
        ("bank_transactions", "claim_status", "TEXT NOT NULL DEFAULT 'unmatched'"),
        ("bank_transactions", "reply_person", "TEXT NOT NULL DEFAULT ''"),
        ("bank_transactions", "reply_at", "TEXT NOT NULL DEFAULT ''"),
        ("bank_transactions", "reply_note", "TEXT NOT NULL DEFAULT ''"),
        ("tax_entries", "source_batch", "TEXT NOT NULL DEFAULT '历史数据'"),
        ("match_results", "manual", "INTEGER NOT NULL DEFAULT 0"),
        ("tax_match_results", "manual", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        if conn
            .prepare(&format!("SELECT {} FROM {} LIMIT 0", column, table))
            .is_err()
        {
            conn.execute_batch(&format!(
                "ALTER TABLE {} ADD COLUMN {} {}",
                table, column, definition
            ))
            .map_err(|e| format!("数据库迁移失败: {}", e))?;
        }
    }
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_tax_match_group ON tax_match_results(group_id);
         CREATE INDEX IF NOT EXISTS idx_invoice_batch ON invoices(source_batch);
         CREATE INDEX IF NOT EXISTS idx_bank_batch ON bank_transactions(source_batch);
         CREATE INDEX IF NOT EXISTS idx_bank_uid ON bank_transactions(bank_uid);
         CREATE INDEX IF NOT EXISTS idx_bank_fingerprint ON bank_transactions(bank_fingerprint, fingerprint_ordinal);
         CREATE INDEX IF NOT EXISTS idx_bank_first_import ON bank_transactions(first_import_batch);
         CREATE INDEX IF NOT EXISTS idx_bank_last_seen ON bank_transactions(last_seen_batch);
         CREATE INDEX IF NOT EXISTS idx_bank_project ON bank_transactions(project_id);
         CREATE INDEX IF NOT EXISTS idx_bank_claim_status ON bank_transactions(claim_status);
         CREATE INDEX IF NOT EXISTS idx_project_status ON projects(status);
         CREATE INDEX IF NOT EXISTS idx_allocation_bank ON bank_income_allocations(bank_txn_id);
         CREATE INDEX IF NOT EXISTS idx_bank_import_run_time ON bank_import_runs(imported_at);
         CREATE INDEX IF NOT EXISTS idx_tax_batch ON tax_entries(source_batch);
         CREATE INDEX IF NOT EXISTS idx_match_manual ON match_results(manual);
         CREATE INDEX IF NOT EXISTS idx_tax_match_manual ON tax_match_results(manual);",
    )
        .map_err(|e| format!("创建税额匹配索引失败: {}", e))?;
    backfill_bank_import_identity(&conn)?;
    sync_project_master_from_mappings(&conn)?;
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
    let mut conn = get_conn()?;
    let mappings = load_project_mappings(&conn)?;
    let project_matchers = load_project_matchers(&conn)?;
    let tx = conn.transaction().map_err(|e| format!("开始发票导入事务失败: {}", e))?;
    let mut count: i64 = 0;
    let invoice_key = |date: &str,
                       invoice_no: &str,
                       amount: f64,
                       direction: &str,
                       counterparty: &str,
                       summary: &str,
                       tax_amount: f64| {
        if invoice_no.trim().is_empty() {
            format!(
                "{}|空号|{}|{}|{}|{}|{}",
                date,
                amount_cents(amount),
                direction,
                compact_name(counterparty),
                compact_name(summary),
                amount_cents(tax_amount)
            )
        } else {
            format!(
                "{}|{}|{}|{}",
                date,
                invoice_no.trim(),
                amount_cents(amount),
                direction
            )
        }
    };
    let mut existing_ids: std::collections::HashMap<String, Vec<i64>> =
        std::collections::HashMap::new();
    {
        let mut existing_stmt = tx
            .prepare(
                "SELECT id, date, invoice_no, amount, direction, counterparty, summary, tax_amount
                 FROM invoices ORDER BY id",
            )
            .map_err(|e| format!("准备发票查重失败: {}", e))?;
        let rows = existing_stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, f64>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, f64>(7)?,
                ))
            })
            .map_err(|e| format!("读取已有发票失败: {}", e))?;
        for row in rows {
            let (id, date, invoice_no, amount, direction, counterparty, summary, tax_amount) =
                row.map_err(|e| format!("读取已有发票失败: {}", e))?;
            existing_ids
                .entry(invoice_key(
                    &date,
                    &invoice_no,
                    amount,
                    &direction,
                    &counterparty,
                    &summary,
                    tax_amount,
                ))
                .or_default()
                .push(id);
        }
    }
    let mut incoming_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    let mut insert_stmt = tx
        .prepare(
            "INSERT INTO invoices
             (source_batch, date, invoice_no, counterparty, summary, project_name, project_confirmed,
              amount, tax_amount, paid_amount, direction, category, status, matched)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        )
        .map_err(|e| format!("准备语句失败: {}", e))?;
    let mut update_stmt = tx
        .prepare(
            "UPDATE invoices
             SET source_batch=?1, counterparty=?2, summary=?3,
                 project_name=CASE WHEN project_confirmed=1 THEN project_name ELSE ?4 END,
                 project_confirmed=CASE WHEN project_confirmed=1 THEN 1 ELSE ?5 END,
                 tax_amount=?6, category=?7, status=CASE WHEN status='paid' THEN status ELSE ?8 END
             WHERE id=?9",
        )
        .map_err(|e| format!("准备发票更新失败: {}", e))?;

    for inv in &invoices {
        let mapped_project = resolve_project_mapping(&inv.counterparty, &inv.summary, &mappings);
        let official_project =
            match_official_project(&format!("{} {}", inv.project_name, inv.summary), &project_matchers);
        let project_name = mapped_project
            .as_ref()
            .map(|mapping| mapping.project_name.clone())
            .filter(|value| !value.is_empty())
            .or_else(|| official_project.clone())
            .unwrap_or_else(|| inv.project_name.clone());
        let project_confirmed = mapped_project.is_some() || official_project.is_some() || inv.project_confirmed;
        let source_batch = if inv.source_batch.trim().is_empty() {
            "历史数据"
        } else {
            inv.source_batch.trim()
        };
        let key = invoice_key(
            &inv.date,
            &inv.invoice_no,
            inv.amount,
            &inv.direction,
            &inv.counterparty,
            &inv.summary,
            inv.tax_amount,
        );
        let occurrence = incoming_counts.entry(key.clone()).or_default();
        let existing_id = existing_ids
            .get(&key)
            .and_then(|ids| ids.get(*occurrence))
            .copied();
        *occurrence += 1;
        if let Some(id) = existing_id {
            update_stmt
                .execute(rusqlite::params![
                    source_batch,
                    inv.counterparty,
                    inv.summary,
                    project_name,
                    project_confirmed,
                    inv.tax_amount,
                    inv.category,
                    inv.status,
                    id,
                ])
                .map_err(|e| format!("更新发票失败: {}", e))?;
        } else {
            insert_stmt
                .execute(rusqlite::params![
                    source_batch,
                    inv.date,
                    inv.invoice_no,
                    inv.counterparty,
                    inv.summary,
                    project_name,
                    project_confirmed,
                    inv.amount,
                    inv.tax_amount,
                    inv.paid_amount,
                    inv.direction,
                    inv.category,
                    inv.status,
                    inv.matched,
                ])
                .map_err(|e| format!("插入发票失败: {}", e))?;
        }
        count += 1;
    }
    drop(insert_stmt);
    drop(update_stmt);
    tx.commit().map_err(|e| format!("提交发票导入失败: {}", e))?;
    Ok(count)
}

#[tauri::command]
pub fn import_bank_transactions(txns: Vec<BankTransaction>) -> Result<i64, String> {
    Ok(import_bank_transactions_incremental(txns)?.new_rows)
}

#[tauri::command]
pub fn import_bank_transactions_incremental(
    txns: Vec<BankTransaction>,
) -> Result<BankImportResult, String> {
    init_db_once();
    if txns.is_empty() {
        return Err("没有可导入的银行流水".into());
    }
    let mut conn = get_conn()?;
    let tx = conn.transaction().map_err(|e| format!("开始银行流水导入事务失败: {}", e))?;
    let run_id = format!(
        "bank-{}-{}",
        chrono::Local::now().format("%Y%m%d%H%M%S%3f"),
        uuid::Uuid::new_v4().simple()
    );
    let source_batch = txns
        .iter()
        .find_map(|item| {
            let value = item.source_batch.trim();
            (!value.is_empty()).then(|| value.to_string())
        })
        .unwrap_or_else(|| "历史数据".to_string());
    let imported_at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let mut new_rows = 0_i64;
    let mut duplicate_rows = 0_i64;
    let mut conflict_rows = 0_i64;
    let mut uid_map: std::collections::HashMap<String, (i64, String)> =
        std::collections::HashMap::new();
    let mut fingerprint_map: std::collections::HashMap<(String, i64), i64> =
        std::collections::HashMap::new();
    {
        let mut existing_stmt = tx
            .prepare(
                "SELECT id, bank_uid, bank_fingerprint, fingerprint_ordinal, date,
                        transaction_time, bank_account, amount, direction, counterparty, summary
                 FROM bank_transactions ORDER BY id",
            )
            .map_err(|e| format!("准备银行流水查重失败: {}", e))?;
        let existing = existing_stmt
            .query_map([], |row| {
                let id = row.get::<_, i64>(0)?;
                let uid = row.get::<_, String>(1)?;
                let fingerprint = row.get::<_, String>(2)?;
                let ordinal = row.get::<_, i64>(3)?;
                let core = bank_core_value(
                    &row.get::<_, String>(4)?,
                    &row.get::<_, String>(5)?,
                    &row.get::<_, String>(6)?,
                    row.get::<_, f64>(7)?,
                    &row.get::<_, String>(8)?,
                    &row.get::<_, String>(9)?,
                    &row.get::<_, String>(10)?,
                );
                Ok((id, uid, fingerprint, ordinal, core))
            })
            .map_err(|e| format!("读取已有银行流水失败: {}", e))?;
        for item in existing {
            let (id, uid, fingerprint, ordinal, core) =
                item.map_err(|e| format!("读取已有银行流水失败: {}", e))?;
            if !uid.trim().is_empty() {
                uid_map.insert(compact_name(&uid), (id, core));
            }
            if !fingerprint.is_empty() {
                fingerprint_map.insert((fingerprint, ordinal), id);
            }
        }
    }
    let mut incoming_counts: std::collections::HashMap<String, i64> =
        std::collections::HashMap::new();
    let mut stmt = tx
        .prepare(
            "INSERT INTO bank_transactions
             (source_batch, bank_uid, transaction_time, bank_account, bank_fingerprint,
              fingerprint_ordinal, first_import_batch, last_seen_batch, date, amount, direction,
              counterparty, summary, matched)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        )
        .map_err(|e| format!("准备语句失败: {}", e))?;

    for txn in &txns {
        let fingerprint = bank_transaction_fingerprint(txn);
        let core = bank_core_value(
            &txn.date,
            &txn.transaction_time,
            &txn.bank_account,
            txn.amount,
            &txn.direction,
            &txn.counterparty,
            &txn.summary,
        );
        let uid_key = compact_name(&txn.bank_uid);
        if !uid_key.is_empty() {
            if let Some((existing_id, existing_core)) = uid_map.get(&uid_key).cloned() {
                if existing_core != core {
                    tx.execute(
                        "INSERT INTO bank_import_conflicts
                         (run_id, bank_txn_id, bank_uid, old_value, new_value)
                         VALUES (?1, ?2, ?3, ?4, ?5)",
                        rusqlite::params![run_id, existing_id, txn.bank_uid, existing_core, core],
                    )
                    .map_err(|e| format!("记录银行流水变更冲突失败: {}", e))?;
                    conflict_rows += 1;
                }
                tx.execute(
                    "UPDATE bank_transactions SET last_seen_batch=?1 WHERE id=?2",
                    rusqlite::params![run_id, existing_id],
                )
                .map_err(|e| format!("更新银行流水最近批次失败: {}", e))?;
                duplicate_rows += 1;
                continue;
            }
        }
        let occurrence = incoming_counts.entry(fingerprint.clone()).or_default();
        *occurrence += 1;
        if let Some(existing_id) = fingerprint_map.get(&(fingerprint.clone(), *occurrence)).copied() {
            tx.execute(
                "UPDATE bank_transactions SET last_seen_batch=?1 WHERE id=?2",
                rusqlite::params![run_id, existing_id],
            )
            .map_err(|e| format!("更新银行流水最近批次失败: {}", e))?;
            duplicate_rows += 1;
            continue;
        }
        stmt.execute(rusqlite::params![
            if txn.source_batch.trim().is_empty() {
                "历史数据"
            } else {
                txn.source_batch.trim()
            },
            txn.bank_uid.trim(),
            txn.transaction_time.trim(),
            txn.bank_account.trim(),
            fingerprint,
            *occurrence,
            run_id,
            run_id,
            txn.date,
            txn.amount,
            txn.direction,
            txn.counterparty,
            txn.summary,
            txn.matched,
        ])
        .map_err(|e| format!("插入银行交易失败: {}", e))?;
        let inserted_id = tx.last_insert_rowid();
        fingerprint_map.insert((fingerprint.clone(), *occurrence), inserted_id);
        if !uid_key.is_empty() {
            uid_map.insert(uid_key, (inserted_id, core));
        }
        new_rows += 1;
    }
    drop(stmt);
    tx.execute(
        "INSERT INTO bank_import_runs
         (run_id, source_batch, total_rows, new_rows, duplicate_rows, conflict_rows, imported_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        rusqlite::params![
            run_id,
            source_batch,
            txns.len() as i64,
            new_rows,
            duplicate_rows,
            conflict_rows,
            imported_at,
        ],
    )
    .map_err(|e| format!("保存银行导入运行记录失败: {}", e))?;
    tx.commit().map_err(|e| format!("提交银行流水导入失败: {}", e))?;
    Ok(BankImportResult {
        run_id,
        source_batch,
        total_rows: txns.len() as i64,
        new_rows,
        duplicate_rows,
        conflict_rows,
        imported_at,
    })
}

#[tauri::command]
pub fn get_all_invoices(status_filter: String) -> Result<Vec<Invoice>, String> {
    init_db_once();
    let conn = get_conn()?;
    let query = if status_filter.is_empty() || status_filter == "all" {
        "SELECT id, source_batch, date, invoice_no, counterparty, summary, project_name, project_confirmed,
                amount, tax_amount, paid_amount, direction, category, status, matched
         FROM invoices
         ORDER BY matched DESC, date DESC, id DESC".to_string()
    } else {
        format!(
            "SELECT id, source_batch, date, invoice_no, counterparty, summary, project_name, project_confirmed,
                    amount, tax_amount, paid_amount, direction, category, status, matched
             FROM invoices WHERE status = '{}'
             ORDER BY matched DESC, date DESC, id DESC",
            status_filter.replace('\'', "")
        )
    };
    let mut stmt = conn.prepare(&query).map_err(|e| format!("查询失败: {}", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(Invoice {
                id: Some(row.get(0)?),
                source_batch: row.get(1)?,
                date: row.get(2)?,
                invoice_no: row.get(3)?,
                counterparty: row.get(4)?,
                summary: row.get(5)?,
                project_name: row.get(6)?,
                project_confirmed: row.get::<_, i32>(7)? != 0,
                amount: row.get(8)?,
                tax_amount: row.get(9)?,
                paid_amount: row.get(10)?,
                direction: row.get(11)?,
                category: row.get(12)?,
                status: row.get(13)?,
                matched: row.get::<_, i32>(14)? != 0,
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
        .prepare(
            "SELECT id, source_batch, bank_uid, transaction_time, bank_account,
                    date, amount, direction, counterparty, summary, matched
             FROM bank_transactions ORDER BY date DESC, transaction_time DESC, id DESC",
        )
        .map_err(|e| format!("查询失败: {}", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(BankTransaction {
                id: Some(row.get(0)?),
                source_batch: row.get(1)?,
                bank_uid: row.get(2)?,
                transaction_time: row.get(3)?,
                bank_account: row.get(4)?,
                date: row.get(5)?,
                amount: row.get(6)?,
                direction: row.get(7)?,
                counterparty: row.get(8)?,
                summary: row.get(9)?,
                matched: row.get::<_, i32>(10)? != 0,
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
        "DELETE FROM match_results;
         DELETE FROM red_match_results;
         DELETE FROM match_exclusions;
         DELETE FROM bank_income_allocations;
         DELETE FROM bank_import_conflicts;
         DELETE FROM bank_import_runs;
         DELETE FROM invoices;
         DELETE FROM bank_transactions;",
    )
    .map_err(|e| format!("清空数据失败: {}", e))?;
    Ok(())
}

#[tauri::command]
pub fn get_import_batches() -> Result<Vec<ImportBatch>, String> {
    init_db_once();
    let conn = get_conn()?;
    let mut stmt = conn
        .prepare(
            "SELECT data_type, source_batch, row_count, total_amount, imported_at
             FROM (
               SELECT 'invoice' AS data_type, source_batch, COUNT(*) AS row_count,
                      COALESCE(SUM(CASE WHEN direction='out' THEN -amount ELSE amount END),0) AS total_amount,
                      MAX(created_at) AS imported_at
               FROM invoices GROUP BY source_batch
               UNION ALL
               SELECT 'bank', source_batch, COUNT(*), COALESCE(SUM(amount),0), MAX(created_at)
               FROM bank_transactions GROUP BY source_batch
               UNION ALL
               SELECT 'tax', source_batch, COUNT(*), COALESCE(SUM(amount),0), MAX(created_at)
               FROM tax_entries GROUP BY source_batch
             )
             ORDER BY imported_at DESC, data_type, source_batch",
        )
        .map_err(|e| format!("查询导入批次失败: {}", e))?;
    let batches = stmt.query_map([], |row| {
        Ok(ImportBatch {
            data_type: row.get(0)?,
            source_batch: row.get(1)?,
            row_count: row.get(2)?,
            total_amount: row.get(3)?,
            imported_at: row.get(4)?,
        })
    })
    .map_err(|e| format!("读取导入批次失败: {}", e))?
    .collect::<Result<Vec<_>, _>>()
    .map_err(|e| format!("读取导入批次失败: {}", e))?;
    Ok(batches)
}

#[tauri::command]
pub fn delete_import_batch(data_type: String, source_batch: String) -> Result<(), String> {
    init_db_once();
    let mut conn = get_conn()?;
    let tx = conn
        .transaction()
        .map_err(|e| format!("开始撤销导入批次事务失败: {}", e))?;
    match data_type.as_str() {
        "invoice" => {
            tx.execute(
                "DELETE FROM invoices WHERE source_batch=?1",
                rusqlite::params![source_batch],
            )
            .map_err(|e| format!("撤销发票导入批次失败: {}", e))?;
            tx.execute_batch(
                "DELETE FROM match_exclusions
                 WHERE match_kind='bank'
                   AND left_id NOT IN (SELECT id FROM invoices);
                 DELETE FROM match_exclusions
                 WHERE match_kind='tax'
                   AND right_id NOT IN (SELECT id FROM invoices);",
            )
            .map_err(|e| format!("清理批次排除关系失败: {}", e))?;
        }
        "bank" => {
            let protected: i64 = tx
                .query_row(
                    "SELECT COUNT(*)
                     FROM bank_transactions b
                     WHERE b.source_batch=?1
                       AND (
                         b.project_locked=1
                         OR b.claim_status NOT IN ('unmatched','auto_recommended')
                         OR EXISTS (SELECT 1 FROM bank_income_allocations a WHERE a.bank_txn_id=b.id)
                         OR EXISTS (SELECT 1 FROM match_results m WHERE m.bank_txn_id=b.id)
                       )",
                    rusqlite::params![source_batch],
                    |row| row.get(0),
                )
                .map_err(|e| format!("检查银行导入批次保护状态失败: {}", e))?;
            if protected > 0 {
                return Err(format!(
                    "该批次有 {} 笔流水已人工处理、已分配收入月份或已参与发票核销，不能撤销",
                    protected
                ));
            }
            tx.execute(
                "DELETE FROM bank_transactions WHERE source_batch=?1",
                rusqlite::params![source_batch],
            )
            .map_err(|e| format!("撤销银行导入批次失败: {}", e))?;
            tx.execute(
                "DELETE FROM bank_import_runs WHERE source_batch=?1",
                rusqlite::params![source_batch],
            )
            .map_err(|e| format!("删除银行导入运行记录失败: {}", e))?;
            tx.execute_batch(
                "DELETE FROM match_exclusions
                 WHERE match_kind='bank'
                   AND right_id NOT IN (SELECT id FROM bank_transactions);",
            )
            .map_err(|e| format!("清理批次排除关系失败: {}", e))?;
        }
        "tax" => {
            tx.execute(
                "DELETE FROM tax_entries WHERE source_batch=?1",
                rusqlite::params![source_batch],
            )
            .map_err(|e| format!("撤销税额导入批次失败: {}", e))?;
            tx.execute_batch(
                "DELETE FROM match_exclusions
                 WHERE match_kind='tax'
                   AND left_id NOT IN (SELECT id FROM tax_entries);",
            )
            .map_err(|e| format!("清理批次排除关系失败: {}", e))?;
        }
        _ => return Err("未知导入批次类型".into()),
    }
    refresh_bank_match_flags(&tx)?;
    refresh_tax_match_flags(&tx)?;
    tx.commit().map_err(|e| format!("提交撤销导入批次失败: {}", e))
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

fn load_project_mappings(conn: &rusqlite::Connection) -> Result<Vec<ProjectMapping>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, customer_name, project_name, customer_alias, remark_keyword
             FROM project_mappings ORDER BY customer_name, project_name",
        )
        .map_err(|e| format!("查询项目映射失败: {}", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(ProjectMapping {
                id: Some(row.get(0)?),
                customer_name: row.get(1)?,
                project_name: row.get(2)?,
                customer_alias: row.get(3)?,
                remark_keyword: row.get(4)?,
            })
        })
        .map_err(|e| format!("读取项目映射失败: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("读取项目映射失败: {}", e))
}

fn compact_name(value: &str) -> String {
    value
        .chars()
        .filter(|ch| !ch.is_whitespace() && !['（', '）', '(', ')', '-', '—', '_'].contains(ch))
        .collect::<String>()
        .to_lowercase()
}

fn sanitize_project_name(value: &str) -> String {
    value
        .trim()
        .trim_start_matches(|ch: char| ['*', '＊', '★', '☆', '·', '•'].contains(&ch) || ch.is_whitespace())
        .trim()
        .to_string()
}

fn normalize_project_name(value: &str) -> String {
    sanitize_project_name(value)
        .replace('\u{3000}', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_lowercase()
}

pub(crate) fn split_aliases(value: &str) -> Vec<String> {
    value
        .split(['、', ',', '，', ';', '；', '/', '|', '\n', '\r'])
        .map(sanitize_project_name)
        .filter(|item| !item.is_empty())
        .collect()
}

fn project_alias_key(value: &str) -> String {
    value
        .chars()
        .filter(|ch| {
            !ch.is_whitespace()
                && ![
                    '（', '）', '(', ')', '[', ']', '【', '】', '{', '}', '-', '—', '_',
                    ',', '，', ';', '；', ':', '：', '*', '＊', '★', '☆', '·', '•',
                ]
                .contains(ch)
        })
        .collect::<String>()
        .to_lowercase()
}

fn strip_bracket_content(value: &str) -> String {
    let mut result = String::new();
    let mut depth = 0_i32;
    for ch in value.chars() {
        if ['（', '(', '[', '【', '{'].contains(&ch) {
            depth += 1;
            continue;
        }
        if ['）', ')', ']', '】', '}'].contains(&ch) {
            depth = (depth - 1).max(0);
            continue;
        }
        if depth == 0 {
            result.push(ch);
        }
    }
    result
}

fn remove_project_generic_words(value: &str) -> String {
    let mut result = value.to_string();
    for word in [
        "有限责任公司", "有限公司", "加工服务部", "高级中学", "实验高中", "实验初中",
        "苏州", "大学", "学院", "中学", "餐厅", "食堂", "工厂", "服务部", "校区",
        "项目", "餐饮", "厨房",
    ] {
        result = result.replace(word, "");
    }
    sanitize_project_name(&result)
}

fn merge_alias_values(existing: &str, generated: &[String]) -> String {
    let mut seen = std::collections::HashSet::new();
    let mut values = Vec::new();
    for item in split_aliases(existing)
        .into_iter()
        .chain(generated.iter().cloned())
    {
        let key = project_alias_key(&item);
        if key.chars().count() < 2 || !seen.insert(key) {
            continue;
        }
        values.push(item);
    }
    values.join("、")
}

fn generate_project_aliases(name: &str, manual_aliases: &str) -> Vec<String> {
    let canonical = sanitize_project_name(name);
    let mut values = split_aliases(manual_aliases);
    if canonical.is_empty() {
        return values;
    }
    values.push(canonical.clone());
    let no_brackets = strip_bracket_content(&canonical);
    if no_brackets != canonical {
        values.push(sanitize_project_name(&no_brackets));
    }
    let compact = project_alias_key(&canonical);
    if !compact.is_empty() {
        values.push(compact.clone());
    }
    let generic_removed = remove_project_generic_words(&canonical);
    if generic_removed.chars().count() >= 3 && generic_removed != canonical {
        values.push(generic_removed);
    }
    let bracket_values: Vec<String> = canonical
        .split(['（', '）', '(', ')'])
        .map(sanitize_project_name)
        .filter(|part| part.chars().count() >= 1)
        .collect();
    if bracket_values.len() >= 2 {
        let head = remove_project_generic_words(&bracket_values[0]);
        for tail in bracket_values.iter().skip(1) {
            if head.chars().count() >= 3 {
                values.push(format!("{}{}", head, tail));
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    values
        .into_iter()
        .map(|item| sanitize_project_name(&item))
        .filter(|item| {
            let key = project_alias_key(item);
            key.chars().count() >= 2 && seen.insert(key)
        })
        .collect()
}

#[derive(Debug, Clone)]
struct ProjectMatcher {
    project_name: String,
    pattern: String,
}

fn load_project_matchers(conn: &rusqlite::Connection) -> Result<Vec<ProjectMatcher>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT name, aliases FROM projects
             WHERE status <> 'inactive'
             ORDER BY length(name) DESC, name",
        )
        .map_err(|e| format!("准备项目识别库失败: {}", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| format!("读取项目识别库失败: {}", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("读取项目识别库失败: {}", e))?;
    let mut matchers = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (name, aliases) in rows {
        let project_name = sanitize_project_name(&name);
        for alias in generate_project_aliases(&project_name, &aliases) {
            let pattern = project_alias_key(&alias);
            if pattern.chars().count() < 2 {
                continue;
            }
            let key = format!("{}|{}", project_name, pattern);
            if seen.insert(key) {
                matchers.push(ProjectMatcher {
                    project_name: project_name.clone(),
                    pattern,
                });
            }
        }
    }
    matchers.sort_by(|left, right| {
        right
            .pattern
            .chars()
            .count()
            .cmp(&left.pattern.chars().count())
            .then_with(|| left.project_name.cmp(&right.project_name))
    });
    Ok(matchers)
}

fn match_official_project(text: &str, matchers: &[ProjectMatcher]) -> Option<String> {
    let source = project_alias_key(text);
    if source.is_empty() {
        return None;
    }
    let mut best_len = 0_usize;
    let mut best_name = String::new();
    let mut ambiguous = false;
    for matcher in matchers {
        if !source.contains(&matcher.pattern) {
            continue;
        }
        let len = matcher.pattern.chars().count();
        if len > best_len {
            best_len = len;
            best_name = matcher.project_name.clone();
            ambiguous = false;
        } else if len == best_len && matcher.project_name != best_name {
            ambiguous = true;
        }
    }
    if best_len >= 2 && !ambiguous {
        Some(best_name)
    } else {
        None
    }
}

fn apply_official_project_matchers(conn: &rusqlite::Connection) -> Result<i64, String> {
    let project_matchers = load_project_matchers(conn)?;
    if project_matchers.is_empty() {
        return Ok(0);
    }
    let rows = {
        let mut stmt = conn
            .prepare(
                "SELECT id, summary FROM invoices
                 WHERE project_confirmed=0 AND TRIM(summary) <> ''",
            )
            .map_err(|e| format!("查询待官方项目识别发票失败: {}", e))?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| format!("读取待官方项目识别发票失败: {}", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("读取待官方项目识别发票失败: {}", e))?;
        rows
    };
    let mut updated = 0_i64;
    for (id, summary) in rows {
        if let Some(project_name) = match_official_project(&summary, &project_matchers) {
            conn.execute(
                "UPDATE invoices SET project_name=?1, project_confirmed=1 WHERE id=?2",
                rusqlite::params![project_name, id],
            )
            .map_err(|e| format!("应用官方项目识别失败: {}", e))?;
            updated += 1;
        }
    }
    Ok(updated)
}

fn bank_core_value(
    date: &str,
    transaction_time: &str,
    bank_account: &str,
    amount: f64,
    direction: &str,
    counterparty: &str,
    summary: &str,
) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}|{}",
        date.trim(),
        transaction_time.trim(),
        compact_name(bank_account),
        amount_cents(amount),
        direction.trim(),
        compact_name(counterparty),
        compact_name(summary)
    )
}

fn bank_transaction_fingerprint(txn: &BankTransaction) -> String {
    let uid = compact_name(&txn.bank_uid);
    if !uid.is_empty() {
        format!("uid:{}", uid)
    } else {
        format!(
            "fp:{}",
            bank_core_value(
                &txn.date,
                &txn.transaction_time,
                &txn.bank_account,
                txn.amount,
                &txn.direction,
                &txn.counterparty,
                &txn.summary,
            )
        )
    }
}

fn backfill_bank_import_identity(conn: &rusqlite::Connection) -> Result<(), String> {
    let rows = {
        let mut stmt = conn
            .prepare(
                "SELECT id, source_batch, bank_uid, transaction_time, bank_account,
                        date, amount, direction, counterparty, summary,
                        bank_fingerprint, first_import_batch, last_seen_batch
                 FROM bank_transactions ORDER BY id",
            )
            .map_err(|e| format!("准备银行流水身份迁移失败: {}", e))?;
        let mapped = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                BankTransaction {
                    id: Some(row.get(0)?),
                    source_batch: row.get(1)?,
                    bank_uid: row.get(2)?,
                    transaction_time: row.get(3)?,
                    bank_account: row.get(4)?,
                    date: row.get(5)?,
                    amount: row.get(6)?,
                    direction: row.get(7)?,
                    counterparty: row.get(8)?,
                    summary: row.get(9)?,
                    matched: false,
                },
                row.get::<_, String>(10)?,
                row.get::<_, String>(11)?,
                row.get::<_, String>(12)?,
            ))
        })
        .map_err(|e| format!("读取银行流水身份迁移数据失败: {}", e))?;
        mapped
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("读取银行流水身份迁移数据失败: {}", e))?
    };
    let mut occurrences: std::collections::HashMap<String, i64> =
        std::collections::HashMap::new();
    for (id, source_batch, txn, existing_fingerprint, first_batch, last_batch) in rows {
        let needs_identity = existing_fingerprint.trim().is_empty();
        let fingerprint = if needs_identity {
            bank_transaction_fingerprint(&txn)
        } else {
            existing_fingerprint
        };
        let ordinal = occurrences.entry(fingerprint.clone()).or_default();
        *ordinal += 1;
        conn.execute(
            "UPDATE bank_transactions
             SET bank_fingerprint=?1,
                 fingerprint_ordinal=CASE WHEN ?6=1 OR fingerprint_ordinal < 1 THEN ?2 ELSE fingerprint_ordinal END,
                 first_import_batch=CASE WHEN first_import_batch='' OR first_import_batch='历史数据' THEN ?3 ELSE first_import_batch END,
                 last_seen_batch=CASE WHEN last_seen_batch='' OR last_seen_batch='历史数据' THEN ?4 ELSE last_seen_batch END
             WHERE id=?5",
            rusqlite::params![
                fingerprint,
                *ordinal,
                if source_batch.trim().is_empty() { "历史数据" } else { source_batch.as_str() },
                if source_batch.trim().is_empty() { "历史数据" } else { source_batch.as_str() },
                id,
                needs_identity,
            ],
        )
        .map_err(|e| format!("迁移银行流水身份失败: {}", e))?;
        let _ = (first_batch, last_batch);
    }
    Ok(())
}

fn sync_project_master_from_mappings(conn: &rusqlite::Connection) -> Result<(), String> {
    let names = {
        let mut stmt = conn
            .prepare(
                "SELECT DISTINCT project_name FROM project_mappings WHERE TRIM(project_name) <> ''",
            )
            .map_err(|e| format!("准备同步项目主数据失败: {}", e))?;
        let mapped = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| format!("读取待同步项目主数据失败: {}", e))?;
        mapped
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("读取待同步项目主数据失败: {}", e))?
    };
    for name in names {
        let normalized = normalize_project_name(&name);
        if normalized.is_empty() {
            continue;
        }
        conn.execute(
            "INSERT INTO projects (name, normalized_name, status, created_source)
             VALUES (?1, ?2, 'active', 'existing_mapping')
             ON CONFLICT(normalized_name) DO NOTHING",
            rusqlite::params![name.trim(), normalized],
        )
        .map_err(|e| format!("同步项目主数据失败: {}", e))?;
    }
    Ok(())
}

fn resolve_project_mapping(
    counterparty: &str,
    summary: &str,
    mappings: &[ProjectMapping],
) -> Option<ProjectMapping> {
    let customer = compact_name(counterparty);
    let mut candidates: Vec<&ProjectMapping> = mappings
        .iter()
        .filter(|mapping| {
            let canonical = compact_name(&mapping.customer_name);
            let alias = compact_name(&mapping.customer_alias);
            customer == canonical
                || (!alias.is_empty()
                    && (customer == alias || customer.contains(&alias) || alias.contains(&customer)))
        })
        .collect();
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by_key(|mapping| {
        let keyword = mapping.remark_keyword.trim();
        if !keyword.is_empty() && summary.contains(keyword) {
            0
        } else if keyword.is_empty() {
            1
        } else {
            2
        }
    });
    let best = candidates[0];
    let best_keyword = best.remark_keyword.trim();
    if !best_keyword.is_empty() && !summary.contains(best_keyword) {
        return None;
    }
    if candidates.len() > 1 {
        let second = candidates[1];
        let best_rank = if best_keyword.is_empty() { 1 } else { 0 };
        let second_keyword = second.remark_keyword.trim();
        let second_rank = if !second_keyword.is_empty() && summary.contains(second_keyword) {
            0
        } else if second_keyword.is_empty() {
            1
        } else {
            2
        };
        if best_rank == second_rank && best.project_name != second.project_name {
            return None;
        }
    }
    Some(best.clone())
}

fn apply_project_mappings(conn: &rusqlite::Connection) -> Result<i64, String> {
    let mappings = load_project_mappings(conn)?;
    let mut stmt = conn
        .prepare(
            "SELECT id, counterparty, summary FROM invoices WHERE project_confirmed=0",
        )
        .map_err(|e| format!("查询待映射发票失败: {}", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| format!("读取待映射发票失败: {}", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("读取待映射发票失败: {}", e))?;
    drop(stmt);

    let mut updated = 0;
    for (id, counterparty, summary) in rows {
        if let Some(mapping) = resolve_project_mapping(&counterparty, &summary, &mappings) {
            conn.execute(
                "UPDATE invoices SET project_name=?1, project_confirmed=1 WHERE id=?2",
                rusqlite::params![mapping.project_name, id],
            )
            .map_err(|e| format!("应用项目映射失败: {}", e))?;
            updated += 1;
        }
    }
    Ok(updated)
}

#[tauri::command]
pub fn get_project_mappings() -> Result<Vec<ProjectMapping>, String> {
    init_db_once();
    let conn = get_conn()?;
    load_project_mappings(&conn)
}

#[tauri::command]
pub fn import_project_mappings(mappings: Vec<ProjectMapping>) -> Result<i64, String> {
    init_db_once();
    let mut conn = get_conn()?;
    let allowed_projects: std::collections::HashSet<String> = {
        let mut stmt = conn
            .prepare("SELECT normalized_name FROM projects WHERE status <> 'inactive'")
            .map_err(|e| format!("读取官方项目清单失败: {}", e))?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| format!("读取官方项目清单失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("读取官方项目清单失败: {}", e))?
            .into_iter()
            .collect();
        rows
    };
    let tx = conn.transaction().map_err(|e| format!("开始项目映射导入事务失败: {}", e))?;
    let mut stmt = tx
        .prepare(
            "INSERT INTO project_mappings
             (customer_name, project_name, customer_alias, remark_keyword)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(customer_name, project_name, customer_alias, remark_keyword)
             DO UPDATE SET project_name=excluded.project_name",
        )
        .map_err(|e| format!("准备项目映射导入失败: {}", e))?;
    let mut count = 0;
    for mapping in mappings {
        if mapping.customer_name.trim().is_empty() || mapping.project_name.trim().is_empty() {
            continue;
        }
        let normalized_project = normalize_project_name(&mapping.project_name);
        if !allowed_projects.is_empty() && !allowed_projects.contains(&normalized_project) {
            continue;
        }
        stmt.execute(rusqlite::params![
            mapping.customer_name.trim(),
            mapping.project_name.trim(),
            mapping.customer_alias.trim(),
            mapping.remark_keyword.trim(),
        ])
        .map_err(|e| format!("导入项目映射失败: {}", e))?;
        count += 1;
    }
    drop(stmt);
    tx.commit().map_err(|e| format!("提交项目映射导入失败: {}", e))?;
    let conn = get_conn()?;
    apply_project_mappings(&conn)?;
    sync_project_master_from_mappings(&conn)?;
    Ok(count)
}

#[tauri::command]
pub fn save_invoice_project(
    invoice_id: i64,
    project_name: String,
    customer_alias: String,
    remark_keyword: String,
    save_mapping: bool,
) -> Result<(), String> {
    init_db_once();
    let mut conn = get_conn()?;
    let tx = conn.transaction().map_err(|e| format!("开始保存项目事务失败: {}", e))?;
    let counterparty: String = tx
        .query_row(
            "SELECT counterparty FROM invoices WHERE id=?1",
            rusqlite::params![invoice_id],
            |row| row.get(0),
        )
        .map_err(|e| format!("未找到待更新发票: {}", e))?;
    let canonical_project_name: String = tx
        .query_row(
            "SELECT name FROM projects WHERE normalized_name=?1 AND status <> 'inactive'",
            rusqlite::params![normalize_project_name(&project_name)],
            |row| row.get(0),
        )
        .map_err(|_| "项目不在官方项目清单内，请先导入最新版官方项目清单".to_string())?;
    tx.execute(
        "UPDATE invoices SET project_name=?1, project_confirmed=1 WHERE id=?2",
        rusqlite::params![canonical_project_name.as_str(), invoice_id],
    )
    .map_err(|e| format!("保存发票项目失败: {}", e))?;
    if save_mapping && !project_name.trim().is_empty() {
        tx.execute(
            "INSERT INTO project_mappings
             (customer_name, project_name, customer_alias, remark_keyword)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(customer_name, project_name, customer_alias, remark_keyword)
             DO UPDATE SET project_name=excluded.project_name",
            rusqlite::params![
                counterparty.trim(),
                canonical_project_name.as_str(),
                customer_alias.trim(),
                remark_keyword.trim(),
            ],
        )
        .map_err(|e| format!("保存客商项目映射失败: {}", e))?;
    }
    tx.commit().map_err(|e| format!("提交项目保存失败: {}", e))?;
    let conn = get_conn()?;
    apply_project_mappings(&conn)?;
    sync_project_master_from_mappings(&conn)?;
    Ok(())
}

#[tauri::command]
pub fn delete_project_mapping(id: i64) -> Result<(), String> {
    init_db_once();
    let conn = get_conn()?;
    conn.execute(
        "DELETE FROM project_mappings WHERE id=?1",
        rusqlite::params![id],
    )
    .map_err(|e| format!("删除项目映射失败: {}", e))?;
    Ok(())
}

#[tauri::command]
pub fn get_projects(status_filter: String) -> Result<Vec<Project>, String> {
    init_db_once();
    let conn = get_conn()?;
    sync_project_master_from_mappings(&conn)?;
    let mut projects = Vec::new();
    let query = if status_filter.trim().is_empty() || status_filter == "all" {
        "SELECT id, name, status, accountant, contact_note, aliases, note, created_source
         FROM projects
         ORDER BY CASE status WHEN 'active' THEN 0 WHEN 'pending' THEN 1 ELSE 2 END, name"
            .to_string()
    } else {
        "SELECT id, name, status, accountant, contact_note, aliases, note, created_source
         FROM projects WHERE status=?1 ORDER BY name"
            .to_string()
    };
    let mut stmt = conn
        .prepare(&query)
        .map_err(|e| format!("查询项目清单失败: {}", e))?;
    if status_filter.trim().is_empty() || status_filter == "all" {
        let rows = stmt
            .query_map([], project_from_row)
            .map_err(|e| format!("读取项目清单失败: {}", e))?;
        for row in rows {
            projects.push(row.map_err(|e| format!("读取项目清单失败: {}", e))?);
        }
    } else {
        let rows = stmt
            .query_map(rusqlite::params![status_filter], project_from_row)
            .map_err(|e| format!("读取项目清单失败: {}", e))?;
        for row in rows {
            projects.push(row.map_err(|e| format!("读取项目清单失败: {}", e))?);
        }
    }
    Ok(projects)
}

fn project_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: Some(row.get(0)?),
        name: row.get(1)?,
        status: row.get(2)?,
        accountant: row.get(3)?,
        contact_note: row.get(4)?,
        aliases: row.get(5)?,
        note: row.get(6)?,
        created_source: row.get(7)?,
    })
}

#[tauri::command]
pub fn import_projects(projects: Vec<Project>) -> Result<i64, String> {
    init_db_once();
    let mut prepared_projects = Vec::new();
    let mut keep_names = std::collections::HashSet::new();
    for project in projects {
        let name = sanitize_project_name(&project.name);
        let normalized = normalize_project_name(&name);
        if normalized.is_empty() || !keep_names.insert(normalized.clone()) {
            continue;
        }
        let generated_aliases = generate_project_aliases(&name, project.aliases.trim());
        let aliases = merge_alias_values(project.aliases.trim(), &generated_aliases);
        let status = match project.status.as_str() {
            "pending" | "inactive" => project.status.as_str(),
            _ => "active",
        }
        .to_string();
        prepared_projects.push((
            name,
            normalized,
            status,
            project.accountant.trim().to_string(),
            project.contact_note.trim().to_string(),
            aliases,
            project.note.trim().to_string(),
        ));
    }
    if prepared_projects.is_empty() {
        return Err("官方项目清单为空，未执行替换".into());
    }

    let mut conn = get_conn()?;
    let tx = conn
        .transaction()
        .map_err(|e| format!("开始项目清单导入事务失败: {}", e))?;
    let mut count = 0_i64;
    for (name, normalized, status, accountant, contact_note, aliases, note) in &prepared_projects {
        tx.execute(
            "INSERT INTO projects
             (name, normalized_name, status, accountant, contact_note, aliases, note, created_source)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'import')
             ON CONFLICT(normalized_name) DO UPDATE SET
               name=excluded.name,
               status=excluded.status,
               accountant=excluded.accountant,
               contact_note=excluded.contact_note,
               aliases=excluded.aliases,
               note=excluded.note,
               updated_at=datetime('now','localtime')",
            rusqlite::params![
                name,
                normalized,
                status,
                accountant,
                contact_note,
                aliases,
                note,
            ],
        )
        .map_err(|e| format!("导入项目清单失败: {}", e))?;
        count += 1;
    }

    let old_project_rows = {
        let mut stmt = tx
            .prepare("SELECT id, normalized_name FROM projects")
            .map_err(|e| format!("读取旧项目清单失败: {}", e))?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| format!("读取旧项目清单失败: {}", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("读取旧项目清单失败: {}", e))?;
        rows
    };
    for (id, normalized) in old_project_rows {
        if keep_names.contains(&normalized) {
            continue;
        }
        tx.execute(
            "UPDATE bank_transactions
             SET project_id=NULL, project_match_source='', project_locked=0
             WHERE project_id=?1",
            rusqlite::params![id],
        )
        .map_err(|e| format!("清理旧项目银行引用失败: {}", e))?;
        tx.execute(
            "DELETE FROM projects WHERE id=?1",
            rusqlite::params![id],
        )
        .map_err(|e| format!("删除旧项目失败: {}", e))?;
    }

    let mapping_rows = {
        let mut stmt = tx
            .prepare("SELECT id, project_name FROM project_mappings")
            .map_err(|e| format!("读取旧项目映射失败: {}", e))?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| format!("读取旧项目映射失败: {}", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("读取旧项目映射失败: {}", e))?;
        rows
    };
    for (id, project_name) in mapping_rows {
        if keep_names.contains(&normalize_project_name(&project_name)) {
            continue;
        }
        tx.execute(
            "DELETE FROM project_mappings WHERE id=?1",
            rusqlite::params![id],
        )
        .map_err(|e| format!("删除旧项目映射失败: {}", e))?;
    }

    let invoice_rows = {
        let mut stmt = tx
            .prepare("SELECT id, project_name FROM invoices WHERE TRIM(project_name) <> ''")
            .map_err(|e| format!("读取旧发票项目失败: {}", e))?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| format!("读取旧发票项目失败: {}", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("读取旧发票项目失败: {}", e))?;
        rows
    };
    for (id, project_name) in invoice_rows {
        if keep_names.contains(&normalize_project_name(&project_name)) {
            continue;
        }
        tx.execute(
            "UPDATE invoices SET project_name='', project_confirmed=0 WHERE id=?1",
            rusqlite::params![id],
        )
        .map_err(|e| format!("清理旧发票项目失败: {}", e))?;
    }

    tx.commit()
        .map_err(|e| format!("提交项目清单导入失败: {}", e))?;
    let conn = get_conn()?;
    let _ = apply_project_mappings(&conn)?;
    let _ = apply_official_project_matchers(&conn)?;
    Ok(count)
}

#[tauri::command]
pub fn save_project(project: Project) -> Result<i64, String> {
    init_db_once();
    let conn = get_conn()?;
    let name = project.name.trim();
    let normalized = normalize_project_name(name);
    if normalized.is_empty() {
        return Err("项目名称不能为空".into());
    }
    let status = match project.status.as_str() {
        "pending" | "inactive" => project.status.as_str(),
        _ => "active",
    };
    if let Some(id) = project.id {
        conn.execute(
            "UPDATE projects
             SET name=?1, normalized_name=?2, status=?3, accountant=?4, contact_note=?5,
                 aliases=?6, note=?7, updated_at=datetime('now','localtime')
             WHERE id=?8",
            rusqlite::params![
                name,
                normalized,
                status,
                project.accountant.trim(),
                project.contact_note.trim(),
                project.aliases.trim(),
                project.note.trim(),
                id,
            ],
        )
        .map_err(|e| format!("保存项目失败: {}", e))?;
        Ok(id)
    } else {
        Err("项目只能通过官方项目清单导入，不能手工新增".into())
    }
}

#[tauri::command]
pub fn approve_project(project_id: i64) -> Result<(), String> {
    init_db_once();
    let conn = get_conn()?;
    conn.execute(
        "UPDATE projects SET status='active', updated_at=datetime('now','localtime') WHERE id=?1",
        rusqlite::params![project_id],
    )
    .map_err(|e| format!("审核项目失败: {}", e))?;
    conn.execute(
        "UPDATE bank_transactions
         SET claim_status=CASE
           WHEN NOT EXISTS (
             SELECT 1 FROM bank_income_allocations a
             WHERE a.bank_txn_id=bank_transactions.id
           ) THEN 'month_missing'
           WHEN (
             SELECT COALESCE(SUM(a.amount_cents), 0)
             FROM bank_income_allocations a
             WHERE a.bank_txn_id=bank_transactions.id
           ) = CAST(ROUND(bank_transactions.amount * 100.0) AS INTEGER)
             THEN 'confirmed'
           ELSE 'month_unbalanced'
         END
         WHERE project_id=?1 AND claim_status='project_pending'",
        rusqlite::params![project_id],
    )
    .map_err(|e| format!("更新待审核项目流水失败: {}", e))?;
    Ok(())
}

#[tauri::command]
pub fn merge_projects(source_project_id: i64, target_project_id: i64) -> Result<(), String> {
    init_db_once();
    if source_project_id == target_project_id {
        return Err("不能将项目合并到自身".into());
    }
    let mut conn = get_conn()?;
    let tx = conn
        .transaction()
        .map_err(|e| format!("开始项目合并事务失败: {}", e))?;
    let target_name: String = tx
        .query_row(
            "SELECT name FROM projects WHERE id=?1 AND status='active'",
            rusqlite::params![target_project_id],
            |row| row.get(0),
        )
        .map_err(|_| "目标项目不存在或不是正式项目".to_string())?;
    let source_name: String = tx
        .query_row(
            "SELECT name FROM projects WHERE id=?1",
            rusqlite::params![source_project_id],
            |row| row.get(0),
        )
        .map_err(|_| "待合并项目不存在".to_string())?;
    tx.execute(
        "UPDATE bank_transactions SET project_id=?1 WHERE project_id=?2",
        rusqlite::params![target_project_id, source_project_id],
    )
    .map_err(|e| format!("迁移项目流水失败: {}", e))?;
    tx.execute(
        "UPDATE project_mappings SET project_name=?1 WHERE project_name=?2",
        rusqlite::params![target_name, source_name],
    )
    .map_err(|e| format!("迁移项目匹配关系失败: {}", e))?;
    tx.execute(
        "UPDATE projects SET status='inactive', note=TRIM(note || ' 已合并至：' || ?1),
                updated_at=datetime('now','localtime') WHERE id=?2",
        rusqlite::params![target_name, source_project_id],
    )
    .map_err(|e| format!("停用已合并项目失败: {}", e))?;
    tx.commit().map_err(|e| format!("提交项目合并失败: {}", e))
}

#[tauri::command]
pub fn assign_bank_project(
    bank_txn_ids: Vec<i64>,
    project_id: i64,
    save_mapping: bool,
) -> Result<i64, String> {
    init_db_once();
    if bank_txn_ids.is_empty() {
        return Err("请选择至少一笔到账流水".into());
    }
    let mut conn = get_conn()?;
    let tx = conn
        .transaction()
        .map_err(|e| format!("开始批量项目匹配事务失败: {}", e))?;
    let (project_name, project_status): (String, String) = tx
        .query_row(
            "SELECT name, status FROM projects WHERE id=?1 AND status <> 'inactive'",
            rusqlite::params![project_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|_| "项目不存在或已停用".to_string())?;
    let claim_status = if project_status == "pending" {
        "project_pending"
    } else {
        "month_missing"
    };
    let mut updated = 0_i64;
    for bank_id in bank_txn_ids {
        let counterparty: String = tx
            .query_row(
                "SELECT counterparty FROM bank_transactions WHERE id=?1 AND direction='in'",
                rusqlite::params![bank_id],
                |row| row.get(0),
            )
            .map_err(|_| format!("未找到收入流水 {}", bank_id))?;
        tx.execute(
            "UPDATE bank_transactions
             SET project_id=?1, project_match_source='manual', project_locked=1,
                 claim_status=?2
             WHERE id=?3",
            rusqlite::params![project_id, claim_status, bank_id],
        )
        .map_err(|e| format!("保存银行流水项目失败: {}", e))?;
        if save_mapping && project_status == "active" && !counterparty.trim().is_empty() {
            tx.execute(
                "INSERT INTO project_mappings
                 (customer_name, project_name, customer_alias, remark_keyword)
                 VALUES (?1, ?2, '', '')
                 ON CONFLICT(customer_name, project_name, customer_alias, remark_keyword)
                 DO NOTHING",
                rusqlite::params![counterparty.trim(), project_name],
            )
            .map_err(|e| format!("保存付款方项目关系失败: {}", e))?;
        }
        updated += 1;
    }
    tx.commit()
        .map_err(|e| format!("提交批量项目匹配失败: {}", e))?;
    Ok(updated)
}

#[tauri::command]
pub fn create_pending_project_and_assign(
    bank_txn_ids: Vec<i64>,
    project_name: String,
) -> Result<i64, String> {
    init_db_once();
    let _ = (bank_txn_ids, project_name);
    Err("项目只能从官方项目清单选择，不能创建待审核项目".into())
}

#[tauri::command]
pub fn save_receipt_claim(
    bank_txn_id: i64,
    project_id: Option<i64>,
    new_project_name: String,
    allocations: Vec<IncomeAllocationInput>,
    decision: String,
    reply_person: String,
    reply_note: String,
    save_mapping: bool,
) -> Result<(), String> {
    init_db_once();
    let mut conn = get_conn()?;
    let tx = conn
        .transaction()
        .map_err(|e| format!("开始保存到账认领事务失败: {}", e))?;
    let (amount, counterparty): (f64, String) = tx
        .query_row(
            "SELECT amount, counterparty FROM bank_transactions WHERE id=?1 AND direction='in'",
            rusqlite::params![bank_txn_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|_| "未找到待处理的收入流水".to_string())?;
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();

    if decision == "not_mine" || decision == "verify" {
        tx.execute(
            "DELETE FROM bank_income_allocations WHERE bank_txn_id=?1",
            rusqlite::params![bank_txn_id],
        )
        .map_err(|e| format!("清理收入月份失败: {}", e))?;
        tx.execute(
            "UPDATE bank_transactions
             SET project_id=NULL, project_match_source='manual', project_locked=0,
                 claim_status=?1, reply_person=?2, reply_at=?3, reply_note=?4
             WHERE id=?5",
            rusqlite::params![
                if decision == "not_mine" { "not_mine" } else { "verify" },
                reply_person.trim(),
                now,
                reply_note.trim(),
                bank_txn_id,
            ],
        )
        .map_err(|e| format!("保存到账核实状态失败: {}", e))?;
        tx.commit()
            .map_err(|e| format!("提交到账核实状态失败: {}", e))?;
        return Ok(());
    }

    let _ = new_project_name;
    let resolved_project_id = project_id
        .ok_or_else(|| "请选择官方项目清单内的项目".to_string())?;
    let (project_name, project_status): (String, String) = tx
        .query_row(
            "SELECT name, status FROM projects WHERE id=?1 AND status <> 'inactive'",
            rusqlite::params![resolved_project_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|_| "项目不存在或已停用".to_string())?;

    tx.execute(
        "DELETE FROM bank_income_allocations WHERE bank_txn_id=?1",
        rusqlite::params![bank_txn_id],
    )
    .map_err(|e| format!("更新收入月份前清理失败: {}", e))?;
    let mut allocation_total_cents = 0_i64;
    for allocation in allocations {
        let month = allocation.month.trim();
        if chrono::NaiveDate::parse_from_str(&format!("{}-01", month), "%Y-%m-%d").is_err() {
            return Err(format!("收入月份格式无效: {}", month));
        }
        let cents = amount_cents(allocation.amount);
        if cents <= 0 {
            return Err("收入月份金额必须大于零".into());
        }
        allocation_total_cents += cents;
        tx.execute(
            "INSERT INTO bank_income_allocations
             (bank_txn_id, income_month, amount_cents, created_source)
             VALUES (?1, ?2, ?3, 'manual')",
            rusqlite::params![bank_txn_id, month, cents],
        )
        .map_err(|e| format!("保存收入月份失败: {}", e))?;
    }
    let claim_status = if project_status == "pending" {
        "project_pending"
    } else if allocation_total_cents == 0 {
        "month_missing"
    } else if allocation_total_cents == amount_cents(amount) {
        "confirmed"
    } else {
        "month_unbalanced"
    };
    tx.execute(
        "UPDATE bank_transactions
         SET project_id=?1, project_match_source='manual', project_locked=1,
             claim_status=?2, reply_person=?3, reply_at=?4, reply_note=?5
         WHERE id=?6",
        rusqlite::params![
            resolved_project_id,
            claim_status,
            reply_person.trim(),
            now,
            reply_note.trim(),
            bank_txn_id,
        ],
    )
    .map_err(|e| format!("保存到账认领失败: {}", e))?;
    if save_mapping && project_status == "active" && !counterparty.trim().is_empty() {
        tx.execute(
            "INSERT INTO project_mappings
             (customer_name, project_name, customer_alias, remark_keyword)
             VALUES (?1, ?2, '', '')
             ON CONFLICT(customer_name, project_name, customer_alias, remark_keyword)
             DO NOTHING",
            rusqlite::params![counterparty.trim(), project_name],
        )
        .map_err(|e| format!("保存付款方项目关系失败: {}", e))?;
    }
    tx.commit()
        .map_err(|e| format!("提交到账认领失败: {}", e))
}

#[tauri::command]
pub fn refresh_receipt_project_recommendations() -> Result<i64, String> {
    init_db_once();
    let conn = get_conn()?;
    sync_project_master_from_mappings(&conn)?;
    let mappings = load_project_mappings(&conn)?;
    let projects = get_projects("active".to_string())?;
    let project_ids: std::collections::HashMap<String, i64> = projects
        .into_iter()
        .filter_map(|project| project.id.map(|id| (normalize_project_name(&project.name), id)))
        .collect();
    let rows = {
        let mut stmt = conn
            .prepare(
                "SELECT id, counterparty, summary
                 FROM bank_transactions
                 WHERE direction='in' AND project_locked=0",
            )
            .map_err(|e| format!("查询待推荐到账流水失败: {}", e))?;
        let mapped = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| format!("读取待推荐到账流水失败: {}", e))?;
        mapped
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("读取待推荐到账流水失败: {}", e))?
    };
    let mut updated = 0_i64;
    for (id, counterparty, summary) in rows {
        if let Some(mapping) = resolve_project_mapping(&counterparty, &summary, &mappings) {
            if let Some(project_id) = project_ids.get(&normalize_project_name(&mapping.project_name)) {
                conn.execute(
                    "UPDATE bank_transactions
                     SET project_id=?1, project_match_source='automatic',
                         claim_status='auto_recommended'
                     WHERE id=?2 AND project_locked=0",
                    rusqlite::params![project_id, id],
                )
                .map_err(|e| format!("保存项目推荐失败: {}", e))?;
                updated += 1;
            }
        }
    }
    Ok(updated)
}

#[tauri::command]
pub fn get_receipt_ledger(
    view_mode: String,
    start_date: Option<String>,
    end_date: Option<String>,
) -> Result<ReceiptLedgerData, String> {
    init_db_once();
    let conn = get_conn()?;
    let latest_run_id: String = conn
        .query_row(
            "SELECT run_id FROM bank_import_runs ORDER BY id DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap_or_default();
    let today = chrono::Local::now().date_naive();
    let (effective_start, effective_end) = match view_mode.as_str() {
        "month" => (
            today.format("%Y-%m-01").to_string(),
            today.format("%Y-%m-%d").to_string(),
        ),
        "custom" => {
            let start = start_date.unwrap_or_default();
            let end = end_date.unwrap_or_default();
            chrono::NaiveDate::parse_from_str(&start, "%Y-%m-%d")
                .map_err(|_| "开始日期格式无效".to_string())?;
            chrono::NaiveDate::parse_from_str(&end, "%Y-%m-%d")
                .map_err(|_| "结束日期格式无效".to_string())?;
            if start > end {
                return Err("开始日期不能晚于结束日期".into());
            }
            (start, end)
        }
        _ => (String::new(), String::new()),
    };
    let base_select =
        "SELECT b.id, b.source_batch, b.bank_uid, b.date, b.transaction_time, b.amount,
                b.counterparty, b.summary, b.matched, b.project_id,
                COALESCE(p.name,''), COALESCE(p.status,''), COALESCE(p.accountant,''),
                COALESCE(p.contact_note,''), b.project_match_source, b.project_locked,
                b.claim_status, b.reply_person, b.reply_at, b.reply_note,
                b.first_import_batch, b.last_seen_batch
         FROM bank_transactions b
         LEFT JOIN projects p ON p.id=b.project_id
         WHERE b.direction='in'";
    let order_by =
        " ORDER BY CASE WHEN p.name IS NULL OR p.name='' THEN 1 ELSE 0 END,
                   p.name, b.date DESC, b.transaction_time DESC, b.id DESC";
    let mut items = Vec::new();
    if view_mode == "month" || view_mode == "custom" {
        let query = format!("{} AND b.date BETWEEN ?1 AND ?2{}", base_select, order_by);
        let mut stmt = conn
            .prepare(&query)
            .map_err(|e| format!("查询到账总表失败: {}", e))?;
        let rows = stmt
            .query_map(rusqlite::params![effective_start, effective_end], receipt_item_from_row)
            .map_err(|e| format!("读取到账总表失败: {}", e))?;
        for row in rows {
            items.push(row.map_err(|e| format!("读取到账总表失败: {}", e))?);
        }
    } else {
        let query = format!(
            "{} AND (b.first_import_batch=?1 OR b.claim_status <> 'confirmed'){}",
            base_select, order_by
        );
        let mut stmt = conn
            .prepare(&query)
            .map_err(|e| format!("查询本次新增到账失败: {}", e))?;
        let rows = stmt
            .query_map(rusqlite::params![latest_run_id], receipt_item_from_row)
            .map_err(|e| format!("读取本次新增到账失败: {}", e))?;
        for row in rows {
            items.push(row.map_err(|e| format!("读取本次新增到账失败: {}", e))?);
        }
    }
    for item in &mut items {
        item.allocations = load_income_allocations(&conn, item.id)?;
        item.allocation_total = item.allocations.iter().map(|row| row.amount).sum();
        item.allocation_diff =
            ((item.amount * 100.0).round() - (item.allocation_total * 100.0).round()) / 100.0;
        item.is_latest_new = !latest_run_id.is_empty() && item.first_import_batch == latest_run_id;
    }
    let total_count = items.len() as i64;
    let total_amount = items.iter().map(|item| item.amount).sum();
    let project_matched_count = items.iter().filter(|item| item.project_id.is_some()).count() as i64;
    let confirmed_count = items
        .iter()
        .filter(|item| item.claim_status == "confirmed")
        .count() as i64;
    Ok(ReceiptLedgerData {
        view_mode,
        start_date: effective_start,
        end_date: effective_end,
        latest_run_id,
        summary: ReceiptLedgerSummary {
            total_count,
            total_amount,
            project_matched_count,
            project_unmatched_count: total_count - project_matched_count,
            pending_count: total_count - confirmed_count,
            confirmed_count,
        },
        items,
    })
}

fn receipt_item_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ReceiptLedgerItem> {
    Ok(ReceiptLedgerItem {
        id: row.get(0)?,
        source_batch: row.get(1)?,
        bank_uid: row.get(2)?,
        date: row.get(3)?,
        transaction_time: row.get(4)?,
        amount: row.get(5)?,
        counterparty: row.get(6)?,
        summary: row.get(7)?,
        invoice_matched: row.get::<_, i32>(8)? != 0,
        project_id: row.get(9)?,
        project_name: row.get(10)?,
        project_master_status: row.get(11)?,
        accountant: row.get(12)?,
        contact_note: row.get(13)?,
        project_match_source: row.get(14)?,
        project_locked: row.get::<_, i32>(15)? != 0,
        claim_status: row.get(16)?,
        reply_person: row.get(17)?,
        reply_at: row.get(18)?,
        reply_note: row.get(19)?,
        first_import_batch: row.get(20)?,
        last_seen_batch: row.get(21)?,
        allocations: Vec::new(),
        allocation_total: 0.0,
        allocation_diff: 0.0,
        is_latest_new: false,
    })
}

fn load_income_allocations(
    conn: &rusqlite::Connection,
    bank_txn_id: i64,
) -> Result<Vec<IncomeAllocation>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, bank_txn_id, income_month, amount_cents
             FROM bank_income_allocations WHERE bank_txn_id=?1 ORDER BY income_month",
        )
        .map_err(|e| format!("查询收入月份失败: {}", e))?;
    let mapped = stmt.query_map(rusqlite::params![bank_txn_id], |row| {
        Ok(IncomeAllocation {
            id: row.get(0)?,
            bank_txn_id: row.get(1)?,
            month: row.get(2)?,
            amount: row.get::<_, i64>(3)? as f64 / 100.0,
        })
    })
    .map_err(|e| format!("读取收入月份失败: {}", e))?;
    mapped
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("读取收入月份失败: {}", e))
}

// ═══════════════════════════════════════════════════════
//  Tax Recon — 销项税额核销
// ═══════════════════════════════════════════════════════

#[tauri::command]
pub fn import_tax_entries(entries: Vec<TaxEntry>) -> Result<i64, String> {
    init_db_once();
    let mut conn = get_conn()?;
    let tx = conn.transaction().map_err(|e| format!("开始税额导入事务失败: {}", e))?;
    let mut count: i64 = 0;
    let mut existing_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    {
        let mut existing_stmt = tx
            .prepare("SELECT date, voucher_no, summary, amount FROM tax_entries")
            .map_err(|e| format!("准备税额条目查重失败: {}", e))?;
        let existing = existing_stmt
            .query_map([], |row| {
                Ok(format!(
                    "{}|{}|{}|{}",
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    amount_cents(row.get::<_, f64>(3)?),
                ))
            })
            .map_err(|e| format!("读取已有税额条目失败: {}", e))?;
        for key in existing {
            *existing_counts
                .entry(key.map_err(|e| format!("读取已有税额条目失败: {}", e))?)
                .or_default() += 1;
        }
    }
    let mut incoming_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    let mut stmt = tx
        .prepare(
            "INSERT INTO tax_entries
             (source_batch, date, voucher_no, summary, amount, counterparty, matched)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )
        .map_err(|e| format!("准备语句失败: {}", e))?;
    for e in &entries {
        let key = format!(
            "{}|{}|{}|{}",
            e.date,
            e.voucher_no,
            e.summary,
            amount_cents(e.amount)
        );
        let occurrence = incoming_counts.entry(key.clone()).or_default();
        *occurrence += 1;
        if *occurrence <= existing_counts.get(&key).copied().unwrap_or(0) {
            continue;
        }
        stmt.execute(rusqlite::params![
            if e.source_batch.trim().is_empty() {
                "历史数据"
            } else {
                e.source_batch.trim()
            },
            e.date,
            e.voucher_no,
            e.summary,
            e.amount,
            e.counterparty,
            e.matched
        ])
            .map_err(|e| format!("插入税额条目失败: {}", e))?;
        count += 1;
    }
    drop(stmt);
    tx.commit().map_err(|e| format!("提交税额导入失败: {}", e))?;
    Ok(count)
}

#[tauri::command]
pub fn get_all_tax_entries() -> Result<Vec<TaxEntry>, String> {
    init_db_once();
    let conn = get_conn()?;
    let mut stmt = conn
        .prepare("SELECT id, source_batch, date, voucher_no, summary, amount, counterparty, matched FROM tax_entries ORDER BY date DESC")
        .map_err(|e| format!("查询失败: {}", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(TaxEntry {
                id: Some(row.get(0)?),
                source_batch: row.get(1)?,
                date: row.get(2)?,
                voucher_no: row.get(3)?,
                summary: row.get(4)?,
                amount: row.get(5)?,
                counterparty: row.get(6)?,
                matched: row.get::<_, i32>(7)? != 0,
            })
        })
        .map_err(|e| format!("查询失败: {}", e))?;
    let mut entries = Vec::new();
    for r in rows { entries.push(r.map_err(|e| format!("读取行失败: {}", e))?); }
    Ok(entries)
}

#[tauri::command]
pub fn clear_tax_data() -> Result<(), String> {
    init_db_once();
    let conn = get_conn()?;
    conn.execute_batch(
        "DELETE FROM tax_match_results;
         DELETE FROM match_exclusions WHERE match_kind='tax';
         DELETE FROM tax_entries;",
    )
        .map_err(|e| format!("清空税务数据失败: {}", e))?;
    Ok(())
}

#[tauri::command]
pub fn get_tax_match_results() -> Result<Vec<TaxMatchResult>, String> {
    init_db_once();
    let conn = get_conn()?;
    let mut stmt = conn
        .prepare(
            "SELECT tmr.group_id, tmr.tax_entry_id, tmr.invoice_id, te.date, i.date,
                    te.voucher_no, i.invoice_no, te.summary, i.summary, te.counterparty,
                    te.amount, i.tax_amount, tmr.diff, tmr.match_type, tmr.confidence,
                    (SELECT COALESCE(SUM(te2.amount),0) FROM tax_entries te2
                     WHERE te2.id IN (
                       SELECT DISTINCT t2.tax_entry_id FROM tax_match_results t2
                       WHERE t2.group_id=tmr.group_id
                     )),
                    (SELECT COALESCE(SUM(i2.tax_amount),0) FROM invoices i2
                     WHERE i2.id IN (
                       SELECT DISTINCT t2.invoice_id FROM tax_match_results t2
                       WHERE t2.group_id=tmr.group_id
                     )),
                    (SELECT COUNT(DISTINCT t2.tax_entry_id) FROM tax_match_results t2
                     WHERE t2.group_id=tmr.group_id),
                    (SELECT COUNT(DISTINCT t2.invoice_id) FROM tax_match_results t2
                     WHERE t2.group_id=tmr.group_id),
                    tmr.manual
             FROM tax_match_results tmr
             JOIN tax_entries te ON te.id = tmr.tax_entry_id
             JOIN invoices i ON i.id = tmr.invoice_id
             ORDER BY tmr.group_id, te.date, i.date",
        )
        .map_err(|e| format!("查询匹配结果失败: {}", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(TaxMatchResult {
                group_id: row.get(0)?,
                tax_entry_id: row.get(1)?,
                invoice_id: row.get(2)?,
                tax_date: row.get(3)?,
                invoice_date: row.get(4)?,
                voucher_no: row.get(5)?,
                invoice_no: row.get(6)?,
                tax_summary: row.get(7)?,
                invoice_summary: row.get(8)?,
                counterparty: row.get(9)?,
                tax_amount: row.get(10)?,
                invoice_tax: row.get(11)?,
                diff: row.get(12)?,
                match_type: row.get(13)?,
                confidence: row.get(14)?,
                group_tax_total: row.get(15)?,
                group_invoice_total: row.get(16)?,
                tax_count: row.get(17)?,
                invoice_count: row.get(18)?,
                manual: row.get::<_, i32>(19)? != 0,
            })
        })
        .map_err(|e| format!("读取匹配结果失败: {}", e))?;
    let mut results = Vec::new();
    for r in rows { results.push(r.map_err(|e| format!("读取行失败: {}", e))?); }
    Ok(results)
}

#[tauri::command]
pub fn get_tax_recon_summary() -> Result<TaxReconSummary, String> {
    init_db_once();
    let conn = get_conn()?;
    let total_tax: i64 = conn.query_row("SELECT COUNT(*) FROM tax_entries", [], |r| r.get(0)).unwrap_or(0);
    let invoices_with_tax: i64 = conn.query_row("SELECT COUNT(*) FROM invoices WHERE ABS(tax_amount) > 0.001 AND status != 'cancelled'", [], |r| r.get(0)).unwrap_or(0);
    let matched: i64 = conn.query_row("SELECT COUNT(DISTINCT group_id) FROM tax_match_results", [], |r| r.get(0)).unwrap_or(0);
    let total_tax_amount: f64 = conn.query_row("SELECT COALESCE(SUM(amount),0) FROM tax_entries", [], |r| r.get(0)).unwrap_or(0.0);
    let total_invoice_tax: f64 = conn.query_row(
        "SELECT COALESCE(SUM(tax_amount),0) FROM invoices WHERE ABS(tax_amount)>0.001 AND status!='cancelled'",
        [],
        |r| r.get(0),
    ).unwrap_or(0.0);
    let total_matched: f64 = conn.query_row(
        "SELECT COALESCE(SUM(amount),0) FROM tax_entries
         WHERE id IN (SELECT DISTINCT tax_entry_id FROM tax_match_results)",
        [],
        |r| r.get(0),
    ).unwrap_or(0.0);
    let matched_tax: i64 = conn.query_row(
        "SELECT COUNT(DISTINCT tax_entry_id) FROM tax_match_results", [], |r| r.get(0)
    ).unwrap_or(0);
    let matched_invoice: i64 = conn.query_row(
        "SELECT COUNT(DISTINCT invoice_id) FROM tax_match_results", [], |r| r.get(0)
    ).unwrap_or(0);
    let total = total_tax + invoices_with_tax;
    let match_rate = if total > 0 {
        ((matched_tax + matched_invoice) as f64 / total as f64 * 1000.0).round() / 10.0
    } else {
        0.0
    };
    Ok(TaxReconSummary {
        total_tax_entries: total_tax,
        total_invoices_with_tax: invoices_with_tax,
        matched_count: matched,
        match_rate,
        total_tax_amount,
        total_invoice_tax,
        total_matched_tax: total_matched,
        total_diff: (total_tax_amount - total_invoice_tax).abs(),
    })
}

// ─── Tax Matching Engine ──────────────────────────────

#[derive(Debug, Clone)]
struct TaxSourceRow {
    id: i64,
    source_batch: String,
    date: String,
    voucher_no: String,
    summary: String,
    amount: f64,
    counterparty: String,
}

#[derive(Debug, Clone)]
struct TaxInvoiceRow {
    id: i64,
    source_batch: String,
    date: String,
    invoice_no: String,
    counterparty: String,
    summary: String,
    project_name: String,
    tax_amount: f64,
}

#[derive(Debug, Clone)]
struct TaxMatchGroup {
    group_id: String,
    tax_ids: Vec<i64>,
    invoice_ids: Vec<i64>,
    match_type: String,
    confidence: f64,
    manual: bool,
}

fn amount_cents(value: f64) -> i64 {
    (value * 100.0).round() as i64
}

fn text_bigrams(value: &str) -> std::collections::HashSet<String> {
    let normalized: Vec<char> = compact_name(value)
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || ('\u{4e00}'..='\u{9fff}').contains(ch))
        .collect();
    let mut result = std::collections::HashSet::new();
    for pair in normalized.windows(2) {
        result.insert(pair.iter().collect());
    }
    result
}

fn text_similarity(left: &str, right: &str) -> f64 {
    let left_terms = text_bigrams(left);
    let right_terms = text_bigrams(right);
    if left_terms.is_empty() || right_terms.is_empty() {
        return 0.0;
    }
    let hits = left_terms.intersection(&right_terms).count() as f64;
    hits / left_terms.len().min(right_terms.len()) as f64
}

fn third_party_provider(text: &str) -> Option<&'static str> {
    [
        "拉卡拉", "环迅", "富友", "随行付", "收钱吧", "银联", "通联", "汇付",
        "易宝", "新生", "杉德", "支付宝", "微信支付",
    ]
    .into_iter()
    .find(|provider| text.contains(provider))
}

fn find_unique_exact_subset(
    candidates: &[(usize, i64)],
    target: i64,
    min_items: usize,
    max_items: usize,
) -> Option<Vec<usize>> {
    if target <= 0 || candidates.len() < min_items {
        return None;
    }
    let mut states: std::collections::HashMap<(i64, usize), Vec<Vec<usize>>> =
        std::collections::HashMap::new();
    states.insert((0, 0), vec![Vec::new()]);
    for (candidate_index, value) in candidates {
        if *value <= 0 || *value > target {
            continue;
        }
        let snapshot: Vec<((i64, usize), Vec<Vec<usize>>)> =
            states.iter().map(|(key, paths)| (*key, paths.clone())).collect();
        for ((sum, count), paths) in snapshot {
            if count >= max_items || sum + value > target {
                continue;
            }
            let entry = states.entry((sum + value, count + 1)).or_default();
            for path in paths {
                let mut next = path;
                next.push(*candidate_index);
                if !entry.contains(&next) {
                    entry.push(next);
                    if entry.len() > 2 {
                        entry.truncate(2);
                    }
                }
            }
        }
        if states.len() > 40_000 {
            break;
        }
    }
    let mut solutions = Vec::new();
    for count in min_items..=max_items {
        if let Some(paths) = states.get(&(target, count)) {
            for path in paths {
                if !solutions.contains(path) {
                    solutions.push(path.clone());
                    if solutions.len() > 1 {
                        return None;
                    }
                }
            }
        }
    }
    if solutions.len() == 1 { solutions.pop() } else { None }
}

fn push_tax_group(
    groups: &mut Vec<TaxMatchGroup>,
    used_tax: &mut std::collections::HashSet<i64>,
    used_invoices: &mut std::collections::HashSet<i64>,
    group_seq: &mut i64,
    tax_ids: Vec<i64>,
    invoice_ids: Vec<i64>,
    match_type: &str,
    confidence: f64,
) {
    let group_id = format!("T{:05}", *group_seq);
    *group_seq += 1;
    used_tax.extend(tax_ids.iter().copied());
    used_invoices.extend(invoice_ids.iter().copied());
    groups.push(TaxMatchGroup {
        group_id,
        tax_ids,
        invoice_ids,
        match_type: match_type.to_string(),
        confidence,
        manual: false,
    });
}

#[tauri::command]
pub fn run_tax_recon() -> Result<TaxReconResult, String> {
    init_db_once();
    let mut conn = get_conn()?;
    let mut te_stmt = conn
        .prepare("SELECT id, source_batch, date, voucher_no, summary, amount, counterparty FROM tax_entries ORDER BY date, id")
        .map_err(|e| format!("查询税额条目失败: {}", e))?;
    let tax_entries = te_stmt
        .query_map([], |row| {
            Ok(TaxSourceRow {
                id: row.get(0)?,
                source_batch: row.get(1)?,
                date: row.get(2)?,
                voucher_no: row.get(3)?,
                summary: row.get(4)?,
                amount: row.get(5)?,
                counterparty: row.get(6)?,
            })
        })
        .map_err(|e| format!("读取税额条目失败: {}", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("读取税额条目失败: {}", e))?;

    let mut inv_stmt = conn
        .prepare(
            "SELECT id, source_batch, date, invoice_no, counterparty, summary, project_name, tax_amount
             FROM invoices
             WHERE ABS(tax_amount)>0.001 AND status!='cancelled'
             ORDER BY date, id",
        )
        .map_err(|e| format!("查询发票税额失败: {}", e))?;
    let invoices = inv_stmt
        .query_map([], |row| {
            Ok(TaxInvoiceRow {
                id: row.get(0)?,
                source_batch: row.get(1)?,
                date: row.get(2)?,
                invoice_no: row.get(3)?,
                counterparty: row.get(4)?,
                summary: row.get(5)?,
                project_name: row.get(6)?,
                tax_amount: row.get(7)?,
            })
        })
        .map_err(|e| format!("读取发票税额失败: {}", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("读取发票税额失败: {}", e))?;

    let mut groups: Vec<TaxMatchGroup> = Vec::new();
    let mut used_te = std::collections::HashSet::new();
    let mut used_inv = std::collections::HashSet::new();
    let exclusions: std::collections::HashSet<(i64, i64)> = {
        let mut stmt = conn
            .prepare(
                "SELECT left_id, right_id FROM match_exclusions WHERE match_kind='tax'",
            )
            .map_err(|e| format!("查询税额排除关系失败: {}", e))?;
        let result = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|e| format!("读取税额排除关系失败: {}", e))?
            .collect::<Result<_, _>>()
            .map_err(|e| format!("读取税额排除关系失败: {}", e))?;
        result
    };
    {
        let mut stmt = conn
            .prepare(
                "SELECT group_id, tax_entry_id, invoice_id, match_type, confidence
                 FROM tax_match_results WHERE manual=1 ORDER BY group_id",
            )
            .map_err(|e| format!("查询人工税额核销失败: {}", e))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, f64>(4)?,
                ))
            })
            .map_err(|e| format!("读取人工税额核销失败: {}", e))?;
        let mut manual_groups: std::collections::BTreeMap<
            String,
            (Vec<i64>, Vec<i64>, String, f64),
        > = std::collections::BTreeMap::new();
        for row in rows {
            let (group_id, tax_id, invoice_id, match_type, confidence) =
                row.map_err(|e| format!("读取人工税额核销失败: {}", e))?;
            let group = manual_groups
                .entry(group_id)
                .or_insert_with(|| (Vec::new(), Vec::new(), match_type, confidence));
            if !group.0.contains(&tax_id) {
                group.0.push(tax_id);
            }
            if !group.1.contains(&invoice_id) {
                group.1.push(invoice_id);
            }
        }
        for (group_id, (tax_ids, invoice_ids, match_type, confidence)) in manual_groups {
            used_te.extend(tax_ids.iter().copied());
            used_inv.extend(invoice_ids.iter().copied());
            groups.push(TaxMatchGroup {
                group_id,
                tax_ids,
                invoice_ids,
                match_type,
                confidence,
                manual: true,
            });
        }
    }

    let mut group_seq = groups
        .iter()
        .filter_map(|group| group.group_id.strip_prefix('T')?.parse::<i64>().ok())
        .max()
        .unwrap_or(0)
        + 1;

    // Exact one-to-one matches. Duplicate amounts require a clear text winner.
    for tax in &tax_entries {
        if used_te.contains(&tax.id) {
            continue;
        }
        let mut candidates: Vec<(&TaxInvoiceRow, f64)> = invoices
            .iter()
            .filter(|invoice| {
                let date_distance = days_between(&tax.date, &invoice.date);
                let similarity = text_similarity(
                    &format!("{} {}", tax.counterparty, tax.summary),
                    &format!(
                        "{} {} {}",
                        invoice.counterparty, invoice.project_name, invoice.summary
                    ),
                );
                !used_inv.contains(&invoice.id)
                    && amount_cents(invoice.tax_amount) == amount_cents(tax.amount)
                    && !exclusions.contains(&(tax.id, invoice.id))
                    && date_distance <= 62
                    && (date_distance <= 31 || similarity >= 0.08)
            })
            .map(|invoice| {
                let tax_text = format!("{} {}", tax.counterparty, tax.summary);
                let invoice_text = format!(
                    "{} {} {}",
                    invoice.counterparty, invoice.project_name, invoice.summary
                );
                (invoice, text_similarity(&tax_text, &invoice_text))
            })
            .collect();
        candidates.sort_by(|left, right| {
            right
                .1
                .partial_cmp(&left.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| days_between(&tax.date, &left.0.date).cmp(&days_between(&tax.date, &right.0.date)))
        });
        let selected = if candidates.len() == 1 {
            Some(candidates[0].0)
        } else if candidates.len() > 1
            && candidates[0].1 >= 0.15
            && candidates[0].1 > candidates[1].1 + 0.08
        {
            Some(candidates[0].0)
        } else {
            None
        };
        if let Some(invoice) = selected {
            let match_type = if days_between(&tax.date, &invoice.date) <= 31 {
                "精确匹配"
            } else {
                "跨期精确匹配"
            };
            push_tax_group(
                &mut groups,
                &mut used_te,
                &mut used_inv,
                &mut group_seq,
                vec![tax.id],
                vec![invoice.id],
                match_type,
                1.0,
            );
        }
    }

    // Multiple invoices to one U8 entry. First try complete customer/project groups,
    // then a unique exact subset. Ambiguous subsets remain unmatched for review.
    for tax in &tax_entries {
        if used_te.contains(&tax.id) {
            continue;
        }
        let tax_cents = amount_cents(tax.amount);
        let tax_text = format!("{} {}", tax.counterparty, tax.summary);
        let mut grouped: std::collections::HashMap<String, Vec<&TaxInvoiceRow>> =
            std::collections::HashMap::new();
        for invoice in &invoices {
            if used_inv.contains(&invoice.id)
                || amount_cents(invoice.tax_amount).signum() != tax_cents.signum()
                || days_between(&tax.date, &invoice.date) > 62
            {
                continue;
            }
            let key = format!(
                "{}|{}",
                compact_name(&invoice.counterparty),
                compact_name(&invoice.project_name)
            );
            grouped.entry(key).or_default().push(invoice);
        }
        let exact_groups: Vec<Vec<&TaxInvoiceRow>> = grouped
            .into_values()
            .filter(|items| {
                items.len() >= 2
                    && items
                        .iter()
                        .all(|invoice| !exclusions.contains(&(tax.id, invoice.id)))
                    && items.iter().map(|item| amount_cents(item.tax_amount)).sum::<i64>()
                        == tax_cents
                    && text_similarity(
                        &tax_text,
                        &items
                            .iter()
                            .map(|item| format!("{} {} {}", item.counterparty, item.project_name, item.summary))
                            .collect::<Vec<_>>()
                            .join(" "),
                    ) >= 0.04
            })
            .collect();
        if exact_groups.len() == 1 {
            push_tax_group(
                &mut groups,
                &mut used_te,
                &mut used_inv,
                &mut group_seq,
                vec![tax.id],
                exact_groups[0].iter().map(|invoice| invoice.id).collect(),
                "多张发票合并核销",
                0.95,
            );
            continue;
        }

        let mut candidates: Vec<(usize, i64, f64)> = invoices
            .iter()
            .enumerate()
            .filter(|(_, invoice)| {
                !used_inv.contains(&invoice.id)
                    && !exclusions.contains(&(tax.id, invoice.id))
                    && amount_cents(invoice.tax_amount).signum() == tax_cents.signum()
                    && amount_cents(invoice.tax_amount).abs() <= tax_cents.abs()
                    && days_between(&tax.date, &invoice.date) <= 62
            })
            .map(|(index, invoice)| {
                let invoice_text = format!(
                    "{} {} {}",
                    invoice.counterparty, invoice.project_name, invoice.summary
                );
                (
                    index,
                    amount_cents(invoice.tax_amount).abs(),
                    text_similarity(&tax_text, &invoice_text),
                )
            })
            .filter(|(_, _, score)| *score >= 0.03)
            .collect();
        candidates.sort_by(|left, right| {
            right.2.partial_cmp(&left.2).unwrap_or(std::cmp::Ordering::Equal)
        });
        candidates.truncate(24);
        let subset_input = candidates
            .iter()
            .map(|(index, cents, _)| (*index, *cents))
            .collect::<Vec<_>>();
        if let Some(indices) =
            find_unique_exact_subset(&subset_input, tax_cents.abs(), 2, 10)
        {
            push_tax_group(
                &mut groups,
                &mut used_te,
                &mut used_inv,
                &mut group_seq,
                vec![tax.id],
                indices.iter().map(|index| invoices[*index].id).collect(),
                "多张发票合并核销",
                0.9,
            );
        }
    }

    // One invoice to multiple U8 entries. This is tax-only combination matching;
    // bank receipt reconciliation intentionally does not split one invoice.
    for invoice in &invoices {
        if used_inv.contains(&invoice.id) {
            continue;
        }
        let invoice_cents = amount_cents(invoice.tax_amount);
        let invoice_text = format!(
            "{} {} {}",
            invoice.counterparty, invoice.project_name, invoice.summary
        );
        let mut candidates: Vec<(usize, i64, f64)> = tax_entries
            .iter()
            .enumerate()
            .filter(|(_, tax)| {
                !used_te.contains(&tax.id)
                    && !exclusions.contains(&(tax.id, invoice.id))
                    && amount_cents(tax.amount).signum() == invoice_cents.signum()
                    && amount_cents(tax.amount).abs() <= invoice_cents.abs()
                    && days_between(&tax.date, &invoice.date) <= 62
            })
            .map(|(index, tax)| {
                (
                    index,
                    amount_cents(tax.amount).abs(),
                    text_similarity(
                        &invoice_text,
                        &format!("{} {}", tax.counterparty, tax.summary),
                    ),
                )
            })
            .filter(|(_, _, score)| *score >= 0.03)
            .collect();
        candidates.sort_by(|left, right| {
            right.2.partial_cmp(&left.2).unwrap_or(std::cmp::Ordering::Equal)
        });
        candidates.truncate(24);
        let subset_input = candidates
            .iter()
            .map(|(index, cents, _)| (*index, *cents))
            .collect::<Vec<_>>();
        if let Some(indices) =
            find_unique_exact_subset(&subset_input, invoice_cents.abs(), 2, 10)
        {
            push_tax_group(
                &mut groups,
                &mut used_te,
                &mut used_inv,
                &mut group_seq,
                indices.iter().map(|index| tax_entries[*index].id).collect(),
                vec![invoice.id],
                "一张发票对应多笔账务税额",
                0.9,
            );
        }
    }

    drop(te_stmt);
    drop(inv_stmt);
    let tx = conn.transaction().map_err(|e| format!("开始税额核销事务失败: {}", e))?;
    tx.execute_batch(
        "DELETE FROM tax_match_results WHERE manual=0;
         UPDATE tax_entries SET matched=0;",
    )
        .map_err(|e| format!("重置税额核销结果失败: {}", e))?;
    let mut ins_stmt = tx.prepare(
        "INSERT INTO tax_match_results
         (group_id, tax_entry_id, invoice_id, match_type, confidence, manual, diff)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
    )
        .map_err(|e| format!("准备插入税务匹配失败: {}", e))?;
    for group in &groups {
        if group.manual {
            continue;
        }
        let tax_total: f64 = tax_entries
            .iter()
            .filter(|item| group.tax_ids.contains(&item.id))
            .map(|item| item.amount)
            .sum();
        let invoice_total: f64 = invoices
            .iter()
            .filter(|item| group.invoice_ids.contains(&item.id))
            .map(|item| item.tax_amount)
            .sum();
        let diff = (tax_total - invoice_total).abs();
        for tax_id in &group.tax_ids {
            for invoice_id in &group.invoice_ids {
                ins_stmt.execute(rusqlite::params![
                    group.group_id,
                    tax_id,
                    invoice_id,
                    group.match_type,
                    group.confidence,
                    0,
                    diff,
                ])
                .map_err(|e| format!("保存税务匹配失败: {}", e))?;
            }
        }
    }
    drop(ins_stmt);
    for te_id in &used_te {
        tx.execute("UPDATE tax_entries SET matched=1 WHERE id=?1", rusqlite::params![te_id])
            .map_err(|e| format!("更新税额核销状态失败: {}", e))?;
    }
    tx.commit().map_err(|e| format!("提交税额核销结果失败: {}", e))?;

    let unmatched_tax: Vec<TaxEntry> = tax_entries
        .iter()
        .filter(|item| !used_te.contains(&item.id))
        .map(|item| TaxEntry {
            id: Some(item.id),
            source_batch: item.source_batch.clone(),
            date: item.date.clone(),
            voucher_no: item.voucher_no.clone(),
            summary: item.summary.clone(),
            amount: item.amount,
            counterparty: item.counterparty.clone(),
            matched: false,
        })
        .collect();
    let unmatched_inv: Vec<Invoice> = invoices
        .iter()
        .filter(|item| !used_inv.contains(&item.id))
        .map(|item| Invoice {
            id: Some(item.id),
            source_batch: item.source_batch.clone(),
            date: item.date.clone(),
            invoice_no: item.invoice_no.clone(),
            counterparty: item.counterparty.clone(),
            summary: item.summary.clone(),
            project_name: item.project_name.clone(),
            project_confirmed: false,
            amount: 0.0,
            tax_amount: item.tax_amount,
            paid_amount: 0.0,
            direction: "in".into(),
            category: String::new(),
            status: "unpaid".into(),
            matched: false,
        })
        .collect();

    let matches = get_tax_match_results()?;
    let total_inv_tax = invoices.len() as i64;
    let total_entries = tax_entries.len() as i64;
    let matched_count = groups.len() as i64;
    let total_tax_amount: f64 = tax_entries.iter().map(|item| item.amount).sum();
    let total_invoice_tax: f64 = invoices.iter().map(|item| item.tax_amount).sum();
    let total_matched_tax: f64 = tax_entries
        .iter()
        .filter(|item| used_te.contains(&item.id))
        .map(|item| item.amount)
        .sum();
    let total = total_entries + total_inv_tax;
    let match_rate = if total > 0 {
        ((used_te.len() + used_inv.len()) as f64 / total as f64 * 1000.0).round() / 10.0
    } else {
        0.0
    };

    Ok(TaxReconResult {
        matches,
        unmatched_tax,
        unmatched_invoices: unmatched_inv,
        summary: TaxReconSummary {
            total_tax_entries: total_entries,
            total_invoices_with_tax: total_inv_tax,
            matched_count,
            match_rate,
            total_tax_amount,
            total_invoice_tax,
            total_matched_tax,
            total_diff: (total_tax_amount - total_invoice_tax).abs(),
        },
    })
}

fn manual_group_id(prefix: &str) -> String {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    format!("{}{}", prefix, millis)
}

fn refresh_tax_match_flags(conn: &rusqlite::Connection) -> Result<(), String> {
    conn.execute_batch(
        "UPDATE tax_entries
         SET matched=CASE
             WHEN id IN (SELECT DISTINCT tax_entry_id FROM tax_match_results) THEN 1
             ELSE 0
         END;",
    )
    .map_err(|e| format!("刷新税额核销状态失败: {}", e))
}

#[tauri::command]
pub fn save_manual_tax_match(
    tax_entry_ids: Vec<i64>,
    invoice_ids: Vec<i64>,
) -> Result<String, String> {
    if tax_entry_ids.is_empty() || invoice_ids.is_empty() {
        return Err("请至少选择一条账务税额和一张发票".into());
    }
    init_db_once();
    let mut conn = get_conn()?;
    let tx = conn
        .transaction()
        .map_err(|e| format!("开始人工税额核销事务失败: {}", e))?;
    let tax_total: i64 = tax_entry_ids
        .iter()
        .map(|id| {
            tx.query_row(
                "SELECT amount FROM tax_entries WHERE id=?1",
                rusqlite::params![id],
                |row| row.get::<_, f64>(0),
            )
            .map(amount_cents)
            .map_err(|e| format!("未找到所选账务税额 {}: {}", id, e))
        })
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .sum();
    let invoice_total: i64 = invoice_ids
        .iter()
        .map(|id| {
            tx.query_row(
                "SELECT tax_amount FROM invoices
                 WHERE id=?1 AND status!='cancelled' AND ABS(tax_amount)>0.001",
                rusqlite::params![id],
                |row| row.get::<_, f64>(0),
            )
            .map(amount_cents)
            .map_err(|e| format!("未找到所选发票税额 {}: {}", id, e))
        })
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .sum();
    if tax_total != invoice_total {
        return Err(format!(
            "人工核销两侧税额不一致：账务 {:.2}，发票 {:.2}",
            tax_total as f64 / 100.0,
            invoice_total as f64 / 100.0
        ));
    }
    for tax_id in &tax_entry_ids {
        let manual_count: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM tax_match_results
                 WHERE tax_entry_id=?1 AND manual=1",
                rusqlite::params![tax_id],
                |row| row.get(0),
            )
            .unwrap_or(0);
        if manual_count > 0 {
            return Err(format!("账务税额 {} 已被人工锁定", tax_id));
        }
        tx.execute(
            "DELETE FROM tax_match_results WHERE tax_entry_id=?1 AND manual=0",
            rusqlite::params![tax_id],
        )
        .map_err(|e| format!("清理自动税额匹配失败: {}", e))?;
    }
    for invoice_id in &invoice_ids {
        let manual_count: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM tax_match_results
                 WHERE invoice_id=?1 AND manual=1",
                rusqlite::params![invoice_id],
                |row| row.get(0),
            )
            .unwrap_or(0);
        if manual_count > 0 {
            return Err(format!("发票 {} 已被人工税额核销锁定", invoice_id));
        }
        tx.execute(
            "DELETE FROM tax_match_results WHERE invoice_id=?1 AND manual=0",
            rusqlite::params![invoice_id],
        )
        .map_err(|e| format!("清理自动税额匹配失败: {}", e))?;
    }
    let group_id = manual_group_id("TM");
    for tax_id in &tax_entry_ids {
        for invoice_id in &invoice_ids {
            tx.execute(
                "INSERT INTO tax_match_results
                 (group_id, tax_entry_id, invoice_id, match_type, confidence, manual, diff)
                 VALUES (?1,?2,?3,'人工确认',1.0,1,0)",
                rusqlite::params![group_id, tax_id, invoice_id],
            )
            .map_err(|e| format!("保存人工税额核销失败: {}", e))?;
        }
    }
    refresh_tax_match_flags(&tx)?;
    tx.commit()
        .map_err(|e| format!("提交人工税额核销失败: {}", e))?;
    Ok(group_id)
}

#[tauri::command]
pub fn remove_tax_match_group(group_id: String, reject_auto: bool) -> Result<(), String> {
    init_db_once();
    let mut conn = get_conn()?;
    let tx = conn
        .transaction()
        .map_err(|e| format!("开始撤销税额核销事务失败: {}", e))?;
    if reject_auto {
        let mut stmt = tx
            .prepare(
                "SELECT tax_entry_id, invoice_id
                 FROM tax_match_results WHERE group_id=?1",
            )
            .map_err(|e| format!("查询待驳回税额匹配失败: {}", e))?;
        let pairs = stmt
            .query_map(rusqlite::params![group_id], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(|e| format!("读取待驳回税额匹配失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("读取待驳回税额匹配失败: {}", e))?;
        drop(stmt);
        for (tax_id, invoice_id) in pairs {
            tx.execute(
                "INSERT OR IGNORE INTO match_exclusions(match_kind,left_id,right_id)
                 VALUES('tax',?1,?2)",
                rusqlite::params![tax_id, invoice_id],
            )
            .map_err(|e| format!("保存税额排除关系失败: {}", e))?;
        }
    }
    tx.execute(
        "DELETE FROM tax_match_results WHERE group_id=?1",
        rusqlite::params![group_id],
    )
    .map_err(|e| format!("删除税额核销组失败: {}", e))?;
    refresh_tax_match_flags(&tx)?;
    tx.commit().map_err(|e| format!("提交撤销税额核销失败: {}", e))
}

#[tauri::command]
pub fn confirm_tax_match_group(group_id: String) -> Result<(), String> {
    init_db_once();
    let conn = get_conn()?;
    let updated = conn
        .execute(
            "UPDATE tax_match_results
             SET manual=1, match_type='人工确认'
             WHERE group_id=?1",
            rusqlite::params![group_id],
        )
        .map_err(|e| format!("锁定税额核销组失败: {}", e))?;
    if updated == 0 {
        return Err("未找到待锁定的税额核销组".into());
    }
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

/// 增强词元：从文本中提取实体名称并归一化后加入匹配词元池
fn augment_tokens_with_entities(text: &str, entity_db: &crate::reconciliation::EntityDB) -> Vec<String> {
    let mut extra = Vec::new();
    let entities = crate::reconciliation::extract_entity_names(text);
    for (raw_name, _entity_type) in &entities {
        let normalized = crate::reconciliation::normalize_entity(raw_name, entity_db);
        if !normalized.is_empty() {
            // 归一化后的实体名作为扩展词元
            extra.push(normalized);
        }
    }
    extra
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
    let mut conn = get_conn()?;
    let mut inv_stmt = conn
        .prepare(
            "SELECT id, date, invoice_no, counterparty, summary, project_name, amount, direction
             FROM invoices WHERE status!='cancelled' ORDER BY date, id",
        )
        .map_err(|e| format!("查询发票失败: {}", e))?;
    let invoices = inv_stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, f64>(6)?,
                row.get::<_, String>(7)?,
            ))
        })
        .map_err(|e| format!("读取发票失败: {}", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("读取发票失败: {}", e))?;

    let mut txn_stmt = conn
        .prepare(
            "SELECT id, date, amount, direction, counterparty, summary
             FROM bank_transactions WHERE direction='in' ORDER BY date, id",
        )
        .map_err(|e| format!("查询银行交易失败: {}", e))?;
    let bank_txns = txn_stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, f64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
            ))
        })
        .map_err(|e| format!("读取银行交易失败: {}", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("读取银行交易失败: {}", e))?;
    drop(inv_stmt);
    drop(txn_stmt);

    let exclusions: std::collections::HashSet<(i64, i64)> = {
        let mut stmt = conn
            .prepare(
                "SELECT left_id, right_id FROM match_exclusions WHERE match_kind='bank'",
            )
            .map_err(|e| format!("查询银行排除关系失败: {}", e))?;
        let result = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|e| format!("读取银行排除关系失败: {}", e))?
            .collect::<Result<_, _>>()
            .map_err(|e| format!("读取银行排除关系失败: {}", e))?;
        result
    };
    let mut matched_results: Vec<MatchResult> = {
        let mut stmt = conn
            .prepare(
                "SELECT mr.id, mr.invoice_id, mr.bank_txn_id, i.date, b.date,
                        i.invoice_no, i.summary, b.summary, b.counterparty,
                        i.amount, mr.diff, mr.match_type, mr.confidence
                 FROM match_results mr
                 JOIN invoices i ON i.id=mr.invoice_id
                 JOIN bank_transactions b ON b.id=mr.bank_txn_id
                 WHERE mr.manual=1
                 ORDER BY mr.id",
            )
            .map_err(|e| format!("查询人工到账匹配失败: {}", e))?;
        let result = stmt.query_map([], |row| {
            Ok(MatchResult {
                id: row.get(0)?,
                invoice_id: row.get(1)?,
                bank_txn_id: row.get(2)?,
                invoice_date: row.get(3)?,
                bank_date: row.get(4)?,
                invoice_no: row.get(5)?,
                invoice_summary: row.get(6)?,
                bank_summary: row.get(7)?,
                counterparty: row.get(8)?,
                amount: row.get(9)?,
                diff: row.get(10)?,
                match_type: row.get(11)?,
                confidence: row.get(12)?,
                manual: true,
            })
        })
        .map_err(|e| format!("读取人工到账匹配失败: {}", e))?
        .collect::<Result<_, _>>()
        .map_err(|e| format!("读取人工到账匹配失败: {}", e))?;
        result
    };
    let mut used_invoices = std::collections::HashSet::new();
    let mut used_bank = std::collections::HashSet::new();
    used_invoices.extend(matched_results.iter().map(|result| result.invoice_id));
    used_bank.extend(matched_results.iter().map(|result| result.bank_txn_id));
    let mut red_pairs = Vec::new();

    // Red invoices offset positive invoices without consuming bank transactions.
    for red in invoices.iter().filter(|invoice| invoice.7 == "out") {
        if used_invoices.contains(&red.0) {
            continue;
        }
        let candidates: Vec<_> = invoices
            .iter()
            .filter(|invoice| {
                invoice.7 == "in"
                    && !used_invoices.contains(&invoice.0)
                    && amount_cents(invoice.6) == amount_cents(red.6)
                    && days_between(&invoice.1, &red.1) <= 120
                    && text_similarity(
                        &format!("{} {} {}", red.3, red.5, red.4),
                        &format!("{} {} {}", invoice.3, invoice.5, invoice.4),
                    ) >= 0.08
            })
            .collect();
        if candidates.len() == 1 {
            red_pairs.push((red.0, candidates[0].0));
            used_invoices.insert(red.0);
            used_invoices.insert(candidates[0].0);
        }
    }

    // One invoice to one bank transaction. Exact cents are preferred; small
    // tolerance is allowed only when text evidence clearly identifies the row.
    for invoice in &invoices {
        if invoice.7 != "in" || used_invoices.contains(&invoice.0) {
            continue;
        }
        let invoice_text = format!("{} {} {}", invoice.3, invoice.5, invoice.4);
        let mut candidates: Vec<_> = bank_txns
            .iter()
            .filter(|bank| {
                bank.3 == invoice.7
                    && !used_bank.contains(&bank.0)
                    && !exclusions.contains(&(invoice.0, bank.0))
                    && (invoice.6 - bank.2).abs() <= 0.5
                    && days_between(&invoice.1, &bank.1) <= 31
            })
            .map(|bank| {
                (
                    bank,
                    text_similarity(&invoice_text, &format!("{} {}", bank.4, bank.5)),
                )
            })
            .collect();
        candidates.sort_by(|left, right| {
            let left_exact = (invoice.6 - left.0.2).abs() <= 0.01;
            let right_exact = (invoice.6 - right.0.2).abs() <= 0.01;
            right_exact
                .cmp(&left_exact)
                .then_with(|| right.1.partial_cmp(&left.1).unwrap_or(std::cmp::Ordering::Equal))
                .then_with(|| days_between(&invoice.1, &left.0.1).cmp(&days_between(&invoice.1, &right.0.1)))
        });
        let selected = if candidates.len() == 1
            && ((invoice.6 - candidates[0].0.2).abs() <= 0.01 || candidates[0].1 >= 0.12)
        {
            Some(candidates[0])
        } else if candidates.len() > 1
            && candidates[0].1 >= 0.12
            && candidates[0].1 > candidates[1].1 + 0.08
        {
            Some(candidates[0])
        } else {
            None
        };
        if let Some((bank, score)) = selected {
            let diff = (invoice.6 - bank.2).abs();
            matched_results.push(MatchResult {
                id: 0,
                invoice_id: invoice.0,
                bank_txn_id: bank.0,
                invoice_date: invoice.1.clone(),
                bank_date: bank.1.clone(),
                invoice_no: invoice.2.clone(),
                invoice_summary: invoice.4.clone(),
                bank_summary: bank.5.clone(),
                counterparty: bank.4.clone(),
                amount: invoice.6,
                diff,
                match_type: if diff <= 0.01 { "精确匹配".into() } else { "容差匹配".into() },
                confidence: if diff <= 0.01 { 1.0 } else { 0.85 + score.min(0.1) },
                manual: false,
            });
            used_invoices.insert(invoice.0);
            used_bank.insert(bank.0);
        }
    }

    // Unique exact amounts are safe even when text is sparse.
    for invoice in &invoices {
        if invoice.7 != "in" || used_invoices.contains(&invoice.0) {
            continue;
        }
        let invoice_text = format!("{} {} {}", invoice.3, invoice.5, invoice.4);
        let candidates: Vec<_> = bank_txns
            .iter()
            .filter(|bank| {
                let date_distance = days_between(&invoice.1, &bank.1);
                bank.3 == invoice.7
                    && !used_bank.contains(&bank.0)
                    && !exclusions.contains(&(invoice.0, bank.0))
                    && amount_cents(bank.2) == amount_cents(invoice.6)
                    && date_distance <= 62
                    && (date_distance <= 31
                        || text_similarity(
                            &invoice_text,
                            &format!("{} {}", bank.4, bank.5),
                        ) >= 0.08)
            })
            .collect();
        let same_invoice_amount_count = invoices
            .iter()
            .filter(|other| {
                other.7 == invoice.7
                    && !used_invoices.contains(&other.0)
                    && amount_cents(other.6) == amount_cents(invoice.6)
            })
            .count();
        if candidates.len() == 1 && same_invoice_amount_count == 1 {
            let bank = candidates[0];
            matched_results.push(MatchResult {
                id: 0,
                invoice_id: invoice.0,
                bank_txn_id: bank.0,
                invoice_date: invoice.1.clone(),
                bank_date: bank.1.clone(),
                invoice_no: invoice.2.clone(),
                invoice_summary: invoice.4.clone(),
                bank_summary: bank.5.clone(),
                counterparty: bank.4.clone(),
                amount: invoice.6,
                diff: 0.0,
                match_type: "唯一金额匹配".into(),
                confidence: 0.8,
                manual: false,
            });
            used_invoices.insert(invoice.0);
            used_bank.insert(bank.0);
        }
    }

    // Multiple invoices to one bank receipt. A subset is accepted only when the
    // exact-cent solution is unique among text-related candidates.
    for bank in &bank_txns {
        if bank.3 != "in" || used_bank.contains(&bank.0) {
            continue;
        }
        let bank_text = format!("{} {}", bank.4, bank.5);
        if third_party_provider(&bank_text).is_some() {
            continue;
        }
        let mut candidates: Vec<(usize, i64, f64)> = invoices
            .iter()
            .enumerate()
            .filter(|(_, invoice)| {
                invoice.7 == bank.3
                    && !used_invoices.contains(&invoice.0)
                    && !exclusions.contains(&(invoice.0, bank.0))
                    && amount_cents(invoice.6) <= amount_cents(bank.2)
                    && days_between(&invoice.1, &bank.1) <= 62
            })
            .map(|(index, invoice)| {
                (
                    index,
                    amount_cents(invoice.6),
                    text_similarity(
                        &bank_text,
                        &format!("{} {} {}", invoice.3, invoice.5, invoice.4),
                    ),
                )
            })
            .filter(|(_, _, score)| *score >= 0.03)
            .collect();
        candidates.sort_by(|left, right| {
            right.2.partial_cmp(&left.2).unwrap_or(std::cmp::Ordering::Equal)
        });
        candidates.truncate(24);
        let subset_input = candidates
            .iter()
            .map(|(index, cents, _)| (*index, *cents))
            .collect::<Vec<_>>();
        if let Some(indices) =
            find_unique_exact_subset(&subset_input, amount_cents(bank.2), 2, 10)
        {
            for index in &indices {
                let invoice = &invoices[*index];
                matched_results.push(MatchResult {
                    id: 0,
                    invoice_id: invoice.0,
                    bank_txn_id: bank.0,
                    invoice_date: invoice.1.clone(),
                    bank_date: bank.1.clone(),
                    invoice_no: invoice.2.clone(),
                    invoice_summary: invoice.4.clone(),
                    bank_summary: bank.5.clone(),
                    counterparty: bank.4.clone(),
                    amount: invoice.6,
                    diff: 0.0,
                    match_type: format!("合并匹配({}合1)", indices.len()),
                    confidence: 0.9,
                    manual: false,
                });
                used_invoices.insert(invoice.0);
            }
            used_bank.insert(bank.0);
        }
    }

    let tx = conn.transaction().map_err(|e| format!("开始对账事务失败: {}", e))?;
    tx.execute_batch(
        "DELETE FROM match_results WHERE manual=0;
         DELETE FROM red_match_results;
         UPDATE invoices
         SET matched=0, paid_amount=0,
             status=CASE WHEN status='cancelled' THEN status ELSE 'unpaid' END;
         UPDATE bank_transactions SET matched=0;",
    )
    .map_err(|e| format!("重置对账结果失败: {}", e))?;
    let mut insert_stmt = tx
        .prepare(
            "INSERT INTO match_results
             (invoice_id, bank_txn_id, match_type, confidence, manual, diff)
             VALUES (?1, ?2, ?3, ?4, 0, ?5)",
        )
        .map_err(|e| format!("准备保存匹配结果失败: {}", e))?;
    for result in &matched_results {
        if result.manual {
            continue;
        }
        insert_stmt
            .execute(rusqlite::params![
                result.invoice_id,
                result.bank_txn_id,
                result.match_type,
                result.confidence,
                result.diff,
            ])
            .map_err(|e| format!("保存匹配结果失败: {}", e))?;
    }
    drop(insert_stmt);
    for (red_id, positive_id) in &red_pairs {
        tx.execute(
            "INSERT INTO red_match_results
             (positive_invoice_id, red_invoice_id, match_type)
             VALUES (?1,?2,'红冲核销')",
            rusqlite::params![positive_id, red_id],
        )
        .map_err(|e| format!("保存红冲核销结果失败: {}", e))?;
        for invoice_id in [red_id, positive_id] {
            tx.execute(
                "UPDATE invoices SET matched=1, paid_amount=amount, status='paid' WHERE id=?1",
                rusqlite::params![invoice_id],
            )
            .map_err(|e| format!("更新红冲核销状态失败: {}", e))?;
        }
    }
    for invoice_id in matched_results.iter().map(|result| result.invoice_id) {
        tx.execute(
            "UPDATE invoices SET matched=1, paid_amount=amount, status='paid' WHERE id=?1",
            rusqlite::params![invoice_id],
        )
        .map_err(|e| format!("更新发票到账状态失败: {}", e))?;
    }
    for bank_id in &used_bank {
        tx.execute(
            "UPDATE bank_transactions SET matched=1 WHERE id=?1",
            rusqlite::params![bank_id],
        )
        .map_err(|e| format!("更新银行流水匹配状态失败: {}", e))?;
    }
    tx.commit().map_err(|e| format!("提交对账结果失败: {}", e))?;

    let total_invoices = invoices.len() as i64;
    let total_bank_txns = bank_txns.len() as i64;
    let matched_inv_count = used_invoices.len() as i64;
    let matched_bank_count = used_bank.len() as i64;
    let total_invoice_amount: f64 = invoices
        .iter()
        .map(|invoice| if invoice.7 == "out" { -invoice.6 } else { invoice.6 })
        .sum();
    let total_matched_amount: f64 = matched_results.iter().map(|result| result.amount).sum();
    let total = total_invoices + total_bank_txns;
    let summary = ReconSummary {
        total_invoices,
        total_bank_txns,
        matched_count: matched_results.len() as i64,
        unmatched_invoice_count: total_invoices - matched_inv_count,
        unmatched_bank_count: total_bank_txns - matched_bank_count,
        match_rate: if total > 0 {
            ((matched_inv_count + matched_bank_count) as f64 / total as f64 * 1000.0).round() / 10.0
        } else {
            0.0
        },
        invoice_match_rate: if total_invoices > 0 {
            (matched_inv_count as f64 / total_invoices as f64 * 1000.0).round() / 10.0
        } else {
            0.0
        },
        bank_match_rate: if total_bank_txns > 0 {
            (matched_bank_count as f64 / total_bank_txns as f64 * 1000.0).round() / 10.0
        } else {
            0.0
        },
        total_invoice_amount,
        total_matched_amount,
    };

    Ok(ReconResultData {
        matches: matched_results,
        red_matches: get_red_match_results()?,
        summary,
    })
}

#[tauri::command]
pub fn get_match_results() -> Result<Vec<MatchResult>, String> {
    init_db_once();
    let conn = get_conn()?;
    let mut stmt = conn
        .prepare(
            "SELECT mr.id, mr.invoice_id, mr.bank_txn_id, i.date, b.date, i.invoice_no,
                    i.summary, b.summary, b.counterparty, i.amount, mr.diff,
                    mr.match_type, mr.confidence, mr.manual
             FROM match_results mr
             JOIN invoices i ON i.id = mr.invoice_id
             JOIN bank_transactions b ON b.id = mr.bank_txn_id
             ORDER BY i.date DESC",
        )
        .map_err(|e| format!("查询匹配结果失败: {}", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(MatchResult {
                id: row.get(0)?,
                invoice_id: row.get(1)?,
                bank_txn_id: row.get(2)?,
                invoice_date: row.get(3)?,
                bank_date: row.get(4)?,
                invoice_no: row.get(5)?,
                invoice_summary: row.get(6)?,
                bank_summary: row.get(7)?,
                counterparty: row.get(8)?,
                amount: row.get(9)?,
                diff: row.get(10)?,
                match_type: row.get(11)?,
                confidence: row.get(12)?,
                manual: row.get::<_, i32>(13)? != 0,
            })
        })
        .map_err(|e| format!("读取匹配结果失败: {}", e))?;
    let mut results = Vec::new();
    for r in rows {
        results.push(r.map_err(|e| format!("读取行失败: {}", e))?);
    }
    Ok(results)
}

#[tauri::command]
pub fn get_red_match_results() -> Result<Vec<RedMatchResult>, String> {
    init_db_once();
    let conn = get_conn()?;
    let mut stmt = conn
        .prepare(
            "SELECT r.id, r.positive_invoice_id, r.red_invoice_id,
                    p.invoice_no, n.invoice_no, p.counterparty, p.project_name,
                    p.amount, r.match_type
             FROM red_match_results r
             JOIN invoices p ON p.id=r.positive_invoice_id
             JOIN invoices n ON n.id=r.red_invoice_id
             ORDER BY p.date DESC, r.id DESC",
        )
        .map_err(|e| format!("查询红冲核销结果失败: {}", e))?;
    let results = stmt.query_map([], |row| {
        Ok(RedMatchResult {
            id: row.get(0)?,
            positive_invoice_id: row.get(1)?,
            red_invoice_id: row.get(2)?,
            positive_invoice_no: row.get(3)?,
            red_invoice_no: row.get(4)?,
            counterparty: row.get(5)?,
            project_name: row.get(6)?,
            amount: row.get(7)?,
            match_type: row.get(8)?,
        })
    })
    .map_err(|e| format!("读取红冲核销结果失败: {}", e))?
    .collect::<Result<Vec<_>, _>>()
    .map_err(|e| format!("读取红冲核销结果失败: {}", e))?;
    Ok(results)
}

fn refresh_bank_match_flags(conn: &rusqlite::Connection) -> Result<(), String> {
    conn.execute_batch(
        "UPDATE invoices
         SET matched=CASE
               WHEN id IN (SELECT invoice_id FROM match_results)
                 OR id IN (SELECT positive_invoice_id FROM red_match_results)
                 OR id IN (SELECT red_invoice_id FROM red_match_results)
               THEN 1 ELSE 0 END,
             paid_amount=CASE
               WHEN id IN (SELECT invoice_id FROM match_results)
                 OR id IN (SELECT positive_invoice_id FROM red_match_results)
                 OR id IN (SELECT red_invoice_id FROM red_match_results)
               THEN amount ELSE 0 END,
             status=CASE
               WHEN status='cancelled' THEN status
               WHEN id IN (SELECT invoice_id FROM match_results)
                 OR id IN (SELECT positive_invoice_id FROM red_match_results)
                 OR id IN (SELECT red_invoice_id FROM red_match_results)
               THEN 'paid' ELSE 'unpaid' END;
         UPDATE bank_transactions
         SET matched=CASE
             WHEN id IN (SELECT bank_txn_id FROM match_results) THEN 1
             ELSE 0 END;",
    )
    .map_err(|e| format!("刷新到账匹配状态失败: {}", e))
}

#[tauri::command]
pub fn save_manual_bank_match(
    invoice_ids: Vec<i64>,
    bank_txn_id: i64,
) -> Result<(), String> {
    if invoice_ids.is_empty() {
        return Err("请至少选择一张未到账发票".into());
    }
    init_db_once();
    let mut conn = get_conn()?;
    let tx = conn
        .transaction()
        .map_err(|e| format!("开始人工到账匹配事务失败: {}", e))?;
    let bank_amount = tx
        .query_row(
            "SELECT amount FROM bank_transactions WHERE id=?1 AND direction='in'",
            rusqlite::params![bank_txn_id],
            |row| row.get::<_, f64>(0),
        )
        .map_err(|e| format!("未找到所选收入流水: {}", e))?;
    let existing_manual_bank: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM match_results WHERE bank_txn_id=?1 AND manual=1",
            rusqlite::params![bank_txn_id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    if existing_manual_bank > 0 {
        return Err("该流水已经被人工锁定".into());
    }
    let mut invoice_total = 0_i64;
    for invoice_id in &invoice_ids {
        let (amount, direction): (f64, String) = tx
            .query_row(
                "SELECT amount, direction FROM invoices
                 WHERE id=?1 AND status!='cancelled'",
                rusqlite::params![invoice_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(|e| format!("未找到所选发票 {}: {}", invoice_id, e))?;
        if direction != "in" {
            return Err("红字发票不能与银行收入流水人工匹配".into());
        }
        let locked: i64 = tx
            .query_row(
                "SELECT
                    (SELECT COUNT(*) FROM match_results WHERE invoice_id=?1 AND manual=1)
                  + (SELECT COUNT(*) FROM red_match_results
                     WHERE positive_invoice_id=?1 OR red_invoice_id=?1)",
                rusqlite::params![invoice_id],
                |row| row.get(0),
            )
            .unwrap_or(0);
        if locked > 0 {
            return Err(format!("发票 {} 已被人工或红冲核销锁定", invoice_id));
        }
        invoice_total += amount_cents(amount);
    }
    if invoice_total != amount_cents(bank_amount) {
        return Err(format!(
            "所选发票合计与流水不一致：发票 {:.2}，流水 {:.2}",
            invoice_total as f64 / 100.0,
            bank_amount
        ));
    }
    tx.execute(
        "DELETE FROM match_results WHERE bank_txn_id=?1 AND manual=0",
        rusqlite::params![bank_txn_id],
    )
    .map_err(|e| format!("清理自动到账匹配失败: {}", e))?;
    for invoice_id in &invoice_ids {
        tx.execute(
            "DELETE FROM match_results WHERE invoice_id=?1 AND manual=0",
            rusqlite::params![invoice_id],
        )
        .map_err(|e| format!("清理自动到账匹配失败: {}", e))?;
        tx.execute(
            "DELETE FROM match_exclusions
             WHERE match_kind='bank' AND left_id=?1 AND right_id=?2",
            rusqlite::params![invoice_id, bank_txn_id],
        )
        .map_err(|e| format!("清理到账排除关系失败: {}", e))?;
        tx.execute(
            "INSERT INTO match_results
             (invoice_id, bank_txn_id, match_type, confidence, manual, diff)
             VALUES (?1,?2,'人工确认',1.0,1,0)",
            rusqlite::params![invoice_id, bank_txn_id],
        )
        .map_err(|e| format!("保存人工到账匹配失败: {}", e))?;
    }
    refresh_bank_match_flags(&tx)?;
    tx.commit()
        .map_err(|e| format!("提交人工到账匹配失败: {}", e))
}

#[tauri::command]
pub fn remove_bank_match(bank_txn_id: i64, reject_auto: bool) -> Result<(), String> {
    init_db_once();
    let mut conn = get_conn()?;
    let tx = conn
        .transaction()
        .map_err(|e| format!("开始撤销到账匹配事务失败: {}", e))?;
    if reject_auto {
        let mut stmt = tx
            .prepare("SELECT invoice_id FROM match_results WHERE bank_txn_id=?1")
            .map_err(|e| format!("查询待驳回到账匹配失败: {}", e))?;
        let invoice_ids = stmt
            .query_map(rusqlite::params![bank_txn_id], |row| row.get::<_, i64>(0))
            .map_err(|e| format!("读取待驳回到账匹配失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("读取待驳回到账匹配失败: {}", e))?;
        drop(stmt);
        for invoice_id in invoice_ids {
            tx.execute(
                "INSERT OR IGNORE INTO match_exclusions(match_kind,left_id,right_id)
                 VALUES('bank',?1,?2)",
                rusqlite::params![invoice_id, bank_txn_id],
            )
            .map_err(|e| format!("保存到账排除关系失败: {}", e))?;
        }
    }
    tx.execute(
        "DELETE FROM match_results WHERE bank_txn_id=?1",
        rusqlite::params![bank_txn_id],
    )
    .map_err(|e| format!("删除到账匹配失败: {}", e))?;
    refresh_bank_match_flags(&tx)?;
    tx.commit().map_err(|e| format!("提交撤销到账匹配失败: {}", e))
}

#[tauri::command]
pub fn confirm_bank_match(bank_txn_id: i64) -> Result<(), String> {
    init_db_once();
    let conn = get_conn()?;
    let updated = conn
        .execute(
            "UPDATE match_results
             SET manual=1, match_type='人工确认'
             WHERE bank_txn_id=?1",
            rusqlite::params![bank_txn_id],
        )
        .map_err(|e| format!("锁定到账匹配失败: {}", e))?;
    if updated == 0 {
        return Err("未找到待锁定的到账匹配".into());
    }
    Ok(())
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
            "SELECT substr(date, 1, 7) as month,
                    COUNT(*) as cnt,
                    SUM(CASE WHEN direction='out' THEN -amount ELSE amount END) as total_amt,
                    SUM(tax_amount) as tax
             FROM invoices
             WHERE status!='cancelled'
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
             FROM invoices
             WHERE direction='in' AND paid_amount < amount AND status != 'cancelled'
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
            "SELECT counterparty, COUNT(*) as cnt,
                    SUM(CASE WHEN direction='out' THEN -amount ELSE amount END) as total,
                    SUM(CASE WHEN matched=1
                             THEN CASE WHEN direction='out' THEN -amount ELSE amount END
                             ELSE 0 END) as paid,
                    SUM(CASE WHEN matched=0
                             THEN CASE WHEN direction='out' THEN -amount ELSE amount END
                             ELSE 0 END) as unpaid
             FROM invoices
             WHERE status!='cancelled'
             GROUP BY counterparty ORDER BY total DESC",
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
        .query_row(
            "SELECT COUNT(*) FROM invoices WHERE status != 'cancelled'",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let total_bank_txns: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM bank_transactions WHERE direction='in'",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let matched_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM match_results", [], |row| row.get(0))
        .unwrap_or(0);
    let total_invoice_amount: f64 = conn
        .query_row(
            "SELECT COALESCE(SUM(CASE WHEN direction = 'out' THEN -amount ELSE amount END), 0)
             FROM invoices
             WHERE status != 'cancelled'",
            [],
            |row| row.get(0),
        )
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
            "SELECT COUNT(*) FROM invoices WHERE matched = 0 AND status != 'cancelled'",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let unmatched_bank: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM bank_transactions WHERE matched = 0 AND direction='in'",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let matched_inv_count = total_invoices - unmatched_inv;
    let matched_bank_count = total_bank_txns - unmatched_bank;
    let total = total_invoices + total_bank_txns;
    let match_rate = if total > 0 {
        ((matched_inv_count + matched_bank_count) as f64 / total as f64 * 1000.0).round() / 10.0
    } else {
        0.0
    };
    let invoice_match_rate = if total_invoices > 0 { (matched_inv_count as f64 / total_invoices as f64 * 1000.0).round() / 10.0 } else { 0.0 };
    let bank_match_rate = if total_bank_txns > 0 { (matched_bank_count as f64 / total_bank_txns as f64 * 1000.0).round() / 10.0 } else { 0.0 };

    Ok(ReconSummary {
        total_invoices,
        total_bank_txns,
        matched_count,
        unmatched_invoice_count: unmatched_inv,
        unmatched_bank_count: unmatched_bank,
        match_rate,
        invoice_match_rate,
        bank_match_rate,
        total_invoice_amount,
        total_matched_amount,
    })
}

// ═══════════════════════════════════════════════════════
//  File Parsers — 银行:灵犀对账引擎 / 发票:电子税务局格式
// ═══════════════════════════════════════════════════════

use calamine::{open_workbook_auto, Reader};

// ─── CSV/Excel 文件加载 ─────────────────────────────────

fn source_batch_from_path(fp: &str) -> String {
    let value = fp.trim();
    if value.is_empty() {
        "历史数据".to_string()
    } else {
        value.to_string()
    }
}

/// 通用只读行加载器（CSV/TXT/TSV + Excel 只读，GB18030 解码）。
/// 决策委员会复用此实现，避免另写一套 Excel 解析产生口径差异（V6.1 P1.3）。
pub(crate) fn load_rows(fp: &str) -> Result<Vec<Vec<String>>, String> {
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

fn clean_remark_value(value: &str) -> String {
    value
        .trim_matches(|ch: char| ch.is_whitespace() || [';', '；', ',', '，', ':', '：'].contains(&ch))
        .to_string()
}

fn is_noise_invoice_remark_part(part: &str) -> bool {
    let compact = part.replace([' ', '\t'], "");
    ["收款人", "复核人", "开票人", "账户", "账号"]
        .iter()
        .any(|label| compact.starts_with(label))
        || ["银行账户", "银行账号", "开户行", "开户银行", "开户账号"]
            .iter()
            .any(|label| compact.contains(label))
}

fn invoice_remark_parts(raw: &str) -> Vec<String> {
    raw.split([';', '；', '\n', '\r'])
        .map(clean_remark_value)
        .filter(|part| !part.is_empty())
        .filter(|part| !is_noise_invoice_remark_part(part))
        .collect()
}

fn strip_project_label(part: &str) -> Option<String> {
    ["项目名称", "项目"].iter().find_map(|prefix| {
        part.strip_prefix(prefix)
            .map(clean_remark_value)
            .filter(|value| !value.is_empty())
    })
}

fn is_generic_project_value(value: &str) -> bool {
    let generic = [
        "补贴", "餐费", "外送餐费", "服务费", "货款", "开票", "发票", "餐饮服务",
    ];
    value.chars().count() < 2 || generic.iter().any(|item| value == *item)
}

fn extract_project_from_remark(remark: &str) -> String {
    let parts = invoice_remark_parts(remark);
    for part in &parts {
        if let Some(value) = strip_project_label(part) {
            if !is_generic_project_value(&value) {
                return value;
            }
        }
    }
    parts
        .first()
        .cloned()
        .filter(|value| !is_generic_project_value(value))
        .unwrap_or_default()
}

fn compact_remark_value(value: &str) -> String {
    value
        .chars()
        .filter(|ch| !ch.is_whitespace() && ![';', '；', ',', '，', ':', '：'].contains(ch))
        .collect()
}

fn clean_invoice_summary(raw: &str, project_name: &str) -> String {
    let project_key = compact_remark_value(project_name);
    let parts: Vec<String> = invoice_remark_parts(raw)
        .into_iter()
        .filter(|part| strip_project_label(part).is_none())
        .filter(|part| project_key.is_empty() || compact_remark_value(part) != project_key)
        .collect();
    if parts.is_empty() {
        String::new()
    } else {
        parts.join("；")
    }
}

// ═══════════════════════════════════════════════════════
//  发票解析 — 电子税务局 全量发票查询 导出格式
//  支持: Sheet1"发票基础信息" / Sheet2"货物清单" / Sheet3"信息汇总表"
//  也兼容: 税控盘导出发票明细、通用CSV发票格式、ERP借方/贷方格式
// ═══════════════════════════════════════════════════════

#[tauri::command]
pub fn parse_invoice_file(fp: String) -> Result<Vec<Invoice>, String> {
    let source_batch = source_batch_from_path(&fp);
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
    let cp_col = find_col(hdr, &[
        "购方企业名称", "购方名称", "购买方名称", "购方纳税人名称", "购买方纳税人名称",
        "购货方名称", "购货单位", "受票方名称", "客户名称", "对方单位", "客户", "纳税人名称",
    ]);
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
    let red_status_col = find_col(hdr, &["冲红状态", "红冲状态"]);
    // 备注、货物/服务名称。正式发票明细优先从“备注”列提项目与摘要。
    let goods_col = find_col(hdr, &["货物或应税劳务名称", "货物或应税劳务、服务名称", "商品名称", "服务名称", "品名", "项目名称"]);
    let remark_col = find_col(hdr, &["备注"]);
    let fallback_summary_col = find_col(hdr, &["摘要"]).or(goods_col);

    // ── 兼容ERP格式（借方/贷方分列） ──
    let debit_col = find_col(hdr, &["借方金额","借方发生额","本期发生额借方","发生额借方","借方"]);
    let credit_col = find_col(hdr, &["贷方金额","贷方发生额","本期发生额贷方","发生额贷方","贷方"]);
    // ERP月/日分列
    let month_col = find_col(hdr, &["月"]);
    let day_col = find_col(hdr, &["日"]);

    let is_erp = debit_col.is_some() || credit_col.is_some();

    // Try to determine the year
    let current_year = chrono::Local::now().format("%Y").to_string().parse::<i32>().unwrap_or(2026);

    if !is_erp && amt_col.is_none() && total_col.is_none() {
        return Err(format!(
            "未识别到金额列。\n工作表: {}\n检测到的表头: {}\n\n支持的格式:\n· 电子税务局全量发票查询导出\n· 税控盘发票明细导出\n· 通用CSV(日期/发票号/对方/金额)\n· ERP明细账(借方/贷方)",
            used_sheet,
            hdr.iter().take(12).map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
        ));
    }

    let required_cols = if is_erp {
        [month_col, day_col, debit_col, credit_col, None, None]
    } else {
        [date_col, total_col.or(amt_col), None, None, None, None]
    };
    let max_required_col = required_cols.iter().filter_map(|&c| c).max().unwrap_or(0);

    let mut invoices = Vec::new();
    for row in rows.iter().skip(1) {
        if row.iter().all(|c| c.trim().is_empty()) { continue; }
        if row.len() <= max_required_col { continue; }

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
            let raw_amt = clean_amount(&get(total_col))
                .or_else(|| clean_amount(&get(amt_col)))
                .unwrap_or(0.0);
            if raw_amt.abs() < 0.001 { continue; }
            let st = get(status_col);
            let red_status = get(red_status_col);
            let is_out = raw_amt < 0.0
                || st.contains("负数")
                || red_status.contains("负数发票");
            (raw_amt.abs(), if is_out { "out".to_string() } else { "in".to_string() })
        };

        // ── Invoice No ──
        let invoice_no = get(no_col);

        // ── Project + Summary (优先来自备注列) ──
        let raw_remark = get(remark_col);
        let project_name = extract_project_from_remark(&raw_remark);
        let summary_source = if !raw_remark.is_empty() || remark_col.is_some() {
            raw_remark
        } else {
            get(fallback_summary_col)
        };
        let summary = clean_invoice_summary(&summary_source, &project_name);

        // ── Counterparty ──
        let counterparty = [cp_col, seller_col]
            .iter()
            .filter_map(|&col| {
                let value = get(col)
                    .trim_matches(|ch: char| ch.is_whitespace() || [';', '；', ',', '，'].contains(&ch))
                    .to_string();
                if value.is_empty() { None } else { Some(value) }
            })
            .next()
            .or_else(|| {
                let value = extract_cp_from_summary(&summary);
                if value.is_empty() { None } else { Some(value) }
            })
            .unwrap_or_default();

        // ── Status ──
        let st = get(status_col);
        let status = if st.contains("作废") { "cancelled" } else { "unpaid" };

        // ── Tax Amount ──
        let raw_tax_amount = clean_amount(&get(tax_col)).unwrap_or(0.0);
        let tax_amount = if direction == "out" {
            -raw_tax_amount.abs()
        } else {
            raw_tax_amount
        };

        invoices.push(Invoice {
            id: None,
            source_batch: source_batch.clone(),
            date,
            invoice_no,
            counterparty,
            summary,
            project_name,
            project_confirmed: false,
            amount,
            tax_amount,
            paid_amount: 0.0,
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
    let source_batch = source_batch_from_path(&fp);
    let rows = load_rows(&fp).map_err(|e| format!("银行流水解析失败: {}", e))?;
    let header_idx = rows
        .iter()
        .position(|row| {
            let line = row.join(" ");
            line.contains("交易金额")
                && (line.contains("交易日期") || line.contains("日期"))
                && (line.contains("交易类型") || line.contains("付款人"))
        })
        .ok_or("银行流水解析失败：未找到交易日期、交易金额和交易类型表头")?;
    let header = &rows[header_idx];
    let date_col = find_col(header, &["交易日期", "记账日期", "日期"])
        .ok_or("银行流水解析失败：未识别到交易日期列")?;
    let time_col = find_col(header, &["交易时间", "记账时间", "时间"]);
    let uid_col = find_col(
        header,
        &["银行流水号", "交易流水号", "业务流水号", "流水号", "交易序号", "凭证号"],
    );
    let account_col = find_col(
        header,
        &["本方账号", "交易账号", "银行账号", "账号", "账户"],
    );
    let type_col = find_col(header, &["交易类型", "收支类型", "类型"]);
    let amount_col = find_col(header, &["交易金额", "发生额", "金额"])
        .ok_or("银行流水解析失败：未识别到交易金额列")?;
    let payer_col = find_col(header, &["付款人名称", "付款方名称", "付款人", "付款方"]);
    let payee_col = find_col(header, &["收款人名称", "收款方名称", "收款人", "收款方"]);
    let summary_cols: Vec<usize> = ["摘要", "用途", "交易附言", "附言", "备注"]
        .iter()
        .filter_map(|name| find_col(header, &[*name]))
        .collect();
    let max_col = [
        Some(date_col),
        Some(amount_col),
        time_col,
        uid_col,
        account_col,
        type_col,
        payer_col,
        payee_col,
    ]
        .into_iter()
        .flatten()
        .chain(summary_cols.iter().copied())
        .max()
        .unwrap_or(0);

    let mut transactions = Vec::new();
    for row in rows.iter().skip(header_idx + 1) {
        if row.len() <= max_col || row.iter().all(|cell| cell.trim().is_empty()) {
            continue;
        }
        let get = |col: Option<usize>| -> String {
            col.and_then(|index| row.get(index))
                .map(|value| value.trim().to_string())
                .unwrap_or_default()
        };
        let raw_amount = clean_amount(row.get(amount_col).map(String::as_str).unwrap_or(""))
            .unwrap_or(0.0);
        if raw_amount.abs() < 0.001 {
            continue;
        }
        let transaction_type = get(type_col);
        let direction = if transaction_type.contains("来账")
            || transaction_type.contains("收入")
            || transaction_type.contains("入账")
            || transaction_type.contains("贷方")
        {
            "in"
        } else if transaction_type.contains("往账")
            || transaction_type.contains("支出")
            || transaction_type.contains("付款")
            || transaction_type.contains("借方")
        {
            "out"
        } else if raw_amount < 0.0 {
            "out"
        } else {
            "in"
        };
        let counterparty = if direction == "in" {
            get(payer_col)
        } else {
            get(payee_col)
        };
        let mut summary_parts = Vec::new();
        for col in &summary_cols {
            if let Some(value) = row.get(*col).map(|value| value.trim()).filter(|value| !value.is_empty()) {
                if !summary_parts.iter().any(|existing: &String| existing == value) {
                    summary_parts.push(value.to_string());
                }
            }
        }
        transactions.push(BankTransaction {
            id: None,
            source_batch: source_batch.clone(),
            bank_uid: get(uid_col),
            transaction_time: get(time_col),
            bank_account: get(account_col),
            date: clean_date(row.get(date_col).map(String::as_str).unwrap_or("")),
            amount: raw_amount.abs(),
            direction: direction.to_string(),
            counterparty,
            summary: summary_parts.join(" | "),
            matched: false,
        });
    }
    if transactions.is_empty() {
        return Err("银行流水解析失败：表头已识别，但没有有效交易记录".into());
    }
    Ok(transactions)
}

#[tauri::command]
pub fn parse_project_mapping_file(fp: String) -> Result<Vec<ProjectMapping>, String> {
    let rows = load_rows(&fp).map_err(|e| format!("项目映射文件加载失败: {}", e))?;
    let header_idx = rows
        .iter()
        .position(|row| {
            let line = row.join(" ");
            line.contains("客商") && line.contains("项目")
        })
        .ok_or("项目映射文件缺少表头，请至少包含“客商名称”和“项目名称”")?;
    let header = &rows[header_idx];
    let customer_col = find_col(header, &["客商名称", "客户名称", "客商", "客户"])
        .ok_or("项目映射文件缺少“客商名称”列")?;
    let project_col = find_col(header, &["项目名称", "项目"])
        .ok_or("项目映射文件缺少“项目名称”列")?;
    let alias_col = find_col(header, &["客商别名", "客户别名", "别名"]);
    let keyword_col = find_col(header, &["备注关键词", "摘要关键词", "关键词"]);
    let max_col = [Some(customer_col), Some(project_col), alias_col, keyword_col]
        .into_iter()
        .flatten()
        .max()
        .unwrap_or(0);
    let mut mappings = Vec::new();
    for row in rows.iter().skip(header_idx + 1) {
        if row.len() <= max_col {
            continue;
        }
        let get = |col: Option<usize>| {
            col.and_then(|index| row.get(index))
                .map(|value| value.trim().to_string())
                .unwrap_or_default()
        };
        let customer_name = get(Some(customer_col));
        let project_name = get(Some(project_col));
        if customer_name.is_empty() || project_name.is_empty() {
            continue;
        }
        mappings.push(ProjectMapping {
            id: None,
            customer_name,
            project_name,
            customer_alias: get(alias_col),
            remark_keyword: get(keyword_col),
        });
    }
    if mappings.is_empty() {
        return Err("项目映射文件中没有有效数据行".into());
    }
    Ok(mappings)
}

#[tauri::command]
pub fn parse_project_file(fp: String) -> Result<Vec<Project>, String> {
    let rows = load_rows(&fp).map_err(|e| format!("项目清单加载失败: {}", e))?;
    let header_idx = rows
        .iter()
        .position(|row| row.join(" ").contains("项目"))
        .ok_or("项目清单缺少表头，请至少包含“项目名称”")?;
    let header = &rows[header_idx];
    let name_col =
        find_col(header, &["项目名称", "标准项目名称", "项目"]).ok_or("项目清单缺少“项目名称”列")?;
    let accountant_col = find_col(header, &["报账员", "项目报账员", "负责人"]);
    let contact_col = find_col(
        header,
        &["微信/QQ备注", "微信QQ备注", "微信备注", "QQ备注", "联系方式"],
    );
    let status_col = find_col(header, &["项目状态", "状态"]);
    let aliases_col = find_col(header, &["项目别名", "别名", "简称"]);
    let note_col = find_col(header, &["备注", "说明"]);
    let max_col = [
        Some(name_col),
        accountant_col,
        contact_col,
        status_col,
        aliases_col,
        note_col,
    ]
    .into_iter()
    .flatten()
    .max()
    .unwrap_or(name_col);
    let mut projects = Vec::new();
    for row in rows.iter().skip(header_idx + 1) {
        if row.len() <= max_col {
            continue;
        }
        let get = |col: Option<usize>| {
            col.and_then(|index| row.get(index))
                .map(|value| value.trim().to_string())
                .unwrap_or_default()
        };
        let name = sanitize_project_name(&get(Some(name_col)));
        if name.is_empty() {
            continue;
        }
        let raw_status = get(status_col);
        let status = if raw_status.contains("停") {
            "inactive"
        } else if raw_status.contains("待") {
            "pending"
        } else {
            "active"
        };
        projects.push(Project {
            id: None,
            name,
            status: status.to_string(),
            accountant: get(accountant_col),
            contact_note: get(contact_col),
            aliases: get(aliases_col),
            note: get(note_col),
            created_source: "import".to_string(),
        });
    }
    if projects.is_empty() {
        return Err("项目清单中没有有效数据行".into());
    }
    Ok(projects)
}

// ═══════════════════════════════════════════════════════
//  用友科目余额表 — 销项税额解析
//  支持: 用友科目余额表格式 (月/日/凭证号/摘要/本期发生额借方/本期发生额贷方)
//  只提取贷方发生额中的销项税额明细
// ═══════════════════════════════════════════════════════

#[tauri::command]
pub fn parse_tax_file(fp: String) -> Result<Vec<TaxEntry>, String> {
    let source_batch = source_batch_from_path(&fp);
    let rows = load_rows(&fp).map_err(|e| format!("文件加载失败: {}", e))?;
    if rows.len() < 2 { return Err("文件为空或只有表头".into()); }

    let header_keyword_sets: &[&[&str]] = &[
        &["本期发生额借方", "本期发生额贷方"],
        &["发生额借方", "发生额贷方"],
        &["借方发生额", "贷方发生额"],
        &["借方金额", "贷方金额"],
        &["借方", "贷方"],
    ];

    let mut detected_header_idx = None;
    for (i, row) in rows.iter().enumerate() {
        let line = row.join(" ");
        for kw_set in header_keyword_sets {
            let hits = kw_set.iter().filter(|kw| line.contains(*kw)).count();
            if hits >= 2 {
                detected_header_idx = Some(i);
                break;
            }
        }
        if detected_header_idx.is_some() { break; }
    }

    let fixed_data_start = rows.iter().position(|row| {
        if row.len() <= 11 {
            return false;
        }
        let month = row[0].trim().parse::<u32>().ok();
        let day = row[1].trim().parse::<u32>().ok();
        let amount = clean_amount(&row[11]).unwrap_or(0.0);
        month.is_some_and(|value| (1..=12).contains(&value))
            && day.is_some_and(|value| (1..=31).contains(&value))
            && !row[2].trim().is_empty()
            && amount.abs() >= 0.001
    });
    let fixed_layout = detected_header_idx.is_none() && fixed_data_start.is_some();
    if detected_header_idx.is_none() && !fixed_layout {
        return Err("未检测到用友销项税额明细结构。请导出三栏式明细账，至少包含月、日、凭证号、摘要和发生额。".into());
    }

    let hdr_idx = detected_header_idx.unwrap_or_else(|| fixed_data_start.unwrap());
    let hdr = &rows[hdr_idx];
    let month_col = if fixed_layout { Some(0) } else { find_col(hdr, &["月"]) };
    let day_col = if fixed_layout { Some(1) } else { find_col(hdr, &["日"]) };
    let date_col = if fixed_layout { None } else { find_col(hdr, &["日期", "记账日期", "凭证日期"]) };
    let vch_col = if fixed_layout { Some(2) } else { find_col(hdr, &["凭证号", "凭证编号", "编号", "凭证"]) };
    let sum_col = if fixed_layout { Some(4) } else { find_col(hdr, &["摘要", "用途", "说明", "备注", "科目名称"]) };
    let credit_col = if fixed_layout {
        Some(11)
    } else {
        find_col(hdr, &["本期发生额贷方", "发生额贷方", "贷方发生额", "贷方金额", "贷方", "贷"])
    }
    .ok_or_else(|| format!("未识别到销项税额发生额列。表头: {}", hdr.iter().take(10).map(String::as_str).collect::<Vec<_>>().join(", ")))?;
    let acct_col = if fixed_layout { None } else { find_col(hdr, &["科目代码", "科目编码", "科目名称", "科目"]) };

    let current_year = chrono::Local::now().format("%Y").to_string().parse::<i32>().unwrap_or(2026);
    let mut year = current_year;
    'year_search: for row in rows.iter().take(hdr_idx + 1) {
        for cell in row {
            let chars: Vec<char> = cell.chars().collect();
            for window in chars.windows(4) {
                let text: String = window.iter().collect();
                if let Ok(value) = text.parse::<i32>() {
                    if (2020..=2035).contains(&value) {
                        year = value;
                        break 'year_search;
                    }
                }
            }
        }
    }

    let all_cols = [month_col, day_col, date_col, vch_col, sum_col, Some(credit_col), acct_col];
    let max_col = all_cols.iter().filter_map(|&c| c).max().unwrap_or(0);
    let data_start = if fixed_layout { hdr_idx } else { hdr_idx + 1 };

    let mut entries = Vec::new();
    for row in rows.iter().skip(data_start) {
        if row.iter().all(|c| c.trim().is_empty()) { continue; }
        if row.len() <= max_col { continue; }

        let get = |c: Option<usize>| -> String { c.and_then(|i| row.get(i)).map(|s| s.trim().to_string()).unwrap_or_default() };

        let line = row.join("");
        if line.contains("合计") || line.contains("小计") || line.contains("期初") || line.contains("期末")
            || line.contains("累计") || line.contains("本年") || line.contains("本月") || line.contains("承前页")
            || line.contains("过次页") || line.contains("制表人") || line.contains("打印日期") { continue; }

        let acct_text = get(acct_col);
        if !acct_text.is_empty() && !acct_text.contains("销项税额") && !acct_text.contains("销项税") { continue; }

        let credit_amt = clean_amount(row.get(credit_col).map(String::as_str).unwrap_or("")).unwrap_or(0.0);
        if credit_amt.abs() < 0.001 { continue; }

        let date = if date_col.is_some() {
            clean_date(&get(date_col))
        } else if let (Some(mc), Some(dc)) = (month_col, day_col) {
            let m: u32 = get(Some(mc)).split('.').next().unwrap_or("0").parse().unwrap_or(0);
            let d: u32 = get(Some(dc)).split('.').next().unwrap_or("0").parse().unwrap_or(0);
            if m >= 1 && m <= 12 && d >= 1 && d <= 31 { format!("{}-{:02}-{:02}", year, m, d) } else { String::new() }
        } else { String::new() };
        if date.is_empty() || !date.starts_with(|c: char| c.is_ascii_digit()) { continue; }

        let summary = get(sum_col);
        let voucher_no = get(vch_col);

        let cp = extract_cp_from_summary(&summary);

        entries.push(TaxEntry {
            id: None,
            source_batch: source_batch.clone(),
            date,
            voucher_no,
            summary,
            amount: credit_amt,
            counterparty: cp,
            matched: false,
        });
    }

    if entries.is_empty() {
        return Err("未解析到销项税额数据，请确认文件为用友销项税额三栏式明细账导出。".into());
    }
    Ok(entries)
}

/// Extract counterparty name from summary text
fn extract_cp_from_summary(summary: &str) -> String {
    let cleaned = summary
        .trim()
        .trim_start_matches("冲销")
        .trim()
        .trim_start_matches("开票")
        .trim()
        .trim_start_matches("应收")
        .trim();
    if let Some(first) = cleaned.split(['-', '—']).next() {
        let candidate = first
            .trim_matches(|ch: char| ch.is_whitespace() || ['（', '(', ':', '：'].contains(&ch))
            .trim();
        if candidate.chars().count() >= 3 {
            return candidate.to_string();
        }
    }
    // Look for known entity patterns
    let suffixes = ["公司", "大学", "学院", "集团", "中心", "工厂", "经营部", "服务部", "餐厅", "食堂"];
    for sfx in &suffixes {
        if let Some(pos) = summary.find(sfx) {
            let end = pos + sfx.len();
            // Scan backward to find the start of the entity name
            let chars: Vec<char> = summary[..pos].chars().collect();
            let mut start = chars.len();
            for (j, ch) in chars.iter().enumerate().rev() {
                if ch.is_whitespace() || *ch == '，' || *ch == ',' || *ch == '（' || *ch == '(' || *ch == '收' || *ch == '付' || *ch == '开' { break; }
                start = j;
            }
            let name = summary[start..end].to_string();
            if name.chars().count() >= 2 { return name; }
        }
    }
    String::new()
}

// ═══════════════════════════════════════════════════════
//  Tests
// ═══════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_legacy_database_missing_batch_columns_migrates_before_import() {
        let path = db_path();
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("db-wal"));
        let _ = std::fs::remove_file(path.with_extension("db-shm"));
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE invoices (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    date TEXT NOT NULL,
                    invoice_no TEXT NOT NULL DEFAULT '',
                    counterparty TEXT NOT NULL DEFAULT '',
                    summary TEXT NOT NULL DEFAULT '',
                    amount REAL NOT NULL DEFAULT 0,
                    tax_amount REAL NOT NULL DEFAULT 0,
                    direction TEXT NOT NULL DEFAULT 'in',
                    category TEXT NOT NULL DEFAULT '',
                    status TEXT NOT NULL DEFAULT 'unpaid',
                    matched INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
                );
                CREATE TABLE bank_transactions (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    date TEXT NOT NULL,
                    amount REAL NOT NULL DEFAULT 0,
                    direction TEXT NOT NULL DEFAULT 'in',
                    counterparty TEXT NOT NULL DEFAULT '',
                    summary TEXT NOT NULL DEFAULT '',
                    matched INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
                );
                CREATE TABLE match_results (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    invoice_id INTEGER NOT NULL,
                    bank_txn_id INTEGER NOT NULL,
                    match_type TEXT NOT NULL DEFAULT 'auto',
                    confidence REAL NOT NULL DEFAULT 1.0,
                    diff REAL NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
                );
                CREATE TABLE tax_entries (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    date TEXT NOT NULL,
                    voucher_no TEXT NOT NULL DEFAULT '',
                    summary TEXT NOT NULL DEFAULT '',
                    amount REAL NOT NULL DEFAULT 0,
                    counterparty TEXT NOT NULL DEFAULT '',
                    matched INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
                );
                CREATE TABLE tax_match_results (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    tax_entry_id INTEGER NOT NULL,
                    invoice_id INTEGER NOT NULL,
                    match_type TEXT NOT NULL DEFAULT 'auto',
                    confidence REAL NOT NULL DEFAULT 1.0,
                    diff REAL NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
                );",
            )
            .unwrap();
        }

        import_invoices(vec![Invoice {
            id: None,
            source_batch: "旧库迁移发票.xlsx".into(),
            date: "2026-04-01".into(),
            invoice_no: "LEGACY-1".into(),
            counterparty: "旧库客户".into(),
            summary: "旧库项目".into(),
            project_name: String::new(),
            project_confirmed: false,
            amount: 1000.0,
            tax_amount: 60.0,
            paid_amount: 0.0,
            direction: "in".into(),
            category: String::new(),
            status: "unpaid".into(),
            matched: false,
        }])
        .unwrap();
        import_tax_entries(vec![TaxEntry {
            id: None,
            source_batch: "旧库迁移税额.xls".into(),
            date: "2026-04-02".into(),
            voucher_no: "记-LEGACY".into(),
            summary: "旧库客户旧库项目".into(),
            amount: 60.0,
            counterparty: "旧库客户".into(),
            matched: false,
        }])
        .unwrap();
        let bank_result = import_bank_transactions_incremental(vec![BankTransaction {
            id: None,
            source_batch: "旧库迁移流水.xls".into(),
            bank_uid: String::new(),
            transaction_time: String::new(),
            bank_account: String::new(),
            date: "2026-04-03".into(),
            amount: 1000.0,
            direction: "in".into(),
            counterparty: "旧库客户".into(),
            summary: "旧库项目到账".into(),
            matched: false,
        }])
        .unwrap();
        assert_eq!(bank_result.new_rows, 1);
        let batches = get_import_batches().unwrap();
        assert!(batches.iter().any(|item| item.source_batch == "旧库迁移发票.xlsx"));
        assert!(batches.iter().any(|item| item.source_batch == "旧库迁移税额.xls"));
        assert!(batches.iter().any(|item| item.source_batch == "旧库迁移流水.xls"));
        clear_tax_data().ok();
        clear_all_data().ok();
    }

    #[test]
    fn test_full_flow() {
        let _ = ensure_tables();
        let _ = clear_all_data(); // Ensure clean state

        // Import test invoices
        let invoices = vec![
            Invoice { id: None, source_batch: "测试发票".into(), date: "2026-05-01".into(), invoice_no: "FP001".into(), counterparty: "南京大学".into(), summary: "蔬菜采购".into(), project_name: String::new(), project_confirmed: false, amount: 15000.0, tax_amount: 0.0, paid_amount: 0.0, direction: "in".into(), category: "".into(), status: "unpaid".into(), matched: false },
            Invoice { id: None, source_batch: "测试发票".into(), date: "2026-05-03".into(), invoice_no: "FP002".into(), counterparty: "苏州大学".into(), summary: "冻品采购".into(), project_name: String::new(), project_confirmed: false, amount: 28000.0, tax_amount: 0.0, paid_amount: 0.0, direction: "in".into(), category: "".into(), status: "unpaid".into(), matched: false },
            Invoice { id: None, source_batch: "测试发票".into(), date: "2026-05-05".into(), invoice_no: "FP003".into(), counterparty: "扬大".into(), summary: "粮油采购".into(), project_name: String::new(), project_confirmed: false, amount: 12000.0, tax_amount: 0.0, paid_amount: 0.0, direction: "in".into(), category: "".into(), status: "unpaid".into(), matched: false },
        ];
        let count = import_invoices(invoices).unwrap();
        assert_eq!(count, 3);

        // Import test bank transactions
        let txns = vec![
            BankTransaction { id: None, source_batch: "测试流水".into(), bank_uid: String::new(), transaction_time: String::new(), bank_account: String::new(), date: "2026-05-02".into(), amount: 15000.0, direction: "in".into(), counterparty: "南京大学".into(), summary: "蔬菜款".into(), matched: false },
            BankTransaction { id: None, source_batch: "测试流水".into(), bank_uid: String::new(), transaction_time: String::new(), bank_account: String::new(), date: "2026-05-04".into(), amount: 28000.0, direction: "in".into(), counterparty: "苏州大学".into(), summary: "冻品货款".into(), matched: false },
            BankTransaction { id: None, source_batch: "测试流水".into(), bank_uid: String::new(), transaction_time: String::new(), bank_account: String::new(), date: "2026-05-10".into(), amount: 35000.0, direction: "in".into(), counterparty: "镇江公司".into(), summary: "预付款".into(), matched: false },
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
            Invoice { id: None, source_batch: "测试发票".into(), date: "2026-05-10".into(), invoice_no: "UQ001".into(), counterparty: "测试公司A".into(), summary: "唯一金额测试".into(), project_name: String::new(), project_confirmed: false, amount: 9999.99, tax_amount: 0.0, paid_amount: 0.0, direction: "in".into(), category: "".into(), status: "unpaid".into(), matched: false },
        ];
        import_invoices(invoices).unwrap();

        let txns = vec![
            BankTransaction { id: None, source_batch: "测试流水".into(), bank_uid: String::new(), transaction_time: String::new(), bank_account: String::new(), date: "2026-05-12".into(), amount: 9999.99, direction: "in".into(), counterparty: "测试公司A".into(), summary: "唯一金额银行".into(), matched: false },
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
    fn test_parse_invoice_remark_drives_project_and_summary_cleanup() {
        let dir = std::env::temp_dir();
        let fp = dir.join("test_inv_summary_clean.csv");
        let csv_content = "开票日期,发票号码,购方企业名称,备注,货物或应税劳务名称,价税合计,税额\n2026-04-03,FP101,苏州大学,项目名称:苏大四食堂；所属月份:2026-04；收款人:郑虎；复核人:郑虎；开户行:中国银行；银行账号:123456,餐饮服务,1060,60\n2026-04-04,FP102,南京大学,项目：南大食堂；四月餐费；开票人：郑虎；收款人：郑虎；复核人：郑虎；,餐饮服务,2120,120\n";
        std::fs::write(&fp, csv_content).unwrap();

        let invoices = parse_invoice_file(fp.to_str().unwrap().to_string()).unwrap();
        assert_eq!(invoices.len(), 2);
        assert_eq!(invoices[0].counterparty, "苏州大学");
        assert_eq!(invoices[0].project_name, "苏大四食堂");
        assert_eq!(invoices[0].summary, "所属月份:2026-04");
        assert_eq!(invoices[0].tax_amount, 60.0);
        assert_eq!(invoices[1].counterparty, "南京大学");
        assert_eq!(invoices[1].project_name, "南大食堂");
        assert_eq!(invoices[1].summary, "四月餐费");
        let _ = std::fs::remove_file(&fp);
    }

    #[test]
    fn test_parse_project_file_sanitizes_and_generates_aliases() {
        let dir = std::env::temp_dir();
        let fp = dir.join("test_project_names.csv");
        let csv_content = "序号,项目名称\n1,*高新区实验高中食堂（金山路校区）\n2,西浦大学宏愿食堂（南）\n";
        std::fs::write(&fp, csv_content).unwrap();

        let projects = parse_project_file(fp.to_str().unwrap().to_string()).unwrap();
        assert_eq!(projects.len(), 2);
        assert_eq!(projects[0].name, "高新区实验高中食堂（金山路校区）");
        assert!(!generate_project_aliases(&projects[0].name, "")
            .iter()
            .any(|alias| alias.starts_with('*')));
        assert!(generate_project_aliases(&projects[1].name, "")
            .iter()
            .any(|alias| project_alias_key(alias).contains("西浦宏愿南")));
        let _ = std::fs::remove_file(&fp);
    }

    #[test]
    fn test_official_project_alias_matches_invoice_remark() {
        let _ = ensure_tables();
        clear_all_data().unwrap();
        let conn = get_conn().unwrap();
        conn.execute_batch("DELETE FROM project_mappings; DELETE FROM projects;").unwrap();
        import_projects(vec![Project {
            id: None,
            name: "西浦大学宏愿食堂（南）".into(),
            status: "active".into(),
            accountant: String::new(),
            contact_note: String::new(),
            aliases: String::new(),
            note: String::new(),
            created_source: "import".into(),
        }]).unwrap();
        import_invoices(vec![Invoice {
            id: None,
            source_batch: "官方项目识别.xlsx".into(),
            date: "2026-04-01".into(),
            invoice_no: "OFF-1".into(),
            counterparty: "测试客户".into(),
            summary: "西浦宏愿南四月餐费".into(),
            project_name: String::new(),
            project_confirmed: false,
            amount: 1000.0,
            tax_amount: 60.0,
            paid_amount: 0.0,
            direction: "in".into(),
            category: String::new(),
            status: "unpaid".into(),
            matched: false,
        }]).unwrap();
        let invoice = get_all_invoices("all".into()).unwrap().into_iter().next().unwrap();
        assert_eq!(invoice.project_name, "西浦大学宏愿食堂（南）");
        assert!(invoice.project_confirmed);
        clear_all_data().ok();
    }

    #[test]
    fn test_import_projects_replaces_legacy_project_library() {
        let _ = ensure_tables();
        clear_all_data().unwrap();
        let conn = get_conn().unwrap();
        conn.execute_batch(
            "DELETE FROM project_mappings;
             DELETE FROM projects;
             INSERT INTO projects (id, name, normalized_name, status, aliases, created_source)
             VALUES (9001, '旧项目', '旧项目', 'active', '旧别名', 'manual');
             INSERT INTO project_mappings (customer_name, project_name, customer_alias, remark_keyword)
             VALUES ('旧客户', '旧项目', '', '');
             INSERT INTO invoices
               (source_batch, date, invoice_no, counterparty, summary, project_name, project_confirmed, amount, tax_amount, direction, category, status, matched)
             VALUES
               ('测试', '2026-04-01', 'OLD-1', '旧客户', '旧项目四月餐费', '旧项目', 1, 1000, 60, 'in', '', 'unpaid', 0);
             INSERT INTO bank_transactions
               (source_batch, date, amount, direction, counterparty, summary, matched, project_id, project_match_source, project_locked)
             VALUES
               ('测试', '2026-04-02', 1000, 'in', '旧客户', '旧项目到账', 0, 9001, 'manual', 1);",
        )
        .unwrap();

        import_projects(vec![Project {
            id: None,
            name: "官方项目".into(),
            status: "active".into(),
            accountant: String::new(),
            contact_note: String::new(),
            aliases: String::new(),
            note: String::new(),
            created_source: "import".into(),
        }])
        .unwrap();

        let projects = get_projects("all".into()).unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].name, "官方项目");
        assert!(get_project_mappings().unwrap().is_empty());
        let invoice = get_all_invoices("all".into()).unwrap().into_iter().next().unwrap();
        assert_eq!(invoice.project_name, "");
        assert!(!invoice.project_confirmed);
        let stale_project_refs: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM bank_transactions WHERE project_id IS NOT NULL",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stale_project_refs, 0);
        clear_all_data().ok();
        conn.execute_batch("DELETE FROM project_mappings; DELETE FROM projects;").ok();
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

    // ─── Tax Recon Tests ───

    #[test]
    fn test_parse_tax_file_ufida() {
        let dir = std::env::temp_dir();
        let fp = dir.join("test_ufida_tax.csv");
        let csv = "月,日,凭证号,摘要,本期发生额借方,本期发生额贷方\n5,1,记-0001,销售商品给南京大学,0,13000\n5,3,记-0002,提供服务给苏州大学食堂,0,9100\n5,5,记-0003,本月合计,0,22100\n";
        std::fs::write(&fp, csv).unwrap();
        let entries = parse_tax_file(fp.to_str().unwrap().to_string()).unwrap();
        assert_eq!(entries.len(), 2, "Should filter out 本月合计 row");
        assert_eq!(entries[0].voucher_no, "记-0001");
        assert_eq!(entries[0].amount, 13000.0);
        assert!(entries[0].counterparty.contains("南京大学"));
        assert_eq!(entries[1].amount, 9100.0);
        assert!(entries[1].counterparty.contains("苏州大学"));
        let _ = std::fs::remove_file(&fp);
    }

    #[test]
    fn test_tax_recon_exact_match() {
        let _ = ensure_tables();
        clear_all_data().ok();
        clear_tax_data().ok();

        // Import invoices with tax
        let inv = vec![
            Invoice { id: None, source_batch: "测试发票".into(), date: "2026-05-01".into(), invoice_no: "FP-T1".into(), counterparty: "南京大学".into(), summary: "销售蔬菜".into(), project_name: String::new(), project_confirmed: false, amount: 100000.0, tax_amount: 13000.0, paid_amount: 0.0, direction: "in".into(), category: "".into(), status: "unpaid".into(), matched: false },
            Invoice { id: None, source_batch: "测试发票".into(), date: "2026-05-03".into(), invoice_no: "FP-T2".into(), counterparty: "苏州大学".into(), summary: "销售冻品".into(), project_name: String::new(), project_confirmed: false, amount: 70000.0, tax_amount: 9100.0, paid_amount: 0.0, direction: "in".into(), category: "".into(), status: "unpaid".into(), matched: false },
        ];
        import_invoices(inv).unwrap();

        // Import tax entries
        let tax = vec![
            TaxEntry { id: None, source_batch: "测试税额".into(), date: "2026-05-02".into(), voucher_no: "记-0001".into(), summary: "销售商品给南京大学".into(), amount: 13000.0, counterparty: "南京大学".into(), matched: false },
            TaxEntry { id: None, source_batch: "测试税额".into(), date: "2026-05-04".into(), voucher_no: "记-0002".into(), summary: "提供服务给苏州大学食堂".into(), amount: 9100.0, counterparty: "苏州大学".into(), matched: false },
            TaxEntry { id: None, source_batch: "测试税额".into(), date: "2026-05-10".into(), voucher_no: "记-0003".into(), summary: "其他收入".into(), amount: 5000.0, counterparty: "".into(), matched: false },
        ];
        import_tax_entries(tax).unwrap();

        let result = run_tax_recon().unwrap();
        assert_eq!(result.summary.matched_count, 2, "Should match FP-T1→记-0001 and FP-T2→记-0002");
        assert_eq!(result.summary.match_rate, 80.0, "2/5*2*100 = 80%");
        assert_eq!(result.unmatched_tax.len(), 1);
        assert_eq!(result.unmatched_tax[0].amount, 5000.0);

        clear_tax_data().ok();
        clear_all_data().ok();
    }

    #[test]
    fn test_tax_recon_unique_amount() {
        let _ = ensure_tables();
        clear_all_data().ok();
        clear_tax_data().ok();

        let inv = vec![
            Invoice { id: None, source_batch: "测试发票".into(), date: "2026-06-15".into(), invoice_no: "FP-U1".into(), counterparty: "某公司".into(), summary: "唯一税额测试".into(), project_name: String::new(), project_confirmed: false, amount: 50000.0, tax_amount: 6500.0, paid_amount: 0.0, direction: "in".into(), category: "".into(), status: "unpaid".into(), matched: false },
        ];
        import_invoices(inv).unwrap();

        let tax = vec![
            TaxEntry { id: None, source_batch: "测试税额".into(), date: "2026-06-20".into(), voucher_no: "记-U01".into(), summary: "跨期收入".into(), amount: 6500.0, counterparty: "某公司".into(), matched: false },
        ];
        import_tax_entries(tax).unwrap();

        let result = run_tax_recon().unwrap();
        assert_eq!(result.summary.matched_count, 1, "Unique 6500 should match");
        assert_eq!(result.unmatched_tax.len(), 0);

        clear_tax_data().ok();
        clear_all_data().ok();
    }

    #[test]
    fn test_tax_recon_is_independent_and_repeatable() {
        let _ = ensure_tables();
        clear_all_data().ok();
        clear_tax_data().ok();

        import_invoices(vec![Invoice {
            id: None,
            source_batch: "测试发票".into(),
            date: "2026-06-01".into(),
            invoice_no: "FP-PAID".into(),
            counterparty: "测试客户".into(),
            summary: "销售服务".into(),
            project_name: String::new(),
            project_confirmed: false,
            amount: 10600.0,
            tax_amount: 600.0,
            paid_amount: 10600.0,
            direction: "in".into(),
            category: String::new(),
            status: "paid".into(),
            matched: true,
        }]).unwrap();
        import_tax_entries(vec![TaxEntry {
            id: None,
            source_batch: "测试税额".into(),
            date: "2026-06-02".into(),
            voucher_no: "记-001".into(),
            summary: "销售服务给测试客户".into(),
            amount: 600.0,
            counterparty: "测试客户".into(),
            matched: false,
        }]).unwrap();

        let first = run_tax_recon().unwrap();
        let second = run_tax_recon().unwrap();
        assert_eq!(first.summary.matched_count, 1);
        assert_eq!(second.summary.matched_count, 1);
        assert_eq!(get_tax_match_results().unwrap().len(), 1);

        let invoice = get_all_invoices("all".into()).unwrap().remove(0);
        assert!(invoice.matched);
        assert_eq!(invoice.status, "paid");
        assert_eq!(invoice.paid_amount, 10600.0);

        clear_tax_data().ok();
        clear_all_data().ok();
    }

    #[test]
    fn test_tax_recon_supports_both_combination_directions() {
        clear_tax_data().ok();
        clear_all_data().ok();
        import_invoices(vec![
            Invoice { id: None, source_batch: "测试发票".into(), date: "2026-04-01".into(), invoice_no: "A1".into(), counterparty: "组合客户".into(), summary: "组合项目".into(), project_name: "组合项目".into(), project_confirmed: true, amount: 400.0, tax_amount: 40.0, paid_amount: 0.0, direction: "in".into(), category: String::new(), status: "unpaid".into(), matched: false },
            Invoice { id: None, source_batch: "测试发票".into(), date: "2026-04-02".into(), invoice_no: "A2".into(), counterparty: "组合客户".into(), summary: "组合项目".into(), project_name: "组合项目".into(), project_confirmed: true, amount: 600.0, tax_amount: 60.0, paid_amount: 0.0, direction: "in".into(), category: String::new(), status: "unpaid".into(), matched: false },
        ]).unwrap();
        import_tax_entries(vec![
            TaxEntry { id: None, source_batch: "测试税额".into(), date: "2026-04-03".into(), voucher_no: "记-组合1".into(), summary: "组合客户-组合项目".into(), amount: 100.0, counterparty: "组合客户".into(), matched: false },
        ]).unwrap();
        let many_to_one = run_tax_recon().unwrap();
        assert_eq!(many_to_one.summary.matched_count, 1);
        assert_eq!(many_to_one.unmatched_invoices.len(), 0);

        clear_tax_data().ok();
        clear_all_data().ok();
        import_invoices(vec![
            Invoice { id: None, source_batch: "测试发票".into(), date: "2026-04-01".into(), invoice_no: "B1".into(), counterparty: "拆分客户".into(), summary: "拆分项目".into(), project_name: "拆分项目".into(), project_confirmed: true, amount: 1000.0, tax_amount: 100.0, paid_amount: 0.0, direction: "in".into(), category: String::new(), status: "unpaid".into(), matched: false },
        ]).unwrap();
        import_tax_entries(vec![
            TaxEntry { id: None, source_batch: "测试税额".into(), date: "2026-04-02".into(), voucher_no: "记-拆分1".into(), summary: "拆分客户-拆分项目".into(), amount: 40.0, counterparty: "拆分客户".into(), matched: false },
            TaxEntry { id: None, source_batch: "测试税额".into(), date: "2026-04-02".into(), voucher_no: "记-拆分2".into(), summary: "拆分客户-拆分项目".into(), amount: 60.0, counterparty: "拆分客户".into(), matched: false },
        ]).unwrap();
        let one_to_many = run_tax_recon().unwrap();
        assert_eq!(one_to_many.summary.matched_count, 1);
        assert_eq!(one_to_many.unmatched_tax.len(), 0);
        clear_tax_data().ok();
        clear_all_data().ok();
    }

    #[test]
    fn test_bank_recon_allows_many_invoices_to_one_bank_only() {
        clear_all_data().ok();
        import_invoices(vec![
            Invoice { id: None, source_batch: "测试发票".into(), date: "2026-04-01".into(), invoice_no: "C1".into(), counterparty: "到账客户".into(), summary: "到账项目".into(), project_name: "到账项目".into(), project_confirmed: true, amount: 400.0, tax_amount: 0.0, paid_amount: 0.0, direction: "in".into(), category: String::new(), status: "unpaid".into(), matched: false },
            Invoice { id: None, source_batch: "测试发票".into(), date: "2026-04-02".into(), invoice_no: "C2".into(), counterparty: "到账客户".into(), summary: "到账项目".into(), project_name: "到账项目".into(), project_confirmed: true, amount: 600.0, tax_amount: 0.0, paid_amount: 0.0, direction: "in".into(), category: String::new(), status: "unpaid".into(), matched: false },
        ]).unwrap();
        import_bank_transactions(vec![
            BankTransaction { id: None, source_batch: "测试流水".into(), bank_uid: String::new(), transaction_time: String::new(), bank_account: String::new(), date: "2026-04-03".into(), amount: 1000.0, direction: "in".into(), counterparty: "到账客户".into(), summary: "到账项目款".into(), matched: false },
        ]).unwrap();
        let result = run_invoice_recon().unwrap();
        assert_eq!(result.matches.len(), 2);
        assert_eq!(result.matches.iter().map(|item| item.bank_txn_id).collect::<std::collections::HashSet<_>>().len(), 1);
        assert_eq!(result.matches.iter().map(|item| item.invoice_id).collect::<std::collections::HashSet<_>>().len(), 2);
        clear_all_data().ok();
    }

    #[test]
    fn test_recon_summary_reload_keeps_cancelled_and_red_invoice_rules() {
        clear_all_data().ok();
        import_invoices(vec![
            Invoice { id: None, source_batch: "测试发票".into(), date: "2026-04-01".into(), invoice_no: "VOID-1".into(), counterparty: "作废客户".into(), summary: "作废项目".into(), project_name: "作废项目".into(), project_confirmed: true, amount: 200.0, tax_amount: 10.0, paid_amount: 0.0, direction: "in".into(), category: String::new(), status: "cancelled".into(), matched: false },
            Invoice { id: None, source_batch: "测试发票".into(), date: "2026-04-02".into(), invoice_no: "RED-P".into(), counterparty: "红冲客户".into(), summary: "红冲项目".into(), project_name: "红冲项目".into(), project_confirmed: true, amount: 100.0, tax_amount: 5.0, paid_amount: 0.0, direction: "in".into(), category: String::new(), status: "unpaid".into(), matched: false },
            Invoice { id: None, source_batch: "测试发票".into(), date: "2026-04-03".into(), invoice_no: "RED-N".into(), counterparty: "红冲客户".into(), summary: "红冲项目".into(), project_name: "红冲项目".into(), project_confirmed: true, amount: 100.0, tax_amount: -5.0, paid_amount: 0.0, direction: "out".into(), category: String::new(), status: "unpaid".into(), matched: false },
        ]).unwrap();

        let run_summary = run_invoice_recon().unwrap().summary;
        let reload_summary = get_recon_summary().unwrap();
        assert_eq!(run_summary.total_invoices, 2);
        assert_eq!(reload_summary.total_invoices, run_summary.total_invoices);
        assert_eq!(reload_summary.unmatched_invoice_count, run_summary.unmatched_invoice_count);
        assert_eq!(reload_summary.invoice_match_rate, run_summary.invoice_match_rate);
        assert_eq!(amount_cents(reload_summary.total_invoice_amount), 0);
        clear_all_data().ok();
    }

    #[test]
    fn test_project_mapping_is_applied_on_import() {
        clear_all_data().ok();
        let conn = get_conn().unwrap();
        conn.execute_batch("DELETE FROM project_mappings; DELETE FROM projects;").unwrap();
        import_projects(vec![Project {
            id: None,
            name: "东区食堂".into(),
            status: "active".into(),
            accountant: String::new(),
            contact_note: String::new(),
            aliases: String::new(),
            note: String::new(),
            created_source: "import".into(),
        }]).unwrap();
        let mapping = ProjectMapping {
            id: None,
            customer_name: "映射客户有限公司".into(),
            project_name: "东区食堂".into(),
            customer_alias: "映射客户".into(),
            remark_keyword: "东区".into(),
        };
        import_project_mappings(vec![mapping]).unwrap();
        import_invoices(vec![
            Invoice { id: None, source_batch: "测试发票".into(), date: "2026-04-01".into(), invoice_no: "MAP-1".into(), counterparty: "映射客户".into(), summary: "2026年4月东区餐费".into(), project_name: String::new(), project_confirmed: false, amount: 100.0, tax_amount: 5.0, paid_amount: 0.0, direction: "in".into(), category: String::new(), status: "unpaid".into(), matched: false },
        ]).unwrap();
        let invoice = get_all_invoices("all".into()).unwrap().remove(0);
        assert_eq!(invoice.project_name, "东区食堂");
        assert!(invoice.project_confirmed);
        for mapping in get_project_mappings().unwrap().into_iter().filter(|item| item.customer_name == "映射客户有限公司") {
            delete_project_mapping(mapping.id.unwrap()).unwrap();
        }
        clear_all_data().ok();
        conn.execute_batch("DELETE FROM project_mappings; DELETE FROM projects;").ok();
    }

    #[test]
    fn test_manual_bank_match_is_locked_and_income_metrics_exclude_payments() {
        clear_all_data().ok();
        import_invoices(vec![
            Invoice { id: None, source_batch: "人工到账发票.xlsx".into(), date: "2026-04-01".into(), invoice_no: "MB-1".into(), counterparty: "人工客户".into(), summary: "项目甲".into(), project_name: "项目甲".into(), project_confirmed: true, amount: 400.0, tax_amount: 0.0, paid_amount: 0.0, direction: "in".into(), category: String::new(), status: "unpaid".into(), matched: false },
            Invoice { id: None, source_batch: "人工到账发票.xlsx".into(), date: "2026-04-02".into(), invoice_no: "MB-2".into(), counterparty: "人工客户".into(), summary: "项目甲".into(), project_name: "项目甲".into(), project_confirmed: true, amount: 600.0, tax_amount: 0.0, paid_amount: 0.0, direction: "in".into(), category: String::new(), status: "unpaid".into(), matched: false },
        ]).unwrap();
        import_bank_transactions(vec![
            BankTransaction { id: None, source_batch: "人工到账流水.xls".into(), bank_uid: String::new(), transaction_time: String::new(), bank_account: String::new(), date: "2026-04-03".into(), amount: 1000.0, direction: "in".into(), counterparty: "人工客户".into(), summary: "项目甲款".into(), matched: false },
            BankTransaction { id: None, source_batch: "人工到账流水.xls".into(), bank_uid: String::new(), transaction_time: String::new(), bank_account: String::new(), date: "2026-04-03".into(), amount: 500.0, direction: "out".into(), counterparty: "供应商".into(), summary: "采购付款".into(), matched: false },
        ]).unwrap();
        let invoice_ids = get_all_invoices("all".into()).unwrap().into_iter().map(|item| item.id.unwrap()).collect();
        let bank_id = get_all_bank_transactions().unwrap().into_iter().find(|item| item.direction == "in").unwrap().id.unwrap();
        save_manual_bank_match(invoice_ids, bank_id).unwrap();
        let result = run_invoice_recon().unwrap();
        assert_eq!(result.summary.total_bank_txns, 1);
        assert_eq!(result.matches.len(), 2);
        assert!(result.matches.iter().all(|item| item.manual));
        let second = run_invoice_recon().unwrap();
        assert!(second.matches.iter().all(|item| item.manual));
        clear_all_data().ok();
    }

    #[test]
    fn test_rejected_bank_match_does_not_return() {
        clear_all_data().ok();
        import_invoices(vec![
            Invoice { id: None, source_batch: "驳回发票.xlsx".into(), date: "2026-04-01".into(), invoice_no: "RJ-1".into(), counterparty: "驳回客户".into(), summary: "同一项目".into(), project_name: "同一项目".into(), project_confirmed: true, amount: 888.88, tax_amount: 0.0, paid_amount: 0.0, direction: "in".into(), category: String::new(), status: "unpaid".into(), matched: false },
        ]).unwrap();
        import_bank_transactions(vec![
            BankTransaction { id: None, source_batch: "驳回流水.xls".into(), bank_uid: String::new(), transaction_time: String::new(), bank_account: String::new(), date: "2026-04-02".into(), amount: 888.88, direction: "in".into(), counterparty: "驳回客户".into(), summary: "同一项目款".into(), matched: false },
        ]).unwrap();
        let first = run_invoice_recon().unwrap();
        assert_eq!(first.matches.len(), 1);
        let bank_id = first.matches[0].bank_txn_id;
        remove_bank_match(bank_id, true).unwrap();
        assert!(run_invoice_recon().unwrap().matches.is_empty());
        clear_all_data().ok();
    }

    #[test]
    fn test_manual_tax_lock_and_batch_rollback() {
        clear_tax_data().ok();
        clear_all_data().ok();
        import_invoices(vec![
            Invoice { id: None, source_batch: "批次发票.xlsx".into(), date: "2026-04-01".into(), invoice_no: "TM-1".into(), counterparty: "税额客户".into(), summary: "税额项目".into(), project_name: "税额项目".into(), project_confirmed: true, amount: 1000.0, tax_amount: 60.0, paid_amount: 0.0, direction: "in".into(), category: String::new(), status: "unpaid".into(), matched: false },
        ]).unwrap();
        import_tax_entries(vec![
            TaxEntry { id: None, source_batch: "批次税额.xls".into(), date: "2026-04-02".into(), voucher_no: "记-TM1".into(), summary: "税额客户税额项目".into(), amount: 60.0, counterparty: "税额客户".into(), matched: false },
        ]).unwrap();
        let first = run_tax_recon().unwrap();
        let group_id = first.matches[0].group_id.clone();
        confirm_tax_match_group(group_id).unwrap();
        let second = run_tax_recon().unwrap();
        assert!(second.matches.iter().all(|item| item.manual));
        let batches = get_import_batches().unwrap();
        assert!(batches.iter().any(|item| item.source_batch == "批次发票.xlsx"));
        delete_import_batch("invoice".into(), "批次发票.xlsx".into()).unwrap();
        assert!(get_all_invoices("all".into()).unwrap().is_empty());
        assert!(get_tax_match_results().unwrap().is_empty());
        clear_tax_data().ok();
        clear_all_data().ok();
    }

    #[test]
    fn test_red_matches_are_visible_and_blank_invoice_duplicates_are_preserved() {
        clear_all_data().ok();
        let duplicate = Invoice { id: None, source_batch: "空号发票.xlsx".into(), date: "2026-04-01".into(), invoice_no: String::new(), counterparty: "空号客户".into(), summary: "相同摘要".into(), project_name: String::new(), project_confirmed: false, amount: 50.0, tax_amount: 2.5, paid_amount: 0.0, direction: "in".into(), category: String::new(), status: "unpaid".into(), matched: false };
        import_invoices(vec![duplicate.clone(), duplicate]).unwrap();
        import_invoices(vec![
            Invoice { id: None, source_batch: "红冲发票.xlsx".into(), date: "2026-04-02".into(), invoice_no: "RP-1".into(), counterparty: "红冲显示客户".into(), summary: "红冲显示项目".into(), project_name: "红冲显示项目".into(), project_confirmed: true, amount: 100.0, tax_amount: 5.0, paid_amount: 0.0, direction: "in".into(), category: String::new(), status: "unpaid".into(), matched: false },
            Invoice { id: None, source_batch: "红冲发票.xlsx".into(), date: "2026-04-03".into(), invoice_no: "RN-1".into(), counterparty: "红冲显示客户".into(), summary: "红冲显示项目".into(), project_name: "红冲显示项目".into(), project_confirmed: true, amount: 100.0, tax_amount: -5.0, paid_amount: 0.0, direction: "out".into(), category: String::new(), status: "unpaid".into(), matched: false },
        ]).unwrap();
        assert_eq!(get_all_invoices("all".into()).unwrap().iter().filter(|item| item.invoice_no.is_empty()).count(), 2);
        let result = run_invoice_recon().unwrap();
        assert_eq!(result.red_matches.len(), 1);
        assert_eq!(get_red_match_results().unwrap().len(), 1);
        let stats = get_invoice_stats().unwrap();
        assert_eq!(amount_cents(stats[0].total_amount), 10_000);
        clear_all_data().ok();
    }

    #[test]
    fn test_cross_period_unique_amounts_are_not_auto_matched() {
        clear_tax_data().ok();
        clear_all_data().ok();
        import_invoices(vec![
            Invoice { id: None, source_batch: "跨期发票.xlsx".into(), date: "2026-01-01".into(), invoice_no: "OLD-1".into(), counterparty: "跨期客户".into(), summary: "跨期项目".into(), project_name: "跨期项目".into(), project_confirmed: true, amount: 1234.56, tax_amount: 60.0, paid_amount: 0.0, direction: "in".into(), category: String::new(), status: "unpaid".into(), matched: false },
        ]).unwrap();
        import_bank_transactions(vec![
            BankTransaction { id: None, source_batch: "跨期流水.xls".into(), bank_uid: String::new(), transaction_time: String::new(), bank_account: String::new(), date: "2026-04-15".into(), amount: 1234.56, direction: "in".into(), counterparty: "跨期客户".into(), summary: "跨期项目".into(), matched: false },
        ]).unwrap();
        import_tax_entries(vec![
            TaxEntry { id: None, source_batch: "跨期税额.xls".into(), date: "2026-04-15".into(), voucher_no: "记-OLD".into(), summary: "跨期客户跨期项目".into(), amount: 60.0, counterparty: "跨期客户".into(), matched: false },
        ]).unwrap();
        assert!(run_invoice_recon().unwrap().matches.is_empty());
        assert!(run_tax_recon().unwrap().matches.is_empty());
        clear_tax_data().ok();
        clear_all_data().ok();
    }

    #[test]
    fn test_saved_project_mapping_propagates_to_existing_invoices() {
        clear_all_data().ok();
        let conn = get_conn().unwrap();
        conn.execute_batch("DELETE FROM project_mappings; DELETE FROM projects;").unwrap();
        import_projects(vec![Project {
            id: None,
            name: "东区食堂".into(),
            status: "active".into(),
            accountant: String::new(),
            contact_note: String::new(),
            aliases: String::new(),
            note: String::new(),
            created_source: "import".into(),
        }]).unwrap();
        import_invoices(vec![
            Invoice { id: None, source_batch: "映射传播.xlsx".into(), date: "2026-04-01".into(), invoice_no: "PM-1".into(), counterparty: "传播客户".into(), summary: "东区餐费一".into(), project_name: String::new(), project_confirmed: false, amount: 100.0, tax_amount: 5.0, paid_amount: 0.0, direction: "in".into(), category: String::new(), status: "unpaid".into(), matched: false },
            Invoice { id: None, source_batch: "映射传播.xlsx".into(), date: "2026-04-02".into(), invoice_no: "PM-2".into(), counterparty: "传播客户".into(), summary: "东区餐费二".into(), project_name: String::new(), project_confirmed: false, amount: 200.0, tax_amount: 10.0, paid_amount: 0.0, direction: "in".into(), category: String::new(), status: "unpaid".into(), matched: false },
        ]).unwrap();
        let first_id = get_all_invoices("all".into()).unwrap()[0].id.unwrap();
        save_invoice_project(first_id, "东区食堂".into(), String::new(), "东区".into(), true).unwrap();
        let invoices = get_all_invoices("all".into()).unwrap();
        assert!(invoices.iter().all(|invoice| invoice.project_name == "东区食堂"));
        for mapping in get_project_mappings().unwrap().into_iter().filter(|item| item.customer_name == "传播客户") {
            delete_project_mapping(mapping.id.unwrap()).unwrap();
        }
        clear_all_data().ok();
        conn.execute_batch("DELETE FROM project_mappings; DELETE FROM projects;").ok();
    }

    #[test]
    fn test_cumulative_bank_import_preserves_claims_and_detects_new_occurrences() {
        clear_all_data().ok();
        let conn = get_conn().unwrap();
        conn.execute_batch("DELETE FROM project_mappings; DELETE FROM projects;").unwrap();
        let duplicate = BankTransaction {
            id: None,
            source_batch: "六月累计流水.xls".into(),
            bank_uid: String::new(),
            transaction_time: "09:30:00".into(),
            bank_account: "62220001".into(),
            date: "2026-06-01".into(),
            amount: 1000.0,
            direction: "in".into(),
            counterparty: "累计客户".into(),
            summary: "同日同额合法重复".into(),
            matched: false,
        };
        let first = import_bank_transactions_incremental(vec![duplicate.clone(), duplicate.clone()]).unwrap();
        assert_eq!(first.new_rows, 2);
        assert_eq!(first.duplicate_rows, 0);
        let second = import_bank_transactions_incremental(vec![duplicate.clone(), duplicate.clone()]).unwrap();
        assert_eq!(second.new_rows, 0);
        assert_eq!(second.duplicate_rows, 2);

        import_projects(vec![Project {
            id: None,
            name: "累计测试项目".into(),
            status: "active".into(),
            accountant: "张三".into(),
            contact_note: "微信张三".into(),
            aliases: String::new(),
            note: String::new(),
            created_source: "import".into(),
        }]).unwrap();
        let project_id = get_projects("all".into())
            .unwrap()
            .into_iter()
            .find(|project| project.name == "累计测试项目")
            .and_then(|project| project.id)
            .unwrap();
        let first_bank_id = get_all_bank_transactions().unwrap()[0].id.unwrap();
        save_receipt_claim(
            first_bank_id,
            Some(project_id),
            String::new(),
            vec![
                IncomeAllocationInput { month: "2026-04".into(), amount: 600.0 },
                IncomeAllocationInput { month: "2026-05".into(), amount: 400.0 },
            ],
            "claimed".into(),
            "张三".into(),
            "确认到账".into(),
            true,
        ).unwrap();

        let third = import_bank_transactions_incremental(vec![
            duplicate.clone(),
            duplicate.clone(),
            duplicate,
        ]).unwrap();
        assert_eq!(third.new_rows, 1);
        assert_eq!(third.duplicate_rows, 2);
        let ledger = get_receipt_ledger(
            "custom".into(),
            Some("2026-06-01".into()),
            Some("2026-06-30".into()),
        ).unwrap();
        assert_eq!(ledger.items.len(), 3);
        let claimed = ledger.items.iter().find(|item| item.id == first_bank_id).unwrap();
        assert_eq!(claimed.project_name, "累计测试项目");
        assert_eq!(claimed.claim_status, "confirmed");
        assert_eq!(amount_cents(claimed.allocation_total), 100_000);
        assert_eq!(claimed.reply_person, "张三");
        clear_all_data().ok();
        conn.execute_batch("DELETE FROM project_mappings; DELETE FROM projects;").ok();
    }

    #[test]
    fn test_official_project_assignment_and_refresh_do_not_override_manual_assignment() {
        clear_all_data().ok();
        let conn = get_conn().unwrap();
        conn.execute_batch("DELETE FROM project_mappings; DELETE FROM projects;").unwrap();
        import_bank_transactions_incremental(vec![BankTransaction {
            id: None,
            source_batch: "项目认领流水.xls".into(),
            bank_uid: "BANK-001".into(),
            transaction_time: "10:00:00".into(),
            bank_account: "62220002".into(),
            date: "2026-06-02".into(),
            amount: 5000.0,
            direction: "in".into(),
            counterparty: "项目认领客户".into(),
            summary: "新项目到账".into(),
            matched: false,
        }]).unwrap();
        let bank_id = get_all_bank_transactions().unwrap()[0].id.unwrap();
        let err = create_pending_project_and_assign(
            vec![bank_id],
            "报账员新增项目".into(),
        ).unwrap_err();
        assert!(err.contains("官方项目清单") || err.contains("不能创建待审核项目"));

        import_projects(vec![Project {
            id: None,
            name: "官方认领项目".into(),
            status: "active".into(),
            accountant: String::new(),
            contact_note: String::new(),
            aliases: String::new(),
            note: String::new(),
            created_source: "import".into(),
        }]).unwrap();
        let official_id = get_projects("all".into())
            .unwrap()
            .into_iter()
            .find(|project| project.name == "官方认领项目")
            .and_then(|project| project.id)
            .unwrap();
        save_receipt_claim(
            bank_id,
            Some(official_id),
            String::new(),
            vec![IncomeAllocationInput {
                month: "2026-06".into(),
                amount: 4000.0,
            }],
            "claimed".into(),
            String::new(),
            String::new(),
            true,
        )
        .unwrap();
        let partial = get_receipt_ledger(
            "custom".into(),
            Some("2026-06-01".into()),
            Some("2026-06-30".into()),
        )
        .unwrap();
        assert_eq!(partial.items[0].claim_status, "month_unbalanced");
        save_receipt_claim(
            bank_id,
            Some(official_id),
            String::new(),
            vec![IncomeAllocationInput { month: "2026-06".into(), amount: 5000.0 }],
            "claimed".into(),
            String::new(),
            String::new(),
            true,
        ).unwrap();
        refresh_receipt_project_recommendations().unwrap();
        let after = get_receipt_ledger(
            "custom".into(),
            Some("2026-06-01".into()),
            Some("2026-06-30".into()),
        ).unwrap();
        assert_eq!(after.items[0].project_name, "官方认领项目");
        assert_eq!(after.items[0].claim_status, "confirmed");
        assert!(after.items[0].project_locked);
        clear_all_data().ok();
        conn.execute_batch("DELETE FROM project_mappings; DELETE FROM projects;").ok();
    }

    #[test]
    fn test_bank_uid_change_creates_conflict_without_overwriting() {
        clear_all_data().ok();
        let original = BankTransaction {
            id: None,
            source_batch: "银行流水A.xls".into(),
            bank_uid: "UID-CHANGE-1".into(),
            transaction_time: "11:00:00".into(),
            bank_account: "62220003".into(),
            date: "2026-06-03".into(),
            amount: 1234.56,
            direction: "in".into(),
            counterparty: "冲突客户".into(),
            summary: "原摘要".into(),
            matched: false,
        };
        import_bank_transactions_incremental(vec![original.clone()]).unwrap();
        let mut changed = original;
        changed.source_batch = "银行流水B.xls".into();
        changed.summary = "银行后续修改摘要".into();
        let result = import_bank_transactions_incremental(vec![changed]).unwrap();
        assert_eq!(result.new_rows, 0);
        assert_eq!(result.duplicate_rows, 1);
        assert_eq!(result.conflict_rows, 1);
        let stored = get_all_bank_transactions().unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].summary, "原摘要");
        clear_all_data().ok();
    }

    #[test]
    fn test_real_files_from_environment_when_provided() {
        let invoice_path = match std::env::var("INVOICE_RECON_INVOICE_FILE") {
            Ok(value) => value,
            Err(_) => return,
        };
        let tax_path = std::env::var("INVOICE_RECON_TAX_FILE")
            .expect("INVOICE_RECON_TAX_FILE must be set with the real-file test");
        let bank_path = std::env::var("INVOICE_RECON_BANK_FILE")
            .expect("INVOICE_RECON_BANK_FILE must be set with the real-file test");

        let invoices = parse_invoice_file(invoice_path).unwrap();
        assert!(
            invoices.len() >= 300,
            "real invoice file should parse a substantial invoice detail export, got {} rows",
            invoices.len()
        );
        assert!(invoices.iter().any(|invoice| invoice.direction == "in"));
        assert!(invoices.iter().any(|invoice| !invoice.project_name.is_empty()));

        let tax_entries = parse_tax_file(tax_path).unwrap();
        assert_eq!(tax_entries.len(), 163);
        let tax_total: f64 = tax_entries.iter().map(|entry| entry.amount).sum();
        assert!((tax_total - 478_514.58).abs() < 0.01);
        assert!(tax_entries.iter().any(|entry| entry.amount < 0.0));

        let bank_entries = parse_bank_file(bank_path).unwrap();
        assert_eq!(bank_entries.len(), 1568);
        assert_eq!(
            bank_entries.iter().filter(|entry| entry.direction == "in").count(),
            772
        );
        assert_eq!(
            bank_entries.iter().filter(|entry| entry.direction == "out").count(),
            796
        );
    }

    #[test]
    fn test_real_bank_cumulative_import_is_idempotent_when_provided() {
        let bank_path = match std::env::var("INVOICE_RECON_BANK_FILE") {
            Ok(value) => value,
            Err(_) => return,
        };
        clear_all_data().ok();
        let parsed = parse_bank_file(bank_path).unwrap();
        let first = import_bank_transactions_incremental(parsed.clone()).unwrap();
        assert_eq!(first.new_rows, parsed.len() as i64);
        let second = import_bank_transactions_incremental(parsed).unwrap();
        assert_eq!(second.new_rows, 0);
        assert_eq!(second.duplicate_rows, first.total_rows);
        let stored = get_all_bank_transactions().unwrap();
        assert_eq!(stored.len() as i64, first.total_rows);
        assert_eq!(stored.iter().filter(|item| item.direction == "in").count(), 772);
        let latest = get_receipt_ledger("latest".into(), None, None).unwrap();
        assert_eq!(latest.items.len(), 772);
        clear_all_data().ok();
    }

    #[test]
    fn test_real_files_reconciliation_is_repeatable_when_provided() {
        let invoice_path = match std::env::var("INVOICE_RECON_INVOICE_FILE") {
            Ok(value) => value,
            Err(_) => return,
        };
        let tax_path = std::env::var("INVOICE_RECON_TAX_FILE").unwrap();
        let bank_path = std::env::var("INVOICE_RECON_BANK_FILE").unwrap();
        clear_tax_data().ok();
        clear_all_data().ok();

        let april_invoices: Vec<_> = parse_invoice_file(invoice_path)
            .unwrap()
            .into_iter()
            .filter(|invoice| invoice.date.starts_with("2026-04"))
            .collect();
        assert!(
            april_invoices.len() >= 300,
            "April invoice sample should include a substantial detail set, got {} rows",
            april_invoices.len()
        );
        import_invoices(april_invoices).unwrap();
        import_tax_entries(parse_tax_file(tax_path).unwrap()).unwrap();
        import_bank_transactions(parse_bank_file(bank_path).unwrap()).unwrap();

        let first_tax = run_tax_recon().unwrap();
        let second_tax = run_tax_recon().unwrap();
        assert!(first_tax.summary.total_tax_amount.abs() > 0.01);
        assert!(first_tax.summary.total_invoice_tax.abs() > 0.01);
        assert!(first_tax.summary.total_diff.is_finite());
        assert_eq!(first_tax.summary.total_diff, second_tax.summary.total_diff);
        assert_eq!(first_tax.summary.matched_count, second_tax.summary.matched_count);

        let first_bank = run_invoice_recon().unwrap();
        let second_bank = run_invoice_recon().unwrap();
        assert_eq!(first_bank.summary.matched_count, second_bank.summary.matched_count);
        assert!((first_bank.summary.total_matched_amount - second_bank.summary.total_matched_amount).abs() < 0.01);

        let conn = get_conn().unwrap();
        let split_invoice_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM (
                   SELECT invoice_id FROM match_results
                   GROUP BY invoice_id HAVING COUNT(DISTINCT bank_txn_id)>1
                 )",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(split_invoice_count, 0);

        eprintln!(
            "real files: tax groups={}, tax rate={}%, bank rows={}, invoice rate={}%",
            first_tax.summary.matched_count,
            first_tax.summary.match_rate,
            first_bank.summary.matched_count,
            first_bank.summary.invoice_match_rate
        );
        clear_tax_data().ok();
        clear_all_data().ok();
    }
}
