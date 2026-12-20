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
import hashlib
import json
import sys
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
    "all": "markets OR oil OR ethereum",
}


class RequestCapture:
    """Observe this worker's plaintext http.client writes immediately before TLS.

    The worker uses urllib for every HTTP request. This is application-level
    evidence, not a packet capture or a claim about any other process.
    Only hashes and counts cross the sandbox boundary.
    """

    def __init__(self):
        self.writes = []

    def __call__(self, event, args):
        if event == "http.client.send":
            self.writes.append(bytes(args[1]))

    def report(self, capture_id: str, pinned_block: int | None, *, quotes_only: bool = False) -> dict:
        data = b"".join(self.writes)
        report = {
            "source": "http.client.send",
            "capture_id": capture_id,
            "captured_bytes": len(data),
            "request_count": sum(buf.startswith((b"POST ", b"GET ", b"CONNECT ")) for buf in self.writes),
            "request_sha256": hashlib.sha256(data).hexdigest() if data else "",
        }
        if pinned_block is not None or quotes_only:
            # Exactly one successful RPC is expected. Reject redirects, proxy
            # tunnels, missing headers/body, extra sends and a wrong block.
            headers, _, body = data.partition(b"\r\n\r\n")
            lines = headers.split(b"\r\n")
            if (report["request_count"] != 1 or lines[0] != b"POST / HTTP/1.1"
                    or b"host: mainnet.base.org" not in [line.lower() for line in lines]
                    or body != base_rpc_body(pinned_block)):
                raise RuntimeError("Did not capture exactly one complete Base HTTP request")
            report.update(endpoint=RPC_URL, body_sha256=hashlib.sha256(body).hexdigest())
        return report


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


def _rpc(body: bytes):
    req = urllib.request.Request(RPC_URL, data=body, headers={"Content-Type": "application/json", "User-Agent": "AlphaLock-Collector/0.2"})
    with urllib.request.urlopen(req, timeout=20) as resp:
        res = json.loads(resp.read().decode("utf-8"))
    if "error" in res:
        raise RuntimeError(f"RPC error: {res['error']}")
    return res["result"]


def base_rpc_body(pinned_block: int | None = None) -> bytes:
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
    # Match the archived read-only simulation. A nonzero gas price lets the
    # simulated BASEFEE opcode report the historical block's actual base fee.
    tx = {"to": MC, "data": _multicall(calls), "gasPrice": hex(10**10)}
    tag = hex(pinned_block) if pinned_block is not None else "latest"
    return json.dumps({"jsonrpc": "2.0", "id": 1, "method": "eth_call", "params": [tx, tag]}).encode()


def fetch_base_dex_quotes(pinned_block: int | None = None) -> dict:
    vals = _decode(_rpc(base_rpc_body(pinned_block)))
    if len(vals) != 24 or (pinned_block is not None and vals[0] != [pinned_block]):
        raise RuntimeError("Incomplete Base multicall or unexpected block")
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
                "name": label,  # fixed public label, never untrusted feed prose
                "price": round(price, 4),
                "prev_close": round(prev, 4),
                "change_pct": round(chg_pct, 3),
                "range_5d_low": round(float(low_5d), 4),
                "range_5d_high": round(float(high_5d), 4),
                "currency": meta.get("currency", "USD"),
                "observed_ts": int(meta.get("regularMarketTime") or 0),
            })
        except Exception as exc:
            errors.append(f"{sym}: {exc}")
    return items, errors


def _first_item(raw):
    if isinstance(raw, str):
        try:
            raw = json.loads(raw)
        except ValueError:
            return None
    return raw[0] if isinstance(raw, list) and raw else None


def fetch_polymarket_events(limit: int = 6) -> tuple[list[dict], list[dict], list[str]]:
    instruments, posts, errors = [], [], []
    try:
        url = f"https://gamma-api.polymarket.com/events?active=true&closed=false&limit={limit}"
        req = urllib.request.Request(url, headers={"User-Agent": "AlphaLock-Collector/0.2"})
        with urllib.request.urlopen(req, timeout=12) as resp:
            events = json.loads(resp.read().decode("utf-8"))
        for ev in (events if isinstance(events, list) else [])[:limit]:
            markets = ev.get("markets") or []
            market = markets[0] if markets else {}
            raw_price = _first_item(market.get("outcomePrices"))
            try:
                outcome_price = float(raw_price) if raw_price is not None else None
            except (TypeError, ValueError):
                outcome_price = None
            vol = float(ev.get("volume") or 0.0)
            liq = float(ev.get("liquidity") or 0.0)
            instruments.append({
                "asset_class": "prediction-markets",
                "venue": "polymarket",
                "symbol": f"POLY-{ev.get('id', '')}",
                "name": str(ev.get("title") or "")[:140],
                "market_id": market.get("id"),
                "outcome_id": _first_item(market.get("clobTokenIds")),
                "outcome_name": _first_item(market.get("outcomes")),
                "price": round(outcome_price, 4) if outcome_price is not None else None,
                "prev_close": None,
                "change_pct": 0.0,
                "volume_usd": round(vol, 2),
                "liquidity_usd": round(liq, 2),
                "currency": "PROB",
                "observed_ts": None,  # no quote-specific event time in this feed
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


def _fetch_hn_query(asset_class: str, query: str, limit: int) -> tuple[list[dict], list[str]]:
    posts, errors = [], []
    try:
        url = f"https://hn.algolia.com/api/v1/search_by_date?tags=story&query={urllib.parse.quote(query)}&hitsPerPage={limit}"
        req = urllib.request.Request(url, headers={"User-Agent": "AlphaLock-Collector/0.2"})
        with urllib.request.urlopen(req, timeout=12) as resp:
            data = json.loads(resp.read().decode("utf-8"))
        for hit in data.get("hits", [])[:limit]:
            story_id = hit.get("objectID")
            if not story_id or not str(story_id).isdecimal():
                continue
            posts.append({
                "id": f"hn-{story_id}",
                "platform": "hackernews",
                "channel": f"hn/{asset_class}",
                "title": str(hit.get("title") or "")[:200],
                "excerpt": str(hit.get("story_text") or hit.get("url") or "")[:300],
                # Preserve nulls. The host must never substitute the fetch time
                # for missing publication or engagement metadata.
                "score": hit.get("points"),
                "num_comments": hit.get("num_comments"),
                "created_utc": hit.get("created_at_i"),
            })
    except Exception as exc:
        errors.append(f"hn: {exc}")
    return posts, errors


def fetch_hn_discussions(asset_class: str, limit: int = 4) -> tuple[list[dict], list[str]]:
    # Separate fixed searches prevent a literal OR from making both words
    # mandatory. Read all queries even if one fails or returns enough stories.
    queries = ("ethereum", "crypto") if asset_class == "crypto" else (HN_QUERIES.get(asset_class, HN_QUERIES["all"]),)
    by_id, errors = {}, []
    for query in queries:
        posts, failures = _fetch_hn_query(asset_class, query, limit)
        errors.extend(failures)
        for post in posts:
            previous = by_id.get(post["id"])
            if previous and any(previous[k] != post[k] for k in ("title", "excerpt", "created_utc")):
                # Two different texts cannot be ordered reliably within one capture.
                post["conflicting"] = True
            by_id[post["id"]] = post
    return list(by_id.values()), errors


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("out_path", nargs="?", default="/sandbox/workspace/public_snapshot.json")
    parser.add_argument("--asset-class", default="crypto", choices=["stocks", "commodities", "prediction-markets", "crypto", "all"])
    parser.add_argument("--pinned-block", type=int)
    parser.add_argument("--quotes-only", action="store_true")
    parser.add_argument("--capture-id", required=True)
    args = parser.parse_args()

    ac = args.asset_class
    if args.quotes_only and (ac != "crypto" or args.pinned_block is not None):
        parser.error("Quote-only checks require live Base collection")
    if args.pinned_block is not None and (ac != "crypto" or args.pinned_block <= 0):
        parser.error("A pinned Base block requires crypto and a positive block number")
    capture = RequestCapture()
    sys.addaudithook(capture)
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
        if args.pinned_block is None and not args.quotes_only:
            status = fetch_status_feed()
        else:
            status = {"available": False, "source": "none", "text": "Status feed omitted for this quote check."}

    # Never mix today's news with a historical block.
    if args.pinned_block is None and not args.quotes_only:
        hn_posts, hn_errs = fetch_hn_discussions(ac)
        social_posts.extend(hn_posts)
        errors.extend(hn_errs)

    # Anchor the quote after slower public text requests. Host availability
    # still determines when a story may first participate in a decision.
    if ac in ("crypto", "all"):
        quotes = fetch_base_dex_quotes(args.pinned_block)

    payload = {
        "request_capture": capture.report(args.capture_id, args.pinned_block, quotes_only=args.quotes_only),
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
