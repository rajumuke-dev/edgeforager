#!/usr/bin/env python3
"""Public-only multi-asset market & unstructured feed collector executed INSIDE OpenShell A.

Supports:
  - stocks:             NVDA, AAPL, MSFT, SPY, XLE (Yahoo public chart API + HN discussions)
  - commodities:        CL=F (WTI Oil), BZ=F (Brent), NG=F (NatGas), GC=F (Gold), HG=F (Copper)
  - prediction-markets: Polymarket active event contracts + implied probabilities
  - crypto:             Base DEX WETH/USDC (0.07 & 0.70 WETH) + status.base.org
  - all:                All of the above

ZERO private state, ZERO user mandate, ZERO portfolio, ZERO host access.
"""
from __future__ import annotations

import argparse
import json
import time
import urllib.parse
import urllib.request
from pathlib import Path

RPC_URL = "https://mainnet.base.org/"
STATUS_URL = "https://status.base.org/api/v2/summary.json"

MC = "0xca11bde05977b3631167028862be2a173976ca11"
USD = "0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913"
ETH = "0x4200000000000000000000000000000000000006"
ORACLE = "0x420000000000000000000000000000000000000F"
SITES = {
    "U": ("0x33128a8fC17869897dcE68Ed026d694621f6FDfD", "0x3d4e44Eb1374240CE5F1B871ab261CD16335B76a"),
    "P": ("0x0BFbCF9fa4f9C56B0F40a671Ad40E0805A091865", "0xB048Bbc1Ee6b733FFfCFb9e9CeF7375518e25997"),
}
POOLS = {
    "U5": "0xd0b53d9277642d899df5c87a3966a349a798f224",
    "P5": "0xb775272e537cc670c65dc852908ad47015244eaf",
    "U1": "0xb4cb800910b228ed3d0834cf79d697127bbb00e5",
    "P1": "0x72ab388e2e2f6facef59e3c3fa2c4e29011c2d38",
}
AMOUNTS = [70_000_000_000_000_000, 700_000_000_000_000_000]

UNIVERSES = {
    "stocks": [
        ("NVDA", "NVIDIA Corp"),
        ("AAPL", "Apple Inc"),
        ("MSFT", "Microsoft Corp"),
        ("SPY", "S&P 500 ETF"),
        ("XLE", "Energy Select Sector ETF"),
    ],
    "commodities": [
        ("CL=F", "WTI Crude Oil Futures"),
        ("BZ=F", "Brent Crude Oil Futures"),
        ("NG=F", "Henry Hub Natural Gas Futures"),
        ("GC=F", "Gold Futures"),
        ("HG=F", "Copper Futures"),
    ],
}

HN_QUERIES = {
    "stocks": "nvidia OR stocks OR earnings",
    "commodities": "oil OR energy OR natural gas",
    "prediction-markets": "polymarket OR prediction market",
    "crypto": "ethereum OR crypto",
    "all": "markets OR oil OR ethereum",
}


def _w(n) -> str:
    return format((int(n, 16) if isinstance(n, str) else n) % (2**256), "064x")


def _multicall(calls) -> str:
    body, heads = [], []
    pos = 32 * len(calls)
    for addr, method, *args in calls:
        arg = method + "".join(_w(a) for a in args)
        data = _w(addr) + _w(64) + _w(len(arg) // 2) + arg + "0" * ((-len(arg)) % 64)
        heads.append(_w(pos))
        body.append(data)
        pos += len(data) // 2
    return "0xbce38bd7" + _w(0) + _w(64) + _w(len(calls)) + "".join(heads + body)


def _decode(val: str):
    b = bytes.fromhex(val[2:])
    num = lambda i: int.from_bytes(b[i : i + 32], "big")
    base = num(0)
    n = num(base)
    base += 32
    out = []
    for i in range(n):
        start = base + num(base + i * 32)
        data = start + num(start + 32)
        out.append([num(data + j + 32) for j in range(0, num(data), 32)] if num(start) else [])
    return out


def _rpc(method: str, params: list):
    body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).encode()
    req = urllib.request.Request(RPC_URL, data=body, headers={"Content-Type": "application/json", "User-Agent": "AlphaLock-Collector/0.2"})
    with urllib.request.urlopen(req, timeout=20) as resp:
        res = json.loads(resp.read().decode("utf-8"))
    if "error" in res:
        raise RuntimeError(f"RPC error: {res['error']}")
    return res["result"]


def fetch_base_dex_quotes() -> dict:
    calls = [(MC, "42cbb15c"), (MC, "0f28c97d"), (MC, "3e64a696"), (ORACLE, "f1c7a58b", 600)]
    for p, addr in POOLS.items():
        quoter = SITES[p[0]][1]
        fee = int(p[1]) * 100
        calls.append((addr, "3850c7bd"))
        for q in AMOUNTS:
            calls.extend([
                (quoter, "bd21704a", USD, ETH, q, fee, 0),
                (quoter, "c6a5026a", ETH, USD, q, fee, 0),
            ])
    vals = _decode(_rpc("eth_call", [{"to": MC, "data": _multicall(calls)}, "latest"]))
    item = {"b": vals[0][0], "t": vals[1][0], "base": vals[2][0], "l1": vals[3][0]}
    for i, p in enumerate(POOLS):
        s = vals[4 + i * 5 : 9 + i * 5]
        item[p] = [s[0][0] if s[0] else None] + [v[0] if len(v) == 4 else None for v in s[1:]]
    return item


def fetch_status_feed() -> dict:
    try:
        req = urllib.request.Request(STATUS_URL, headers={"User-Agent": "AlphaLock-Collector/0.2"})
        with urllib.request.urlopen(req, timeout=15) as resp:
            data = json.loads(resp.read().decode("utf-8"))
        status_desc = data.get("status", {}).get("description", "Unknown")
        incidents = [inc.get("name", "") for inc in data.get("incidents", []) if inc.get("name")]
        text = f"Base Status: {status_desc}."
        if incidents:
            text += " Active incidents: " + "; ".join(incidents[:3])
        return {"available": True, "source": "status.base.org", "text": text}
    except Exception as exc:
        return {"available": False, "source": "status.base.org", "text": f"Status feed unavailable: {exc}"}


def fetch_yahoo_quotes(asset_class: str) -> tuple[list[dict], list[str]]:
    items, errors = [], []
    for sym, label in UNIVERSES.get(asset_class, []):
        try:
            url = f"https://query1.finance.yahoo.com/v8/finance/chart/{urllib.parse.quote(sym)}?range=5d&interval=1d"
            req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"})
            with urllib.request.urlopen(req, timeout=12) as resp:
                data = json.loads(resp.read().decode("utf-8"))
            result = data["chart"]["result"][0]
            meta = result["meta"]
            price = float(meta["regularMarketPrice"])
            prev = float(meta.get("chartPreviousClose") or price)
            chg_pct = ((price - prev) / prev * 100.0) if prev else 0.0
            closes = [c for c in result.get("indicators", {}).get("quote", [{}])[0].get("close", []) if c is not None]
            high_5d = max(closes) if closes else price
            low_5d = min(closes) if closes else price
            items.append({
                "asset_class": asset_class,
                "venue": "futures-energy" if asset_class == "commodities" else "equities-public",
                "symbol": sym,
                "name": meta.get("shortName") or label,
                "price": round(price, 4),
                "prev_close": round(prev, 4),
                "change_pct": round(chg_pct, 3),
                "range_5d_low": round(float(low_5d), 4),
                "range_5d_high": round(float(high_5d), 4),
                "currency": meta.get("currency", "USD"),
                "observed_ts": int(meta.get("regularMarketTime") or time.time()),
            })
        except Exception as exc:
            errors.append(f"{sym}: {exc}")
    return items, errors


def fetch_polymarket_events(limit: int = 6) -> tuple[list[dict], list[dict], list[str]]:
    instruments, posts, errors = [], [], []
    try:
        url = f"https://gamma-api.polymarket.com/events?active=true&closed=false&limit={limit}"
        req = urllib.request.Request(url, headers={"User-Agent": "AlphaLock-Collector/0.2"})
        with urllib.request.urlopen(req, timeout=12) as resp:
            events = json.loads(resp.read().decode("utf-8"))
        for ev in (events if isinstance(events, list) else [])[:limit]:
            markets = ev.get("markets") or []
            yes_prob = None
            if markets:
                raw_prices = markets[0].get("outcomePrices")
                if isinstance(raw_prices, str):
                    try:
                        parsed = json.loads(raw_prices)
                        yes_prob = float(parsed[0]) if parsed else None
                    except Exception:
                        pass
            vol = float(ev.get("volume") or 0.0)
            liq = float(ev.get("liquidity") or 0.0)
            instruments.append({
                "asset_class": "prediction-markets",
                "venue": "polymarket",
                "symbol": f"POLY-{ev.get('id', '')}",
                "name": str(ev.get("title") or "")[:140],
                "price": round(yes_prob, 4) if yes_prob is not None else None,
                "prev_close": None,
                "change_pct": 0.0,
                "volume_usd": round(vol, 2),
                "liquidity_usd": round(liq, 2),
                "currency": "PROB",
                "observed_ts": int(time.time()),
            })
            posts.append({
                "id": f"poly-{ev.get('id', '')}",
                "platform": "polymarket",
                "channel": "polymarket/events",
                "title": str(ev.get("title") or "")[:200],
                "excerpt": str(ev.get("description") or "")[:300],
                "score": int(vol),
                "num_comments": int(ev.get("commentCount") or 0),
                "created_utc": 0,
            })
    except Exception as exc:
        errors.append(f"polymarket: {exc}")
    return instruments, posts, errors


def fetch_hn_discussions(asset_class: str, limit: int = 4) -> tuple[list[dict], list[str]]:
    posts, errors = [], []
    query = HN_QUERIES.get(asset_class, HN_QUERIES["all"])
    try:
        url = f"https://hn.algolia.com/api/v1/search_by_date?tags=story&query={urllib.parse.quote(query)}&hitsPerPage={limit}"
        req = urllib.request.Request(url, headers={"User-Agent": "AlphaLock-Collector/0.2"})
        with urllib.request.urlopen(req, timeout=12) as resp:
            data = json.loads(resp.read().decode("utf-8"))
        for hit in data.get("hits", [])[:limit]:
            posts.append({
                "id": f"hn-{hit.get('objectID', '')}",
                "platform": "hackernews",
                "channel": f"hn/{asset_class}",
                "title": str(hit.get("title") or "")[:200],
                "excerpt": str(hit.get("story_text") or hit.get("url") or "")[:300],
                "score": int(hit.get("points") or 0),
                "num_comments": int(hit.get("num_comments") or 0),
                "created_utc": int(hit.get("created_at_i") or 0),
            })
    except Exception as exc:
        errors.append(f"hn: {exc}")
    return posts, errors


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("out_path", nargs="?", default="/sandbox/workspace/public_snapshot.json")
    parser.add_argument("--asset-class", default="crypto", choices=["stocks", "commodities", "prediction-markets", "crypto", "all"])
    args = parser.parse_args()

    ac = args.asset_class
    instruments: list[dict] = []
    social_posts: list[dict] = []
    errors: list[str] = []
    quotes = None
    status = {"available": True, "source": "none", "text": "No operational status incidents reported."}

    if ac in ("stocks", "all"):
        ins, errs = fetch_yahoo_quotes("stocks")
        instruments.extend(ins)
        errors.extend(errs)
    if ac in ("commodities", "all"):
        ins, errs = fetch_yahoo_quotes("commodities")
        instruments.extend(ins)
        errors.extend(errs)
    if ac in ("prediction-markets", "all"):
        ins, p_posts, errs = fetch_polymarket_events()
        instruments.extend(ins)
        social_posts.extend(p_posts)
        errors.extend(errs)
    if ac in ("crypto", "all"):
        quotes = fetch_base_dex_quotes()
        status = fetch_status_feed()

    hn_posts, hn_errs = fetch_hn_discussions(ac)
    social_posts.extend(hn_posts)
    errors.extend(hn_errs)

    payload = {
        "asset_class": ac,
        "collected_ts": int(time.time()),
        "quotes": quotes,
        "instruments": instruments,
        "status": status,
        "social": {
            "available": len(social_posts) > 0,
            "source": "hn.algolia.com+gamma-api.polymarket.com",
            "posts": social_posts,
            "errors": errors,
        },
        "errors": errors,
    }
    Path(args.out_path).write_text(json.dumps(payload, indent=2) + "\n")
    print(json.dumps({
        "ok": True,
        "asset_class": ac,
        "instruments": len(instruments),
        "has_base_quotes": quotes is not None,
        "social_posts": len(social_posts),
    }))


if __name__ == "__main__":
    main()
