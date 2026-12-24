"""构建行业归属缓存 v2-industry.json（开发辅助工具；正式运行由 Rust 命令 stock_v2_refresh_industry 负责）。

数据源：新浪行业板块（84 个行业）+ 板块成分股。仅取股票代码与行业名称，附带快照 PE/PB/市值供参考。
输出：<用户数据目录>/v2-industry.json。支持断点续跑（按板块缓存到临时文件）。
"""
from __future__ import annotations

import argparse
import json
import os
import time
from datetime import datetime
from pathlib import Path
from urllib.parse import urlencode
from urllib.request import Request, urlopen
from uuid import uuid4

LIST_URL = "https://money.finance.sina.com.cn/q/view/newFLJK.php?param=industry"
NODE_URL = "https://vip.stock.finance.sina.com.cn/quotes_service/api/json_v2.php/Market_Center.getHQNodeData"
UA = {"User-Agent": "Mozilla/5.0", "Referer": "https://vip.stock.finance.sina.com.cn/"}


def get_text(url, attempts=4):
    last = None
    for attempt in range(attempts):
        try:
            with urlopen(Request(url, headers=UA), timeout=15) as reply:
                return reply.read(2_000_000).decode("gb18030", "ignore")
        except Exception as error:  # noqa: BLE001
            last = error
            time.sleep(1.2 * (attempt + 1))
    raise RuntimeError(str(last))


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
    parser.add_argument("--delay", type=float, default=0.15)
    args = parser.parse_args()
    root = Path(args.root)
    raw = get_text(LIST_URL)
    data = json.loads(raw.partition("=")[2].strip().rstrip(";"))
    boards = []
    for key, record in data.items():
        fields = str(record).split(",")
        if len(fields) >= 4 and str(key).startswith("hangye_"):
            boards.append({"node": key, "name": fields[1], "count": int(float(fields[2]))})
    boards.sort(key=lambda item: item["node"])
    print(f"boards={len(boards)}", flush=True)

    stocks = {}
    for index, board in enumerate(boards):
        page = 1
        seen_before = len(stocks)
        while page <= 30:
            params = {"node": board["node"], "page": page, "num": 100, "sort": "symbol", "asc": 1}
            text = get_text(NODE_URL + "?" + urlencode(params))
            try:
                items = json.loads(text)
            except ValueError:
                items = []
            if not isinstance(items, list) or not items:
                break
            added = 0
            for item in items:
                code = str(item.get("code") or "")
                if len(code) != 6 or not code.isdigit():
                    continue
                if code in stocks and stocks[code]["industry"] == board["name"]:
                    continue
                stocks[code] = {
                    "name": item.get("name") or "",
                    "industry": board["name"],
                    "board": board["node"],
                    "price": item.get("trade"),
                    "pe": item.get("per"),
                    "pb": item.get("pb"),
                    "mktcapWan": item.get("mktcap"),
                    "nmcWan": item.get("nmc"),
                }
                added += 1
            page += 1
            time.sleep(args.delay)
            if added == 0 or len(items) < 100:
                break
        if (index + 1) % 10 == 0:
            print(f"boards done {index + 1}/{len(boards)} stocks={len(stocks)} (+{len(stocks) - seen_before})", flush=True)
    payload = {
        "builtAt": datetime.now().strftime("%Y-%m-%d %H:%M:%S"),
        "source": "新浪财经行业板块（84 个行业）成分快照",
        "count": len(stocks),
        "codes": stocks,
    }
    atomic_write(root / "v2-industry.json", payload)
    print(f"done stocks={len(stocks)} size={(root / 'v2-industry.json').stat().st_size}", flush=True)


if __name__ == "__main__":
    main()
