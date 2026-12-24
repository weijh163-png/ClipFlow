"""Quote evidence and optional structured fields for the stock value workbench."""

from concurrent.futures import ThreadPoolExecutor
from bisect import bisect_right
import csv
from datetime import date, datetime, timedelta
from html import unescape
import json
import math
from pathlib import Path
import re
import time
from urllib.request import Request, urlopen
from uuid import uuid4

DAILY_SOURCE = "a-stock-data · 腾讯财经前复权日 K"
PLAN_KEYS = ("conservative", "base", "optimistic")
PRICES = ("entry", "target", "target2", "downside", "stop")
HISTORY_VERSION = 2
OHLC = ("open", "high", "low", "close")
PRICE_EPSILON = 1e-8


def sina_public_text(url):
    request = Request(url, headers={"User-Agent":"Mozilla/5.0", "Referer":"https://finance.sina.com.cn/"})
    with urlopen(request, timeout=6) as reply:
        return reply.read(1_000_000).decode("gb18030", errors="replace")


def listing_date(symbol):
    page = sina_public_text(f"https://vip.stock.finance.sina.com.cn/corp/go.php/vCI_CorpInfo/stockid/{symbol[2:]}.phtml")
    match = re.search(r"上市日期\s*[：:]?\s*</td>\s*<td\b[^>]*>(.*?)</td>", page, re.S)
    text = unescape(re.sub(r"<[^>]+>", "", match[1])).strip() if match else ""
    return date.fromisoformat(text)


def adjustment_factors(symbol):
    text = sina_public_text(f"https://finance.sina.com.cn/realstock/company/{symbol}/qfq.js")
    if not text.lstrip().startswith(f"var {symbol}qfq="):
        raise ValueError("新浪复权因子证券不符")
    data, _ = json.JSONDecoder().raw_decode(text, text.index("{"))
    ordered = sorted((date.fromisoformat(item["d"]).isoformat(), float(item["f"])) for item in data["data"])
    if not ordered or len({day for day, _ in ordered}) != len(ordered) or any(not math.isfinite(factor) or factor <= 0 for _, factor in ordered):
        raise ValueError("新浪复权因子不可用")
    return ordered


def full_history_path(symbol):
    return Path("cache") / "value-history-full" / f"{symbol}.json"


def read_full_history(symbol):
    try:
        previous = json.loads(full_history_path(symbol).read_text(encoding="utf-8"))
        if (previous.get("version") == HISTORY_VERSION and previous.get("fullCoverage") is True and previous.get("bars")
                and previous["bars"][0]["time"] == previous["listed"] and previous["bars"][-1]["time"] == previous["through"]
                and previous["position"]["samples"] == len(previous["bars"])):
            return previous
    except (OSError, ValueError, KeyError, TypeError, AttributeError):
        pass
    return None


def close_position(bars):
    current = bars[-1]["close"]
    equal = sum(abs(bar["close"] - current) < PRICE_EPSILON for bar in bars)
    below = sum(bar["close"] < current and abs(bar["close"] - current) >= PRICE_EPSILON for bar in bars)
    return {"price":current,"from":bars[0]["time"],"through":bars[-1]["time"],"samples":len(bars),
            "below":below,"equal":equal,"percentile":(below + equal / 2) / len(bars)}


def matches_ohlc(left, right):
    return all(abs(left[key] - right[key]) < PRICE_EPSILON for key in OHLC)


def collect_full_history(source, symbol, observed, raw, to_bars, workers=6, force=False):
    if not raw or not re.fullmatch(r"(?:sh|sz)[0-9]{6}", symbol):
        return None
    latest = raw[-1]
    end = date.fromisoformat(latest["time"][:10])
    cache = full_history_path(symbol)
    previous = read_full_history(symbol)
    if (not force and previous and previous.get("checkedDay") == observed.date().isoformat()
            and previous.get("through") == end.isoformat()
            and matches_ohlc(previous["bars"][-1], latest)):
        return previous
    if previous and previous["through"] > end.isoformat():
        return None

    upstream = source._v39_http
    deadline = time.monotonic() + 38

    def bounded(*args, **kwargs):
        remaining = deadline - time.monotonic()
        if remaining < .5:
            raise TimeoutError("上市以来行情已到时限")
        kwargs["timeout"] = (min(3, remaining / 2), min(5, remaining / 2))
        return upstream(*args, **kwargs)

    def load(start, stop):
        try:
            frame = source.tencent_kline(symbol, "day", adjust="", start=start.isoformat(), end=stop.isoformat())
        except RuntimeError as err:
            if "在所给区间内 0 根" in str(err):
                return []
            raise
        bars = to_bars(frame, "date", limit=640)
        dates = [row["time"] for row in bars]
        if (len(bars) != len(frame) or dates != sorted(set(dates)) or dates[0] < start.isoformat() or dates[-1] > stop.isoformat()):
            raise ValueError("日线分段存在无效、重复或越界记录")
        return bars

    source._v39_http = bounded
    try:
        with ThreadPoolExecutor(max_workers=workers) as pool:
            factors_job = pool.submit(adjustment_factors, symbol)
            listed = date.fromisoformat(previous["listed"]) if previous else listing_date(symbol)
            if not date(1990, 1, 1) <= listed <= end:
                return None
            factors = factors_job.result()
            factor_days = [day for day, _ in factors]
            base_index = bisect_right(factor_days, end.isoformat()) - 1
            if base_index < 0 or factor_days[0] > listed.isoformat():
                return None
            base = factors[base_index][1]
            old_end = date.fromisoformat(previous["through"]) if previous else None
            old_factors = [list(item) for item in factors if old_end and item[0] <= old_end.isoformat()]
            keep_previous = bool(previous and previous.get("basisFactor") == base and old_factors ==
                                 [item for item in previous["factors"] if item[0] <= old_end.isoformat()])
            fetch_from = max(listed, old_end-timedelta(days=14)) if keep_previous else listed
            start = fetch_from
            jobs = []
            while start <= end:
                stop = min(end, start + timedelta(days=699))
                jobs.append(pool.submit(load, start, stop))
                start = stop + timedelta(days=1)
            rows = [bar for job in jobs for bar in job.result()]
        by_day = {bar["time"]:bar for bar in rows}
        incoming_dates = list(by_day)
        expected = {bar["time"]:bar for bar in raw if fetch_from.isoformat() <= bar["time"] <= end.isoformat()}
        if (not rows or len(rows) != len(by_day) or incoming_dates != sorted(incoming_dates)
                or rows[-1]["time"] != end.isoformat() or not all(day in by_day and matches_ohlc(by_day[day], bar) for day, bar in expected.items())):
            return None
        if keep_previous and any(bar["time"] not in by_day for bar in previous["bars"] if bar["time"] >= fetch_from.isoformat()):
            return None
        for row in rows:
            index = bisect_right(factor_days, row["time"]) - 1
            scale = base / factors[index][1]
            for key in OHLC:
                row[key] *= scale
        prefix = [bar for bar in previous["bars"] if bar["time"] < fetch_from.isoformat()] if keep_previous else []
        bars = prefix + rows
        if not matches_ohlc(bars[-1], latest):
            return None
        complete = bars[0]["time"] == listed.isoformat()
        history = {"bars":bars, "from":bars[0]["time"], "through":end.isoformat(), "listed":listed.isoformat(),
                   "source":"腾讯财经日 K · 新浪比例前复权因子", "adjustment":"前复权", "fullCoverage":complete,
                   "version":HISTORY_VERSION,
                   "checkedDay":observed.date().isoformat(), "factors":factors, "basisFactor":base,
                   "basisChanged":bisect_right(factor_days, observed.date().isoformat()) - 1 != base_index,
                   "issue":None if complete else "日线起点与上市日未能对齐，上市以来分位暂不显示。"}
        if complete:
            history["position"] = close_position(bars)
            saved = write_history(cache, history)
            if force and not saved:
                return None
        return history
    except (OSError, ValueError, RuntimeError, TypeError, KeyError):
        return None
    finally:
        source._v39_http = upstream


def collect_history(source, symbol, observed, raw, to_bars):
    if symbol.startswith("bj"):
        return None, "现有腾讯接口不提供北交所连续前复权日线。"
    latest_raw = raw[-1] if raw else None
    if not latest_raw:
        return None, "缺少同日不复权日线，无法核验前复权价格基准。"
    latest_day = latest_raw["time"][:10]
    cache = Path("cache") / "value-history" / f"{symbol}.json"
    previous = None
    try:
        history = json.loads(cache.read_text(encoding="utf-8"))
        if isinstance(history.get("bars"),list) and history["bars"]:
            previous = history
        age = time.time() - cache.stat().st_mtime
        cached_bar = next((row for row in reversed(history["bars"]) if row["time"] == latest_day), None)
        if 0 <= age < (1800 if history.get("issue") else 43200) and history["through"] == latest_day:
            if cached_bar and abs(cached_bar["close"] - latest_raw["close"]) <= .01000001:
                return history, None
    except (OSError, ValueError, KeyError, TypeError, AttributeError):
        pass

    upstream = source._v39_http
    deadline = time.monotonic() + 12

    def bounded(*args, **kwargs):
        remaining = deadline - time.monotonic()
        if remaining < .5:
            raise TimeoutError("前复权行情已到时限")
        kwargs["timeout"] = (min(2.5, remaining / 2), min(3.5, remaining / 2))
        return upstream(*args, **kwargs)

    def load(first, last):
        frame = source.tencent_kline(symbol, "day", adjust="qfq", start=first, end=last)
        return to_bars(frame, "date", limit=3200)

    source._v39_http = bounded
    try:
        if previous and previous["through"] < latest_day:
            recent = to_bars(source.tencent_kline(symbol,"day",adjust="qfq",count=45),"date",limit=45)
            anchor = next((row for row in reversed(recent) if row["time"] == latest_day), None)
            known = {row["time"]:row for row in previous["bars"]}
            common = [row for row in recent if row["time"] in known]
            fields = ("open","high","low","close")
            if anchor and abs(anchor["close"]-latest_raw["close"])<=.01000001 and len(common)>=3 and all(
                abs(row[field]-known[row["time"]][field])<=.00001 for row in common for field in fields
            ):
                known.update((row["time"],row) for row in recent if row["time"] <= latest_day and
                             not (observed.hour < 15 and row["time"] == observed.date().isoformat()))
                history = {**previous,"through":latest_day,"bars":[known[key] for key in sorted(known)]}
                write_history(cache,history)
                return history,None
        recent = to_bars(source.tencent_kline(symbol, "day", adjust="qfq", count=640), "date", limit=640)
        anchor = next((row for row in reversed(recent) if row["time"] == latest_day), None)
        if anchor is None or abs(anchor["close"] - latest_raw["close"]) > .01000001:
            return None, "前复权日线与同日不复权收盘价无法对齐，暂停历史分位和相似行情统计。"
        before_closed = observed.hour < 15
        recent = [row for row in recent if row["time"] <= latest_day and
                  not (before_closed and row["time"] == observed.date().isoformat())]
        if not recent:
            return None, "前复权日线没有已完成的样本。"
        cursor = datetime.fromisoformat(recent[0]["time"]).date() - timedelta(days=1)
        floor = observed.date() - timedelta(days=365 * 10 + 15)
        ranges = []
        while cursor >= floor:
            begin = max(floor, cursor - timedelta(days=699))
            ranges.append((begin.isoformat(), cursor.isoformat()))
            cursor = begin - timedelta(days=1)
        blocks = [recent]
        start = recent[0]["time"]
        issue = None
        with ThreadPoolExecutor(max_workers=4) as pool:
            jobs = [pool.submit(load, first, last) for first, last in ranges]
            for (first, _), job in zip(ranges, jobs):
                try:
                    blocks.append(job.result())
                    start = first
                except Exception:
                    issue = "更早分段缺失或超时，样本仅统计可连续取得的历史。"
                    for pending in jobs:
                        pending.cancel()
                    break
        bars = [bar for block in reversed(blocks) for bar in block]
        history = {"bars": bars, "from": start, "through": latest_day, "source": DAILY_SOURCE,
                   "adjustment": "前复权", "issue": issue}
        write_history(cache,history)
        return history, None
    except Exception:
        return None, "当前前复权日线不可用。"
    finally:
        source._v39_http = upstream


def write_history(cache, history):
    temporary = cache.with_name(f"{cache.name}.{uuid4().hex}.tmp")
    try:
        cache.parent.mkdir(parents=True, exist_ok=True)
        temporary.write_text(json.dumps(history, ensure_ascii=False, allow_nan=False), encoding="utf-8")
        temporary.replace(cache)
        return True
    except OSError:
        return False
    finally:
        try:
            temporary.unlink(missing_ok=True)
        except OSError:
            pass


def completed_daily_bars(snapshot, observed):
    today = observed.date().isoformat()
    return [row for row in snapshot["series"].get("rawDay", {}).get("bars", [])
            if row["time"][:10] < today or (row["time"][:10] == today and observed.hour >= 15)]


def quote_evidence(snapshot, cards, source, candles, period, observed, market_reference=None, full_history=False, history_workers=6):
    raw = completed_daily_bars(snapshot, observed)
    daily = raw[-1] if raw else None
    intraday = period == "intraday"
    minute = snapshot["series"].get("m1", {}).get("bars", [])
    latest_minute = minute[-1] if minute else None
    fresh_daily = daily and (observed.date() - datetime.fromisoformat(daily["time"]).date()).days in range(8)
    live = (intraday and snapshot["live"] or not intraday and snapshot.get("intraday", {}).get("live") and latest_minute and
            snapshot["quote"].get("is_stale") is False and
            timedelta(0) <= observed - datetime.fromisoformat(latest_minute["time"]).replace(tzinfo=observed.tzinfo)
            <= timedelta(minutes=3))
    reference = latest_minute if live else market_reference if not intraday and market_reference else daily if fresh_daily else None
    price = reference["close"] if reference else None
    evidence = {"price": price, "priceTime": reference["time"] if reference else None,
                "priceIssue": None if live or not intraday and market_reference else
                f"观察基准为 {daily['time'][:10]} 不复权日线收盘价。" if reference else "缺少近期可核对的行情参考价。",
                "sameBasis": False, "plans": {}}
    symbol = snapshot["exchange"].lower() + snapshot["code"]
    if symbol.startswith("bj"):
        adjusted = snapshot["series"].get("day",{}).get("bars",[])
        if (daily and adjusted and adjusted[-1]["time"] == daily["time"]
                and abs(adjusted[-1]["close"]-daily["close"]) <= .01000001):
            history = {"bars":adjusted,"from":adjusted[0]["time"],"through":daily["time"],
                       "source":"腾讯证券 · 北交所前复权日线","adjustment":"前复权",
                       "issue":"当前展示已核实的近期北交所日线。"}
            issue = None
        else:
            history, issue = None, "北交所前复权日线与不复权收盘价暂未对齐。"
    else:
        saved=read_full_history(symbol)
        if (saved and daily and saved["through"]==daily["time"][:10] and matches_ohlc(saved["bars"][-1],daily)
                and (saved.get("checkedDay")==observed.date().isoformat() or not live and not market_reference)):
            history=saved
        else:
            history = collect_full_history(source, symbol, observed, raw, candles, history_workers) if full_history else None
        issue = None
        if history is None:
            history, issue = collect_history(source, symbol, observed, raw, candles)
            if full_history and history:
                history = {**history, "issue":"上市以来日线或复权因子暂未核实，当前显示已取得的历史。"}
    if not history and daily:
        from stock_market_scan import cached_series
        cached = cached_series(snapshot["code"],observed).get("day",{}).get("bars",[])
        if cached and cached[-1]["time"]==daily["time"][:10] and matches_ohlc(cached[-1],daily):
            history={"bars":cached,"from":cached[0]["time"],"through":cached[-1]["time"],
                     "adjustment":"前复权","source":"本地收盘行情库 · 腾讯证券",
                     "issue":"暂用与不复权收盘核对过的本地日线，不能代替上市以来分位。"}
            issue=None
    evidence["history"], evidence["historyIssue"] = history, issue
    verified = (history if history and history.get("position") else read_full_history(symbol)) if full_history else None
    if verified and daily and verified.get("through")==daily["time"][:10] and matches_ohlc(verified["bars"][-1],daily):
        evidence["closePosition"] = verified["position"]
    crossed_basis = history and history.get("basisChanged") and reference and reference["time"][:10] > history["through"]
    if crossed_basis:
        evidence["priceIssue"] = "最新行情跨越除权日，待当日收盘后更新历史价格基准。"
    evidence["sameBasis"] = bool(history and reference and fresh_daily and not crossed_basis)
    anchors = {}
    if fresh_daily or live:
        if reference:
            kind = "1 分钟 K 收盘" if live else "腾讯报价参考" if reference is market_reference else "日 K 收盘"
            anchors["market"] = (price, f"{reference['time']} {kind}")
        for name, card_name, edge in (("support_low","buy","low"), ("support_high","buy","high"),
                                      ("downside","risk","low"), ("target","sell","low"), ("target2","sell","high")):
            if card_name in cards:
                card = cards[card_name]
                anchors[name] = (card[edge], card.get("evidence") or card["basis"])
        if fresh_daily and price:
            low = min(raw[-10:], key=lambda bar: bar["low"])
            if 0 < low["low"] < price:
                anchors["recent_low"] = (low["low"], f"{low['time']} 不复权日 K 近十日最低价")
    return evidence, anchors


def finite(value):
    try:
        if isinstance(value, (float, int)) and not isinstance(value, bool) and math.isfinite(value):
            return float(value)
    except OverflowError:
        pass
    return None


def one_json(content, fields=()):
    if not isinstance(content, str):
        return None
    decoder = json.JSONDecoder()
    cursor = 0
    while (start := content.find("{", cursor)) >= 0:
        try:
            parsed, cursor = decoder.raw_decode(content, start)
        except (ValueError, RecursionError):
            cursor = start + 1
            continue
        if isinstance(parsed, dict) and (not fields or any(key in parsed for key in fields)):
            return parsed
    return None


def advice_prompt(anchors, days, fast):
    if not all(any(key in anchors for key in keys) for keys in (
            ("market", "rule_entry"), ("target", "rule_target"), ("downside", "rule_downside", "recent_low"))):
        return ""
    example = {
        "entry": "rule_entry" if "rule_entry" in anchors else "market",
        "target": "rule_target" if "rule_target" in anchors else "target",
        "downside": next(key for key in ("rule_downside", "downside", "recent_low") if key in anchors),
        "stop": next((key for key in ("rule_stop", "support_low") if key in anchors), None),
        "reason": "说明价位与研判周期如何对应",
        "reasons": {"entry":"入场依据", "target":"目标依据", "downside":"下行依据"},
        "trigger": "入场确认条件", "invalidation": "方案失效条件",
    }
    extra = '' if fast else (
        "有依据时可另给 conservative、optimistic 以及第二目标 target2；每套都要满足同样的校验。"
        "如另给风险预算或预期回报，用 reasons 标明可核对的依据。"
    )
    return (
        f"请在原 JSON 的 value_plans.base 里提供值博率所需价位，保留原报告字段。周期 {days} 个交易日（0 代表盘中观察）。"
        "从已核对锚点中选计划买入价、第一目标价、下行参考价和有依据的执行止损价。"
        "要求下行参考价低于买入价，目标价高于买入价，止损位介于下行价和买入价之间。"
        f"只填下列锚点键，锚点包括行情和标明口径的本地估算：{json.dumps(anchors,ensure_ascii=False)}。"
        f"JSON 键名参考 {json.dumps({'value_plans':{'base':example}},ensure_ascii=False)}，请按行情选定锚点并替换理由。{extra}"
        "上涨与下跌权重由软件固定为各 50%，请勿估计或输出概率、赔率、净期望或交易费。"
        "请说明盈利、现金流、估值和市场压力如何支持或使目标失效；缺乏依据时留空，禁止编造价位或收窄下行来抬高赔率。"
    )


def build_plans(decoded, anchors, days, observed, author):
    if not anchors:
        return {}
    source = "不复权 K 线与现有价位观察"
    result = {}
    supplied = (decoded or {}).get("value_plans")
    supplied = supplied if isinstance(supplied, dict) else {}
    local = {"entry":"market", "target":"target", "target2":"target2",
             "downside":"downside" if "downside" in anchors else "recent_low", "stop":"support_low"}
    invalid = "目标、支撑、基本面或持有周期变化时重新研判。"

    def text(value, max_size=300):
        return value.strip()[:max_size] if isinstance(value, str) else ""

    def selected_prices(item):
        prices = {}
        for name in PRICES:
            anchor = item.get(name)
            if isinstance(anchor, str) and anchor in anchors:
                value, proof = anchors[anchor]
                if finite(value) is not None and value > 0:
                    prices[name] = (value, proof)
        return prices

    for key in PLAN_KEYS:
        item = supplied.get(key)
        prices = selected_prices(item) if isinstance(item, dict) else {}
        entry, target, downside = (prices.get(name, (0, ""))[0] for name in ("entry", "target", "downside"))
        ai = 0 < downside < entry < target and len(text(item.get("reason"))) >= 8
        if not ai and key != "base":
            continue
        item = item if ai else local
        if not ai:
            prices = selected_prices(local)
            entry, target, downside = (prices.get(name, (0, ""))[0] for name in ("entry", "target", "downside"))
        fields = {}
        reason = text(item.get("reason")) or "使用带日期的不复权行情和现有规则观察价位。"
        invalidation = text(item.get("invalidation")) or invalid
        reasons = item.get("reasons") if isinstance(item.get("reasons"), dict) else {}

        def field(name, val, proof, kind, explanation=None, interval=None):
            if val is None:
                return
            fields[name] = {"value": val, "reason": text(reasons.get(name)) or explanation or reason,
                            "evidence": proof, "source": author if ai else source, "asOf": observed,
                            "confidence": "仅为情景依据" if kind != "真实行情" else "价格锚点可核对",
                            "estimationType": kind, "invalidationCondition": invalidation}
            if interval:
                fields[name]["range"] = interval

        for name, (val, proof) in prices.items():
            if name == "stop" and not 0 < downside <= val < entry or name == "target2" and val <= target:
                continue
            field(name, val, proof, "AI 选择的参考价位" if ai else "真实行情")
        field("days", days, "当前研判周期", "用户假设", "按所选研判周期给出计算窗口。")
        field("cost", .002, "固定比例双向综合成本情景", "用户假设", "成本按买入金额的 0.2% 估算，可修改。")
        field("minimum", 2, "默认交易纪律", "用户假设", "默认最低目标为 2 倍，可修改。")
        if ai:
            for key_name, param in (("riskBudget","riskBudget"), ("positionCap","positionCap"),
                                    ("annual","expectedAnnual"), ("drawdown","expectedDrawdown"), ("minimum","minimum")):
                value = finite(item.get(key_name))
                basis = text(reasons.get(param))
                if value is not None and basis and (param == "expectedAnnual" and value > -1 or
                        param == "minimum" and value > 0 or param not in ("expectedAnnual","minimum") and 0 < value <= 1):
                    field(param, value, basis, "专家主观估计")
        band = [anchors[name][0] for name in ("support_low","support_high") if name in anchors]
        result[key] = {"fields": fields, "source": author if ai else source,
                       "entryRange": band if len(band)==2 and (not ai or band[0] <= entry <= band[1]) else None,
                       "trigger": text(item.get("trigger")) or "核对实时成交、关键支撑和上方压力后再决定。",
                       "invalidation": invalidation}
    return result


def fundamentals(tool_results, observed):
    """Read source records returned to the existing graph, never parse expert estimates."""
    inputs = {}
    facts = {}
    listed = None
    table_types = {"# Balance Sheet": "balance", "# Cash Flow": "cash", "# Income Statement": "income"}
    for content in tool_results:
        if not isinstance(content, str):
            continue
        if content.startswith("# Company Fundamentals for "):
            for label, name in (("PE (TTM)", "pe"), ("PB", "pb"), ("Turnover Rate", "turnover")):
                match = re.search(r"^" + re.escape(label) + r":\s*(-?[0-9.]+)", content, re.M)
                if match:
                    try:
                        value = float(match[1])
                        if finite(value) is not None and (value > 0 or name == "turnover" and value == 0):
                            facts[name] = value
                    except ValueError:
                        pass
            match = re.search(r"^上市日期:\s*(\d{8}|\d{4}-\d{2}-\d{2})\s*$", content, re.M)
            if match:
                try:
                    text = match[1].replace("-", "")
                    listed = datetime.strptime(text, "%Y%m%d").date().isoformat()
                except ValueError:
                    pass
            continue
        kind = next((name for prefix, name in table_types.items() if content.startswith(prefix)), None)
        if not kind or "# Data source: sina direct HTTP" not in content or "\n\n" not in content:
            continue
        try:
            rows = csv.DictReader(content.split("\n\n",1)[1].splitlines())
            for row in rows:
                period = (row.get("报告日") or "").strip()[:10]
                if re.fullmatch(r"\d{4}-12-31", period) and period < observed[:10]:
                    inputs.setdefault(period, {})[kind] = row
        except (csv.Error, TypeError, ValueError):
            continue

    def number(row, *labels):
        for label in labels:
            try:
                n = float((row.get(label) or "").replace(",", ""))
                if finite(n) is not None:
                    return n
            except (TypeError, ValueError):
                continue
        return None

    period = max(inputs, default=None)
    if period is not None:
        annual = inputs[period]
        balance, cash, income = (annual.get(key, {}) for key in ("balance","cash","income"))
        values = {
            "assets": number(balance,"资产总计"),
            "liabilities": number(balance,"负债合计","负债总计"),
            "cashFromOps": number(cash,"经营活动产生的现金流量净额"),
            "capex": number(cash,"购建固定资产、无形资产和其他长期资产支付的现金",
                           "购建固定资产、无形资产及其他长期资产支付的现金"),
            "netProfit": number(income,"归属于母公司所有者的净利润", "归属于母公司股东的净利润"),
        }
        facts.update((name,val) for name,val in values.items() if val is not None)
        facts["period"] = period
        facts["profitYears"] = sum(1 for row in inputs.values()
            if number(row.get("income",{}),"归属于母公司所有者的净利润","归属于母公司股东的净利润") is not None)
    return ({"asOf":observed,"source":"TradingAgents 工具原文 · 腾讯行情 / 新浪财报","fields":facts} if facts else None), listed
