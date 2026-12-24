//! Daily technical grades are independent of the live, point-in-time validation cohort.
//! Never insert reconstructed adjusted prices into buy_cases, or mark them executable.
use super::structure::{statistics, Costs, DailyReview, Replay, Stats};
use super::*;
use serde::Serialize;

const RULE: &str = "day-9-simple";
const MIN_NET: f64 = 1.5;
const MAX_DISTANCE: f64 = 0.08;
const WARMUP: usize = 60;
const HOLD: usize = 20;
const SIMPLE_WINDOW: usize = 120;
const SIMPLE_POSITION: f64 = 0.30;
const SIMPLE_NET: f64 = 2.0;

#[derive(Default, Deserialize, Serialize)]
struct Samples {
    from: String,
    bars: usize,
    signals: usize,
    qualified: usize,
    overlap: usize,
    pending: usize,
    unfilled: usize,
    trades: Vec<Trade>,
    patient: Vec<Trade>,
    simple: Vec<Trade>,
}

#[derive(Clone, Deserialize, Serialize)]
struct Trade {
    kind: String,
    date: String,
    horizon_end: String,
    priority: bool,
    replay: Replay,
}

#[derive(Default, Deserialize, Serialize)]
pub(super) struct Group {
    pub dates: usize,
    pub training_days: usize,
    pub test_days: usize,
    pub history_gross: Option<f64>,
    pub test_gross: Option<f64>,
    pub history: Stats,
    pub test: Stats,
    #[serde(rename = "historyDaily")]
    pub history_daily: Option<f64>,
    #[serde(rename = "testDaily")]
    pub test_daily: Option<f64>,
    pub split: String,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Summary {
    pub groups: BTreeMap<String, Group>,
    pub baseline: Group,
    pub priority: Group,
    pub patient: Group,
    pub simple: BTreeMap<String, Group>,
    pub stocks: usize,
    pub extended: usize,
    pub long_history: usize,
    pub bars: usize,
    pub signals: usize,
    pub qualified: usize,
    pub pending: usize,
    pub overlap: usize,
    pub unfilled: usize,
    pub settled: usize,
    pub from: String,
}

fn board(code: &str) -> &'static str {
    if code.starts_with("92") {
        "北交所"
    } else if code.starts_with("68") {
        "科创板"
    } else if code.starts_with("30") {
        "创业板"
    } else {
        "主板"
    }
}

pub(super) fn plan(
    signal: &mut Signal,
    bar: &Bar,
    seen: usize,
) -> std::result::Result<(f64, f64, f64), &'static str> {
    // Reprice cached structure events using the same quantity as the replay.
    let costs = Costs::daily(&signal.code);
    signal.ceiling = None;
    signal.replay = None;
    signal.screening = None;
    signal.net = signal
        .stop
        .zip(signal.target)
        .and_then(|(stop, target)| costs.ratio(bar.close, stop, target));
    match signal.kind.as_str() {
        "底部背驰" => return Err("下跌动能减弱，等回踩确认"),
        "回踩抬高" => return Err("回踩低点抬高，尚未收盘突破底部上沿"),
        "中枢回踩" => return Err("回踩守住震荡区，等待重新走强"),
        _ => {}
    }
    if seen < WARMUP {
        return Err("不足 60 根日线");
    }
    if !bar.valid() || bar.volume <= 0. || bar.high <= bar.low {
        return Err("收盘日无有效成交区间");
    }
    if signal.net.is_none_or(|n| n < MIN_NET) {
        return Err("技术净盈亏比不足 1.5 倍或目标无效");
    }
    let (stop, target) = signal.stop.zip(signal.target).ok_or("缺失效价或目标价")?;
    if stop >= bar.close || 1. - stop / bar.close > MAX_DISTANCE + 1e-9 {
        return Err("失效价不在收盘价下方 8% 以内");
    }
    let ceiling = costs
        .ceiling(stop, target, MIN_NET)
        .map(|p| p.min((stop / (1. - MAX_DISTANCE) * 100. + 1e-9).floor() / 100.))
        .filter(|p| bar.close <= *p + 1e-9)
        .ok_or("收盘价超出技术上限")?;
    signal.ceiling = Some(ceiling);
    let mut screening = costs.screening(bar);
    screening.patient_bid = screening
        .patient_bid
        .map(|bid| bid.min(ceiling))
        .filter(|bid| *bid > stop);
    signal.screening = Some(screening);
    Ok((stop, target, ceiling))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SimplePlan {
    stop: f64,
    target: f64,
    ceiling: f64,
    net: f64,
    position: f64,
}

// The exact same price and structure conditions are used for historical
// reconstruction and the current close. No future bars enter the percentile.
fn simple_plan(event: &mut Signal, bars: &[Bar]) -> std::result::Result<SimplePlan, &'static str> {
    if bars.len() < SIMPLE_WINDOW {
        return Err("近 120 个交易日日线不足");
    }
    let last = bars.last().unwrap();
    let window = &bars[bars.len() - SIMPLE_WINDOW..];
    let position = window
        .iter()
        .filter(|bar| bar.close <= last.close + 1e-9)
        .count() as f64
        / SIMPLE_WINDOW as f64;
    if position > SIMPLE_POSITION + 1e-9 {
        return Err("收盘价未进入近 120 日价格最低 30%");
    }
    let (stop, target, max_price) = plan(event, last, bars.len())?;
    let net = event
        .net
        .filter(|n| *n + 1e-9 >= SIMPLE_NET)
        .ok_or("扣费后的技术盈亏比不足 2 倍")?;
    let ceiling = Costs::daily(&event.code)
        .ceiling(stop, target, SIMPLE_NET)
        .map(|cap| cap.min(max_price))
        .filter(|cap| last.close <= *cap + 1e-9 && *cap > stop)
        .ok_or("当前价格超过买入上限")?;
    Ok(SimplePlan {
        stop,
        target,
        ceiling,
        net,
        position,
    })
}

pub(super) fn simple_decision(
    root: &Path,
    name: &str,
    event: &Signal,
    bars: &[Bar],
    summary: &Summary,
) -> Value {
    let waiting = |reason: &str| json!({"status":"wait","reason":reason});
    let fundamental = steady::summary(root, &event.code).unwrap_or_default();
    if [name, fundamental["name"].as_str().unwrap_or_default()]
        .iter()
        .any(|title| title.to_ascii_uppercase().contains("ST") || title.contains("退"))
        || fundamental["risk"] == "major"
    {
        return json!({"status":"sell","reason":"存在风险警示、退市线索或重大风险"});
    }
    let mut signal = event.clone();
    let plan = match simple_plan(&mut signal, bars) {
        Ok(plan) => plan,
        Err(reason) => return waiting(reason),
    };
    let mut result = json!({"status":"wait","reason":"尚无极简技术规则回放","plan":plan});
    let Some(group) = summary.simple.get(board(&event.code)) else {
        return result;
    };
    result["validation"] = json!({
        "training":group.history.settled,"holdout":group.test.settled,
        "trainMean":group.history.mean,"testMean":group.test.mean,
        "trainDayMean":group.history_daily,"testDayMean":group.test_daily,
        "win":group.test.win,"split":group.split
    });
    if let Some(reason) = validation_failure(group) {
        result["reason"] = json!(format!("极简技术规则回放：{reason}"));
        return result;
    }
    // The financial and announcement checks are current-only. The replay
    // does not have point-in-time fundamental data and cannot certify them.
    if let Err(reason) = steady::risk(root, &event.code, name, now()) {
        result["reason"] = json!(reason);
        return result;
    }
    let facts = &fundamental["fundamental"];
    if !facts["netProfit"].as_f64().is_some_and(|v| v > 0.)
        || !facts["operatingCash"].as_f64().is_some_and(|v| v > 0.)
    {
        result["reason"] = json!("需确认最近有效年报净利润和经营现金流均为正");
        return result;
    }
    result["status"] = json!("buy");
    result["reason"] = json!("低位企稳，净盈亏比达标，技术历史验证及当前财报风险检查通过");
    result
}

// For old chart bars only show what the price structure confirmed then. No
// backdating the current cohort, today's risk records or a profitable exit.
pub(super) fn chart_replay(study: &mut Study, bars: &[Bar]) {
    let conflicts: BTreeSet<_> = study
        .events
        .iter()
        .filter(|e| matches!(e.level.as_str(), "S" | "S+" | "风险"))
        .map(|e| e.confirmed.clone())
        .collect();
    let mut samples = Vec::new();
    let mut positions = BTreeMap::new();
    for e in &mut study.events {
        if !structure::is_daily_buy(&e.kind) || Some(&e.confirmed) == study.through.as_ref() {
            continue;
        }
        if conflicts.contains(&e.confirmed) {
            e.reason = "同日有卖出或风险信号".into();
            continue;
        }
        let Ok(i) = bars.binary_search_by(|b| b.time.cmp(&e.confirmed)) else {
            continue;
        };
        let (stop, target, limit) = match plan(e, &bars[i], i + 1) {
            Ok(values) => values,
            Err(reason) => {
                e.level = "结构".into();
                e.state = "历史结构".into();
                e.ceiling = None;
                e.replay = None;
                e.reason = reason.into();
                continue;
            }
        };
        e.level = "买形".into();
        e.state = "历史回放".into();
        e.ceiling = Some(limit);
        e.executable = false;
        e.reason = "收盘时达到日线形态与价位门槛，未使用今天的验证结果追认历史评级".into();
        let held = positions.entry(e.kind.clone()).or_insert(0);
        if i <= *held {
            e.replay = None;
            e.reason.push_str("，与前次持有期重叠");
            samples.push(Replay {
                horizon: Some(HOLD),
                status: "overlap".into(),
                entered: None,
                exited: None,
                fill: None,
                net_return: None,
                draw: None,
                reason: e.reason.clone(),
            });
            continue;
        }
        let (replay, end) = structure::simulate_daily(&e.code, bars, i, stop, target, limit, HOLD);
        if replay.entered.is_some() {
            *held = end;
        }
        e.replay = Some(replay.clone());
        samples.push(replay);
    }
    study.statistics = statistics(&samples);
}

fn reconstruct(code: &str, bars: &[Bar], as_of: NaiveDateTime) -> Samples {
    let mut result = Samples {
        from: bars[0].time.clone(),
        bars: bars.len(),
        ..Samples::default()
    };
    let mut events = structure::triggers(code, exchange(code), bars, as_of);
    let conflicts: BTreeSet<_> = events
        .iter()
        .filter(|e| matches!(e.level.as_str(), "S" | "S+" | "风险"))
        .map(|e| e.confirmed.clone())
        .collect();
    let mut positions = BTreeMap::new();
    let mut patient_positions = BTreeMap::new();
    let mut simple_position_end = 0;
    let mut final_buy = BTreeMap::new();
    for (i, event) in events.iter().enumerate() {
        if structure::is_daily_buy(&event.kind) {
            final_buy.insert(event.confirmed.clone(), i);
        }
    }
    for (event_index, e) in events
        .iter_mut()
        .enumerate()
        .filter(|(_, e)| structure::is_daily_buy(&e.kind))
    {
        result.signals += 1;
        let Ok(i) = bars.binary_search_by(|b| b.time.cmp(&e.confirmed)) else {
            continue;
        };
        if conflicts.contains(&e.confirmed) {
            continue;
        }
        if i > simple_position_end
            && i + HOLD < bars.len() - 1
            && final_buy.get(&e.confirmed) == Some(&event_index)
        {
            if let Ok(plan) = simple_plan(&mut e.clone(), &bars[..=i]) {
                let (sample, end) = structure::simulate_daily(
                    code,
                    bars,
                    i,
                    plan.stop,
                    plan.target,
                    plan.ceiling,
                    HOLD,
                );
                if sample.entered.is_some() {
                    simple_position_end = end;
                }
                if let Some(trade) = settled(e, bars, i, sample) {
                    result.simple.push(trade);
                }
            }
        }
        let Ok((stop, target, ceiling)) = plan(e, &bars[i], i + 1) else {
            continue;
        };
        result.qualified += 1;
        // A different bid changes which trades overlap. Never select a subset
        // of baseline winners, and never use this research arm to upgrade a B.
        if i + HOLD < bars.len() - 1 {
            if let Some(bid) = e.screening.as_ref().and_then(|s| s.patient_bid) {
                let held = patient_positions.entry(e.kind.clone()).or_insert(0);
                if i > *held && bars[i + 1].open <= bid {
                    let (sample, end) =
                        structure::simulate_daily(code, bars, i, stop, target, bid, HOLD);
                    if sample.entered.is_some() {
                        *held = end;
                    }
                    if let Some(trade) = settled(e, bars, i, sample) {
                        result.patient.push(trade);
                    }
                }
            }
        }
        let held = positions.entry(e.kind.clone()).or_insert(0);
        if i <= *held {
            result.overlap += 1;
            continue;
        }
        // Require the full horizon before selecting outcomes, including fast losses and wins equally.
        if i + HOLD >= bars.len() - 1 {
            result.pending += 1;
            continue;
        }
        let (sample, end) =
            structure::simulate_daily(&e.code, bars, i, stop, target, ceiling, HOLD);
        if sample.entered.is_some() {
            *held = end;
        }
        if sample.status == "unfilled" {
            result.unfilled += 1;
        } else if let Some(trade) = settled(e, bars, i, sample) {
            result.trades.push(trade);
        } else {
            result.pending += 1;
        }
    }
    result
}

fn settled(e: &Signal, bars: &[Bar], i: usize, replay: Replay) -> Option<Trade> {
    if replay.status != "settled" || replay.exited.as_ref()? >= &bars.last()?.time {
        return None;
    }
    Some(Trade {
        kind: e.kind.clone(),
        date: e.confirmed.clone(),
        horizon_end: bars[i + HOLD].time.clone(),
        priority: e.screening.as_ref().is_some_and(|s| s.priority),
        replay,
    })
}

pub(super) fn stamp(market: Option<&Connection>, day: &str) -> Result<String> {
    Ok(format!(
        "{}:{}:equal-day:{}:{}:{}",
        VERSION,
        RULE,
        day,
        meta(market, "market_odds_generation")?.unwrap_or_default(),
        meta(market, "history_revision")?.unwrap_or_default()
    ))
}

pub(super) fn load(db: &Connection, stamp: &str) -> Result<Option<Summary>> {
    if !db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='day_summary')",
        [],
        |row| row.get::<_, bool>(0),
    )? {
        return Ok(None);
    }
    let value: Option<String> = db
        .query_row(
            "SELECT summary FROM day_summary WHERE version=? AND stamp=?",
            params![RULE, stamp],
            |r| r.get(0),
        )
        .optional()?;
    Ok(value.and_then(|s| serde_json::from_str(&s).ok()))
}

pub(super) fn index(
    db: &Connection,
    market: &Connection,
    code: &str,
    day: &str,
    bytes: &[u8],
    hash: &str,
    extended: bool,
    decoded_tail: Option<&[Bar]>,
) -> Result<()> {
    let archive: Option<(String, Vec<u8>)> = if extended {
        market
            .query_row(
                "SELECT digest,payload FROM daily_archive WHERE code=? AND through=? AND tail=?",
                params![code, day, hash],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
    } else {
        None
    };
    let (digest, source) = archive
        .as_ref()
        .map(|(key, blob)| (key.as_str(), blob.as_slice()))
        .unwrap_or((hash, bytes));
    let current:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM day_replay WHERE version=? AND code=? AND digest=? AND session=?)",
        params![RULE,code,digest,day],|r|r.get(0))?;
    if current {
        return Ok(());
    }
    let valid = |bars: &[Bar]| {
        bars.last().is_some_and(|b| b.time == day)
            && bars.iter().all(|b| b.valid() && b.volume >= 0.)
            && bars.windows(2).all(|pair| pair[0].time < pair[1].time)
    };
    // Reuse the tail that the current study already decoded. An extended archive
    // still needs its own digest, ordering and OHLC checks before we can use it.
    let archived = archive.is_some().then(|| decode(source).ok()).flatten();
    let fallback;
    let (bars, digest) = if let Some(full) = archived
        .as_deref()
        .filter(|bars| valid(bars) && format!("{:x}", Sha256::digest(source)) == digest)
    {
        (full, digest)
    } else {
        let tail = match decoded_tail {
            Some(bars) => bars,
            None => {
                fallback = decode(bytes).ok();
                let Some(bars) = fallback.as_deref() else {
                    return Ok(());
                };
                bars
            }
        };
        if !valid(tail) {
            return Ok(());
        }
        (tail, hash)
    };
    let result = reconstruct(code, bars, cutoff(day).ok_or("交易日无效")?);
    db.execute(
        "INSERT OR REPLACE INTO day_replay VALUES(?,?,?,?,?)",
        params![RULE, code, digest, day, serde_json::to_string(&result)?],
    )?;
    Ok(())
}

// Signals on one broad rally are correlated. Each confirmation date gets
// one vote here, independently of how many tickers appeared on that date.
fn equal_day_mean(dates: BTreeMap<String, (f64, usize)>) -> Option<f64> {
    let count = dates.len();
    (count > 0).then(|| dates.values().map(|(sum, n)| sum / *n as f64).sum::<f64>() / count as f64)
}

// Never admit a sample to the training period just because it lost (or
// reached the target) early. Purge its entire possible holding window.
fn split_date(trades: &[Trade]) -> String {
    let dates: BTreeSet<_> = trades.iter().map(|t| t.date.as_str()).collect();
    dates
        .iter()
        .nth(dates.len() * 7 / 10)
        .copied()
        .unwrap_or_default()
        .into()
}

fn summarize<'a>(trades: impl Iterator<Item = &'a Trade>, split: &str) -> Group {
    let mut train = Vec::new();
    let mut test = Vec::new();
    let mut train_days = BTreeMap::new();
    let mut test_days = BTreeMap::new();
    for trade in trades {
        let replay = &trade.replay;
        let (samples, days) = if trade.date.as_str() >= split {
            (&mut test, &mut test_days)
        } else if trade.horizon_end.as_str() < split
            && replay.exited.as_deref().is_some_and(|end| end < split)
        {
            (&mut train, &mut train_days)
        } else {
            continue;
        };
        if let Some(net) = replay.net_return {
            let entry = days.entry(trade.date.clone()).or_insert((0., 0usize));
            entry.0 += net;
            entry.1 += 1;
        }
        samples.push(replay.clone());
    }
    Group {
        dates: train_days.len() + test_days.len(),
        training_days: train_days.len(),
        test_days: test_days.len(),
        history_gross: gross_mean(&train),
        test_gross: gross_mean(&test),
        history: statistics(&train),
        test: statistics(&test),
        history_daily: equal_day_mean(train_days),
        test_daily: equal_day_mean(test_days),
        split: split.to_owned(),
    }
}

pub(super) fn publish(
    db: &Connection,
    day: &str,
    stamp: &str,
    universe: &BTreeMap<String, String>,
) -> Result<()> {
    let mut result = Summary::default();
    let mut groups = BTreeMap::<String, Vec<Trade>>::new();
    let mut patient = Vec::new();
    let mut simple = BTreeMap::<String, Vec<Trade>>::new();
    let mut stmt = db.prepare(
        "SELECT code,samples FROM day_replay WHERE version=? AND session=? ORDER BY code",
    )?;
    let mut cursor = stmt.query(params![RULE, day])?;
    while let Some(row) = cursor.next()? {
        let code: String = row.get(0)?;
        if !universe.contains_key(&code) {
            continue;
        }
        let data: Samples = serde_json::from_str(row.get_ref(1)?.as_str()?)?;
        result.stocks += 1;
        result.extended += usize::from(data.bars > 260);
        result.long_history += usize::from(data.bars >= 750);
        result.bars += data.bars;
        result.signals += data.signals;
        result.qualified += data.qualified;
        result.unfilled += data.unfilled;
        result.overlap += data.overlap;
        result.pending += data.pending;
        result.settled += data.trades.len();
        if result.from.is_empty() || result.from > data.from {
            result.from = data.from;
        }
        patient.extend(data.patient);
        simple
            .entry(board(&code).into())
            .or_default()
            .extend(data.simple);
        for trade in data.trades {
            groups
                .entry(format!("{} · {}", board(&code), trade.kind))
                .or_default()
                .push(trade);
        }
    }
    db.execute(
        "INSERT OR REPLACE INTO day_summary VALUES(?,?,?)",
        params![RULE, stamp, {
            let mut all = Vec::with_capacity(result.settled);
            for (name, mut trades) in groups {
                result
                    .groups
                    .insert(name, summarize(trades.iter(), &split_date(&trades)));
                all.append(&mut trades);
            }
            let split = split_date(&all);
            result.patient = summarize(patient.iter(), &split);
            for (name, trades) in simple {
                result
                    .simple
                    .insert(name, summarize(trades.iter(), &split_date(&trades)));
            }
            result.baseline = summarize(all.iter(), &split);
            result.priority = summarize(all.iter().filter(|t| t.priority), &split);
            serde_json::to_string(&result)?
        }],
    )?;
    Ok(())
}

fn positive(value: Option<f64>) -> bool {
    value.is_some_and(|v| v.is_finite() && v > 0.)
}

fn validation_failure(cohort: &Group) -> Option<&'static str> {
    let (train, test) = (&cohort.history, &cohort.test);
    if train.settled < 60 {
        return Some("前段不足 60 笔");
    }
    if test.settled < 20 {
        return Some("留出期不足 20 笔");
    }
    if cohort.dates < 30 {
        return Some("前后两段合计不足 30 个信号日");
    }
    if train.tail_draw.is_none_or(|v| !v.is_finite() || v < -0.15) {
        return Some("前段最差 5% 附近浮亏超 15% 或缺失");
    }
    if !profitable(train, test) {
        let gross_positive = positive(cohort.history_gross) && positive(cohort.test_gross);
        if gross_positive {
            return Some("毛收益为正，扣除费用和滑点后未过关");
        }
        return Some(match (positive(train.mean), positive(test.mean)) {
            (false, false) => "前后两段平均净收益均未转正",
            (false, true) => "前段平均净收益未转正",
            _ => "留出期平均净收益未转正",
        });
    }
    if !positive(cohort.history_daily) || !positive(cohort.test_daily) {
        return Some("按笔盈利，但按信号日平均未持续盈利");
    }
    None
}

fn gross_mean(samples: &[Replay]) -> Option<f64> {
    if samples.is_empty() {
        return None;
    }
    let sum = samples.iter().try_fold(0., |total, s| {
        let fill = s.fill.as_ref()?;
        Some(total + fill.exit / fill.open - 1.)
    })?;
    Some(sum / samples.len() as f64)
}

fn review<'a>(
    event: &mut Signal,
    summary: &'a Summary,
) -> std::result::Result<(String, &'a Group), &'static str> {
    let group = format!("{} · {}", board(&event.code), event.kind);
    let cohort = summary.groups.get(&group).ok_or("没有同类日线样本")?;
    let (train, test) = (&cohort.history, &cohort.test);
    event.statistics = Some(train.clone());
    event.out_of_sample_lower = test.wilson;
    event.out_of_sample_mean = test.mean;
    event.executable = false;
    event.daily_consistent = Some(positive(cohort.history_daily) && positive(cohort.test_daily));
    if let Some(screening) = event.screening.as_mut() {
        screening.review = Some(DailyReview {
            group: group.clone(),
            split: cohort.split.clone(),
            training: train.settled,
            holdout: test.settled,
            days: cohort.dates,
            train_day_mean: cohort.history_daily,
            test_day_mean: cohort.test_daily,
            train_gross: cohort.history_gross,
            test_gross: cohort.test_gross,
        });
    }
    if let Some(reason) = validation_failure(cohort) {
        event.level = "观察".into();
        event.state = "回放未通过".into();
        return Err(reason);
    }
    Ok((group, cohort))
}

// Stale snapshots may explain historical results, but can never award or
// persist a grade, nor use today's risk records in a past decision.
pub(super) fn review_cached(event: &mut Signal, summary: &Summary) {
    event.executable = false;
    event.level = "观察".into();
    event.state = "观察".into();
    let detail = review(event, summary).err().unwrap_or("当期可比样本盈利");
    event.reason = format!("缓存日期待更新，仅供回看 · {detail}");
}

pub(super) fn grade(
    root: &Path,
    name: &str,
    event: &mut Signal,
    bars: &[Bar],
    summary: &Summary,
) -> std::result::Result<(), &'static str> {
    let last = bars.last().ok_or("无日线")?;
    if event.confirmed != last.time
        || !structure::is_daily_buy(&event.kind)
        || !matches!(event.state.as_str(), "观察" | "已确认")
    {
        return Err("形态已失效");
    }
    plan(event, last, bars.len())?;
    let row = steady::summary(root, &event.code).unwrap_or_default();
    for title in [name, row["name"].as_str().unwrap_or_default()] {
        let text = title.to_ascii_uppercase();
        if text.contains("ST") || text.contains("退") || row["risk"] == "major" {
            return Err("风险警示、退市或重大风险");
        }
    }
    let (group, cohort) = review(event, summary)?;
    let (train, test) = (&cohort.history, &cohort.test);
    let risk = steady::risk(root, &event.code, name, now()).is_ok();
    let plus = risk
        && train.settled >= 100
        && test.settled >= 30
        && event.net.is_some_and(|n| n >= 2.)
        && test.tail_draw.is_some_and(|v| v >= -0.10);
    event.level = if plus { "B+" } else { "B" }.into();
    event.state = "日线通过".into();
    event.reason = format!(
        "{}同类后段 {} 笔，平均净收益 {:+.2}%，按信号日等权 {} · 仅作复核{}",
        group,
        test.settled,
        test.mean.unwrap() * 100.,
        cohort
            .test_daily
            .map_or_else(|| "样本不足".into(), |v| format!("{:+.2}%", v * 100.)),
        if risk {
            ""
        } else {
            " · 公告或财报未核清"
        }
    );
    Ok(())
}

fn profitable(history: &Stats, test: &Stats) -> bool {
    [history, test].iter().all(|s| positive(s.mean))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(i: usize, open: f64, high: f64, low: f64, close: f64) -> Bar {
        Bar {
            time: format!("2026-01-{i:02}"),
            open,
            high,
            low,
            close,
            volume: 1000.,
        }
    }

    #[test]
    fn cutoff_excludes_early_exits_and_positions_still_open() {
        let trade = |date: &str, horizon: &str, exit: &str| Trade {
            kind: "二买".into(),
            date: date.into(),
            horizon_end: horizon.into(),
            priority: true,
            replay: Replay {
                horizon: Some(HOLD),
                entered: Some(date.into()),
                exited: Some(exit.into()),
                status: "settled".into(),
                fill: None,
                net_return: Some(-0.01),
                draw: Some(-0.02),
                reason: String::new(),
            },
        };
        let rows = [
            trade("01", "21", "02"),
            trade("02", "22", "04"),
            trade("01", "21", "22"),
            trade("22", "42", "25"),
            trade("22", "42", "26"),
        ];
        let group = summarize(rows.iter(), "22");
        assert_eq!((group.history.settled, group.test.settled), (1, 2));
        assert_eq!((group.training_days, group.test_days), (1, 1));
    }

    #[test]
    fn priority_costs_and_close_strength_are_both_required() {
        let strong = bar(1, 20., 23., 19., 22.);
        let pick = Costs::daily("600000").screening(&strong);
        assert!(pick.priority && pick.round_trip > 0. && pick.round_trip < 0.01);
        assert!(
            !Costs::daily("600000")
                .screening(&bar(1, 20., 23., 19., 21.99))
                .priority
        );
        assert!(
            !Costs::daily("600000")
                .screening(&bar(1, 4., 5., 3., 5.))
                .priority
        );
    }

    #[test]
    #[ignore = "requires a folder of individual CODE.json adjusted daily arrays"]
    fn offline_priority_comparison() -> Result<()> {
        let folder = std::env::var("STOCK_REPLAY_FIXTURES")?;
        let mut all = Vec::new();
        let mut stocks = 0;
        let mut patient = Vec::new();
        let mut simple = Vec::new();
        for file in fs::read_dir(folder)? {
            let path = file?.path();
            let code = path.file_stem().unwrap().to_string_lossy();
            if !path.extension().is_some_and(|e| e == "json")
                || code.len() != 6
                || !code.bytes().all(|c| c.is_ascii_digit())
            {
                continue;
            }
            let bars: Vec<Bar> = serde_json::from_slice(&fs::read(&path)?)?;
            let end = cutoff(&bars.last().ok_or("empty fixture")?.time).unwrap();
            assert!(bars.windows(2).all(|p| p[0].time < p[1].time));
            stocks += 1;
            let samples = reconstruct(&code, &bars, end);
            all.extend(samples.trades);
            patient.extend(samples.patient);
            simple.extend(samples.simple);
        }
        assert!(!all.is_empty());
        println!("fixtures={stocks}");
        let check = summarize(patient.iter(), "");
        println!(
            "patient n={} mean={:?} daily={:?}",
            check.test.settled, check.test.mean, check.test_daily
        );
        let check = summarize(simple.iter(), "");
        println!(
            "simple n={} mean={:?} daily={:?}",
            check.test.settled, check.test.mean, check.test_daily
        );
        for priority in [false, true] {
            let cohort = summarize(all.iter().filter(|t| !priority || t.priority), "");
            println!(
                "priority={priority} n={} days={} mean={:.3}% daily={:.3}% win={:.2}% draw5={:.2}%",
                cohort.test.settled,
                cohort.test_days,
                cohort.test.mean.unwrap() * 100.,
                cohort.test_daily.unwrap() * 100.,
                cohort.test.win.unwrap() * 100.,
                cohort.test.tail_draw.unwrap() * 100.
            );
        }
        Ok(())
    }

    #[test]
    fn protection_uses_completed_lows_and_keeps_t_plus_one() {
        let bars = [
            bar(1, 99., 102., 94., 100.),
            bar(2, 100., 105., 98., 103.),
            bar(3, 104., 109., 101., 107.),
            bar(4, 106., 116., 99., 109.),
            bar(5, 105., 108., 102., 103.),
        ];
        let run =
            |bars: &[Bar]| structure::simulate_daily("600000", bars, 0, 94., 115., 101., 20).0;
        assert_eq!(run(&bars[..3]).status, "pending");
        let exit = run(&bars);
        assert_eq!(exit.exited.as_deref(), Some("2026-01-04"));
        assert_eq!(exit.net_return, run(&bars[..4]).net_return);
        let mut at_stop = bars.clone();
        at_stop[3].open = 101.;
        assert_eq!(exit.net_return, run(&at_stop).net_return);
        assert!(
            structure::simulate(&bars, 0, 94., 115., 101., 20)
                .0
                .net_return
                .unwrap()
                > 0.1
        );
        assert!(exit.net_return.is_some_and(|n| n > 0. && n < 0.01));
        let mut gap = bars.clone();
        gap[3].open = 99.;
        assert!(run(&gap).net_return.unwrap() < -0.01);
        let mut locked = bars.clone();
        locked[2] = bar(3, 95., 95., 95., 95.);
        locked[3] = bar(4, 102., 104., 97., 99.);
        assert_eq!(run(&locked).exited.as_deref(), Some("2026-01-04"));
        let mut first = bars.clone();
        first[1].low = 92.;
        assert!(run(&first[..2]).exited.is_none());
    }

    #[test]
    fn unavailable_exit_cannot_be_erased_by_a_rebound() {
        let mut bars = [
            bar(1, 99., 102., 94., 100.),
            bar(2, 100., 106., 92., 103.),
            bar(3, 99., 108., 98., 106.),
            bar(4, 110., 120., 101., 109.),
        ];
        let run =
            |bars: &[Bar]| structure::simulate_daily("688001", bars, 0, 94., 115., 101., 20).0;
        let early = run(&bars[..2]);
        assert_eq!(early.status, "pending");
        assert!(early.exited.is_none() && early.fill.is_none());
        let first = run(&bars);
        assert_eq!(first.exited.as_deref(), Some("2026-01-03"));
        let fill = first.fill.unwrap();
        assert!(fill.deferred);
        assert_eq!((fill.shares, fill.open, fill.exit), (200, 100., 99.));
        bars[1].low = 98.;
        bars[2] = bar(3, 93., 93., 93., 93.);
        let delayed = run(&bars);
        assert_eq!(delayed.exited.as_deref(), Some("2026-01-04"));
        let fill = delayed.fill.unwrap();
        assert!(fill.deferred && fill.exit == 110.);
        assert!(delayed.draw.unwrap() < -0.07);
        bars[2] = bar(3, 100., 109., 80., 105.);
        let stopped = run(&bars);
        assert_eq!(stopped.fill.unwrap().exit, 98.);
        assert!(stopped.draw.unwrap() > -0.03);
    }

    #[test]
    fn fee_floor_and_bid_are_consistent_on_both_boards() {
        for (code, quantity) in [("600000", 100), ("688001", 200)] {
            let costs = Costs::daily(code);
            for price in [5., 10., 20., 100., 500.] {
                let bar = bar(1, price, price + 1., price - 1., price);
                let check = costs.screening(&bar);
                assert_eq!(check.shares, quantity);
                let stop = price * 0.95;
                let target = price * 1.2;
                let cap = costs.ceiling(stop, target, MIN_NET).unwrap();
                assert!(costs.ratio(cap, stop, target).unwrap() >= MIN_NET - 1e-12);
                assert!(costs.ratio(cap + 0.01, stop, target).unwrap() < MIN_NET);
                let Some(bid) = check.patient_bid else {
                    assert!(check.round_trip > 0.01);
                    continue;
                };
                let q = f64::from(quantity);
                let buy = |p: f64| p * q * 1.001 + (p * q * 1.001 * 0.0003).max(5.);
                let sell = price * q * 0.999;
                let cash = sell * (1. - 0.0005) - (sell * 0.0003).max(5.);
                assert!(buy(bid) <= cash + 1e-8 && buy(bid + 0.01) > cash);
            }
        }
    }

    #[test]
    fn rejection_reasons_distinguish_costs_signal_days_and_small_samples() {
        let mut g = Group {
            history: Stats {
                settled: 60,
                mean: Some(0.01),
                tail_draw: Some(-0.1),
                ..Default::default()
            },
            test: Stats {
                settled: 20,
                mean: Some(0.005),
                ..Default::default()
            },
            dates: 30,
            history_daily: Some(0.008),
            test_daily: Some(0.001),
            history_gross: Some(0.02),
            test_gross: Some(0.009),
            ..Default::default()
        };
        assert!(validation_failure(&g).is_none());
        g.test_daily = Some(-0.02);
        assert!(validation_failure(&g).unwrap().contains("信号日"));
        g.test.mean = Some(-0.001);
        assert!(validation_failure(&g).unwrap().contains("费用"));
        g.test_gross = Some(-0.01);
        assert!(validation_failure(&g).unwrap().contains("留出期"));
        g.test.settled = 19;
        assert!(validation_failure(&g).unwrap().contains("20 笔"));
    }

    #[test]
    fn profitable_cohort_can_pass_but_stale_prices_or_risk_never_upgrade_it() {
        // Synthetic positive control. No historical grades are created here.
        let mut bars = Vec::new();
        for i in 0..60 {
            let mut b = bar(1, 10., 10.1, 9.9, 10.);
            b.time = (NaiveDate::from_ymd_opt(2026, 1, 1).unwrap() + chrono::Duration::days(i))
                .to_string();
            bars.push(b);
        }
        let last = bars.last().unwrap();
        let sample: Signal = serde_json::from_value(json!({
            "id":"control", "version":"control", "exchange":"SH", "code":"688001",
            "period":"day", "kind":"二买", "level":"观察", "state":"观察",
            "confirmed":last.time,"occurred":bars[56].time,"changedAt":last.time,
            "stop":9.3,"entry":10.,"target":13.,"net":0.,"reason":"","evidence":""
        }))
        .unwrap();
        let mut summary = Summary::default();
        let key = "科创板 · 二买";
        summary.groups.insert(
            key.into(),
            Group {
                history: Stats {
                    settled: 60,
                    mean: Some(0.02),
                    tail_draw: Some(-0.05),
                    ..Default::default()
                },
                test: Stats {
                    settled: 20,
                    mean: Some(0.01),
                    ..Default::default()
                },
                dates: 30,
                history_daily: Some(0.01),
                test_daily: Some(0.01),
                ..Default::default()
            },
        );
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/control-no-risk-files");
        let mut event = sample.clone();
        grade(&root, "样本", &mut event, &bars, &summary).unwrap();
        assert_eq!(event.state, "日线通过");
        assert_eq!(event.level, "B");
        assert!(!event.executable);
        assert_eq!(event.ceiling, Some(10.10));
        assert_eq!(event.screening.as_ref().unwrap().shares, 200);
        review_cached(&mut event, &summary);
        assert_eq!(event.state, "观察");
        assert_eq!(event.level, "观察");
        assert!(grade(&root, "ST样本", &mut sample.clone(), &bars, &summary).is_err());
        summary.groups.get_mut(key).unwrap().test_daily = Some(0.);
        let mut bad = sample.clone();
        assert!(grade(&root, "样本", &mut bad, &bars, &summary).is_err());
        assert_eq!(bad.state, "回放未通过");
        assert_eq!(bad.daily_consistent, Some(false));
    }

    #[test]
    fn simple_grade_requires_price_validation_and_current_fundamentals() {
        let today = now();
        let day = today.date().to_string();
        let fetched = today.and_utc().timestamp() - 28800;
        let bars: Vec<Bar> = (0..120)
            .map(|index| {
                let price = if index == 119 { 10. } else { 12. };
                let mut candle = bar(1, price, price + 0.1, price - 0.1, price);
                candle.time = (today.date() - chrono::Duration::days(119 - index)).to_string();
                candle
            })
            .collect();
        let event: Signal = serde_json::from_value(json!({
            "id":"control","version":"control","exchange":"SH","code":"688001",
            "period":"day","kind":"二买","level":"观察","state":"观察",
            "confirmed":day,"occurred":bars[116].time,"changedAt":day,
            "stop":9.3,"entry":10.,"target":13.,"net":0.,"reason":"","evidence":""
        }))
        .unwrap();
        let plan = simple_plan(&mut event.clone(), &bars).unwrap();
        assert!(plan.position < 0.30 && plan.net >= 2. && plan.ceiling >= 10.);
        assert!(simple_plan(&mut event.clone(), &bars[1..]).is_err());
        let mut high = bars.clone();
        high[119].close = 12.;
        assert!(simple_plan(&mut event.clone(), &high).is_err());
        let mut summary = Summary::default();
        summary.simple.insert(
            "科创板".into(),
            Group {
                dates: 30,
                history: Stats {
                    settled: 60,
                    mean: Some(0.02),
                    tail_draw: Some(-0.05),
                    ..Stats::default()
                },
                test: Stats {
                    settled: 20,
                    mean: Some(0.01),
                    ..Stats::default()
                },
                history_daily: Some(0.02),
                test_daily: Some(0.01),
                ..Group::default()
            },
        );
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        assert_eq!(
            simple_decision(root, "样本", &event, &bars, &summary)["status"],
            "wait"
        );
        assert_eq!(
            simple_decision(root, "ST样本", &event, &bars, &summary)["status"],
            "sell"
        );
        let cache = root.join("cache/screen-v2");
        fs::create_dir_all(cache.join("notices")).unwrap();
        fs::create_dir_all(cache.join("summaries")).unwrap();
        fs::write(
            cache.join("notices/688001.json"),
            serde_json::to_vec(&json!({
                "fetched":fetched,"complete":true,"stale":false,"to":day,"findings":[]
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(cache.join("summaries/688001.json"),serde_json::to_vec(&json!({
            "code":"688001","name":"样本","risk":"clear","stale":false,"notices":{"fetched":fetched},
            "fundamental":{"asOf":day,"period":(today.date()-chrono::Duration::days(90)).to_string(),
                "netProfit":1000,"operatingCash":1000,"source":"synthetic"}
        })).unwrap()).unwrap();
        assert_eq!(
            simple_decision(root, "样本", &event, &bars, &summary)["status"],
            "buy"
        );
        summary.simple.get_mut("科创板").unwrap().test_daily = Some(-0.01);
        assert_eq!(
            simple_decision(root, "样本", &event, &bars, &summary)["status"],
            "wait"
        );
    }

    #[test]
    fn multiple_stocks_on_one_date_do_not_dominate() {
        let dates = BTreeMap::from([("day1".into(), (0.3, 10)), ("day2".into(), (-0.05, 1))]);
        assert!((equal_day_mean(dates).unwrap() + 0.01).abs() < 1e-10);
        assert!(equal_day_mean(BTreeMap::new()).is_none());
    }

    #[test]
    fn both_periods_must_be_profitable_after_costs() {
        let good = Stats {
            mean: Some(0.015),
            ..Default::default()
        };
        assert!(profitable(&good, &good));
        for mean in [None, Some(-0.001), Some(0.), Some(f64::NAN)] {
            let bad = Stats {
                mean,
                ..Default::default()
            };
            assert!(!profitable(&good, &bad));
            assert!(!profitable(&bad, &good));
        }
    }
}
