use rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use serde_json::{json, Value};
use std::{path::Path, time::{Duration, Instant}};

const VERSION: &str = "market-index-v1";
const COST: f64 = 0.002;

pub(super) fn lookup(
    root: &Path, scope: &str, mode: &str, minimum: f64, roster_version: &str,
) -> Result<Option<Value>, Box<dyn std::error::Error>> {
    let started = Instant::now();
    let report_key = if scope == "decline" { "latest_report_decline10" } else { "latest_report" };
    let flags = if mode == "saved" { OpenFlags::SQLITE_OPEN_READ_ONLY } else { OpenFlags::SQLITE_OPEN_READ_WRITE };
    let mut db = Connection::open_with_flags(root.join("market-library/daily.sqlite3"), flags)?;
    db.busy_timeout(Duration::from_millis(50))?;
    if mode == "saved" {
        let saved: Option<String> = db.query_row("SELECT value FROM meta WHERE key=?", [report_key], |row| row.get(0)).optional()?;
        let report = saved.map(|text| serde_json::from_str::<Value>(&text)).transpose()?
            .filter(|report| report["minimum"].as_f64() == Some(minimum));
        return Ok(Some(json!({"kind":"report","data":report})));
    }

    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let indexed: Option<String> = tx.query_row(
        "SELECT value FROM meta WHERE key=?", [format!("market_rank_{scope}")], |row| row.get(0),
    ).optional()?;
    let Some(indexed) = indexed else { return Ok(None) };
    let mut header: Value = serde_json::from_str(&indexed)?;
    if header["version"] != VERSION || header["roster"] != roster_version || !header["report"].is_object() {
        return Ok(None);
    }
    let mut report = header["report"].take();
    let mut candidates = Vec::new();
    {
        let mut query = tx.prepare(
            "SELECT payload FROM market_rank WHERE scope=? AND net>? ORDER BY net DESC, code",
        )?;
        let mut matches = query.query(params![scope, minimum + 1e-9])?;
        while let Some(record) = matches.next()? {
            let mut row: Value = serde_json::from_str(record.get_ref(0)?.as_str()?)?;
            let (Some(target), Some(downside), Some(price), Some(stop)) = (
                row["target"].as_f64(), row["downside"].as_f64(), row["price"].as_f64(), row["stop"].as_f64(),
            ) else { return Ok(None) };
            let ceiling = (((downside + (target - downside) / (1.0 + minimum)) / (1.0 + COST)) * 100.0).floor() / 100.0;
            if stop < price && price <= ceiling && ceiling < target {
                row["ceiling"] = json!(ceiling);
                candidates.push(row);
            }
        }
    }
    report["minimum"] = json!(minimum);
    report["qualified"] = json!(candidates.len());
    report["rows"] = json!(candidates);
    report["update"] = Value::Null;
    report["createdAt"] = json!(chrono::Utc::now().with_timezone(&chrono::FixedOffset::east_opt(8 * 3600).unwrap())
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
    report["seconds"] = json!((started.elapsed().as_secs_f64() * 10_000.0).round() / 10_000.0);
    tx.execute("INSERT OR REPLACE INTO meta(key,value) VALUES (?,?)", params![report_key, report.to_string()])?;
    tx.commit()?;
    Ok(Some(json!({"kind":"report","data":report})))
}
