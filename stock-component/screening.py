"""Local A-share screening, dated source caches and descriptive event statistics."""

from bisect import bisect_left, bisect_right
from concurrent.futures import ThreadPoolExecutor
from datetime import date, datetime, timedelta, time as wall_time
import json
import math
from pathlib import Path
import re
from statistics import median, mean
import time
from urllib.parse import urlencode
from urllib.request import Request, urlopen
from uuid import uuid4

MARKET_RULE = "price-discipline-3.0"
VALUATION_URL = "https://datacenter-web.eastmoney.com/api/data/v1/get"
NOTICE_URL = "https://np-anotice-stock.eastmoney.com/api/security/ann"
DATA_FIELDS = {"pe": "PE_TTM", "pb": "PB_MRQ", "ps": "PS_TTM", "price": "CLOSE_PRICE", "cap": "TOTAL_MARKET_CAP"}
HORIZONS = (5, 10, 20, 60, 120, 250)
RISK_TERMS = ("立案调查", "立案告知书", "财务造假", "终止上市", "强制退市", "债务违约",
              "无法表示意见", "否定意见", "破产重整", "重大违法")
WATCH_TERMS = ("诉讼", "仲裁", "监管问询", "重大风险", "重大亏损", "业绩预亏", "业绩下修",
               "股权质押", "商誉减值", "资产减值", "持续经营", "审计意见", "冻结")


def mainland_symbol(symbol):
    return (isinstance(symbol, str)
            and re.fullmatch(r"(?:SH(?:60[0135]|68[89])|SZ(?:00[0-3]|30[01]))[0-9]{3}", symbol.upper()))


def market_hot_ranks():
    request = Request(
        "https://emappdata.eastmoney.com/stockrank/getAllCurrentList",
        data=json.dumps({"appId":"appId01", "globalId":"786e4c21-70dc-435a-93bb-38",
                         "marketType":"", "pageNo":1, "pageSize":100}).encode(),
        headers={"Content-Type":"application/json", "User-Agent":"Mozilla/5.0",
                 "Referer":"https://guba.eastmoney.com/rank/"},
    )
    with urlopen(request, timeout=10) as reply:
        body = json.loads(reply.read(256_000))
    data = body.get("data") if isinstance(body, dict) else None
    if not isinstance(data, list):
        raise ValueError("人气榜未返回排名列表")
    ranks = {}
    for item in data:
        if not isinstance(item, dict):
            continue
        symbol, rank = item.get("sc"), item.get("rk")
        if type(rank) is int and rank > 0 and mainland_symbol(symbol):
            code = symbol[2:]
            ranks[code] = min(rank, ranks.get(code, rank))
    if not ranks:
        raise ValueError("人气榜没有沪深普通 A 股")
    return dict(sorted(ranks.items(), key=lambda item: item[1])[:20])


def sina_market_data(url, params):
    request = Request(url+"?"+urlencode(params), headers={"User-Agent":"Mozilla/5.0",
                      "Referer":"https://vip.stock.finance.sina.com.cn/"})
    with urlopen(request, timeout=8) as reply:
        return reply.read(1_000_000).decode("gb18030")


def sector_leaders():
    text = sina_market_data("https://money.finance.sina.com.cn/q/view/newFLJK.php", {"param":"industry"})
    raw = json.loads(text.partition("=")[2].strip().rstrip(";"))
    boards = []
    for key, record in raw.items() if isinstance(raw, dict) else ():
        fields = record.split(",") if isinstance(record, str) else []
        if len(fields) >= 8 and fields[0] == key and re.fullmatch(r"hangye_[A-Z0-9]+", key):
            amount, pct = positive(fields[7]), number(fields[5])
            if amount and pct is not None and fields[1]:
                boards.append((key, fields[1], amount, pct))
    if not boards:
        raise ValueError("行业板块排行没有有效行情")
    hot = sorted(boards, key=lambda board: -board[2])[:3]
    falling = sorted((board for board in boards if board[3] < 0), key=lambda board: board[3])[:3]
    warnings = [] if falling else ["新浪行业榜本轮没有下跌板块。"]

    def leaders(board, limit):
        payload = json.loads(sina_market_data(
            "https://vip.stock.finance.sina.com.cn/quotes_service/api/json_v2.php/Market_Center.getHQNodeData",
            {"node":board, "page":1, "num":20, "sort":"amount", "asc":0},
        ))
        amounts = {}
        for item in payload if isinstance(payload, list) else ():
            if isinstance(item, dict) and mainland_symbol(item.get("symbol")):
                amount = positive(item.get("amount"))
                if amount and positive(item.get("trade")):
                    code = item["symbol"][2:]
                    amounts[code] = max(amounts.get(code, 0), amount)
        if not amounts:
            raise ValueError("没有可核对的沪深成分股成交额")
        return sorted(amounts, key=lambda code: -amounts[code])[:limit]

    sources = {}
    groups = [(board, "hotBoards", 3) for board in hot] + [(board, "fallingBoards", 5) for board in falling]
    with ThreadPoolExecutor(max_workers=4) as pool:
        keys = {board[0] for board, _, _ in groups}
        jobs = {key: pool.submit(leaders, key, 5) for key in keys}
        for (key, name, _, _), group, limit in groups:
            try:
                codes = jobs[key].result()[:limit]
            except (OSError, ValueError):
                warnings.append(f"{name}成分股暂未取得。")
                continue
            for rank, code in enumerate(codes, 1):
                sources.setdefault(code, {}).setdefault(group, []).append({"name":name, "rank":rank})
    return sources, list(dict.fromkeys(warnings))


def batch_quotes(symbols):
    symbols = [item for item in symbols if re.fullmatch(r"(sh|sz|bj)[0-9]{6}",item)]
    if not symbols:
        return {}
    request = Request("https://qt.gtimg.cn/q="+",".join(symbols),headers={"User-Agent":"Mozilla/5.0"})
    with urlopen(request,timeout=5) as reply:
        raw = reply.read(512000).decode("gb18030")
    result = {}
    indexes = {"price":3,"last_close":4,"open":5,"high":33,"low":34,"amount_wan":37,
               "turnover_pct":38,"pe_ttm":39,"float_mcap_yi":44,"mcap_yi":45,
               "pb":46,"limit_up":47,"limit_down":48}
    for item in raw.split(";"):
        match = re.fullmatch(r'v_((?:sh|sz|bj)[0-9]{6})="([^"]*)"',item.strip())
        if not match or match[1] not in symbols:
            continue
        fields = match[2].split("~")
        if len(fields) <= 48 or fields[2]!=match[1][2:] or not fields[1]:
            continue
        quote = {key:number(fields[index]) for key,index in indexes.items()}
        if not positive(quote["price"]):
            continue
        quote["name"] = fields[1]
        quote["is_stale"] = quote["amount_wan"] == 0 and quote["price"] == quote["last_close"]
        if quote["is_stale"]:
            quote["stale_reason"] = "成交额为零且最新价等于昨收，报价待核实"
        try:
            quote["provider_time"] = datetime.strptime(fields[30],"%Y%m%d%H%M%S").isoformat(sep=" ")
        except ValueError:
            pass
        if positive(quote["last_close"]):
            quote["change_pct"] = 100*(quote["price"]/quote["last_close"]-1)
        result[match[1]]=quote
    return result


def recent_quote(quote, observed):
    try:
        stamp = datetime.fromisoformat(quote["provider_time"]).replace(tzinfo=observed.tzinfo)
        session = wall_time(9,30)<=stamp.time()<=wall_time(11,30) or wall_time(13)<=stamp.time()<=wall_time(15)
        if session and observed.weekday()<5 and quote["is_stale"] is False and positive(quote["price"]) and (
            timedelta(0)<=observed-stamp<=timedelta(minutes=3)
        ):
            return {"close":quote["price"],"time":quote["provider_time"]}
    except (KeyError, ValueError, TypeError):
        pass
    return None


def number(value):
    try:
        result = float(value)
        if not isinstance(value, bool) and math.isfinite(result):
            return result
    except (ValueError, TypeError, OverflowError):
        pass
    return None


def positive(value):
    value = number(value)
    return value if value is not None and value > 0 else None


def valid_date(value):
    text = str(value or "")[:10]
    try:
        day = date.fromisoformat(text)
        return day.isoformat() if len(text) == 10 else None
    except ValueError:
        return None


def cache_file(group, code):
    return Path("cache") / "screen-v2" / group / f"{code}.json"


def cached(path):
    try:
        value = json.loads(path.read_text(encoding="utf-8"))
        return value if isinstance(value, dict) else {}
    except (OSError, ValueError):
        return {}


def save(path, data):
    staged = path.with_name(f"{path.name}.{uuid4().hex}.tmp")
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        staged.write_text(json.dumps(data, ensure_ascii=False, allow_nan=False, separators=(",",":")), encoding="utf-8")
        staged.replace(path)
    except (OSError, ValueError):
        pass
    finally:
        try:
            staged.unlink(missing_ok=True)
        except OSError:
            pass


def valuation(astock, code, day):
    path = cache_file("valuation", code)
    old = cached(path)
    today = day.isoformat()
    floor = (day - timedelta(days=3660)).isoformat()
    existing = {row["date"]: row for row in old.get("rows", []) if row["date"] >= floor}
    if (old.get("day") == today and time.time() - old.get("fetched", 0) < 14400 and existing
            and not (day.weekday()<5 and time.localtime().tm_hour>=15 and max(existing)<today)):
        return old
    # Recheck recent observations so revisions and delayed rows replace their prior values.
    start = floor if not existing else max(floor, (date.fromisoformat(max(existing)) - timedelta(days=21)).isoformat())
    primary = {"reportName": "RPT_VALUEANALYSIS_DET", "columns": "SECURITY_CODE,TRADE_DATE," + ",".join(DATA_FIELDS.values()),
               "sortColumns":"TRADE_DATE", "sortTypes":"-1", "source":"WEB", "client":"WEB", "pageSize":"5000",
               "filter":f'(SECURITY_CODE="{code}")(TRADE_DATE>=\'{start}\')(TRADE_DATE<=\'{today}\')'}
    rows = {}
    try:
        for page in (1, 2):
            response = astock._em_get(VALUATION_URL, params={**primary, "pageNumber":page}, timeout=(3,5))
            response.raise_for_status()
            payload = response.json()
            result = payload.get("result") or {}
            records = result.get("data")
            pages = int(result.get("pages") or 0)
            if not isinstance(records, list) or not records or pages > 2:
                raise ValueError("估值日报覆盖不足")
            for record in records:
                stamp = valid_date(record.get("TRADE_DATE"))
                if record.get("SECURITY_CODE") != code or not stamp or not start <= stamp <= today:
                    raise ValueError("估值日报日期或股票代码无效")
                rows[stamp] = {"date":stamp, **{key:number(record.get(field)) for key,field in DATA_FIELDS.items()}}
            if page >= pages:
                break
        existing.update(rows)
        updated = {"day":today, "fetched":time.time(), "source":"东方财富逐日估值日报",
                   "rows":[existing[key] for key in sorted(existing)], "stale":False}
        save(path, updated)
        return updated
    except (OSError, ValueError, TypeError, AttributeError):
        return {**old, "stale":True, "issue":"最新逐日估值暂不可用", "rows":old.get("rows",[])}


def announcements(astock, code, day):
    path = cache_file("notices", code)
    prior = cached(path)
    today = day.isoformat()
    start = (day - timedelta(days=180)).isoformat()
    if prior.get("to") == today and prior.get("complete") and not prior.get("stale") and time.time() - prior.get("fetched",0) < 1800:
        return prior
    seen = {}
    expected = None
    issue = None
    for page in (1,2,3):
        try:
            response = astock._em_get(NOTICE_URL, params={
                "sr":-1, "page_size":100, "page_index":page, "ann_type":"A", "client_source":"web",
                "f_node":"0", "s_node":"0", "stock_list":code, "begin_time":start, "end_time":today,
            }, timeout=(3,5))
            response.raise_for_status()
            data = (response.json().get("data") or {})
            items = data.get("list")
            total = data.get("total_hits")
            if not isinstance(items,list) or not isinstance(total,int) or total < 0:
                raise ValueError("公告目录格式无效")
            expected = total
            for item in items:
                stamp = valid_date(item.get("notice_date"))
                title = item.get("title_ch") or item.get("title") or ""
                art = item.get("art_code") or ""
                codes = item.get("codes") or []
                if not stamp or not start <= stamp <= today or not any(c.get("stock_code")==code for c in codes) or not re.fullmatch(r"[A-Za-z0-9_-]+",art) or not title:
                    issue = "部分公告日期或证券代码无法核对"
                    continue
                level = "major" if any(word in title for word in RISK_TERMS) else "watch" if any(word in title for word in WATCH_TERMS) else None
                if level == "major" and any(word in title for word in ("不涉及","不存在","风险解除","撤销退市风险","撤回","已结案")):
                    level = "watch"
                seen[art] = {"date":stamp,"title":title[:220],"level":level,
                             "link":f"https://data.eastmoney.com/notices/detail/{code}/{art}.html"}
            if page * 100 >= total:
                break
        except (OSError, ValueError, TypeError, AttributeError):
            issue = "最新公告查询未完成"
            break
    if not seen and issue and prior:
        return {**prior, "complete":False, "issue":issue, "stale":True}
    counts = {str(n):sum(post["date"] >= (day-timedelta(days=n)).isoformat() for post in seen.values()) for n in (30,90,180)}
    findings = sorted((post for post in seen.values() if post["level"]),
                      key=lambda post:(post["level"] == "major", post["date"]), reverse=True)[:24]
    complete = issue is None and expected is not None and len(seen) == expected
    updated = {"source":"东方财富个股公告目录 · 标题规则", "from":start, "to":today, "counts":counts,
               "findings":findings, "complete":complete, "fetched":time.time(),
               "issue":issue or ("页数或记录数不足，属部分覆盖" if not complete else None)}
    if complete:
        save(path,updated)
    return updated


def percentile(series, value):
    if not series or value is None:
        return None
    sequence = sorted(series)
    return (bisect_left(sequence,value-1e-8) + bisect_right(sequence,value+1e-8)) / (2*len(sequence))


def x_years(day, years):
    try:
        return day.replace(year=day.year-years)
    except ValueError:
        return day.replace(year=day.year-years,day=28)


def valuation_metrics(feed, quote, day):
    series = feed.get("rows", [])
    ending = series[-1] if series else {}
    stamp = ending.get("date")
    timely = bool(stamp and 0 <= (day - date.fromisoformat(stamp)).days <= 7 and not feed.get("stale"))
    quote_ok = quote.get("is_stale") is False and (quote.get("provider_time") or "")[:10] == day.isoformat()
    ratios = {"pe":quote.get("pe_ttm"),"pb":quote.get("pb"),"ps":None}
    result = {"source":"东方财富逐日估值日报", "date":stamp, "stale":not timely, "windows":{}}
    for metric, quote_value in ratios.items():
        quote_value = number(quote_value)
        result[metric] = positive(quote_value) if quote_ok and quote_value is not None else positive(ending.get(metric)) if timely else None
        same_quote = quote_ok and positive(quote_value) and positive(quote.get("price"))
        report_value = positive(ending.get(metric))
        report_price = positive(ending.get("price"))
        if same_quote:
            result[metric+"PerShare"] = quote["price"]/quote_value
        elif timely and report_value and report_price:
            result[metric+"PerShare"] = report_price/report_value
        if (quote_ok and quote_value is not None) or timely:
            value = quote_value if quote_ok and quote_value is not None else number(ending.get(metric))
            if metric == "pe":
                result["earning"] = value > 0 if value not in (0,None) else None
    result["cap"] = positive(ending.get("cap")) if timely else None
    result["quoteSource"] = "腾讯有效报价优先 · 东财最近有效日报候补" if quote_ok else "东方财富日线估值"
    for years in (3,5,10):
        cutoff = x_years(day, years).isoformat()
        window = [row for row in series if cutoff <= row["date"] < day.isoformat()]
        for metric in ratios:
            prices = [v for row in window if (v := positive(row.get(metric))) is not None]
            verified = bool(timely and len(prices) >= years*150 and series[0]["date"] <=
                            (date.fromisoformat(cutoff)+timedelta(days=14)).isoformat())
            result["windows"][f"{metric}{years}"] = {"percentile":percentile(prices,result[metric]) if timely else None,
                "median":median(prices) if prices else None, "count":len(prices), "complete":verified,
                "first":window[0]["date"] if window else None, "last":window[-1]["date"] if window else None}
    return result


def technical(bars, *, atr_only=False):
    if len(bars) < 26:
        return {}
    avg_up = avg_down = atr = 0
    fast = slow = bars[0]["close"]
    signal = 0
    for i, current in enumerate(bars[1:], 1):
        previous = bars[i-1]["close"]
        close = current["close"]
        tr = max(current["high"]-current["low"],abs(current["high"]-previous),abs(current["low"]-previous))
        if i <= 14:
            atr += tr/14
        else:
            atr = (13*atr+tr)/14
        if atr_only:
            continue
        delta = close - previous
        if i <= 14:
            avg_up += max(delta,0)/14
            avg_down += max(-delta,0)/14
        else:
            avg_up = (13*avg_up+max(delta,0))/14
            avg_down = (13*avg_down+max(-delta,0))/14
        fast += (close-fast)*2/13
        slow += (close-slow)*2/27
        signal += ((fast-slow)-signal)*2/10
    if atr_only:
        return {"atr":atr}
    close = bars[-1]["close"]
    avg = mean(row["close"] for row in bars[-20:])
    volume = [row["volume"] for row in bars[-61:-1] if row["volume"] > 0]
    prior_lows = [row["low"] for row in bars[-20:-5]]
    lows = [row["low"] for row in bars[-5:]]
    stable = min(lows) > min(prior_lows) and close >= mean(row["close"] for row in bars[-5:])
    return {"atr":atr,"rsi": 50 if not avg_up+avg_down else 100*avg_up/(avg_up+avg_down),
            "ma20":avg,"maDistance":close/avg-1,"macd":fast-slow,"signal":signal,
            "volumeRank":percentile(volume,bars[-1]["volume"]), "stabilizing":stable,
            "risingLows":min(lows)>min(prior_lows), "date":bars[-1]["time"]}


def decline(bars, current, windows=(120,250), current_date=None):
    if not positive(current) or not bars:
        return {}
    result = {}
    for span in windows:
        rows = bars[-span:]
        if len(rows) < span:
            continue
        index, high = max(enumerate(rows),key=lambda pair:pair[1]["high"])
        low = min([current]+[row["low"] for row in rows[index+1:]])
        result[f"high{span}"] = {"price":high["high"],"date":high["time"],"drawdown":1-current/high["high"],"low":low,
                                "days":len(rows)-index-1+int(bool(current_date and current_date > rows[-1]["time"])),
                                "stillLower":current <= min(row["low"] for row in rows[-21:-1]),
                                "speed":(1-current/high["high"])/max(1,len(rows)-index-1)}
    real_today = current_date and current_date > bars[-1]["time"]
    for span in (5,10,20,60):
        offset = span if real_today else span+1
        if len(bars) >= offset:
            result[f"decline{span}"] = 1-current/bars[-offset]["close"]
    down = 0
    for i in range(len(bars)-1,0,-1):
        if bars[i]["close"] >= bars[i-1]["close"]:
            break
        down += 1
    downs = [bars[i]["close"] < bars[i-1]["close"] for i in range(max(1,len(bars)-20),len(bars))]
    result.update(downDays=down, declineShare=sum(downs)/len(downs) if downs else None)
    return result


def oversold_events(bars, window, threshold):
    events = []
    active = False
    reset = 0
    for i in range(window-1,len(bars)):
        highest = max(row["high"] for row in bars[i+1-window:i+1])
        close = bars[i]["close"]
        drawdown = 1-close/highest
        if active:
            reset = reset+1 if drawdown < threshold*.8 else 0
            if reset >= 10:
                active = False
            continue
        if drawdown >= threshold:
            events.append((i,close,highest))
            active = True
            reset = 0
    def hit(sample, predicate):
        return next((i for i,row in enumerate(sample,1) if predicate(row)),None)
    rows = []
    for horizon in HORIZONS:
        completed = []
        for index, anchor, peak in events:
            sample = bars[index+1:index+1+horizon]
            if len(sample) != horizon:
                continue
            upper = max(row["high"] for row in sample)
            lower = min(row["low"] for row in sample)
            halfway = anchor+(peak-anchor)*.5
            completed.append((sample[-1]["close"]/anchor-1,upper/anchor-1,lower/anchor-1,
                              hit(sample,lambda row:row["high"] >= halfway),upper >= peak))
        count = len(completed)
        spread = [x[0] for x in completed]
        healed = [x[3] for x in completed if x[3] is not None]
        share = lambda predicate: sum(predicate(item) for item in completed)/count if count else None
        rows.append({"days":horizon,"count":count,"pending":len(events)-count,
                     "mean":mean(spread) if count else None,"median":median(spread) if count else None,
                     "up":share(lambda x:x[0]>0),"down":share(lambda x:x[0]<0),
                     "best":max((x[1] for x in completed),default=None),"worst":min((x[2] for x in completed),default=None),
                     "distribution":[sum(x<-.1 for x in spread),sum(-.1<=x<0 for x in spread),
                                     sum(0<=x<.1 for x in spread),sum(x>=.1 for x in spread)],
                     "bounce":[share(lambda x:x[1]>=l) for l in (.1,.2,.3)],
                     "continueDown":[share(lambda x:x[2]<=-l) for l in (.1,.2)],
                     "half":share(lambda x:x[3] is not None),"full":share(lambda x:x[4]),
                     "halfDays":median(healed) if healed else None})
    return {"events":len(events),"first":bars[events[0][0]]["time"] if events else None,
            "last":bars[events[-1][0]]["time"] if events else None,"window":window,"threshold":threshold,"rows":rows}


def benchmark_targets(metrics, price):
    if not positive(price):
        return {}
    result = {}
    for name in ("pe","pb"):
        per_share = positive(metrics.get(name+"PerShare"))
        history = metrics["windows"].get(f"{name}5",{})
        reasonable = positive(history.get("median")) if history.get("complete") else None
        if per_share and reasonable:
            target = per_share*reasonable
            result[name] = {"target":target,"perShare":per_share,"median":reasonable,
                            "margin":(target-price)/target}
    return result


def risk_state(snapshot, notices, val):
    name = str(snapshot.get("name") or "").upper()
    matched = notices.get("findings",[])
    if name.startswith(("*ST","ST","S*ST","SST")) or "退市" in name:
        return "major","证券简称存在风险警示或退市标记"
    if any(row["level"]=="major" for row in matched):
        return "major","公告标题涉及重大风险事项，需查阅正文及处理结果"
    if matched or val.get("earning") is False:
        return "watch","有待核查公告或估值显示近四季盈利为负"
    if notices.get("complete") and not notices.get("stale"):
        return "clear","已取个股公告目录内未命中已知重大风险关键词"
    return "unknown","公告标题覆盖不足，无法通过风险检查"


def rule_plan(screen, snapshot, value, period, preset, days):
    price = positive(screen.get("price"))
    if not price or not value.get("sameBasis"):
        return preset
    if period == "intraday":
        if not snapshot["live"]:
            return preset
        return preset
    history = value["history"]["bars"]
    atr = positive(screen.get("technical",{}).get("atr"))
    if atr is None:
        return preset
    length = max(15,min(120,days*4))
    bars = history[-length:]
    nearby = [
        (row["high"],f"{row['time']} 前复权日 K 高点（已与现价基准对齐）")
        for i,row in enumerate(bars[1:-1],1)
        if row["high"] >= max(bars[i-1]["high"],bars[i+1]["high"])
    ]
    nearby += [(row["price"],f"阶段低点起算，修复 {int(row['share']*100)}% 原跌幅") for row in screen.get("recovery",[]) if row["share"]<1]
    nearby += [(row["target"],f"供参考的历史 {metric.upper()} 中位数与现价隐含每股值")
               for metric,row in screen.get("repair",{}).items() if days >= 20]
    candidates = sorted((p, reason) for p,reason in nearby if price + atr*.5 < p)
    low = min(row["low"] for row in bars[-max(10,min(days,40)):])
    downside = min(low,price-1.5*atr)
    if not candidates or downside <= 0 or downside >= price:
        return preset
    first, proof = candidates[0]
    second = next(((p,reason) for p,reason in candidates if p>first+atr*.5),None)
    base = preset.get("base",{})
    fields = {k:v for k,v in base.get("fields",{}).items()
              if k not in ("entry","target","target2","downside","stop")}
    def add(key, val, evidence):
        fields[key]={"value":val,"reason":evidence,"evidence":evidence,"source":"本地规则估算 "+MARKET_RULE,
                     "asOf":value["priceTime"] or snapshot["observed"],"confidence":"未复核","estimationType":"规则估算",
                     "invalidationCondition":"价格突破压力、跌破支撑或盈利及风险证据改变时重新计算。"}
    add("entry",price,"此快照的价格基准")
    add("target",first,proof)
    if second:
        add("target2",*second)
    add("downside",downside,f"近段低点 {low:.2f} 与参考价减 1.5×ATR14 中较低者")
    stop = price-atr
    if downside < stop < price:
        add("stop",stop,"参考价减 1×ATR14 的执行预案，实际可能跳空")
    return {"base":{**base,"fields":fields,"source":"本地规则估算（未经 AI 复核）",
                    "trigger":"左侧先核对风险和估值；右侧待企稳或突破，按新价格重算。",
                    "invalidation":"跌破风控参考、估值中枢下修或出现重大风险时重评。"}}


def compute(snapshot, value, feed, notices, day, period, days, threshold=.30, peak_window=120, events=False):
    history = value.get("history") or {}
    bars = history.get("bars",[])
    current = positive(value.get("price")) if value.get("sameBasis") else None
    time_label = value.get("priceTime")
    old = cached(cache_file("summaries",snapshot["code"]))
    val = valuation_metrics(feed, snapshot["quote"], day)
    # Cross-sectional filters must never mix a live quote with a completed close.
    stamp = valid_date(val.get("date"))
    close_val = None
    if stamp and not val["stale"]:
        close_day = date.fromisoformat(stamp)
        close_val = valuation_metrics(feed, {}, close_day)
    moves = decline(bars,current,current_date=valid_date(time_label))
    phase = moves.get(f"high{peak_window}")
    cutoff = x_years(day,3).isoformat()
    closes = [row["close"] for row in bars if row["time"]>=cutoff]
    position = percentile(closes,current)
    complete = bool(len(closes)>=450 and (history.get("from") or "9999") <= (x_years(day,3)+timedelta(days=14)).isoformat())
    repairs = [{"share":fraction,"price":phase["low"]+fraction*(phase["price"]-phase["low"]),
                "upside":(phase["low"]+fraction*(phase["price"]-phase["low"]))/current-1}
               for fraction in (.25,.5,.75,1)] if phase and current else []
    risk, reason = risk_state(snapshot,notices,val)
    summary = {"code":snapshot["code"],"name":snapshot.get("name") or snapshot["code"],"price":value.get("price"),
               "time":time_label,"observed":snapshot["observed"],"period":period,
               "stale":not bool(current) or not time_label or snapshot["quote"].get("is_stale") is True
                       or (day-date.fromisoformat(time_label[:10])).days>7,
               "drawdowns":moves,"priceRank":position,"priceRankComplete":complete,"priceCount":len(closes),"peakWindow":peak_window,
               "valuation":val,"closeValuation":close_val,"technical":technical(bars),"recovery":repairs,"repair":benchmark_targets(val,current),
               "risk":risk,"riskReason":reason,"notices":notices,"version":MARKET_RULE}
    local = rule_plan(summary,snapshot,value,period,value["plans"],days)
    params = local.get("base",{}).get("fields",{})
    summary["pricePlan"] = {key:params[key]["value"] for key in ("target","downside","stop","cost")
                            if key in params and params[key].get("value") is not None}
    e,t,s = (positive(params.get(key,{}).get("value")) for key in ("entry","target","downside"))
    summary["basicRatio"] = (t-e)/(e-s) if e and t and s and s<e<t else None
    summary["limits"] = [{"multiple":k,"price":math.floor((s+(t-s)/(1+k))*100)/100}
                         for k in (1,1.5,2,3,5) if t and s and t>s and math.floor((s+(t-s)/(1+k))*100)/100>s]
    if events and len(bars)>=peak_window:
        summary["events"] = oversold_events(bars,peak_window,threshold)
    if old.get("code")==snapshot["code"] and old.get("fundamental"):
        # Quote refreshes do not refresh the annual report. Keep its original date.
        summary["fundamental"]=old["fundamental"]
    if summary["stale"] and old and not old.get("stale"):
        summary["previous"] = {"observed":old.get("observed"),"price":old.get("price")}
    save(cache_file("summaries",snapshot["code"]),summary)
    return summary, local
