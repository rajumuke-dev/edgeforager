#!/usr/bin/env python3
"""Standalone public data import. Reads no EdgeForager profiles or research."""
import argparse
import gzip
import json
import time
from datetime import date, datetime, timezone
from pathlib import Path
from urllib.parse import urlencode
from urllib.request import Request, urlopen

# Polymarket COMEX daily Up/Down series and Yahoo continuous futures proxies.
SERIES = {"gold": (10457, "GC"), "silver": (10458, "SI")}


def get(url, **params):
    url += "?" + urlencode(params)
    request = Request(url, headers={"User-Agent": "EdgeForager/0.2 (research)",
                                    "Accept-Encoding": "gzip"})
    for attempt in range(3):
        try:
            with urlopen(request, timeout=20) as r:
                data = r.read()
                if r.headers.get("Content-Encoding") == "gzip":
                    data = gzip.decompress(data)
                return json.loads(data)
        except OSError:
            if attempt == 2:
                raise
            time.sleep(2 ** attempt)


def last_up(market, start, cutoff):
    """Keep only the last second of trades inside [start, cutoff). No wallet data."""
    condition = market["conditionId"]
    params = {"conditionId": condition, "limit": 1000}
    latest, prices = 0, []
    while True:
        page = get("https://data-api.polymarket.com/v2/trades", **params)
        for trade in page["data"]:
            if trade["condition_id"] != condition:
                raise ValueError("Trade for a different condition")
            ts = int(trade["timestamp"])
            if not start <= ts < cutoff or ts < latest:
                continue
            price = float(trade["price"])
            if not 0 <= price <= 1 or trade["outcome"] not in ("Up", "Down"):
                raise ValueError("Unexpected contract")
            if ts > latest:
                latest, prices = ts, []
            prices.append(price if trade["outcome"] == "Up" else 1 - price)
        pagination = page["pagination"]
        if not pagination["has_more"]:
            break
        cursor = pagination["next_cursor"]
        if not cursor or cursor == params.get("cursor"):
            raise ValueError("Incomplete trade history")
        params["cursor"] = cursor
    return (latest, round(sum(prices) / len(prices), 8)) if prices else (None, None)


def history(name, args):
    series, symbol = SERIES[name]
    data = get(f"https://query1.finance.yahoo.com/v8/finance/chart/{symbol}%3DF",
               period1=args.start, period2=args.end, interval="60m")
    result = data["chart"]["result"][0]
    if result["meta"]["symbol"] != symbol + "=F":
        raise ValueError("Wrong futures symbol")
    opens = dict(zip(result["timestamp"], result["indicators"]["quote"][0]["open"], strict=True))
    offset, rows = 0, {}
    while True:
        events = get("https://gamma-api.polymarket.com/events", series_id=series,
                     closed="true", limit=50, offset=offset, order="endDate", ascending="false")
        for event in events:
            day = int(datetime.fromisoformat(event["endDate"]).timestamp()) // 86400 * 86400
            if not args.start <= day < args.end:
                continue
            if not event["slug"].startswith(symbol.lower() + "-up-or-down-on-"):
                continue
            market, = event["markets"]
            if sorted(json.loads(market["outcomes"])) != ["Down", "Up"] or day in rows:
                raise ValueError("Ambiguous contract or trading date")
            entry, exit_time = day + args.hour * 3600, day + args.until * 3600
            seen, prob = last_up(market, day, entry)
            if seen is not None and args.max_age is not None and entry - seen > args.max_age:
                seen, prob = None, None
            rows[day] = dict(day=day, seen=seen, signal=prob, entry=entry, exit=exit_time,
                             previous=opens.get(day), price=opens.get(entry), later=opens.get(exit_time),
                             source=event["slug"])
            time.sleep(0.1)
        offset += len(events)
        if len(events) < 50 or datetime.fromisoformat(events[-1]["endDate"]).timestamp() < args.start:
            break
    if not rows:
        raise ValueError(f"No matching {name} contracts")
    return rows


def relative(gold, silver):
    """Higher Up price predicts relative outperformance. Match dates exactly."""
    for day in sorted(gold.keys() & silver.keys()):
        a, b = gold[day], silver[day]
        ok = a["seen"] and b["seen"]
        yield dict(day=day, entry=a["entry"], exit=a["exit"],
                   seen=max(a["seen"], b["seen"]) if ok else None,
                   signal=round(a["signal"] - b["signal"], 8) if ok else None,
                   source=a["source"] + " / " + b["source"],
                   **{k: a[k]/b[k] if a[k] and b[k] else None for k in ("previous", "price", "later")})


def midnight(value):
    return int(datetime.combine(date.fromisoformat(value), datetime.min.time(), timezone.utc).timestamp())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--start", type=midnight, required=True)
    parser.add_argument("--end", type=midnight, required=True, help="Exclusive UTC date")
    parser.add_argument("--hour", type=int, default=8)
    parser.add_argument("--until", type=int, default=17)
    parser.add_argument("--max-age", type=int, help="Exclude trades older than this many seconds per leg")
    args = parser.parse_args()
    if args.max_age is not None and args.max_age <= 0:
        parser.error("Use a positive maximum age in seconds")
    if not 0 < args.hour < args.until < 24 or not args.start < args.end <= time.time():
        parser.error("Use completed dates and increasing UTC hours within the day")
    args.output.mkdir(parents=True, exist_ok=True)
    panels = {name: history(name, args) for name in SERIES}
    for name in [*SERIES, "relative"]:
        rows = (list(relative(**panels)) if name == "relative"
                else sorted(panels[name].values(), key=lambda r: r["day"]))
        with (args.output / (name + ".json")).open("x") as f:
            json.dump(dict(instrument=name, rows=rows), f, indent=2, allow_nan=False)
        print(name, len(rows), "contract dates,", sum(r["seen"] is not None for r in rows), "with signals")
