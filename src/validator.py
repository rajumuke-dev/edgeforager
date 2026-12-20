"""Check required snapshot and block citations before persisting a decision.

Prices, costs and timestamps come from the host. Free-form model commentary
is never a source for grading, notification contents or authoritative numbers.
"""
from __future__ import annotations

import datetime as dt
import json
import re
import uuid
from typing import Any

from .config import CARDS_DIR, ensure_dirs
from .decision_checks import check_decision, extract_json_object


def _review_result(text: str, bundle: dict, verdict: str) -> dict:
    """Only a well-formed, affirmative review of this decision can pass."""
    try:
        data = json.loads(text)
    except (ValueError, TypeError):
        data = None
    if (not isinstance(data, dict) or data.get("snapshot_id") != bundle["snapshot_id"]
            or type(data.get("block")) is not int or data["block"] != bundle["block"]
            or data.get("verdict") != verdict or type(data.get("approved")) is not bool
            or not isinstance(data.get("reason"), str) or not data["reason"].strip()):
        return {"approved": False, "reason": "Missing, malformed or mismatched validator response."}
    return {"approved": data["approved"], "reason": data["reason"].strip()[:500]}


def validate_and_build_card(
    bundle: dict[str, Any],
    portfolio_fit: dict[str, Any],
    raw_model_text: str,
    runtime_meta: dict[str, Any],
    strategy_id: str = "default",
    alpha_metrics: dict[str, Any] | None = None,
    *, sandbox_checks: dict | None = None, review_text: str = "",
) -> dict[str, Any]:
    """Validate analyst output against deterministic ground truth and persist a local card."""
    ensure_dirs()
    if not re.fullmatch(r"[a-zA-Z0-9_-][a-zA-Z0-9_.-]{0,79}", strategy_id):
        raise ValueError("Invalid strategy identifier")
    parsed = extract_json_object(raw_model_text) or {}
    decision = check_decision(bundle, portfolio_fit, parsed, alpha_metrics or {})
    model_verdict = decision["model_verdict"]
    final_verdict = decision["verdict"]
    validator_flags = list(decision["flags"])
    review = None
    if runtime_meta.get("agent_runtime") == "openshell-b":
        if sandbox_checks != decision:
            validator_flags.append("Sandbox checks do not match the original evidence.")
        if runtime_meta.get("backend") != "bedrock":
            review = _review_result(review_text, bundle, model_verdict)
            if not review["approved"]:
                validator_flags.append("OpenClaw validator withheld approval.")
        if validator_flags and final_verdict == "REVIEW":
            final_verdict = "REJECT"
    rejected_by_validator = bool(validator_flags)

    # Build authoritative numbers block (supports both Base DEX and general multi-asset snapshots)
    if bundle.get("deterministic_calc") and portfolio_fit.get("mode") != "multi-asset":
        auth_numbers = {
            "mode": "base-dex",
            "route": bundle["deterministic_calc"]["route"],
            "matched_size_weth": portfolio_fit["matched_size_weth"],
            "usdc_balance_status": portfolio_fit.get("usdc_balance_status", "unknown"),
            "net_usdc": portfolio_fit["net_usdc"],
            "notional_usd": portfolio_fit["notional_usd"],
            "fits_portfolio": portfolio_fit["fits_portfolio"],
            "reasons": portfolio_fit["reasons"],
        }
    else:
        auth_numbers = {
            "mode": "multi-asset",
            "asset_class": bundle.get("asset_class", "multi-asset"),
            "instrument_count": portfolio_fit.get("instrument_count", 0),
            "noteworthy_count": portfolio_fit.get("noteworthy_count", 0),
            "top_mover": portfolio_fit.get("top_mover"),
            "held_exposure": portfolio_fit.get("held_exposure", []),
            "fits_portfolio": portfolio_fit["fits_portfolio"],
            "reasons": portfolio_fit["reasons"],
        }

    card = {
        "card_id": f"card-{bundle['snapshot_id']}-{strategy_id}-{uuid.uuid4().hex[:16]}",
        "created_utc": dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds"),
        "asset_class": bundle.get("asset_class", "crypto"),
        "strategy_id": strategy_id,
        "snapshot_id": bundle["snapshot_id"],
        "block": bundle["block"],
        "observed_utc": bundle["observed_utc"],
        "source_mode": bundle.get("source_mode", "unknown"),
        "first_seen_utc": bundle.get("first_seen_utc"),
        "verdict": final_verdict,
        "model_verdict": model_verdict,
        "rejected_by_validator": rejected_by_validator,
        "validator_flags": validator_flags,
        **({"validator_review": review} if review else {}),
        "alpha_metrics": alpha_metrics or {},
        "authoritative_numbers": auth_numbers,
        "analyst_summary": str(parsed.get("summary") or raw_model_text[:500]),
        "strongest_objection": str(parsed.get("strongest_objection") or "Not provided by model."),
        "next_check": str(parsed.get("next_check") or "Re-check on subsequent settled snapshot."),
        "runtime": runtime_meta,
    }

    card_path = CARDS_DIR / f"{card['card_id']}.json"
    card_path.write_text(json.dumps(card, indent=2) + "\n")

    # A decision is not an outcome. Only memory_engine can write settlements.
    return card
