"""Local-first notification and opt-in OpenClaw channel delivery (strictly on host, outside OpenShell B)."""
from __future__ import annotations

import datetime as dt
import hashlib
import json
import math
import re
import sqlite3
import subprocess
import time
from contextlib import closing
from typing import Any

from .alpha_score import MAX_QUOTE_AGE_SECONDS
from .config import (
    BEDROCK_PROFILE, CARDS_DIR, STATE_DIR, NotificationConfig, child_env, load_sources_catalog, openclaw_profile,
)
from .dex_alerts import DexRecheck, MAX_DEX_AGE_SECONDS, MAX_DEX_CAPTURE_AGE_SECONDS
from .memory_engine import BLOCK_SOURCES, LIVE_SOURCE, is_production_strategy


def format_card_summary(card: dict[str, Any]) -> str:
    nums = card["authoritative_numbers"]
    am = card.get("alpha_metrics") or {}
    ac = card.get("asset_class", "crypto")
    if am:
        alpha_line = (
            f"  Alpha Score: {am.get('alpha_score', 0.0)}/100 ({am.get('conviction_tier', 'NO_EDGE')}) | "
            f"Net Edge: {am.get('expected_edge_bps', 0.0):+.2f} bps (cost {am.get('modeled_cost_bps', 0.0):.2f} bps, "
            f"ratio {am.get('edge_to_cost_ratio', 0.0):.2f}x) | "
            f"Est PnL: ${am.get('expected_pnl_usd', 0.0):+.2f} on ${am.get('suggested_notional_usd', 0.0):.0f} | "
            f"Instrument: {am.get('instrument', 'n/a')}"
        )
    elif nums.get("mode") == "multi-asset":
        top = nums.get("top_mover") or {}
        alpha_line = (
            f"  Asset class: {ac} | Instruments: {nums.get('instrument_count')} | "
            f"Top mover: {top.get('symbol', 'n/a')} ({top.get('price')} / {top.get('change_pct', 0.0):+.2f}%)"
        )
    else:
        route = nums.get("route", {})
        alpha_line = (
            f"  Route: buy {route.get('buy_pool')} -> sell {route.get('sell_pool')} | "
            f"Size: {nums.get('matched_size_weth')} WETH | Net: {nums.get('net_usdc', 0.0):+.4f} USDC"
        )
    lines = [
        f"[EdgeForager · {ac} · {card['verdict']}] Snapshot {card['snapshot_id']} ({card['observed_utc']})",
        alpha_line,
        f"  Summary: {card['analyst_summary']}",
        f"  Objection: {card['strongest_objection']}",
        f"  Model: {card['runtime'].get('model_id')} (provider={card['runtime'].get('provider')})",
    ]
    if card.get("validator_flags"):
        lines.append(f"  Validator flags: {'; '.join(card['validator_flags'])}")
    return "\n".join(lines)


# Only public facts from the verified card may cross the host's notification
# boundary. The local summary can contain private instructions, sizes and prose.
ALERT_PROFILES = {"edgeforager-alerts", "alphalock-alerts"}
_POOLS = {"U1": "Uniswap", "U5": "Uniswap", "P1": "PancakeSwap", "P5": "PancakeSwap"}
_TARGETS = {
    "whatsapp": r"(?:\+[1-9][0-9]{7,14}|[0-9]{5,24}(?:-[0-9]{5,16})?@g\.us)",
    "telegram": r"-?[0-9]{5,20}",
}


def selected_profile(notif: NotificationConfig) -> str:
    if notif.openclaw_profile is not None:
        return notif.openclaw_profile
    return openclaw_profile("alerts") if notif.channel == "whatsapp" else ""


def valid_account(value: Any) -> bool:
    return isinstance(value, str) and bool(re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_-]{0,63}", value))


def valid_profile(profile: Any) -> bool:
    return profile == "" or (
        valid_account(profile)
        and profile.lower() not in {"edgeforager-analyst", "alphalock-analyst", BEDROCK_PROFILE}
        and not profile.lower().startswith(("edgeforager-research-", "edgeforager-audit-"))
    )


def valid_target(channel: str, value: Any) -> bool:
    return (channel in _TARGETS and isinstance(value, str)
            and bool(re.fullmatch(_TARGETS[channel], value)))


def openclaw_command(profile: str) -> tuple[list[str], dict[str, str]]:
    """Keep setup, account discovery and delivery on the same explicitly selected gateway."""
    if not valid_profile(profile):
        raise ValueError("Invalid alerts profile")
    args = ["openclaw"] + (["--profile", profile] if profile else [])
    return args, {k: v for k, v in child_env().items() if not k.startswith("OPENCLAW_")}


def _public_facts(card: dict[str, Any]) -> tuple[str, int, str]:
    """Return a public topic, exchange timestamp and explanation. No model text."""
    nums = card["authoritative_numbers"]
    metrics = card["alpha_metrics"]
    if nums["mode"] == "base-dex":
        route = nums["route"]
        buy, sell = _POOLS[route["buy_pool"]], _POOLS[route["sell_pool"]]
        block = card["block"]
        observed = dt.datetime.fromisoformat(card["observed_utc"])
        if (buy == sell or type(block) is not int or block <= 0 or observed.tzinfo is None
                or metrics["direction"] != "CROSS_VENUE_ARB" or not 0 < nums["net_usdc"] < math.inf):
            raise ValueError("Invalid route")
        return "WETH/USDC", int(observed.timestamp()), (
            f"WETH/USDC on Base · block {block:,}\n"
            f"{buy} quoted a lower price for buying WETH than {sell} offered for selling it. "
            "The gap covered swap fees, price impact and estimated network costs in the simulation. "
            "It can vanish in a single block. Recheck both quotes before acting."
        )

    if nums["mode"] != "multi-asset":
        raise ValueError("Unsupported data source")
    top = metrics["ranked_universe"][0]
    venue = {"stocks": "equities-public", "commodities": "futures-energy"}[top["asset_class"]]
    universe = load_sources_catalog()["venues"][venue]["fixed_universe"]
    names = {row["symbol"]: row["name"] for row in universe}
    symbol, price, change, quote_ts = top["symbol"], top["price"], top["change_pct"], top["observed_ts"]
    if (top["venue"] != venue or top["currency"] != "USD" or type(quote_ts) is not int
            or type(price) not in (int, float) or type(change) not in (int, float)
            or not 0 < price < math.inf or not 0 < abs(change) < math.inf):
        raise ValueError("Invalid quote")
    direction = "up" if change > 0 else "down"
    return symbol, quote_ts, (
        f"{names[symbol]} ({symbol}) · ${price:,.4f}\n"
        f"The latest quote is {direction} {abs(change):.2f}% from the chart's reference close. "
        "That move is large enough to pass the cost screen. Check whether the next quote "
        "holds the move or reverses it. The screen does not predict a return."
    )


def format_opportunity(card: dict[str, Any], *, demo: bool = False) -> str:
    """Preview the exact opt-in public-facts summary without contacting a channel."""
    _, observed, text = _public_facts(card)
    return _render(observed, text, demo)


def _render(observed: int, text: str, demo: bool) -> str:
    stamp = dt.datetime.fromtimestamp(observed, dt.timezone.utc).strftime("%d %b %Y %H:%M:%S UTC")
    title = "DEMO · Historical replay" if demo else "Research alert"
    return f"EdgeForager · {title}\n{stamp}\n{text}\nNo trade was placed."


def _receipt(proc: subprocess.CompletedProcess[str], channel: str) -> str:
    """An exit code alone cannot distinguish a queued send from a confirmed one."""
    try:
        out = json.loads(proc.stdout)
        payload = out.get("payload") or {}
        result = payload.get("result") or {}
        parts = (out, payload, result)
        statuses = {part.get("deliveryStatus") for part in parts} - {None}
        if statuses & {"pending", "queued"}:
            return "pending"
        if any(p.get("sentBeforeError") or p.get("dryRun") for p in parts):
            return "unconfirmed"
        if statuses & {"failed", "suppressed"}:
            return "failed"
        if (proc.returncode or out.get("channel") != channel or out.get("action") != "send"
                or statuses - {"sent"} or any(p.get("ok") is False for p in parts)):
            return "unconfirmed"
        if any(type(p.get("messageId")) in (int, str) and p["messageId"] for p in parts):
            return "sent"
    except (ValueError, TypeError, AttributeError):
        pass
    return "unconfirmed"


def _send(notif: NotificationConfig, message: str) -> str:
    if (notif.mode != "openclaw-channel" or not valid_account(notif.account)
            or not valid_profile(selected_profile(notif)) or not valid_target(notif.channel, notif.target)):
        return "invalid-config"
    command, env = openclaw_command(selected_profile(notif))
    command += [
        "message", "send", "--channel", notif.channel, "--account", notif.account,
        "--target", notif.target, "--message", message, "--json",
    ]
    try:
        proc = subprocess.run(command, text=True, capture_output=True, timeout=60, env=env)
    except OSError:
        return "failed"  # local process never started
    except (subprocess.TimeoutExpired, UnicodeError):
        return "unconfirmed"  # the gateway might already have accepted it
    return _receipt(proc, notif.channel)


def _dispatch(notif: NotificationConfig, topic: str, observed: int, message: str, demo: bool,
              *, expires_at: float | None = None) -> str:
    """Reserve before sending. Separate demo receipts from continuous monitoring.

    A confirmed failure may retry on a later fresh cycle. Never replay a queued
    or uncertain send, even if the command timed out or another watcher starts.
    """
    identity = [selected_profile(notif), notif.channel, notif.account, notif.target, topic, demo]
    key = hashlib.sha256(json.dumps(identity).encode()).hexdigest()
    STATE_DIR.mkdir(mode=0o700, parents=True, exist_ok=True)
    with closing(sqlite3.connect(STATE_DIR / "alerts.sqlite3")) as db:
        with db:
            db.execute("BEGIN IMMEDIATE")
            db.execute("CREATE TABLE IF NOT EXISTS alerts (topic TEXT PRIMARY KEY, observed INTEGER, "
                       "next_at INTEGER, status TEXT)")
            prev = db.execute("SELECT observed,next_at,status FROM alerts WHERE topic=?", (key,)).fetchone()
            # Acquiring the delivery lock may have consumed the remaining window.
            now = time.time()
            if expires_at is not None and not observed <= now <= expires_at:
                return "stale-quote"
            now = int(now)
            if prev and (observed < prev[0] or (observed == prev[0] and prev[2] != "failed")):
                return "duplicate"
            if prev and now < prev[1]:
                return "cooldown"
            db.execute("INSERT OR REPLACE INTO alerts VALUES (?,?,?,?)",
                       (key, observed, now + max(60, notif.cooldown_seconds), "sending"))
        status = _send(notif, message)
        with db:
            delay = 60 if status == "failed" else notif.cooldown_seconds
            db.execute("UPDATE alerts SET status=?,next_at=? WHERE topic=? AND observed=?",
                       (status, int(time.time()) + delay, key, observed))
        return status


def deliver_card(card: dict[str, Any], notif: NotificationConfig, *, demo: bool = False,
                 dex_check: DexRecheck | None = None) -> dict[str, Any]:
    """Host-only delivery. Historical messages require a separate, explicit demo call."""
    def result(reason: str) -> dict[str, Any]:
        return {"delivered_externally": reason == "sent", "reason": reason, "mode": notif.mode,
                "channel": notif.channel, "scheduled_only": notif.scheduled_only}

    if notif.mode != "openclaw-channel":
        return {**result("disabled"), "mode": "local-only", "card_dir": str(CARDS_DIR)}
    try:
        if (not valid_target(notif.channel, notif.target) or not valid_account(notif.account)
                or not valid_profile(selected_profile(notif))
                or type(notif.scheduled_only) is not bool or type(notif.cooldown_seconds) is not int
                or notif.cooldown_seconds < 60 or not 0 < notif.max_age_seconds <= MAX_QUOTE_AGE_SECONDS
                or not 45 <= notif.min_score <= 100):
            return result("invalid-config")
        if demo and notif.scheduled_only:
            return result("demo-disabled")
        allowed = BLOCK_SOURCES if demo else {LIVE_SOURCE}
        if card.get("source_mode") not in allowed:
            return result("wrong-source")
        if not demo and not is_production_strategy(card.get("strategy_id", "")):
            return result("test-strategy")
        if (card.get("verdict") != "REVIEW" or card.get("model_verdict") != "REVIEW"
                or card.get("rejected_by_validator") is not False or card.get("validator_flags") != []
                or card["authoritative_numbers"]["fits_portfolio"] is not True):
            return result("not-validated")
        am = card["alpha_metrics"]
        if (am["conviction_tier"] not in {"MEDIUM", "HIGH"} or not 0 < am["expected_edge_bps"] < math.inf
                or not (45 if demo else notif.min_score) <= am["alpha_score"] <= 100):
            return result("below-threshold")
        topic, observed, text = _public_facts(card)
        expires_at = None if demo else observed + notif.max_age_seconds
        if not demo and topic == "WETH/USDC":
            if card["authoritative_numbers"].get("usdc_balance_status") != "sufficient":
                return result("unverified-funding")
            if not isinstance(dex_check, DexRecheck) or not dex_check.matches(card):
                return result("missing-recheck")
            if (not dex_check.eligible or not 0 < dex_check.net_usdc < math.inf
                    or not notif.min_score <= dex_check.score <= 100):
                return result("recheck-failed")
            expires_at = min(observed + MAX_DEX_AGE_SECONDS,
                             dex_check.observed + min(notif.max_age_seconds, MAX_DEX_CAPTURE_AGE_SECONDS))
            elapsed = dex_check.observed - observed
            observed = dex_check.observed
            text += (f"\nBoth quotes cleared costs {elapsed}s apart on the same route. "
                     f"The second check was at block {dex_check.block:,}. "
                     "Prices between the checks are unknown.")
        if expires_at is not None and not observed <= time.time() <= expires_at:
            return result("stale-quote")
        message = ("EdgeForager · Check your local research dashboard." if notif.scheduled_only
                   else _render(observed, text, demo))
        return result(_dispatch(notif, topic, observed, message, demo, expires_at=expires_at))
    except (KeyError, IndexError, TypeError, ValueError, AttributeError, OverflowError):
        return result("invalid-card")
    except (OSError, sqlite3.Error):
        return result("state-unavailable")
