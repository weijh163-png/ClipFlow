//! V2.0 真实历史验证：V0~V4 递进对照 + 两个参考策略 + A 股执行规则 + 组合资金约束。
//!
//! 数据来源：本地 `market-library/daily.sqlite3`（腾讯证券前复权日线，全市场）。
//! 所有结论只基于该库实际覆盖的数据；数据缺口在报告中如实披露，不虚构补齐。

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Read;
use std::path::Path;

use chrono::NaiveDate;
use flate2::read::ZlibDecoder;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::market_odds;
use super::structure::{self as old_structure, Bar};
use super::v2_indicators::{drawdown, ma_series};
use super::v2_signal::{
    buy_fee, limit_rate, run_decline_reference, run_ma10_reference, run_stock, sell_fee, MarketContext,
    StockRun, V2Config, V2Signal, V2Trade, ALGO_VERSION, TRADE_BUDGET,
};

const REPORT_FILE: &str = "v2-validation-report.json";
const CONTEXT_FILE: &str = "v2-market-context.json";
const PORTFOLIO_CAPITAL: f64 = 500_000.0;

#[derive(Clone)]
pub struct UniverseStock {
    pub code: String,
    pub name: String,
    pub bars: Vec<Bar>,
}

fn decode_payload(bytes: &[u8]) -> Result<Vec<Bar>, String> {
    let mut json_bytes = Vec::new();
    ZlibDecoder::new(bytes)
        .take(32 * 1024 * 1024)
        .read_to_end(&mut json_bytes)
        .map_err(|err| format!("解压行情失败: {err}"))?;
    serde_json::from_slice(&json_bytes).map_err(|err| format!("解析行情失败: {err}"))
}

fn load_names(conn: &Connection) -> HashMap<String, String> {
    let mut names = HashMap::new();
    let Ok(raw) = conn.query_row(
        "SELECT value FROM meta WHERE key='market_rosters'",
        [],
        |row| row.get::<_, String>(0),
    ) else {
        return names;
    };
    let Ok(value) = serde_json::from_str::<Value>(&raw) else {
        return names;
    };
    for market in ["sh", "sz", "bj"] {
        if let Some(rows) = value[market]["rows"].as_array() {
            for row in rows {
                if let (Some(code), Some(name)) = (row[0].as_str(), row[1].as_str()) {
                    names.insert(code.to_string(), name.to_string());
                }
            }
        }
    }
    names
}

fn latest_session(conn: &Connection) -> String {
    conn.query_row("SELECT value FROM meta WHERE key='latest_session'", [], |row| {
        row.get::<_, String>(0)
    })
    .ok()
    .and_then(|text| serde_json::from_str::<String>(&text).ok())
    .unwrap_or_default()
}

/// 读取全市场前复权日线（只读 `bars` 表，保证复权基准一致）。
pub fn load_universe(root: &Path) -> Result<(Vec<UniverseStock>, String), String> {
    let db_path = root.join("market-library/daily.sqlite3");
    if !db_path.is_file() {
        return Err(format!("未找到全市场行情库: {}", db_path.display()));
    }
    let conn = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|err| format!("打开行情库失败: {err}"))?;
    let names = load_names(&conn);
    let session = latest_session(&conn);
    let mut stmt = conn
        .prepare("SELECT code, payload FROM bars ORDER BY code")
        .map_err(|err| format!("读取行情失败: {err}"))?;
    let rows = stmt
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?)))
        .map_err(|err| format!("读取行情失败: {err}"))?;
    let mut stocks = Vec::new();
    let mut total_bars = 0usize;
    for row in rows {
        let (code, payload) = row.map_err(|err| format!("读取行情失败: {err}"))?;
        let mut bars = decode_payload(&payload)?;
        bars.retain(|bar| {
            bar.valid()
                && [bar.open, bar.high, bar.low, bar.close, bar.volume]
                    .iter()
                    .all(|v| v.is_finite())
        });
        bars.sort_by(|a, b| a.time.cmp(&b.time));
        bars.dedup_by(|a, b| a.time == b.time);
        if bars.is_empty() {
            continue;
        }
        total_bars += bars.len();
        let name = names.get(&code).cloned().unwrap_or_default();
        stocks.push(UniverseStock { code, name, bars });
    }
    let version = format!("daily-{}-{}-{}", session, stocks.len(), total_bars);
    Ok((stocks, version))
}

/// 单只股票行情（同样只用 `bars` 表）。
pub fn load_stock(root: &Path, code: &str) -> Result<Option<UniverseStock>, String> {
    let db_path = root.join("market-library/daily.sqlite3");
    if !db_path.is_file() {
        return Err("未找到全市场行情库".into());
    }
    let conn = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|err| format!("打开行情库失败: {err}"))?;
    let names = load_names(&conn);
    let payload: Option<Vec<u8>> = conn
        .query_row("SELECT payload FROM bars WHERE code=?", [code], |row| row.get(0))
        .ok();
    let Some(payload) = payload else {
        return Ok(None);
    };
    let mut bars = decode_payload(&payload)?;
    bars.retain(|bar| bar.valid());
    bars.sort_by(|a, b| a.time.cmp(&b.time));
    bars.dedup_by(|a, b| a.time == b.time);
    Ok(Some(UniverseStock {
        code: code.to_string(),
        name: names.get(code).cloned().unwrap_or_default(),
        bars,
    }))
}

/// 用全市场横截面自建市场环境：站上 20 日均线的股票占比 + 5 日收益中位数。
pub fn build_market_context(universe: &[UniverseStock], data_version: &str) -> MarketContext {
    let mut above: HashMap<String, (usize, usize)> = HashMap::new();
    let mut rets5: HashMap<String, Vec<f64>> = HashMap::new();
    for stock in universe {
        let bars = &stock.bars;
        let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
        let ma20 = ma_series(&closes, 20);
        for (i, bar) in bars.iter().enumerate() {
            if let Some(m) = ma20[i] {
                let entry = above.entry(bar.time.clone()).or_insert((0, 0));
                entry.1 += 1;
                if bar.close > m {
                    entry.0 += 1;
                }
            }
            if i >= 5 && closes[i - 5] > 0.0 {
                let ret = closes[i] / closes[i - 5] - 1.0;
                if ret.is_finite() {
                    rets5.entry(bar.time.clone()).or_default().push(ret);
                }
            }
        }
    }
    let breadth = above
        .into_iter()
        .filter(|(_, (_, total))| *total > 0)
        .map(|(date, (count, total))| (date, count as f64 / total as f64))
        .collect();
    let median5 = rets5
        .into_iter()
        .map(|(date, mut values)| {
            values.sort_by(f64::total_cmp);
            let mid = values.len() / 2;
            let median = if values.len() % 2 == 0 {
                (values[mid - 1] + values[mid]) / 2.0
            } else {
                values[mid]
            };
            (date, median)
        })
        .collect();
    MarketContext {
        breadth,
        median5,
        data_version: data_version.to_string(),
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Metrics {
    pub settled: usize,
    pub unfilled: usize,
    pub pending: usize,
    pub win_rate: Option<f64>,
    pub mean_net: Option<f64>,
    pub median_net: Option<f64>,
    pub avg_win: Option<f64>,
    pub avg_loss: Option<f64>,
    pub payoff: Option<f64>,
    pub avg_mae: Option<f64>,
    pub mean_over_mae: Option<f64>,
    pub touch_minus8_20d: Option<f64>,
    pub avg_holding_days: Option<f64>,
    pub signal_frequency: Option<f64>,
    pub unfilled_rate: Option<f64>,
    pub delayed_rate: Option<f64>,
    pub profit_giveback: Option<f64>,
    pub worst: Option<f64>,
    pub best: Option<f64>,
}

fn mean(values: &[f64]) -> Option<f64> {
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
}

fn median_sorted(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mid = values.len() / 2;
    Some(if values.len() % 2 == 0 {
        (values[mid - 1] + values[mid]) / 2.0
    } else {
        values[mid]
    })
}

fn metrics_of(trades: &[&V2Trade], stocks: usize, years: f64) -> Metrics {
    let mut out = Metrics::default();
    let mut returns: Vec<f64> = Vec::new();
    let mut maes: Vec<f64> = Vec::new();
    let mut holds: Vec<f64> = Vec::new();
    let mut touch_total = 0usize;
    let mut touch_hit = 0usize;
    let mut delayed = 0usize;
    let mut entries = 0usize;
    let mut giveback: Vec<f64> = Vec::new();
    for trade in trades {
        match trade.status.as_str() {
            "settled" => {
                if let Some(net) = trade.net_return {
                    returns.push(net);
                }
                if let Some(mae) = trade.mae {
                    maes.push(mae);
                }
                if let Some(days) = trade.holding_days {
                    holds.push(days as f64);
                }
                if let Some(touched) = trade.touched_minus8_20d {
                    touch_total += 1;
                    if touched {
                        touch_hit += 1;
                    }
                }
                if trade.entry_date.is_some() {
                    entries += 1;
                    if trade.delayed_days > 0 {
                        delayed += 1;
                    }
                }
                if let (Some(net), Some(mfe)) = (trade.net_return, trade.mfe) {
                    if net > 0.0 {
                        giveback.push((mfe - net).max(0.0));
                    }
                }
                out.settled += 1;
            }
            "unfilled" => out.unfilled += 1,
            "pending" => out.pending += 1,
            _ => {}
        }
    }
    returns.sort_by(f64::total_cmp);
    out.win_rate = (!returns.is_empty()).then(|| {
        returns.iter().filter(|value| **value > 0.0).count() as f64 / returns.len() as f64
    });
    out.mean_net = mean(&returns);
    out.median_net = median_sorted(&returns);
    let wins: Vec<f64> = returns.iter().copied().filter(|v| *v > 0.0).collect();
    let losses: Vec<f64> = returns.iter().copied().filter(|v| *v < 0.0).collect();
    out.avg_win = mean(&wins);
    out.avg_loss = mean(&losses);
    out.payoff = match (out.avg_win, out.avg_loss) {
        (Some(w), Some(l)) if l < 0.0 => Some(w / -l),
        _ => None,
    };
    out.avg_mae = mean(&maes);
    out.mean_over_mae = match (out.mean_net, out.avg_mae) {
        (Some(net), Some(mae)) if mae < 0.0 => Some(net / -mae),
        _ => None,
    };
    out.touch_minus8_20d = (touch_total > 0).then(|| touch_hit as f64 / touch_total as f64);
    out.avg_holding_days = mean(&holds);
    let signals = out.settled + out.unfilled;
    out.signal_frequency = (stocks > 0 && years > 0.0).then(|| signals as f64 / (stocks as f64 * years));
    out.unfilled_rate = (signals > 0).then(|| out.unfilled as f64 / signals as f64);
    out.delayed_rate = (entries > 0).then(|| delayed as f64 / entries as f64);
    out.profit_giveback = mean(&giveback);
    out.worst = returns.first().copied();
    out.best = returns.last().copied();
    out
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PortfolioMetrics {
    pub capital: f64,
    pub trades_taken: usize,
    pub trades_skipped: usize,
    pub final_equity: f64,
    pub total_return: f64,
    pub max_drawdown: f64,
    pub trading_days: usize,
}

#[derive(Clone)]
struct OpenPosition {
    code: String,
    shares: u32,
    exit_date: String,
    exit_price: f64,
}

fn last_close(closes: &HashMap<String, Vec<(String, f64)>>, code: &str, date: &str) -> Option<f64> {
    let series = closes.get(code)?;
    match series.binary_search_by(|(time, _)| time.as_str().cmp(date)) {
        Ok(index) => Some(series[index].1),
        Err(0) => None,
        Err(index) => Some(series[index - 1].1),
    }
}

fn portfolio_of(
    trades: &[&V2Trade],
    dates: &[String],
    closes: &HashMap<String, Vec<(String, f64)>>,
) -> PortfolioMetrics {
    let mut settled: Vec<&&V2Trade> = trades
        .iter()
        .filter(|trade| {
            trade.status == "settled"
                && trade.entry_date.is_some()
                && trade.exit_date.is_some()
                && trade.entry_price.is_some()
                && trade.exit_price.is_some()
                && trade.shares > 0
        })
        .collect();
    settled.sort_by(|a, b| a.entry_date.cmp(&b.entry_date).then(a.code.cmp(&b.code)));
    let mut out = PortfolioMetrics {
        capital: PORTFOLIO_CAPITAL,
        final_equity: PORTFOLIO_CAPITAL,
        ..PortfolioMetrics::default()
    };
    if settled.is_empty() {
        return out;
    }
    let first_date = settled.first().unwrap().entry_date.clone().unwrap_or_default();
    let mut cursor = 0usize;
    let mut cash = PORTFOLIO_CAPITAL;
    let mut open: Vec<OpenPosition> = Vec::new();
    let mut peak = PORTFOLIO_CAPITAL;
    let mut max_dd = 0.0f64;
    let mut last_equity = PORTFOLIO_CAPITAL;
    for date in dates {
        if date < &first_date {
            continue;
        }
        // 开盘：先卖出到期持仓，释放资金。
        let mut remaining = Vec::new();
        for pos in open.drain(..) {
            if pos.exit_date <= *date {
                let gross = pos.shares as f64 * pos.exit_price;
                cash += gross - sell_fee(gross);
            } else {
                remaining.push(pos);
            }
        }
        open = remaining;
        // 开盘：按当日入场交易依次买入，资金不足则跳过。
        while cursor < settled.len() {
            let trade = settled[cursor];
            let Some(entry_date) = trade.entry_date.as_ref() else {
                cursor += 1;
                continue;
            };
            if entry_date > date {
                break;
            }
            if entry_date < date {
                cursor += 1;
                continue;
            }
            let entry_price = trade.entry_price.unwrap_or(0.0);
            let gross = trade.shares as f64 * entry_price;
            let cost = gross + buy_fee(gross);
            if cash >= cost && cost > 0.0 {
                cash -= cost;
                out.trades_taken += 1;
                open.push(OpenPosition {
                    code: trade.code.clone(),
                    shares: trade.shares,
                    exit_date: trade.exit_date.clone().unwrap_or_default(),
                    exit_price: trade.exit_price.unwrap_or(entry_price),
                });
            } else {
                out.trades_skipped += 1;
            }
            cursor += 1;
        }
        // 收盘：按当日（或最近）收盘价盯市。
        let mut equity = cash;
        for pos in &open {
            let mark = last_close(closes, &pos.code, date).unwrap_or(pos.exit_price);
            equity += pos.shares as f64 * mark;
        }
        out.trading_days += 1;
        last_equity = equity;
        if equity > peak {
            peak = equity;
        }
        let dd = (peak - equity) / peak;
        if dd > max_dd {
            max_dd = dd;
        }
    }
    out.final_equity = last_equity;
    out.total_return = last_equity / PORTFOLIO_CAPITAL - 1.0;
    out.max_drawdown = max_dd;
    out
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DataQuality {
    pub stocks: usize,
    pub total_bars: usize,
    pub first_date: String,
    pub last_date: String,
    pub stocks_under_120_bars: usize,
    pub zero_volume_bars: usize,
    pub flat_bars: usize,
    pub extreme_moves: usize,
    pub stale_stocks: usize,
    pub st_named_stocks: usize,
    pub delisted_covered: bool,
    pub has_unadjusted_price: bool,
    pub has_trading_calendar: bool,
    pub has_corporate_actions: bool,
    pub warnings: Vec<String>,
}

fn parse_day(text: &str) -> Option<NaiveDate> {
    let head = text.trim().get(..10).unwrap_or(text.trim());
    NaiveDate::parse_from_str(head, "%Y-%m-%d").ok()
}

fn inspect_quality(stocks: &[UniverseStock], session: &str, dates: &[String]) -> DataQuality {
    let mut q = DataQuality {
        stocks: stocks.len(),
        ..DataQuality::default()
    };
    let mut first = String::new();
    let mut last = String::new();
    let mut zero_vol = 0usize;
    let mut flat = 0usize;
    let mut extreme = 0usize;
    let mut under120 = 0usize;
    let mut stale = 0usize;
    let mut st = 0usize;
    for stock in stocks {
        q.total_bars += stock.bars.len();
        if stock.bars.len() < 120 {
            under120 += 1;
        }
        if stock.name.to_uppercase().contains("ST") {
            st += 1;
        }
        if let Some(first_bar) = stock.bars.first() {
            if first.is_empty() || first_bar.time < first {
                first = first_bar.time.clone();
            }
        }
        if let Some(last_bar) = stock.bars.last() {
            if last_bar.time > last {
                last = last_bar.time.clone();
            }
            let gap_days = dates
                .iter()
                .rev()
                .take_while(|date| date.as_str() > last_bar.time.as_str())
                .count();
            if gap_days > 5 {
                stale += 1;
            }
        }
        for i in 0..stock.bars.len() {
            let bar = &stock.bars[i];
            if bar.volume <= 0.0 {
                zero_vol += 1;
            }
            if (bar.high - bar.low).abs() < 1e-9 {
                flat += 1;
            }
            if i > 0 && stock.bars[i - 1].close > 0.0 {
                let ret = (bar.close / stock.bars[i - 1].close - 1.0).abs();
                if ret >= 0.095 {
                    extreme += 1;
                }
            }
        }
    }
    q.first_date = first;
    q.last_date = last;
    q.stocks_under_120_bars = under120;
    q.zero_volume_bars = zero_vol;
    q.flat_bars = flat;
    q.extreme_moves = extreme;
    q.stale_stocks = stale;
    q.st_named_stocks = st;
    q.delisted_covered = false;
    q.has_unadjusted_price = false;
    q.has_trading_calendar = true;
    q.has_corporate_actions = false;
    let span_days = dates
        .first()
        .zip(dates.last())
        .and_then(|(a, b)| parse_day(a).zip(parse_day(b)))
        .map(|(a, b)| (b - a).num_days())
        .unwrap_or(0);
    q.warnings.push(format!(
        "行情库每只股票最多约 {} 根日线（{} 至 {}，约 {:.1} 个月），仅约 1 年；60/20/20 切分后样本外只有约 {} 个交易日，且全部样本集中在同一段市场环境。",
        stocks.iter().map(|s| s.bars.len()).max().unwrap_or(0),
        q.first_date,
        q.last_date,
        span_days as f64 / 30.4,
        (dates.len() * 2 / 10).max(1)
    ));
    q.warnings.push(
        "行情库仅包含当前证券名录中的股票，没有历史已退市股票，存在幸存者偏差；退市/长期停牌期间的极端亏损未被样本覆盖。"
            .to_string(),
    );
    q.warnings.push(
        "只有前复权日线 OHLCV：没有不复权真实成交价、除权除息记录、复权因子、停牌标记、ST 变更历史与逐日涨跌停价。结构分析与收益计算都按前复权价进行，涨跌停与停牌只能按价格与成交量近似判断，可能与真实成交存在偏差。"
            .to_string(),
    );
    q.warnings.push(format!(
        "数据最新缓存日期为 {}（latest_session={}）；历史价格在每次除权后会被前复权重算，截至今日本地库内数据一致，但无法核对历史时点的原始报价。",
        q.last_date, session
    ));
    q
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Gate {
    pub name: String,
    pub passed: bool,
    pub detail: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Acceptance {
    pub candidate: String,
    pub baseline: String,
    pub segment: String,
    pub no_lookahead_verified: bool,
    pub gates: Vec<Gate>,
    pub passed: bool,
    pub production_algorithm: String,
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VariantReport {
    pub label: String,
    pub description: String,
    pub overall: Metrics,
    pub segments: BTreeMap<String, Metrics>,
    pub regimes: BTreeMap<String, Metrics>,
    pub portfolio: BTreeMap<String, PortfolioMetrics>,
    pub sample_trades: Vec<V2Trade>,
    pub worst_trades: Vec<V2Trade>,
}

fn regime_of(breadth: Option<f64>) -> &'static str {
    match breadth {
        Some(v) if v < 0.30 => "weak_market(站上MA20占比<30%)",
        Some(v) if v < 0.60 => "neutral_market(30%~60%)",
        Some(_) => "strong_market(>60%)",
        None => "unknown",
    }
}

fn split_bounds(dates: &[String]) -> (String, String) {
    let n = dates.len();
    if n == 0 {
        return (String::new(), String::new());
    }
    let dev = dates[((n as f64 * 0.6).floor() as usize).clamp(1, n) - 1].clone();
    let val = dates[((n as f64 * 0.8).floor() as usize).clamp(1, n) - 1].clone();
    (dev, val)
}

fn segment_for(date: &str, dev_end: &str, val_end: &str) -> &'static str {
    if date <= dev_end {
        "dev(前60%)"
    } else if date <= val_end {
        "validation(中20%)"
    } else {
        "oos(后20%)"
    }
}

fn exchange_of(code: &str) -> &'static str {
    if code.starts_with('6') {
        "sh"
    } else if code.starts_with('0') || code.starts_with('3') {
        "sz"
    } else {
        "bj"
    }
}

/// V0 旧算法：沿用旧 `structure::triggers` 的日线买点，按旧止损/目标/20 日规则退出，
/// 但统一用与 V1~V4 相同的资金、费用与 A 股成交约束，便于同口径比较。
pub fn run_v0(code: &str, bars: &[Bar]) -> Vec<V2Trade> {
    let mut trades = Vec::new();
    let n = bars.len();
    if n < 30 {
        return trades;
    }
    let last = &bars[n - 1];
    let Some(day) = parse_day(&last.time) else {
        return trades;
    };
    let Some(as_of) = day.and_hms_opt(15, 0, 0) else {
        return trades;
    };
    let signals = old_structure::triggers(code, exchange_of(code), bars, as_of);
    let mut index_by_date: HashMap<&str, usize> = HashMap::new();
    for (i, bar) in bars.iter().enumerate() {
        index_by_date.insert(bar.time.as_str(), i);
    }
    let mut ordered: Vec<&super::structure::Signal> = signals
        .iter()
        .filter(|signal| {
            signal.level == "观察" && old_structure::is_daily_buy(&signal.kind) && signal.state == "观察"
        })
        .collect();
    ordered.sort_by(|a, b| a.confirmed.cmp(&b.confirmed).then(a.kind.cmp(&b.kind)));
    for signal in ordered {
        let Some(&confirm_idx) = index_by_date.get(signal.confirmed.as_str()) else {
            continue;
        };
        let Some(entry_idx) = confirm_idx.checked_add(1).filter(|idx| *idx < n) else {
            continue;
        };
        let (Some(stop), Some(target), Some(upper)) = (signal.stop, signal.target, signal.ceiling) else {
            continue;
        };
        if !(stop > 0.0 && stop < target && upper > 0.0) {
            continue;
        }
        let entry_bar = &bars[entry_idx];
        if entry_bar.volume <= 0.0
            || (entry_bar.high - entry_bar.low).abs() < 1e-9
            || entry_bar.open <= stop
            || entry_bar.open > upper
        {
            trades.push(V2Trade {
                code: code.to_string(),
                variant: "V0".to_string(),
                status: "unfilled".to_string(),
                signal_date: bars[confirm_idx].time.clone(),
                exit_reason: "未成交".to_string(),
                unfilled_reason: Some(
                    "次日开盘低于失效价、高于上限价、零成交或单价K线，旧算法规则视为未成交".into(),
                ),
                buy_reason: format!("旧算法 {}：{}", signal.kind, signal.evidence),
                ..V2Trade::default()
            });
            continue;
        }
        let entry_price = entry_bar.open * (1.0 + 0.001);
        let shares = ((TRADE_BUDGET / (entry_price * 100.0)).floor() as u32) * 100;
        if shares == 0 {
            continue;
        }
        let gross = shares as f64 * entry_price;
        let fees_buy = buy_fee(gross);
        let cost = gross + fees_buy;
        let horizon_end = confirm_idx + 20;
        let mut trail = stop;
        // 待执行退出（前一日跌停/停牌无法卖出）：记录原因，等首个可卖交易日开盘价退出。
        let mut pending_exit: Option<String> = None;
        let mut exit: Option<(usize, f64, String)> = None;
        for j in entry_idx + 1..n {
            let prev = &bars[j - 1];
            if prev.volume > 0.0 && prev.high > prev.low {
                trail = trail.max(prev.low);
            }
            let bar = &bars[j];
            let is_flat = bar.volume <= 0.0 || (bar.high - bar.low).abs() < 1e-9;
            let mut intended: Option<(f64, String)> = None;
            if let Some(reason) = pending_exit.as_ref() {
                if !is_flat {
                    intended = Some((bar.open, reason.clone()));
                }
            } else if is_flat {
                if j >= horizon_end {
                    pending_exit = Some("到期但停牌，按首个可卖日开盘价退出".into());
                }
                continue;
            } else if bar.open <= trail {
                let locked = bar.open <= prev.close * (1.0 - limit_rate(code, "") + 0.005);
                if locked {
                    pending_exit = Some("跌破保护价遇跌停，待首个可卖日开盘退出".into());
                } else {
                    intended = Some((bar.open, "跳空或跌破保护价，按开盘价退出".into()));
                }
            } else if bar.open >= target {
                intended = Some((target, "跳空触达目标，按目标价保守退出".into()));
            } else if bar.low <= trail {
                intended = Some((
                    trail,
                    if trail > stop {
                        "触及已上移的保护价".into()
                    } else {
                        "触及失效条件（保护价）".into()
                    },
                ));
            } else if bar.high >= target {
                intended = Some((target, "达到首道压力目标".into()));
            } else if j >= horizon_end {
                intended = Some((bar.close, "持有 20 个交易日到期".into()));
            }
            if let Some((raw, reason)) = intended {
                exit = Some((j, raw, reason));
                break;
            }
        }
        let exit_idx = exit.as_ref().map(|(idx, _, _)| *idx).unwrap_or(n - 1);
        let sample_end = exit_idx.min(n - 1);
        let mae = bars[entry_idx..=sample_end]
            .iter()
            .map(|bar| bar.low / entry_price - 1.0)
            .fold(0.0f64, f64::min);
        let mfe = bars[entry_idx..=sample_end]
            .iter()
            .map(|bar| bar.high / entry_price - 1.0)
            .fold(0.0f64, f64::max);
        let touch_end = (entry_idx + 19).min(sample_end);
        let touched8 = bars[entry_idx..=touch_end]
            .iter()
            .any(|bar| bar.low <= entry_price * 0.92);
        let Some((exit_idx, exit_raw, reason)) = exit else {
            trades.push(V2Trade {
                code: code.to_string(),
                variant: "V0".to_string(),
                status: "pending".to_string(),
                signal_date: bars[confirm_idx].time.clone(),
                entry_date: Some(bars[entry_idx].time.clone()),
                entry_price: Some(entry_price),
                shares,
                fees: fees_buy,
                mae: Some(mae),
                mfe: Some(mfe),
                exit_reason: "数据结束时旧算法持仓尚未退出".to_string(),
                touched_minus8_20d: Some(touched8),
                buy_reason: format!("旧算法 {}：{}", signal.kind, signal.evidence),
                entry_index: Some(entry_idx),
                exit_index: None,
                ..V2Trade::default()
            });
            continue;
        };
        let exit_price = exit_raw * (1.0 - 0.001);
        let exit_gross = shares as f64 * exit_price;
        let fee_sell = sell_fee(exit_gross);
        let net_return = (exit_gross - fee_sell) / cost - 1.0;
        trades.push(V2Trade {
            code: code.to_string(),
            variant: "V0".to_string(),
            status: "settled".to_string(),
            signal_id: None,
            observe_date: None,
            signal_date: bars[confirm_idx].time.clone(),
            entry_date: Some(bars[entry_idx].time.clone()),
            entry_price: Some(entry_price),
            shares,
            exit_date: Some(bars[exit_idx].time.clone()),
            exit_price: Some(exit_price),
            fees: fees_buy + fee_sell,
            net_return: Some(net_return),
            mae: Some(mae),
            mfe: Some(mfe),
            holding_days: Some(exit_idx - entry_idx),
            exit_reason: reason.clone(),
            delayed_days: 0,
            unfilled_reason: None,
            touched_minus8_20d: Some(touched8),
            buy_reason: format!("旧算法 {}：{}", signal.kind, signal.evidence),
            exit_signal_date: Some(bars[exit_idx].time.clone()),
            segment: String::new(),
            entry_index: Some(entry_idx),
            exit_index: Some(exit_idx),
        });
    }
    trades
}

fn closes_map(stocks: &[UniverseStock]) -> HashMap<String, Vec<(String, f64)>> {
    stocks
        .iter()
        .map(|stock| {
            (
                stock.code.clone(),
                stock
                    .bars
                    .iter()
                    .map(|bar| (bar.time.clone(), bar.close))
                    .collect(),
            )
        })
        .collect()
}

fn variant_report(
    label: &str,
    description: &str,
    trades: &[V2Trade],
    stocks: usize,
    years: f64,
    dates: &[String],
    closes: &HashMap<String, Vec<(String, f64)>>,
    dev_end: &str,
    val_end: &str,
    ctx: &MarketContext,
) -> VariantReport {
    let all_refs: Vec<&V2Trade> = trades.iter().collect();
    let mut segments: BTreeMap<String, Metrics> = BTreeMap::new();
    for name in ["dev(前60%)", "validation(中20%)", "oos(后20%)"] {
        let subset: Vec<&V2Trade> = trades
            .iter()
            .filter(|trade| trade.segment == name)
            .collect();
        segments.insert(name.to_string(), metrics_of(&subset, stocks, years));
    }
    let mut regime_groups: BTreeMap<&'static str, Vec<&V2Trade>> = BTreeMap::new();
    for trade in trades {
        let key = regime_of(ctx.breadth_on(&trade.signal_date));
        regime_groups.entry(key).or_default().push(trade);
    }
    let mut regimes: BTreeMap<String, Metrics> = BTreeMap::new();
    for (key, subset) in regime_groups {
        regimes.insert(key.to_string(), metrics_of(&subset, stocks, years));
    }
    let mut portfolio: BTreeMap<String, PortfolioMetrics> = BTreeMap::new();
    portfolio.insert("all".to_string(), portfolio_of(&all_refs, dates, closes));
    for name in ["dev(前60%)", "validation(中20%)", "oos(后20%)"] {
        let subset: Vec<&V2Trade> = trades
            .iter()
            .filter(|trade| trade.segment == name)
            .collect();
        // 组合按分段单独起算（各段均以 50 万初始资金独立运行）。
        portfolio.insert(name.to_string(), portfolio_of(&subset, dates, closes));
    }
    let mut settled: Vec<&V2Trade> = trades
        .iter()
        .filter(|trade| trade.status == "settled")
        .collect();
    settled.sort_by(|a, b| a.signal_date.cmp(&b.signal_date).then(a.code.cmp(&b.code)));
    let sample_trades: Vec<V2Trade> = settled
        .iter()
        .filter(|trade| trade.segment.starts_with("oos"))
        .take(30)
        .map(|trade| (*trade).clone())
        .collect();
    let mut worst: Vec<&V2Trade> = settled
        .iter()
        .copied()
        .filter(|trade| trade.segment.starts_with("oos"))
        .collect();
    worst.sort_by(|a, b| {
        a.net_return
            .unwrap_or(0.0)
            .total_cmp(&b.net_return.unwrap_or(0.0))
    });
    let worst_trades: Vec<V2Trade> = worst.into_iter().take(20).map(|trade| trade.clone()).collect();
    let _ = (dev_end, val_end);
    VariantReport {
        label: label.to_string(),
        description: description.to_string(),
        overall: metrics_of(&all_refs, stocks, years),
        segments,
        regimes,
        portfolio,
        sample_trades,
        worst_trades,
    }
}

fn evaluate_acceptance(
    variants: &BTreeMap<String, VariantReport>,
    no_lookahead_verified: bool,
    oos_label: &str,
) -> Acceptance {
    let candidate = variants.get("V4");
    let baseline = variants.get("V0");
    let decline = variants.get("R2");
    let mut gates: Vec<Gate> = Vec::new();
    let seg = oos_label;
    let mut acc = Acceptance {
        candidate: "V4(+Chandelier Exit)".into(),
        baseline: "V0(旧算法 structure-5-confirmed)".into(),
        segment: seg.into(),
        no_lookahead_verified,
        ..Acceptance::default()
    };
    gates.push(Gate {
        name: "无未来函数".into(),
        passed: no_lookahead_verified,
        detail: if no_lookahead_verified {
            "截断序列复跑与完整序列复跑的历史信号完全一致；信号生成只读取当前收盘为止的数据".into()
        } else {
            "未来函数检查未通过".into()
        },
    });
    let Some(candidate) = candidate else {
        acc.gates = gates;
        acc.production_algorithm = "V0(旧算法，保持不变)".into();
        acc.note = "缺少候选版本结果".into();
        return acc;
    };
    let cand_seg = candidate.segments.get(seg).cloned().unwrap_or_default();
    let base_seg = baseline
        .and_then(|b| b.segments.get(seg).cloned())
        .unwrap_or_default();
    let dec_seg = decline
        .and_then(|b| b.segments.get(seg).cloned())
        .unwrap_or_default();

    gates.push(Gate {
        name: "样本不少于 100 笔".into(),
        passed: cand_seg.settled >= 100,
        detail: format!("候选 V4 在 {} 已平仓 {} 笔", seg, cand_seg.settled),
    });
    let positive = cand_seg.mean_net.unwrap_or(f64::NEG_INFINITY) > 0.0;
    gates.push(Gate {
        name: "扣费后净收益为正".into(),
        passed: positive,
        detail: format!(
            "V4 平均净收益 {:?}，中位净收益 {:?}",
            cand_seg.mean_net.map(|v| v * 100.0),
            cand_seg.median_net.map(|v| v * 100.0)
        ),
    });
    let mean_ok = match (cand_seg.mean_net, base_seg.mean_net) {
        (Some(c), Some(b)) => c >= b,
        _ => false,
    };
    let median_ok = match (cand_seg.median_net, base_seg.median_net) {
        (Some(c), Some(b)) => c >= b,
        _ => false,
    };
    gates.push(Gate {
        name: "平均与中位净收益不低于旧算法".into(),
        passed: mean_ok && median_ok,
        detail: format!(
            "V4 平均 {:?}% / 中位 {:?}% vs V0 平均 {:?}% / 中位 {:?}%",
            cand_seg.mean_net.map(|v| v * 100.0),
            cand_seg.median_net.map(|v| v * 100.0),
            base_seg.mean_net.map(|v| v * 100.0),
            base_seg.median_net.map(|v| v * 100.0)
        ),
    });
    let touch_ok = match (cand_seg.touch_minus8_20d, base_seg.touch_minus8_20d) {
        (Some(c), Some(b)) => c <= b,
        _ => false,
    };
    gates.push(Gate {
        name: "买入后 20 日触及 -8% 比例不高于旧算法".into(),
        passed: touch_ok,
        detail: format!(
            "V4 {:?}% vs V0 {:?}%",
            cand_seg.touch_minus8_20d.map(|v| v * 100.0),
            base_seg.touch_minus8_20d.map(|v| v * 100.0)
        ),
    });
    let mae_ok = match (cand_seg.mean_over_mae, base_seg.mean_over_mae) {
        (Some(c), Some(b)) => c >= b,
        _ => false,
    };
    gates.push(Gate {
        name: "平均净收益与 MAE 关系不劣于旧算法".into(),
        passed: mae_ok,
        detail: format!(
            "V4 平均净收益/|平均MAE| = {:?} vs V0 {:?}",
            cand_seg.mean_over_mae, base_seg.mean_over_mae
        ),
    });
    let vs_decline = match (
        cand_seg.mean_net,
        cand_seg.touch_minus8_20d,
        dec_seg.mean_net,
        dec_seg.touch_minus8_20d,
    ) {
        (Some(cm), Some(ct), Some(dm), Some(dt)) => {
            cm >= dm && ct <= dt && (cm > dm || ct < dt)
        }
        _ => false,
    };
    gates.push(Gate {
        name: "相对超跌参考策略不劣且至少一项改善".into(),
        passed: vs_decline,
        detail: format!(
            "V4 平均 {:?}% / -8%触及 {:?}% vs 参考策略 R2 平均 {:?}% / -8%触及 {:?}%（R2 已平仓 {} 笔）",
            cand_seg.mean_net.map(|v| v * 100.0),
            cand_seg.touch_minus8_20d.map(|v| v * 100.0),
            dec_seg.mean_net.map(|v| v * 100.0),
            dec_seg.touch_minus8_20d.map(|v| v * 100.0),
            dec_seg.settled
        ),
    });
    let passed = gates.iter().all(|gate| gate.passed);
    acc.passed = passed;
    acc.production_algorithm = if passed {
        "V4(+Chandelier Exit)：通过样本外验收，可作为新正式算法（仍需保留旧算法回退开关）".into()
    } else {
        "V0(旧算法 structure-5-confirmed)：新算法未通过样本外验收，旧算法继续作为正式算法".into()
    };
    acc.gates = gates;
    acc.note = if passed {
        "样本外全部门槛通过。".into()
    } else {
        "存在未通过门槛：按施工指令保留旧算法为正式算法，保留新算法研究结果，不伪造结论。".into()
    };
    acc
}

/// 运行完整验证并写入报告文件；同一数据版本已有报告时直接复用（force=true 重算）。
pub fn validate(root: &Path, force: bool) -> Result<Value, String> {
    let report_path = root.join(REPORT_FILE);
    if !force {
        if let Ok(text) = fs::read_to_string(&report_path) {
            if let Ok(value) = serde_json::from_str::<Value>(&text) {
                return Ok(value);
            }
        }
    }
    let (stocks, data_version) = load_universe(root)?;
    if stocks.len() < 100 {
        return Err("全市场行情样本不足，无法验证".into());
    }
    let ctx = build_market_context(&stocks, &data_version);
    // 缓存市场环境，供个股研判复用。
    let _ = fs::write(
        root.join(CONTEXT_FILE),
        serde_json::to_string(&json!({
            "data_version": ctx.data_version,
            "breadth": ctx.breadth,
            "median5": ctx.median5,
        }))
        .map_err(|err| err.to_string())?,
    );

    let mut dates: Vec<String> = stocks
        .iter()
        .flat_map(|stock| stock.bars.iter().map(|bar| bar.time.clone()))
        .collect();
    dates.sort();
    dates.dedup();
    let (dev_end, val_end) = split_bounds(&dates);
    let years = (dates.len() as f64 / 244.0).max(0.1);
    let closes = closes_map(&stocks);
    let session = latest_session_from(&data_version);
    let quality = inspect_quality(&stocks, &session, &dates);

    let mut variants: BTreeMap<String, Vec<V2Trade>> = BTreeMap::new();
    for label in ["V0", "V1", "V2", "V3", "V4", "R1", "R2"] {
        variants.insert(label.to_string(), Vec::new());
    }
    // 检查无未来函数的真实样本截断复跑（前 6 只股票，V4）。
    let mut no_lookahead_verified = true;
    for stock in stocks.iter().take(6) {
        let full = run_stock(&stock.code, &stock.name, &stock.bars, &ctx, V2Config::V4);
        let cutoff = stock.bars.len() * 8 / 10;
        if cutoff < 30 {
            continue;
        }
        let partial = run_stock(&stock.code, &stock.name, &stock.bars[..cutoff], &ctx, V2Config::V4);
        let last_date = &stock.bars[cutoff - 1].time;
        let a: Vec<_> = full
            .signals
            .iter()
            .filter(|s| s.confirm_date.as_str() <= last_date.as_str())
            .map(|s| (&s.id, &s.kind, &s.confirm_date, s.price.to_bits()))
            .collect();
        let b: Vec<_> = partial
            .signals
            .iter()
            .filter(|s| s.confirm_date.as_str() <= last_date.as_str())
            .map(|s| (&s.id, &s.kind, &s.confirm_date, s.price.to_bits()))
            .collect();
        if a != b {
            no_lookahead_verified = false;
        }
    }

    let mut summaries: BTreeMap<String, StockSummary> = BTreeMap::new();
    for stock in stocks.iter() {
        let mut runs: [StockRun; 4] = [
            run_stock(&stock.code, &stock.name, &stock.bars, &ctx, V2Config::V1),
            run_stock(&stock.code, &stock.name, &stock.bars, &ctx, V2Config::V2),
            run_stock(&stock.code, &stock.name, &stock.bars, &ctx, V2Config::V3),
            run_stock(&stock.code, &stock.name, &stock.bars, &ctx, V2Config::V4),
        ];
        summaries.insert(stock.code.clone(), summarize_stock(stock, &runs[3]));
        for (offset, run) in runs.iter_mut().enumerate() {
            let label = ["V1", "V2", "V3", "V4"][offset];
            for trade in run.trades.drain(..) {
                let mut trade = trade;
                trade.segment = segment_for(&trade.signal_date, &dev_end, &val_end).to_string();
                variants.get_mut(label).unwrap().push(trade);
            }
        }
        for mut trade in run_v0(&stock.code, &stock.bars) {
            trade.segment = segment_for(&trade.signal_date, &dev_end, &val_end).to_string();
            variants.get_mut("V0").unwrap().push(trade);
        }
        for mut trade in run_ma10_reference(&stock.code, &stock.name, &stock.bars, "R1") {
            trade.segment = segment_for(&trade.signal_date, &dev_end, &val_end).to_string();
            variants.get_mut("R1").unwrap().push(trade);
        }
        for mut trade in run_decline_reference(&stock.code, &stock.name, &stock.bars, "R2") {
            trade.segment = segment_for(&trade.signal_date, &dev_end, &val_end).to_string();
            variants.get_mut("R2").unwrap().push(trade);
        }
    }

    let descriptions: BTreeMap<&str, &str> = [
        ("V0", "旧算法 structure-5-confirmed 日线买点 + 旧止损/目标/20日退出，统一费用与成交约束"),
        ("V1", "CZSC 核心：底部观察 + 回踩守住低点后收盘转强买入 + 结构退出"),
        ("V2", "V1 + 多周期（已完成周线站上 10 周均线过滤）"),
        ("V3", "V2 + 动能（MACD 柱改善/为正）+ 量价（OBV 或量能）+ 市场环境（宽度≥30% 与相对强弱）"),
        ("V4", "V3 + Chandelier Exit（ATR22 / 22日最高价 / 3倍，只向有利方向移动）"),
        ("R1", "参考策略一：10 日均线反转（收盘上穿买入、跌破卖出，次日开盘执行）"),
        ("R2", "参考策略二：120 日回撤≥30% 后下一可交易交易日买入，持有 20 个交易日"),
    ]
    .into_iter()
    .collect();

    let mut reports: BTreeMap<String, VariantReport> = BTreeMap::new();
    for (label, list) in &variants {
        let report = variant_report(
            label,
            descriptions.get(label.as_str()).copied().unwrap_or(""),
            list,
            stocks.len(),
            years,
            &dates,
            &closes,
            &dev_end,
            &val_end,
            &ctx,
        );
        reports.insert(label.clone(), report);
    }

    let acceptance = evaluate_acceptance(&reports, no_lookahead_verified, "oos(后20%)");

    // 写出每只股票的 V4 摘要，供智能选股与研判页复用（含数据版本，可校验是否过期）。
    let summaries_payload = json!({
        "dataVersion": data_version,
        "session": session,
        "count": stocks.len(),
        "generatedAt": chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        "rows": summaries,
    });
    let _ = fs::write(
        root.join(SUMMARIES_FILE),
        serde_json::to_string(&summaries_payload).map_err(|err| err.to_string())?,
    );

    let conclusions = build_conclusions(&reports, &quality, &acceptance, &dates);
    let generated_at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let report_value = json!({
        "algoVersion": ALGO_VERSION,
        "dataVersion": data_version,
        "generatedAt": generated_at,
        "stocks": stocks.len(),
        "bars": quality.total_bars,
        "tradingDays": dates.len(),
        "dataSpan": {"from": quality.first_date, "to": quality.last_date},
        "split": {
            "devEnd": dev_end,
            "validationEnd": val_end,
            "devDays": dates.iter().filter(|d| d.as_str() <= dev_end.as_str()).count(),
            "validationDays": dates.iter().filter(|d| d.as_str() > dev_end.as_str() && d.as_str() <= val_end.as_str()).count(),
            "oosDays": dates.iter().filter(|d| d.as_str() > val_end.as_str()).count(),
        },
        "dataQuality": quality,
        "variants": reports,
        "acceptance": acceptance,
        "conclusions": conclusions,
        "tradeFiles": {},
    });
    let mut report_value = report_value;
    // 写出交易明细（全量 V0 与 V4，其余版本保留汇总）。
    let mut trade_files = serde_json::Map::new();
    for label in ["V0", "V4"] {
        if let Some(list) = variants.get(label) {
            let filename = format!("v2-trades-{}.jsonl", label.to_lowercase());
            let path = root.join(&filename);
            let mut buffer = String::new();
            for trade in list {
                if let Ok(line) = serde_json::to_string(trade) {
                    buffer.push_str(&line);
                    buffer.push('\n');
                }
            }
            if fs::write(&path, buffer).is_ok() {
                trade_files.insert(label.to_string(), json!(filename));
            }
        }
    }
    report_value["tradeFiles"] = Value::Object(trade_files);
    fs::write(&report_path, serde_json::to_string_pretty(&report_value).map_err(|err| err.to_string())?)
        .map_err(|err| format!("写入验证报告失败: {err}"))?;
    Ok(report_value)
}

fn latest_session_from(data_version: &str) -> String {
    data_version
        .trim_start_matches("daily-")
        .split('-')
        .next()
        .unwrap_or("")
        .to_string()
}

fn build_conclusions(
    reports: &BTreeMap<String, VariantReport>,
    quality: &DataQuality,
    acceptance: &Acceptance,
    dates: &[String],
) -> Vec<String> {
    let mut out = Vec::new();
    out.push(format!(
        "验证区间 {} 至 {}，共 {} 个交易日、{} 只股票、{} 根日线；切分为前60%/中20%/后20%三段。",
        quality.first_date,
        quality.last_date,
        dates.len(),
        quality.stocks,
        quality.total_bars
    ));
    for label in ["V0", "V1", "V2", "V3", "V4", "R1", "R2"] {
        if let Some(report) = reports.get(label) {
            let oos = report.segments.get("oos(后20%)").cloned().unwrap_or_default();
            out.push(format!(
                "{} 样本外：已平仓 {} 笔，平均净收益 {:.2}%，中位 {:.2}%，胜率 {:.1}%，-8%触及 {:?}，平均MAE {:.2}%，未成交 {} 笔，组合收益 {:.2}%，最大回撤 {:.2}%。",
                label,
                oos.settled,
                oos.mean_net.unwrap_or(0.0) * 100.0,
                oos.median_net.unwrap_or(0.0) * 100.0,
                oos.win_rate.unwrap_or(0.0) * 100.0,
                oos.touch_minus8_20d.map(|v| format!("{:.1}%", v * 100.0)).unwrap_or_else(|| "无".into()),
                oos.avg_mae.unwrap_or(0.0) * 100.0,
                oos.unfilled,
                report
                    .portfolio
                    .get("oos(后20%)")
                    .map(|p| p.total_return * 100.0)
                    .unwrap_or(0.0),
                report
                    .portfolio
                    .get("oos(后20%)")
                    .map(|p| p.max_drawdown * 100.0)
                    .unwrap_or(0.0),
            ));
        }
    }
    out.push(format!("验收结论：{}", acceptance.production_algorithm));
    out.push(format!("验收说明：{}", acceptance.note));
    for gate in &acceptance.gates {
        out.push(format!(
            "门槛「{}」{}：{}",
            gate.name,
            if gate.passed { "通过" } else { "未通过" },
            gate.detail
        ));
    }
    out.push(format!(
        "数据限制：行情只有约 1 年前复权日线且不含退市股，样本外仅 {} 个交易日，结论的统计显著性与跨市场环境代表性有限；正式采用前应持续滚动验证。",
        dates.len() * 2 / 10
    ));
    out
}

/// 个股研判：返回单个股票在指定版本下的信号、交易与当前状态。
const NOTICES_FILE: &str = "v2-notices.json";

#[derive(Clone, Debug, Deserialize, Default)]
pub struct NoticeFinding {
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub level: String,
    #[serde(default)]
    pub art: String,
    #[serde(default)]
    pub link: String,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NoticeEntry {
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub scanned: usize,
    #[serde(default)]
    pub complete: bool,
    #[serde(default)]
    pub fetched_at: String,
    #[serde(default)]
    pub counts: BTreeMap<String, usize>,
    #[serde(default)]
    pub findings: Vec<NoticeFinding>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct NoticesFile {
    #[serde(default)]
    built_at: Option<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    session: Option<String>,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
    #[serde(default)]
    count: Option<usize>,
    #[serde(default)]
    codes: BTreeMap<String, NoticeEntry>,
}

#[derive(Clone, Debug, Default)]
struct NoticeBook {
    built_at: String,
    source: String,
    session: String,
    from: String,
    to: String,
    declared: usize,
    valid: usize,
    /// 只有公告目录覆盖全市场 90% 以上时才允许参与风险过滤，避免「资料缺失的股票反而没被排除」。
    usable: bool,
    codes: BTreeMap<String, NoticeEntry>,
}

fn load_notices(root: &Path) -> NoticeBook {
    let Ok(text) = fs::read_to_string(root.join(NOTICES_FILE)) else {
        return NoticeBook::default();
    };
    let Ok(file) = serde_json::from_str::<NoticesFile>(&text) else {
        return NoticeBook::default();
    };
    let valid = file.codes.values().filter(|entry| entry.error.is_none()).count();
    let declared = file.count.unwrap_or(0);
    NoticeBook {
        built_at: file.built_at.unwrap_or_default(),
        source: file.source.unwrap_or_default(),
        session: file.session.unwrap_or_default(),
        from: file.from.unwrap_or_default(),
        to: file.to.unwrap_or_default(),
        declared,
        valid,
        usable: declared > 0 && valid * 100 >= declared * 90,
        codes: file.codes,
    }
}

fn notices_json(entry: Option<&NoticeEntry>, book: &NoticeBook) -> Value {
    if !book.usable {
        return json!({
            "available": false,
            "note": if book.declared == 0 {
                "公告风险缓存尚未建成；公告目录资料不足，不机械显示「待核实」，也不等于没有风险".to_string()
            } else {
                format!(
                    "公告缓存仅覆盖 {}/{} 只股票（不足 90%），未用于风险过滤与结论；公告目录资料不足，不等于没有风险",
                    book.valid, book.declared
                )
            },
            "coverage": {"valid": book.valid, "declared": book.declared, "usable": false},
            "source": book.source,
            "windowFrom": book.from,
            "windowTo": book.to,
            "builtAt": book.built_at,
        });
    }
    let Some(entry) = entry else {
        return json!({
            "available": false,
            "note": "未取得该股公告数据（缓存未构建或抓取失败）；公告风险资料不足，不显示「待核实」，也不等于没有风险",
            "source": book.source,
            "windowFrom": book.from,
            "windowTo": book.to,
            "builtAt": book.built_at,
        });
    };
    if entry.error.is_some() {
        return json!({
            "available": false,
            "note": "该股公告目录抓取失败；公告风险资料不足，不等于没有风险",
            "source": book.source,
            "builtAt": book.built_at,
        });
    }
    let majors: Vec<Value> = entry
        .findings
        .iter()
        .filter(|item| item.level == "major")
        .take(12)
        .map(|item| json!({"date": item.date, "title": item.title, "art": item.art, "link": item.link}))
        .collect();
    let watches: Vec<Value> = entry
        .findings
        .iter()
        .filter(|item| item.level == "watch")
        .take(12)
        .map(|item| json!({"date": item.date, "title": item.title, "art": item.art, "link": item.link}))
        .collect();
    json!({
        "available": true,
        "windowFrom": entry.from,
        "windowTo": entry.to,
        "total": entry.total,
        "scanned": entry.scanned,
        "complete": entry.complete,
        "fetchedAt": entry.fetched_at,
        "counts": {"major": entry.counts.get("major").copied().unwrap_or(0), "watch": entry.counts.get("watch").copied().unwrap_or(0)},
        "major": majors,
        "watch": watches,
        "categories": {
            "confirmedMajor": "公告标题命中「立案调查 / 财务造假 / 终止上市 / 债务违约 / 破产重整 / 重大违法」等词，且未出现「不涉及 / 不存在 / 已结案」等抵消词",
            "generalWatch": "公告标题命中「诉讼 / 仲裁 / 监管问询 / 业绩预亏 / 商誉减值 / 股权质押 / 冻结」等词",
            "potential": "仅凭标题无法判断潜在风险，需要阅读公告正文与附件后才能定级",
            "rumor": "本地未接入传闻 / 互动平台 / 股吧数据源，不判定传闻类信息",
            "insufficient": "公告目录缺失或抓取不完整时明确标为资料不足，不当作「无风险」"
        },
        "note": "本地只按公告标题规则分级，未解析公告正文与附件；已确认重大风险=标题规则命中，一般关注=需人工看原文。资料不足时如实提示，不机械显示「待核实」。完整结论请在主界面发起 AI 专家研判",
        "source": book.source,
        "builtAt": book.built_at,
    })
}

const VALUATION_FILE: &str = "v2-valuation.json";

#[derive(Clone, Debug, Deserialize, Default)]
pub struct ValMetric {
    #[serde(default)]
    pub percentile: Option<f64>,
    #[serde(default)]
    pub samples: usize,
    #[serde(default)]
    pub complete: bool,
    #[serde(default)]
    pub median: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct ValWindow {
    #[serde(default)]
    pub pe: ValMetric,
    #[serde(default)]
    pub pb: ValMetric,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ValEntry {
    #[serde(default)]
    pub as_of: String,
    #[serde(default)]
    pub stale: bool,
    #[serde(default)]
    pub pe: Option<f64>,
    #[serde(default)]
    pub pb: Option<f64>,
    #[serde(default)]
    pub ps: Option<f64>,
    #[serde(default)]
    pub price: Option<f64>,
    #[serde(default)]
    pub pe_negative: bool,
    #[serde(default)]
    pub rows: usize,
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub windows: BTreeMap<String, ValWindow>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ValuationFile {
    #[serde(default)]
    built_at: Option<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    session: Option<String>,
    #[serde(default)]
    count: Option<usize>,
    #[serde(default)]
    codes: BTreeMap<String, ValEntry>,
}

#[derive(Clone, Debug, Default)]
struct ValuationBook {
    built_at: String,
    source: String,
    session: String,
    codes: BTreeMap<String, ValEntry>,
}

fn load_valuation(root: &Path) -> ValuationBook {
    let Ok(text) = fs::read_to_string(root.join(VALUATION_FILE)) else {
        return ValuationBook::default();
    };
    let Ok(file) = serde_json::from_str::<ValuationFile>(&text) else {
        return ValuationBook::default();
    };
    ValuationBook {
        built_at: file.built_at.unwrap_or_default(),
        source: file.source.unwrap_or_default(),
        session: file.session.unwrap_or_default(),
        codes: file.codes,
    }
}

/// 主口径历史估值分位：优先 5 年 PE（样本完整），不足退回 3 年、再退回 10 年。
/// 当前 PE 为负不给 PE 分位（负 PE 不是低估值优势）；数据过期/缺失/抓取失败也返回 None。
/// 返回（分位, 窗口年数, 指标, 说明）。
fn primary_valuation(entry: &ValEntry) -> (Option<f64>, Option<u8>, &'static str, &'static str) {
    if entry.error.is_some() {
        return (None, None, "缺失", "该股估值数据抓取失败，未参与估值筛选");
    }
    if entry.stale || entry.as_of.is_empty() {
        return (None, None, "缺失", "估值数据过期或缺失，未参与估值筛选");
    }
    if entry.pe_negative {
        return (None, None, "PE_TTM", "当前 PE_TTM 为负，负 PE 不作低估值优势；可单独参考 PB 分位");
    }
    for (key, years) in [("5", 5u8), ("3", 3u8), ("10", 10u8)] {
        if let Some(window) = entry.windows.get(key) {
            if window.pe.complete {
                if let Some(value) = window.pe.percentile {
                    return (Some(value), Some(years), "PE_TTM", "历史 PE_TTM 分位（同一统计日、近若干年可比样本内计算）");
                }
            }
        }
    }
    (None, None, "缺失", "历史 PE 样本不足，无法计算分位")
}

fn valuation_json(entry: Option<&ValEntry>, book: &ValuationBook) -> Value {
    let Some(entry) = entry else {
        return json!({
            "available": false,
            "note": "未取得该股历史估值数据（缓存未构建、新股或数据源失败），不填 0、不参与估值筛选",
            "source": book.source,
            "session": book.session,
            "builtAt": book.built_at,
        });
    };
    let (primary, years, metric, note) = primary_valuation(entry);
    let window_json = |key: &str| -> Value {
        match entry.windows.get(key) {
            Some(window) => json!({
                "pe": {
                    "percentile": window.pe.percentile, "samples": window.pe.samples,
                    "complete": window.pe.complete, "median": window.pe.median,
                },
                "pb": {
                    "percentile": window.pb.percentile, "samples": window.pb.samples,
                    "complete": window.pb.complete, "median": window.pb.median,
                },
            }),
            None => Value::Null,
        }
    };
    json!({
        "available": true,
        "asOf": entry.as_of,
        "stale": entry.stale,
        "pe": entry.pe,
        "pb": entry.pb,
        "ps": entry.ps,
        "price": entry.price,
        "peNegative": entry.pe_negative,
        "rows": entry.rows,
        "from": entry.from,
        "primary": {"percentile": primary, "years": years, "metric": metric, "note": note},
        "windows": {"3": window_json("3"), "5": window_json("5"), "10": window_json("10")},
        "source": book.source,
        "session": book.session,
        "builtAt": book.built_at,
        "note": "估值分位来自东方财富逐日估值日报；窗口内样本不足标记 complete=false 且不用于主口径；负 PE 不给 PE 分位",
    })
}

pub fn stock_analysis(root: &Path, code: &str, variant: Option<&str>) -> Result<Value, String> {
    let Some(stock) = load_stock(root, code)? else {
        return Err(format!("行情库中没有 {code} 的历史日线"));
    };
    let ctx = load_or_build_context(root, &stock)?;
    let report = fs::read_to_string(root.join(REPORT_FILE))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    let production = report
        .as_ref()
        .and_then(|value| value["acceptance"]["production_algorithm"].as_str())
        .map(|text| if text.starts_with("V4") { "V4" } else { "V0" })
        .unwrap_or("V4");
    // 研判页默认展示新信号引擎（V4）；旧算法是否被替换以验收结论为准。
    let requested = variant.unwrap_or("V4");
    let config = match requested {
        "V1" => V2Config::V1,
        "V2" => V2Config::V2,
        "V3" => V2Config::V3,
        _ => V2Config::V4,
    };
    let run = run_stock(&stock.code, &stock.name, &stock.bars, &ctx, config);
    let closes: Vec<f64> = stock.bars.iter().map(|bar| bar.close).collect();
    let drawdown_120 = drawdown(&closes, closes.len().saturating_sub(1), 120);
    let book = load_valuation(root);
    let valuation = valuation_json(book.codes.get(&stock.code), &book);
    let notice_book = load_notices(root);
    let notices = notices_json(notice_book.codes.get(&stock.code), &notice_book);
    Ok(json!({
        "code": stock.code,
        "name": stock.name,
        "variant": config.variant,
        "production": production,
        "algoVersion": ALGO_VERSION,
        "dataVersion": ctx.data_version,
        "barCount": stock.bars.len(),
        "from": stock.bars.first().map(|bar| bar.time.clone()),
        "through": stock.bars.last().map(|bar| bar.time.clone()),
        "lastClose": stock.bars.last().map(|bar| bar.close),
        "drawdown120": drawdown_120,
        "drawdown250": drawdown(&closes, closes.len().saturating_sub(1), 250),
        "pricePercentile": {
            "below": closes.iter().filter(|value| **value < *closes.last().unwrap_or(&0.0)).count(),
            "samples": closes.len(),
            "through": stock.bars.last().map(|bar| bar.time.clone()),
        },
        "finalState": run.final_state,
        "bars": stock.bars.iter().map(|bar| json!({
            "time": bar.time, "open": bar.open, "high": bar.high, "low": bar.low,
            "close": bar.close, "volume": bar.volume,
        })).collect::<Vec<_>>(),
        "signals": run.signals,
        "trades": run.trades,
        "valuation": valuation,
        "notices": notices,
        "dataNotes": [
            "库内仅约 1 年前复权日线，价格分位与历史验证只代表这段区间",
            "前复权收益计算包含分红再投资调整，但缺少不复权成交价与逐日涨跌停价",
            "行情库不含已退市股票，存在幸存者偏差"
        ],
    }))
}

fn load_or_build_context(root: &Path, stock: &UniverseStock) -> Result<MarketContext, String> {
    let cache_path = root.join(CONTEXT_FILE);
    if let Ok(text) = fs::read_to_string(&cache_path) {
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            let data_version = value["data_version"].as_str().unwrap_or("").to_string();
            if !data_version.is_empty() {
                let breadth = value["breadth"]
                    .as_object()
                    .map(|map| {
                        map.iter()
                            .filter_map(|(k, v)| v.as_f64().map(|f| (k.clone(), f)))
                            .collect::<HashMap<_, _>>()
                    })
                    .unwrap_or_default();
                let median5 = value["median5"]
                    .as_object()
                    .map(|map| {
                        map.iter()
                            .filter_map(|(k, v)| v.as_f64().map(|f| (k.clone(), f)))
                            .collect::<HashMap<_, _>>()
                    })
                    .unwrap_or_default();
                // 缓存覆盖该股票最后日期即可直接使用。
                if stock
                    .bars
                    .last()
                    .is_some_and(|bar| breadth.contains_key(&bar.time))
                {
                    return Ok(MarketContext {
                        breadth,
                        median5,
                        data_version,
                    });
                }
            }
        }
    }
    let (universe, data_version) = load_universe(root)?;
    let ctx = build_market_context(&universe, &data_version);
    if let Ok(text) = serde_json::to_string(&json!({
        "data_version": ctx.data_version,
        "breadth": ctx.breadth,
        "median5": ctx.median5,
    })) {
        let _ = fs::write(&cache_path, text);
    }
    Ok(ctx)
}


const SUMMARIES_FILE: &str = "v2-stock-summaries.json";

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct StockSummary {
    pub code: String,
    pub name: String,
    pub state: String,
    pub last_signals: Vec<V2Signal>,
    pub trades: usize,
    pub mean_net: Option<f64>,
    pub win_rate: Option<f64>,
    pub touch8: Option<f64>,
    pub drawdown120: Option<f64>,
    pub drawdown250: Option<f64>,
    /// 最新收盘价在库内全部历史收盘价中的分位（0~1，越高越贵）。仅覆盖库内约 1 年数据。
    pub price_percentile: Option<f64>,
    pub bars: usize,
    pub from: String,
    pub through: String,
    pub last_close: Option<f64>,
}

fn summarize_stock(stock: &UniverseStock, run: &StockRun) -> StockSummary {
    let closes: Vec<f64> = stock.bars.iter().map(|bar| bar.close).collect();
    let n = closes.len();
    let last_idx = n.saturating_sub(1);
    let last = closes.last().copied().unwrap_or(0.0);
    let below = closes.iter().filter(|value| **value < last).count();
    let price_percentile = (n > 0).then(|| below as f64 / n.max(2) as f64);
    let settled: Vec<&V2Trade> = run
        .trades
        .iter()
        .filter(|trade| trade.status == "settled" && trade.net_return.is_some())
        .collect();
    let returns: Vec<f64> = settled.iter().filter_map(|trade| trade.net_return).collect();
    let touches: Vec<bool> = settled
        .iter()
        .filter_map(|trade| trade.touched_minus8_20d)
        .collect();
    let start = run.signals.len().saturating_sub(4);
    StockSummary {
        code: stock.code.clone(),
        name: stock.name.clone(),
        state: run.final_state.clone(),
        last_signals: run.signals[start..].to_vec(),
        trades: settled.len(),
        mean_net: mean(&returns),
        win_rate: (!returns.is_empty())
            .then(|| returns.iter().filter(|value| **value > 0.0).count() as f64 / returns.len() as f64),
        touch8: (!touches.is_empty())
            .then(|| touches.iter().filter(|value| **value).count() as f64 / touches.len() as f64),
        drawdown120: drawdown(&closes, last_idx, 120),
        drawdown250: drawdown(&closes, last_idx, 250),
        price_percentile,
        bars: n,
        from: stock.bars.first().map(|bar| bar.time.clone()).unwrap_or_default(),
        through: stock.bars.last().map(|bar| bar.time.clone()).unwrap_or_default(),
        last_close: Some(last),
    }
}

fn quick_market_stamp(root: &Path) -> Result<(String, usize), String> {
    let db_path = root.join("market-library/daily.sqlite3");
    let conn = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|err| format!("打开行情库失败: {err}"))?;
    let session = latest_session(&conn);
    let count: usize = conn
        .query_row("SELECT COUNT(*) FROM bars", [], |row| row.get(0))
        .map_err(|err| format!("读取行情库失败: {err}"))?;
    Ok((session, count))
}

/// 读取每只股票 V4 摘要；缓存过期（数据版本或股票数变化）时重建。
pub fn stock_summaries(root: &Path) -> Result<BTreeMap<String, StockSummary>, String> {
    let (session, count) = quick_market_stamp(root)?;
    let path = root.join(SUMMARIES_FILE);
    if let Ok(text) = fs::read_to_string(&path) {
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            let cached_session = value["session"].as_str().unwrap_or("");
            let cached_count = value["count"].as_u64().unwrap_or(0) as usize;
            if cached_session == session && cached_count == count {
                if let Ok(rows) = serde_json::from_value::<BTreeMap<String, StockSummary>>(value["rows"].clone()) {
                    if rows.len() == count {
                        return Ok(rows);
                    }
                }
            }
        }
    }
    let (stocks, data_version) = load_universe(root)?;
    let ctx = load_or_build_context(root, stocks.first().ok_or("行情库为空")?)?;
    let _ = data_version;
    let mut rows = BTreeMap::new();
    for stock in &stocks {
        let run = run_stock(&stock.code, &stock.name, &stock.bars, &ctx, V2Config::V4);
        rows.insert(stock.code.clone(), summarize_stock(stock, &run));
    }
    let payload = json!({
        "dataVersion": ctx.data_version,
        "session": session,
        "count": stocks.len(),
        "generatedAt": chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        "rows": rows,
    });
    let _ = fs::write(&path, serde_json::to_string(&payload).map_err(|err| err.to_string())?);
    Ok(rows)
}

#[derive(Clone, Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SelectOptions {
    /// 阶段回撤门槛（默认 0.30），传 0 表示不限制。
    pub min_drawdown: Option<f64>,
    /// 值博率门槛（默认 1.2）。
    pub min_odds: Option<f64>,
    /// 是否只保留智能买点达到后台质量要求的股票（默认 true）。
    pub require_buy: Option<bool>,
    /// 是否排除明显风险股票（默认 true）。
    pub exclude_risk: Option<bool>,
    /// 历史估值分位上限（默认 0.30，即只保留历史 PE 分位 ≤30% 的股票）。
    /// 传负数表示不限估值分位（含估值资料缺失者也可入选）；传 ≥1.0 表示只要求估值资料齐全。
    pub max_valuation: Option<f64>,
    pub limit: Option<usize>,
}

fn load_local_risk_flags(root: &Path) -> HashMap<String, Vec<String>> {
    let mut map = HashMap::new();
    if let Ok(text) = fs::read_to_string(root.join("v2-risk-flags.json")) {
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            if let Some(object) = value.as_object() {
                for (code, list) in object {
                    let items: Vec<String> = list
                        .as_array()
                        .map(|array| array.iter().filter_map(|item| item.as_str().map(|s| s.to_string())).collect())
                        .unwrap_or_default();
                    if !items.is_empty() {
                        map.insert(code.clone(), items);
                    }
                }
            }
        }
    }
    map
}

fn short_title(title: &str, limit: usize) -> String {
    let cleaned = title.trim();
    if cleaned.chars().count() <= limit {
        cleaned.to_string()
    } else {
        format!("{}…", cleaned.chars().take(limit).collect::<String>())
    }
}

/// 风险粗筛结论：flags 计入「排除风险」过滤；watch 只作提示不影响过滤。
struct RiskAssessment {
    flags: Vec<String>,
    watch: Vec<String>,
    notice_total: Option<usize>,
    notice_complete: bool,
    notice_from: Option<String>,
}

fn risk_flags_for(
    code: &str,
    name: &str,
    price: Option<f64>,
    local_flags: &HashMap<String, Vec<String>>,
    notices: &NoticeBook,
) -> RiskAssessment {
    let mut flags = Vec::new();
    let mut watch = Vec::new();
    let upper = name.to_uppercase();
    if upper.contains("ST") {
        flags.push("ST/*ST 风险警示".to_string());
    }
    if name.contains('退') {
        flags.push("退市整理/退市风险".to_string());
    }
    if price.is_some_and(|value| value < 1.0) {
        flags.push("股价低于 1 元（面值退市风险）".to_string());
    }
    if let Some(items) = local_flags.get(code) {
        for text in items {
            if !flags.iter().any(|existing| existing == text) {
                flags.push(text.clone());
            }
        }
    }
    let entry = if notices.usable { notices.codes.get(code) } else { None };
    let mut notice_total = None;
    let mut notice_complete = false;
    let mut notice_from = None;
    if let Some(entry) = entry {
        if entry.error.is_none() {
            notice_total = Some(entry.total);
            notice_complete = entry.complete;
            notice_from = Some(entry.from.clone());
            let majors: Vec<&NoticeFinding> = entry.findings.iter().filter(|item| item.level == "major").collect();
            for item in majors.iter().take(2) {
                flags.push(format!(
                    "已确认重大风险（公告标题）：{}（{}）",
                    short_title(&item.title, 40),
                    item.date
                ));
            }
            let watches: Vec<&NoticeFinding> = entry.findings.iter().filter(|item| item.level == "watch").collect();
            for item in watches.iter().take(2) {
                watch.push(format!(
                    "一般关注（公告标题）：{}（{}）",
                    short_title(&item.title, 40),
                    item.date
                ));
            }
        } else {
            notice_complete = false;
        }
    }
    RiskAssessment {
        flags,
        watch,
        notice_total,
        notice_complete,
        notice_from,
    }
}

fn policy_tag_for(root: &Path, code: &str) -> String {
    if let Ok(text) = fs::read_to_string(root.join("v2-policy-tags.json")) {
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            if let Some(tag) = value[code].as_str() {
                return tag.to_string();
            }
        }
    }
    "资料不足（未接入政策数据源）".to_string()
}

/// 智能选股：本地确定性筛选 + 默认排序（历史验证表现 + 值博率）+ 全市场分位。
/// 十五五关联只作为信息列，不参与筛选、评分、排序或买卖点计算。
pub fn select(root: &Path, options: &SelectOptions) -> Result<Value, String> {
    let summaries = stock_summaries(root)?;
    let min_drawdown = options.min_drawdown.unwrap_or(0.30);
    let min_odds = options.min_odds.unwrap_or(1.2);
    let require_buy = options.require_buy.unwrap_or(true);
    let exclude_risk = options.exclude_risk.unwrap_or(true);
    let max_valuation = options.max_valuation.unwrap_or(0.30);
    let limit = options.limit.unwrap_or(300).clamp(1, 1000);
    let valuation_book = load_valuation(root);
    let local_risk = load_local_risk_flags(root);
    let notice_book = load_notices(root);

    // 值博率快照（同一统计日、同一可比范围）。
    let odds_snapshot = market_odds::snapshot(root, None)
        .map_err(|err| format!("读取值博率快照失败: {err}"))?;
    let odds_complete = odds_snapshot.complete;
    let odds_session = odds_snapshot
        .header
        .as_ref()
        .and_then(|header| header["session"].as_str())
        .unwrap_or("")
        .to_string();
    let mut odds_values: Vec<(String, f64, Option<usize>)> = odds_snapshot
        .rows
        .iter()
        .filter_map(|(code, row)| {
            row.net
                .is_finite()
                .then(|| (code.clone(), row.net, row.rank))
        })
        .collect();
    odds_values.sort_by(|a, b| a.1.total_cmp(&b.1));
    let comparable = odds_values.len();
    let mut odds_percentile: HashMap<String, f64> = HashMap::new();
    for (index, (code, _, _)) in odds_values.iter().enumerate() {
        odds_percentile.insert(
            code.clone(),
            if comparable > 1 {
                index as f64 / (comparable - 1) as f64
            } else {
                0.5
            },
        );
    }

    let mut cascade = serde_json::Map::new();
    cascade.insert("total".into(), json!(summaries.len()));
    let mut pass_drawdown = 0usize;
    let mut pass_odds = 0usize;
    let mut pass_buy = 0usize;
    let mut pass_risk = 0usize;
    let mut pass_valuation = 0usize;
    let mut valuation_missing = 0usize;
    let mut candidates: Vec<Value> = Vec::new();
    let mut raw_mean: HashMap<String, f64> = HashMap::new();
    let mut raw_odds: HashMap<String, f64> = HashMap::new();
    // 每只股票的条件通过情况（回撤, 值博率值, 买点, 无风险, 估值分位），用于给出放宽提示。
    let mut condition_flags: Vec<(bool, Option<f64>, bool, bool, Option<f64>)> =
        Vec::with_capacity(summaries.len());
    let mut buy_state_odds: Vec<f64> = Vec::new();

    for (code, summary) in &summaries {
        let odds_row = odds_snapshot.rows.get(code);
        let odds = odds_row.and_then(|row| row.net.is_finite().then_some(row.net));
        let price = summary.last_close.or(odds_row.map(|row| row.price));
        let drawdown_ok = min_drawdown <= 0.0
            || summary
                .drawdown120
                .is_some_and(|value| value >= min_drawdown);
        if drawdown_ok {
            pass_drawdown += 1;
        }
        let odds_ok = odds.is_some_and(|value| value >= min_odds);
        if odds_ok {
            pass_odds += 1;
        }
        let state = summary.state.as_str();
        // 后台质量要求：V4 引擎最新状态为「买入待执行」或「模拟持仓」。
        let buy_ok = matches!(state, "买入待执行" | "模拟持仓");
        if buy_ok {
            pass_buy += 1;
            if let Some(value) = odds {
                buy_state_odds.push(value);
            }
        }
        let assessment = risk_flags_for(code, &summary.name, price, &local_risk, &notice_book);
        let risk_flags = assessment.flags.clone();
        let watch_flags = assessment.watch.clone();
        let risk_ok = !exclude_risk || risk_flags.is_empty();
        if risk_ok {
            pass_risk += 1;
        }
        // 历史估值分位：与价格分位独立计算；缺失/负 PE/过期一律记为 None，不填 0。
        let valuation_entry = valuation_book.codes.get(code);
        let valuation_primary = valuation_entry.and_then(|entry| primary_valuation(entry).0);
        if valuation_primary.is_none() {
            valuation_missing += 1;
        }
        let valuation_ok = if max_valuation < 0.0 {
            true
        } else {
            valuation_primary.is_some_and(|value| value <= max_valuation)
        };
        if valuation_ok {
            pass_valuation += 1;
        }
        condition_flags.push((drawdown_ok, odds, buy_ok, risk_ok, valuation_primary));
        if !(drawdown_ok && odds_ok && (!require_buy || buy_ok) && risk_ok && valuation_ok) {
            continue;
        }
        let Some(odds_value) = odds else {
            continue;
        };
        raw_mean.insert(code.clone(), summary.mean_net.unwrap_or(-0.02));
        raw_odds.insert(code.clone(), odds_value);
        let latest_signal = summary.last_signals.last().cloned();
        let (valuation_pct, valuation_years, valuation_metric, valuation_note) = match valuation_entry {
            Some(entry) => primary_valuation(entry),
            None => (None, None, "缺失", "未取得该股历史估值数据（缓存未构建、新股或数据源失败），不填 0、不参与估值筛选"),
        };
        let pb_percentile = valuation_entry.and_then(|entry| {
            ["5", "3", "10"].iter().find_map(|key| {
                entry
                    .windows
                    .get(*key)
                    .and_then(|window| window.pb.complete.then_some(window.pb.percentile).flatten())
            })
        });
        candidates.push(json!({
            "code": code,
            "name": summary.name,
            "price": price,
            "drawdown120": summary.drawdown120,
            "drawdown250": summary.drawdown250,
            "pricePercentile": summary.price_percentile,
            "valuationPercentile": valuation_pct,
            "valuationMetric": valuation_metric,
            "valuationWindowYears": valuation_years,
            "valuationAsOf": valuation_entry.map(|entry| entry.as_of.clone()),
            "pe": valuation_entry.and_then(|entry| entry.pe),
            "pb": valuation_entry.and_then(|entry| entry.pb),
            "peNegative": valuation_entry.map(|entry| entry.pe_negative).unwrap_or(false),
            "pbPercentile": pb_percentile,
            "valuationNote": valuation_note,
            "odds": odds_value,
            "oddsRank": odds_row.and_then(|row| row.rank),
            "oddsPercentile": odds_percentile.get(code).copied(),
            "oddsTier": if odds_value >= 2.0 { "special" } else if odds_value >= 1.5 { "key" } else { "normal" },
            "state": state,
            "latestSignal": latest_signal,
            "v4Trades": summary.trades,
            "v4MeanNet": summary.mean_net,
            "v4WinRate": summary.win_rate,
            "v4Touch8": summary.touch8,
            "bars": summary.bars,
            "from": summary.from,
            "through": summary.through,
            "riskFlags": risk_flags,
            "watchFlags": watch_flags,
            "noticeTotal": assessment.notice_total,
            "noticeComplete": assessment.notice_complete,
            "noticeWindowFrom": assessment.notice_from,
            "policyTag": policy_tag_for(root, code),
            "policyNote": "十五五关联仅作信息展示，不参与筛选、评分、排序与买卖点计算",
            "dataGaps": {
                "historyBars": summary.bars,
                "valuationPercentile": if valuation_pct.is_some() { "available" } else { "unavailable" },
                "policyTag": "unavailable-or-local-file",
            }
        }));
    }
    cascade.insert("passDrawdown".into(), json!(pass_drawdown));
    cascade.insert("passOdds".into(), json!(pass_odds));
    cascade.insert("passBuy".into(), json!(pass_buy));
    cascade.insert("passRisk".into(), json!(pass_risk));
    cascade.insert("passValuation".into(), json!(pass_valuation));
    cascade.insert("valuationMissing".into(), json!(valuation_missing));
    cascade.insert("final".into(), json!(candidates.len()));

    // 放宽提示：默认严格条件可能交集为 0，这里按「只放开一个条件」给出可直接入选数量。
    let count_with = |predicate: &dyn Fn(&(bool, Option<f64>, bool, bool, Option<f64>)) -> bool| -> usize {
        condition_flags.iter().filter(|item| predicate(item)).count()
    };
    let relax_drop_buy = count_with(&|(d, o, _, r, v)| {
        *d
            && o.is_some_and(|value| value >= min_odds)
            && *r
            && (max_valuation < 0.0 || v.is_some_and(|value| value <= max_valuation))
    });
    let relax_drop_drawdown = count_with(&|(_, o, b, r, v)| {
        o.is_some_and(|value| value >= min_odds)
            && (!require_buy || *b)
            && *r
            && (max_valuation < 0.0 || v.is_some_and(|value| value <= max_valuation))
    });
    let relax_drop_risk = count_with(&|(d, o, b, _, v)| {
        *d
            && o.is_some_and(|value| value >= min_odds)
            && (!require_buy || *b)
            && (max_valuation < 0.0 || v.is_some_and(|value| value <= max_valuation))
    });
    let relax_drop_odds = count_with(&|(d, _, b, r, v)| {
        *d
            && (!require_buy || *b)
            && *r
            && (max_valuation < 0.0 || v.is_some_and(|value| value <= max_valuation))
    });
    let relax_drop_valuation = count_with(&|(d, o, b, r, _)| {
        *d && o.is_some_and(|value| value >= min_odds) && (!require_buy || *b) && *r
    });
    let relaxation_without_valuation = count_with(&|(d, o, b, r, v)| {
        *d
            && o.is_some_and(|value| value >= min_odds)
            && (!require_buy || *b)
            && *r
            && v.is_none()
            && max_valuation >= 0.0
    });
    let odds_steps: Vec<Value> = [1.0, 0.8, 0.6, 0.4]
        .iter()
        .map(|threshold| {
            let count = count_with(&|(d, o, b, r, v)| {
                *d
                    && o.is_some_and(|value| value >= *threshold)
                    && (!require_buy || *b)
                    && *r
                    && (max_valuation < 0.0 || v.is_some_and(|value| value <= max_valuation))
            });
            json!({"minOdds": threshold, "count": count})
        })
        .collect();
    let valuation_steps: Vec<Value> = [0.5, 0.7, 1.0]
        .iter()
        .map(|threshold| {
            let count = count_with(&|(d, o, b, r, v)| {
                *d
                    && o.is_some_and(|value| value >= min_odds)
                    && (!require_buy || *b)
                    && *r
                    && v.is_some_and(|value| value <= *threshold)
            });
            json!({"maxValuation": threshold, "count": count})
        })
        .collect();
    buy_state_odds.sort_by(f64::total_cmp);
    let buy_state_max_odds = buy_state_odds.last().copied();
    let buy_state_median_odds = (!buy_state_odds.is_empty())
        .then(|| buy_state_odds[buy_state_odds.len() / 2]);
    let relax_hints = json!({
        "dropBuy": relax_drop_buy,
        "dropDrawdown": relax_drop_drawdown,
        "dropRisk": relax_drop_risk,
        "dropOdds": relax_drop_odds,
        "dropValuation": relax_drop_valuation,
        "relaxationWithoutValuation": relaxation_without_valuation,
        "oddsSteps": odds_steps,
        "valuationSteps": valuation_steps,
        "buyStateCount": pass_buy,
        "buyStateWithOdds": buy_state_odds.len(),
        "buyStateMaxOdds": buy_state_max_odds,
        "buyStateMedianOdds": buy_state_median_odds,
    });

    // 排序：历史验证表现分位 + 值博率分位（同一批候选内可比）。
    let mut mean_sorted: Vec<f64> = raw_mean.values().copied().collect();
    mean_sorted.sort_by(f64::total_cmp);
    let mut odds_sorted: Vec<f64> = raw_odds.values().copied().collect();
    odds_sorted.sort_by(f64::total_cmp);
    let percentile_rank = |sorted: &[f64], value: f64| -> f64 {
        if sorted.len() <= 1 {
            return 0.5;
        }
        let below = sorted.iter().filter(|item| **item < value).count();
        below as f64 / (sorted.len() - 1) as f64
    };
    candidates.sort_by(|a, b| {
        let code_a = a["code"].as_str().unwrap_or("");
        let code_b = b["code"].as_str().unwrap_or("");
        let score_a = percentile_rank(&mean_sorted, raw_mean.get(code_a).copied().unwrap_or(-0.02))
            + percentile_rank(&odds_sorted, raw_odds.get(code_a).copied().unwrap_or(0.0));
        let score_b = percentile_rank(&mean_sorted, raw_mean.get(code_b).copied().unwrap_or(-0.02))
            + percentile_rank(&odds_sorted, raw_odds.get(code_b).copied().unwrap_or(0.0));
        score_b
            .total_cmp(&score_a)
            .then_with(|| raw_odds.get(code_b).copied().unwrap_or(0.0).total_cmp(&raw_odds.get(code_a).copied().unwrap_or(0.0)))
            .then_with(|| code_a.cmp(code_b))
    });
    let total_candidates = candidates.len();
    for (index, row) in candidates.iter_mut().enumerate() {
        row["sortScore"] = json!(1.0 - index as f64 / (total_candidates.max(1)) as f64);
    }
    candidates.truncate(limit);
    Ok(json!({
        "generatedAt": chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        "filters": {
            "minDrawdown": min_drawdown,
            "minOdds": min_odds,
            "requireBuy": require_buy,
            "excludeRisk": exclude_risk,
            "maxValuation": max_valuation,
            "limit": limit,
        },
        "odds": {
            "session": odds_session,
            "complete": odds_complete,
            "comparable": comparable,
            "note": "值博率与全市场分位来自同一统计日的本地值博率快照",
        },
        "valuation": {
            "session": valuation_book.session,
            "builtAt": valuation_book.built_at,
            "source": valuation_book.source,
            "covered": valuation_book.codes.len(),
            "missing": valuation_missing,
            "note": "历史估值分位来自东方财富逐日估值日报（3/5/10 年窗口、PE_TTM/PB_MRQ 分开计算）；缺失或负 PE 不填 0、不参与排序",
        },
        "notices": {
            "windowFrom": notice_book.from,
            "windowTo": notice_book.to,
            "builtAt": notice_book.built_at,
            "source": notice_book.source,
            "covered": notice_book.valid,
            "declared": notice_book.declared,
            "usable": notice_book.usable,
            "note": if notice_book.usable {
                "公告风险来自东方财富个股公告目录近 180 天标题规则分级：已确认重大风险计入「排除风险」过滤，一般关注只作提示；未解析公告正文与附件，未接入传闻数据源"
            } else {
                "公告目录缓存未建成或覆盖不足 90%，未参与「排除风险」过滤；公告风险资料不足已如实标注"
            },
        },
        "cascade": cascade,
        "relaxHints": relax_hints,
        "totalCandidates": total_candidates,
        "rows": candidates,
        "dataGaps": [
            "历史估值分位覆盖以本地估值缓存为准：新股/缺历史样本/负 PE 无分位，缺失不填 0、不参与默认筛选",
            "十五五政策关联未接入全量数据源，仅作为信息列，不参与任何计算",
            "智能买点采用本地 V4 引擎（CZSC+多周期+动能量价环境+Chandelier Exit）最新状态",
            "基本面重大风险按 ST/退/面值粗筛 + 近 180 天公告标题规则（重大风险词）判定；未解析公告正文与附件，一般关注只作提示不参与过滤",
            "传闻 / 互动平台 / 股吧信息未接入，不参与任何判断"
        ],
    }))
}

/// 最近一次保存的 AI 研判（沿用主股票研判窗口的专家结果，不修改任何正式买卖点）。
pub fn latest_report(root: &Path, code: &str) -> Value {
    let reports_dir = root.join("reports");
    let Ok(entries) = fs::read_dir(&reports_dir) else {
        return json!({"found": false, "note": "尚无已保存的 AI 研判"});
    };
    let mut files: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("jsonl") {
                return None;
            }
            Some((entry.metadata().ok()?.modified().ok()?, path))
        })
        .collect();
    files.sort_unstable_by(|left, right| right.0.cmp(&left.0));
    for (_, path) in files.into_iter().take(200) {
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        for line in text.lines() {
            let Ok(event) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            if event["kind"] != "report" || event["data"]["code"] != code {
                continue;
            }
            let markdown = event["markdown"].as_str().unwrap_or("");
            let sections = event["sections"].clone();
            let section_summary: serde_json::Map<String, Value> = sections
                .as_object()
                .map(|map| {
                    map.iter()
                        .map(|(name, value)| {
                            let text = value
                                .as_str()
                                .map(|text| text.to_string())
                                .unwrap_or_else(|| value.to_string());
                            let truncated: String = text.chars().take(1600).collect();
                            (name.clone(), json!(truncated))
                        })
                        .collect()
                })
                .unwrap_or_default();
            return json!({
                "found": true,
                "observed": event["data"]["observed"],
                "run": event["run"],
                "conclusionStatus": event["conclusion_status"],
                "markdown": markdown.chars().take(12000).collect::<String>(),
                "sections": section_summary,
                "note": "来自主股票研判窗口已保存的 AI 研判结果；仅作研究与解释，不改写正式历史买卖点，也不计入选股排序",
            });
        }
    }
    json!({"found": false, "note": "尚未找到该股票已保存的 AI 研判，请先到主界面发起专家研判"})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_keep_chronological_order() {
        let dates: Vec<String> = (0..10)
            .map(|i| format!("2026-01-{:02}", i + 1))
            .collect();
        let (dev_end, val_end) = split_bounds(&dates);
        assert_eq!(dev_end, "2026-01-06");
        assert_eq!(val_end, "2026-01-08");
        assert_eq!(segment_for("2026-01-03", &dev_end, &val_end), "dev(前60%)");
        assert_eq!(
            segment_for("2026-01-07", &dev_end, &val_end),
            "validation(中20%)"
        );
        assert_eq!(segment_for("2026-01-10", &dev_end, &val_end), "oos(后20%)");
    }

    fn market_root() -> Option<std::path::PathBuf> {
        let base = std::env::var("LOCALAPPDATA")
            .ok()
            .map(std::path::PathBuf::from)
            .filter(|path| !path.as_os_str().is_empty())
            .map(|path| path.join("com.xiaomishu.efficiency-tools/stock-research"));
        let root = std::env::var("STOCK_RESEARCH_ROOT")
            .ok()
            .map(std::path::PathBuf::from)
            .or(base)?;
        root.join("market-library/daily.sqlite3").is_file().then_some(root)
    }

    #[test]
    #[ignore]
    fn sample_engine_on_real_stocks() {
        let Some(root) = market_root() else {
            eprintln!("skip: market db not found");
            return;
        };
        let (stocks, version) = load_universe(&root).expect("universe");
        let ctx = build_market_context(&stocks, &version);
        eprintln!("universe={} version={}", stocks.len(), version);
        let mut counts = [0usize; 4];
        let mut trades = [0usize; 4];
        let mut samples = 0usize;
        for stock in stocks.iter().take(60) {
            let runs = [
                run_stock(&stock.code, &stock.name, &stock.bars, &ctx, V2Config::V1),
                run_stock(&stock.code, &stock.name, &stock.bars, &ctx, V2Config::V2),
                run_stock(&stock.code, &stock.name, &stock.bars, &ctx, V2Config::V3),
                run_stock(&stock.code, &stock.name, &stock.bars, &ctx, V2Config::V4),
            ];
            for (i, run) in runs.iter().enumerate() {
                counts[i] += run.signals.len();
                trades[i] += run.trades.len();
            }
            let v0 = run_v0(&stock.code, &stock.bars);
            let r1 = run_ma10_reference(&stock.code, &stock.name, &stock.bars, "R1");
            let r2 = run_decline_reference(&stock.code, &stock.name, &stock.bars, "R2");
            if samples < 12 {
                eprintln!(
                    "{} {} bars={} V1 {}sig/{}tr V4 {}sig/{}tr V0={} R1={} R2={} state={}",
                    stock.code, stock.name, stock.bars.len(),
                    runs[0].signals.len(), runs[0].trades.len(),
                    runs[3].signals.len(), runs[3].trades.len(),
                    v0.len(), r1.len(), r2.len(), runs[3].final_state
                );
                samples += 1;
            }
        }
        eprintln!("60 stocks: V1~V4 signals={:?} trades={:?}", counts, trades);
    }

    #[test]
    #[ignore]
    fn timing_probe() {
        let Some(root) = market_root() else {
            eprintln!("skip: market db not found");
            return;
        };
        let t0 = std::time::Instant::now();
        let (stocks, version) = load_universe(&root).expect("universe");
        let load_ms = t0.elapsed().as_millis();
        let t1 = std::time::Instant::now();
        let ctx = build_market_context(&stocks, &version);
        let market_ms = t1.elapsed().as_millis();
        let t2 = std::time::Instant::now();
        for stock in stocks.iter().take(200) {
            let _ = run_stock(&stock.code, &stock.name, &stock.bars, &ctx, V2Config::V4);
        }
        let run200_ms = t2.elapsed().as_millis();
        let t3 = std::time::Instant::now();
        let single = run_stock(&stocks[0].code, &stocks[0].name, &stocks[0].bars, &ctx, V2Config::V4);
        let single_ms = t3.elapsed().as_micros();
        let t4 = std::time::Instant::now();
        let analysis = stock_analysis(&root, "600000", Some("V4")).expect("analysis");
        let analysis_ms = t4.elapsed().as_millis();
        eprintln!(
            "load {} stocks/{} bars: {} ms; market context: {} ms; V4 200 stocks: {} ms (avg {:.2} ms/stock); single V4: {} µs ({} signals); stock_analysis(600000) incl JSON: {} ms",
            stocks.len(), stocks.iter().map(|s| s.bars.len()).sum::<usize>(), load_ms, market_ms, run200_ms,
            run200_ms as f64 / 200.0, single_ms, single.signals.len(), analysis_ms
        );
        eprintln!("analysis keys={}", analysis.as_object().map(|m| m.len()).unwrap_or(0));
    }

    #[test]
    #[ignore]
    fn full_validation() {
        let Some(root) = market_root() else {
            eprintln!("skip: market db not found");
            return;
        };
        let report = validate(&root, true).expect("validate");
        for conclusion in report["conclusions"].as_array().cloned().unwrap_or_default() {
            eprintln!("{}", conclusion.as_str().unwrap_or(""));
        }
        for label in ["V0", "V1", "V2", "V3", "V4", "R1", "R2"] {
            let seg = &report["variants"][label]["segments"];
            if let Some(overall) = report["variants"][label]["overall"].as_object() {
                eprintln!(
                    "{label} overall: settled={} unfilled={} pending={} mean={:?} median={:?} touch8={:?} mae={:?}",
                    overall["settled"], overall["unfilled"], overall["pending"],
                    overall["mean_net"], overall["median_net"], overall["touch_minus8_20d"], overall["avg_mae"]
                );
            }
            let _ = seg;
        }
    }

    #[test]
    fn metrics_basic_math() {
        let mut a = V2Trade {
            status: "settled".into(),
            net_return: Some(0.10),
            mae: Some(-0.03),
            mfe: Some(0.15),
            holding_days: Some(10),
            touched_minus8_20d: Some(false),
            entry_date: Some("2026-01-02".into()),
            ..V2Trade::default()
        };
        let mut b = V2Trade {
            status: "settled".into(),
            net_return: Some(-0.05),
            mae: Some(-0.09),
            mfe: Some(0.02),
            holding_days: Some(4),
            touched_minus8_20d: Some(true),
            entry_date: Some("2026-01-03".into()),
            ..V2Trade::default()
        };
        let c = V2Trade {
            status: "unfilled".into(),
            ..V2Trade::default()
        };
        let m = metrics_of(&[&a, &b, &c], 10, 1.0);
        assert_eq!(m.settled, 2);
        assert_eq!(m.unfilled, 1);
        assert!((m.mean_net.unwrap() - 0.025).abs() < 1e-12);
        assert!((m.win_rate.unwrap() - 0.5).abs() < 1e-12);
        assert!((m.touch_minus8_20d.unwrap() - 0.5).abs() < 1e-12);
        assert!((m.profit_giveback.unwrap() - 0.05).abs() < 1e-12);
        let _ = (&mut a, &mut b);
    }

    /// 智能选股真实数据冒烟：确认缓存摘要可用、级联统计与排序输出合理。
    #[test]
    #[ignore]
    fn select_probe() {
        let Some(root) = market_root() else {
            eprintln!("skip: market db not found");
            return;
        };
        let t0 = std::time::Instant::now();
        let defaults = select(&root, &SelectOptions::default()).expect("select defaults");
        let first_ms = t0.elapsed().as_millis();
        let t1 = std::time::Instant::now();
        let again = select(&root, &SelectOptions::default()).expect("select cached");
        let cached_ms = t1.elapsed().as_millis();
        eprintln!(
            "select default: {} ms (first, may build summaries), {} ms (cached)",
            first_ms, cached_ms
        );
        eprintln!("cascade={}", defaults["cascade"]);
        eprintln!("relaxHints={}", defaults["relaxHints"]);
        eprintln!("odds={}", defaults["odds"]);
        let rows = defaults["rows"].as_array().cloned().unwrap_or_default();
        eprintln!("rows={} totalCandidates={}", rows.len(), defaults["totalCandidates"]);
        for row in rows.iter().take(8) {
            eprintln!(
                "  {} {} price={} dd120={} odds={} tier={} state={} pct={} v4mean={} v4trades={} risk={}",
                row["code"], row["name"], row["price"], row["drawdown120"], row["odds"], row["oddsTier"],
                row["state"], row["pricePercentile"], row["v4MeanNet"], row["v4Trades"], row["riskFlags"]
            );
        }
        // 放宽过滤（关闭买点要求、回撤与值博率门槛）也必须能跑通。
        let loose = select(&root, &SelectOptions {
            min_drawdown: Some(0.0),
            min_odds: Some(0.0),
            require_buy: Some(false),
            exclude_risk: Some(false),
            max_valuation: Some(1.0),
            limit: Some(20),
        }).expect("select loose");
        eprintln!("loose cascade={} rows={}", loose["cascade"], loose["rows"].as_array().map(|a| a.len()).unwrap_or(0));
        let drop_buy = select(&root, &SelectOptions { require_buy: Some(false), ..SelectOptions::default() }).expect("select drop buy");
        let drop_buy_count = drop_buy["totalCandidates"].as_u64().unwrap_or(0) as usize;
        let drop_buy_rows = drop_buy["rows"].as_array().map(|rows| rows.len()).unwrap_or(0);
        assert_eq!(drop_buy_rows, drop_buy_count.min(300), "放宽买点条件后提示数量应与实际入选一致");
        eprintln!("drop buy: total={drop_buy_count} rows={drop_buy_rows} hints={}", drop_buy["relaxHints"]);
        for row in drop_buy["rows"].as_array().cloned().unwrap_or_default().iter().take(5) {
            eprintln!(
                "  dropBuy {} {} odds={} dd120={} state={} price={}",
                row["code"], row["name"], row["odds"], row["drawdown120"], row["state"], row["price"]
            );
        }
        let _ = again;
        // 诊断：为什么默认条件下为 0 只。
        let summaries = stock_summaries(&root).expect("summaries");
        let snap = market_odds::snapshot(&root, None).expect("odds");
        let mut buy_total = 0usize;
        let mut buy_with_odds = 0usize;
        let mut buy_odds_ge = 0usize;
        let mut buy_odds_hi = 0usize;
        let mut odds_ge_dd = 0usize;
        let mut buy_odds_samples: Vec<(String, f64, Option<f64>)> = Vec::new();
        for (code, summary) in &summaries {
            let odds = snap.rows.get(code).map(|row| row.net).filter(|v| v.is_finite());
            let buy = matches!(summary.state.as_str(), "买入待执行" | "模拟持仓");
            if buy {
                buy_total += 1;
                if let Some(value) = odds {
                    buy_with_odds += 1;
                    if value >= 1.2 { buy_odds_ge += 1; }
                    if value >= 1.0 { buy_odds_hi += 1; }
                    if buy_odds_samples.len() < 10 { buy_odds_samples.push((code.clone(), value, summary.drawdown120)); }
                }
            }
            if odds.is_some_and(|v| v >= 1.2) && summary.drawdown120.is_some_and(|d| d >= 0.30) {
                odds_ge_dd += 1;
            }
        }
        eprintln!(
            "diag: buy_state={buy_total} buy_with_odds={buy_with_odds} buy_odds>=1.2={buy_odds_ge} buy_odds>=1.0={buy_odds_hi}; odds>=1.2 && dd>=30% = {odds_ge_dd}; odds rows={}",
            snap.rows.len()
        );
        for (code, value, dd) in &buy_odds_samples {
            eprintln!("  buy sample {code} odds={value:.3} dd120={dd:?} state={}", summaries[code].state);
        }
        let mut all_odds: Vec<f64> = snap.rows.values().map(|row| row.net).filter(|v| v.is_finite()).collect();
        all_odds.sort_by(f64::total_cmp);
        if !all_odds.is_empty() {
            let n = all_odds.len();
            eprintln!(
                "odds distribution: n={n} min={:.3} p50={:.3} p90={:.3} p99={:.3} max={:.3}",
                all_odds[0], all_odds[n / 2], all_odds[n * 9 / 10], all_odds[n * 99 / 100], all_odds[n - 1]
            );
        }
        // 排序得分必须单调不增；估值分位缺失时不得用 0 占位。
        let mut last = 2.0f64;
        for row in rows.iter().take(50) {
            let score = row["sortScore"].as_f64().unwrap_or(-1.0);
            assert!(score <= last + 1e-12, "排序得分不是降序: {score} > {last}");
            last = score;
            assert!(row["valuationPercentile"].is_null(), "估值分位缺失时不得填数值");
        }
        // 估值分位档位与研判页估值输出。
        eprintln!("valuation meta={}", defaults["valuation"]);
        for (label, max_valuation) in [
            ("30%", 0.30),
            ("50%", 0.50),
            ("70%", 0.70),
            ("have-data", 1.0),
            ("unlimited", -1.0),
        ] {
            let mut opts = SelectOptions::default();
            opts.require_buy = Some(false);
            opts.max_valuation = Some(max_valuation);
            let result = select(&root, &opts).expect("select valuation tier");
            eprintln!(
                "  valuation {label}: final={} passValuation={} missing={} hints={}",
                result["totalCandidates"], result["cascade"]["passValuation"],
                result["cascade"]["valuationMissing"], result["relaxHints"]
            );
            for row in result["rows"].as_array().cloned().unwrap_or_default().iter().take(3) {
                eprintln!(
                    "    {} {} valPct={} metric={} pe={} pb={} peNeg={} pbPct={} odds={}",
                    row["code"], row["name"], row["valuationPercentile"], row["valuationMetric"],
                    row["pe"], row["pb"], row["peNegative"], row["pbPercentile"], row["odds"]
                );
            }
        }
        for code in ["600000", "000006"] {
            let analysis = stock_analysis(&root, code, Some("V4")).expect("analysis valuation");
            let text = analysis["valuation"].to_string();
            eprintln!("  analysis {code} valuation={}", &text[..text.len().min(460)]);
        }
    }
}
