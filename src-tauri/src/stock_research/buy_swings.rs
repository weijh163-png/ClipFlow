//! Simplified daily buy structures. Raw indices locate real prices, while
//! merged indices measure the distance between consecutive turning points.
use super::{leg, Bar};

#[derive(Clone, Copy)]
struct Range {
    high: f64,
    low: f64,
    high_at: usize,
    low_at: usize,
    rising: bool,
}

#[derive(Clone, Copy)]
struct Turn {
    slot: usize,
    at: usize,
    bottom: bool,
}

pub(super) struct Point {
    pub kind: &'static str,
    pub at: usize,
    pub target: f64,
    pub explanation: String,
}

#[derive(Default)]
pub(super) struct Swings {
    ranges: Vec<Range>,
    turns: Vec<Turn>,
    waiting: Option<(usize, f64, f64)>,
}

impl Swings {
    // Inside/outside days extend the last range in the running direction.
    // Equal extremes retain the first raw day. Never change a published point.
    fn append(&mut self, b: &Bar, i: usize) -> bool {
        let mut rising = true;
        if let Some(last) = self.ranges.last_mut() {
            rising = b.high > last.high && b.low > last.low;
            let falling = b.high < last.high && b.low < last.low;
            if !rising && !falling {
                if (last.rising && b.high > last.high) || (!last.rising && b.high < last.high) {
                    last.high = b.high;
                    last.high_at = i;
                }
                if (last.rising && b.low > last.low) || (!last.rising && b.low < last.low) {
                    last.low = b.low;
                    last.low_at = i;
                }
                return false;
            }
        }
        self.ranges.push(Range {
            high: b.high,
            low: b.low,
            high_at: i,
            low_at: i,
            rising,
        });
        true
    }

    fn turn(&mut self) -> Option<Turn> {
        let n = self.ranges.len();
        if n < 5 {
            return None;
        }
        let slot = n - 3;
        let center = self.ranges[slot];
        let neighbors = [slot - 2, slot - 1, slot + 1, slot + 2].map(|j| self.ranges[j]);
        let bottom = neighbors.iter().all(|r| center.low < r.low);
        let top = neighbors.iter().all(|r| center.high > r.high);
        if bottom == top {
            return None;
        }
        let at = if bottom {
            center.low_at
        } else {
            center.high_at
        };
        let turn = Turn { slot, at, bottom };
        if let Some(last) = self.turns.last_mut() {
            let previous = self.ranges[last.slot];
            if last.bottom == bottom {
                if (bottom && center.low >= previous.low) || (top && center.high <= previous.high) {
                    return None;
                }
                *last = turn;
                return Some(turn);
            }
            if slot - last.slot < 4
                || (bottom && center.high >= previous.high)
                || (top && center.low <= previous.low)
            {
                return None;
            }
        }
        self.turns.push(turn);
        Some(turn)
    }

    pub(super) fn next(&mut self, bars: &[Bar], momentum: &[f64], i: usize) -> Option<Point> {
        let bar = &bars[i];
        let pivot = if self.append(bar, i) {
            self.turn()
        } else {
            None
        };
        if pivot.is_some() {
            self.waiting = None;
        }
        if let Some((low, trigger, target)) = self.waiting {
            if bar.low <= bars[low].low || bar.close >= target {
                self.waiting = None;
            } else if bar.close > trigger && bar.volume > 0. {
                self.waiting = None;
                return Some(Point { kind:"回踩突破", at:low, target,
                    explanation:format!("回踩后守住低点，收盘首次站上合并底部上沿 {trigger:.2}，参考前高 {target:.2}。") });
            }
        }
        let p = pivot.filter(|p| p.bottom)?;
        let [.., a, b, c, d] = self.turns.as_slice() else {
            return None;
        };
        let low = bars[p.at].low;
        let before = bars[b.at].low;
        let target = bars[c.at].high;
        if bar.volume <= 0.
            || bar.high <= bar.low
            || target <= low
            || bars[p.at + 1..=i].iter().any(|r| r.low <= low)
        {
            return None;
        }
        let signal = |kind, explanation| {
            Some(Point {
                kind,
                at: p.at,
                target,
                explanation,
            })
        };
        if low < before {
            let (first, _, area, _) = leg(bars, momentum, a.at, b.at, false);
            let (next, _, recent, _) = leg(bars, momentum, c.at, d.at, false);
            if target < bars[a.at].high && next < first && recent < area {
                return signal(
                    "底部背驰",
                    format!(
                        "新低 {low:.2}，两段跌幅从 {:.1}% 缩至 {:.1}%，负柱面积缩小。",
                        first * 100.,
                        next * 100.
                    ),
                );
            }
            return None;
        }
        if low <= before || bars[b.at + 1..p.at].iter().any(|r| r.low < before) {
            return None;
        }
        if let [.., left, floor, _, _, _, _] = self.turns.as_slice() {
            let upper = bars[left.at].high.min(bars[a.at].high);
            let lower = bars[floor.at].low.max(before);
            if lower < upper
                && low >= upper
                && target > upper
                && bars[b.at + 1..=c.at].iter().any(|r| r.close > upper)
                && bars[c.at + 1..=i].iter().all(|r| r.low >= upper)
            {
                return signal(
                    "中枢回踩",
                    format!("三段重叠区 {lower:.2}–{upper:.2}，突破后回踩未跌回区内。"),
                );
            }
        }
        let trigger = self.ranges[p.slot].high;
        let retrace = (target - low) / (target - before);
        if !(0.0..1.0).contains(&retrace) {
            return None;
        }
        let ready = bar.close > trigger;
        if !ready && target > trigger {
            self.waiting = Some((p.at, trigger, target));
        }
        signal(
            if ready {
                "回踩突破"
            } else {
                "回踩抬高"
            },
            format!(
                "前低 {before:.2}，回踩低点 {low:.2}，回吐反弹的 {:.1}%，{}底部上沿 {trigger:.2}。",
                retrace * 100.,
                if ready { "已站上" } else { "待站上" }
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(low: f64, high: f64) -> Bar {
        Bar {
            time: String::new(),
            open: low,
            low,
            high,
            close: high,
            volume: 1.,
        }
    }

    #[test]
    fn inclusions_merge_in_direction_and_keep_raw_extreme_dates() {
        let mut swings = Swings::default();
        for (i, b) in [
            bar(9., 11.),
            bar(10., 12.),
            bar(11., 11.5),
            bar(8., 10.),
            bar(7., 11.),
        ]
        .iter()
        .enumerate()
        {
            swings.append(b, i);
        }
        assert_eq!(swings.ranges.len(), 3);
        let up = swings.ranges[1];
        let down = swings.ranges[2];
        assert_eq!((up.low, up.high, up.low_at, up.high_at), (11., 12., 2, 1));
        assert_eq!(
            (down.low, down.high, down.low_at, down.high_at),
            (7., 10., 4, 3)
        );
    }

    #[test]
    fn pullback_needs_two_completed_ranges_and_a_break_cancels_waiting() {
        let mut bars: Vec<_> = [
            12., 13., 14., 13., 11., 10., 8., 9., 11., 12., 13., 12., 11., 10., 9., 9.2, 9.5, 11.,
        ]
        .iter()
        .map(|&low| bar(low, low + 1.))
        .collect();
        bars[16].close = 9.7;
        let replay = |input: &[Bar]| {
            let mut state = Swings::default();
            let macd = vec![0.; input.len()];
            (0..input.len())
                .filter_map(|i| state.next(input, &macd, i).map(|p| (i, p.at, p.kind)))
                .collect::<Vec<_>>()
        };
        assert!(replay(&bars[..16]).is_empty());
        assert_eq!(
            replay(&bars),
            vec![(16, 14, "回踩抬高"), (17, 14, "回踩突破")]
        );
        bars.insert(17, bar(8.99, 10.));
        assert_eq!(replay(&bars), vec![(16, 14, "回踩抬高")]);
    }
}
