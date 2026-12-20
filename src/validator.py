"""Check required snapshot and block citations before persisting a decision.

Prices, costs and timestamps come from the host. Free-form model commentary
is never a source for grading, notification contents or authoritative numbers.
"""
from __future__ import annotations

import datetime as dt
import json
import math
import re
import uuid
from typing import Any

from .config import CARDS_DIR, ensure_dirs

VALID_VERDICTS = {"REVIEW", "REJECT", "EXPIRED", "INSUFFICIENT_EVIDENCE"}


def extract_json_object(text: str) -> dict[str, Any] | None:
    """Best-effort extraction of a JSON object from model prose."""
    text = (text or "").strip()
    try:
        obj = json.loads(text)
        if isinstance(obj, dict):
            return obj
    except Exception:
        pass
    match = re.search(r"\{.*\}", text, re.DOTALL)
    if match:
        try:
            obj = json.loads(match.group(0))
            if isinstance(obj, dict):
                return obj
        except Exception:
            pass
    return None


def validate_and_build_card(
    bundle: dict[str, Any],
    portfolio_fit: dict[str, Any],
    raw_model_text: str,
    runtime_meta: dict[str, Any],
    strategy_id: str = "default",
    alpha_metrics: dict[str, Any] | None = None,
) -> dict[str, Any]:
    """Validate analyst output against deterministic ground truth and persist a local card."""
    ensure_dirs()
    if not re.fullmatch(r"[a-zA-Z0-9_-][a-zA-Z0-9_.-]{0,79}", strategy_id):
        raise ValueError("Invalid strategy identifier")
    parsed = extract_json_object(raw_model_text) or {}
    model_verdict = str(parsed.get("verdict", "")).upper().strip()
    if model_verdict not in VALID_VERDICTS:
        model_verdict = "INSUFFICIENT_EVIDENCE"

    validator_flags: list[str] = []

    # The model must explicitly cite both identifiers. Do not coerce a boolean,
    # float, or numeric-looking substring into a valid block.
    cited_id = parsed.get("snapshot_id")
    if not isinstance(cited_id, str) or not cited_id or cited_id != bundle["snapshot_id"]:
        validator_flags.append("Missing or mismatched snapshot citation.")
    cited_block = parsed.get("block")
    if type(cited_block) is not int or cited_block != bundle["block"]:
        validator_flags.append("Missing, malformed or mismatched block citation.")
    if not parsed or str(parsed.get("verdict", "")).upper().strip() not in VALID_VERDICTS:
        validator_flags.append("Missing or invalid verdict.")

    metrics = alpha_metrics or {}
    edge = metrics.get("expected_edge_bps")
    no_edge = (type(edge) not in (float, int) or not math.isfinite(edge) or edge <= 0
               or metrics.get("conviction_tier") in (None, "NO_EDGE"))
    failed_fit = portfolio_fit.get("fits_portfolio") is not True
    final_verdict = model_verdict
    if model_verdict == "REVIEW" and (failed_fit or no_edge):
        validator_flags.append("REVIEW failed the deterministic edge or portfolio check.")
    elif model_verdict == "INSUFFICIENT_EVIDENCE" and (failed_fit or no_edge):
        final_verdict = "REJECT"
    rejected_by_validator = bool(validator_flags)
    if rejected_by_validator:
        # Even favorable economics cannot override an invalid citation.
        final_verdict = "REJECT" if model_verdict == "REVIEW" or failed_fit or no_edge else "INSUFFICIENT_EVIDENCE"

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
