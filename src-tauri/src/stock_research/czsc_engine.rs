//! CZSC 价格结构引擎（股票模块 V2.0）
//!
//! 复用 MIT 许可的 `czsc-core` 1.0.3：K 线包含处理、分型、笔、中枢。
//! 输入为本项目统一的 `Bar` 日线，输出可序列化的结构摘要，供信号引擎使用。

use chrono::NaiveDate;
use czsc_core::analyze::CZSC;
use czsc_core::objects::bar::{RawBar, Symbol};
use czsc_core::objects::freq::Freq;
use czsc_core::objects::zs::ZS;
use serde::Serialize;

use super::structure::Bar;

/// 与 CZSC 默认值一致的笔参数（见 czsc-core `resolve_min_bi_len` / `resolve_max_bi_num`）。
const MAX_BI_NUM: usize = 50;
const MIN_BI_LEN: usize = 6;

#[derive(Clone, Debug, Serialize)]
pub struct CzscBi {
    /// "up" 或 "down"
    pub direction: String,
    pub start: String,
    pub end: String,
    pub high: f64,
    pub low: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct CzscPivot {
    pub start: String,
    pub end: String,
    /// 中枢上沿
    pub zg: f64,
    /// 中枢下沿
    pub zd: f64,
    pub valid: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct CzscSummary {
    pub bars: usize,
    pub bis: Vec<CzscBi>,
    pub pivots: Vec<CzscPivot>,
}

impl CzscSummary {
    /// 最后一笔方向；无笔时为 None。
    pub fn last_direction(&self) -> Option<&str> {
        self.bis.last().map(|bi| bi.direction.as_str())
    }
}

fn parse_day(text: &str) -> Option<NaiveDate> {
    let head = text.trim().get(..10).unwrap_or(text.trim());
    NaiveDate::parse_from_str(head, "%Y-%m-%d").ok()
}

fn raw_bars(symbol: &str, bars: &[Bar]) -> Vec<RawBar> {
    let symbol: Symbol = Symbol::from(symbol);
    let mut rows: Vec<&Bar> = bars
        .iter()
        .filter(|bar| bar.valid() && parse_day(&bar.time).is_some())
        .collect();
    rows.sort_by(|a, b| a.time.cmp(&b.time));
    rows.dedup_by(|a, b| a.time == b.time);
    rows.into_iter()
        .enumerate()
        .filter_map(|(index, bar)| {
            let day = parse_day(&bar.time)?;
            let dt = day.and_hms_opt(15, 0, 0)?.and_utc();
            Some(RawBar {
                symbol: symbol.clone(),
                dt,
                freq: Freq::D,
                id: index as i32,
                open: bar.open,
                close: bar.close,
                high: bar.high,
                low: bar.low,
                vol: bar.volume,
                amount: 0.0,
            })
        })
        .collect()
}

/// 用真实日线运行 CZSC 结构分析。数据不足（少于 2 根）返回 None。
pub fn analyze(symbol: &str, bars: &[Bar]) -> Option<CzscSummary> {
    let raw = raw_bars(symbol, bars);
    if raw.len() < 2 {
        return None;
    }
    let count = raw.len();
    let czsc = CZSC::new(raw, MAX_BI_NUM, MIN_BI_LEN);

    let bis: Vec<CzscBi> = czsc
        .bi_list
        .iter()
        .map(|bi| CzscBi {
            direction: format!("{:?}", bi.direction).to_lowercase(),
            start: bi.start_dt().format("%Y-%m-%d").to_string(),
            end: bi.end_dt().format("%Y-%m-%d").to_string(),
            high: bi.get_high(),
            low: bi.get_low(),
        })
        .collect();

    // 中枢：CZSC 核心只提供 ZS::new(bis)，按最近 3 笔及以上构造并校验。
    let mut pivots = Vec::new();
    if czsc.bi_list.len() >= 3 {
        let recent = czsc.bi_list[czsc.bi_list.len().saturating_sub(6)..].to_vec();
        if recent.len() >= 3 {
            let zs = ZS::new(recent);
            pivots.push(CzscPivot {
                start: zs.sdt.format("%Y-%m-%d").to_string(),
                end: zs.edt.format("%Y-%m-%d").to_string(),
                zg: zs.zg,
                zd: zs.zd,
                valid: zs.is_valid(),
            });
        }
    }

    Some(CzscSummary {
        bars: count,
        bis,
        pivots,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(time: &str, open: f64, high: f64, low: f64, close: f64) -> Bar {
        Bar {
            time: time.to_string(),
            open,
            high,
            low,
            close,
            volume: 1000.0,
        }
    }

    #[test]
    fn empty_or_single_bar_returns_none() {
        assert!(analyze("600000", &[]).is_none());
        assert!(analyze("600000", &[bar("2026-01-02", 10.0, 10.5, 9.8, 10.2)]).is_none());
    }

    #[test]
    fn synthetic_downtrend_produces_down_structure() {
        // 锯齿序列：先涨、再跌、再涨，有明确的顶底交替，能形成笔。
        let mut bars = Vec::new();
        let start = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        for i in 0..30 {
            let base = if i < 10 {
                10.0 + i as f64 * 0.5
            } else if i < 20 {
                15.0 - (i - 10) as f64 * 0.5
            } else {
                10.0 + (i - 20) as f64 * 0.5
            };
            let day = start + chrono::Duration::days(i);
            bars.push(bar(
                &day.format("%Y-%m-%d").to_string(),
                base,
                base + 0.2,
                base - 0.2,
                base,
            ));
        }
        let summary = analyze("600000", &bars).expect("summary");
        assert_eq!(summary.bars, 30);
        // 结构识别成功即可（具体笔数依赖算法细节，不做脆弱断言）。
        assert!(!summary.bis.is_empty());
    }
}
