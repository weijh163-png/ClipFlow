use super::{
    market_odds, resolve_stock_symbol, steady,
    structure::{self, Bar, Signal, Study, VERSION},
};
use chrono::{NaiveDate, NaiveDateTime, Utc};
use flate2::read::ZlibDecoder;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fs,
    io::Read,
    path::Path,
    time::Duration,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
#[path = "buy_validation.rs"]
mod buy_validation;
#[path = "daily_validation.rs"]
mod daily_validation;
#[path = "quick_selection.rs"]
mod quick_selection;
pub(super) use quick_selection::selection_refresh;
const LIMIT: usize = 96;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pool {
    scope: String,
    symbols: Vec<String>,
    period: String,
    #[serde(default)]
    daily: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    level: String,
    window: String,
    history: bool,
    executable: bool,
    oversold: bool,
    ratio: Option<f64>,
    drawdown: f64,
    drawdown_window: usize,
    sort: String,
    #[serde(default)]
    steady: bool,
    #[serde(default)]
    custom: bool,
    #[serde(default)]
    valuation_both: bool,
    #[serde(default)]
    use_reference: bool,
    rank_percent: Option<f64>,
    #[serde(default)]
    positive_only: bool,
}

#[derive(Deserialize)]
pub struct ChartInput {
    #[serde(default, rename = "fullHistory", alias = "full_history")]
    full_history: bool,
    #[serde(default)]
    daily: bool,
    code: String,
    exchange: String,
    period: String,
    observed: String,
    raw: bool,
    major: bool,
    #[serde(default)]
    archived: bool,
    #[serde(default)]
    confirmations: BTreeMap<String, Vec<Bar>>,
    #[serde(default)]
    unadjusted: Vec<Bar>,
    bars: Vec<Bar>,
}

fn exchange(code: &str) -> &'static str {
    if code.starts_with("92") {
        "BJ"
    } else if code.starts_with('6') {
        "SH"
    } else {
        "SZ"
    }
}

fn now() -> NaiveDateTime {
    Utc::now().naive_utc() + chrono::Duration::hours(8)
}

fn index_path(root: &Path) -> std::path::PathBuf {
    root.join("market-library/structures.sqlite3")
}

fn writer(root: &Path) -> Result<Connection> {
    fs::create_dir_all(root.join("market-library"))?;
    let db = Connection::open(index_path(root))?;
    db.busy_timeout(Duration::from_secs(2))?;
    db.execute_batch("
        PRAGMA journal_mode=WAL;
        CREATE TABLE IF NOT EXISTS structure_study (
            version TEXT NOT NULL, code TEXT NOT NULL, period TEXT NOT NULL, family TEXT NOT NULL,
            fingerprint TEXT NOT NULL, session TEXT, state TEXT NOT NULL, study TEXT NOT NULL,
            PRIMARY KEY(version,code,period,family)
        );
        CREATE TABLE IF NOT EXISTS structure_event (
            version TEXT NOT NULL, code TEXT NOT NULL, period TEXT NOT NULL, family TEXT NOT NULL,
            event_id TEXT NOT NULL, fingerprint TEXT NOT NULL, confirmed TEXT NOT NULL, captured TEXT NOT NULL,
            previous_reason TEXT, payload TEXT NOT NULL,
            PRIMARY KEY(version,code,period,family,event_id,fingerprint)
        );
        CREATE INDEX IF NOT EXISTS structure_event_lookup
            ON structure_event(version,period,code,family,confirmed);
        CREATE INDEX IF NOT EXISTS structure_pool
            ON structure_study(version,period,session,code,family,state);
        CREATE TABLE IF NOT EXISTS buy_cases(
            version TEXT, code TEXT, session TEXT, snapshot TEXT NOT NULL, state TEXT NOT NULL,
            replay TEXT, PRIMARY KEY(version,code,session));
        CREATE INDEX IF NOT EXISTS buy_pending ON buy_cases(version,state,session);
        CREATE TABLE IF NOT EXISTS day_replay(
            version TEXT, code TEXT, digest TEXT, session TEXT, samples TEXT,
            PRIMARY KEY(version,code));
        CREATE TABLE IF NOT EXISTS day_summary(version TEXT PRIMARY KEY, stamp TEXT, summary TEXT);
    ")?;
    Ok(db)
}

fn read_only(path: &Path) -> Result<Option<Connection>> {
    if !path.is_file() {
        return Ok(None);
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(Duration::from_millis(600))?;
    Ok(Some(db))
}

fn meta(db: Option<&Connection>, key: &str) -> Result<Option<Value>> {
    let Some(db) = db else {
        return Ok(None);
    };
    let value: Option<String> = db
        .query_row("SELECT value FROM meta WHERE key=?", [key], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(value.map(|text| serde_json::from_str(&text)).transpose()?)
}

fn universe(market: Option<&Connection>, request: &Pool) -> Result<BTreeMap<String, String>> {
    if !structure::supported(&request.period) || request.symbols.len() > 6500 {
        return Err("请选择支持的周期和股票范围".into());
    }
    let roster = include_str!("../../../stock-component/symbols.tsv");
    let bundled = || roster.lines().filter_map(|line| line.split_once('\t'));
    if matches!(request.scope.as_str(), "watch" | "hot") {
        let mut result = BTreeMap::new();
        for symbol in &request.symbols {
            let Ok(resolved) = resolve_stock_symbol(symbol.trim()) else {
                continue;
            };
            let code = resolved.split('.').next().unwrap_or(resolved);
            if code.len() == 6 && code.bytes().all(|digit| digit.is_ascii_digit()) {
                result.insert(code.to_owned(), code.to_owned());
            }
        }
        for (code,name) in bundled() {
            if let Some(value) = result.get_mut(code) {
                *value = name.to_owned();
            }
        }
        return Ok(result);
    }
    if !matches!(request.scope.as_str(), "market" | "decline") {
        return Err("股票池范围无效".into());
    }
    let supplied = meta(market, "market_rosters")?;
    let mut result = BTreeMap::new();
    for (market, tag) in [("sh", "SH"), ("sz", "SZ"), ("bj", "BJ")] {
        if let Some(rows) = supplied
            .as_ref()
            .and_then(|groups| groups[market]["rows"].as_array())
            .filter(|rows| !rows.is_empty())
        {
            for row in rows {
                if let (Some(code), Some(name)) = (row[0].as_str(), row[1].as_str()) {
                    if code.len() == 6
                        && code.bytes().all(|b| b.is_ascii_digit())
                        && exchange(code) == tag
                    {
                        result.insert(code.into(), name.into());
                    }
                }
            }
        } else {
            result.extend(
                bundled().filter(|(code, _)| exchange(code) == tag)
                    .map(|(code, name)| (code.into(), name.into())),
            );
        }
    }
    Ok(result)
}

fn market_bars(db: Option<&Connection>, code: &str) -> Result<Option<(String, Vec<u8>)>> {
    let Some(db) = db else {
        return Ok(None);
    };
    Ok(db
        .query_row(
            "SELECT through,payload FROM bars WHERE code=?",
            [code],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

fn decode(bytes: &[u8]) -> Result<Vec<Bar>> {
    let mut json = Vec::new();
    ZlibDecoder::new(bytes)
        .take(4 * 1024 * 1024)
        .read_to_end(&mut json)?;
    Ok(serde_json::from_slice(&json)?)
}

fn previous(
    db: &Connection,
    code: &str,
    period: &str,
    family: &str,
) -> Result<Option<(String, String)>> {
    Ok(db.query_row("SELECT fingerprint,study FROM structure_study WHERE version=? AND code=? AND period=? AND family=?",
        params![VERSION,code,period,family], |row| Ok((row.get(0)?,row.get(1)?))).optional()?)
}

fn save(
    tx: &rusqlite::Transaction<'_>,
    code: &str,
    period: &str,
    family: &str,
    fingerprint: &str,
    session: Option<&str>,
    state: &str,
    study: &mut Study,
) -> Result<()> {
    if let Some((_, old)) = previous(tx, code, period, family)? {
        let old: Study = serde_json::from_str(&old)?;
        let mut known: BTreeMap<_, _> = study
            .events
            .drain(..)
            .map(|event| (event.id.clone(), event))
            .collect();
        for mut past in old.events {
            if let Some(new) = known.get_mut(&past.id) {
                // Preserve the statistical information that was available when this structure was first recorded.
                if matches!(past.level.as_str(), "B" | "B+")
                    && past.confirmed == new.confirmed
                    && matches!(new.state.as_str(), "已过期" | "已失效")
                {
                    new.level = past.level.clone();
                }
                if past.level == new.level && new.state != "已确认" {
                    new.statistics = past.statistics;
                    new.out_of_sample_lower = past.out_of_sample_lower;
                    new.out_of_sample_mean = past.out_of_sample_mean;
                }
                if new.anchor != past.anchor
                    || new.stop != past.stop
                    || new.target != past.target
                    || new.confirmed != past.confirmed
                {
                    new.reason.push_str("；行情版本变化，原记录可追溯");
                }
            } else {
                past.state = "已失效".into();
                past.changed_at = study.through.clone().unwrap_or_else(|| now().to_string());
                past.reason = "行情样本范围或数据版本变化，此记录保留供追溯".into();
                known.insert(past.id.clone(), past);
            }
        }
        study.events.extend(known.into_values());
        study.events.sort_by(|a, b| a.confirmed.cmp(&b.confirmed));
    }
    {
        let mut append = tx
            .prepare_cached("INSERT OR IGNORE INTO structure_event VALUES (?,?,?,?,?,?,?,?,?,?)")?;
        for event in &study.events {
            let payload = serde_json::to_string(event)?;
            let digest = format!("{:x}", Sha256::digest(payload.as_bytes()));
            append.execute(params![
                VERSION,
                code,
                period,
                family,
                event.id,
                digest,
                event.confirmed,
                now().to_string(),
                event.reason,
                payload
            ])?;
        }
    }
    tx.execute(
        "INSERT OR REPLACE INTO structure_study VALUES (?,?,?,?,?,?,?,?)",
        params![
            VERSION,
            code,
            period,
            family,
            fingerprint,
            session,
            state,
            serde_json::to_string(study)?
        ],
    )?;
    Ok(())
}

fn cutoff(date: &str) -> Option<NaiveDateTime> {
    NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .ok()?
        .and_hms_opt(15, 0, 0)
}

// Daily grades used to exist only in the response, so a refresh lost the B
// as soon as its session ceased to be the last one. Keep the original evidence
// separate from the market study used for screening.
fn remember_daily_grades(root: &Path, grades: &[Signal]) -> Result<()> {
    if grades.is_empty() {
        return Ok(());
    }
    let mut db = Connection::open_with_flags(index_path(root), OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    db.busy_timeout(Duration::from_millis(600))?;
    let tx = db.transaction()?;
    let captured = now().to_string();
    for event in grades.iter().filter(|e| {
        e.state == "日线通过" && e.period == "day" && matches!(e.level.as_str(), "B" | "B+")
    }) {
        let payload = serde_json::to_string(event)?;
        let hash = format!("{:x}", Sha256::digest(payload.as_bytes()));
        tx.execute(
            "INSERT OR IGNORE INTO structure_event VALUES (?,?,'day','daily-grade',?,?,?,?,?,?)",
            params![VERSION, event.code, event.id, hash, event.confirmed, captured, event.reason, payload],
        )?;
    }
    tx.commit()?;
    Ok(())
}

fn restore_grades(root: &Path, code: &str, observed: NaiveDateTime, study: &mut Study) -> Result<()> {
    let (Some(end), Some(index)) = (study.through.as_ref(), read_only(&index_path(root))?) else {
        return Ok(());
    };
    let mut stmt = index.prepare(
        "SELECT payload,captured FROM structure_event
         WHERE version IN (?, 'structure-2', 'structure-4-recovery') AND period='day' AND code=? AND family IN ('market','daily-grade')
         AND confirmed<? AND captured<=? ORDER BY captured, rowid",
    )?;
    let mut rows = stmt.query(params![VERSION, code, end, observed.to_string()])?;
    let mut recorded = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let saved: Signal = serde_json::from_str(row.get_ref(0)?.as_str()?)?;
        if matches!(saved.level.as_str(), "B" | "B+") && matches!(saved.state.as_str(), "日线通过" | "已确认") {
            let id = saved.id.replacen(&format!("{}:", saved.version), &format!("{VERSION}:"), 1);
            recorded.insert((id, saved.confirmed.clone()), (saved,row.get::<_,String>(1)?));
        }
    }
    for e in study.events.iter_mut().filter(|e| structure::is_daily_buy(&e.kind)) {
        // Match the same pivot AND confirmation date. The historical adjusted
        // price scale can change, so keep the chart's prices and simulated exit.
        if let Some((saved, captured)) = recorded.remove(&(e.id.clone(),e.confirmed.clone())) {
            e.level = saved.level;
            e.state = "历史评级".into();
            e.executable = false;
            e.reason = format!("本机记录于 {captured}，仅供回看。{}", saved.reason);
            e.statistics = saved.statistics;
            e.daily_consistent = saved.daily_consistent;
            e.out_of_sample_lower = saved.out_of_sample_lower;
            e.out_of_sample_mean = saved.out_of_sample_mean;
        }
    }
    Ok(())
}

pub(super) fn chart(root: &Path, input: ChartInput) -> Result<Study> {
    if !input.full_history || input.period != "day" || input.raw || input.bars.len() > 20000 {
        return indexed_chart(root, input);
    }
    let observed = chrono::DateTime::parse_from_rfc3339(&input.observed)?
        .with_timezone(&chrono::FixedOffset::east_opt(28800).unwrap())
        .naive_local()
        .min(now());
    let mut bars = input.bars.clone();
    bars.retain(|b| b.valid() && cutoff(&b.time).is_some_and(|stamp| stamp <= observed));
    bars.sort_by(|a, b| a.time.cmp(&b.time));
    bars.dedup_by(|a, b| a.time == b.time);
    let (code, exchange, major) = (input.code.clone(), input.exchange.clone(), input.major);
    let daily = input.daily;
    let indexed = indexed_chart(root, input)?;
    // A market index normally contains only the recent window. It may provide
    // current grades but must not replace the older bars supplied by the chart.
    let mut full = structure::examine(
        &code,
        &exchange,
        "day",
        bars.clone(),
        observed,
        false,
        major,
        None,
    );
    daily_validation::chart_replay(&mut full, &bars);
    let grade_history = restore_grades(root, &code, observed, &mut full);
    if full.through == indexed.through {
        let end = full.through.as_deref().unwrap_or_default();
        for event in indexed
            .events
            .into_iter()
            .filter(|e| e.confirmed == end && structure::is_daily_buy(&e.kind))
        {
            if let Some(current) = full.events.iter_mut().find(|e| {
                e.id == event.id
                    && e.confirmed == end
                    && e.anchor
                        .zip(event.anchor)
                        .is_some_and(|(a, b)| (a - b).abs() <= 0.011)
            }) {
                *current = event;
            }
        }
        full.issue = indexed.issue;
        full.checks = indexed.checks;
        full.research = indexed.research;
    }
    // The chart can be opened before the market index exists. Check the
    // observable price conditions first, without awarding a historical grade.
    if daily && !major {
        if let Some(last) = bars.last() {
            for event in full.events.iter_mut().filter(|e| {
                e.confirmed == last.time && structure::is_daily_buy(&e.kind)
                    && e.state == "观察" && e.screening.is_none()
            }) {
                event.replay = None;
                event.ceiling = None;
                match daily_validation::plan(event, last, bars.len()) {
                    Ok(_) => {
                        event.reason = "技术价位达标，尚无当日验证结果，仅观察".into();
                    }
                    Err(reason) => event.reason = reason.into(),
                }
            }
        }
    }
    if grade_history.is_err() {
        full.issue.push_str(" · 本机历史评级读取失败，仍保留日线形态。");
    }
    Ok(full)
}

fn indexed_chart(root: &Path, mut input: ChartInput) -> Result<Study> {
    if input.code.len() != 6
        || !input.code.bytes().all(|b| b.is_ascii_digit())
        || exchange(&input.code) != input.exchange
        || !structure::supported(&input.period)
        || input.bars.len() > 20000
        || input.unadjusted.len() > 20000
        || input.confirmations.len() > 4
        || input.confirmations.values().any(|bars| bars.len() > 512)
    {
        return Err("股票代码、周期或K线记录无效".into());
    }
    let observed = chrono::DateTime::parse_from_rfc3339(&input.observed)?
        .with_timezone(&chrono::FixedOffset::east_opt(28800).unwrap())
        .naive_local()
        .min(now());
    let market = read_only(&root.join("market-library/daily.sqlite3"))?;
    let canonical = if input.period == "day" && !input.archived {
        market_bars(market.as_ref(), &input.code)?
            .filter(|(date, _)| cutoff(date).is_some_and(|date| date <= observed))
    } else {
        None
    };
    let checks = structure::current_checks(&input.confirmations, observed);
    let research = if input.period == "day"
        && !input.unadjusted.is_empty()
        && (canonical.is_some() || !input.raw)
    {
        let raw = structure::examine(
            &input.code,
            &input.exchange,
            "day",
            std::mem::take(&mut input.unadjusted),
            observed,
            true,
            false,
            None,
        );
        structure::forward_research(&raw)
    } else {
        None
    };
    let (family, bars, raw, as_of) = if let Some((date, bytes)) = canonical {
        if !input.major {
            if let Some(index) = read_only(&index_path(root))? {
                if let Some((digest, output)) =
                    previous(&index, &input.code, &input.period, "market")?
                {
                    if digest == format!("{:x}", Sha256::digest(&bytes)) {
                        let mut study: Study = serde_json::from_str(&output)?;
                        if input.daily {
                            let stamp = daily_validation::stamp(market.as_ref(), &date)?;
                            if let Some(summary) = daily_validation::load(&index, &stamp)? {
                                let basis = market_odds::snapshot(root, Some(&[]))?;
                                if basis.header.as_ref().is_some_and(|h| h["session"] == date)
                                {
                                    let bars = decode(&bytes)?;
                                    let names = universe(
                                        market.as_ref(),
                                        &Pool {
                                            scope: "market".into(),
                                            symbols: vec![],
                                            period: "day".into(),
                                            daily: true,
                                        },
                                    )?;
                                    let conflict = study.events.iter().any(|e| e.confirmed == date
                                        && matches!(e.level.as_str(), "S" | "S+" | "风险") && e.state == "已确认");
                                    for e in study.events.iter_mut().filter(|e| {
                                        e.confirmed == date && structure::is_daily_buy(&e.kind) && e.state == "观察"
                                    }) {
                                        if conflict {
                                            e.reason = "同日有卖出或风险信号".into();
                                        } else if !basis.fresh {
                                            if let Some(last) = bars.last() {
                                                match daily_validation::plan(e,last,bars.len()) {
                                                    Ok(_) => daily_validation::review_cached(e,&summary),
                                                    Err(reason) => e.reason = format!("缓存仅供回看 · {reason}"),
                                                }
                                            }
                                        } else if let Err(reason) = daily_validation::grade(
                                            root,
                                            names
                                                .get(&input.code)
                                                .map(String::as_str)
                                                .unwrap_or_default(),
                                            e,
                                            &bars,
                                            &summary,
                                        ) {
                                            e.reason = reason.into();
                                        } else if remember_daily_grades(root, std::slice::from_ref(e)).is_err() {
                                            e.reason.push_str(" · 本次评级未能保存。");
                                        }
                                        study.issue = e.reason.clone();
                                    }
                                }
                            }
                        }
                        if study
                            .events
                            .iter()
                            .any(|e| e.state == "已确认" && matches!(e.level.as_str(), "B" | "B+"))
                        {
                            let basis = market_odds::snapshot(root, Some(&[]))?;
                            let risk = steady::risk(root, &input.code, "", now());
                            if !basis.fresh
                                || basis.header.as_ref().is_none_or(|h| h["session"] != date)
                                || study.events.iter().any(|e| {
                                    e.state == "已确认"
                                        && matches!(e.level.as_str(), "B" | "B+")
                                        && e.expires.as_ref().is_none_or(|end| {
                                            NaiveDateTime::parse_from_str(end, "%Y-%m-%d %H:%M:%S")
                                                .map_or(true, |t| t <= now())
                                        })
                                })
                                || risk.is_err()
                            {
                                for event in study.events.iter_mut().filter(|e| {
                                    e.state == "已确认" && matches!(e.level.as_str(), "B" | "B+")
                                }) {
                                    event.state = "暂停".into();
                                    event.executable = false;
                                    event.reason = risk
                                        .as_ref()
                                        .err()
                                        .copied()
                                        .unwrap_or("收盘基准已更新或过期")
                                        .into();
                                    study.issue = event.reason.clone();
                                }
                            }
                        }
                        if research.is_some() {
                            study.research = research;
                        }
                        if study.checks.is_empty() {
                            study.checks = checks;
                        }
                        return Ok(study);
                    }
                }
            }
        }
        (
            "market",
            decode(&bytes)?,
            false,
            cutoff(&date).ok_or("市场交易日无效")?,
        )
    } else {
        (
            if input.raw { "raw" } else { "adjusted" },
            input.bars,
            input.raw,
            observed,
        )
    };
    let mut study = structure::examine(
        &input.code,
        &input.exchange,
        &input.period,
        bars,
        as_of,
        raw,
        input.major,
        None,
    );
    let research = if raw && input.period == "day" {
        structure::forward_research(&study)
    } else {
        research
    };
    if input.major {
        study.issue = "存在重大风险线索，暂停买入，保留卖出结构和风险提示".into();
    }
    if input.archived {
        study.checks = checks;
        study.research = research;
        return Ok(study);
    }
    // Only the market batch writes the canonical universe index. Individual views cannot change pool coverage.
    if family != "market" && !input.full_history {
        let mut db = writer(root)?;
        let digest = format!("{:x}", Sha256::digest(serde_json::to_vec(&study)?));
        if let Some((old, output)) = previous(&db, &input.code, &input.period, family)? {
            if old == digest {
                study = serde_json::from_str(&output)?;
                study.research = research;
                study.checks = checks;
                return Ok(study);
            }
        }
        let tx = db.transaction()?;
        save(
            &tx,
            &input.code,
            &input.period,
            family,
            &digest,
            None,
            "insufficient",
            &mut study,
        )?;
        tx.commit()?;
    }
    study.checks = checks;
    study.research = research;
    Ok(study)
}

pub(super) fn prepare_evidence(root: &Path, operation: &super::Operation) -> Result<Value> {
    let mut cursor = 0;
    loop {
        operation.check()?;
        let report = update(
            root,
            Pool {
                scope: "market".into(),
                symbols: vec![],
                period: "day".into(),
                daily: true,
            },
            cursor,
        )?;
        cursor = report["next"].as_u64().unwrap_or_default() as usize;
        if cursor >= report["total"].as_u64().unwrap_or_default() as usize {
            return buy_validation::targets(
                root,
                report["session"].as_str().ok_or("请先建立收盘行情库")?,
            );
        }
    }
}

pub(super) fn finish_evidence(root: &Path, session: &str) -> Result<()> {
    buy_validation::finish(root, session)
}

#[cfg(test)]
#[test]
fn chart_accepts_webview_payload() {
    let mut input = json!({"fullHistory":true, "daily":true, "code":"002803", "exchange":"SZ",
        "period":"day","observed":"2026-12-11T18:00:00+08:00","raw":false,"major":false,"bars":[]});
    assert!(serde_json::from_value::<ChartInput>(input.clone()).unwrap().full_history);
    input.as_object_mut().unwrap().remove("fullHistory");
    assert!(!serde_json::from_value::<ChartInput>(input.clone()).unwrap().full_history);
    input["full_history"] = json!(true);
    assert!(serde_json::from_value::<ChartInput>(input).unwrap().full_history);
}

#[cfg(test)]
#[test]
#[ignore = "requires a full adjusted chart fixture and a disposable daily library"]
fn local_full_chart_acceptance() -> Result<()> {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/buy-check-1213");
    let mut input: Value = serde_json::from_slice(&fs::read(root.join("chart.json"))?)?;
    input["period"] = json!("day");
    input["observed"] = json!("2026-12-11T18:00:00+08:00");
    for k in ["major", "raw", "archived"] {
        input[k] = json!(false);
    }
    input["daily"] = json!(true);
    input["fullHistory"] = json!(true);
    let started = std::time::Instant::now();
    let result = chart(&root, serde_json::from_value(input.clone())?)?;
    fs::write(root.join("chart-study.json"), serde_json::to_vec(&result)?)?;
    let buys: Vec<_> = result.events.iter().filter(|e| e.level == "买形").collect();
    let sells: Vec<_> = result
        .events
        .iter()
        .filter(|e| matches!(e.level.as_str(), "S" | "S+"))
        .collect();
    println!(
        "chart={:?}..{:?} buy={} sell={} first buy={:?} first sell={:?} time={:?}",
        result.from,
        result.through,
        buys.len(),
        sells.len(),
        buys.first().map(|e| &e.confirmed),
        sells.first().map(|e| &e.confirmed),
        started.elapsed()
    );
    assert_eq!(result.from.as_deref(), Some("2016-07-12"));
    assert_eq!(result.through.as_deref(), Some("2026-12-11"));
    assert!(buys.iter().any(|e| e.confirmed.as_str() < "2025-01-01"));
    assert!(sells.iter().any(|e| e.confirmed.as_str() < "2025-01-01"));
    assert!(buys
        .iter()
        .all(|e| !e.executable && e.confirmed >= e.occurred));
    // Replay each marked close without a single subsequent candle. Match the
    // fast screener to the chart, including the original target and support.
    let fixture: ChartInput = serde_json::from_value(input.clone())?;
    for e in result.events.iter().filter(|e| matches!(e.level.as_str(),"买形"|"结构")) {
        let i = fixture.bars.binary_search_by(|bar| bar.time.cmp(&e.confirmed)).unwrap();
        let prefix = &fixture.bars[..=i];
        let mut signals = structure::triggers(&fixture.code, &fixture.exchange, prefix, cutoff(&e.confirmed).unwrap());
        let trigger = signals.iter_mut().find(|s| s.id == e.id && s.confirmed == e.confirmed).unwrap();
        assert_eq!((trigger.stop,trigger.target),(e.stop,e.target));
        if e.level=="结构" {
            assert!(daily_validation::plan(trigger, &prefix[i], prefix.len()).is_err());
            assert!(!e.executable && e.replay.is_none());
            continue;
        }
        let (stop, target, limit) = daily_validation::plan(trigger, &prefix[i], prefix.len()).unwrap();
        assert_eq!((Some(stop), Some(target), Some(limit)), (e.stop, e.target, e.ceiling));
    }
    input["observed"] = json!("2021-12-31T18:00:00+08:00");
    input["archived"] = json!(true);
    let earlier = chart(&root, serde_json::from_value(input)?)?;
    assert!(earlier
        .events
        .iter()
        .all(|e| e.confirmed.as_str() <= "2021-12-31"));
    for e in buys.iter().filter(|e| e.confirmed.as_str() < "2021-12-31") {
        assert!(earlier
            .events
            .iter()
            .any(|item| item.id == e.id && item.level == "买形" && item.confirmed == e.confirmed));
    }
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "requires a disposable copy of the local market database"]
fn local_market_cache_acceptance() -> Result<()> {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/buy-check-1213");
    assert!(root.join("market-library/daily.sqlite3").is_file());
    let pool = || Pool {
        scope: "market".into(),
        symbols: vec![],
        period: "day".into(),
        daily: false,
    };
    let filter = || Filter {
        level: "up".into(),
        window: "active".into(),
        history: false,
        executable: false,
        oversold: false,
        ratio: None,
        drawdown: 0.30,
        drawdown_window: 120,
        sort: "signal".into(),
        steady: false,
        custom: false,
        valuation_both: false,
        use_reference: false,
        rank_percent: None,
        positive_only: false,
    };
    let operation = super::Operation::start_in(&super::MARKET_WORKER)?;
    market_odds::publish(&root)?;
    for _ in 0..2 {
        let start = std::time::Instant::now();
        let request = prepare_evidence(&root, &operation)?;
        finish_evidence(&root, request["session"].as_str().unwrap())?;
        let elapsed = start.elapsed();
        let result = candidates(&root, pool(), filter(), 0)?;
        let count = result["observations"].as_array().unwrap().len();
        let targets = request["candidates"].as_array().unwrap().len();
        println!("session={} indexed={} insufficient={} observed={} targets={} B={} indexing={:?} read={:?}",
            result["session"], result["completed"],result["insufficient"],count,targets,
            result["rows"].as_array().unwrap().len(),elapsed,start.elapsed()-elapsed);
        assert_eq!(result["reviewed"], result["total"]);
        assert!(targets <= count && count > 0);
        assert_eq!(result["rows"].as_array().unwrap().len(), 0);
        let daily = candidates(
            &root,
            Pool {
                daily: true,
                ..pool()
            },
            filter(),
            0,
        )?;
        let count = daily["rows"].as_array().unwrap().len();
        println!(
            "daily={} coverage={} eligible={} settled={} fresh={:?} exclusions={}",
            count,
            daily["dailySummary"]["stocks"],
            daily["dailySummary"]["qualified"],
            daily["dailySummary"]["settled"],
            daily["fresh"],
            daily["rejected"]
        );
        for (board, item) in daily["dailySummary"]["groups"].as_object().unwrap() {
            println!(
                "cohort={} train={} test={} net={} tail={} test_net={}",
                board,
                item["history"]["settled"],
                item["test"]["settled"],
                item["history"]["mean"],
                item["history"]["tailDraw"],
                item["test"]["mean"]
            );
        }
        assert_eq!(daily["dailySummary"]["stocks"], 5577);
        if daily["fresh"] != true { assert_eq!(count, 0); }
        assert!(daily["dailySummary"]["qualified"].as_u64().unwrap() > 0);
        assert!(daily["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v["signal"]["state"] == "日线通过" && v["signal"]["executable"] == false
                && v["signal"]["statistics"]["mean"].as_f64().is_some_and(|m|m>0.)
                && v["signal"]["outOfSampleMean"].as_f64().is_some_and(|m|m>0.)
                && matches!(v["signal"]["level"].as_str(), Some("B" | "B+")) && v["signal"]["dailyConsistent"]==true));
        let positive = candidates(
            &root,
            Pool {
                daily: true,
                ..pool()
            },
            Filter {
                positive_only: true,
                ..filter()
            },
            0,
        )?;
        assert_eq!(positive["rows"], daily["rows"]);
        assert!(result["observations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["odds"].as_f64().is_some()));
    }
    Ok(())
}

pub(super) fn update(root: &Path, mut request: Pool, cursor: usize) -> Result<Value> {
    let market = read_only(&root.join("market-library/daily.sqlite3"))?;
    let daily = request.daily && request.period == "day";
    if daily {
        request.scope = "market".into();
        request.symbols.clear();
    }
    let total = universe(market.as_ref(), &request)?;
    let session = meta(market.as_ref(), "latest_session")?
        .and_then(|value| value.as_str().map(str::to_owned));
    let decline = meta(market.as_ref(), "decline_reference")?
        .filter(|value| value["session"].as_str() == session.as_deref())
        .and_then(|value| value["date"].as_str().map(str::to_owned));
    let mut db = writer(root)?;
    let stamp = daily_validation::stamp(market.as_ref(), session.as_deref().unwrap_or_default())?;
    if daily && daily_validation::load(&db, &stamp)?.is_some() {
        return Ok(
            json!({"next":total.len(),"total":total.len(),"session":session,"comparisonDay":decline}),
        );
    }
    let extended = daily && meta(market.as_ref(), "history_revision")?.is_some();
    // Commit each resumable block atomically, including its replay and coverage records.
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let mut reviewed = 0;
    for code in total.keys().skip(cursor).take(LIMIT) {
        reviewed += 1;
        let source = if request.period == "day" {
            market_bars(market.as_ref(), code)?
        } else {
            None
        };
        let (through, payload) = match source {
            Some((date, payload)) if Some(date.as_str()) == session.as_deref() => {
                (Some(date), Some(payload))
            }
            _ => (None, None),
        };
        let fingerprint = format!(
            "{:x}",
            Sha256::digest(payload.as_deref().unwrap_or_default())
        );
        // The decline reference is scoped to this session and must not affect the shared event history.
        let observation = cutoff(through.as_deref().unwrap_or_default());
        if let (Some(bytes), Some(as_of)) = (payload.as_deref(), observation) {
            let unchanged:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM structure_study
                WHERE version=? AND code=? AND period=? AND family='market' AND fingerprint=? AND session=?)",
                params![VERSION,code,request.period,fingerprint,session],|r|r.get(0))?;
            let changed = if unchanged {
                None
            } else {
                decode(bytes).ok().filter(|bars| !bars.is_empty())
            };
            if unchanged || changed.is_some() {
                if daily {
                    if let (Some(db_market), Some(day)) = (market.as_ref(), session.as_deref()) {
                        daily_validation::index(
                            &tx,
                            db_market,
                            code,
                            day,
                            bytes,
                            &fingerprint,
                            extended,
                            changed.as_deref(),
                        )?;
                    }
                }
                if let Some(bars) = changed {
                    let last = bars.last().cloned();
                    let seen = bars.len();
                    let mut study = structure::examine(
                        code,
                        exchange(code),
                        &request.period,
                        bars,
                        as_of,
                        false,
                        false,
                        None,
                    );
                    let state = if study.through != session || study.from == study.through {
                        "insufficient"
                    } else if let Some(event) = study.events.iter_mut().find(|event| {
                        structure::is_daily_buy(&event.kind)
                            && event.state == "观察"
                            && Some(&event.confirmed) == session.as_ref()
                    }) {
                        event.reason = if request.period == "day" {
                            match last.as_ref().map(|bar| daily_validation::plan(event, bar, seen)) {
                                Some(Ok(_)) => "日线形态已出现，等待同类样本复核",
                                Some(Err(reason)) => reason,
                                None => "缺少日线",
                            }
                        } else if event.net.is_some_and(|n| n >= 2.0) {
                            "已出现二买，点「更新行情并筛选」补齐验证资料"
                        } else {
                            "技术净盈亏比不足 2 倍或没有有效目标区间"
                        }
                        .into();
                        study.issue = event.reason.clone();
                        "candidate"
                    } else if study.issue == "已完成K线不足" {
                        "insufficient"
                    } else {
                        study.issue = "本次收盘没有新的有效买入形态".into();
                        "no_signal"
                    };
                    save(
                        &tx,
                        code,
                        &request.period,
                        "market",
                        &fingerprint,
                        session.as_deref(),
                        state,
                        &mut study,
                    )?;
                }
                tx.execute("DELETE FROM structure_study WHERE version=? AND code=? AND period=? AND family='coverage'",
                    params![VERSION,code,request.period])?;
                continue;
            }
        }
        let state = if payload.is_some() {
            "failed"
        } else {
            "missing"
        };
        tx.execute(
            "INSERT OR REPLACE INTO structure_study VALUES (?,?,?,?,?,?,?,?)",
            params![
                VERSION,
                code,
                request.period,
                "coverage",
                fingerprint,
                session,
                state,
                "null"
            ],
        )?;
    }
    tx.commit()?;
    if daily && cursor + reviewed >= total.len() {
        if let Some(day) = session.as_deref() {
            if daily_validation::stamp(market.as_ref(), day)? != stamp {
                return Err("日线库已变化，请重建索引".into());
            }
            daily_validation::publish(&db, day, &stamp, &total)?;
        }
    }
    Ok(
        json!({"next":cursor+reviewed,"total":total.len(),"session":session,"comparisonDay":decline}),
    )
}

pub(super) fn candidates(
    root: &Path,
    request: Pool,
    filter: Filter,
    reviewed: usize,
) -> Result<Value> {
    if !matches!(filter.level.as_str(), "any" | "up" | "bplus" | "b")
        || !matches!(
            filter.window.as_str(),
            "active" | "today" | "last" | "3" | "5" | "10"
        )
        || filter
            .ratio
            .is_some_and(|value| !value.is_finite() || value <= 0.0)
        || !(matches!(filter.drawdown_window, 120 | 250)
            || (matches!(filter.drawdown_window, 3 | 5 | 10 | 30)
                && filter.oversold && request.daily && request.period == "day"
                && !filter.history && !filter.steady && filter.level != "any"))
        || !filter.drawdown.is_finite()
        || !(0.0..=1.0).contains(&filter.drawdown)
    {
        return Err("智能买点筛选参数无效".into());
    }
    let market = read_only(&root.join("market-library/daily.sqlite3"))?;
    let roster = universe(market.as_ref(), &request)?;
    let session = meta(market.as_ref(), "latest_session")?
        .and_then(|value| value.as_str().map(str::to_owned));
    let reference = meta(market.as_ref(), "decline_reference")?
        .filter(|value| value["session"].as_str() == session.as_deref())
        .and_then(|value| value["date"].as_str().map(str::to_owned));
    let calendar = market_bars(market.as_ref(), "600000")?
        .map(|(_, bytes)| decode(&bytes))
        .transpose()?
        .unwrap_or_default();
    let sessions: BTreeSet<_> = calendar
        .iter()
        .rev()
        .take(filter.window.parse().unwrap_or(1))
        .map(|bar| bar.time.as_str())
        .collect();
    let clock = now();
    let use_index = filter.use_reference || filter.steady || filter.rank_percent.is_some();
    if filter
        .rank_percent
        .is_some_and(|p| !p.is_finite() || p <= 0.0 || p > 100.0)
        || filter.steady
            && (request.period != "day"
                || filter.level != "up"
                || filter.history
                || filter.oversold
                || filter.window != "active")
    {
        return Err("请核对分位或稳健低吸条件".into());
    }
    let basis = market_odds::snapshot(root, None)?;
    let current = basis.current
        && session.is_some()
        && basis
            .header
            .as_ref()
            .is_some_and(|h| h["session"].as_str() == session.as_deref());
    let valid = basis
        .header
        .as_ref()
        .and_then(|h| h["valid"].as_u64())
        .unwrap_or(0) as usize;
    let rank_waiting = !filter.history
        && filter.rank_percent.is_some()
        && (!current || !basis.complete || valid < 2);
    let ranked = |code: &str| {
        basis
            .rows
            .get(code)
            .filter(|r| current && r.market == exchange(code))
    };
    let passes = |row: &market_odds::Ranked| {
        filter
            .rank_percent
            .is_none_or(|p| !rank_waiting && market_odds::allowed_rank(row.rank, valid, p))
    };
    let rank_count =
        (!rank_waiting && current).then(|| basis.rows.values().filter(|r| passes(r)).count());
    let rank_cutoff = filter.rank_percent.and_then(|_| {
        basis
            .rows
            .values()
            .filter(|r| passes(r))
            .map(|r| r.net)
            .min_by(f64::total_cmp)
    });
    let mut funnel = steady::Funnel::default();
    let mut facts = BTreeMap::<String, Value>::new();
    if current && (filter.steady || request.scope == "decline" || (filter.oversold && request.daily)) {
        if let (Some(db), Some(header)) = (market.as_ref(), basis.header.as_ref()) {
            let mut stmt =
                db.prepare("SELECT code,facts FROM odds_close WHERE session=? AND signature=?")?;
            let mut cursor = stmt.query(params![session, header["signature"].as_str()])?;
            while let Some(row) = cursor.next()? {
                let code: String = row.get(0)?;
                if roster.contains_key(&code) {
                    facts.insert(code, serde_json::from_str(row.get_ref(1)?.as_str()?)?);
                }
            }
        }
    }
    let mut rows: Vec<Value> = Vec::new();
    let mut observations: Vec<Value> = Vec::new();
    let mut daily_grades = Vec::new();
    let daily = request.daily
        && request.period == "day"
        && !filter.history
        && !filter.steady
        && filter.level != "any";
    let mut summary = None;
    let mut no_signal = 0usize;
    let (mut completed, mut insufficient, mut failed, mut in_scope) =
        (0usize, 0usize, 0usize, 0usize);
    let mut examined = 0usize;
    let mut passed_odds = 0usize;
    let mut eligible = BTreeMap::new();
    let window = filter.drawdown_window.to_string();
    let floor = if filter.steady && !filter.custom {
        Some(steady::MIN_ODDS)
    } else {
        filter.ratio
    };
    if use_index {
        for (code, name) in &roster {
            let fact = facts.get(code);
            if request.scope == "decline" {
                let Some(change) = fact
                    .filter(|row| {
                        reference.is_some() && row["base"].as_str() == reference.as_deref()
                    })
                    .and_then(|row| row["decline"].as_f64())
                else {
                    funnel.reject("缺十日对照行情");
                    continue;
                };
                if change <= 0.30 + 1e-9 {
                    continue;
                }
            }
            in_scope += 1;
            funnel.remaining[0] += 1;
            if filter.history && filter.level != "any" {
                eligible.insert(code.clone(), Value::Null);
                continue;
            }
            let mut evidence = Value::Null;
            if filter.steady {
                let Some(draw) = fact.and_then(|v| v[window.as_str()].as_f64()) else {
                    funnel.reject("缺足期复权收盘价");
                    continue;
                };
                if draw < 0.30 {
                    funnel.reject("回撤不足 30%");
                    continue;
                }
                funnel.remaining[1] += 1;
                let summary = steady::summary(root, code).unwrap_or(Value::Null);
                match steady::valuation(
                    &summary,
                    session.as_deref().unwrap_or_default(),
                    filter.valuation_both,
                ) {
                    Ok(mut val) => {
                        val["drawdown"] = json!(draw);
                        evidence = val;
                    }
                    Err(why) => {
                        funnel.reject(why);
                        if summary["closeValuation"]["date"].as_str() != session.as_deref() {
                            funnel.refresh(code);
                        }
                        continue;
                    }
                }
                funnel.remaining[2] += 1;
            }
            let rank = ranked(code);
            if (filter.steady || floor.is_some() || filter.rank_percent.is_some())
                && (!basis.fresh || rank.is_none())
            {
                funnel.reject(if !basis.fresh {
                    "最近收盘日待核实"
                } else {
                    "无有效原值博率"
                });
                continue;
            }
            if floor.is_some_and(|min| rank.is_none_or(|r| r.net < min)) {
                funnel.reject("原值博率低于门槛");
                continue;
            }
            if rank.is_some_and(|r| !passes(r)) {
                funnel.reject(if rank_waiting {
                    "全市场分位待补齐"
                } else {
                    "未进入指定分位"
                });
                continue;
            }
            funnel.remaining[3] += 1;
            passed_odds += 1;
            if filter.level == "any" {
                rows.push(
                    json!({"code":code,"name":name,"odds":rank.map(|r|r.net),"marketRank":rank}),
                );
            } else {
                eligible.insert(code.clone(), evidence);
            }
        }
    }
    if filter.level == "any" {
        examined = roster.len();
        completed = roster.keys().filter(|code| ranked(code).is_some()).count();
        insufficient = examined - completed;
    } else if let Some(db) = read_only(&index_path(root))? {
        if daily {
            let stamp =
                daily_validation::stamp(market.as_ref(), session.as_deref().unwrap_or_default())?;
            summary = daily_validation::load(&db, &stamp)?;
        }
        let mut statement = db.prepare("SELECT code,family,state,study,fingerprint FROM structure_study WHERE version=? AND period=? AND session IS ? AND family IN ('market','coverage') ORDER BY code,family")?;
        let mut records = statement.query(params![VERSION, request.period, session])?;
        let mut seen = BTreeSet::new();
        while let Some(row) = records.next()? {
            let code: String = row.get(0)?;
            let Some(name) = roster.get(&code) else {
                continue;
            };
            if !seen.insert(code.clone()) {
                continue;
            }
            examined += 1;
            let family: String = row.get(1)?;
            let state: String = row.get(2)?;
            if family == "coverage" {
                if state == "failed" {
                    failed += 1;
                } else {
                    insufficient += 1;
                }
                continue;
            }
            if state == "insufficient" {
                insufficient += 1;
            } else {
                completed += 1;
            }
            if use_index && !eligible.contains_key(&code) {
                continue;
            }
            if !use_index && request.scope == "decline" && current {
                let Some(ten_day) = facts
                    .get(&code)
                    .filter(|v| reference.is_some() && v["base"].as_str() == reference.as_deref())
                    .and_then(|v| v["decline"].as_f64())
                else {
                    continue;
                };
                if ten_day <= 0.30 + 1e-9 {
                    continue;
                }
            } else if !use_index && request.scope == "decline" {
                let Some(reference) = reference.as_deref() else {
                    continue;
                };
                let Some((_, bytes)) = market_bars(market.as_ref(), &code)? else {
                    continue;
                };
                let daily = decode(&bytes)?;
                let Some((base, current)) = daily
                    .iter()
                    .find(|bar| bar.time == reference)
                    .zip(daily.last())
                else {
                    continue;
                };
                if current.close / base.close >= 0.70 {
                    continue;
                }
            }
            if !use_index {
                in_scope += 1;
            }
            if !filter.history && state == "no_signal" {
                no_signal += 1;
                continue;
            }
            if !filter.history && state == "candidate" {
                let mut study: Study = serde_json::from_str(row.get_ref(3)?.as_str()?)?;
                if let Some(event) = study.events.iter_mut().find(|e| {
                    (e.kind == "二买" || daily && structure::is_daily_buy(&e.kind)) && e.state == "观察" && Some(&e.confirmed) == session.as_ref()
                }) {
                    let odds = ranked(&code).map(|r| r.net);
                    if event.net.is_none_or(|net| net < 2.) {
                        funnel.technical += 1;
                    }
                    let draw = if daily && filter.oversold {
                        facts.get(&code).and_then(|f| f[window.as_str()].as_f64())
                    } else if filter.drawdown_window == 250 {
                        event.drawdown250
                    } else {
                        event.drawdown
                    };
                    if (!filter.oversold || draw.is_some_and(|v| v + 1e-11 >= filter.drawdown))
                        && (use_index || floor.is_none_or(|min| odds.is_some_and(|v| v > min)))
                        && (filter.window != "today" || event.confirmed == clock.date().to_string())
                    {
                        if daily {
                            let reason = if !current || !basis.fresh && filter.window!="last" {
                                "收盘行情待更新，仅供复盘"
                            } else if let Some(summary) = &summary {
                                let Some((date, bytes)) = market_bars(market.as_ref(), &code)?
                                else {
                                    continue;
                                };
                                if date != event.confirmed
                                    || format!("{:x}", Sha256::digest(&bytes))
                                        != row.get_ref(4)?.as_str()?
                                {
                                    continue;
                                }
                                match daily_validation::grade(
                                    root,
                                    name,
                                    event,
                                    &decode(&bytes)?,
                                    summary,
                                ) {
                                    Ok(()) => {
                                        if !basis.fresh {
                                            event.level="B".into();
                                            event.state="历史回放".into();
                                            event.reason=format!("{} 缓存形态，仅供复盘。{}",date,event.reason);
                                        } else {
                                            daily_grades.push(event.clone());
                                        }
                                        let select = match filter.level.as_str() {
                                            "bplus" => event.level == "B+",
                                            "b" => event.level == "B",
                                            _ => true,
                                        };
                                        if !select
                                            || filter.executable
                                            || filter.positive_only && event.daily_consistent != Some(true)
                                        {
                                            continue;
                                        }
                                        rows.push(json!({"code":code,"name":name,"signal":event,"odds":odds,"marketRank":ranked(&code)}));
                                        continue;
                                    }
                                    Err(reason) => reason,
                                }
                            } else {
                                "正在汇总全市场日线回放"
                            };
                            event.reason = reason.into();
                            funnel.reject(reason);
                        }
                        observations
                            .push(json!({"code":code,"name":name,"signal":event,"odds":odds}));
                    }
                }
                continue;
            }
            if !filter.steady && state != "complete" && !filter.history {
                continue;
            }
            let study: Study = serde_json::from_str(row.get_ref(3)?.as_str()?)?;
            if filter.steady
                && study.events.iter().any(|event| {
                    event.confirmed == session.as_deref().unwrap_or_default()
                        && event.kind == "二买"
                        && event.net.is_some_and(|n| n < 2.0)
                })
            {
                funnel.technical += 1;
            }
            if state != "complete" && !filter.history {
                continue;
            }
            let mut qualified: Vec<&Signal> = study
                .events
                .iter()
                .filter(|event| {
                    let selected = match filter.level.as_str() {
                        "bplus" => event.level == "B+",
                        "b" => event.level == "B",
                        _ => matches!(event.level.as_str(), "B" | "B+"),
                    };
                    if !selected {
                        return false;
                    }
                    let drawdown = if filter.drawdown_window == 250 {
                        event.drawdown250
                    } else {
                        event.drawdown
                    };
                    if (!filter.history && event.state != "已确认")
                        || filter.history && !matches!(event.state.as_str(), "已过期" | "已失效")
                        || filter.executable && !event.executable
                        || (filter.oversold
                            && (event.kind != "二买"
                                || drawdown.is_none_or(|value| value < filter.drawdown)))
                    {
                        return false;
                    }
                    let date = event.confirmed.get(..10).unwrap_or_default();
                    match filter.window.as_str() {
                        "active" => true,
                        "today" => {
                            sessions.contains(date) && date == now().format("%Y-%m-%d").to_string()
                        }
                        _ => sessions.contains(date),
                    }
                })
                .collect();
            qualified.sort_by(|a, b| b.confirmed.cmp(&a.confirmed));
            for event in qualified
                .into_iter()
                .take(if filter.history { usize::MAX } else { 1 })
            {
                if filter.history {
                    // An expired event has no right to today's reference. Use only a distribution
                    // actually published by its confirmation time.
                    let stamp =
                        NaiveDateTime::parse_from_str(&event.confirmed_at, "%Y-%m-%d %H:%M:%S")
                            .ok()
                            .or_else(|| cutoff(&event.confirmed));
                    let historical = if let Some(stamp) = stamp {
                        let time = (stamp - chrono::Duration::hours(8)).and_utc().to_rfc3339();
                        market_odds::historical(root, &code, &time)?
                    } else {
                        Value::Null
                    };
                    let rank = &historical["rows"][code.as_str()];
                    let odds = rank["net"].as_f64();
                    if odds.is_none() {
                        funnel.reject("确认时未留存可比收盘排名");
                    }
                    if floor.is_some_and(|min| {
                        odds.is_none_or(|value| if use_index { value < min } else { value <= min })
                    }) {
                        continue;
                    }
                    if filter.rank_percent.is_some_and(|p| {
                        !market_odds::allowed_rank(
                            rank["rank"].as_u64().map(|v| v as usize),
                            historical["header"]["valid"].as_u64().unwrap_or(0) as usize,
                            p,
                        )
                    }) {
                        continue;
                    }
                    rows.push(json!({"code":code,"signal":event,"name":name,"odds":odds,
                        "marketRank":rank,"past":{"header":historical["header"],"fresh":true,"complete":true}}));
                    continue;
                }
                let market_rank = ranked(&code);
                let odds = if use_index {
                    market_rank.map(|r| r.net)
                } else {
                    let rank: Option<String> = if let Some(db) = market.as_ref() {
                        db.query_row("SELECT payload FROM market_rank WHERE scope='market' AND code=? LIMIT 1",
                            [&code],|row|row.get(0)).optional()?
                    } else {
                        None
                    };
                    let legacy = rank
                        .map(|s| serde_json::from_str::<Value>(&s))
                        .transpose()?;
                    let odds = legacy
                        .filter(|v| v["date"].as_str() == session.as_deref())
                        .and_then(|v| v["net"].as_f64());
                    if filter
                        .ratio
                        .is_some_and(|min| odds.is_none_or(|n| n <= min))
                    {
                        continue;
                    }
                    odds
                };
                let risk;
                {
                    if !basis.fresh || !current {
                        continue;
                    }
                    let fingerprint: String = row.get(4)?;
                    if request.period == "day"
                        && (event.confirmed.as_str() != session.as_deref().unwrap_or_default()
                            || market_bars(market.as_ref(), &code)?.is_none_or(|(day, bytes)| {
                                Some(day.as_str()) != session.as_deref()
                                    || format!("{:x}", Sha256::digest(bytes)) != fingerprint
                            }))
                    {
                        continue;
                    }
                    if event.expires.as_deref().is_some_and(|end| {
                        cutoff(end)
                            .or_else(|| {
                                NaiveDateTime::parse_from_str(end, "%Y-%m-%d %H:%M:%S").ok()
                            })
                            .is_none_or(|end| end <= clock)
                    }) {
                        continue;
                    }
                    funnel.remaining[4] += 1;
                    match steady::risk(root, &code, name, clock) {
                        Ok(info) => risk = info,
                        Err(why) => {
                            funnel.reject(why);
                            continue;
                        }
                    }
                    funnel.remaining[5] += 1;
                    if filter.steady
                        && (event
                            .out_of_sample_lower
                            .is_none_or(|v| !(0.0..=1.0).contains(&v))
                            || event.out_of_sample_mean.is_none_or(|v| v <= 0.0)
                            || event
                                .statistics
                                .as_ref()
                                .is_none_or(|stats| stats.settled == 0))
                    {
                        funnel.reject("缺有效样本外统计");
                        continue;
                    }
                    funnel.remaining[6] += 1;
                }
                rows.push(json!({"code":code,"signal":event,"name":name,"odds":odds,"marketRank":market_rank,
                    "evidence":eligible.get(&code),"risk":risk}));
            }
        }
    }
    if filter.steady {
        steady::score(&mut rows);
        let blocked = funnel.remaining[3].saturating_sub(funnel.remaining[4]);
        if blocked > 0 {
            funnel
                .rejected
                .insert("没有当前有效且验证通过的 B / B+", blocked);
        }
    }
    let metric = |row: &Value, key: &str| {
        row["signal"]["statistics"][key]
            .as_f64()
            .unwrap_or(f64::NEG_INFINITY)
    };
    rows.sort_by(|a, b| {
        let code = a["code"].as_str().cmp(&b["code"].as_str());
        if filter.sort == "rank" {
            let rank = |row: &Value| row["marketRank"]["rank"].as_u64().unwrap_or(u64::MAX);
            return rank(a).cmp(&rank(b)).then(code);
        }
        let level = b["signal"]["level"]
            .as_str()
            .cmp(&a["signal"]["level"].as_str());
        if filter.steady && filter.sort != "odds" {
            return b["score"]
                .as_f64()
                .partial_cmp(&a["score"].as_f64())
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(level)
                .then(metric(b, "settled").total_cmp(&metric(a, "settled")))
                .then(code);
        }
        let order = if filter.sort == "odds" {
            b["odds"]
                .as_f64()
                .unwrap_or(f64::NEG_INFINITY)
                .total_cmp(&a["odds"].as_f64().unwrap_or(f64::NEG_INFINITY))
        } else {
            b["signal"]["executable"]
                .as_bool()
                .cmp(&a["signal"]["executable"].as_bool())
                .then(level)
                .then(metric(b, "wilson").total_cmp(&metric(a, "wilson")))
                .then(metric(b, "mean").total_cmp(&metric(a, "mean")))
        };
        order
            .then(
                b["signal"]["confirmed"]
                    .as_str()
                    .cmp(&a["signal"]["confirmed"].as_str()),
            )
            .then(code)
    });
    observations.sort_by(|a, b| {
        b["signal"]["net"]
            .as_f64()
            .unwrap_or_default()
            .total_cmp(&a["signal"]["net"].as_f64().unwrap_or_default())
    });
    let seen = examined.max(reviewed.min(roster.len()));
    if use_index
        && meta(market.as_ref(), "market_odds_generation")?.as_ref()
            != basis.header.as_ref().and_then(|h| h.get("generation"))
        && current
    {
        return Err("行情基准已变化，等待更新索引".into());
    }
    let archive_failed = remember_daily_grades(root, &daily_grades).is_err();
    Ok(
        json!({"total":roster.len(),"scopeCount":in_scope,"reviewed":seen,"completed":completed,"insufficient":insufficient,
        "failed":failed,"pending":roster.len().saturating_sub(seen),"rows":rows,"session":session,"version":VERSION,
        "observations":observations,"noSignal":no_signal,"dailySummary":summary,"archiveFailed":archive_failed,
        "header":basis.header,"previous":basis.previous,"fresh":basis.fresh,"complete":basis.complete,
        "rankWaiting":rank_waiting,"rankCount":rank_count,"rankCutoff":rank_cutoff,"passedOdds":passed_odds,
        "remaining":funnel.remaining,"rejected":funnel.rejected,"refresh":funnel.refresh,"technical":funnel.technical,
        "checked":clock.format("%Y-%m-%d %H:%M:%S").to_string(),"weights":steady::WEIGHTS}),
    )
}
