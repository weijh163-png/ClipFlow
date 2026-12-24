"""诊断 V2 智能买点与值博率冲突（只读现有缓存/行情库，不修改任何数据）。

输出 reports/stock-v2/conflict-diagnosis.json 并打印摘要。
用同一份 Python 规则函数（stock-component/screening.py）在历史时点重算值博率，
区分「信号确认日值博率」与「当前值博率」。
"""
from __future__ import annotations

import json
import math
import os
import sqlite3
import statistics
import sys
import zlib
from collections import Counter
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "stock-component"))
import screening  # noqa: E402

COST = 0.002
DAYS = 20
PERIOD = "swingTrade"
MIN_ODDS = 1.2


def data_root():
    return Path(os.path.expandvars(r"%LOCALAPPDATA%\com.xiaomishu.efficiency-tools\stock-research"))


def odds_plan(bars):
    """按 market_scan.odds_input 的同一算法，在给定 bars 的最后一天计算值博率与 1.2 倍买入上限。"""
    price = bars[-1]["close"]
    day = bars[-1]["time"]
    phase = screening.decline(bars, price, windows=(120,), current_date=day).get("high120")
    recovery = [{"share": f, "price": phase["low"] + f * (phase["price"] - phase["low"])} for f in (.25, .50, .75)] if phase else []
    screen = {"price": price, "technical": screening.technical(bars, atr_only=True), "recovery": recovery}
    plan = screening.rule_plan(screen, {"observed": day}, {"sameBasis": True, "history": {"bars": bars}, "priceTime": day}, PERIOD, {}, DAYS).get("base", {}).get("fields", {})
    target, downside, stop = (plan.get(key, {}).get("value") for key in ("target", "downside", "stop"))
    if target is None or downside is None or not 0 < downside < price < target:
        return None
    risk = stop if stop is not None and downside <= stop < target else downside
    net = ((target - price) / price - COST) / ((price - downside) / price + COST)
    ceiling = math.floor(((downside + (target - downside) / (1 + MIN_ODDS)) / (1 + COST)) * 100) / 100
    return {"net": net, "target": target, "downside": downside, "stop": risk, "ceiling": ceiling, "price": price, "day": day}


def quantiles(values):
    if not values:
        return None
    ordered = sorted(values)
    def pick(p):
        return ordered[min(len(ordered) - 1, max(0, int(round(p * (len(ordered) - 1)))))]
    return {
        "n": len(ordered), "min": round(ordered[0], 4), "p10": round(pick(.1), 4), "p25": round(pick(.25), 4),
        "median": round(statistics.median(ordered), 4), "p75": round(pick(.75), 4), "p90": round(pick(.9), 4), "max": round(ordered[-1], 4),
    }


def main():
    root = data_root()
    db = sqlite3.connect(f"file:{root / 'market-library' / 'daily.sqlite3'}?mode=ro", uri=True)
    header = json.loads(db.execute("SELECT value FROM meta WHERE key='market_odds_current'").fetchone()[0])
    gen = header["generation"]
    session = header["session"]
    odds_rows = {code: json.loads(payload) for code, payload in db.execute("SELECT code,payload FROM market_odds_rows WHERE generation=?", (gen,))}
    for row in odds_rows.values():
        row["net"] = float(row["net"])
    summaries = json.loads((root / "v2-stock-summaries.json").read_text(encoding="utf-8"))
    rows = summaries["rows"]
    latest_session = json.dumps(db.execute("SELECT value FROM meta WHERE key='latest_session'").fetchone()[0]).strip('"')

    bar_cache = {}
    def bars_of(code):
        if code not in bar_cache:
            record = db.execute("SELECT payload FROM bars WHERE code=?", (code,)).fetchone()
            bar_cache[code] = json.loads(zlib.decompress(record[0])) if record else []
        return bar_cache[code]

    # A. 快照口径检查
    nets = sorted(row["net"] for row in odds_rows.values())
    above = {t: sum(1 for value in nets if value >= t) for t in (1.0, 1.2, 1.5, 2.0)}
    price_date_mismatch = 0
    for code, row in odds_rows.items():
        bars = bars_of(code)
        if not bars or bars[-1]["time"] != session or abs(bars[-1]["close"] - float(row["price"])) > 0.005:
            price_date_mismatch += 1
    snapshot = {
        "header_session": session,
        "latest_session": latest_session,
        "universe_bars": db.execute("SELECT COUNT(DISTINCT code) FROM bars").fetchone()[0],
        "roster_total": header.get("total"),
        "valid_rows": len(odds_rows),
        "excluded": header.get("excluded"),
        "coverage": header.get("coverage"),
        "threshold_counts": above,
        "count_at_or_above_1_2": above[1.2],
        "share_of_valid": round(above[1.2] / len(odds_rows), 4),
        "quantiles": quantiles(nets),
        "price_or_date_mismatch_vs_bars": price_date_mismatch,
        "formula": "net = ((target-price)/price - 0.002) / ((price-downside)/price + 0.002); target=最近阻力/修复位, downside=min(近段低点, price-1.5*ATR14)",
    }

    # B. V4 买点状态股票
    buy_codes = [code for code, row in rows.items() if row["state"] in ("买入待执行", "模拟持仓") and row["last_signals"]]
    ages, anchor_to_confirm, confirm_to_now, anchor_to_now, high_since_confirm, cur_odds, confirm_odds, odds_gap_days = [], [], [], [], [], [], [], []
    confirm_ge_1_2 = now_ge_1_2 = confirm_below_ceiling = now_below_ceiling = odds_plan_failed = 0
    state_counts = Counter()
    samples = []
    for code in buy_codes:
        summary = rows[code]
        bars = bars_of(code)
        if not bars:
            continue
        index = {bar["time"]: i for i, bar in enumerate(bars)}
        last_signal = summary["last_signals"][-1]
        confirm = last_signal["confirm_date"]
        anchor = last_signal["signal_date"]
        if confirm not in index or anchor not in index:
            continue
        ci, ai = index[confirm], index[anchor]
        state_counts[summary["state"]] += 1
        ages.append(len(bars) - 1 - ci)
        confirm_price = bars[ci]["close"]
        anchor_close = bars[ai]["close"]
        last_close = bars[-1]["close"]
        anchor_to_confirm.append(confirm_price / anchor_close - 1)
        confirm_to_now.append(last_close / confirm_price - 1)
        anchor_to_now.append(last_close / anchor_close - 1)
        peak_after = max(bar["high"] for bar in bars[ci:])
        high_since_confirm.append(peak_after / confirm_price - 1)
        row = odds_rows.get(code)
        if row:
            cur_odds.append(row["net"])
            if row["net"] >= MIN_ODDS:
                now_ge_1_2 += 1
        plan_now = odds_plan(bars)
        if plan_now:
            if last_close <= plan_now["ceiling"]:
                now_below_ceiling += 1
        else:
            odds_plan_failed += 1
        plan_confirm = odds_plan(bars[: ci + 1])
        if plan_confirm:
            confirm_odds.append(plan_confirm["net"])
            if plan_confirm["net"] >= MIN_ODDS:
                confirm_ge_1_2 += 1
            if confirm_price <= plan_confirm["ceiling"]:
                confirm_below_ceiling += 1
            odds_gap_days.append(ci - ai)
        if len(samples) < 12:
            samples.append({
                "code": code, "name": summary["name"], "state": summary["state"], "anchor": anchor, "confirm": confirm,
                "anchor_close": anchor_close, "confirm_price": confirm_price, "last_close": last_close,
                "days_since_confirm": len(bars) - 1 - ci,
                "anchor_to_confirm_pct": round(confirm_price / anchor_close - 1, 4),
                "confirm_to_now_pct": round(last_close / confirm_price - 1, 4),
                "confirm_odds": round(plan_confirm["net"], 4) if plan_confirm else None,
                "confirm_ceiling": round(plan_confirm["ceiling"], 2) if plan_confirm else None,
                "current_odds": round(row["net"], 4) if row else None,
                "current_ceiling": round(plan_now["ceiling"], 2) if plan_now else None,
            })
    buy_cohort = {
        "count": len(ages),
        "state_counts": dict(state_counts),
        "days_since_confirm": quantiles(ages),
        "days_over_20": sum(1 for value in ages if value > 20),
        "days_10_to_20": sum(1 for value in ages if 10 < value <= 20),
        "days_under_10": sum(1 for value in ages if value <= 10),
        "structure_days_anchor_to_confirm": quantiles(odds_gap_days),
        "anchor_to_confirm_rise": quantiles(anchor_to_confirm),
        "confirm_to_now_change": quantiles(confirm_to_now),
        "anchor_to_now_rise": quantiles(anchor_to_now),
        "peak_after_confirm_gain": quantiles(high_since_confirm),
        "confirm_to_now_down_count": sum(1 for value in confirm_to_now if value < 0),
        "confirm_to_now_up_over_10pct": sum(1 for value in confirm_to_now if value > 0.10),
        "current_odds": quantiles(cur_odds),
        "confirm_day_odds": quantiles(confirm_odds),
        "confirm_odds_ge_1_2": confirm_ge_1_2,
        "confirm_price_within_1_2_ceiling": confirm_below_ceiling,
        "current_odds_ge_1_2": now_ge_1_2,
        "current_price_within_1_2_ceiling": now_below_ceiling,
        "odds_plan_failed": odds_plan_failed,
        "samples": samples,
    }

    output = {"generatedAt": datetime.now().strftime("%Y-%m-%d %H:%M:%S"), "snapshot": snapshot, "buyCohort": buy_cohort}
    target = ROOT / "reports" / "stock-v2" / "conflict-diagnosis.json"
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(json.dumps(output, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps({"snapshot": {k: v for k, v in snapshot.items() if k not in ("coverage",)}, "buyCohort": {k: v for k, v in buy_cohort.items() if k != "samples"}}, ensure_ascii=False, indent=2))
    print("--- samples ---")
    for sample in samples:
        print(json.dumps(sample, ensure_ascii=False))
    print("saved", target)


if __name__ == "__main__":
    main()
