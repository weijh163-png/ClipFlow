//! Daily close validation. Only evidence available before entry may enter the frozen cohort.
use super::structure::{statistics, BuyValidation, Replay};
use super::*;
use chrono::Datelike;
use serde::Serialize;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Input {
    raw: Vec<Bar>,
    m60: Vec<Bar>,
    m15: Vec<Bar>,
    quote: Value,
    market: Option<f64>,
    industry: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Case {
    board: String,
    industry: String,
    features: [f64; 9],
    stop: f64,
    target: f64,
    ceiling: f64,
    close: f64,
}

impl Case {
    fn similarity(&self, other: &Self) -> f64 {
        if self.board != other.board {
            return 0.;
        }
        // Same daily second-entry structure and direction. Fixed scales, no future population statistics.
        let weights = [15., 10., 15., 7.5, 7.5, 10., 10., 3., 3.];
        let widths = [0.2, 0.08, 0.10, 0.5, 0.5, 1.5, 0.10, 2., 2.];
        let mut points = 10.
            + if self.industry == other.industry {
                4.
            } else {
                0.
            };
        for i in 0..weights.len() {
            points += weights[i]
                * (1. - (self.features[i] - other.features[i]).abs() / widths[i]).max(0.);
        }
        points
    }
}

fn input(market: &Connection, code: &str, day: &str) -> Result<Input> {
    let blob: Option<Vec<u8>> = market
        .query_row(
            "SELECT payload FROM buy_inputs WHERE code=? AND session=?",
            params![code, day],
            |row| row.get(0),
        )
        .optional()?;
    Ok(blob
        .and_then(|bytes| {
            serde_json::from_reader(ZlibDecoder::new(bytes.as_slice()).take(4_000_000)).ok()
        })
        .unwrap_or_default())
}

fn weekly(bars: &[Bar]) -> Vec<Bar> {
    let mut out = Vec::<Bar>::new();
    let mut week = None;
    for b in bars {
        let Some(t) = cutoff(&b.time) else {
            continue;
        };
        if week != Some(t.iso_week()) {
            out.push(b.clone());
            week = Some(t.iso_week());
        } else if let Some(w) = out.last_mut() {
            w.high = w.high.max(b.high);
            w.low = w.low.min(b.low);
            w.close = b.close;
            w.volume += b.volume;
            w.time = b.time.clone();
        }
    }
    out
}

// Tencent minute series ending at 15:00 are labelled by the close. The common
// chart checker expects opening timestamps, and adds exactly one interval.
fn opening_stamps(bars: Vec<Bar>, minutes: i64, day: &str) -> Vec<Bar> {
    if bars.last().is_none_or(|b| b.time != format!("{day} 15:00")) {
        return Vec::new();
    }
    bars.into_iter()
        .filter_map(|mut bar| {
            let end = NaiveDateTime::parse_from_str(&bar.time, "%Y-%m-%d %H:%M").ok()?;
            bar.time = (end - chrono::Duration::minutes(minutes))
                .format("%Y-%m-%d %H:%M")
                .to_string();
            Some(bar)
        })
        .collect()
}

fn capture(event: &Signal, bars: &[Bar], data: &Input, summary: &Value) -> Option<Case> {
    let last = bars.last()?;
    let raw = data.raw.last()?;
    let val = &summary["closeValuation"];
    if bars.len() < 120
        || raw.time != event.confirmed
        || !raw.valid()
        || raw.volume <= 0.
        || (last.close - raw.close).abs() > 0.005
        || val["date"] != event.confirmed
        || val["stale"] != false
        || val["earning"] != true
        || data.quote["is_stale"] != false
        || data.quote["provider_time"].as_str()?.get(..10)? != event.confirmed
        || (data.quote["price"].as_f64()? - raw.close).abs() > 0.005
    {
        return None;
    }
    let metric = |name: &str| {
        let v = &val["windows"][name];
        if v["complete"] != true || v["count"].as_u64()? < 750 {
            return None;
        }
        v["percentile"].as_f64().filter(|n| (0.0..=1.0).contains(n))
    };
    let code = &event.code;
    let board = if code.starts_with("68") {
        "科创"
    } else if code.starts_with("30") {
        "创业"
    } else if code.starts_with("92") {
        "北交"
    } else {
        "主板"
    };
    let vol = bars[bars.len() - 21..bars.len() - 1]
        .iter()
        .map(|v| v.volume)
        .sum::<f64>()
        / 20.;
    let cap = data.quote["mcap_yi"].as_f64()?;
    let liquidity = data.quote["amount_wan"].as_f64()?;
    let industry = data.industry.clone().filter(|s| !s.is_empty())?;
    if vol <= 0. || cap <= 0. || liquidity <= 0. || last.close > event.ceiling? {
        return None;
    }
    Some(Case {
        board: board.into(),
        industry,
        features: [
            event.drawdown?,
            1. - event.stop? / last.close,
            last.close / bars[bars.len() - 21].close - 1.,
            metric("pe5")?,
            metric("pb5")?,
            last.volume / vol,
            data.market?,
            cap.ln(),
            liquidity.ln(),
        ],
        stop: event.stop?,
        target: event.target?,
        ceiling: event.ceiling?,
        close: raw.close,
    })
}

// Missing daily price limits or an adjustment across the holding period cannot be inferred from today's quote.
fn settle(db: &Connection, market: &Connection, day: &str) -> Result<()> {
    let mut stmt=db.prepare("SELECT code,session,snapshot FROM buy_cases WHERE version=? AND state='pending' AND session<?")?;
    let pending = stmt
        .query_map(params![VERSION, day], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let calendar = market_bars(Some(market), "600000")?
        .map(|(_, blob)| decode(&blob))
        .transpose()?
        .unwrap_or_default();
    for (code, start, json) in pending {
        let case: Case = serde_json::from_str(&json)?;
        let raw = input(market, &code, day)?.raw;
        let Some(at) = raw.iter().position(|bar| bar.time == start) else {
            continue;
        };
        let (mut replay, end) =
            structure::simulate(&raw, at, case.stop, case.target, case.ceiling, 20);
        if replay.status == "pending" {
            continue;
        }
        let Some((through, blob)) = market_bars(Some(market), &code)? else {
            continue;
        };
        if through != day {
            continue;
        }
        let adjusted = decode(&blob)?;
        let mut daily = calendar.iter().filter(|b| b.time > start);
        let mut complete = (case.close - raw[at].close).abs() < 0.005;
        let mut previous = None;
        for bar in &raw[at..=end] {
            let limits: Option<(f64, f64)> = market
                .query_row(
                    "SELECT down,up FROM buy_limits WHERE code=? AND session=?",
                    params![code, bar.time],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let adj = adjusted.iter().find(|b| b.time == bar.time);
            let factor = adj.map(|b| b.close / bar.close);
            if !bar.valid()
                || factor.is_none()
                || previous
                    .zip(factor)
                    .is_some_and(|(a, b): (f64, f64)| (a / b - 1.).abs() > 0.002)
                || bar.time != start && daily.next().is_none_or(|d| d.time != bar.time)
                || limits.is_none_or(|(low, high)| {
                    bar.low < low
                        || bar.high > high
                        || replay.entered.as_ref() == Some(&bar.time) && bar.open >= high
                        || replay.exited.as_ref() == Some(&bar.time) && bar.open <= low
                })
            {
                complete = false;
                break;
            }
            previous = factor;
        }
        if !complete {
            replay.status = "missing".into();
            replay.net_return = None;
            replay.draw = None;
            replay.reason = "停牌、复权变化或成交限制未核清，不计入统计".into();
        }
        db.execute("UPDATE buy_cases SET state=?,replay=? WHERE version=? AND code=? AND session=? AND state='pending'",
            params![replay.status,serde_json::to_string(&replay)?,VERSION,code,start])?;
    }
    Ok(())
}

fn validate(db: &Connection, day: &str, case: Option<&Case>) -> Result<BuyValidation> {
    let mut matched = Vec::new();
    let mut forward = Vec::new();
    let mut grouped = Vec::new();
    if let Some(current) = case {
        let mut stmt=db.prepare("SELECT session,snapshot,replay FROM buy_cases WHERE version=? AND session<? AND state='settled' ORDER BY session,code")?;
        let mut rows = stmt.query(params![VERSION, day])?;
        let mut last_day = String::new();
        let mut weeks = BTreeSet::new();
        let mut boundary = None;
        while let Some(row) = rows.next()? {
            let date: String = row.get(0)?;
            if last_day == date {
                continue;
            }
            let old: Case = serde_json::from_str(row.get_ref(1)?.as_str()?)?;
            if current.similarity(&old) < 80. {
                continue;
            }
            let replay: Replay = serde_json::from_str(row.get_ref(2)?.as_str()?)?;
            if replay.exited.as_deref().is_none_or(|end| end >= day) {
                continue;
            }
            // One observation per day across all industries. One per week for the second Wilson bound.
            if let Some(t) = cutoff(&date) {
                let week = t.iso_week();
                if weeks.insert((week.year(), week.week())) {
                    grouped.push(replay.clone());
                }
            }
            if matched.len() < 70 {
                boundary = boundary.max(replay.exited.clone());
            } else if boundary.as_ref().is_some_and(|end| end < &date) {
                forward.push(replay.clone());
            }
            matched.push(replay);
            last_day = date;
        }
    }
    let out = statistics(&forward);
    let mut windows = [(0, None); 2];
    for (item, chunk) in windows.iter_mut().zip(forward.rchunks(30)) {
        *item = (chunk.len(), statistics(chunk).mean);
    }
    Ok(BuyValidation {
        point_in_time_complete: case.is_some(),
        weekly_allowed: false,
        minute60_confirmed: false,
        minute15_confirmed: false,
        minute5_confirmed: false,
        risk_clear: false,
        quote_fresh: false,
        independently_matched: matched.len(),
        historical: statistics(&matched),
        grouped_lower: statistics(&grouped).wilson,
        out_of_sample_count: out.settled,
        out_of_sample_lower: out.wilson,
        out_of_sample_mean: out.mean,
        stability_windows: windows,
    })
}

fn active(db: &Connection, day: &str) -> Result<Vec<(String, String, Study)>> {
    let mut stmt=db.prepare("SELECT code,fingerprint,study FROM structure_study
        WHERE version=? AND session=? AND period='day' AND family='market' AND state IN ('candidate','complete')")?;
    let mut rows = stmt.query(params![VERSION, day])?;
    let mut active = Vec::new();
    while let Some(row) = rows.next()? {
        let study: Study = serde_json::from_str(row.get_ref(2)?.as_str()?)?;
        if study.events.iter().any(|e| {
            e.confirmed == day
                && e.kind == "二买"
                && e.net.is_some_and(|n| n >= 2.)
                && matches!(e.state.as_str(), "观察" | "已确认")
        }) {
            active.push((row.get(0)?, row.get(1)?, study));
        }
    }
    Ok(active)
}

pub(super) fn targets(root: &Path, day: &str) -> Result<Value> {
    let db = writer(root)?;
    let candidates: Vec<_> = active(&db, day)?.into_iter().map(|entry| entry.0).collect();
    let mut stmt = db.prepare(
        "SELECT DISTINCT code FROM buy_cases WHERE version=? AND state='pending' AND session<?",
    )?;
    let tracking = stmt
        .query_map(params![VERSION, day], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(
        json!({"market":"evidence","session":day,"candidates":candidates,"tracking":tracking,"quote_only":true,"api_key":""}),
    )
}

pub(super) fn finish(root: &Path, day: &str) -> Result<()> {
    let Some(market) = read_only(&root.join("market-library/daily.sqlite3"))? else {
        return Ok(());
    };
    if !market.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='buy_inputs')",
        [],
        |row| row.get::<_, bool>(0),
    )? || meta(Some(&market), "latest_session")?
        .as_ref()
        .and_then(Value::as_str)
        != Some(day)
    {
        return Ok(());
    }
    let mut db = writer(root)?;
    settle(&db, &market, day)?;
    let basis = market_odds::snapshot(root, Some(&[]))?;
    let as_of = cutoff(day).ok_or("无效交易日")?;
    let mut next = as_of.date() + chrono::Duration::days(1);
    while next.weekday().num_days_from_monday() >= 5 {
        next += chrono::Duration::days(1);
    }
    let deadline = next.and_hms_opt(9, 15, 0).unwrap();
    for (code, hash, mut study) in active(&db, day)? {
        let Some((through, blob)) = market_bars(Some(&market), &code)? else {
            continue;
        };
        if through != day || format!("{:x}", Sha256::digest(&blob)) != hash {
            continue;
        }
        let bars = decode(&blob)?;
        let mut data = input(&market, &code, day)?;
        let Some(event) = study.events.iter_mut().find(|e| {
            e.kind == "二买" && e.confirmed == day && matches!(e.state.as_str(), "观察" | "已确认")
        }) else {
            continue;
        };
        let series = BTreeMap::from([
            ("week".into(), weekly(&bars)),
            (
                "m60".into(),
                opening_stamps(std::mem::take(&mut data.m60), 60, day),
            ),
            (
                "m15".into(),
                opening_stamps(std::mem::take(&mut data.m15), 15, day),
            ),
        ]);
        study.checks = structure::current_checks(&series, as_of);
        let summary = steady::summary(root, &code).unwrap_or_default();
        let risk = steady::risk(root, &code, "", now());
        let case = capture(event, &bars, &data, &summary);
        let mut validation = validate(&db, day, case.as_ref())?;
        let passed = |i: usize| study.checks[i].state == "通过";
        validation.weekly_allowed = passed(0);
        validation.minute60_confirmed = passed(1);
        validation.minute15_confirmed = passed(2);
        validation.risk_clear = risk.is_ok();
        validation.quote_fresh = basis.fresh
            && now() >= as_of
            && now() < deadline
            && basis.header.as_ref().is_some_and(|v| v["session"] == day);
        let mut why = Vec::new();
        if !validation.quote_fresh {
            why.push("收盘预案已过期或行情待更新".into());
        }
        if let Err(reason) = risk {
            why.push(reason.into());
        }
        for check in study.checks.iter().take(3).filter(|c| c.state != "通过") {
            why.push(format!("{}{}", check.name, check.state));
        }
        if case.is_none() {
            if data.raw.is_empty() || data.quote.is_null() {
                why.push("未核对原始成交价和收盘报价".into());
            }
            if data.industry.is_none() || data.market.is_none() {
                why.push("缺行业或同期市场走势".into());
            }
            if summary["closeValuation"]["date"] != day
                || ["pe5", "pb5"]
                    .iter()
                    .any(|key| summary["closeValuation"]["windows"][*key]["complete"] != true)
            {
                why.push("五年估值样本不足或日期未对齐".into());
            }
            if why.is_empty() {
                why.push("价格区间或历史特征未核清".into());
            }
        }
        let overlap: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM buy_cases WHERE version=? AND code=? AND session<? AND
            (state='pending' OR json_extract(replay,'$.exited')>=?))",
            params![VERSION, code, day, day],
            |r| r.get(0),
        )?;
        if overlap {
            why.push("与上次持有窗口重叠".into());
        }
        if why.is_empty() {
            if let Some(case) = case {
                db.execute("INSERT OR IGNORE INTO buy_cases(version,code,session,snapshot,state) VALUES(?,?,?,?,'pending')",
                    params![VERSION,code,day,serde_json::to_string(&case)?])?;
            }
        }
        let n = validation.independently_matched;
        if n < 100 || validation.out_of_sample_count < 30 {
            why.push(format!(
                "独立样本 {n}/100，样本外 {}/30",
                validation.out_of_sample_count
            ));
        }
        event.level = "观察".into();
        event.state = "观察".into();
        event.statistics = Some(validation.historical.clone());
        event.expires = Some(deadline.to_string());
        let state = if !overlap && structure::qualify(event, &validation) {
            "complete"
        } else {
            if why.is_empty() {
                why.push("历史盈利率、保守下限、净收益或尾部风险未达标".into());
            }
            event.reason = why.join("；");
            "candidate"
        };
        study.issue = event.reason.clone();
        if !data.raw.is_empty() {
            let raw = structure::examine(
                &code,
                exchange(&code),
                "day",
                data.raw,
                as_of,
                true,
                false,
                None,
            );
            study.research = structure::forward_research(&raw);
        }
        let tx = db.transaction()?;
        save(
            &tx,
            &code,
            "day",
            "market",
            &hash,
            Some(day),
            state,
            &mut study,
        )?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn buy_validation_cohort_and_vetoes() -> Result<()> {
    let db = Connection::open_in_memory()?;
    db.execute_batch("CREATE TABLE buy_cases(version TEXT, code TEXT, session TEXT, snapshot TEXT, state TEXT, replay TEXT)")?;
    let case = Case {
        board: "主板".into(),
        industry: "样本".into(),
        features: [0.2; 9],
        stop: 9.,
        target: 13.,
        ceiling: 10.,
        close: 10.,
    };
    let first = NaiveDate::from_ymd_opt(2020, 1, 1).unwrap();
    let mut last = first;
    for i in 0..155 {
        let day = first + chrono::Duration::days(7 * i);
        last = day + chrono::Duration::days(3);
        let replay = Replay {
            horizon: Some(20),
            status: "settled".into(),
            entered: Some((day + chrono::Duration::days(1)).to_string()),
            exited: Some(last.to_string()),
            net_return: Some(0.06),
            fill: None,
            draw: Some(-0.02),
            reason: "合成样本".into(),
        };
        for code in ["600001", "600002"] {
            db.execute(
                "INSERT INTO buy_cases VALUES(?,?,?,?,'settled',?)",
                params![
                    VERSION,
                    code,
                    day.to_string(),
                    serde_json::to_string(&case)?,
                    serde_json::to_string(&replay)?
                ],
            )?;
        }
    }
    let mut v = validate(&db, &last.to_string(), Some(&case))?;
    assert_eq!(v.independently_matched, 154); // same-day duplicates and the current exit excluded
    assert_eq!(v.out_of_sample_count, 84);
    v.weekly_allowed = true;
    v.minute60_confirmed = true;
    v.minute15_confirmed = true;
    v.quote_fresh = true;
    v.risk_clear = true;
    let level = |v: &BuyValidation, net| structure::buy_level(Some(v), Some(net), false);
    assert_eq!(level(&v, 2.5), Some("B+"));
    assert_eq!(level(&v, 2.), Some("B"));
    assert_eq!(level(&v, 1.99), None);
    v.risk_clear = false;
    assert_eq!(level(&v, 3.), None);
    v.risk_clear = true;
    v.minute60_confirmed = false;
    assert_eq!(level(&v, 3.), None);
    v.minute60_confirmed = true;
    v.out_of_sample_count = 29;
    assert_eq!(level(&v, 3.), None);
    assert_eq!(
        validate(&db, &last.to_string(), None)?.independently_matched,
        0
    );
    Ok(())
}
