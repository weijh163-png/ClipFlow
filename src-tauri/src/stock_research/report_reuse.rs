use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, Timelike, Utc, Weekday};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs::File, io::{BufRead, BufReader}, path::{Path, PathBuf}, sync::Mutex, time::{Duration, Instant}};

const MAX_AGE: Duration = Duration::from_secs(90);
static LAST: Mutex<Option<Saved>> = Mutex::new(None);

struct Saved {
    key: [u8; 32],
    inserted: Instant,
    path: PathBuf,
    day: NaiveDate,
}

pub(super) fn key(input: &Value, now: DateTime<Utc>) -> Option<([u8; 32], NaiveDate)> {
    let local = now.with_timezone(&FixedOffset::east_opt(8 * 3600)?);
    let minute = local.hour() * 60 + local.minute();
    let active = !matches!(local.weekday(), Weekday::Sat | Weekday::Sun) && (535..=930).contains(&minute);
    if active || input["period"] == "intraday" || input["quote_only"] == true || input["refresh_ai"] == true {
        return None;
    }
    Some((Sha256::digest(input.to_string()).into(), local.date_naive()))
}

pub(super) fn find(key: [u8; 32], day: NaiveDate, dir: &Path) -> Option<(Vec<Value>, Value)> {
    let path = {
        let locked = LAST.lock().ok()?;
        let saved = locked.as_ref()?;
        if saved.key != key || saved.day != day || saved.inserted.elapsed() >= MAX_AGE || !saved.path.starts_with(dir) {
            return None;
        }
        saved.path.clone()
    };
    let mut experts = Vec::new();
    for line in BufReader::new(File::open(&path).ok()?).lines() {
        let mut event: Value = serde_json::from_str(&line.ok()?).ok()?;
        match event["kind"].as_str() {
            Some("expert") => experts.push(event),
            Some("report") if cacheable(&event) => {
                event["run"]["cached"] = json!(true);
                event["run"]["cachedAt"] = event["data"]["observed"].clone();
                event["id"] = json!(path.file_stem()?.to_str()?);
                event["usage"] = Value::Null;
                return Some((experts, event));
            }
            _ => {}
        }
    }
    None
}

pub(super) fn clear() {
    if let Ok(mut locked) = LAST.lock() {
        *locked = None;
    }
}

fn cacheable(report: &Value) -> bool {
    report["degraded"] == false && report["data"]["live"] == false && report["screening"]["stale"] == false
        && report["screening"]["notices"]["complete"] == true && report["screening"]["valuation"]["stale"] == false
        && report["screening"]["notices"]["stale"] != true && report["run"].is_object()
}

pub(super) fn store(key: [u8; 32], day: NaiveDate, root: &Path, report: &Value) {
    if cacheable(report) {
        if let Some(id) = report["id"].as_str() {
            if let Ok(mut locked) = LAST.lock() {
                *locked = Some(Saved { key, day, inserted: Instant::now(), path: root.join("reports").join(format!("{id}.jsonl")) });
            }
        }
    }
}
