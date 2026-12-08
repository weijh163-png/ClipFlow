"""Local A-share daily-bar library and first-pass price screening."""

from concurrent.futures import ThreadPoolExecutor
from datetime import date, datetime, time, timedelta, timezone
from contextlib import closing
from io import BytesIO
from itertools import zip_longest
import json
import math
from pathlib import Path
import re
import sqlite3
from threading import Lock
import time as clock
from urllib.parse import urlencode
from urllib.request import Request, urlopen
from xml.etree import ElementTree
from zipfile import BadZipFile, ZipFile
import zlib

import stock_screening as screening

TZ = timezone(timedelta(hours=8))
HISTORY_LENGTH = 260
MIN_BARS = 26
PERIOD = "swingTrade"
DAYS = 20
COST = .002
SOURCE = "腾讯证券前复权日线"
KLINE_URL = "https://web.ifzq.gtimg.cn/appstock/app/newfqkline/get"
LIBRARY = Path("market-library") / "daily.sqlite3"
REPORT_SLOT = "latest_report"
ROSTER_SLOT = "market_rosters"
SESSION_SLOT = "latest_session"
DECLINE_SLOT = "decline_reference"
BATCH_SIZE = 24
PRICE_RULE = "wave-20d-neutral-v1"
EXCHANGES = {"sh": r"60[0135]\d{3}|68[89]\d{3}", "sz": r"00[0123]\d{3}|30[01]\d{3}", "bj": r"92\d{4}"}


def market_for(code):
    return next((key for key, pattern in EXCHANGES.items() if re.fullmatch(pattern, code)), None)


def wire_json(value):
    return json.dumps(value, ensure_ascii=False, allow_nan=False, separators=(",", ":"))


def open_library():
    LIBRARY.parent.mkdir(parents=True, exist_ok=True)
    db = sqlite3.connect(LIBRARY, timeout=5)
    db.execute("PRAGMA journal_mode=WAL")
    db.execute("""CREATE TABLE IF NOT EXISTS bars(
                  code TEXT PRIMARY KEY, through TEXT NOT NULL, payload BLOB NOT NULL)""")
    db.execute("CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL)")
    return db


def meta_get(db, key, fallback=None):
    row = db.execute("SELECT value FROM meta WHERE key=?", (key,)).fetchone()
    return json.loads(row[0]) if row else fallback


def meta_set(db, key, value):
    db.execute("INSERT OR REPLACE INTO meta(key,value) VALUES (?,?)", (key, wire_json(value)))


def download(url, params, *, referer=None, form=False, maximum=4*1024*1024):
    query = urlencode(params)
    headers = {"User-Agent": "Mozilla/5.0", "Accept-Encoding": "identity"}
    if referer:
        headers["Referer"] = referer
    request = Request(url if form else f"{url}?{query}", data=query.encode() if form else None, headers=headers)
    with urlopen(request, timeout=7) as reply:
        body = reply.read(maximum+1)
    if len(body) > maximum:
        raise ValueError("行情响应超出读取上限")
    return body


def official_shares(market):
    if market == "sh":
        rows = []
        for board in ("1", "8"):
            result = json.loads(download("https://query.sse.com.cn/sseQuery/commonQuery.do", {
                "STOCK_TYPE": board, "sqlId": "COMMON_SSE_CP_GPJCTPZ_GPLB_GP_L", "type": "inParams",
                "COMPANY_STATUS": "2,4,5,7,8", "isPagination": "true", "pageHelp.pageSize": "10000",
                "pageHelp.beginPage": "1", "pageHelp.pageNo": "1", "pageHelp.endPage": "1",
                "REG_PROVINCE": "", "CSRC_CODE": "", "STOCK_CODE": "",
            }, referer="https://www.sse.com.cn/assortment/stock/list/share/"))["result"]
            rows.extend((item["A_STOCK_CODE"], item["SEC_NAME_CN"]) for item in result)
        return rows
    if market == "sz":
        raw = download("https://www.szse.cn/api/report/ShowReport",
                       {"SHOWTYPE": "xlsx", "CATALOGID": "1110", "TABKEY": "tab1"},
                       referer="https://www.szse.cn/market/product/stock/list/index.html")
        # The exchange workbook may use inline strings or shared strings.
        with ZipFile(BytesIO(raw)) as archive:
            uri = "{http://schemas.openxmlformats.org/spreadsheetml/2006/main}"
            shared = []
            if "xl/sharedStrings.xml" in archive.namelist():
                if archive.getinfo("xl/sharedStrings.xml").file_size > 12*1024*1024:
                    raise ValueError("证券名录过大")
                shared = ["".join(node.itertext()).strip()
                          for node in ElementTree.fromstring(archive.read("xl/sharedStrings.xml"))]
            if archive.getinfo("xl/worksheets/sheet1.xml").file_size > 12*1024*1024:
                raise ValueError("证券名录过大")
            sheet = ElementTree.fromstring(archive.read("xl/worksheets/sheet1.xml"))
        records = []
        for row in sheet.iter(uri+"row"):
            cells = {}
            for cell in row:
                field = re.sub(r"\d+$", "", cell.get("r", ""))
                value = cell.findtext(uri+"v")
                if cell.get("t") == "s" and value is not None:
                    value = shared[int(value)]
                cells[field] = value if value is not None else "".join(cell.itertext()).strip()
            records.append(cells)
        heading = records[0]
        code = next(key for key, value in heading.items() if value == "A股代码")
        name = next(key for key, value in heading.items() if value == "A股简称")
        return [(row[code].zfill(6), row[name]) for row in records[1:] if row.get(code) and row.get(name)]
    rows = []
    for page in range(80):
        body = download("https://www.bse.cn/nqxxController/nqxxCnzq.do", {
            "page": str(page), "typejb": "T", "xxfcbj[]": "2", "xxzqdm": "", "sortfield": "xxzqdm", "sorttype": "asc",
        }, referer="https://www.bse.cn/nq/listedcompany.html", form=True)
        parsed = json.loads(body[body.index(b"["):body.rindex(b"]")+1])[0]
        rows.extend((item["xxzqdm"], item["xxzqjc"]) for item in parsed["content"])
        if page+1 >= int(parsed["totalPages"]):
            return rows
        clock.sleep(.28)
    raise ValueError("北交所证券名录分页未返回完整")


def get_rosters(db, bundled, refresh_day=None):
    stored = meta_get(db, ROSTER_SLOT, {})
    rosters = {}
    for market in EXCHANGES:
        fallback = [[code,name] for code,name in bundled if market_for(code) == market]
        last = stored.get(market) or {"date": "2026-12-06", "source": "软件内置的交易所名录", "rows": fallback}
        if refresh_day is not None and (market not in stored or
                (date.fromisoformat(refresh_day) - date.fromisoformat(last["date"])).days >= 7):
            try:
                listed = {str(code):str(name).strip() for code,name in official_shares(market)
                          if market_for(str(code)) == market and str(name).strip()}
                if not max(1, len(fallback)*.90) <= len(listed) <= 4000:
                    raise ValueError("名录数量不完整")
                last = {"date": refresh_day, "source": "交易所证券名录", "rows": sorted(listed.items())}
                stored[market] = last
                with db:
                    meta_set(db, ROSTER_SLOT, stored)
            except (OSError, ValueError, TypeError, KeyError, IndexError, StopIteration, ElementTree.ParseError, BadZipFile):
                last = {**last, "cached": True}
        rosters[market] = last
    return rosters


class DailySource:
    def __init__(self):
        self.rate = Lock()
        self.next_request = 0.0

    def read(self, market, code, limit, through, adjust="qfq"):
        with self.rate:
            now = clock.monotonic()
            slot = max(now, self.next_request)
            self.next_request = slot+.20
        clock.sleep(max(0, slot-clock.monotonic()))
        symbol = market+code
        data = json.loads(download(KLINE_URL, {"param": f"{symbol},day,,{through},{limit},{adjust}"},
                                   maximum=1024*1024))
        stock = (data.get("data") or {}).get(symbol) or {}
        candles = (stock.get("qfqday") if adjust else None) or stock.get("day") or []
        bars = {}
        for item in candles:
            if not isinstance(item,list) or len(item) < 6:
                continue
            day, *values = item[:6]
            if not isinstance(day,str) or not re.fullmatch(r"20\d\d-\d\d-\d\d", day) or day > through:
                continue
            try:
                date.fromisoformat(day)
                opening, close, high, low, volume = map(float,values)
                if not all(map(math.isfinite, (opening,close,high,low,volume))) or not 0 < low <= min(opening,close) <= max(opening,close) <= high or volume < 0:
                    continue
            except (ValueError,TypeError):
                continue
            bars[day] = {"time":day,"open":opening,"close":close,"high":high,"low":low,"volume":volume}
        return [bars[key] for key in sorted(bars)][-limit:]


def last_completed_date(observed):
    return observed.date() if observed.time() >= time(15,10) else observed.date()-timedelta(days=1)


def unpack(blob):
    return json.loads(zlib.decompress(blob)) if blob else []


def refresh_bars(source, market, code, session, previous):
    if previous and len(previous) >= MIN_BARS and (date.fromisoformat(session)-date.fromisoformat(previous[-1]["time"])).days <= 16:
        recent = source.read(market,code,24,session)
        if not recent or recent[-1]["time"] != session:
            return []
        known = {bar["time"]:bar for bar in previous}
        overlap = [bar for bar in recent if bar["time"] in known]
        if len(overlap)>=3 and all(all(bar[key] == known[bar["time"]][key] for key in ("open","close","high","low")) for bar in overlap):
            known.update((bar["time"],bar) for bar in recent)
            return [known[key] for key in sorted(known)][-HISTORY_LENGTH:]
    return source.read(market,code,HISTORY_LENGTH,session)


def scan_one(code, name, market, bars, minimum, session):
    # Use the same price fields as the individual stock's local wave scenario.
    price = bars[-1]["close"]
    phase = screening.decline(bars, price, windows=(120,), current_date=session).get("high120")
    recovery = [{"share":fraction,"price":phase["low"]+fraction*(phase["price"]-phase["low"])}
                for fraction in (.25,.50,.75)] if phase else []
    snapshot = {"observed": session}
    value = {"sameBasis":True,"history":{"bars":bars},"priceTime":session}
    screen = {"price":price,"technical":screening.technical(bars),"recovery":recovery}
    plan = screening.rule_plan(screen,snapshot,value,PERIOD,{},DAYS).get("base",{}).get("fields",{})
    target,downside,stop = (plan.get(key,{}).get("value") for key in ("target","downside","stop"))
    if target is None or downside is None or not 0 < downside < price < target:
        return None, False
    risk = stop if stop is not None and downside <= stop < target else downside
    net = ((target-price)/price-COST)/((price-downside)/price+COST)
    ceiling = math.floor(((downside+(target-downside)/(1+minimum))/(1+COST))*100)/100
    if net <= minimum+1e-9 or not risk < price <= ceiling < target:
        return None, True
    return {"code":code,"name":name,"market":market.upper(),"price":price,"target":target,"downside":downside,
            "stop":risk,"net":net,"ceiling":ceiling,"date":session,"targetBasis":plan["target"]["evidence"],
            "downsideBasis":plan["downside"]["evidence"]}, True


def read_result(db, rosters, minimum, scope="market"):
    session = meta_get(db, SESSION_SLOT)
    anchor = meta_get(db, DECLINE_SLOT) if scope == "decline" else None
    comparison_day = anchor["date"] if anchor and anchor["session"] == session else None
    if scope == "decline" and session and not comparison_day:
        row = db.execute("SELECT payload FROM bars WHERE code='600000' AND through=?", (session,)).fetchone()
        reference = unpack(row[0]) if row else []
        if len(reference) >= 11:
            comparison_day = reference[-11]["time"]
    coverage = {market.upper():{"total":len(entry["rows"]),"cached":0,"current":0,"rosterDate":entry["date"]}
                for market, entry in rosters.items()}
    roster = {code:(market,name) for market,entry in rosters.items() for code,name in entry["rows"]}
    candidates = []
    cached = current = scored = risk_marked = scope_count = measured = 0
    for code, through, payload in db.execute("SELECT code,through,payload FROM bars"):
        if code not in roster:
            continue
        market,name = roster[code]
        coverage[market.upper()]["cached"] += 1
        cached += 1
        if through != session:
            continue
        coverage[market.upper()]["current"] += 1
        current += 1
        bars = unpack(payload)
        if not bars or bars[-1]["volume"] <= 0:
            continue
        drawdown = None
        if scope == "decline":
            prior = next((bar for bar in reversed(bars) if bar["time"] == comparison_day), None)
            if not prior:
                continue
            measured += 1
            drawdown = 1 - bars[-1]["close"]/prior["close"]
            if drawdown <= .30+1e-9:
                continue
        scope_count += 1
        if screening.risk_state({"name": name}, {}, {})[0] == "major":
            risk_marked += 1
            continue
        if len(bars) < MIN_BARS:
            continue
        result, usable = scan_one(code,name,market,bars,minimum,session)
        scored += int(usable)
        if result is not None:
            if drawdown is not None:
                result["decline10"] = drawdown
            candidates.append(result)
    candidates.sort(key=lambda row:(-row["net"],row["code"]))
    return {"session":session,"total":len(roster),"cached":cached,"current":current,"scored":scored,
            "scope":scope,"comparisonDay":comparison_day,"scopeCount":scope_count,"declineMeasured":measured,
            "riskMarked":risk_marked,"qualified":len(candidates),"coverage":coverage,"minimum":minimum,
            "rows":candidates,"rule":PRICE_RULE,"source":SOURCE,"createdAt":datetime.now(TZ).isoformat(timespec="seconds")}


def run(request, publish):
    start = clock.monotonic()
    mode = request["market"]
    minimum = request["minimum"]
    scope = request.get("market_scope", "market")
    report_key = REPORT_SLOT if scope == "market" else REPORT_SLOT+"_decline10"
    bundled = [line.split("\t", 1) for line in request["market_roster"].splitlines() if "\t" in line]
    with closing(open_library()) as db:
        if mode == "saved":
            previous = meta_get(db, report_key)
            publish("report", data=previous if previous and previous.get("minimum") == minimum else None)
            return
        observed = datetime.now(TZ)
        rosters = get_rosters(db,bundled,observed.date().isoformat() if mode == "update" else None)
        update = None
        if mode == "update":
            source = DailySource()
            cutoff = last_completed_date(observed)
            try:
                reference = source.read("sh","600000",16,cutoff.isoformat())
            except (ValueError,OSError,TypeError):
                reference = []
            if not reference or (observed.date()-date.fromisoformat(reference[-1]["time"])).days > 10:
                update = {"warning":"暂无可核对的最新交易日，已按库内行情扫描。","downloaded":0,"failed":0}
            else:
                session = reference[-1]["time"]
                last_session = meta_get(db,SESSION_SLOT)
                if last_session and session < last_session:
                    update = {"warning":"行情源返回的交易日早于本地库，已使用本地日期。","downloaded":0,"failed":0}
                else:
                    with db:
                        meta_set(db,SESSION_SLOT,session)
                        if len(reference) >= 11:
                            meta_set(db,DECLINE_SLOT,{"session":session,"date":reference[-11]["time"]})
                    update = update_library(db,source,rosters,session,publish)
        result = read_result(db,rosters,minimum,scope)
        result["seconds"] = round(clock.monotonic()-start,2)
        result["update"] = update
        with db:
            meta_set(db,report_key,result)
        publish("report",data=result)


def update_library(db, source, rosters, session, publish):
    stored = dict(db.execute("SELECT code,through FROM bars"))
    by_market = [[(market,code) for code,_ in entry["rows"]] for market,entry in rosters.items()]
    items = [item for group in zip_longest(*by_market) for item in group if item is not None]
    pending = [(market,code) for market,code in items if stored.get(code)!=session]
    downloaded = failed = streak = 0
    baseline = len(items)-len(pending)
    publish("market_progress",completed=baseline,total=len(items),downloaded=0,failed=0,session=session)
    with ThreadPoolExecutor(max_workers=6) as pool:
        for offset in range(0,len(pending),BATCH_SIZE):
            batch = pending[offset:offset+BATCH_SIZE]
            work = []
            for market,code in batch:
                row = db.execute("SELECT payload FROM bars WHERE code=?",(code,)).fetchone()
                old = unpack(row[0]) if row else []
                work.append((code,pool.submit(refresh_bars,source,market,code,session,old)))
            with db:
                for code,job in work:
                    try:
                        bars = job.result()
                    except (OSError,ValueError,TypeError,AttributeError):
                        bars = []
                    if bars and bars[-1]["time"] == session:
                        blob = zlib.compress(wire_json(bars).encode("utf-8"),1)
                        db.execute("INSERT OR REPLACE INTO bars(code,through,payload) VALUES (?,?,?)",(code,session,blob))
                        downloaded += 1
                        streak = 0
                    else:
                        failed += 1
                        streak += 1
            publish("market_progress",completed=baseline+offset+len(batch),total=len(items),
                    downloaded=downloaded,failed=failed,session=session)
            if streak >= 72:
                return {"warning":"行情源连续未返回有效数据，已保留进度，可稍后继续。","downloaded":downloaded,"failed":failed}
    return {"downloaded":downloaded,"failed":failed}
