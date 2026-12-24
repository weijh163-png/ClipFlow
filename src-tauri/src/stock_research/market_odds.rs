use chrono::Datelike;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    path::Path,
    time::Duration,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

pub(super) fn version() -> &'static str {
    static VERSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    VERSION.get_or_init(|| {
        let mut hash = Sha256::new();
        hash.update(include_bytes!("../../../stock-component/symbols.tsv"));
        hash.update(include_bytes!("../../../stock-component/market_scan.py"));
        hash.update(include_bytes!("../../../stock-component/screening.py"));
        format!("{:x}", hash.finalize())
    })
}

pub(super) fn needs_input(root: &Path) -> Result<bool> {
    let basis = snapshot(root, Some(&[]))?;
    Ok(basis
        .header
        .as_ref()
        .is_none_or(|header| header["excluded"]["failed"] != 0))
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ranked {
    pub code: String,
    pub name: String,
    pub market: String,
    pub price: f64,
    #[serde(deserialize_with = "exact_net")]
    pub net: f64,
    pub rank: Option<usize>,
    #[serde(default)]
    pub tied: bool,
}

fn exact_net<'de, D: serde::Deserializer<'de>>(input: D) -> std::result::Result<f64, D::Error> {
    match Value::deserialize(input)? {
        Value::String(text) => text.parse().map_err(serde::de::Error::custom),
        Value::Number(number) => number
            .as_f64()
            .ok_or_else(|| serde::de::Error::custom("无效净值博率")),
        _ => Err(serde::de::Error::custom("无效净值博率")),
    }
}

#[derive(Deserialize)]
struct Input {
    session: Option<String>,
    signature: String,
    total: usize,
    rows: Vec<Ranked>,
    coverage: BTreeMap<String, Coverage>,
    excluded: BTreeMap<String, usize>,
}

#[derive(Serialize, Deserialize)]
struct Coverage {
    total: usize,
    received: usize,
    date: String,
    official: bool,
}

fn database(root: &Path, read_only: bool) -> Result<Option<Connection>> {
    let file = root.join("market-library/daily.sqlite3");
    if !file.is_file() {
        return Ok(None);
    }
    let db = Connection::open_with_flags(
        file,
        if read_only {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        } else {
            OpenFlags::SQLITE_OPEN_READ_WRITE
        },
    )?;
    db.busy_timeout(Duration::from_millis(800))?;
    Ok(Some(db))
}

fn meta(db: &Connection, key: &str) -> Result<Option<Value>> {
    let raw: Option<String> = db
        .query_row("SELECT value FROM meta WHERE key=?", [key], |r| r.get(0))
        .optional()?;
    Ok(raw.map(|value| serde_json::from_str(&value)).transpose()?)
}

pub fn allowed_rank(rank: Option<usize>, valid: usize, percent: f64) -> bool {
    valid >= 2
        && percent.is_finite()
        && percent > 0.0
        && percent <= 100.0
        && rank.is_some_and(|rank| rank <= (valid as f64 * percent / 100.0).ceil() as usize)
}

pub(super) fn publish(root: &Path) -> Result<()> {
    let Some(mut db) = database(root, false)? else {
        return Ok(());
    };
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some(Value::String(generation)) = meta(&tx, "market_odds_generation")? else {
        return Ok(());
    };
    if meta(&tx, "market_odds_current")?.is_some_and(|header| header["generation"] == generation) {
        return Ok(());
    }
    let Some(raw) = meta(&tx, "market_odds_input")? else {
        return Ok(());
    };
    let mut input: Input = serde_json::from_value(raw)?;
    let mut securities = BTreeSet::new();
    input.rows.retain(|row| {
        row.net.is_finite()
            && row.price.is_finite()
            && row.price > 0.0
            && row.code.len() == 6
            && row.code.bytes().all(|b| b.is_ascii_digit())
            && matches!(row.market.as_str(), "SH" | "SZ" | "BJ")
            && securities.insert((row.market.clone(), row.code.clone()))
    });
    let done: usize = input.coverage.values().map(|item| item.received).sum();
    let missing_markets: Vec<_> = ["SH", "SZ", "BJ"]
        .into_iter()
        .filter(|exchange| {
            input
                .coverage
                .get(*exchange)
                .is_none_or(|item| item.total == 0 || item.received == 0)
        })
        .collect();
    let roster_pending: Vec<_> = input
        .coverage
        .iter()
        .filter(|(_, item)| {
            !item.official
                || input
                    .session
                    .as_ref()
                    .is_none_or(|stamp| &item.date < stamp)
        })
        .map(|(exchange, _)| exchange)
        .collect();
    let complete = input.rows.len() + input.excluded.values().sum::<usize>() == input.total
        && roster_pending.is_empty()
        && input.session.is_some()
        && input.total > 0
        && done == input.total
        && missing_markets.is_empty()
        && input.excluded.get("failed").copied().unwrap_or(0) == 0;
    input.rows.sort_by(|a, b| {
        b.net
            .total_cmp(&a.net)
            .then(a.code.cmp(&b.code))
            .then(a.market.cmp(&b.market))
    });
    let valid = input.rows.len();
    let mut start = 0;
    while start < valid {
        let mut end = start + 1;
        while end < valid && input.rows[end].net == input.rows[start].net {
            end += 1;
        }
        for row in &mut input.rows[start..end] {
            row.rank = (valid >= 2).then_some(start + 1);
            row.tied = end - start > 1;
        }
        start = end;
    }
    let thresholds = if valid >= 2 {
        [5, 15, 25]
            .into_iter()
            .map(|percent| {
                let slots = (valid * percent + 99) / 100;
                let cutoff = input.rows[slots - 1].net;
                let count = input
                    .rows
                    .iter()
                    .take_while(|row| allowed_rank(row.rank, valid, percent as f64))
                    .count();
                json!({"percent":percent,"slots":slots,"cutoff":cutoff,"count":count})
            })
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let published = chrono::Utc::now().timestamp_millis();
    let header = json!({"generation":generation,"signature":input.signature,"session":input.session,"published":published,
        "total":input.total,"processed":done,"valid":valid,"complete":complete,"coverage":input.coverage,
        "excluded":input.excluded,"rosterPending":roster_pending,"missingMarkets":missing_markets,"thresholds":thresholds,
        "aboveTwo":input.rows.iter().filter(|row|row.net>2.0).count()});
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS market_odds_rows (
        generation TEXT NOT NULL, code TEXT NOT NULL, exchange TEXT NOT NULL, payload TEXT NOT NULL,
        PRIMARY KEY(generation,code,exchange)
    ) WITHOUT ROWID;
    CREATE TABLE IF NOT EXISTS market_odds_history (
        published INTEGER NOT NULL, generation TEXT PRIMARY KEY, header TEXT NOT NULL
    );
    CREATE INDEX IF NOT EXISTS market_odds_time ON market_odds_history(published DESC)",
    )?;
    {
        let mut insert =
            tx.prepare_cached("INSERT OR REPLACE INTO market_odds_rows VALUES (?,?,?,?)")?;
        for row in &input.rows {
            let mut stored = serde_json::to_value(row)?;
            stored["net"] = Value::String(row.net.to_string());
            insert.execute(params![
                generation,
                row.code,
                row.market,
                stored.to_string()
            ])?;
        }
    }
    tx.execute(
        "INSERT OR REPLACE INTO meta(key,value) VALUES ('market_odds_current',?)",
        [header.to_string()],
    )?;
    if !complete {
        tx.execute("DELETE FROM market_odds_rows WHERE generation<>? AND generation NOT IN (SELECT generation FROM market_odds_history)",[&generation])?;
    }
    if complete {
        tx.execute(
            "INSERT OR IGNORE INTO market_odds_history VALUES (?,?,?)",
            params![published, generation, header.to_string()],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO meta(key,value) VALUES ('market_odds_last_complete',?)",
            [header.to_string()],
        )?;
    }
    tx.commit()?;
    Ok(())
}

pub(super) struct Snapshot {
    pub header: Option<Value>,
    pub previous: Option<Value>,
    pub current: bool,
    pub complete: bool,
    pub fresh: bool,
    pub rows: BTreeMap<String, Ranked>,
}

pub(super) fn snapshot(root: &Path, codes: Option<&[String]>) -> Result<Snapshot> {
    let mut result = Snapshot {
        header: None,
        previous: None,
        current: false,
        fresh: false,
        complete: false,
        rows: BTreeMap::new(),
    };
    let Some(mut db) = database(root, true)? else {
        return Ok(result);
    };
    let tx = db.transaction()?;
    let current = meta(&tx, "market_odds_current")?;
    let generation = meta(&tx, "market_odds_generation")?;
    let session = meta(&tx, "latest_session")?;
    let previous = meta(&tx, "market_odds_last_complete")?;
    result.current = current.as_ref().is_some_and(|header| {
        header["signature"]
            .as_str()
            .is_some_and(|s| s.ends_with(version()))
            && generation.as_ref() == header.get("generation")
            && session.as_ref() == header.get("session")
    });
    let checked = meta(&tx, "odds_session_check")?;
    let now = chrono::Utc::now().naive_utc() + chrono::Duration::hours(8);
    let cutoff = if now.time() < chrono::NaiveTime::from_hms_opt(15, 10, 0).unwrap() {
        now.date() - chrono::Duration::days(1)
    } else {
        now.date()
    };
    let earliest = cutoff
        - chrono::Duration::days(i64::from(
            cutoff.weekday().num_days_from_monday().saturating_sub(4),
        ));
    result.fresh = result.current
        && checked.as_ref().is_some_and(|stamp| {
            session.as_ref() == stamp.get("session")
                && stamp["through"]
                    .as_str()
                    .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
                    .is_some_and(|day| day >= earliest && day <= cutoff)
        });
    result.complete = result.fresh
        && current
            .as_ref()
            .is_some_and(|header| header["complete"] == true);
    result.header = if result.current { current } else { None };
    result.previous = previous;
    let display = result.header.as_ref().or(result.previous.as_ref());
    if let Some(generation) = display.and_then(|header| header["generation"].as_str()) {
        if let Some(codes) = codes {
            let mut statement = tx.prepare_cached(
                "SELECT payload FROM market_odds_rows WHERE generation=? AND code=?",
            )?;
            for code in codes {
                let payload: Option<String> = statement
                    .query_row(params![generation, code], |row| row.get(0))
                    .optional()?;
                if let Some(payload) = payload {
                    result
                        .rows
                        .insert(code.clone(), serde_json::from_str(&payload)?);
                }
            }
        } else {
            let mut statement =
                tx.prepare("SELECT payload FROM market_odds_rows WHERE generation=?")?;
            let mut rows = statement.query([generation])?;
            while let Some(record) = rows.next()? {
                let row: Ranked = serde_json::from_str(record.get_ref(0)?.as_str()?)?;
                result.rows.insert(row.code.clone(), row);
            }
        }
    }
    Ok(result)
}

pub(super) fn read(root: &Path, codes: &[String]) -> Result<Value> {
    let result = snapshot(root, Some(codes))?;
    Ok(
        json!({"header":result.header,"previous":result.previous,"current":result.current,"fresh":result.fresh,"complete":result.complete,"rows":result.rows}),
    )
}

pub(super) fn historical(root: &Path, code: &str, observed: &str) -> Result<Value> {
    let empty = json!({"header":null,"complete":false,"fresh":false,"rows":{}});
    let Some(mut db) = database(root, true)? else {
        return Ok(empty);
    };
    let tx = db.transaction()?;
    if !tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='market_odds_history')",[],|r|r.get::<_,bool>(0))? {
        return Ok(empty);
    }
    let stamp = chrono::DateTime::parse_from_rfc3339(observed)?.timestamp_millis();
    let header:Option<String>=tx.query_row("SELECT header FROM market_odds_history WHERE published<=? ORDER BY published DESC,generation DESC LIMIT 1",
        [stamp],|r|r.get(0)).optional()?;
    let Some(header) = header else {
        return Ok(empty);
    };
    let header: Value = serde_json::from_str(&header)?;
    let row: Option<String> = tx
        .query_row(
            "SELECT payload FROM market_odds_rows WHERE generation=? AND code=?",
            params![header["generation"].as_str(), code],
            |r| r.get(0),
        )
        .optional()?;
    let mut rows = BTreeMap::new();
    if let Some(value) = row {
        rows.insert(code, serde_json::from_str::<Ranked>(&value)?);
    }
    Ok(json!({"header":header,"complete":true,"fresh":true,"rows":rows}))
}
