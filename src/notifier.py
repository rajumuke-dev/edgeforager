"""Local-first notification and opt-in OpenClaw channel delivery (strictly on host, outside OpenShell B)."""
from __future__ import annotations

import json
import subprocess
from pathlib import Path
from typing import Any

from .config import CARDS_DIR, NotificationConfig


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
        f"[AlphaLock · {ac} · {card['verdict']}] Snapshot {card['snapshot_id']} ({card['observed_utc']})",
        alpha_line,
        f"  Summary: {card['analyst_summary']}",
        f"  Objection: {card['strongest_objection']}",
        f"  Model: {card['runtime'].get('model_id')} (provider={card['runtime'].get('provider')})",
    ]
    if card.get("validator_flags"):
        lines.append(f"  Validator flags: {'; '.join(card['validator_flags'])}")
    return "\n".join(lines)


def deliver_card(card: dict[str, Any], notif: NotificationConfig) -> dict[str, Any]:
    """Keep signals strictly local by default; optionally send via host OpenClaw channel if opted in."""
    if notif.mode != "openclaw-channel" or not notif.channel or not notif.target:
        return {"delivered_externally": False, "mode": "local-only", "card_dir": str(CARDS_DIR)}

    # In scheduled_only mode, send only a fixed, leak-free reminder literal
    if notif.scheduled_only:
        message = "AlphaLock: Time to review your local research dashboard on the Spark."
    else:
        message = format_card_summary(card)

    cmd = [
        "openclaw",
        "message",
        "send",
        "--channel",
        notif.channel,
        "--target",
        notif.target,
        "--message",
        message,
    ]
    proc = subprocess.run(cmd, text=True, capture_output=True, timeout=30)
    return {
        "delivered_externally": proc.returncode == 0,
        "mode": "openclaw-channel",
        "channel": notif.channel,
        "scheduled_only": notif.scheduled_only,
        "returncode": proc.returncode,
    }
