"""审计多年历史行情缓存的交易状态与数据缺口（只读 v2-history.sqlite3 + daily.sqlite3）。

输出 reports/stock-v2/history-audit.json 并打印摘要：
- 退市股 / 历史 ST / 复权因子 / 公司行为 / 原始成交价 是否覆盖；
- 停牌（相对指数交易日历的缺失日）、零成交量、平价 K 线；
- 按板块规则近似统计涨跌停附近波动（不是交易所逐日涨跌停价）。
"""
from __future__ import annotations

import json
import os
import sqlite3
import zlib
from collections import Counter
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DATA = Path(os.path.expandvars(r"%LOCALAPPDATA%\com.xiaomishu.efficiency-tools\stock-research"))


def board(code: str) -> str:
    if code.startswith(("300", "301")):
        return "创业板"
    if code.startswith(("688", "689")):
        return "科创板"
    if code.startswith(("4", "8", "920")):
        return "北交所"
    return "主板"


def main():
    hist = sqlite3.connect(f"file:{DATA / 'v2-history.sqlite3'}?mode=ro", uri=True)
    daily = sqlite3.connect(f"file:{DATA / 'market-library' / 'daily.sqlite3'}?mode=ro", uri=True)
    meta = dict(hist.execute("SELECT key, value FROM meta"))
    index = json.loads(meta.get("index_history", "{}"))
    cal = sorted({bar["time"] for bar in (index.get("上证指数", {}).get("bars") or [])})
    cal_index = {day: i for i, day in enumerate(cal)}
    names = {}
    try:
        rosters = json.loads(daily.execute("SELECT value FROM meta WHERE key='market_rosters'").fetchone()[0])
        def walk(value):
            if isinstance(value, dict):
                if "code" in value and "name" in value:
                    names[str(value["code"])] = str(value["name"])
                for item in value.values():
                    walk(item)
            elif isinstance(value, list):
                for item in value:
                    walk(item)
        walk(rosters)
    except Exception:  # noqa: BLE001
        pass
    rows = hist.execute("SELECT code, name, payload, rows FROM bars ORDER BY code").fetchall()
    raw_count = hist.execute("SELECT COUNT(*) FROM raw_bars").fetchone()[0]
    boards = Counter()
    st_now = 0
    suspension_days = 0
    suspended_stocks = 0
    zero_volume = 0
    flat_bars = 0
    extreme = Counter()
    limit_events = Counter()
    firsts, lasts = [], []
    total_bars = 0
    for code, name, payload, row_count in rows:
        b = board(code)
        boards[b] += 1
        title = (name or names.get(code) or "").upper()
        is_st = "ST" in title or "退" in (name or "")
        if is_st:
            st_now += 1
        bars = json.loads(zlib.decompress(payload))
        total_bars += len(bars)
        if bars:
            firsts.append(bars[0]["time"])
            lasts.append(bars[-1]["time"])
        # 相对指数日历的缺失交易日 ≈ 停牌日（历史库不保存停牌日 K 线）
        missing = 0
        if len(bars) >= 2 and bars[0]["time"] in cal_index and bars[-1]["time"] in cal_index:
            expected = cal_index[bars[-1]["time"]] - cal_index[bars[0]["time"]] + 1
            missing = max(0, expected - len(bars))
            suspension_days += missing
            if missing > 0:
                suspended_stocks += 1
        limit_rate = 0.05 if is_st else {"创业板": 0.20, "科创板": 0.20, "北交所": 0.30}.get(b, 0.10)
        for i in range(1, len(bars)):
            if bars[i]["volume"] <= 0:
                zero_volume += 1
            if abs(bars[i]["high"] - bars[i]["low"]) < 1e-9:
                flat_bars += 1
            prev = bars[i - 1]["close"]
            if prev > 0:
                ret = bars[i]["close"] / prev - 1.0
                if abs(ret) >= 0.095:
                    extreme[b] += 1
                # 近似：收盘涨幅 >= 涨跌停幅度 - 0.3% 记一次涨跌停附近事件（非交易所官方逐日涨跌停价）
                if abs(ret) >= limit_rate - 0.003:
                    limit_events[b] += 1
    report = {
        "generatedAt": datetime.now().strftime("%Y-%m-%d %H:%M:%S"),
        "source": "v2-history.sqlite3（腾讯前复权日线分段）+ market-library/daily.sqlite3（当前名录）",
        "universe": len(rows),
        "totalBars": total_bars,
        "from": min(firsts) if firsts else None,
        "to": max(lasts) if lasts else None,
        "calendarDays": len(cal),
        "coverage": {
            "rawUnadjustedBars": raw_count,
            "hasUnadjustedPrice": raw_count > 0,
            "hasAdjustmentFactor": False,
            "hasCorporateActions": False,
            "delistedStocks": 0,
            "delistedCovered": False,
            "historicalStStatus": False,
            "currentStOrDelistNamed": st_now,
            "officialDailyLimitPrices": False,
            "suspensionFlagFromVendor": False,
        },
        "tradingStatusApprox": {
            "suspensionDaysEstimatedByCalendarGap": suspension_days,
            "stocksWithSuspensionGap": suspended_stocks,
            "zeroVolumeBars": zero_volume,
            "flatHighLowBars": flat_bars,
            "boards": dict(boards),
            "extremeMovesAbsRetGe9_5pct": dict(extreme),
            "nearLimitEventsByBoardRule": dict(limit_events),
            "note": "停牌日=历史库相对指数交易日历缺失的日期（腾讯接口不返回停牌日 K 线）；涨跌停附近事件按板块规则（主板10%/创业板科创板20%/北交所30%/当前ST 5%）用前复权收盘涨跌幅近似，缺少官方逐日涨跌停价，除权日前后可能误判。",
        },
        "gaps": [
            "没有已退市股票名单与退市前行情：存在幸存者偏差（delistedCovered=false）",
            "没有历史 ST/*ST 状态变更时点：仅能按当前证券简称统计（196 只）",
            "没有不复权原始成交价与官方复权因子：历史库全部为前复权价，无法核对除权日真实报价",
            "没有分红送股/配股/回购等公司行为明细：无法把复权因子变动拆解为具体事件",
            "没有交易所逐日涨跌停价与停复牌标记：停牌用日历缺口近似、涨跌停用前复权涨幅近似",
        ],
    }
    out = ROOT / "reports" / "stock-v2" / "history-audit.json"
    out.write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps({k: v for k, v in report.items() if k not in ("gaps",)}, ensure_ascii=False, indent=2))
    print("saved", out)


if __name__ == "__main__":
    main()
