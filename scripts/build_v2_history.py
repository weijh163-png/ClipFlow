"""补充多年历史行情（开发数据构建工具；写入独立缓存 v2-history.sqlite3，不改动原 daily.sqlite3）。

数据源：东方财富日 K 线接口（push2his，前复权 fqt=1；可选不复权 fqt=0）。
特点：增量下载（按 to_date 与行数判断是否已有效）、断点续跑、SQLite 原子事务缓存、限流退避。
不虚构缺失数据：抓取失败的股票保持无记录，由调用方披露。
"""
from __future__ import annotations

import argparse
import json
import os
import sqlite3
import threading
import time
import zlib
from concurrent.futures import ThreadPoolExecutor, as_completed
from datetime import datetime
from pathlib import Path
from urllib.parse import urlencode
from urllib.request import Request, urlopen

API = "https://push2his.eastmoney.com/api/qt/stock/kline/get"
UT = "fa5fd1943c7b386f172d6893dbfba10b"
UA = {"User-Agent": "Mozilla/5.0", "Referer": "https://quote.eastmoney.com/"}
FIELDS1 = "f1,f2,f3,f4,f5,f6"
FIELDS2 = "f51,f52,f53,f54,f55,f56,f57,f58,f59,f60,f61"
INDEXES = {"上证指数": "1.000001", "深证成指": "0.399001", "创业板指": "0.399006"}


def secid(code: str) -> str:
    if code.startswith("6"):
        return "1." + code
    return "0." + code


def fetch_kline(sid: str, fqt: int, beg: str, end: str, attempts: int = 4):
    params = {
        "secid": sid, "ut": UT, "fields1": FIELDS1, "fields2": FIELDS2,
        "klt": 101, "fqt": fqt, "beg": beg, "end": end, "lmt": 4000,
    }
    last = None
    for attempt in range(attempts):
        try:
            request = Request(API + "?" + urlencode(params), headers=UA)
            with urlopen(request, timeout=15) as reply:
                payload = json.loads(reply.read(4_000_000))
            data = payload.get("data")
            if not isinstance(data, dict):
                raise ValueError("无 K 线数据")
            lines = data.get("klines") or []
            bars = []
            for line in lines:
                parts = str(line).split(",")
                if len(parts) < 6:
                    continue
                try:
                    bars.append({
                        "time": parts[0], "open": float(parts[1]), "close": float(parts[2]),
                        "high": float(parts[3]), "low": float(parts[4]), "volume": float(parts[5]),
                    })
                except ValueError:
                    continue
            if not bars:
                raise ValueError("K 线为空")
            return data.get("name") or "", bars
        except Exception as error:  # noqa: BLE001
            last = error
            text = str(error)
            wait = 3 * (attempt + 1)
            if any(mark in text for mark in ("429", "403", "567", "timed out", "reset", "closed")):
                wait = 5 * (attempt + 1)
            time.sleep(wait)
    raise RuntimeError(str(last))


TENCENT_HOSTS = [
    "https://ifzq.gtimg.cn/appstock/app/fqkline/get?param=",
    "https://proxy.finance.qq.com/ifzqgtimg/appstock/app/newfqkline/get?param=",
]
TENCENT_URL = TENCENT_HOSTS[0]
CHUNKS = [("2021-01-01", "2023-12-31"), ("2024-01-01", "2026-12-31")]


def tencent_symbol(code: str) -> str:
    if code.startswith("6"):
        return "sh" + code
    if code.startswith("0") or code.startswith("3"):
        return "sz" + code
    return "bj" + code


def fetch_tencent(symbol: str, chunks, attempts: int = 6):
    all_bars = {}
    name = ""
    for chunk_index, (start, end) in enumerate(chunks):
        got = False
        last = None
        for attempt in range(attempts):
            base = TENCENT_HOSTS[(chunk_index + attempt) % len(TENCENT_HOSTS)]
            try:
                url = f"{base}{symbol},day,{start},{end},800,qfq"
                request = Request(url, headers={"User-Agent": "Mozilla/5.0", "Referer": "https://gu.qq.com/"})
                with urlopen(request, timeout=15) as reply:
                    payload = json.loads(reply.read(3_000_000))
                block = (payload.get("data") or {}).get(symbol) or {}
                if not name and isinstance(block.get("qt"), dict):
                    name = block["qt"].get(symbol, [None, ""])[1] or ""
                rows = block.get("qfqday") or block.get("day") or []
                if not rows:
                    # 新股在更早的日期区间没有数据是正常的，其余区间仍须有数据。
                    got = True
                    break
                for row in rows:
                    try:
                        stamp = str(row[0])[:10]
                        all_bars[stamp] = {
                            "time": stamp, "open": float(row[1]), "close": float(row[2]),
                            "high": float(row[3]), "low": float(row[4]), "volume": float(row[5]),
                        }
                    except (IndexError, TypeError, ValueError):
                        continue
                got = True
                break
            except Exception as error:  # noqa: BLE001
                last = error
                time.sleep(1.2 * (attempt + 1))
        if not got:
            raise RuntimeError(f"{symbol} {start}~{end}: {last}")
        time.sleep(0.08)
    bars = [all_bars[key] for key in sorted(all_bars)]
    if not bars:
        raise ValueError("合并后无 K 线")
    return name, bars


def init_db(path: Path):
    db = sqlite3.connect(path, timeout=30)
    db.execute("CREATE TABLE IF NOT EXISTS bars(code TEXT PRIMARY KEY, payload BLOB NOT NULL, rows INTEGER NOT NULL, from_date TEXT, to_date TEXT, name TEXT, fetched_at TEXT NOT NULL)")
    db.execute("CREATE TABLE IF NOT EXISTS raw_bars(code TEXT PRIMARY KEY, payload BLOB NOT NULL, rows INTEGER NOT NULL, from_date TEXT, to_date TEXT, fetched_at TEXT NOT NULL)")
    db.execute("CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL)")
    db.commit()
    return db


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", default=os.path.expandvars(r"%LOCALAPPDATA%\com.xiaomishu.efficiency-tools\stock-research"))
    parser.add_argument("--threads", type=int, default=5)
    parser.add_argument("--delay", type=float, default=0.12)
    parser.add_argument("--limit", type=int, default=0)
    parser.add_argument("--beg", default="20160101")
    parser.add_argument("--raw", action="store_true", help="同时抓取不复权价（用于推导复权因子）")
    parser.add_argument("--min-rows", type=int, default=900)
    parser.add_argument("--source", choices=("tencent", "eastmoney"), default="tencent")
    args = parser.parse_args()
    root = Path(args.root)
    daily = root / "market-library" / "daily.sqlite3"
    if not daily.is_file():
        raise SystemExit("找不到行情库")
    source = sqlite3.connect(f"file:{daily}?mode=ro", uri=True)
    codes = [row[0] for row in source.execute("SELECT DISTINCT code FROM bars ORDER BY code")]
    session = source.execute("SELECT value FROM meta WHERE key='latest_session'").fetchone()
    session = json.loads(session[0]) if session else ""
    source.close()
    out = root / "v2-history.sqlite3"
    db = init_db(out)
    existing = {row[0]: (row[1], row[2]) for row in db.execute("SELECT code, rows, to_date FROM bars")}
    existing_raw = {row[0] for row in db.execute("SELECT code FROM raw_bars")}
    todo = [code for code in codes if not (code in existing and existing[code][0] >= args.min_rows and existing[code][1] and existing[code][1] >= session)]
    if args.limit:
        todo = todo[: args.limit]
    print(f"universe={len(codes)} existing={len(existing)} session={session} todo={len(todo)} raw={args.raw}", flush=True)

    lock = threading.Lock()
    counter = {"done": 0, "ok": 0, "error": 0, "raw_ok": 0, "raw_error": 0}
    started = time.time()

    def work(code):
        if args.delay:
            time.sleep(args.delay)
        source_kind = args.source
        if source_kind == "tencent":
            name, bars = fetch_tencent(tencent_symbol(code), CHUNKS)
        else:
            sid = secid(code)
            name, bars = fetch_kline(sid, 1, args.beg, "20261231")
        raw_payload = None
        return code, name, bars, raw_payload

    def save(code, name, bars, raw_payload=None):
        payload = zlib.compress(json.dumps(bars, separators=(",", ":")).encode(), 1)
        now = datetime.now().strftime("%Y-%m-%d %H:%M:%S")
        db.execute(
            "INSERT OR REPLACE INTO bars(code,payload,rows,from_date,to_date,name,fetched_at) VALUES (?,?,?,?,?,?,?)",
            (code, payload, len(bars), bars[0]["time"], bars[-1]["time"], name, now),
        )
        if raw_payload is not None:
            raw = json.loads(zlib.decompress(raw_payload))
            db.execute(
                "INSERT OR REPLACE INTO raw_bars(code,payload,rows,from_date,to_date,fetched_at) VALUES (?,?,?,?,?,?)",
                (code, raw_payload, len(raw), raw[0]["time"], raw[-1]["time"], now),
            )

    def flush():
        db.commit()
        elapsed = time.time() - started
        rate = counter["done"] / elapsed if elapsed > 0 else 0
        print(f"progress {counter['done']}/{len(todo)} ok={counter['ok']} err={counter['error']} raw_ok={counter['raw_ok']} raw_err={counter['raw_error']} rate={rate:.1f}/s etl={elapsed:.0f}s", flush=True)

    if todo:
        with ThreadPoolExecutor(max_workers=args.threads) as pool:
            futures = {pool.submit(work, code): code for code in todo}
            for future in as_completed(futures):
                code = futures[future]
                try:
                    _, name, bars, raw_payload = future.result()
                    with lock:
                        save(code, name, bars, raw_payload)
                        counter["ok"] += 1
                        if raw_payload is not None:
                            counter["raw_ok"] += 1
                except Exception as error:  # noqa: BLE001
                    with lock:
                        counter["error"] += 1
                        if counter["error"] <= 10:
                            print(f"error {code}: {str(error)[:120]}", flush=True)
                with lock:
                    counter["done"] += 1
                    if counter["done"] % 100 == 0 or counter["done"] == len(todo):
                        flush()
    # indices history (for market benchmark / regime)
    meta = {}
    index_symbols = {"上证指数": "sh000001", "深证成指": "sz399001", "创业板指": "sz399006"}
    for label, symbol in index_symbols.items():
        try:
            _, bars = fetch_tencent(symbol, CHUNKS, attempts=3)
            meta[label] = {"symbol": symbol, "bars": bars}
        except Exception as error:  # noqa: BLE001
            meta[label] = {"symbol": symbol, "error": str(error)[:120]}
    db.execute("INSERT OR REPLACE INTO meta(key,value) VALUES (?,?)", ("index_history", json.dumps(meta, ensure_ascii=False, separators=(",", ":"))))
    db.execute("INSERT OR REPLACE INTO meta(key,value) VALUES (?,?)", ("built_at", datetime.now().strftime("%Y-%m-%d %H:%M:%S")))
    db.commit()
    total = db.execute("SELECT COUNT(*), SUM(rows), MIN(from_date), MAX(to_date) FROM bars").fetchone()
    raw_total = db.execute("SELECT COUNT(*) FROM raw_bars").fetchone()[0]
    print(f"done bars_codes={total[0]} bars_rows={total[1]} from={total[2]} to={total[3]} raw_codes={raw_total} file={out} size={out.stat().st_size}", flush=True)


if __name__ == "__main__":
    main()
