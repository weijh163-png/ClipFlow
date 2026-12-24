//! V2.0 指标库：只依赖已完成 K 线，前向滚动计算，不引入新依赖。
//!
//! 全部函数均为「到当前 bar 为止」的前缀计算，调用方按 bar 逐根推进即可避免未来函数。

use chrono::{Datelike, NaiveDate};

use super::structure::Bar;

fn parse_day(text: &str) -> Option<NaiveDate> {
    let head = text.trim().get(..10).unwrap_or(text.trim());
    NaiveDate::parse_from_str(head, "%Y-%m-%d").ok()
}

/// 简单移动平均序列，不足周期为 None。
pub fn ma_series(values: &[f64], period: usize) -> Vec<Option<f64>> {
    let mut out = vec![None; values.len()];
    if period == 0 {
        return out;
    }
    let mut sum = 0.0;
    for (i, value) in values.iter().enumerate() {
        sum += *value;
        if i >= period {
            sum -= values[i - period];
        }
        if i + 1 >= period {
            out[i] = Some(sum / period as f64);
        }
    }
    out
}

/// 指数移动平均序列（标准 EMA，首值取第一个样本）。
pub fn ema_series(values: &[f64], period: usize) -> Vec<f64> {
    if values.is_empty() || period == 0 {
        return vec![0.0; values.len()];
    }
    let alpha = 2.0 / (period as f64 + 1.0);
    let mut out = Vec::with_capacity(values.len());
    let mut current = values[0];
    out.push(current);
    for value in values.iter().skip(1) {
        current += (value - current) * alpha;
        out.push(current);
    }
    out
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MacdPoint {
    pub dif: f64,
    pub dea: f64,
    pub hist: f64,
}

/// 标准 MACD：DIF = EMA12 - EMA26；DEA = EMA9(DIF)；柱 = 2 * (DIF - DEA)。
pub fn macd_series(closes: &[f64]) -> Vec<MacdPoint> {
    let fast = ema_series(closes, 12);
    let slow = ema_series(closes, 26);
    let dif: Vec<f64> = fast.iter().zip(&slow).map(|(a, b)| a - b).collect();
    let dea = ema_series(&dif, 9);
    dif.iter()
        .zip(&dea)
        .map(|(a, b)| MacdPoint {
            dif: *a,
            dea: *b,
            hist: 2.0 * (a - b),
        })
        .collect()
}

/// Wilder ATR（真实波幅均值）。不足周期时使用已有样本均值，绝不使用未来数据。
pub fn atr_series(bars: &[Bar], period: usize) -> Vec<f64> {
    let mut out = vec![0.0; bars.len()];
    if bars.is_empty() || period == 0 {
        return out;
    }
    let mut atr = 0.0;
    for i in 0..bars.len() {
        let tr = if i == 0 {
            (bars[i].high - bars[i].low).abs()
        } else {
            let prev_close = bars[i - 1].close;
            (bars[i].high - bars[i].low)
                .abs()
                .max((bars[i].high - prev_close).abs())
                .max((bars[i].low - prev_close).abs())
        };
        if i == 0 {
            atr = tr;
        } else if i < period {
            atr = (atr * i as f64 + tr) / (i as f64 + 1.0);
        } else {
            atr = (atr * (period as f64 - 1.0) + tr) / period as f64;
        }
        out[i] = atr;
    }
    out
}

/// 能量潮 OBV。
pub fn obv_series(bars: &[Bar]) -> Vec<f64> {
    let mut out = vec![0.0; bars.len()];
    let mut current = 0.0;
    for i in 0..bars.len() {
        if i > 0 {
            if bars[i].close > bars[i - 1].close {
                current += bars[i].volume;
            } else if bars[i].close < bars[i - 1].close {
                current -= bars[i].volume;
            }
        }
        out[i] = current;
    }
    out
}

/// 最近 `lookback` 根（含当前）收盘价的最高值，用于回撤与分位。
pub fn highest_close(closes: &[f64], index: usize, lookback: usize) -> Option<f64> {
    let start = index.saturating_add(1).saturating_sub(lookback.max(1));
    if index >= closes.len() || start > index {
        return None;
    }
    closes[start..=index]
        .iter()
        .copied()
        .fold(None, |acc: Option<f64>, value| Some(acc.map_or(value, |old| old.max(value))))
}

/// 最近 `lookback` 根（含当前）最高价。
pub fn highest_high(bars: &[Bar], index: usize, lookback: usize) -> Option<f64> {
    let start = index.saturating_add(1).saturating_sub(lookback.max(1));
    if index >= bars.len() || start > index {
        return None;
    }
    bars[start..=index]
        .iter()
        .map(|bar| bar.high)
        .fold(None, |acc: Option<f64>, value| Some(acc.map_or(value, |old| old.max(value))))
}

/// 当前收盘价相对最近 `lookback` 日最高收盘价的回撤比例；不足数据返回 None。
pub fn drawdown(closes: &[f64], index: usize, lookback: usize) -> Option<f64> {
    if index + 1 < lookback {
        return None;
    }
    let peak = highest_close(closes, index, lookback)?;
    let close = closes[index];
    (peak > 0.0).then(|| ((peak - close) / peak).max(0.0))
}

/// 周线聚合器：只输出「已经结束的完整周」。
///
/// 每根日线推进时调用 `push`：当新的一天属于新的 ISO 周时，上一周才封口进入 `completed`。
/// 因此 `completed` 永远不包含当前正在进行中的周，避免周线未完成导致的未来函数。
pub struct WeeklyBuilder {
    key: Option<(i32, u32)>,
    open: f64,
    high: f64,
    low: f64,
    close: f64,
    volume: f64,
    last_day: String,
    pub completed: Vec<Bar>,
}

impl WeeklyBuilder {
    pub fn new() -> Self {
        Self {
            key: None,
            open: 0.0,
            high: 0.0,
            low: 0.0,
            close: 0.0,
            volume: 0.0,
            last_day: String::new(),
            completed: Vec::new(),
        }
    }

    pub fn push(&mut self, bar: &Bar) {
        let Some(day) = parse_day(&bar.time) else {
            return;
        };
        let week = day.iso_week();
        let key = (week.year(), week.week());
        if self.key.is_some() && self.key != Some(key) {
            self.completed.push(Bar {
                time: self.last_day.clone(),
                open: self.open,
                high: self.high,
                low: self.low,
                close: self.close,
                volume: self.volume,
            });
            self.key = Some(key);
            self.open = bar.open;
            self.high = bar.high;
            self.low = bar.low;
            self.close = bar.close;
            self.volume = bar.volume;
            self.last_day = bar.time.clone();
            return;
        }
        if self.key.is_none() {
            self.key = Some(key);
            self.open = bar.open;
            self.high = bar.high;
            self.low = bar.low;
            self.close = bar.close;
            self.volume = bar.volume;
        } else {
            self.high = self.high.max(bar.high);
            self.low = self.low.min(bar.low);
            self.close = bar.close;
            self.volume += bar.volume;
        }
        self.last_day = bar.time.clone();
    }
}

/// 已完成周线的趋势过滤：周线收盘价站上 10 周均线（需要至少 10 根已完成周线）。
pub fn weekly_trend_ok(week_closes: &[f64]) -> bool {
    if week_closes.len() < 10 {
        return false;
    }
    let last = *week_closes.last().unwrap();
    let ma10 = week_closes[week_closes.len() - 10..].iter().sum::<f64>() / 10.0;
    last >= ma10
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bars_from_closes(closes: &[f64]) -> Vec<Bar> {
        let start = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
        let mut days = Vec::new();
        let mut offset = 0i64;
        while days.len() < closes.len() {
            let day = start + chrono::Duration::days(offset);
            offset += 1;
            if day.weekday().num_days_from_monday() < 5 {
                days.push(day);
            }
        }
        closes
            .iter()
            .enumerate()
            .map(|(i, close)| Bar {
                time: days[i].format("%Y-%m-%d").to_string(),
                open: *close,
                high: close + 0.5,
                low: close - 0.5,
                close: *close,
                volume: 1000.0 + i as f64,
            })
            .collect()
    }

    #[test]
    fn ma_and_drawdown_are_prefix_only() {
        let values = [1.0, 2.0, 3.0, 4.0, 5.0];
        let ma = ma_series(&values, 3);
        assert_eq!(ma[0], None);
        assert_eq!(ma[1], None);
        assert_eq!(ma[2], Some(2.0));
        assert_eq!(ma[4], Some(4.0));
        let closes = [10.0, 12.0, 9.0];
        assert_eq!(drawdown(&closes, 1, 3), None);
        assert!((drawdown(&closes, 2, 3).unwrap() - 0.25).abs() < 1e-12);
        let longer = [10.0, 12.0, 9.0, 20.0];
        // 后续价格变化不影响前面时点的回撤。
        assert!((drawdown(&longer, 2, 3).unwrap() - 0.25).abs() < 1e-12);
    }

    #[test]
    fn weekly_builder_only_emits_finished_weeks() {
        // 2026-01-05 是周一，连续 15 个交易日 = 3 个整周，第 15 天仍在第 3 周内？
        // 第 1 周 5 天，第 2 周 5 天，第 3 周 5 天（周一~周五），推进过程中前两周先封口。
        let bars = bars_from_closes(&(0..15).map(|i| 10.0 + i as f64).collect::<Vec<_>>());
        let mut builder = WeeklyBuilder::new();
        let mut counts = Vec::new();
        for bar in &bars {
            builder.push(bar);
            counts.push(builder.completed.len());
        }
        assert_eq!(counts[4], 0);
        assert_eq!(counts[5], 1);
        assert_eq!(counts[9], 1);
        assert_eq!(counts[10], 2);
        assert_eq!(counts[14], 2);
        // 最后一根仍在进行中，未进入 completed
        let last_completed = builder.completed.last().unwrap();
        assert!(last_completed.time < bars[14].time.clone());
    }

    #[test]
    fn macd_and_atr_are_finite() {
        let closes: Vec<f64> = (0..60).map(|i| 10.0 + (i as f64 * 0.3).sin()).collect();
        let macd = macd_series(&closes);
        assert_eq!(macd.len(), 60);
        assert!(macd.iter().all(|p| p.hist.is_finite() && p.dif.is_finite()));
        let bars = bars_from_closes(&closes);
        let atr = atr_series(&bars, 22);
        assert_eq!(atr.len(), 60);
        assert!(atr.iter().all(|v| v.is_finite() && *v >= 0.0));
    }
}
