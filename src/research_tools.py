#!/usr/bin/env python3
"""Narrow, read-only local research tools executed INSIDE OpenShell B.

Reads ONLY from /sandbox/inputs/ (mounted read-only by the trusted host).
Cannot fetch arbitrary URLs, cannot modify inputs, and cannot access wallets or messaging.
"""
from __future__ import annotations

import json
import sys
import urllib.request
from pathlib import Path

INPUTS = Path("/sandbox/inputs")


def _load(name: str):
    path = INPUTS / name
    if not path.exists():
        return {"error": f"missing staged input: {name}"}
    return json.loads(path.read_text())


def cmd_edge_score() -> dict:
    """Return universal deterministic alpha_score, expected_edge_bps, edge_to_cost_ratio, and conviction_tier."""
    return _load("alpha_metrics.json")


def cmd_read_edge_rules() -> dict:
    """Return the trader's private custom edge definition, style, weights, and personal thesis."""
    return _load("edge_rules.json")


def cmd_read_oms() -> dict:
    """Return the trader's private local OMS state, historical trading record, and orderbook depth."""
    return _load("private_oms.json")


def cmd_recall_lessons() -> dict:
    """Return validated settled track record and distilled lessons from past mistakes."""
    return _load("lessons.json")


def cmd_market_overview() -> dict:
    """Return normalized public market quotes across any asset class (stocks, oil/energy futures, prediction markets, crypto)."""
    snap = _load("snapshot.json")
    return {
        "snapshot_id": snap.get("snapshot_id"),
        "asset_class": snap.get("asset_class", "crypto"),
        "block_or_ts": snap.get("block"),
        "observed_utc": snap.get("observed_utc"),
        "instruments": snap.get("instruments", []),
        "dex_calc": snap.get("deterministic_calc"),
    }


def cmd_compare_sizes() -> dict:
    snap = _load("snapshot.json")
    calc = snap.get("deterministic_calc") or {}
    return {
        "snapshot_id": snap.get("snapshot_id"),
        "block": snap.get("block"),
        "observed_utc": snap.get("observed_utc"),
        "route": calc.get("route"),
        "sizes": calc.get("sizes"),
    }


def cmd_portfolio_fit() -> dict:
    snap = _load("snapshot.json")
    fit = _load("portfolio_fit.json")
    mandate = _load("private_mandate.json")
    return {
        "snapshot_id": snap.get("snapshot_id"),
        "asset_class": snap.get("asset_class", "crypto"),
        "block": snap.get("block"),
        "mandate_summary": mandate.get("research_mandate"),
        "portfolio": mandate.get("portfolio", {}),
        "portfolio_fit": fit,
    }


def cmd_past_failures() -> dict:
    snap = _load("snapshot.json")
    current_block = int(snap.get("block", 0))
    mem = _load("memory.json")
    records = mem if isinstance(mem, list) else mem.get("records", [])
    # Strict causal cutoff: never expose future blocks
    settled = [r for r in records if int(r.get("block", 0)) < current_block]
    return {
        "cutoff_block": current_block,
        "count": len(settled),
        "settled_records": settled[-10:],
    }


def cmd_read_status() -> dict:
    snap = _load("snapshot.json")
    return snap.get("status_feed", {"error": "no status feed"})


def cmd_read_social() -> dict:
    """Return sanitized, untrusted public Reddit/X posts + Nemotron Decision 8B triage scores."""
    snap = _load("snapshot.json")
    return snap.get("social_feed", {"available": False, "posts": []})


def cmd_triage() -> dict:
    """Call the local host decision-model broker (only allowed endpoint in analyst.yaml)."""
    snap = _load("snapshot.json")
    fit = _load("portfolio_fit.json")
    payload = {
        "snapshot_id": snap.get("snapshot_id"),
        "block": snap.get("block"),
        "net_usdc": fit.get("net_usdc"),
        "status_text": snap.get("status_feed", {}).get("text", ""),
    }
    req = urllib.request.Request(
        "http://host.openshell.internal:18890/v1/decision/triage",
        data=json.dumps(payload).encode("utf-8"),
        method="POST",
        headers={"Content-Type": "application/json"},
    )
    with urllib.request.urlopen(req, timeout=10) as resp:
        return json.loads(resp.read().decode("utf-8"))


COMMANDS = {
    "edge_score": cmd_edge_score,
    "read_edge_rules": cmd_read_edge_rules,
    "read_oms": cmd_read_oms,
    "recall_lessons": cmd_recall_lessons,
    "market_overview": cmd_market_overview,
    "compare_sizes": cmd_compare_sizes,
    "portfolio_fit": cmd_portfolio_fit,
    "past_failures": cmd_past_failures,
    "read_status": cmd_read_status,
    "read_social": cmd_read_social,
    "triage": cmd_triage,
}


def main() -> None:
    if len(sys.argv) < 2 or sys.argv[1] not in COMMANDS:
        print(json.dumps({"error": "usage", "commands": sorted(COMMANDS.keys())}))
        sys.exit(2)
    result = COMMANDS[sys.argv[1]]()
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
