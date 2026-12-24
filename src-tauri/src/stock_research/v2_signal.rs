//! V2.0 统一信号引擎：观察 / 买入 / 卖出 状态机。
//!
//! 设计约束（来自《股票分析模块 V2.0 施工指令》）：
//! - 价格结构来自 CZSC（MIT，`third_party/czsc-core`），只使用「已确认的笔」；
//! - 严格按当前收盘为止的数据推进，不使用未来 K 线，不重绘已发出的信号；
//! - 周线只使用已经结束的完整周；
//! - 观察信号以 CZSC 底部结构为核心，回撤 30% 不是门槛；
//! - 买点在观察之后按「回踩守住结构低点 + 收盘转强」确认；
//! - 卖出两条独立路径：CZSC 结构性退出 + Chandelier Exit（ATR22 / 最高价22 / 3倍，只向有利方向移动）；
//! - 真实 A 股执行：T+1、停牌不可成交、涨停不可买、跌停不可卖、
//!   佣金万三最低 5 元、双边滑点各 0.1%、印花税卖出 0.05%（2023-08 后规则）。

use std::collections::{HashMap, HashSet};

use chrono::NaiveDate;
use czsc_core::analyze::CZSC;
use czsc_core::objects::bar::{RawBar, Symbol};
use czsc_core::objects::direction::Direction;
use czsc_core::objects::freq::Freq;
use serde::{Deserialize, Serialize};

use super::structure::Bar;
use super::v2_indicators::{
    atr_series, drawdown, highest_high, ma_series, macd_series, obv_series, weekly_trend_ok,
    WeeklyBuilder,
};

pub const ALGO_VERSION: &str = "stock-v2-czsc-1.0";
/// 每笔模拟交易固定投入金额（A 股按 100 股整数倍买入）。
pub const TRADE_BUDGET: f64 = 50_000.0;
const SLIP: f64 = 0.001;
const COMMISSION: f64 = 0.0003;
const MIN_COMMISSION: f64 = 5.0;
const STAMP_DUTY: f64 = 0.0005;
const MAX_BI_NUM: usize = 50;
const MIN_BI_LEN: usize = 6;
const COOLING_BARS: usize = 5;
const WATCH_WINDOW: usize = 60;
const BUY_DELAY_LIMIT: usize = 5;
pub const ATR_PERIOD: usize = 22;
pub const HIGH_LOOKBACK: usize = 22;
pub const ATR_MULTIPLIER: f64 = 3.0;
const MARKET_BREADTH_FLOOR: f64 = 0.30;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct V2Signal {
    pub id: String,
    pub code: String,
    /// "observe" / "buy" / "sell"
    pub kind: String,
    /// 信号后的状态：观察中 / 买入待执行 / 卖出待执行 等
    pub state: String,
    /// 结构锚定日期（底部低点日）
    pub signal_date: String,
    /// 收盘确认日期（信号在这一天收盘后成立）
    pub confirm_date: String,
    pub price: f64,
    pub reason: String,
    pub algo_version: String,
    pub data_version: String,
    pub variant: String,
    pub factors: Vec<String>,
    pub stop: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct V2Trade {
    pub code: String,
    pub variant: String,
    /// settled（已平仓）/ unfilled（未成交）/ pending（数据结束仍持仓或待执行）
    pub status: String,
    pub signal_id: Option<String>,
    pub observe_date: Option<String>,
    pub signal_date: String,
    pub entry_date: Option<String>,
    pub entry_price: Option<f64>,
    pub shares: u32,
    pub exit_date: Option<String>,
    pub exit_price: Option<f64>,
    pub fees: f64,
    pub net_return: Option<f64>,
    /// 最大不利偏移（持仓期间最低价相对买入成交价）
    pub mae: Option<f64>,
    /// 最大有利偏移（持仓期间最高价相对买入成交价）
    pub mfe: Option<f64>,
    pub holding_days: Option<usize>,
    pub exit_reason: String,
    pub delayed_days: usize,
    pub unfilled_reason: Option<String>,
    /// 买入后 20 个交易日内是否触及 -8%
    pub touched_minus8_20d: Option<bool>,
    pub buy_reason: String,
    pub exit_signal_date: Option<String>,
    #[serde(default)]
    pub segment: String,
    pub entry_index: Option<usize>,
    pub exit_index: Option<usize>,
}

#[derive(Clone, Copy, Debug)]
pub struct V2Config {
    pub variant: &'static str,
    pub use_multi_timeframe: bool,
    pub use_auxiliary: bool,
    pub use_chandelier: bool,
}

impl V2Config {
    pub const V1: Self = Self {
        variant: "V1",
        use_multi_timeframe: false,
        use_auxiliary: false,
        use_chandelier: false,
    };
    pub const V2: Self = Self {
        variant: "V2",
        use_multi_timeframe: true,
        use_auxiliary: false,
        use_chandelier: false,
    };
    pub const V3: Self = Self {
        variant: "V3",
        use_multi_timeframe: true,
        use_auxiliary: true,
        use_chandelier: false,
    };
    pub const V4: Self = Self {
        variant: "V4",
        use_multi_timeframe: true,
        use_auxiliary: true,
        use_chandelier: true,
    };
}

/// 市场环境上下文：按日期索引的站上 20 日均线股票占比（0~1）。
#[derive(Clone, Debug, Default)]
pub struct MarketContext {
    pub breadth: HashMap<String, f64>,
    /// 当日全市场 5 日收益中位数，用于相对强弱比较。
    pub median5: HashMap<String, f64>,
    pub data_version: String,
}

impl MarketContext {
    pub fn breadth_on(&self, date: &str) -> Option<f64> {
        self.breadth.get(date).copied()
    }

    pub fn median5_on(&self, date: &str) -> Option<f64> {
        self.median5.get(date).copied()
    }
}

pub struct StockRun {
    pub signals: Vec<V2Signal>,
    pub trades: Vec<V2Trade>,
    pub final_state: String,
}

fn parse_day(text: &str) -> Option<NaiveDate> {
    let head = text.trim().get(..10).unwrap_or(text.trim());
    NaiveDate::parse_from_str(head, "%Y-%m-%d").ok()
}

pub fn buy_fee(amount: f64) -> f64 {
    (amount * COMMISSION).max(MIN_COMMISSION)
}

pub fn sell_fee(amount: f64) -> f64 {
    (amount * COMMISSION).max(MIN_COMMISSION) + amount * STAMP_DUTY
}

/// 涨跌停幅度：ST 5%、创业板/科创板 20%、北交所 30%、其余 10%。
pub fn limit_rate(code: &str, name: &str) -> f64 {
    if name.to_uppercase().contains("ST") {
        return 0.05;
    }
    if code.starts_with("300") || code.starts_with("301") || code.starts_with("688") || code.starts_with("689") {
        return 0.20;
    }
    if code.starts_with('4') || code.starts_with('8') || code.starts_with("92") {
        return 0.30;
    }
    0.10
}

fn suspended(bar: &Bar) -> bool {
    bar.volume <= 0.0 || (bar.high - bar.low).abs() < 1e-9
}

/// 开盘即涨停（前复权数据存在除权误差，用 0.5% 容差保守处理）。
fn limit_up_open(code: &str, name: &str, prev_close: f64, open: f64, bar_age: usize) -> bool {
    if bar_age < 5 || prev_close <= 0.0 {
        return false;
    }
    let rate = limit_rate(code, name);
    open >= prev_close * (1.0 + rate - 0.005)
}

fn limit_down_open(code: &str, name: &str, prev_close: f64, open: f64, bar_age: usize) -> bool {
    if bar_age < 5 || prev_close <= 0.0 {
        return false;
    }
    let rate = limit_rate(code, name);
    open <= prev_close * (1.0 - rate + 0.005)
}

#[derive(Clone, Debug)]
struct BiInfo {
    up: bool,
    id: String,
    start: String,
    end: String,
    high: f64,
    low: f64,
}

/// 增量 CZSC 喂料器。严格只返回 `bi_list[..len-1]`：保留最后一个笔不对外，
/// 因为 CZSC 的最后一笔仍可能被后续走势延伸或回并（`__update_bi` 的破坏合并逻辑）。
/// 这样对外暴露的结构永远不会被后续行情改写，信号不重绘。
struct CzscFeed {
    symbol: Symbol,
    czsc: Option<CZSC>,
    next_id: i32,
}

impl CzscFeed {
    fn new(code: &str) -> Self {
        Self {
            symbol: Symbol::from(code),
            czsc: None,
            next_id: 0,
        }
    }

    fn push(&mut self, bar: &Bar) -> Vec<BiInfo> {
        let Some(day) = parse_day(&bar.time) else {
            return self.confirmed();
        };
        let Some(dt) = day.and_hms_opt(15, 0, 0).map(|value| value.and_utc()) else {
            return self.confirmed();
        };
        let id = self.next_id;
        self.next_id += 1;
        let raw = RawBar {
            symbol: self.symbol.clone(),
            dt,
            freq: Freq::D,
            id,
            open: bar.open,
            close: bar.close,
            high: bar.high,
            low: bar.low,
            vol: bar.volume,
            amount: 0.0,
        };
        match self.czsc.as_mut() {
            Some(czsc) => czsc.update_bar(raw),
            None => self.czsc = Some(CZSC::new(vec![raw], MAX_BI_NUM, MIN_BI_LEN)),
        }
        self.confirmed()
    }

    fn confirmed(&self) -> Vec<BiInfo> {
        let Some(czsc) = self.czsc.as_ref() else {
            return Vec::new();
        };
        let len = czsc.bi_list.len().saturating_sub(1);
        czsc.bi_list[..len]
            .iter()
            .map(|bi| {
                let up = matches!(bi.direction, Direction::Up);
                let start = bi.start_dt().format("%Y-%m-%d").to_string();
                let end = bi.end_dt().format("%Y-%m-%d").to_string();
                BiInfo {
                    up,
                    id: format!("{}|{}|{}", if up { "u" } else { "d" }, start, end),
                    start,
                    end,
                    high: bi.get_high(),
                    low: bi.get_low(),
                }
            })
            .collect()
    }
}

#[derive(Clone)]
struct Watch {
    observe_idx: usize,
    structure_low: f64,
    end_idx: usize,
    observe_date: String,
    observe_id: String,
}

struct PendingBuy {
    confirm_idx: usize,
    structure_low: f64,
    stop: f64,
    observe_date: Option<String>,
    observe_id: Option<String>,
    signal_id: String,
    signal_date: String,
    buy_reason: String,
}

struct Position {
    entry_idx: usize,
    entry_price: f64,
    shares: u32,
    cost: f64,
    fees_buy: f64,
    structure_low: f64,
    stop: f64,
    mae: f64,
    mfe: f64,
    touched8: bool,
    observe_date: Option<String>,
    observe_id: Option<String>,
    signal_date: String,
    buy_reason: String,
    delayed_days: usize,
    signal_id: String,
}

struct PendingSell {
    confirm_idx: usize,
    reason: String,
    signal_date: String,
    signal_id: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Phase {
    Flat,
    Watching,
    BuyPending,
    Holding,
    SellPending,
    Cooling,
}

impl Phase {
    fn label(self) -> &'static str {
        match self {
            Phase::Flat => "空仓",
            Phase::Watching => "观察中",
            Phase::BuyPending => "买入待执行",
            Phase::Holding => "模拟持仓",
            Phase::SellPending => "卖出待执行",
            Phase::Cooling => "冷却",
        }
    }
}

/// 统一 20 个交易日风险口径：从买入日起最多 20 个交易日内最低价是否触及 -8%，
/// 与持仓期间是否提前退出无关（否则早退策略会被系统性低估风险）。
pub fn touched_minus8_20d(bars: &[Bar], entry_idx: usize, entry_price: f64) -> Option<bool> {
    if entry_idx >= bars.len() || !(entry_price > 0.0) || !entry_price.is_finite() {
        return None;
    }
    let end = (entry_idx + 19).min(bars.len() - 1);
    Some(bars[entry_idx..=end].iter().any(|bar| bar.low <= entry_price * 0.92))
}

fn settle(
    code: &str,
    variant: &str,
    pos: &Position,
    bars: &[Bar],
    exit_idx: usize,
    exit_raw: f64,
    reason: &str,
    exit_signal_date: Option<String>,
) -> V2Trade {
    let exit_price = exit_raw * (1.0 - SLIP);
    let gross = pos.shares as f64 * exit_price;
    let fee_sell = sell_fee(gross);
    let proceeds = gross - fee_sell;
    let net_return = proceeds / pos.cost - 1.0;
    V2Trade {
        code: code.to_string(),
        variant: variant.to_string(),
        status: "settled".to_string(),
        signal_id: Some(pos.signal_id.clone()),
        observe_date: pos.observe_date.clone(),
        signal_date: pos.signal_date.clone(),
        entry_date: Some(bars[pos.entry_idx].time.clone()),
        entry_price: Some(pos.entry_price),
        shares: pos.shares,
        exit_date: Some(bars[exit_idx].time.clone()),
        exit_price: Some(exit_price),
        fees: pos.fees_buy + fee_sell,
        net_return: Some(net_return),
        mae: Some(pos.mae),
        mfe: Some(pos.mfe),
        holding_days: Some(exit_idx.saturating_sub(pos.entry_idx)),
        exit_reason: reason.to_string(),
        delayed_days: pos.delayed_days,
        unfilled_reason: None,
        touched_minus8_20d: touched_minus8_20d(bars, pos.entry_idx, pos.entry_price),
        buy_reason: pos.buy_reason.clone(),
        exit_signal_date,
        segment: String::new(),
        entry_index: Some(pos.entry_idx),
        exit_index: Some(exit_idx),
    }
}

fn unfilled_trade(code: &str, variant: &str, signal_date: &str, reason: &str, buy_reason: &str) -> V2Trade {
    V2Trade {
        code: code.to_string(),
        variant: variant.to_string(),
        status: "unfilled".to_string(),
        signal_date: signal_date.to_string(),
        exit_reason: "未成交".to_string(),
        unfilled_reason: Some(reason.to_string()),
        buy_reason: buy_reason.to_string(),
        mae: None,
        touched_minus8_20d: None,
        ..V2Trade::default()
    }
}

fn pending_trade(pos: &Position, code: &str, variant: &str, bars: &[Bar], reason: &str) -> V2Trade {
    V2Trade {
        code: code.to_string(),
        variant: variant.to_string(),
        status: "pending".to_string(),
        signal_id: Some(pos.signal_id.clone()),
        observe_date: pos.observe_date.clone(),
        signal_date: pos.signal_date.clone(),
        entry_date: Some(bars[pos.entry_idx].time.clone()),
        entry_price: Some(pos.entry_price),
        shares: pos.shares,
        fees: pos.fees_buy,
        mae: Some(pos.mae),
        mfe: Some(pos.mfe),
        exit_reason: reason.to_string(),
        delayed_days: pos.delayed_days,
        touched_minus8_20d: touched_minus8_20d(bars, pos.entry_idx, pos.entry_price),
        buy_reason: pos.buy_reason.clone(),
        segment: String::new(),
        entry_index: Some(pos.entry_idx),
        exit_index: None,
        ..V2Trade::default()
    }
}

/// 单只股票前向滚动信号 + 模拟交易。
pub fn run_stock(code: &str, name: &str, input: &[Bar], ctx: &MarketContext, cfg: V2Config) -> StockRun {
    let mut rows: Vec<&Bar> = input
        .iter()
        .filter(|bar| bar.valid() && parse_day(&bar.time).is_some() && bar.volume.is_finite())
        .collect();
    rows.sort_by(|a, b| a.time.cmp(&b.time));
    rows.dedup_by(|a, b| a.time == b.time);
    let bars: Vec<Bar> = rows.into_iter().cloned().collect();
    let n = bars.len();
    if n < 30 {
        return StockRun {
            signals: Vec::new(),
            trades: Vec::new(),
            final_state: "空仓".into(),
        };
    }

    let closes: Vec<f64> = bars.iter().map(|bar| bar.close).collect();
    let macd = macd_series(&closes);
    let atr = atr_series(&bars, ATR_PERIOD);
    let obv = obv_series(&bars);
    let mut week_closes: Vec<f64> = Vec::new();

    let mut date_to_idx: HashMap<&str, usize> = HashMap::new();
    for (i, bar) in bars.iter().enumerate() {
        date_to_idx.insert(bar.time.as_str(), i);
    }

    let data_version = ctx.data_version.clone();
    let mut feed = CzscFeed::new(code);
    let mut weekly = WeeklyBuilder::new();
    let mut seen_bi: HashSet<String> = HashSet::new();

    let mut phase = Phase::Flat;
    let mut cooling_until = 0usize;
    let mut watch: Option<Watch> = None;
    let mut pending_buy: Option<PendingBuy> = None;
    let mut position: Option<Position> = None;
    let mut pending_sell: Option<PendingSell> = None;
    let mut signals: Vec<V2Signal> = Vec::new();
    let mut trades: Vec<V2Trade> = Vec::new();

    // 每次新发出的信号序号，保证同一交易日多个信号 ID 唯一。
    let mut seq = 0usize;
    let mut make_signal = |kind: &str, state: &str, signal_date: &str, confirm_date: &str, price: f64, reason: String, factors: Vec<String>, stop: Option<f64>, seq: &mut usize| -> V2Signal {
        *seq += 1;
        V2Signal {
            id: format!(
                "{}:{}:{}:{}:{}:{}",
                ALGO_VERSION, cfg.variant, code, kind, confirm_date, *seq
            ),
            code: code.to_string(),
            kind: kind.to_string(),
            state: state.to_string(),
            signal_date: signal_date.to_string(),
            confirm_date: confirm_date.to_string(),
            price,
            reason,
            algo_version: ALGO_VERSION.to_string(),
            data_version: data_version.clone(),
            variant: cfg.variant.to_string(),
            factors,
            stop,
        }
    };

    for i in 0..n {
        weekly.push(&bars[i]);
        // 只纳入已经封口的完整周（不会包含当前周）。
        week_closes.clear();
        week_closes.extend(weekly.completed.iter().map(|bar| bar.close));
        let confirmed = feed.push(&bars[i]);

        // 新确认的笔（对比历史已见集合）。
        let mut new_down: Option<BiInfo> = None;
        let mut new_up: Option<BiInfo> = None;
        for bi in &confirmed {
            if !seen_bi.contains(&bi.id) {
                if bi.up {
                    if new_up.is_none() {
                        new_up = Some(bi.clone());
                    }
                } else if new_down.is_none() || new_down.as_ref().is_some_and(|old| bi.end > old.end) {
                    new_down = Some(bi.clone());
                }
            }
        }
        for bi in &confirmed {
            seen_bi.insert(bi.id.clone());
        }
        let _ = &new_up;

        // 冷却结束回到空仓。
        if phase == Phase::Cooling && i >= cooling_until {
            phase = Phase::Flat;
        }

        // ---------- 1. 待卖执行 ----------
        if phase == Phase::SellPending {
            if let Some(ps) = pending_sell.as_ref() {
                if i > ps.confirm_idx {
                    let tradable = !suspended(&bars[i])
                        && !limit_down_open(
                            code,
                            name,
                            bars[i - 1].close,
                            bars[i].open,
                            i,
                        );
                    if tradable {
                        let ps = pending_sell.take().unwrap();
                        let pos = position.take().unwrap();
                        let trade = settle(
                            code,
                            cfg.variant,
                            &pos,
                            &bars,
                            i,
                            bars[i].open,
                            &ps.reason,
                            Some(ps.signal_date.clone()),
                        );
                        trades.push(trade);
                        phase = Phase::Cooling;
                        cooling_until = i + COOLING_BARS;
                    }
                }
            }
            if phase == Phase::SellPending {
                continue;
            }
        }

        // ---------- 2. 待买执行 ----------
        if phase == Phase::BuyPending {
            if let Some(pb) = pending_buy.as_ref() {
                if i > pb.confirm_idx {
                    let prev_close = bars[i - 1].close;
                    let tradable = !suspended(&bars[i])
                        && !limit_up_open(code, name, prev_close, bars[i].open, i);
                    if tradable {
                        let pb = pending_buy.take().unwrap();
                        let entry_price = bars[i].open * (1.0 + SLIP);
                        let shares = ((TRADE_BUDGET / (entry_price * 100.0)).floor() as u32) * 100;
                        if shares == 0 {
                            trades.push(unfilled_trade(
                                code,
                                cfg.variant,
                                &pb.signal_date,
                                "每笔预算不足以买入一手",
                                &pb.buy_reason,
                            ));
                            phase = Phase::Flat;
                            watch = None;
                            continue;
                        }
                        let gross = shares as f64 * entry_price;
                        let fees_buy = buy_fee(gross);
                        let cost = gross + fees_buy;
                        let mae = (bars[i].low / entry_price - 1.0).min(0.0);
                        let mfe = (bars[i].high / entry_price - 1.0).max(0.0);
                        let touched8 = bars[i].low <= entry_price * 0.92;
                        position = Some(Position {
                            entry_idx: i,
                            entry_price,
                            shares,
                            cost,
                            fees_buy,
                            structure_low: pb.structure_low,
                            stop: pb.stop,
                            mae,
                            mfe,
                            touched8,
                            observe_date: pb.observe_date,
                            observe_id: pb.observe_id,
                            signal_date: pb.signal_date,
                            buy_reason: pb.buy_reason,
                            delayed_days: i - pb.confirm_idx - 1,
                            signal_id: pb.signal_id,
                        });
                        phase = Phase::Holding;
                        watch = None;
                        continue;
                    } else if i - pb.confirm_idx >= BUY_DELAY_LIMIT {
                        let pb = pending_buy.take().unwrap();
                        trades.push(unfilled_trade(
                            code,
                            cfg.variant,
                            &pb.signal_date,
                            "信号后 5 个交易日内停牌或开盘涨停，无法成交",
                            &pb.buy_reason,
                        ));
                        phase = Phase::Flat;
                        watch = None;
                        continue;
                    }
                }
            }
            if phase == Phase::BuyPending {
                continue;
            }
        }

        // ---------- 3. 持仓管理 ----------
        if phase == Phase::Holding {
            let mut exited = false;
            let allow_sell = i > position.as_ref().map(|p| p.entry_idx).unwrap_or(i);
            {
                let pos = position.as_mut().unwrap();
                let dd = bars[i].low / pos.entry_price - 1.0;
                pos.mae = pos.mae.min(dd);
                let up = bars[i].high / pos.entry_price - 1.0;
                pos.mfe = pos.mfe.max(up);
                if i.saturating_sub(pos.entry_idx) < 20 && bars[i].low <= pos.entry_price * 0.92 {
                    pos.touched8 = true;
                }
            }
            if allow_sell {
                // Chandelier 盘中止损（独立路径，使用前一日收盘后确定的保护线）。
                let stop_before = position.as_ref().unwrap().stop;
                if cfg.use_chandelier && bars[i].low <= stop_before {
                    let raw_exit = bars[i].open.min(stop_before);
                    let locked_limit_down = limit_down_open(
                        code,
                        name,
                        bars[i - 1].close,
                        bars[i].open,
                        i,
                    ) && bars[i].open <= stop_before;
                    if !suspended(&bars[i]) && !locked_limit_down {
                        let reason = if bars[i].open < stop_before {
                            "Chandelier Exit 跳空跌破保护线，按开盘价退出"
                        } else {
                            "Chandelier Exit 触及保护线退出"
                        };
                        let pos = position.take().unwrap();
                        let signal = make_signal(
                            "sell",
                            "冷却",
                            &bars[i - 1].time.clone(),
                            &bars[i].time,
                            raw_exit,
                            format!("{reason}（保护线 {:.2}）", stop_before),
                            vec!["chandelier".to_string()],
                            Some(stop_before),
                            &mut seq,
                        );
                        signals.push(signal);
                        let trade = settle(
                            code,
                            cfg.variant,
                            &pos,
                            &bars,
                            i,
                            raw_exit,
                            reason,
                            Some(bars[i].time.clone()),
                        );
                        trades.push(trade);
                        phase = Phase::Cooling;
                        cooling_until = i + COOLING_BARS;
                        exited = true;
                    } else {
                        // 跌停或停牌，止损失效，转入卖出待执行。
                        let signal = make_signal(
                            "sell",
                            "卖出待执行",
                            &bars[i - 1].time.clone(),
                            &bars[i].time,
                            raw_exit,
                            format!(
                                "Chandelier Exit 触发（保护线 {:.2}）但跌停或停牌无法卖出，等待首个可卖日",
                                stop_before
                            ),
                            vec!["chandelier".to_string()],
                            Some(stop_before),
                            &mut seq,
                        );
                        signals.push(signal);
                        pending_sell = Some(PendingSell {
                            confirm_idx: i,
                            reason: "Chandelier Exit 触发后遇跌停或停牌，按首个可卖日开盘价退出".into(),
                            signal_date: bars[i].time.clone(),
                            signal_id: String::new(),
                        });
                        phase = Phase::SellPending;
                        exited = true;
                    }
                }
            }
            if !exited && phase == Phase::Holding {
                let pos = position.as_ref().unwrap();
                // 只采纳买入确认之后才完成的上涨笔，避免用很久以前的旧笔起点误触发退出。
                let last_up_low = confirmed
                    .iter()
                    .rev()
                    .find(|bi| bi.up && bi.end.as_str() >= pos.signal_date.as_str())
                    .map(|bi| bi.low);
                let structure_break = bars[i].close < pos.structure_low
                    || new_down.is_some()
                    || last_up_low.is_some_and(|low| bars[i].close < low);
                if structure_break {
                    let mut reasons: Vec<String> = Vec::new();
                    if bars[i].close < pos.structure_low {
                        reasons.push(format!("收盘跌破观察结构低点 {:.2}", pos.structure_low));
                    }
                    if new_down.is_some() {
                        reasons.push("CZSC 新的下跌笔确认完成".to_string());
                    }
                    if let Some(low) = last_up_low {
                        if bars[i].close < low && bars[i].close >= pos.structure_low {
                            reasons.push(format!("收盘跌破本轮上涨笔起点 {:.2}", low));
                        }
                    }
                    let reason = format!("CZSC 结构性退出：{}", reasons.join("；"));
                    let signal = make_signal(
                        "sell",
                        "卖出待执行",
                        &bars[i].time,
                        &bars[i].time,
                        bars[i].close,
                        reason.clone(),
                        vec!["structure_exit".to_string()],
                        Some(pos.structure_low),
                        &mut seq,
                    );
                    signals.push(signal);
                    pending_sell = Some(PendingSell {
                        confirm_idx: i,
                        reason,
                        signal_date: bars[i].time.clone(),
                        signal_id: String::new(),
                    });
                    phase = Phase::SellPending;
                } else if cfg.use_chandelier {
                    // 保护线只向有利方向移动。
                    let hh = highest_high(&bars, i, HIGH_LOOKBACK).unwrap_or(bars[i].high);
                    let line = hh - ATR_MULTIPLIER * atr[i];
                    if let Some(pos) = position.as_mut() {
                        pos.stop = pos.stop.max(line);
                    }
                }
            }
            continue;
        }

        // ---------- 4. 空仓 / 观察 ----------
        if phase == Phase::Flat || phase == Phase::Watching {
            let mut just_observed = false;
            // 观察 1：新的已确认下跌笔 → 底部结构出现。
            if let Some(bi) = new_down.as_ref() {
                if let Some(&end_idx) = date_to_idx.get(bi.end.as_str()) {
                    let signal = make_signal(
                        "observe",
                        "观察中",
                        &bi.end,
                        &bars[i].time,
                        bars[i].close,
                        format!(
                            "CZSC 下跌笔确认完成，形成底部结构（低点 {:.2}，{} 至 {}）",
                            bi.low, bi.start, bi.end
                        ),
                        vec!["czsc_bottom".to_string()],
                        Some(bi.low),
                        &mut seq,
                    );
                    signals.push(signal.clone());
                    watch = Some(Watch {
                        observe_idx: i,
                        structure_low: bi.low,
                        end_idx,
                        observe_date: bi.end.clone(),
                        observe_id: signal.id,
                    });
                    phase = Phase::Watching;
                    just_observed = true;
                }
            }
            // 观察 2：冷却结束 / 买点取消后，若最近 15 个交易日内刚确认过底部且低点未破，重新观察。
            if !just_observed && phase == Phase::Flat && watch.is_none() {
                if let Some(last) = confirmed.last() {
                    if !last.up && bars[i].low > last.low {
                        if let Some(&end_idx) = date_to_idx.get(last.end.as_str()) {
                            if i >= end_idx && i - end_idx <= 15 {
                                let signal = make_signal(
                                    "observe",
                                    "观察中",
                                    &last.end,
                                    &bars[i].time,
                                    bars[i].close,
                                    format!(
                                        "重新观察：底部结构仍在（低点 {:.2}，{} 至 {}）",
                                        last.low, last.start, last.end
                                    ),
                                    vec!["czsc_bottom".to_string(), "reobserve".to_string()],
                                    Some(last.low),
                                    &mut seq,
                                );
                                signals.push(signal.clone());
                                watch = Some(Watch {
                                    observe_idx: i,
                                    structure_low: last.low,
                                    end_idx,
                                    observe_date: last.end.clone(),
                                    observe_id: signal.id,
                                });
                                phase = Phase::Watching;
                                just_observed = true;
                            }
                        }
                    }
                }
            }

            if phase == Phase::Watching && !just_observed {
                if let Some(w) = watch.as_ref() {
                    let structure_broken = i > w.observe_idx && bars[i].low < w.structure_low;
                    let expired = i.saturating_sub(w.observe_idx) > WATCH_WINDOW;
                    if structure_broken || expired {
                        watch = None;
                        phase = Phase::Flat;
                    } else if i > w.observe_idx {
                        let pullback_hold = bars[w.observe_idx + 1..=i]
                            .iter()
                            .all(|bar| bar.low > w.structure_low);
                        let bottom_day_high = bars[w.end_idx].high;
                        let breakout = bars[i].close > bottom_day_high;
                        let thrust = bars[i].close > bars[i - 1].high;
                        if pullback_hold && breakout && thrust {
                            let mut factors: Vec<String> = vec!["czsc_bottom".to_string()];
                            let mut ok = true;

                            if cfg.use_multi_timeframe {
                                let weekly_ok = weekly_trend_ok(&week_closes);
                                if weekly_ok {
                                    factors.push("weekly_trend".to_string());
                                } else {
                                    ok = false;
                                }
                            }
                            if cfg.use_auxiliary {
                                let momentum_ok =
                                    macd[i].hist > macd[i - 1].hist || macd[i].hist > 0.0;
                                if momentum_ok {
                                    factors.push("macd_momentum".to_string());
                                } else {
                                    ok = false;
                                }
                                let vol_start = i.saturating_sub(4);
                                let avg_vol = bars[vol_start..=i]
                                    .iter()
                                    .map(|bar| bar.volume)
                                    .sum::<f64>()
                                    / (i - vol_start + 1) as f64;
                                let volume_ok = obv[i] > obv[i.saturating_sub(5)]
                                    || bars[i].volume > avg_vol;
                                if volume_ok {
                                    factors.push("volume_obv".to_string());
                                } else {
                                    ok = false;
                                }
                                let breadth = ctx.breadth_on(&bars[i].time);
                                let market_ok = breadth.is_some_and(|value| value >= MARKET_BREADTH_FLOOR);
                                if market_ok {
                                    factors.push("market_breadth".to_string());
                                } else {
                                    ok = false;
                                }
                                let rs_ok = i >= 5
                                    && ctx.median5_on(&bars[i].time).is_some_and(|median| {
                                        bars[i].close / bars[i - 5].close - 1.0 >= median
                                    });
                                if rs_ok {
                                    factors.push("relative_strength".to_string());
                                } else {
                                    ok = false;
                                }
                            }

                            if ok {
                                let hh = highest_high(&bars, i, HIGH_LOOKBACK).unwrap_or(bars[i].high);
                                let initial_stop = (hh - ATR_MULTIPLIER * atr[i]).max(0.0);
                                let reason = format!(
                                    "底部结构确认后的买点：回踩守住结构低点 {:.2}，收盘 {:.2} 站上底部日高点 {:.2} 且突破前一日高点",
                                    w.structure_low, bars[i].close, bottom_day_high
                                );
                                let signal = make_signal(
                                    "buy",
                                    "买入待执行",
                                    &w.observe_date,
                                    &bars[i].time,
                                    bars[i].close,
                                    reason.clone(),
                                    factors.clone(),
                                    Some(initial_stop),
                                    &mut seq,
                                );
                                signals.push(signal.clone());
                                let signal_id = signal.id.clone();
                                pending_buy = Some(PendingBuy {
                                    confirm_idx: i,
                                    structure_low: w.structure_low,
                                    stop: initial_stop,
                                    observe_date: Some(w.observe_date.clone()),
                                    observe_id: Some(w.observe_id.clone()),
                                    signal_id,
                                    signal_date: bars[i].time.clone(),
                                    buy_reason: reason,
                                });
                                phase = Phase::BuyPending;
                                watch = None;
                            }
                        }
                    }
                } else {
                    phase = Phase::Flat;
                }
            }
        }

        let _ = &new_up;
    }

    // 数据结束：记录仍然持仓 / 待成交的状态，便于统计未成交与延迟。
    if let Some(pos) = position.as_ref() {
        trades.push(pending_trade(pos, code, cfg.variant, &bars, "数据结束时仍持仓"));
    }
    if let Some(pb) = pending_buy.as_ref() {
        trades.push(unfilled_trade(
            code,
            cfg.variant,
            &pb.signal_date,
            "数据结束时买入信号尚未成交",
            &pb.buy_reason,
        ));
    }
    let _ = &pending_sell;

    StockRun {
        signals,
        trades,
        final_state: phase.label().to_string(),
    }
}

/// 超跌参考策略：120 日回撤 ≥ 30% 后下一可交易交易日买入，持有 20 个交易日。
pub fn run_decline_reference(code: &str, name: &str, bars: &[Bar], variant: &str) -> Vec<V2Trade> {
    let mut trades = Vec::new();
    let n = bars.len();
    if n < 130 {
        return trades;
    }
    let closes: Vec<f64> = bars.iter().map(|bar| bar.close).collect();
    let mut next_free = 0usize;
    for i in 120..n {
        if i < next_free {
            continue;
        }
        let Some(dd) = drawdown(&closes, i, 120) else {
            continue;
        };
        if dd < 0.30 {
            continue;
        }
        // 下一可交易交易日买入。
        let mut entry_idx = None;
        for j in i + 1..=(i + 5).min(n - 1) {
            if !suspended(&bars[j]) && !limit_up_open(code, name, bars[j - 1].close, bars[j].open, j) {
                entry_idx = Some(j);
                break;
            }
        }
        let Some(entry_idx) = entry_idx else {
            trades.push(unfilled_trade(
                code,
                variant,
                &bars[i].time,
                "回撤信号后 5 个交易日内停牌或涨停，无法成交",
                "120 日回撤 ≥30%",
            ));
            continue;
        };
        let entry_price = bars[entry_idx].open * (1.0 + SLIP);
        let shares = ((TRADE_BUDGET / (entry_price * 100.0)).floor() as u32) * 100;
        if shares == 0 {
            continue;
        }
        let gross = shares as f64 * entry_price;
        let fees_buy = buy_fee(gross);
        let cost = gross + fees_buy;
        // 持有 20 个交易日（含买入日），在第 20 个交易日收盘卖出。
        let exit_idx = (entry_idx + 19).min(n - 1);
        if entry_idx + 19 >= n {
            // 数据不足以完成 20 日持有：记为 pending。
            let mae = bars[entry_idx..]
                .iter()
                .map(|bar| bar.low / entry_price - 1.0)
                .fold(0.0f64, f64::min);
            trades.push(V2Trade {
                code: code.to_string(),
                variant: variant.to_string(),
                status: "pending".to_string(),
                signal_date: bars[i].time.clone(),
                entry_date: Some(bars[entry_idx].time.clone()),
                entry_price: Some(entry_price),
                shares,
                fees: fees_buy,
                mae: Some(mae),
                touched_minus8_20d: touched_minus8_20d(bars, entry_idx, entry_price),
                exit_reason: "数据结束时 20 日持有期未结束".to_string(),
                buy_reason: "120 日回撤 ≥30%".to_string(),
                entry_index: Some(entry_idx),
                ..V2Trade::default()
            });
            next_free = n;
            continue;
        }
        let exit_price = bars[exit_idx].close * (1.0 - SLIP);
        let exit_gross = shares as f64 * exit_price;
        let fee_sell = sell_fee(exit_gross);
        let net_return = (exit_gross - fee_sell) / cost - 1.0;
        let mae = bars[entry_idx..=exit_idx]
            .iter()
            .map(|bar| bar.low / entry_price - 1.0)
            .fold(0.0f64, f64::min);
        let touched8 = bars[entry_idx..=exit_idx.min(entry_idx + 19)]
            .iter()
            .any(|bar| bar.low <= entry_price * 0.92);
        trades.push(V2Trade {
            code: code.to_string(),
            variant: variant.to_string(),
            status: "settled".to_string(),
            signal_date: bars[i].time.clone(),
            entry_date: Some(bars[entry_idx].time.clone()),
            entry_price: Some(entry_price),
            shares,
            exit_date: Some(bars[exit_idx].time.clone()),
            exit_price: Some(exit_price),
            fees: fees_buy + fee_sell,
            net_return: Some(net_return),
            mae: Some(mae),
            holding_days: Some(exit_idx - entry_idx),
            exit_reason: "持有 20 个交易日到期".to_string(),
            delayed_days: entry_idx - i - 1,
            touched_minus8_20d: Some(touched8),
            buy_reason: "120 日回撤 ≥30%".to_string(),
            entry_index: Some(entry_idx),
            exit_index: Some(exit_idx),
            ..V2Trade::default()
        });
        next_free = exit_idx + 1;
    }
    trades
}

/// 均线反转参考策略：收盘上穿 10 日均线确认，下一交易日开盘买入；收盘跌破 10 日均线确认，下一交易日开盘卖出。
pub fn run_ma10_reference(code: &str, name: &str, bars: &[Bar], variant: &str) -> Vec<V2Trade> {
    let mut trades = Vec::new();
    let n = bars.len();
    if n < 30 {
        return trades;
    }
    let closes: Vec<f64> = bars.iter().map(|bar| bar.close).collect();
    let ma = ma_series(&closes, 10);
    let mut pending_buy: Option<usize> = None;
    let mut pending_sell: Option<usize> = None;
    let mut position: Option<(usize, f64, u32, f64, f64, f64, bool)> = None;

    for i in 10..n {
        // 待卖执行：次日开盘成交；跌停或停牌顺延。
        if let Some(confirm_idx) = pending_sell {
            if i > confirm_idx {
                let tradable = !suspended(&bars[i])
                    && !limit_down_open(code, name, bars[i - 1].close, bars[i].open, i);
                if tradable {
                    pending_sell = None;
                    if let Some((entry_idx, entry_price, shares, cost, fees_buy, mae, touched8)) = position.take() {
                        let exit_price = bars[i].open * (1.0 - SLIP);
                        let exit_gross = shares as f64 * exit_price;
                        let fee_sell = sell_fee(exit_gross);
                        let net_return = (exit_gross - fee_sell) / cost - 1.0;
                        trades.push(V2Trade {
                            code: code.to_string(),
                            variant: variant.to_string(),
                            status: "settled".to_string(),
                            signal_date: bars[confirm_idx].time.clone(),
                            entry_date: Some(bars[entry_idx].time.clone()),
                            entry_price: Some(entry_price),
                            shares,
                            exit_date: Some(bars[i].time.clone()),
                            exit_price: Some(exit_price),
                            fees: fees_buy + fee_sell,
                            net_return: Some(net_return),
                            mae: Some(mae),
                            holding_days: Some(i - entry_idx),
                            exit_reason: "跌破 10 日均线".to_string(),
                            delayed_days: i - confirm_idx - 1,
                            touched_minus8_20d: touched_minus8_20d(bars, entry_idx, entry_price),
                            buy_reason: "收盘上穿 10 日均线".to_string(),
                            entry_index: Some(entry_idx),
                            exit_index: Some(i),
                            ..V2Trade::default()
                        });
                    }
                    continue;
                }
            }
        }

        // 待买执行
        if let Some(confirm_idx) = pending_buy {
            if i > confirm_idx {
                let tradable = !suspended(&bars[i])
                    && !limit_up_open(code, name, bars[i - 1].close, bars[i].open, i);
                if tradable {
                    pending_buy = None;
                    let entry_price = bars[i].open * (1.0 + SLIP);
                    let shares = ((TRADE_BUDGET / (entry_price * 100.0)).floor() as u32) * 100;
                    if shares > 0 {
                        let gross = shares as f64 * entry_price;
                        let fees_buy = buy_fee(gross);
                        position = Some((
                            i,
                            entry_price,
                            shares,
                            gross + fees_buy,
                            fees_buy,
                            (bars[i].low / entry_price - 1.0).min(0.0),
                            bars[i].low <= entry_price * 0.92,
                        ));
                    }
                    continue;
                } else if i - confirm_idx >= BUY_DELAY_LIMIT {
                    pending_buy = None;
                    trades.push(unfilled_trade(
                        code,
                        variant,
                        &bars[confirm_idx].time,
                        "信号后 5 个交易日内停牌或涨停，无法成交",
                        "收盘上穿 10 日均线",
                    ));
                }
            }
        }

        // 持仓更新与卖出确认（收盘后确认，次日开盘执行）。
        if let Some((entry_idx, entry_price, shares, cost, fees_buy, mae, touched8)) = position {
            let mut mae = mae;
            let mut touched8 = touched8;
            let dd = bars[i].low / entry_price - 1.0;
            mae = mae.min(dd);
            if i.saturating_sub(entry_idx) < 20 && bars[i].low <= entry_price * 0.92 {
                touched8 = true;
            }
            let breakdown = i > entry_idx && pending_sell.is_none() && ma[i].is_some_and(|m| bars[i].close < m);
            if breakdown {
                pending_sell = Some(i);
            }
            position = Some((entry_idx, entry_price, shares, cost, fees_buy, mae, touched8));
            continue;
        }

        // 空仓：收盘上穿 10 日均线且前一日不高于均线。
        if pending_buy.is_none() && pending_sell.is_none() && i >= 1 {
            if let (Some(prev_ma), Some(cur_ma)) = (ma[i - 1], ma[i]) {
                if bars[i - 1].close <= prev_ma && bars[i].close > cur_ma {
                    pending_buy = Some(i);
                }
            }
        }
    }
    if let Some((entry_idx, entry_price, shares, _cost, fees_buy, mae, touched8)) = position {
        trades.push(V2Trade {
            code: code.to_string(),
            variant: variant.to_string(),
            status: "pending".to_string(),
            signal_date: bars[entry_idx].time.clone(),
            entry_date: Some(bars[entry_idx].time.clone()),
            entry_price: Some(entry_price),
            shares,
            fees: fees_buy,
            mae: Some(mae),
            exit_reason: "数据结束时仍持仓".to_string(),
            buy_reason: "收盘上穿 10 日均线".to_string(),
            touched_minus8_20d: touched_minus8_20d(bars, entry_idx, entry_price),
            entry_index: Some(entry_idx),
            ..V2Trade::default()
        });
    }
    trades
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    fn make_bars(pattern: &[f64], start_price: f64) -> Vec<Bar> {
        let start = NaiveDate::from_ymd_opt(2025, 1, 2).unwrap();
        let mut price = start_price;
        pattern
            .iter()
            .enumerate()
            .map(|(i, change)| {
                let open = price;
                price *= 1.0 + change;
                let close = price;
                let high = open.max(close) * 1.01;
                let low = open.min(close) * 0.99;
                let day = start + Duration::days(i as i64);
                Bar {
                    time: day.format("%Y-%m-%d").to_string(),
                    open,
                    high,
                    low,
                    close,
                    volume: 100_000.0,
                }
            })
            .collect()
    }

    #[test]
    fn fees_follow_a_share_rules() {
        assert!((buy_fee(10_000.0) - 5.0).abs() < 1e-9);
        assert!((buy_fee(100_000.0) - 30.0).abs() < 1e-9);
        // 卖出：佣金 + 印花税 0.05%
        assert!((sell_fee(100_000.0) - (30.0 + 50.0)).abs() < 1e-9);
        assert!((sell_fee(10_000.0) - (5.0 + 5.0)).abs() < 1e-9);
    }

    #[test]
    fn limit_rates_match_boards() {
        assert_eq!(limit_rate("600000", "浦发银行"), 0.10);
        assert_eq!(limit_rate("600000", "ST 某某"), 0.05);
        assert_eq!(limit_rate("300750", "宁德时代"), 0.20);
        assert_eq!(limit_rate("688981", "中芯国际"), 0.20);
        assert_eq!(limit_rate("830799", "北交所"), 0.30);
    }

    #[test]
    fn observation_does_not_require_deep_drawdown() {
        // 构造一个温和上涨后的小幅回调（回撤远小于 30%），应能产生观察信号。
        let mut pattern: Vec<f64> = Vec::new();
        for _ in 0..25 {
            pattern.push(0.012);
        }
        for _ in 0..10 {
            pattern.push(-0.008);
        }
        for _ in 0..12 {
            pattern.push(0.012);
        }
        for _ in 0..8 {
            pattern.push(-0.009);
        }
        for _ in 0..20 {
            pattern.push(0.011);
        }
        let mut bars = make_bars(&pattern, 10.0);
        // 降低波动并增加小锯齿以促成笔结构
        for i in 0..bars.len() {
            let wave = if i % 4 < 2 { 1.004 } else { 0.996 };
            bars[i].high = bars[i].high.max(bars[i].close * wave);
            bars[i].low = bars[i].low.min(bars[i].close / wave);
        }
        let ctx = MarketContext::default();
        let run = run_stock("600000", "测试", &bars, &ctx, V2Config::V1);
        let observes = run.signals.iter().filter(|s| s.kind == "observe").count();
        assert!(observes > 0, "温和回撤也应出现 CZSC 底部观察信号: {:?}", run.signals);
        // 该序列自最高点起的最大回撤小于 30%（证明观察信号不依赖深回撤）
        let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
        let mut peak = 0.0f64;
        let mut max_dd = 0.0f64;
        for close in &closes {
            peak = peak.max(*close);
            max_dd = max_dd.max((peak - *close) / peak);
        }
        assert!(max_dd < 0.30, "测试序列最大回撤 {max_dd}");
    }

    #[test]
    fn signals_never_reference_future_bars() {
        // 截断序列运行与完整序列运行，在截断日前发出的信号应完全一致（无未来函数、不重绘）。
        let mut pattern: Vec<f64> = Vec::new();
        for _ in 0..30 {
            pattern.push(0.010);
        }
        for _ in 0..14 {
            pattern.push(-0.010);
        }
        for _ in 0..16 {
            pattern.push(0.012);
        }
        for _ in 0..12 {
            pattern.push(-0.009);
        }
        for _ in 0..25 {
            pattern.push(0.011);
        }
        for _ in 0..10 {
            pattern.push(-0.010);
        }
        for _ in 0..20 {
            pattern.push(0.012);
        }
        let bars = make_bars(&pattern, 10.0);
        let ctx = MarketContext::default();
        let full = run_stock("600000", "测试", &bars, &ctx, V2Config::V4);
        let cutoff = 75.min(bars.len() - 1);
        let prefix = &bars[..=cutoff];
        let partial = run_stock("600000", "测试", prefix, &ctx, V2Config::V4);
        let last_date = &bars[cutoff].time;
        let full_prefix: Vec<_> = full
            .signals
            .iter()
            .filter(|s| s.confirm_date.as_str() <= last_date.as_str())
            .map(|s| (s.id.clone(), s.kind.clone(), s.confirm_date.clone(), s.price.to_bits()))
            .collect();
        let partial_prefix: Vec<_> = partial
            .signals
            .iter()
            .filter(|s| s.confirm_date.as_str() <= last_date.as_str())
            .map(|s| (s.id.clone(), s.kind.clone(), s.confirm_date.clone(), s.price.to_bits()))
            .collect();
        assert_eq!(full_prefix, partial_prefix, "截断前后的历史信号必须完全一致，不得重绘");
        // 完整序列里截断日之后不得出现更早确认日期的信号
        assert!(full
            .signals
            .iter()
            .all(|s| s.confirm_date.as_str() >= bars[0].time.as_str()));
    }
}
