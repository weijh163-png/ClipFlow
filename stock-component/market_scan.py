"""Local A-share daily-bar library and first-pass price screening."""

from concurrent.futures import ThreadPoolExecutor
from datetime import date, datetime, time, timedelta, timezone
from contextlib import closing
from io import BytesIO
from itertools import zip_longest
import json
import hashlib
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
INDEX_VERSION = "market-index-v1"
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
    db.execute("""CREATE TABLE IF NOT EXISTS daily_archive(
        code TEXT PRIMARY KEY,through TEXT NOT NULL,tail TEXT NOT NULL,digest TEXT NOT NULL,
        payload BLOB NOT NULL,exhausted INTEGER NOT NULL)""")
    db.execute("""CREATE TABLE IF NOT EXISTS odds_close(
                  code TEXT PRIMARY KEY, session TEXT, signature TEXT, facts TEXT NOT NULL)""")
    db.execute("""CREATE TABLE IF NOT EXISTS market_rank(
                  scope TEXT, net REAL, code TEXT, payload TEXT NOT NULL,
                  PRIMARY KEY(scope,net DESC,code)) WITHOUT ROWID""")
    for action in ("INSERT", "UPDATE", "DELETE"):
        db.execute(f"""CREATE TRIGGER IF NOT EXISTS market_rank_bars_{action.lower()}
                       AFTER {action} ON bars BEGIN
                           DELETE FROM meta WHERE key IN ('market_rank_market','market_rank_decline');
                       END""")
        row = "OLD" if action == "DELETE" else "NEW"
        db.execute(f"""CREATE TRIGGER IF NOT EXISTS market_rank_meta_{action.lower()}
                       AFTER {action} ON meta WHEN {row}.key IN ('latest_session','market_rosters','decline_reference') BEGIN
                           DELETE FROM meta WHERE key IN ('market_rank_market','market_rank_decline');
                       END""")
        db.execute(f"""CREATE TRIGGER IF NOT EXISTS market_odds_bars_{action.lower()}
                       AFTER {action} ON bars BEGIN
                           DELETE FROM odds_close WHERE code={row}.code;
                           DELETE FROM meta WHERE key IN ('market_odds_input','market_odds_generation');
                       END""")
        db.execute(f"""CREATE TRIGGER IF NOT EXISTS market_odds_meta_{action.lower()}
                       AFTER {action} ON meta WHEN {row}.key IN ('latest_session','market_rosters') BEGIN
                           DELETE FROM meta WHERE key IN ('market_odds_input','market_odds_generation');
                       END""")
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
        # The exchange has served both a JSON object and a JSONP array.
        parsed = json.loads(body[body.index(b"{"):body.rindex(b"}")+1])
        for item in parsed["content"]:
            code = item.get("xxzqdm") or item.get("zqdm")
            name = item.get("xxzqjc") or item.get("zqjc")
            if not code or not name:
                raise ValueError("北交所证券字段无法核对")
            rows.append((code,name))
        if page+1 >= int(parsed["totalPages"]):
            if parsed.get("totalElements") and len({code for code,_ in rows})!=int(parsed["totalElements"]):
                raise ValueError("北交所证券条数不符")
            return rows
        clock.sleep(.28)
    raise ValueError("北交所证券名录分页未返回完整")


def get_rosters(db, bundled, refresh_day=None, pool=None):
    stored = meta_get(db, ROSTER_SLOT, {})
    rosters = {}
    def due(market):
        return refresh_day is not None and (market not in stored or
            (date.fromisoformat(refresh_day)-date.fromisoformat(stored[market]["date"])).days >= 1)
    # Only the independent HTTP requests overlap. SQLite remains on its owning thread.
    jobs = {market: pool.submit(official_shares,market) for market in EXCHANGES if pool and due(market)}
    for market in EXCHANGES:
        fallback = [[code,name] for code,name in bundled if market_for(code) == market]
        last = stored.get(market) or {"date": "2026-12-06", "source": "软件内置的交易所名录", "rows": fallback}
        if due(market):
            try:
                records = jobs[market].result() if market in jobs else official_shares(market)
                listed = {str(code):str(name).strip() for code,name in records
                          if market_for(str(code)) == market and str(name).strip()}
                if not max(1, len(fallback)*.90) <= len(listed) <= 4000:
                    raise ValueError("名录数量不完整")
                last = {"date": refresh_day, "source": "交易所证券名录", "rows": sorted(listed.items())}
                stored[market] = last
                with db:
                    meta_set(db, ROSTER_SLOT, stored)
            except (OSError, ValueError, TypeError, KeyError, IndexError, AttributeError, StopIteration, ElementTree.ParseError, BadZipFile):
                last = {**last, "cached": True}
        rosters[market] = last
    return rosters


class DailySource:
    def __init__(self):
        self.rate = Lock()
        self.next_request = 0.0

    def read(self, market, code, limit, through, adjust="qfq", *, start=""):
        with self.rate:
            now = clock.monotonic()
            slot = max(now, self.next_request)
            self.next_request = slot+.20
        clock.sleep(max(0, slot-clock.monotonic()))
        symbol = market+code
        data = json.loads(download(KLINE_URL, {"param": f"{symbol},day,{start},{through},{limit},{adjust}"},
                                   maximum=1024*1024))
        stock = (data.get("data") or {}).get(symbol) or {}
        candles = (stock.get("qfqday") if adjust else None) or stock.get("day") or []
        bars = {}
        for item in candles:
            if not isinstance(item,list) or len(item) < 6:
                continue
            day, *values = item[:6]
            if not isinstance(day,str) or not re.fullmatch(r"(?:199\d|20\d\d)-\d\d-\d\d", day) or day > through:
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


def join_daily(older,newer):
    """Keep an older prefix only if every overlapping OHLC matches on the same basis."""
    if not older or not newer or older[-1]["time"] < newer[0]["time"]:
        return None
    overlap = [bar for bar in older if bar["time"]>=newer[0]["time"]]
    if len(overlap)<3 or len(overlap)>len(newer):
        return None
    if any(a[key]!=b[key] for a,b in zip(overlap,newer) for key in ("time","open","high","low","close")):
        return None
    return older[:-len(overlap)]+newer


def store_archive(db,code,tail,bars,exhausted):
    blob=zlib.compress(wire_json(bars).encode("utf-8"),1)
    db.execute("INSERT OR REPLACE INTO daily_archive VALUES(?,?,?,?,?,?)",
               (code,bars[-1]["time"],tail,hashlib.sha256(blob).hexdigest(),blob,int(exhausted)))
    meta_set(db,"history_revision",str(clock.time_ns()))


def archived(db,code,tail):
    row=db.execute("SELECT digest,payload,exhausted FROM daily_archive WHERE code=? AND tail=?",
                   (code,tail)).fetchone()
    if row and hashlib.sha256(row[1]).hexdigest()==row[0]:
        try:
            return unpack(row[1]),bool(row[2])
        except (ValueError,zlib.error):
            pass
    return [],False


def extend_archive(db,code,previous,fresh,blob,previous_bars=None):
    if not previous:
        return
    older,ended=archived(db,code,hashlib.sha256(previous).hexdigest())
    if not older:
        try:
            older=previous_bars if previous_bars is not None else unpack(previous)
        except (ValueError,zlib.error):
            return
    merged=join_daily(older,fresh)
    if merged and (len(merged)>len(fresh) or ended):
        store_archive(db,code,hashlib.sha256(blob).hexdigest(),merged,ended)


def archive_library(db,source,publish):
    session=meta_get(db,SESSION_SLOT)
    if not session:
        raise ValueError("请先更新市场日线")
    codes=[row[0] for row in db.execute("SELECT code FROM bars WHERE through=? ORDER BY code",(session,))
           if market_for(row[0])]
    total=len(codes)
    completed=failed=added=streak=0
    # Breadth first. Each committed page is usable if the download is interrupted.
    while codes:
        pending=[]
        for code in codes:
            tail_blob=db.execute("SELECT payload FROM bars WHERE code=? AND through=?",(code,session)).fetchone()[0]
            tail=hashlib.sha256(tail_blob).hexdigest()
            try:
                previous,ended=archived(db,code,tail)
                previous=previous or unpack(tail_blob)
                if ended:
                    completed+=1
                    continue
                end=previous[min(4,len(previous)-1)]["time"]
                # A bounded date range avoids providers silently returning only recent bars.
                start = (date.fromisoformat(end) - timedelta(days=720)).isoformat()
                page = source.read(market_for(code), code, 600, end, start=start)
                merged = join_daily(page, previous)
                if not merged or page[-1]["time"] != end or len(merged) == len(previous):
                    # Require another overlapping response before marking history exhausted.
                    fallback = source.read(market_for(code), code, 600, end)
                    alternate = join_daily(fallback, previous)
                    if not alternate or fallback[-1]["time"] != end:
                        raise ValueError("历史页面与本地复权口径未对齐")
                    if len(alternate) == len(previous) and not merged:
                        raise ValueError("历史页无法确认最早交易日")
                    merged = alternate
                new_count=len(merged)-len(previous)
                exhausted=new_count==0
                with db:
                    store_archive(db,code,tail,merged,exhausted)
                added+=new_count
                if exhausted:
                    completed+=1
                else:
                    pending.append(code)
                streak=0
            except (OSError,ValueError,KeyError,TypeError,IndexError,AttributeError,zlib.error):
                failed+=1
                streak+=1
            publish("market_progress",stage="扩充历史日线 · 新增 "+str(added)+" 根",completed=completed,
                    total=total,downloaded=completed,failed=failed,session=session)
            if streak>=24:
                return {"added":added,"failed":total-completed,"completed":completed}
        codes=pending
    return {"added":added,"failed":failed,"completed":completed}


def cached_series(code, observed):
    """Read completed bars only. A missing optional validation table is normal on upgrade."""
    if not LIBRARY.is_file() or not market_for(code):
        return {}
    result = {}
    try:
        with closing(sqlite3.connect(LIBRARY.resolve().as_uri()+"?mode=ro",uri=True,timeout=.4)) as db:
            session = meta_get(db,SESSION_SLOT)
            if not session or not 0 <= (last_completed_date(observed)-date.fromisoformat(session)).days <= 7:
                return {}
            def add(key, bars, adjustment):
                if not bars or bars[-1]["time"][:10]!=session:
                    return
                if not all(0<b["low"]<=min(b["open"],b["close"])<=max(b["open"],b["close"])<=b["high"]
                           and b["volume"]>=0 for b in bars):
                    return
                result[key]={"source":"本地行情库 · 腾讯证券","adjust":adjustment,
                             "volume_unit":"股" if code.startswith(("688","689")) else "手","bars":bars}
            daily = db.execute("SELECT payload FROM bars WHERE code=? AND through=?",(code,session)).fetchone()
            if daily:
                add("day",unpack(daily[0]),"前复权")
            entry = db.execute("SELECT payload FROM buy_inputs WHERE code=? AND session=?",(code,session)).fetchone()
            if entry:
                facts=unpack(entry[0])
                for key, field in (("rawDay","raw"),("m15","m15"),("m60","m60")):
                    add(key,facts.get(field),"不复权")
    except (sqlite3.Error,OSError,KeyError,TypeError,ValueError,IndexError,zlib.error):
        pass
    return result


def refresh_bars(source, market, code, session, previous, adjust="qfq"):
    if previous and len(previous) >= MIN_BARS and (date.fromisoformat(session)-date.fromisoformat(previous[-1]["time"])).days <= 16:
        recent = source.read(market,code,24,session,adjust)
        if not recent or recent[-1]["time"] != session:
            return []
        known = {bar["time"]:bar for bar in previous}
        overlap = [bar for bar in recent if bar["time"] in known]
        if len(overlap)>=3 and all(all(bar[key] == known[bar["time"]][key] for key in ("open","close","high","low")) for bar in overlap):
            known.update((bar["time"],bar) for bar in recent)
            return [known[key] for key in sorted(known)][-HISTORY_LENGTH:]
    return source.read(market,code,HISTORY_LENGTH,session,adjust)


def update_buy_inputs(request, publish, minute_reader, financial_reader):
    """Only requested by the explicit market refresh. Each symbol is independently resumable."""
    with closing(open_library()) as db:
        session = meta_get(db, SESSION_SLOT)
        if not session or session != request["session"]:
            raise ValueError("交易日已变化，请重新更新行情")
        db.execute("""CREATE TABLE IF NOT EXISTS buy_inputs(
            code TEXT PRIMARY KEY, session TEXT NOT NULL, payload BLOB NOT NULL)""")
        db.execute("""CREATE TABLE IF NOT EXISTS buy_limits(
            code TEXT, session TEXT, down REAL, up REAL, PRIMARY KEY(code,session))""")
        source = DailySource()
        candidates = set(request["candidates"])
        codes = sorted(candidates | set(request["tracking"]))
        index = []
        if candidates:
            try:
                index = source.read("sh", "000001", 24, session, "")
            except (OSError, ValueError, TypeError, AttributeError):
                pass
        market_return = (index[-1]["close"]/index[-21]["close"]-1
                         if len(index)>=21 and index[-1]["time"]==session else None)
        done = failed = 0
        def progress():
            publish("market_progress", stage="买点验证资料", session=session, completed=done+failed,
                    total=len(codes), downloaded=done, failed=failed)
        progress()
        for offset in range(0,len(codes),BATCH_SIZE):
            batch = codes[offset:offset+BATCH_SIZE]
            try:
                quotes = screening.batch_quotes([market_for(c)+c for c in batch if market_for(c)])
            except Exception:
                quotes = {}
            for code in batch:
                market = market_for(code)
                old = db.execute("SELECT session,payload FROM buy_inputs WHERE code=?", (code,)).fetchone()
                try:
                    previous = unpack(old[1]) if old else {}
                except (ValueError, zlib.error):
                    previous = {}
                same = old and old[0]==session
                data = previous if same else {}
                quote = quotes.get((market or "")+code) or {}
                timestamp = quote.get("provider_time") or ""
                valid_quote = (timestamp[:10]==session and timestamp[11:16]>="15:00"
                               and quote.get("is_stale") is False)
                try:
                    raw = data.get("raw") or refresh_bars(source,market,code,session,previous.get("raw",[]),"")
                    if not raw or raw[-1]["time"]!=session:
                        raise ValueError("缺收盘行情")
                    data["raw"] = raw
                    if valid_quote and abs(quote["price"]-raw[-1]["close"])<0.005:
                        data["quote"] = quote
                        low, high = quote.get("limit_down"), quote.get("limit_up")
                        if low and high and 0<low<=raw[-1]["low"]<=raw[-1]["high"]<=high:
                            with db:
                                db.execute("INSERT OR REPLACE INTO buy_limits VALUES (?,?,?,?)",(code,session,low,high))
                    if code in candidates:
                        if market_return is not None:
                            data["market"] = market_return
                        for period in ("m60","m15"):
                            if not data.get(period):
                                try:
                                    bars = minute_reader(code,market,period)
                                    if bars and bars[-1]["time"][:10]==session and bars[-1]["time"][11:16]>="15:00":
                                        data[period] = bars
                                except Exception:
                                    pass
                        if data.get("quote"):
                            financial_reader(code, data, session)
                    if ("quote" not in data or code in candidates and not all(
                            data.get(field) is not None for field in ("industry","market","m60","m15"))):
                        failed += 1
                    else:
                        done += 1
                except Exception:
                    failed += 1
                if data.get("raw"):
                    with db:
                        db.execute("INSERT OR REPLACE INTO buy_inputs VALUES (?,?,?)",
                                   (code,session,zlib.compress(wire_json(data).encode("utf-8"),1)))
                progress()
        publish("report",data={"downloaded":done,"failed":failed,"session":session})


def odds_input(code, name, market, bars, session):
    # Use the same price fields as the individual stock's local wave scenario.
    price = bars[-1]["close"]
    phase = screening.decline(bars, price, windows=(120,), current_date=session).get("high120")
    recovery = [{"share":fraction,"price":phase["low"]+fraction*(phase["price"]-phase["low"])}
                for fraction in (.25,.50,.75)] if phase else []
    snapshot = {"observed": session}
    value = {"sameBasis":True,"history":{"bars":bars},"priceTime":session}
    screen = {"price":price,"technical":screening.technical(bars,atr_only=True),"recovery":recovery}
    plan = screening.rule_plan(screen,snapshot,value,PERIOD,{},DAYS).get("base",{}).get("fields",{})
    target,downside,stop = (plan.get(key,{}).get("value") for key in ("target","downside","stop"))
    if target is None or downside is None or not 0 < downside < price < target:
        return None
    risk = stop if stop is not None and downside <= stop < target else downside
    net = ((target-price)/price-COST)/((price-downside)/price+COST)
    return {"code":code,"name":name,"market":market.upper(),"price":price,"target":target,"downside":downside,
            "stop":risk,"net":net,"date":session,"targetBasis":plan["target"]["evidence"],
            "downsideBasis":plan["downside"]["evidence"]}


def scan_one(code, name, market, bars, minimum, session):
    row = odds_input(code,name,market,bars,session)
    return qualify(row, minimum)


def qualify(row, minimum):
    if row is None:
        return None, False
    ceiling = buy_ceiling(row["target"],row["downside"],minimum)
    if row["net"] <= minimum+1e-9 or not row["stop"] < row["price"] <= ceiling < row["target"]:
        return None, True
    return {**row,"ceiling":ceiling}, True


def close_facts(code, name, market, bars, session):
    return close_inputs(code, name, market, bars, session)[0]


def close_inputs(code, name, market, bars, session):
    """One price plan serves both the legacy ranking and the three local screens."""
    if not bars or bars[-1]["time"] != session or not all(b["close"]>0 and math.isfinite(b["close"]) for b in bars):
        return {"error":"failed"}, None
    if bars[-1]["volume"]<=0:
        return {"error":"zeroVolume"}, None
    price = bars[-1]["close"]
    facts = {"last":price}
    for window in (3, 5, 10, 30, 120, 250):
        if len(bars)>=window:
            high = max(b["close"] for b in bars[-window:])
            facts[str(window)] = 1-price/high
    if len(bars)>=11:
        facts["base"] = bars[-11]["time"]
        facts["decline"] = 1-price/bars[-11]["close"]
    if len(bars)<MIN_BARS:
        return {**facts,"error":"shortHistory"}, None
    row = odds_input(code,name,market,bars,session)
    if not row or not math.isfinite(row["net"]):
        return {**facts,"error":"invalidPlan"}, None
    # Keep the original price anchors when the user changes the ratio threshold.
    return {**facts,"net":row["net"],"target":row["target"],"downside":row["downside"],
            "stop":row["stop"],"cost":COST}, row


def odds_signature(roster_version):
    return f"close-odds-v3:{PRICE_RULE}:{PERIOD}:{DAYS}:{COST}:qfq:{roster_version}"


def read_odds_reference(db, rosters, session, roster_version):
    signature = odds_signature(roster_version)
    existing = meta_get(db, "market_odds_input")
    if existing and existing["session"] == session and existing["signature"] == signature and not existing["excluded"]["failed"]:
        return existing
    rows = []
    totals = {}
    counts = {"missing":0,"stale":0,"zeroVolume":0,"invalidPlan":0,"shortHistory":0,"failed":0}
    for market, entry in rosters.items():
        roster = {code:name for code,name in entry["rows"] if market_for(code)==market}
        totals[market.upper()]={"total":len(roster),"received":0,"date":entry["date"],"official":entry["source"]=="交易所证券名录"}
        for offset,(code,name) in enumerate(roster.items()):
            if offset and offset % 192 == 0:
                # One MARKET_WORKER owns writes. Checkpoint reusable inputs only;
                # the generation and the final distribution are published separately.
                db.commit()
                db.execute("BEGIN IMMEDIATE")
            cached = db.execute("SELECT facts FROM odds_close WHERE code=? AND session=? AND signature=?",
                                (code,session,signature)).fetchone()
            try:
                if cached:
                    facts = json.loads(cached[0])
                else:
                    stored = db.execute("SELECT through,payload FROM bars WHERE code=?",(code,)).fetchone()
                    if not stored or not session:
                        counts["missing"]+=1
                        continue
                    if stored[0]!=session:
                        counts["stale"]+=1
                        continue
                    facts = close_facts(code,name,market,unpack(stored[1]),session)
                    if facts.get("error")!="failed":
                        db.execute("INSERT OR REPLACE INTO odds_close VALUES (?,?,?,?)",(code,session,signature,wire_json(facts)))
                totals[market.upper()]["received"]+=1
                if "error" in facts:
                    counts[facts["error"]]+=1
                else:
                    # A round-trippable float string avoids an intermediate JSON parser
                    # merging distinct multiples at a strict boundary.
                    rows.append({"code":code,"market":market.upper(),"name":name,"price":facts["last"],"net":repr(facts["net"])})
            except (ValueError, TypeError, KeyError, ArithmeticError, zlib.error):
                counts["failed"]+=1
    result = {"session":session,"signature":signature,"rows":rows,"coverage":totals,"excluded":counts,
              "total":sum(row["total"] for row in totals.values())}
    meta_set(db,"market_odds_input",result)
    meta_set(db,"market_odds_generation",str(clock.time_ns()))
    return result


def buy_ceiling(target, downside, minimum):
    return math.floor(((downside+(target-downside)/(1+minimum))/(1+COST))*100)/100


def read_result(db, rosters, minimum, scope="market", odds_version=None):
    signature = odds_signature(odds_version) if odds_version and scope == "market" else None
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
        if signature:
            facts, plan = close_inputs(code,name,market,bars,session)
            if facts.get("error") != "failed":
                db.execute("INSERT OR REPLACE INTO odds_close VALUES (?,?,?,?)",
                           (code,session,signature,wire_json(facts)))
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
        result, usable = qualify(plan,minimum) if signature else scan_one(code,name,market,bars,minimum,session)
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
        if mode=="archive":
            publish("report",data=archive_library(db,DailySource(),publish))
            return
        if mode == "reference":
            rosters = get_rosters(db,bundled)
            with db:
                db.execute("BEGIN IMMEDIATE")
                read_odds_reference(db,rosters,meta_get(db,SESSION_SLOT),request.get("odds_version"))
            publish("report",data={"reference":True})
            return
        if mode == "saved":
            previous = meta_get(db, report_key)
            publish("report", data=previous if previous and previous.get("minimum") == minimum else None)
            return
        observed = datetime.now(TZ)
        rosters = get_rosters(db,bundled) if mode != "update" else None
        update = None
        if mode == "update":
            source = DailySource()
            cutoff = last_completed_date(observed)
            with ThreadPoolExecutor(max_workers=4) as pool:
                lookup = pool.submit(source.read,"sh","600000",16,cutoff.isoformat())
                rosters = get_rosters(db,bundled,observed.date().isoformat(),pool)
                try:
                    reference = lookup.result()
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
                        if last_session != session:
                            meta_set(db,SESSION_SLOT,session)
                        meta_set(db,"odds_session_check",{"through":cutoff.isoformat(),"session":session})
                        if len(reference) >= 11:
                            meta_set(db,DECLINE_SLOT,{"session":session,"date":reference[-11]["time"]})
                    update = update_library(db,source,rosters,session,publish)
        roster_version = request.get("market_roster_version")
        with db:
            db.execute("BEGIN IMMEDIATE")
            key = "market_rank_" + scope
            indexed = meta_get(db, key) if roster_version else None
            if not indexed or indexed["version"] != INDEX_VERSION or indexed["roster"] != roster_version:
                envelope = read_result(db,rosters,0,scope,request.get("odds_version"))
                rows = envelope.pop("rows")
                if roster_version:
                    db.execute("DELETE FROM market_rank WHERE scope=?",(scope,))
                    db.executemany("INSERT INTO market_rank VALUES (?,?,?,?)",
                                   ((scope,row["net"],row["code"],wire_json(row)) for row in rows))
                    meta_set(db,key,{"version":INDEX_VERSION,"roster":roster_version,"report":envelope})
            else:
                envelope = indexed["report"]
                rows = [json.loads(row[0]) for row in db.execute(
                    "SELECT payload FROM market_rank WHERE scope=? AND net>? ORDER BY net DESC, code",
                    (scope,minimum+1e-9))]
            candidates = []
            for row in rows:
                if row["net"] <= minimum+1e-9:
                    break
                ceiling = buy_ceiling(row["target"],row["downside"],minimum)
                if row["stop"] < row["price"] <= ceiling < row["target"]:
                    candidates.append({**row,"ceiling":ceiling})
            result = {**envelope,"minimum":minimum,"rows":candidates,"qualified":len(candidates),
                      "createdAt":datetime.now(TZ).isoformat(timespec="seconds"),
                      "seconds":round(clock.monotonic()-start,2),"update":update}
            meta_set(db,report_key,result)
        # Publish input while the worker and library are already open. If interrupted,
        # the next reference request uses the same versioned, resumable path.
        if mode == "update" and request.get("odds_version") and envelope.get("session"):
            try:
                with db:
                    db.execute("BEGIN IMMEDIATE")
                    read_odds_reference(db,rosters,meta_get(db,SESSION_SLOT),request["odds_version"])
            except (sqlite3.Error, ValueError, KeyError, TypeError, ArithmeticError):
                # The separate reference command retries and reports persistent errors.
                pass
        publish("report",data=result)


def update_library(db, source, rosters, session, publish):
    stored = dict(db.execute("SELECT code,through FROM bars"))
    by_market = [[(market,code) for code,_ in entry["rows"]] for market,entry in rosters.items()]
    items = [item for group in zip_longest(*by_market) for item in group if item is not None]
    pending = [(market,code) for market,code in items if stored.get(code)!=session]
    downloaded = failed = streak = 0
    baseline = len(items)-len(pending)
    publish("market_progress",completed=baseline,total=len(items),downloaded=0,failed=0,session=session)
    # Keep the existing six-worker and rate limits. A slow last request no longer
    # prevents the next batch from starting. Consume in order for stable checkpoints.
    with ThreadPoolExecutor(max_workers=6) as pool:
        work = {}
        def schedule(i):
            market,code = pending[i]
            row = db.execute("SELECT payload FROM bars WHERE code=?",(code,)).fetchone()
            try:
                old = unpack(row[0]) if row else []
            except (ValueError,zlib.error):
                old = []
            work[i] = (code,row,old,pool.submit(refresh_bars,source,market,code,session,old))

        ahead = BATCH_SIZE//2
        for i in range(min(ahead,len(pending))):
            schedule(i)
        for offset in range(0,len(pending),BATCH_SIZE):
            end = min(offset+BATCH_SIZE,len(pending))
            with db:
                for i in range(offset,end):
                    if i not in work:
                        schedule(i)
                    code,previous,old,job = work.pop(i)
                    # Never send speculative requests beyond the 72-failure checkpoint.
                    if i+ahead < len(pending) and (i+ahead < end or streak + end-i < 72):
                        schedule(i+ahead)
                    try:
                        bars = job.result()
                    except (OSError,ValueError,TypeError,AttributeError):
                        bars = []
                    if bars and bars[-1]["time"] == session:
                        blob = zlib.compress(wire_json(bars).encode("utf-8"),1)
                        extend_archive(db,code,previous[0] if previous else None,bars,blob,old)
                        db.execute("INSERT OR REPLACE INTO bars(code,through,payload) VALUES (?,?,?)",(code,session,blob))
                        downloaded += 1
                        streak = 0
                    else:
                        failed += 1
                        streak += 1
            publish("market_progress",completed=baseline+end,total=len(items),
                    downloaded=downloaded,failed=failed,session=session)
            if streak >= 72:
                return {"warning":"行情源连续未返回有效数据，已保留进度，可稍后继续。","downloaded":downloaded,"failed":failed}
    return {"downloaded":downloaded,"failed":failed}
