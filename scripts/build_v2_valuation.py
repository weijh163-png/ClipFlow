"""构建全市场历史估值分位缓存 v2-valuation.json（仅用标准库，不进入安装包）。

数据源：东方财富逐日估值日报 RPT_VALUEANALYSIS_DET（PE_TTM / PB_MRQ / PS_TTM / 收盘价）。
输出：<用户数据目录>/v2-valuation.json，每只股票按 3/5/10 年窗口分别给出 PE、PB 的历史分位、
当前值、样本数与完整性标记；负 PE 不给分位（负 PE 不是低估值优势）。
支持断点续跑：已成功的代码默认跳过；--retry-failed 只补失败项。
"""
from __future__ import annotations

import argparse
import json
import math
import os
from bisect import bisect_left, bisect_right
from concurrent.futures import ThreadPoolExecutor, as_completed
from datetime import date, datetime, timedelta
from pathlib import Path
import sqlite3
import threading
import time
from urllib.parse import urlencode
from urllib.request import Request, urlopen
from uuid import uuid4

VALUATION_URL = "https://datacenter-web.eastmoney.com/api/data/v1/get"
COLUMNS = "SECURITY_CODE,TRADE_DATE,PE_TTM,PB_MRQ,PS_TTM,CLOSE_PRICE,TOTAL_MARKET_CAP"
WINDOWS = (3, 5, 10)
DATA_START = "2016-01-01"
PAGE_SIZE = 5000


def positive(value):
    try:
        number = float(value)
    except (TypeError, ValueError):
        return None
    return number if math.isfinite(number) and number > 0 else None


def number(value):
    try:
        parsed = float(value)
    except (TypeError, ValueError):
        return None
    return parsed if math.isfinite(parsed) else None


def valid_date(value):
    if not isinstance(value, str):
        return None
    text = value.strip()[:10]
    try:
        return date.fromisoformat(text).isoformat() if len(text) == 10 else None
    except ValueError:
        return None


def x_years(day: date, years: int) -> date:
    try:
        return day.replace(year=day.year - years)
    except ValueError:
        return day.replace(year=day.year - years, day=28)


def percentile(series, value):
    """与 stock-component/screening.py 一致的居中分位：小于或等于各占一半。"""
    if not series or value is None:
        return None
    sequence = sorted(series)
    return (bisect_left(sequence, value - 1e-8) + bisect_right(sequence, value + 1e-8)) / (2 * len(sequence))


def median(values):
    if not values:
        return None
    ordered = sorted(values)
    middle = len(ordered) // 2
    if len(ordered) % 2:
        return ordered[middle]
    return (ordered[middle - 1] + ordered[middle]) / 2


def round4(value):
    return None if value is None else round(value, 4)


def fetch_rows(code: str, attempts: int = 3):
    params = {
        "reportName": "RPT_VALUEANALYSIS_DET",
        "columns": COLUMNS,
        "sortColumns": "TRADE_DATE",
        "sortTypes": "-1",
        "source": "WEB",
        "client": "WEB",
        "pageSize": str(PAGE_SIZE),
        "pageNumber": "1",
        "filter": f'(SECURITY_CODE="{code}")(TRADE_DATE>=\'{DATA_START}\')',
    }
    last_error = None
    for attempt in range(attempts):
        try:
            request = Request(
                VALUATION_URL + "?" + urlencode(params),
                headers={"User-Agent": "Mozilla/5.0", "Referer": "https://data.eastmoney.com/"},
            )
            with urlopen(request, timeout=15) as reply:
                payload = json.loads(reply.read(8_000_000))
            result = payload.get("result")
            if not isinstance(result, dict):
                raise ValueError("估值日报无结果")
            records = result.get("data")
            pages = int(result.get("pages") or 0)
            if not isinstance(records, list) or not records:
                raise ValueError("估值日报返回空列表")
            if pages > 1:
                rows = list(records)
                for page in range(2, min(pages, 3) + 1):
                    params["pageNumber"] = str(page)
                    request = Request(
                        VALUATION_URL + "?" + urlencode(params),
                        headers={"User-Agent": "Mozilla/5.0", "Referer": "https://data.eastmoney.com/"},
                    )
                    with urlopen(request, timeout=15) as reply:
                        extra = json.loads(reply.read(8_000_000))
                    more = ((extra.get("result") or {}).get("data")) or []
                    if not isinstance(more, list) or not more:
                        break
                    rows.extend(more)
                records = rows
            rows = {}
            for record in records:
                if record.get("SECURITY_CODE") != code:
                    continue
                stamp = valid_date(record.get("TRADE_DATE"))
                if not stamp:
                    continue
                rows[stamp] = {
                    "pe": number(record.get("PE_TTM")),
                    "pb": number(record.get("PB_MRQ")),
                    "ps": number(record.get("PS_TTM")),
                    "price": number(record.get("CLOSE_PRICE")),
                }
            if not rows:
                raise ValueError("估值日报代码不匹配")
            return [{"date": key, **rows[key]} for key in sorted(rows)]
        except Exception as error:  # noqa: BLE001 - 网络与格式异常统一重试
            last_error = error
            time.sleep(0.4 * (attempt + 1))
    raise RuntimeError(str(last_error))


def summarize(code: str, rows, session: str):
    latest = rows[-1]
    as_of = date.fromisoformat(latest["date"])
    prior = rows[:-1]
    try:
        gap = (date.fromisoformat(session) - as_of).days if session else 0
    except ValueError:
        gap = 0
    stale = gap > 10
    pe_now = latest["pe"]
    pb_now = latest["pb"]
    pe_negative = pe_now is not None and pe_now <= 0
    windows = {}
    for years in WINDOWS:
        cutoff = x_years(as_of, years).isoformat()
        window = [row for row in prior if cutoff <= row["date"] < as_of.isoformat()]
        first_ok = bool(window) and window[0]["date"] <= (date.fromisoformat(cutoff) + timedelta(days=14)).isoformat()
        entry = {}
        for metric, current in (("pe", pe_now), ("pb", pb_now)):
            values = [positive(row[metric]) for row in window]
            values = [value for value in values if value is not None]
            complete = bool(first_ok and len(values) >= years * 150)
            usable = current is not None and current > 0
            entry[metric] = {
                "percentile": round4(percentile(values, current)) if usable and values else None,
                "samples": len(values),
                "complete": complete,
                "median": round4(median(values)),
            }
        windows[str(years)] = entry
    return {
        "asOf": latest["date"],
        "stale": stale,
        "pe": round4(pe_now),
        "pb": round4(pb_now),
        "ps": round4(latest["ps"]),
        "price": round4(latest["price"]),
        "peNegative": pe_negative,
        "rows": len(rows),
        "from": rows[0]["date"],
        "windows": windows,
    }


def load_universe(db_path: Path):
    db = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)
    codes = [row[0] for row in db.execute("SELECT DISTINCT code FROM bars ORDER BY code")]
    try:
        session = db.execute("SELECT value FROM meta WHERE key='latest_session'").fetchone()
        session = json.loads(session[0]) if session else ""
    except sqlite3.Error:
        session = ""
    db.close()
    if isinstance(session, dict):
        session = session.get("date") or session.get("session") or ""
    return codes, str(session)[:10]


def atomic_write(path: Path, payload):
    staged = path.with_name(f"{path.name}.{uuid4().hex}.tmp")
    staged.write_text(json.dumps(payload, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")
    staged.replace(path)
    try:
        staged.unlink(missing_ok=True)
    except OSError:
        pass


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", default=os.path.expandvars(r"%LOCALAPPDATA%\com.xiaomishu.efficiency-tools\stock-research"))
    parser.add_argument("--threads", type=int, default=6)
    parser.add_argument("--limit", type=int, default=0)
    parser.add_argument("--retry-failed", action="store_true")
    parser.add_argument("--delay", type=float, default=0.05)
    args = parser.parse_args()
    root = Path(args.root)
    db_path = root / "market-library" / "daily.sqlite3"
    if not db_path.is_file():
        raise SystemExit(f"找不到行情库: {db_path}")
    output = root / "v2-valuation.json"
    codes, session = load_universe(db_path)
    print(f"universe={len(codes)} session={session}", flush=True)

    existing = {}
    if output.is_file():
        try:
            existing = json.loads(output.read_text(encoding="utf-8")).get("codes", {})
        except (OSError, ValueError):
            existing = {}
    ok_codes = {code for code, item in existing.items() if isinstance(item, dict) and "windows" in item}
    failed = [code for code, item in existing.items() if isinstance(item, dict) and "error" in item]
    if args.retry_failed:
        todo = [code for code in codes if code in set(failed)]
    else:
        todo = [code for code in codes if code not in ok_codes]
    if args.limit:
        todo = todo[: args.limit]
    print(f"resume: done={len(ok_codes)} failed={len(failed)} todo={len(todo)}", flush=True)

    lock = threading.Lock()
    entries = dict(existing)
    counter = {"done": 0, "ok": 0, "error": 0}
    started = time.time()

    def work(code):
        if args.delay:
            time.sleep(args.delay)
        rows = fetch_rows(code)
        return code, summarize(code, rows, session)

    def save():
        payload = {
            "builtAt": datetime.now().strftime("%Y-%m-%d %H:%M:%S"),
            "source": "东方财富逐日估值日报 RPT_VALUEANALYSIS_DET（PE_TTM / PB_MRQ / PS_TTM）",
            "session": session,
            "count": len(codes),
            "codes": entries,
        }
        atomic_write(output, payload)

    if todo:
        with ThreadPoolExecutor(max_workers=max(1, args.threads)) as pool:
            futures = {pool.submit(work, code): code for code in todo}
            for future in as_completed(futures):
                code = futures[future]
                try:
                    _, entry = future.result()
                    with lock:
                        entries[code] = entry
                        counter["ok"] += 1
                except Exception as error:  # noqa: BLE001
                    with lock:
                        entries[code] = {"error": str(error)[:200], "failedAt": datetime.now().strftime("%Y-%m-%d %H:%M:%S")}
                        counter["error"] += 1
                with lock:
                    counter["done"] += 1
                    done = counter["done"]
                    if done % 100 == 0 or done == len(todo):
                        save()
                        elapsed = time.time() - started
                        rate = done / elapsed if elapsed > 0 else 0
                        print(
                            f"progress {done}/{len(todo)} ok={counter['ok']} error={counter['error']} "
                            f"rate={rate:.1f}/s etl={elapsed:.0f}s",
                            flush=True,
                        )
    save()
    total_ok = sum(1 for item in entries.values() if isinstance(item, dict) and "windows" in item)
    total_err = sum(1 for item in entries.values() if isinstance(item, dict) and "error" in item)
    print(f"done: ok={total_ok} error={total_err} file={output} size={output.stat().st_size}", flush=True)


if __name__ == "__main__":
    main()
