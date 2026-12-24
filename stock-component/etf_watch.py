"""Public ETF tape and end-of-day units. All amounts in CNY, units in 万份."""
import concurrent.futures
import datetime as dt
import http.client
import json
import math
import os
from pathlib import Path
import sys
import tempfile
import urllib.request

CACHE = Path("cache/etf-watch-v1.json")
CN = dt.timezone(dt.timedelta(hours=8))
# group, underlying index, representative ETFs. No attribution to a holder.
BASKETS = [
    ("沪深300", "sh000300", "sh510300 sh510310 sh510330 sz159919"),
    ("上证50", "sh000016", "sh510050"),
    ("创业板指", "sz399006", "sz159915 sz159952"),
    ("科创50", "sh000688", "sh588000 sh588080"),
    ("中证500", "sh000905", "sh510500 sz159922 sh512500"),
    ("中证1000", "sh000852", "sh512100 sz159845 sh560010 sz159633"),
    ("上证指数", "sh000001", "sh510210"),
    ("科创100", "sh000698", "sh588220"),
    ("中证2000", "", "sz159531 sh563300"),
]
INDUSTRIES = [("证券", "sh512000"), ("银行", "sh512800"), ("半导体", "sh512480"),
              ("医药", "sh512010"), ("军工", "sh512660"), ("新能源车", "sh515030")]
GROUPS = [dict(name=n, index=i, codes=c.split(), industry=False) for n, i, c in BASKETS]
GROUPS += [dict(name=n, index="", codes=[c], industry=True) for n, c in INDUSTRIES]
FUNDS = [c for g in GROUPS for c in g["codes"]]
CALENDAR = "sh000300"
SYMBOLS = [CALENDAR] + FUNDS + [i for _, i, _ in BASKETS if i and i != CALENDAR]


def get_json(url, referrer):
    req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0", "Referer": referrer})
    with urllib.request.urlopen(req, timeout=5) as response:
        return json.loads(response.read(5_000_000).decode("utf-8-sig"))


def valid_time(t):
    return len(t) == 4 and t.isdigit() and t[2:] < "60" and (
        "0930" <= t <= "1130" or "1300" <= t <= "1500")


def parse_tape(data, code):
    days = {}
    for item in data["data"][code]["data"]:
        day = dt.datetime.strptime(item["date"], "%Y%m%d").date().isoformat()
        points = {}
        for row in item["data"]:
            fields = row.split()
            if len(fields) < 4 or not valid_time(fields[0]):
                continue
            price, amount = float(fields[1]), float(fields[3])
            if 0 < price < math.inf and 0 <= amount < math.inf:
                points[fields[0]] = [fields[0], price, amount]
        series = [points[t] for t in sorted(points)]
        if series and all(a[2] <= b[2] for a, b in zip(series, series[1:])):
            days[day] = series
    return days


def tape(code):
    return parse_tape(get_json("https://web.ifzq.gtimg.cn/appstock/app/day/query?code=" + code,
                               "https://gu.qq.com/"), code)


def share_rows(payload, days, sz_code=None):
    rows = payload[0]["data"] if sz_code else payload["result"]
    keys = ("fund_code", "size_date", "current_size") if sz_code else ("SEC_CODE", "STAT_DATE", "TOT_VOL")
    result = {}
    for row in rows:
        code = ("sz" if sz_code else "sh") + str(row.get(keys[0], "")).strip()
        day = row.get(keys[1])
        if day not in days or code not in FUNDS or (sz_code and code != sz_code):
            continue
        try:
            units = float(str(row[keys[2]]).replace(",", ""))
        except (KeyError, ValueError):
            continue
        if 0 < units < math.inf:
            result.setdefault(code, {})[day] = units
    return result


def sh_units(day):
    url = ("https://query.sse.com.cn/commonQuery.do?sqlId=COMMON_SSE_ZQPZ_ETFZL_XXPL_ETFGM_SEARCH_L"
           "&isPagination=false&STAT_DATE=" + day)
    return share_rows(get_json(url, "https://www.sse.com.cn/"), [day])


def sz_units(code, dates):
    url = ("https://www.szse.cn/api/report/ShowReport/data?SHOWTYPE=JSON&CATALOGID=scsj_fund_jjgm"
           f"&jjlb=ETF&txtDm={code[2:]}&txtStart={min(dates)}&txtEnd={max(dates)}")
    return share_rows(get_json(url, "https://www.szse.cn/"), dates, code)


def read_cache():
    try:
        state = json.loads(CACHE.read_text(encoding="utf-8"))
        if all(isinstance(state[k], dict) for k in ("series", "shares", "previous")):
            for days in state["series"].values():
                for rows in days.values():
                    if not rows or not all(valid_time(t) and 0 < p < math.inf and 0 <= a < math.inf
                                           for t, p, a in rows):
                        raise ValueError
            return state
    except (OSError, ValueError, KeyError, AttributeError, TypeError):
        pass
    return {"series": {}, "shares": {}, "previous": {}}


def save_cache(state):
    CACHE.parent.mkdir(parents=True, exist_ok=True)
    payload = json.dumps(state, separators=(",", ":"), allow_nan=False).encode()
    tmp = tempfile.NamedTemporaryFile(dir=CACHE.parent, delete=False)
    try:
        with tmp:
            tmp.write(payload)
        os.replace(tmp.name, CACHE)
    finally:
        Path(tmp.name).unlink(missing_ok=True)


def completed(jobs):
    for job in concurrent.futures.as_completed(jobs):
        try:
            yield jobs[job], job.result()
        except (OSError, ValueError, KeyError, IndexError, TypeError, AttributeError, http.client.HTTPException):
            continue


def collect_tapes(pool, today):
    responses = {}
    pending = SYMBOLS
    for attempt in range(2):
        for code, data in completed({pool.submit(tape, c): c for c in pending}):
            filtered = {d: rows for d, rows in data.items() if d <= today}
            if filtered:
                responses[code] = filtered
        if not responses or attempt:
            break
        # A single short retry for gaps, without doubling traffic on a network outage.
        newest = max(max(days) for days in responses.values())
        pending = [c for c in SYMBOLS if newest not in responses.get(c, {})]
        if not pending or len(pending) > 7:
            break
    return responses


def update(state, now, force=False):
    series, shares = state["series"], state["shares"]
    today = now.date().isoformat()
    received = set()
    with concurrent.futures.ThreadPoolExecutor(max_workers=7) as pool:
        for code, data in collect_tapes(pool, today).items():
            old = series.setdefault(code, {})
            for day, rows in data.items():
                if day not in old or rows[-1][0] >= old[day][-1][0]:
                    old[day] = rows
                    received.add((code, day))
            if code == CALENDAR:
                dates = sorted(data)
                state["previous"].update(zip(dates[1:], dates))
        dates = sorted(series.get(CALENDAR, {}))[-10:]
        if not dates:
            return "沪深300交易日历暂不可用，稍后请刷新。"
        latest = dates[-1]
        # Never bridge a gap between separate downloads when computing daily changes.
        state["previous"] = {d: p for d, p in state["previous"].items() if d in dates and p in dates}
        for dataset in (series, shares):
            for code, rows in dataset.items():
                dataset[code] = {d: v for d, v in rows.items() if d in dates}
        closed = [d for d in dates if series[CALENDAR][d][-1][0] == "1500"]
        # Missing daily disclosures may arrive the following morning. Limit repeated polling.
        stamp = int(now.timestamp())
        jobs = {}
        if closed and (force or state.get("checked") != closed[-1] or stamp - state.get("checkedAt", 0) >= 900):
            for day in closed[-6:]:
                if any(day not in shares.get(c, {}) for c in FUNDS if c.startswith("sh")) or day == closed[-1]:
                    jobs[pool.submit(sh_units, day)] = day
            for code in FUNDS:
                if code.startswith("sz"):
                    jobs[pool.submit(sz_units, code, closed[-6:])] = code
            count = 0
            for _, data in completed(jobs):
                for code, rows in data.items():
                    shares.setdefault(code, {}).update(rows)
                    count += len(rows)
            if count:
                state.update(checked=closed[-1], checkedAt=stamp)
        fresh = [c for c in FUNDS if (c, latest) in received]
        state["fresh"] = fresh
        if fresh:
            state["updated"] = now.strftime("%Y-%m-%d %H:%M:%S")
        if (CALENDAR, latest) not in received or not fresh:
            return "最新行情未核实，当前仅供历史回看。"
        if len(fresh) != len(FUNDS):
            return f"最新交易日收到 {len(fresh)}/{len(FUNDS)} 只行情，未更新的品种不计入当日汇总。"
    return ""


def report(refresh, force=False):
    state = read_cache()
    warning = ""
    if refresh:
        warning = update(state, dt.datetime.now(CN), force)
        if state["series"].get(CALENDAR):
            try:
                save_cache(state)
            except OSError:
                warning += " 本次结果未写入本地缓存。"
    return dict(kind="report", groups=GROUPS, dates=sorted(state["series"].get(CALENDAR, {})),
                warning=warning, cached=not refresh or not state.get("fresh"), **state)


if __name__ == "__main__":
    request = json.load(sys.stdin)
    print(json.dumps(report(request["refresh"], request.get("force", False)), separators=(",", ":"), allow_nan=False))
