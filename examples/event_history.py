#!/usr/bin/env python3
"""Collect a public event and price series. No access to private research or profiles."""
import argparse
import json
import math
import re
import time
from datetime import datetime, timezone
from pathlib import Path
from urllib.parse import quote

if __package__:
    from .commodity_history import get, midnight
else:
    from commodity_history import get, midnight

BUCKET = 43200


def prices(token):
    """Keep only complete historical buckets. A zero-width point is settlement."""
    params = dict(token_id=token, interval="max", bucket_seconds=BUCKET)
    seen, observations = set(), {}
    for _ in range(100):
        page = get("https://data-api.polymarket.com/v2/prices-history", **params)
        for point in page["data"]:
            width = point["resolution_seconds"]
            if width == 0:
                continue
            t, p = point["timestamp"], float(point["price"])
            if width != BUCKET or not isinstance(t, int) or not 0 <= p <= 1:
                raise ValueError("Unexpected price or resolution")
            # Off-grid terminal ticks cannot stand in for a scheduled bucket.
            if t % BUCKET == 0 and observations.setdefault(t, p) != p:
                raise ValueError("Conflicting event prices")
        if not page["pagination"]["has_more"]:
            return observations
        cursor = page["pagination"]["next_cursor"]
        if not cursor or cursor in seen:
            raise ValueError("Incomplete price history")
        seen.add(cursor)
        params["cursor"] = cursor
    raise ValueError("Too many price pages")


def opens(symbol, start, end):
    data = get("https://query1.finance.yahoo.com/v8/finance/chart/" + quote(symbol, safe=""),
               period1=start, period2=end, interval="60m")
    row, = data["chart"]["result"]
    meta = row["meta"]
    if meta["symbol"] != symbol or meta["dataGranularity"] not in ("1h", "60m"):
        raise ValueError("Wrong instrument or frequency")
    result = {}
    for ts, price in zip(row["timestamp"], row["indicators"]["quote"][0]["open"], strict=True):
        if ts in result or (price is not None and (price <= 0 or not math.isfinite(price))):
            raise ValueError("Conflicting or invalid target price")
        result[ts] = price
    return result


def panel(symbol, history, bars, args, expires):
    rows = []
    for day in range(args.start, args.end, 86400):
        anchor = day + args.minute * 60
        entry, exit_time = anchor + 3600 * args.hour, anchor + 3600 * args.until
        a, b = history.get(day - 2 * BUCKET), history.get(day - BUCKET)
        # Wait a whole bucket beyond each label. Never forward-fill missing bins.
        ok = None not in (a, b) and entry < expires
        delta = round((b - a) * args.direction, 10) if ok else None
        rows.append(dict(day=day, entry=entry, exit=exit_time, seen=day if ok else None,
                         signal=delta, previous=bars.get(anchor + args.baseline * 3600), price=bars.get(entry),
                         later=bars.get(exit_time), source=f"POLY-{args.market}-{args.index}/{symbol}"))
    return dict(instrument=symbol, signal_kind="change", direction=args.direction,
                baseline_offset=args.baseline * 3600 + args.minute * 60, rows=rows)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--market", required=True, type=int, help="Numeric Gamma market ID")
    parser.add_argument("--index", type=int, required=True, help="Zero-based outcome index")
    parser.add_argument("--symbols", nargs="+", required=True)
    parser.add_argument("--direction", type=int, choices=(-1, 1), default=1,
                        help="Expected target direction for a rising event price")
    parser.add_argument("--start", type=midnight, required=True)
    parser.add_argument("--end", type=midnight, required=True, help="Exclusive UTC date")
    parser.add_argument("--baseline", type=int, default=0, help="UTC hour of the momentum baseline")
    parser.add_argument("--minute", type=int, choices=[0, 30], default=0,
                        help="Minute offset for all three bars")
    parser.add_argument("--hour", type=int, default=8)
    parser.add_argument("--until", type=int, default=17)
    args = parser.parse_args()
    if not (0 <= args.baseline < args.hour < args.until < 24 and 0 < args.start < args.end <= time.time()
            and args.market > 0 and 0 <= args.index and 1 <= len(args.symbols) <= 32
            and all(re.fullmatch(r"[A-Z0-9.^=-]{1,24}", s) for s in args.symbols)
            and len(set(args.symbols)) == len(args.symbols)):
        parser.error("Use unique public symbols, valid IDs, completed dates and increasing UTC hours")
    market = get(f"https://gamma-api.polymarket.com/markets/{args.market}")
    labels, tokens = (json.loads(market[k]) for k in ("outcomes", "clobTokenIds"))
    if (market["id"] != str(args.market) or len(labels) != len(tokens)
            or args.index >= len(tokens) or not re.fullmatch("[0-9]{1,80}", tokens[args.index])):
        raise ValueError("Unexpected market or outcome")
    token = tokens[args.index]
    expires = datetime.fromisoformat(market["endDate"])
    if expires.tzinfo is None:
        raise ValueError("Unknown expiry timezone")
    history = prices(token)
    if not history:
        raise ValueError("No event history")
    results = {s: panel(s, history, opens(s, args.start, args.end), args, expires.timestamp())
               for s in args.symbols}
    args.output.mkdir(parents=True, exist_ok=False)
    # Archive current metadata separately. Never present it as information known at entry.
    metadata = dict(captured_utc=datetime.now(timezone.utc).isoformat(), market_id=args.market,
                    question=market["question"], rules=market["description"], end=market["endDate"],
                    outcome=labels[args.index], index=args.index, token=token, width=BUCKET,
                    buckets={t: p for t, p in history.items() if args.start-86400 <= t < args.end})
    with (args.output / "source.json").open("x") as f:
        json.dump(metadata, f, indent=2, allow_nan=False)
    for symbol, result in results.items():
        with (args.output / (symbol + ".json")).open("x") as f:
            json.dump(result, f, indent=2, allow_nan=False)
        print(symbol, len(result["rows"]), "calendar dates,",
              sum(r["signal"] is not None for r in result["rows"]), "with event changes")


if __name__ == "__main__":
    main()
