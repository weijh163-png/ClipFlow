use chrono::{Datelike, NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};

#[path = "buy_swings.rs"]
mod buy_swings;

pub const VERSION: &str = "structure-5-confirmed";
const HOLD: usize = 20;
const SLIP: f64 = 0.001;
const COMMISSION: f64 = 0.0003;
const MIN_COMMISSION: f64 = 5.0;
const SELL_DUTY_ASSUMPTION: f64 = 0.0005;

#[derive(Clone, Deserialize)]
pub struct Bar {
    pub time: String,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    #[serde(default)]
    pub volume: f64,
}

impl Bar {
    pub(super) fn valid(&self) -> bool {
        [self.open, self.high, self.low, self.close].iter().all(|p| p.is_finite() && *p > 0.0)
            && self.low <= self.open.min(self.close) && self.high >= self.open.max(self.close)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Side { Low, High }

#[derive(Clone, Copy)]
struct Pivot { at: usize, side: Side }

struct Zone {
    based_on: usize,
    low: f64,
    high: f64,
    crossed: Option<(Side, usize)>,
    used: bool,
}

fn overlapping_zone(bars: &[Bar], pivots: &[Pivot]) -> Option<Zone> {
    let last = pivots.get(pivots.len().checked_sub(4)?..)?;
    let mut low = f64::NEG_INFINITY;
    let mut high = f64::INFINITY;
    for pair in last.windows(2) {
        let price = |point: &Pivot| if point.side==Side::Low {bars[point.at].low} else {bars[point.at].high};
        let (first,second)=(price(&pair[0]),price(&pair[1]));
        low=low.max(first.min(second));
        high=high.min(first.max(second));
    }
    (high>low).then_some(Zone {based_on:last[3].at,low,high,crossed:None,used:false})
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Signal {
    pub id: String,
    pub code: String,
    pub exchange: String,
    pub version: String,
    pub period: String,
    pub kind: String,
    pub level: String,
    pub state: String,
    pub occurred: String,
    pub confirmed: String,
    #[serde(default)]
    pub confirmed_at: String,
    pub changed_at: String,
    pub anchor: Option<f64>,
    pub entry: Option<f64>,
    pub ceiling: Option<f64>,
    pub target: Option<f64>,
    pub stop: Option<f64>,
    pub net: Option<f64>,
    pub earliest: Option<String>,
    pub expires: Option<String>,
    #[serde(default)]
    pub executable: bool,
    pub evidence: String,
    pub reason: String,
    pub drawdown: Option<f64>,
    #[serde(default)]
    pub drawdown250: Option<f64>,
    pub statistics: Option<Stats>,
    pub out_of_sample_lower: Option<f64>,
    pub out_of_sample_mean: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily_consistent: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screening: Option<Screening>,
    pub replay: Option<Replay>,
    #[serde(default)]
    pub comparisons: Vec<Replay>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub raw: usize,
    pub settled: usize,
    pub pending: usize,
    pub unfilled: usize,
    pub missing: usize,
    pub overlap: usize,
    pub win: Option<f64>,
    pub wilson: Option<f64>,
    pub mean: Option<f64>,
    pub median: Option<f64>,
    pub avg_win: Option<f64>,
    pub avg_loss: Option<f64>,
    pub avg_draw: Option<f64>,
    pub tail_draw: Option<f64>,
    pub worst: Option<f64>,
    pub fill_rate: Option<f64>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Replay {
    #[serde(default)]
    pub horizon: Option<usize>,
    pub status: String,
    pub entered: Option<String>,
    pub exited: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<DailyFill>,
    pub net_return: Option<f64>,
    pub draw: Option<f64>,
    pub reason: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Study {
    #[serde(default)]
    pub from: Option<String>,
    pub through: Option<String>,
    pub events: Vec<Signal>,
    pub statistics: Stats,
    pub issue: String,
    #[serde(default)]
    pub checks: Vec<Check>,
    #[serde(default)]
    pub research: Option<Research>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all="camelCase")]
pub struct Research {
    pub from: Option<String>,
    pub through: String,
    pub full: Stats,
    pub forward: Stats,
    pub warmup: usize,
}

// Unadjusted same-stock research only. Never promote this to independent comparable evidence.
pub fn forward_research(study:&Study)->Option<Research>{
    const WARMUP:usize=30;
    let through=study.through.as_ref()?;
    let mut forward=Vec::new();
    for event in &study.events {
        let Some(replay)=event.replay.as_ref() else {continue};
        // statistics was frozen before the confirmation, including only earlier exits.
        if event.statistics.as_ref().is_none_or(|s|s.settled<WARMUP) {continue;}
        if replay.exited.as_ref().is_some_and(|end|end>through) {continue;}
        forward.push(replay.clone());
    }
    Some(Research{from:study.from.clone(),through:through.clone(),full:study.statistics.clone(),forward:statistics(&forward),warmup:WARMUP})
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    pub state: String,
    definition: String,
}

pub fn current_checks(series: &std::collections::BTreeMap<String, Vec<Bar>>, observed: NaiveDateTime) -> Vec<Check> {
    [("week","周线","比较最后两段的单位K线跌速，连续下跌且后段更快时否决"),
     ("m60","60分钟","右侧两根完成K确认低点抬高，收盘突破最近已确认反弹高点"),
     ("m15","15分钟","回踩低点高于上一确认低点，收盘站上回踩底分型上沿"),
     ("m5","5分钟","完成K线收盘超过前一根高点，盘中另需核对实时报价")]
        .into_iter().map(|(period,name,definition)| {
            let mut bars: Vec<_> = series.get(period).into_iter().flatten().filter(|bar| bar.valid()
                && completion(&bar.time,period).is_some_and(|end|end<=observed)).cloned().collect();
            bars.sort_by(|a,b|a.time.cmp(&b.time));
            bars.dedup_by(|a,b|a.time==b.time);
            let evaluate = || {
                let last = bars.last()?;
                let complete = completion(&last.time,period)?;
                if observed - complete > chrono::Duration::days(if period=="week" {10} else {1}) {return None;}
                match period {
                    "week" if bars.len()>=7 => {
                        let older=bars[bars.len()-7].close;
                        let middle=bars[bars.len()-4].close;
                        Some(!(last.close<middle && middle<older && last.close/middle<middle/older))
                    }
                    "m5" if bars.len()>=2 => Some(last.close>bars[bars.len()-2].high),
                    "m60" | "m15" if bars.len()>=5 => {
                        let recent = bars.len().saturating_sub(1);
                        let pivots: Vec<_> = (2..recent.saturating_sub(1)).filter_map(|at| extreme(&bars,at).map(|side|Pivot{at,side})).collect();
                        let low = prior(&pivots,Side::Low,0)?;
                        let earlier = prior(&pivots,Side::Low,1)?;
                        let level = if period=="m60" { prior(&pivots,Side::High,0)? } else {low};
                        Some(bars[low].low>bars[earlier].low && last.close>bars[level].high && bars[low+1..].iter().all(|bar|bar.low>bars[earlier].low))
                    }
                    _ => None,
                }
            };
            let state=match evaluate() {Some(true)=>"通过",Some(false)=>"失败",None=>"未知"};
            Check{name:name.into(),state:state.into(),definition:definition.into()}
        }).collect()
}

pub struct BuyValidation {
    pub point_in_time_complete: bool,
    pub weekly_allowed: bool,
    pub minute60_confirmed: bool,
    pub minute15_confirmed: bool,
    pub minute5_confirmed: bool,
    pub risk_clear: bool,
    pub quote_fresh: bool,
    pub independently_matched: usize,
    pub historical: Stats,
    pub grouped_lower: Option<f64>,
    pub out_of_sample_count: usize,
    pub out_of_sample_lower: Option<f64>,
    pub out_of_sample_mean: Option<f64>,
    pub stability_windows: [(usize, Option<f64>); 2],
}

pub(super) fn buy_level(validation: Option<&BuyValidation>, net: Option<f64>, intraday: bool) -> Option<&'static str> {
    let evidence = validation?;
    let stats = &evidence.historical;
    let n = evidence.independently_matched;
    let lower = stats.wilson?.min(evidence.grouped_lower?);
    let (win, mean, median, net) = (stats.win?,stats.mean?,stats.median?,net?);
    if !evidence.point_in_time_complete || !evidence.weekly_allowed || !evidence.minute60_confirmed
        || !evidence.minute15_confirmed || (intraday && !evidence.minute5_confirmed)
        || !evidence.risk_clear || !evidence.quote_fresh || stats.settled != n
        || evidence.out_of_sample_count < 30 || evidence.out_of_sample_mean? <= 0.0 || stats.tail_draw? < -0.10 {
        return None;
    }
    if n >= 150 && win >= 0.75 && lower >= 0.65 && mean >= 0.05 && median >= 0.03 && net >= 2.5
        && evidence.stability_windows.iter().all(|(count,mean)| *count>=30 && mean.is_some_and(|mean|mean>0.0)) {
        return Some("B+");
    }
    (n>=100 && win>=0.70 && lower>=0.60 && mean>=0.03 && median>0.0 && net>=2.0).then_some("B")
}

fn minute_width(period: &str) -> Option<i64> {
    match period { "m5" => Some(5), "m15" => Some(15), "m30" => Some(30), "m60" => Some(60), _ => None }
}

pub fn supported(period: &str) -> bool {
    matches!(period, "day" | "week" | "m5" | "m15" | "m30" | "m60")
}

fn timestamp(key: &str) -> Option<NaiveDateTime> {
    // Daily bars dominate full-market replay. Validate their calendar date once,
    // without first trying both minute formats on every bar.
    if key.len() == 10 && key.as_bytes()[4] == b'-' && key.as_bytes()[7] == b'-' {
        return NaiveDate::parse_from_str(key, "%Y-%m-%d").ok()?.and_hms_opt(15, 0, 0);
    }
    NaiveDateTime::parse_from_str(key, "%Y-%m-%d %H:%M")
        .or_else(|_| NaiveDateTime::parse_from_str(key, "%Y-%m-%d %H:%M:%S"))
        .or_else(|_| NaiveDate::parse_from_str(key, "%Y-%m-%d").map(|day| day.and_hms_opt(15, 0, 0).unwrap()))
        .ok()
}

fn completion(key: &str, period: &str) -> Option<NaiveDateTime> {
    let time = timestamp(key)?;
    match minute_width(period) {
        // Providers may label bars by the start. Use the conservative end of that interval.
        Some(minutes) => time.checked_add_signed(chrono::Duration::minutes(minutes)),
        None if period == "week" => time.date().checked_add_days(chrono::Days::new(
            4_u64.saturating_sub(u64::from(time.weekday().num_days_from_monday())),
        ))?.and_hms_opt(15, 0, 0),
        None => Some(time),
    }
}

fn extreme(bars: &[Bar], index: usize) -> Option<Side> {
    let current = &bars[index];
    let left = &bars[index - 2..index];
    let right = &bars[index + 1..=index + 2];
    let bottom = left.iter().all(|bar| current.low < bar.low) && right.iter().all(|bar| current.low <= bar.low);
    let top = left.iter().all(|bar| current.high > bar.high) && right.iter().all(|bar| current.high >= bar.high);
    let contained = [left.last().unwrap(), &right[0]].iter().any(|adjacent| {
        (current.high <= adjacent.high && current.low >= adjacent.low)
            || (current.high >= adjacent.high && current.low <= adjacent.low)
    });
    if contained { return None; }
    match (bottom, top) { (true, false) => Some(Side::Low), (false, true) => Some(Side::High), _ => None }
}

fn prior(pivots: &[Pivot], side: Side, count: usize) -> Option<usize> {
    pivots.iter().rev().filter(|point| point.side == side).nth(count).map(|point| point.at)
}

fn macd(bars: &[Bar]) -> Vec<f64> {
    let (mut fast, mut slow, mut signal) = (bars[0].close, bars[0].close, 0.0);
    bars.iter().map(|bar| {
        fast += (bar.close - fast) * 2.0 / 13.0;
        slow += (bar.close - slow) * 2.0 / 27.0;
        let diff = fast - slow;
        signal += (diff - signal) * 2.0 / 10.0;
        (diff - signal) / bar.close * 2.0
    }).collect()
}

fn leg(bars: &[Bar], macd: &[f64], from: usize, to: usize, rising: bool) -> (f64, f64, f64, f64) {
    let movement = (bars[to].close / bars[from].close - 1.0).abs();
    let length = (to - from) as f64;
    let area = macd[from + 1..=to].iter().map(|value| if rising { value.max(0.0) } else { (-value).max(0.0) }).sum();
    let volume = bars[from + 1..=to].iter().map(|bar| bar.volume).sum::<f64>() / length;
    (movement, movement / length, area, volume)
}

#[derive(Clone, Copy)]
pub(super) struct Costs {
    shares: u32,
}

impl Costs {
    // Keep the original fixed-size research assumptions outside the daily screener.
    const STANDARD: Self = Self { shares: 100 };

    pub(super) fn daily(code: &str) -> Self {
        if code.starts_with("68") { Self { shares: 200 } } else { Self::STANDARD }
    }

    fn entry_cost(self, price: f64) -> f64 {
        let amount = price * (1.0 + SLIP) * f64::from(self.shares);
        amount + (amount * COMMISSION).max(MIN_COMMISSION)
    }

    fn exit_cash(self, price: f64) -> f64 {
        let amount = price * (1.0 - SLIP) * f64::from(self.shares);
        amount - (amount * COMMISSION).max(MIN_COMMISSION) - amount * SELL_DUTY_ASSUMPTION
    }

    pub(super) fn ratio(self, entry: f64, stop: f64, target: f64) -> Option<f64> {
        if !(0.0 < stop && stop < entry && entry < target) { return None; }
        let cost = self.entry_cost(entry);
        let loss = cost - self.exit_cash(stop);
        let gain = self.exit_cash(target) - cost;
        (loss > 0.0 && gain > 0.0).then_some(gain / loss)
    }

    pub(super) fn ceiling(self, stop: f64, target: f64, minimum: f64) -> Option<f64> {
        if stop <= 0.0 || target <= stop || minimum <= 0.0 { return None; }
        // gain / loss >= minimum. Invert both commission branches, then
        // round down to cents and recheck using the exact execution model.
        let budget = (self.exit_cash(target) + minimum * self.exit_cash(stop)) / (1.0 + minimum);
        let price = self.bid(budget);
        self.ratio(price, stop, target).filter(|r| *r + 1e-12 >= minimum).map(|_| price)
    }

    fn bid(self, budget: f64) -> f64 {
        let gross = (budget - MIN_COMMISSION).min(budget / (1.0 + COMMISSION));
        (gross / (1.0 + SLIP) / f64::from(self.shares) * 100.0 + 1e-9).floor() / 100.0
    }

    pub(super) fn screening(self, bar: &Bar) -> Screening {
        let close_position = (bar.close - bar.low) / (bar.high - bar.low);
        let round_trip = (self.entry_cost(bar.close) - self.exit_cash(bar.close))
            / (bar.close * f64::from(self.shares));
        Screening {
            close_position, round_trip, shares: self.shares,
            priority: close_position + 1e-10 >= 0.75 && round_trip <= 0.01 + 1e-10,
            // Freeze the comparison bid at confirmation. Recovering to this close
            // would have to cover both sides of the simulated trade.
            patient_bid: (round_trip <= 0.01 + 1e-10).then(|| self.bid(self.exit_cash(bar.close))),
            review: None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Screening {
    pub close_position: f64,
    pub round_trip: f64,
    pub priority: bool,
    #[serde(default)]
    pub shares: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<DailyReview>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patient_bid: Option<f64>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyReview {
    pub group: String,
    pub split: String,
    pub training: usize,
    pub holdout: usize,
    pub days: usize,
    pub train_day_mean: Option<f64>,
    pub test_day_mean: Option<f64>,
    pub train_gross: Option<f64>,
    pub test_gross: Option<f64>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyFill {
    pub shares: u32,
    pub open: f64,
    pub exit: f64,
    pub deferred: bool,
}

pub(super) fn simulate(bars: &[Bar], confirm: usize, stop: f64, target: f64, upper: f64, horizon: usize) -> (Replay, usize) {
    simulate_exit(bars, confirm, stop, target, upper, horizon, None)
}

pub(super) fn simulate_daily(code: &str, bars: &[Bar], confirm: usize, stop: f64, target: f64, upper: f64, horizon: usize) -> (Replay, usize) {
    simulate_exit(bars, confirm, stop, target, upper, horizon, Some(Costs::daily(code)))
}

fn simulate_exit(bars: &[Bar], confirm: usize, initial_stop: f64, target: f64, upper: f64, horizon: usize, daily: Option<Costs>) -> (Replay, usize) {
    let mut stop = initial_stop;
    let mut result = Replay { horizon:Some(horizon), status: "pending".into(), entered: None, exited: None, net_return: None, draw: None, fill: None, reason: "等待后续K线".into() };
    let Some(entry) = bars.get(confirm + 1) else { return (result, bars.len()); };
    if entry.volume <= 0.0 || entry.open <= stop || entry.open > upper || entry.high == entry.low {
        result.status = "unfilled".into();
        result.reason = "次日超价、低于失效价或为零量／单价K线".into();
        return (result, confirm + 1);
    }
    result.entered = Some(entry.time.clone());
    let costs = daily.unwrap_or(Costs::STANDARD);
    let cost = costs.entry_cost(entry.open);
    let net = |price| costs.exit_cash(price) / cost - 1.0;
    let mut draw = net(entry.low).min(0.0);
    // T+1 prevents an execution, not invalidation of the plan. A later
    // rebound cannot cancel a triggered stop, even across locked sessions.
    let mut deferred = daily.is_some() && entry.low <= initial_stop;
    for (index, bar) in bars.iter().enumerate().skip(confirm + 2) {
        let previous = &bars[index - 1];
        if daily.is_some() && previous.volume > 0.0 && previous.high > previous.low {
            stop = stop.max(previous.low);
        }
        if bar.volume <= 0.0 || bar.high == bar.low {
            if daily.is_some() {
                if bar.volume > 0.0 {
                    draw = draw.min(net(bar.low));
                    deferred |= bar.low <= stop;
                }
                deferred |= index >= confirm + horizon;
            }
            continue;
        }
        let at_open = deferred || bar.open <= stop || bar.open >= target;
        let (price, reason) = if deferred {
            (bar.open, "此前触发失效或到期但不可卖，按首个可卖开盘价退出")
        } else if bar.open <= stop {
            (bar.open, "跳空，按开盘价退出")
        } else if bar.open >= target {
            (target, "跳空触达目标，按目标价保守退出")
        } else if bar.low <= stop {
            (stop, if stop > initial_stop { "触及已上移的保护价，同日双触及按不利顺序" }
                else { "先按失效条件退出，同根双触及按不利顺序" })
        } else if bar.high >= target {
            (target, "达到首道压力目标")
        } else if index >= confirm + horizon {
            (bar.close, "到期退出")
        } else {
            draw = draw.min(net(bar.low));
            continue;
        };
        // No exposure to the rest of the session after a simulated stop or
        // opening fill. On a target-only bar the low could precede the high.
        let stopped = daily.is_some() && bar.low <= stop && !at_open;
        draw = draw.min(net(if at_open || stopped { price } else { bar.low.min(price) }));
        result.status = "settled".into();
        result.exited = Some(bar.time.clone());
        result.net_return = Some(net(price));
        result.draw = Some(draw);
        result.fill = daily.map(|c| DailyFill { shares: c.shares, open: entry.open, exit: price, deferred });
        result.reason = reason.into();
        return (result, index);
    }
    if deferred { result.reason = "已触发退出，等待首个可卖开盘".into(); }
    (result, bars.len())
}

fn average(values: &[f64]) -> Option<f64> {
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
}

pub(super) fn statistics(samples: &[Replay]) -> Stats {
    let mut data = Stats { raw: samples.len(), ..Stats::default() };
    let mut returns = Vec::new();
    let mut draws = Vec::new();
    for sample in samples {
        match sample.status.as_str() {
            "settled" => {
                if let (Some(net), Some(draw)) = (sample.net_return, sample.draw) {
                    returns.push(net);
                    draws.push(draw);
                }
            }
            "unfilled" => data.unfilled += 1,
            "pending" => data.pending += 1,
            "overlap" => data.overlap += 1,
            _ => data.missing += 1,
        }
    }
    returns.sort_by(f64::total_cmp);
    draws.sort_by(f64::total_cmp);
    data.settled = returns.len();
    let eligible = data.settled + data.unfilled;
    data.fill_rate = (eligible > 0).then(|| data.settled as f64 / eligible as f64);
    if !returns.is_empty() {
        let n = returns.len() as f64;
        let wins: Vec<_> = returns.iter().copied().filter(|value| *value > 0.0).collect();
        let losses: Vec<_> = returns.iter().copied().filter(|value| *value < 0.0).collect();
        let p = wins.len() as f64 / n;
        let z = 1.96_f64;
        let middle = returns.len() / 2;
        data.win = Some(p);
        data.wilson = Some((p + z*z/(2.0*n) - z*(p*(1.0-p)/n + z*z/(4.0*n*n)).sqrt()) / (1.0 + z*z/n));
        data.mean = average(&returns);
        data.median = Some((returns[middle] + returns[(returns.len()-1)/2]) / 2.0);
        data.avg_win = average(&wins);
        data.avg_loss = average(&losses);
        data.avg_draw = average(&draws);
        data.tail_draw = Some(draws[(draws.len()-1)/20]);
        data.worst = returns.first().copied();
    }
    data
}

pub fn qualify(event: &mut Signal, validation: &BuyValidation) -> bool {
    if event.kind != "二买" || event.state != "观察" {return false;}
    let Some(level) = buy_level(Some(validation),event.net,minute_width(&event.period).is_some()) else {return false;};
    event.level = level.into();
    event.state = "已确认".into();
    event.reason = "收盘结构、历史验证与风险核查通过，下一交易日须核对开盘价".into();
    event.statistics = Some(validation.historical.clone());
    event.out_of_sample_lower = validation.out_of_sample_lower;
    event.out_of_sample_mean = validation.out_of_sample_mean;
    true
}

pub fn examine(code: &str, exchange: &str, period: &str, input: Vec<Bar>, as_of: NaiveDateTime, raw: bool, major: bool, validation: Option<&BuyValidation>) -> Study {
    let bars = completed(input, period, as_of);
    evaluate(code,exchange,period,&bars,as_of,raw,major,validation,false)
}

// Return the original triggers before later bars can mark an event invalid or expired.
pub(super) fn triggers(code:&str, exchange:&str, bars:&[Bar], as_of:NaiveDateTime)->Vec<Signal>{
    // The archive is normally already ordered and complete. Borrow it for
    // replay, retaining the original cleanup path for any irregular input.
    let cleaned;
    let series = if bars.windows(2).all(|w| w[0].time < w[1].time)
        && bars.iter().all(|b| b.valid() && completion(&b.time, "day").is_some_and(|end| end <= as_of)) {
        bars
    } else {
        cleaned = completed(bars.to_vec(), "day", as_of);
        &cleaned
    };
    evaluate(code,exchange,"day",series,as_of,false,false,None,true).events
}

fn completed(input: Vec<Bar>, period: &str, as_of: NaiveDateTime) -> Vec<Bar> {
    let mut bars: Vec<_> = input.into_iter().filter(|bar| bar.valid()
        && completion(&bar.time, period).is_some_and(|end| end <= as_of)).collect();
    bars.sort_by(|a,b| a.time.cmp(&b.time));
    bars.dedup_by(|a,b| a.time == b.time);
    bars
}


pub(super) fn is_daily_buy(kind: &str) -> bool {
    matches!(kind, "二买" | "均线收复" | "超跌低吸" | "突破回踩"
        | "底部背驰" | "回踩抬高" | "回踩突破" | "中枢回踩")
}

// Only use information available at this close. A broken support needs a new pivot.
fn pullback_confirmed(bars: &[Bar], low: usize, i: usize) -> bool {
    let pivot = &bars[low];
    i >= low + 2
        && bars[i].close > pivot.high
        && (i == low + 2 || bars[i-1].close <= pivot.high)
        && bars[low+1..=i].iter().all(|b| b.low > pivot.low)
}

// Independent of the containment rules used by the original sell pivots.
// A prior lower low must precede the peak. Only the pullback after that peak
// is allowed to form the new, higher support.
fn recovery_target(bars: &[Bar], i: usize) -> Option<f64> {
    if i < 22 { return None; }
    let at = i - 2;
    let low = bars[at].low;
    let close = bars[i].close;
    if bars[i].volume <= 0. || bars[i-1].low <= low || bars[i].low <= low
        || close <= bars[i-1].close { return None; }
    let ma5 = |end: usize| bars[end-4..=end].iter().map(|b| b.close).sum::<f64>() / 5.;
    if close <= ma5(i) || bars[i-1].close > ma5(i-1) { return None; }
    let prior = &bars[at-20..at];
    let (peak, top) = prior.iter().enumerate().max_by(|(_, a), (_, b)| a.high.total_cmp(&b.high))?;
    if peak > 17 || top.high <= close || !prior[..peak].iter().any(|b| b.low < low)
        || prior[peak..].iter().any(|b| b.low <= low) { return None; }
    Some(top.high)
}

fn dip_target(bars: &[Bar], i: usize, divergence_high: Option<usize>) -> Option<f64> {
    if i < 119 { return None; }
    let low = i - 2;
    let close = bars[i].close;
    let support = bars[low].low;
    if close <= bars[i-1].close || bars[i-1].low <= support || bars[i].low <= support
        || bars[low-19..low].iter().any(|b| b.low <= support)
        || bars[i].volume <= 0. {
        return None;
    }
    let peak = bars[i-119..=i].iter().map(|b| b.close).fold(close, f64::max);
    if close > 0.85 * peak { return None; }
    // A reclaim is observable even when an outside bar disqualifies the
    // classical pivot. Freeze the preceding 20-session high before the low.
    if close > bars[low].high {
        let target = bars[low-20..low].iter().map(|b| b.high).fold(0., f64::max);
        return (target > close).then_some(target);
    }
    divergence_high.map(|turn| bars[turn].high).filter(|target| *target > close)
}

fn evaluate(code: &str, exchange: &str, period: &str, bars: &[Bar], as_of: NaiveDateTime, raw: bool, major: bool, validation: Option<&BuyValidation>, triggers_only:bool) -> Study {
    let through = bars.last().map(|bar| bar.time.clone());
    let from = bars.first().map(|bar| bar.time.clone());
    let issue = "缺少历史可比组的逐时点估值、风险、实际涨跌停和样本外覆盖，买入结构仅观察";
    if bars.len() < 5 {
        return Study { from, through, events: vec![], statistics: Stats::default(), issue: "已完成K线不足".into(), checks:vec![],research:None };
    }
    let macd = macd(&bars);
    let mut pivots: Vec<Pivot> = vec![];
    let mut events = Vec::new();
    let mut samples: Vec<(usize, Replay)> = vec![];
    let mut held_until = 0;
    // Independent lows can interleave. Remember every confirmed setup so a
    // later moving-average signal cannot rearm an older pivot.
    let mut tested_pullback = vec![false; bars.len()];
    let mut broken = None;
    let mut zone: Option<Zone> = None;
    // Keep the original sell pivots independent. Feed every completed daily
    // bar into the inclusion-aware buy path, even when another setup wins.
    let daily = period == "day" && !raw;
    let mut swings = buy_swings::Swings::default();
    for index in 0..bars.len() {
        let point = daily.then(|| swings.next(bars, &macd, index)).flatten();
        if index < 4 { continue; }
        let at = index - 2;
        let bar = &bars[index];
        let mut emit = |kind: &str, level: &str, pivot: usize, entry: Option<f64>, target: Option<f64>, stop: Option<f64>, evidence: String| {
            // Historical validation needs buy setups and same-day conflicts only.
            if triggers_only && !is_daily_buy(kind) && !matches!(level, "S" | "S+" | "风险") { return; }
            let net = entry.zip(stop).zip(target).and_then(|((entry,stop),target)| Costs::STANDARD.ratio(entry,stop,target));
            let upper = stop.zip(target).and_then(|(stop,target)| Costs::STANDARD.ceiling(stop,target,2.));
            let mut event = Signal {
                id: format!("{VERSION}:{exchange}:{code}:{period}:{kind}:{}", bars[pivot].time),
                version: VERSION.into(), code: code.into(), exchange: exchange.into(), period: period.into(),
                kind: kind.into(), level: level.into(), state: if level == "观察" { "观察".into() } else { "已确认".into() },
                occurred: bars[pivot].time.clone(), confirmed: bar.time.clone(),
                confirmed_at: completion(&bar.time,period).unwrap_or(as_of).to_string(),
                changed_at: bar.time.clone(), anchor: Some(bar.close),
                entry, ceiling: upper, target, stop, net, earliest: None, expires: None, executable:false, evidence,
                reason: if level == "观察" { issue.into() } else { "基于已完成K线确认".into() },
                drawdown: None, drawdown250:None, statistics: None, replay: None, comparisons:vec![],
                out_of_sample_lower:None, out_of_sample_mean:None, daily_consistent:None, screening:None,
            };
            if is_daily_buy(kind) && !triggers_only {
                let top = bars[index.saturating_sub(119)..=index].iter().map(|b| b.close).fold(bar.close, f64::max);
                event.drawdown = Some(1.0 - bar.close / top);
                let top250 = bars[index.saturating_sub(249)..=index].iter().map(|b|b.close).fold(bar.close,f64::max);
                event.drawdown250 = Some(1.0 - bar.close / top250);
                event.statistics = Some(statistics(&samples.iter().filter(|(end,_)| *end < index).map(|(_,sample)| sample.clone()).collect::<Vec<_>>()));
                let (replay, end) = if period != "day" || !raw {
                    (Replay {horizon:Some(HOLD),status:"missing".into(),entered:None,exited:None,net_return:None,fill:None,draw:None,reason:"缺少对应周期的不复权成交证据".into()}, index)
                } else if index <= held_until {
                    (Replay {horizon:Some(HOLD),status:"overlap".into(),entered:None,exited:None,net_return:None,fill:None,draw:None,reason:"与前一笔持有期重叠".into()}, index)
                } else if let (Some(stop), Some(target), Some(upper)) = (stop,target,upper) {
                    event.comparisons = [10,30].into_iter().map(|horizon|simulate(&bars,index,stop,target,upper,horizon).0).collect();
                    simulate(&bars,index,stop,target,upper,HOLD)
                } else {
                    (Replay {horizon:Some(HOLD),status:"missing".into(),entered:None,exited:None,net_return:None,fill:None,draw:None,reason:"缺少有效价格区间".into()}, index)
                };
                if replay.entered.is_some() { held_until = end; }
                event.earliest = bars.get(index+1).map(|next| next.time.clone());
                // The next observed bar is a replay timestamp, not a prediction of the exchange's next session.
                event.replay = Some(replay.clone());
                samples.push((end,replay));
            }
            events.push(event);
        };
        let mut divergence_high = None;
        let mut buy_today = false;
        if let Some(side) = extreme(&bars, at) {
            if index >= 34 {
                if let (Some(previous), Some(turn), Some(start)) = (
                    prior(&pivots,side,0), prior(&pivots,if side==Side::Low {Side::High} else {Side::Low},0),
                    prior(&pivots,if side==Side::Low {Side::High} else {Side::Low},1),
                ) {
                    if start < previous && previous < turn && turn < at {
                        let (a,b,c,d) = leg(&bars,&macd,start,previous,side==Side::High);
                        let (x,y,z,v) = leg(&bars,&macd,turn,at,side==Side::High);
                        let new_extreme = if side==Side::Low { bars[at].low < bars[previous].low } else { bars[at].high > bars[previous].high };
                        if new_extreme && x<a && z<c {
                            let evidence = format!("相邻两段收盘幅度 {:.2}% → {:.2}%，每根速度 {:.4} → {:.4}，归一MACD面积 {:.4} → {:.4}，均量 {:.0} → {:.0}", a*100.0,x*100.0,b,y,c,z,d,v);
                            if side == Side::Low {
                                if daily { divergence_high = Some(turn); }
                                if !daily || dip_target(bars, index, divergence_high).is_none() { emit("一买","观察",at,None,None,None,evidence); }
                            }
                            else { emit("动能减弱","S",at,None,None,None,evidence); }
                        }
                    }
                }
            }
            if let Some(last) = pivots.last_mut().filter(|last|last.side==side) {
                if (side==Side::Low && bars[at].low<bars[last.at].low)
                    || (side==Side::High && bars[at].high>bars[last.at].high) {
                    last.at=at;
                }
            } else {
                pivots.push(Pivot {at,side});
            }
        }
        // Classify a confirmed pullback once, without consuming the zone used by sell signals.
        if daily {
            if let Some(active) = zone.as_ref().filter(|z| !z.used && bar.low >= z.high) {
                if let Some((Side::High, crossed)) = active.crossed {
                    if let Some(low) = prior(&pivots, Side::Low, 0).filter(|&low| low > crossed) {
                        if !tested_pullback[low] && bars[low].low >= active.high
                            && pullback_confirmed(bars, low, index) {
                            let target = bars[crossed..low].iter().map(|b| b.high).fold(0., f64::max);
                            if target > bar.close {
                                emit("突破回踩","观察",low,Some(bar.close),Some(target),Some(bars[low].low),
                                    "突破震荡区后回踩守住上沿，收盘重新站上回踩日高点，以突破段高点为目标。".into());
                                tested_pullback[low] = true;
                                buy_today = true;
                            }
                        }
                    }
                }
            }
        }
        if let (Some(low),Some(older_low),Some(high)) = (prior(&pivots,Side::Low,0),prior(&pivots,Side::Low,1),prior(&pivots,Side::High,0)) {
            if older_low < high && high < low && bars[low].low > bars[older_low].low && !tested_pullback[low]
                && pullback_confirmed(bars, low, index) {
                tested_pullback[low] = true;
                buy_today=true;
                emit("二买","观察",low,Some(bar.close),Some(bars[high].high),Some(bars[low].low),
                    "低点抬高，右侧两根确认后收盘已站上回踩日高点，期间守住本次低点。".into());
            }
        }
        if let (Some(high),Some(older_high),Some(low)) = (prior(&pivots,Side::High,0),prior(&pivots,Side::High,1),prior(&pivots,Side::Low,0)) {
            if older_high < low && low < high && bar.close < bars[low].low && bars[index-1].close >= bars[low].low && broken != Some(low) {
                broken=Some(low);
                let lower_high = bars[high].high < bars[older_high].high;
                emit("支撑失守",if lower_high {"S+"} else {"风险"},low,None,None,Some(bars[low].low),
                    if lower_high {"反弹高点降低，收盘跌破反弹前低。"} else {"收盘跌破已确认支撑。"} .into());
            }
        }
        if let Some(active) = &mut zone {
            if !active.used {
                match active.crossed {
                    None if bars[index-1].close<=active.high && bar.close>active.high => active.crossed=Some((Side::High,index)),
                    None if bars[index-1].close>=active.low && bar.close<active.low => active.crossed=Some((Side::Low,index)),
                    Some((Side::High,_)) if bar.low<=active.high => {
                        // Equality is a valid touch; a close back inside invalidates the break.
                        if bar.close<active.high || bar.low<active.high { active.used=true; }
                    }
                    Some((Side::Low,_)) if bar.close>=active.low => active.used=true,
                    _ => {}
                }
                if !active.used {
                    if let Some((side,crossed)) = active.crossed {
                        if side==Side::High {
                            if let Some(low) = prior(&pivots,Side::Low,0).filter(|low|*low>crossed) {
                                if bars[low].low>=active.high && bar.close>bars[low].high && bars[index-1].close<=bars[low].high {
                                    if !daily || !tested_pullback[low] {
                                        emit("三买","观察",low,None,None,Some(active.high),"已确认震荡区突破，回踩守住后再突破。三买默认仅观察。".into());
                                    }
                                    active.used=true;
                                }
                            }
                        } else if let Some(high) = prior(&pivots,Side::High,0).filter(|high|*high>crossed) {
                            if bars[high].high<active.low && bar.close<bars[high].low && bars[index-1].close>=bars[high].low {
                                emit("震荡区失守","S+",high,None,None,Some(active.low),"跌破已确认震荡区后反抽未收回，随后再次走弱。".into());
                                active.used=true;
                            }
                        }
                    }
                }
            }
        }
        if daily && !buy_today {
            if let Some(target) = dip_target(bars, index, divergence_high) {
                let path = if bar.close > bars[at].high {
                    "收盘站上低点日最高价，参考此前 20 日最高价"
                } else {
                    "相邻下跌段幅度和动能收窄，参考前一反弹高点"
                };
                emit("超跌低吸","观察",at,Some(bar.close),Some(target),Some(bars[at].low),
                    format!("120 日回撤至少 15%，创 20 日新低后两日守住低点且收盘回升，{path}。"));
                tested_pullback[at] = true;
            } else if let Some(target) = recovery_target(bars, index) {
                emit("均线收复","观察",at,Some(bar.close),Some(target),Some(bars[at].low),
                    "前 20 日高点后回踩，低点高于前一波起点，连续两天未破，收盘由下向上穿过 5 日均线，以前高为目标。".into());
                tested_pullback[at] = true;
            } else if let Some(point) = point.filter(|p| !tested_pullback[p.at]) {
                if point.kind == "回踩突破" { tested_pullback[point.at] = true; }
                emit(point.kind,"观察",point.at,Some(bar.close),Some(point.target),Some(bars[point.at].low),point.explanation);
            }
        }
        if zone.as_ref().is_none_or(|active| active.crossed.is_none() || active.used) {
            if let Some(new) = overlapping_zone(&bars,&pivots) {
                if zone.as_ref().is_none_or(|old|new.based_on>old.based_on) {
                    zone=Some(new);
                }
            }
        }
    }
    if triggers_only {
        return Study {from,through,events,statistics:Stats::default(),issue:String::new(),checks:vec![],research:None};
    }
    if major {
        let last = bars.last().unwrap();
        events.push(Signal {
            id: format!("{VERSION}:{exchange}:{code}:{period}:major:{}",last.time),
            version: VERSION.into(), code: code.into(), exchange: exchange.into(), period: period.into(),
            kind:"重大风险".into(),level:"风险".into(),state:"已确认".into(),
            occurred:last.time.clone(),confirmed:last.time.clone(),confirmed_at:as_of.to_string(),changed_at:as_of.to_string(),anchor:Some(last.close),
            entry:None,ceiling:None,target:None,stop:None,net:None,earliest:None,expires:None,executable:false,
            evidence:"现有公告或风险核查提示重大风险".into(),reason:"暂停买入，复核持仓风险".into(),
            drawdown:None,drawdown250:None,statistics:None,replay:None,comparisons:vec![],
            out_of_sample_lower:None, out_of_sample_mean:None, daily_consistent:None, screening:None,
        });
    }
    let conflict = events.iter().any(|event| matches!(event.level.as_str(),"S"|"S+"|"风险") && event.confirmed==bars.last().unwrap().time);
    for event in &mut events {
        if !is_daily_buy(&event.kind) { continue; }
        let next = bars.iter().find(|bar| bar.time > event.confirmed);
        let intraday = minute_width(period).is_some();
        let close = timestamp(&event.confirmed).and_then(|time| time.date().and_hms_opt(15,0,0));
        event.expires = if intraday { close.map(|close| close.to_string()) } else { next.map(|bar| bar.time.clone()) };
        if let Some(bar) = bars.iter().find(|bar| bar.time > event.confirmed && event.stop.is_some_and(|stop| bar.low <= stop)) {
            event.state = "已失效".into();
            event.changed_at = bar.time.clone();
            event.reason = "后续K线触及失效价".into();
        } else if intraday && close.is_some_and(|close| close<=as_of) || !intraday && next.is_some() {
            event.state = "已过期".into();
            event.changed_at = event.expires.clone().unwrap_or_else(||as_of.to_string());
            event.reason = "观察窗口已结束".into();
        } else if major || conflict {
            event.state = "已失效".into();
            event.reason = "当前有重大风险或反向结构，暂停买入".into();
        } else if event.confirmed == bars.last().unwrap().time {
            if let Some(validation) = validation {
                qualify(event,validation);
            }
        }
    }
    Study { from, through, events, statistics: statistics(&samples.into_iter().map(|(_,sample)| sample).collect::<Vec<_>>()), issue: issue.into(), checks:vec![],research:None }
}

#[cfg(test)]
mod buy_regression {
    use super::*;

    #[test]
    fn recovery_needs_a_higher_low_and_a_fresh_cross() {
        let mut bars = vec![Bar { time: String::new(), open: 10., close: 10., high: 11., low: 9., volume: 1. }; 23];
        bars[0].low = 7.;
        bars[10].high = 14.;
        bars[20].low = 8.;
        bars[21].close = 9.;
        bars[22].close = 11.;
        assert_eq!(recovery_target(&bars, 22), Some(14.));
        bars[21].close = 10.5;
        assert_eq!(recovery_target(&bars, 22), None);
        bars[21].close = 9.;
        bars[0].low = 8.;
        assert_eq!(recovery_target(&bars, 22), None);
    }

    #[test]
    fn dip_needs_complete_window_new_low_and_recovery() {
        let mut bars = vec![Bar { time: String::new(), open: 100., close: 100., high: 101., low: 99., volume: 1. }; 120];
        for (i, price) in [(117, 78.), (118, 81.), (119, 83.)] {
            bars[i].low = price - 1.;
            bars[i].open = price;
            bars[i].high = price + 1.;
            bars[i].close = price;
        }
        assert_eq!(dip_target(&bars, 118, None), None);
        assert_eq!(dip_target(&bars, 119, None), Some(101.));
        bars[117].high = 85.;
        assert_eq!(dip_target(&bars, 119, None), None);
        assert_eq!(dip_target(&bars, 119, Some(110)), Some(101.));
        bars[117].high = 79.;
        bars[103].low = 77.;
        assert_eq!(dip_target(&bars, 119, None), None);
        bars[103].low = 99.;
        bars[119].close = 81.;
        bars[119].low = 80.;
        assert_eq!(dip_target(&bars, 119, None), None);
    }

    #[test]
    fn confirmation_uses_own_support_and_second_close() {
        let bar = |low, close| Bar { time: String::new(), open: close, close, high: close + 1., low, volume: 1. };
        let mut bars = vec![bar(9., 10.), bar(10., 12.), bar(11., 13.)];
        assert!(!pullback_confirmed(&bars, 0, 1));
        assert!(pullback_confirmed(&bars, 0, 2));
        bars[1].low = 9.;
        assert!(!pullback_confirmed(&bars, 0, 2));
        bars[1].low = 8.;
        assert!(!pullback_confirmed(&bars, 0, 2));
    }
}
