"""构建全市场公告标题风险缓存 v2-notices.json（仅用标准库，不进入安装包）。

数据源：巨潮资讯（cninfo）公告全文检索接口，近 180 天，按公告标题规则分级。
为什么用巨潮而不是东财公告目录：东财公告目录接口在批量抓取时返回 HTTP 567 限流，
巨潮可按单只股票 + 日期区间稳定查询，且覆盖沪深北全部 A 股。
输出：<用户数据目录>/v2-notices.json。每只股票只保存**风险相关公告**（重大 / 关注），
连同日期、链接（PDF 原文）。明确边界：只按标题做规则分级，不解析公告正文与附件。
支持断点续跑：已成功的代码默认跳过；--retry-failed 只补失败项。
"""
from __future__ import annotations

import argparse
import json
import os
import re
from concurrent.futures import ThreadPoolExecutor, as_completed
from datetime import date, datetime, timedelta, timezone
from pathlib import Path
import sqlite3
import threading
import time
from urllib.parse import urlencode
from urllib.request import Request, urlopen
from uuid import uuid4

STOCK_LIST_URL = "http://www.cninfo.com.cn/new/data/szse_stock.json"
SEARCH_URL = "http://www.cninfo.com.cn/new/information/topSearch/query"
QUERY_URL = "http://www.cninfo.com.cn/new/hisAnnouncement/query"
EM_NOTICE_URL = "https://np-anotice-stock.eastmoney.com/api/security/ann"
EM_SOURCE = "东方财富个股公告目录（近 180 天，标题规则分级）"
CN_SOURCE = "巨潮资讯公告全文检索（近 180 天，标题规则分级）"
ORG_BASE = "http://static.cninfo.com.cn/"
LOOKBACK_DAYS = 180
PAGE_SIZE = 30
MAX_PAGES = 12
TZ = timezone(timedelta(hours=8))
# 与 stock-component/screening.py 同一套标题规则，避免两处结论不一致。
RISK_TERMS = ("立案调查", "立案告知书", "财务造假", "终止上市", "强制退市", "债务违约",
              "无法表示意见", "否定意见", "破产重整", "重大违法")
WATCH_TERMS = ("诉讼", "仲裁", "监管问询", "重大风险", "重大亏损", "业绩预亏", "业绩下修",
               "股权质押", "商誉减值", "资产减值", "持续经营", "审计意见", "冻结")
MITIGATION_TERMS = ("不涉及", "不存在", "风险解除", "撤销退市风险", "撤回", "已结案")
TAG = re.compile(r"<[^>]+>")


def valid_date(value):
    if not isinstance(value, str):
        return None
    text = value.strip()[:10]
    try:
        return date.fromisoformat(text).isoformat() if len(text) == 10 else None
    except ValueError:
        return None


def classify(title: str):
    level = "major" if any(word in title for word in RISK_TERMS) else "watch" if any(word in title for word in WATCH_TERMS) else None
    if level == "major" and any(word in title for word in MITIGATION_TERMS):
        level = "watch"
    return level


def headers():
    return {"User-Agent": "Mozilla/5.0", "Referer": "http://www.cninfo.com.cn/"}


def load_org_map():
    request = Request(STOCK_LIST_URL, headers=headers())
    with urlopen(request, timeout=20) as reply:
        payload = json.loads(reply.read(3_000_000))
    items = payload.get("stockList") if isinstance(payload, dict) else payload
    mapping = {}
    for item in items or []:
        if isinstance(item, dict) and item.get("code") and item.get("orgId"):
            mapping[str(item["code"])] = str(item["orgId"])
    return mapping


def search_org(code: str):
    request = Request(SEARCH_URL, data=urlencode({"keyWord": code, "maxNum": 10}).encode(), headers=headers())
    with urlopen(request, timeout=12) as reply:
        payload = json.loads(reply.read(200_000))
    for item in payload if isinstance(payload, list) else ():
        if isinstance(item, dict) and item.get("code") == code and item.get("orgId"):
            return str(item["orgId"])
    return None


def fetch_page(code: str, org_id: str, page: int, start: str, end: str):
    form = {
        "pageNum": page, "pageSize": PAGE_SIZE, "column": "szse", "tabName": "fulltext",
        "plate": "", "stock": f"{code},{org_id}", "searchkey": "", "secDate": "",
        "tdate": "", "type": "", "trade": "", "seDate": f"{start}~{end}",
        "sortName": "", "sortType": "", "isHLtitle": "false",
    }
    request = Request(QUERY_URL, data=urlencode(form).encode(), headers={
        **headers(), "Content-Type": "application/x-www-form-urlencoded; charset=UTF-8",
        "X-Requested-With": "XMLHttpRequest",
    })
    with urlopen(request, timeout=15) as reply:
        payload = json.loads(reply.read(3_000_000))
    items = payload.get("announcements")
    total = payload.get("totalAnnouncement")
    if items is None:
        items = []
    if not isinstance(items, list) or not isinstance(total, int) or total < 0:
        raise ValueError("公告查询返回格式无效")
    return items, total


def fetch_notices(code: str, org_id: str, start: str, end: str, attempts: int = 4):
    last_error = None
    backoff = (2, 6, 15, 30)
    for attempt in range(attempts):
        try:
            findings = {}
            total = None
            scanned = 0
            complete = True
            page = 1
            while page <= MAX_PAGES:
                items, total = fetch_page(code, org_id, page, start, end)
                scanned += len(items)
                for item in items:
                    if not isinstance(item, dict):
                        continue
                    stamp_ms = item.get("announcementTime")
                    try:
                        stamp = datetime.fromtimestamp(int(stamp_ms) / 1000, TZ).date().isoformat()
                    except (TypeError, ValueError, OverflowError, OSError):
                        continue
                    if not (start <= stamp <= end):
                        continue
                    if item.get("secCode") != code:
                        continue
                    title = TAG.sub("", item.get("announcementTitle") or "").strip()
                    adj = item.get("adjunctUrl") or ""
                    if not title or not adj:
                        continue
                    level = classify(title)
                    if level is None:
                        continue
                    findings[adj] = {
                        "date": stamp,
                        "title": title[:180],
                        "level": level,
                        "art": adj,
                        "link": ORG_BASE + adj.lstrip("/"),
                    }
                if page * PAGE_SIZE >= total:
                    break
                if page == MAX_PAGES:
                    complete = False
                page += 1
            ordered = sorted(findings.values(), key=lambda item: (item["level"] == "major", item["date"]), reverse=True)
            return {
                "from": start, "to": end, "total": total or 0, "scanned": scanned,
                "complete": complete, "fetchedAt": datetime.now().strftime("%Y-%m-%d %H:%M:%S"),
                "counts": {
                    "major": sum(1 for item in ordered if item["level"] == "major"),
                    "watch": sum(1 for item in ordered if item["level"] == "watch"),
                },
                "findings": ordered[:60],
            }
        except Exception as error:  # noqa: BLE001 - 网络与格式异常统一重试
            last_error = error
            text = str(error)
            limited = any(mark in text for mark in ("429", "403", "567", "timed out", "remote end", "Connection reset"))
            time.sleep(backoff[min(attempt, len(backoff) - 1)] if limited else 0.8 * (attempt + 2))
    raise RuntimeError(str(last_error))


def fetch_page_em(code: str, page: int, start: str, end: str):
    params = {
        "sr": -1, "page_size": 100, "page_index": page, "ann_type": "A",
        "client_source": "web", "f_node": "0", "s_node": "0",
        "stock_list": code, "begin_time": start, "end_time": end,
    }
    request = Request(EM_NOTICE_URL + "?" + urlencode(params), headers={"User-Agent": "Mozilla/5.0", "Referer": "https://data.eastmoney.com/"})
    with urlopen(request, timeout=15) as reply:
        payload = json.loads(reply.read(3_000_000))
    data = payload.get("data") or {}
    items = data.get("list")
    total = data.get("total_hits")
    if not isinstance(items, list) or not isinstance(total, int) or total < 0:
        raise ValueError("公告目录返回格式无效")
    return items, total


def fetch_notices_em(code: str, start: str, end: str, attempts: int = 5):
    last_error = None
    backoff = (3, 8, 20, 45, 60)
    for attempt in range(attempts):
        try:
            findings = {}
            total = None
            scanned = 0
            complete = True
            for page in range(1, MAX_PAGES + 1):
                items, total = fetch_page_em(code, page, start, end)
                scanned += len(items)
                for item in items:
                    stamp = valid_date(item.get("notice_date"))
                    title = (item.get("title_ch") or item.get("title") or "").strip()
                    art = item.get("art_code") or ""
                    codes = item.get("codes") or []
                    if not stamp or not (start <= stamp <= end) or not title or not art:
                        continue
                    if not any(isinstance(entry, dict) and entry.get("stock_code") == code for entry in codes):
                        continue
                    level = classify(title)
                    if level is None:
                        continue
                    findings[art] = {
                        "date": stamp, "title": title[:180], "level": level, "art": art,
                        "link": f"https://data.eastmoney.com/notices/detail/{code}/{art}.html",
                    }
                if page * 100 >= total:
                    break
                if page == MAX_PAGES:
                    complete = False
            ordered = sorted(findings.values(), key=lambda item: (item["level"] == "major", item["date"]), reverse=True)
            return {
                "from": start, "to": end, "total": total or 0, "scanned": scanned,
                "complete": complete, "fetchedAt": datetime.now().strftime("%Y-%m-%d %H:%M:%S"),
                "counts": {
                    "major": sum(1 for item in ordered if item["level"] == "major"),
                    "watch": sum(1 for item in ordered if item["level"] == "watch"),
                },
                "findings": ordered[:60],
            }
        except Exception as error:  # noqa: BLE001
            last_error = error
            text = str(error)
            limited = any(mark in text for mark in ("567", "429", "403", "timed out", "remote end", "Connection reset"))
            time.sleep(backoff[min(attempt, len(backoff) - 1)] if limited else 0.8 * (attempt + 2))
    raise RuntimeError(str(last_error))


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
    parser.add_argument("--threads", type=int, default=2)
    parser.add_argument("--source", choices=("eastmoney", "cninfo"), default="eastmoney")
    parser.add_argument("--limit", type=int, default=0)
    parser.add_argument("--retry-failed", action="store_true")
    parser.add_argument("--delay", type=float, default=0.45)
    args = parser.parse_args()
    source = EM_SOURCE if args.source == "eastmoney" else CN_SOURCE
    root = Path(args.root)
    db_path = root / "market-library" / "daily.sqlite3"
    if not db_path.is_file():
        raise SystemExit(f"找不到行情库: {db_path}")
    output = root / "v2-notices.json"
    codes, session = load_universe(db_path)
    end_day = date.fromisoformat(session) if session else date.today()
    end = end_day.isoformat()
    start = (end_day - timedelta(days=LOOKBACK_DAYS)).isoformat()
    org_map = load_org_map() if args.source == "cninfo" else {}
    print(f"universe={len(codes)} session={session} window={start}~{end} source={args.source} org_ids={len(org_map)}", flush=True)

    existing = {}
    if output.is_file():
        try:
            data = json.loads(output.read_text(encoding="utf-8"))
            if data.get("source") == source:
                existing = data.get("codes", {})
        except (OSError, ValueError):
            existing = {}
    ok_codes = {code for code, item in existing.items() if isinstance(item, dict) and "findings" in item and item.get("from") == start}
    failed = [code for code, item in existing.items() if isinstance(item, dict) and "error" in item]
    if args.retry_failed:
        todo = [code for code in codes if code in set(failed)]
    else:
        todo = [code for code in codes if code not in ok_codes]
    if args.limit:
        todo = todo[: args.limit]
    print(f"resume: done={len(ok_codes)} failed={len(failed)} todo={len(todo)}", flush=True)

    lock = threading.Lock()
    entries = {}
    for code in codes:
        if code in ok_codes:
            entries[code] = existing[code]

    def work(code):
        if args.delay:
            time.sleep(args.delay)
        if args.source == "eastmoney":
            return code, fetch_notices_em(code, start, end)
        org_id = org_map.get(code) or search_org(code)
        if not org_id:
            raise RuntimeError("未找到巨潮 orgId")
        return code, fetch_notices(code, org_id, start, end)

    def save():
        payload = {
            "builtAt": datetime.now().strftime("%Y-%m-%d %H:%M:%S"),
            "source": source,
            "session": session, "from": start, "to": end,
            "rule": {"major": list(RISK_TERMS), "watch": list(WATCH_TERMS), "mitigation": list(MITIGATION_TERMS)},
            "count": len(codes), "codes": entries,
        }
        atomic_write(output, payload)

    counter = {"done": 0, "ok": 0, "error": 0}
    started = time.time()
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
                        print(f"progress {done}/{len(todo)} ok={counter['ok']} error={counter['error']} rate={rate:.1f}/s etl={elapsed:.0f}s", flush=True)
    save()
    total_ok = sum(1 for item in entries.values() if isinstance(item, dict) and item.get("error") is None)
    total_err = sum(1 for item in entries.values() if isinstance(item, dict) and item.get("error") is not None)
    print(f"done: ok={total_ok} error={total_err} file={output} size={output.stat().st_size}", flush=True)


if __name__ == "__main__":
    main()
