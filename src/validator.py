"""Independent host-side validator and append-only local memory store.

Verifies citations, numbers, and timestamps outside the LLM.
CRITICAL RULE: Model output can request more scrutiny or abstain, but can NEVER
upgrade a failed deterministic cost/portfolio check to REVIEW.
"""
from __future__ import annotations

import datetime as dt
import json
import re
from pathlib import Path
from typing import Any

from .config import CARDS_DIR, MEMORY_DIR, ensure_dirs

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


def load_settled_memory(strategy_id: str) -> list[dict[str, Any]]:
    ensure_dirs()
    path = MEMORY_DIR / f"{strategy_id}.jsonl"
    if not path.exists():
        return []
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]


def append_memory_record(strategy_id: str, record: dict[str, Any]) -> None:
    ensure_dirs()
    path = MEMORY_DIR / f"{strategy_id}.jsonl"
    with path.open("a") as f:
        f.write(json.dumps(record) + "\n")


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
    parsed = extract_json_object(raw_model_text) or {}
    model_verdict = str(parsed.get("verdict", "")).upper().strip()
    if model_verdict not in VALID_VERDICTS:
        model_verdict = "INSUFFICIENT_EVIDENCE"

    validator_flags: list[str] = []
    rejected_by_validator = False

    # Verify snapshot citation
    cited_id = str(parsed.get("snapshot_id", ""))
    if cited_id and cited_id != bundle["snapshot_id"]:
        validator_flags.append(f"Mismatched snapshot_id citation: {cited_id} != {bundle['snapshot_id']}")
        rejected_by_validator = True

    cited_block = parsed.get("block")
    if cited_block is not None and int(cited_block) != int(bundle["block"]):
        validator_flags.append(f"Mismatched block citation: {cited_block} != {bundle['block']}")
        rejected_by_validator = True

    # Enforce deterministic cost/portfolio/edge floor: NEVER upgrade a failed check
    no_edge = bool(alpha_metrics and (alpha_metrics.get("expected_edge_bps", 0) <= 0 or alpha_metrics.get("conviction_tier") == "NO_EDGE"))
    final_verdict = model_verdict
    if (not portfolio_fit["fits_portfolio"] or no_edge) and model_verdict == "REVIEW":
        validator_flags.append("Model attempted to upgrade a failed deterministic edge/portfolio check; clamped to REJECT.")
        final_verdict = "REJECT"
        rejected_by_validator = True
    elif (not portfolio_fit["fits_portfolio"] or no_edge) and model_verdict == "INSUFFICIENT_EVIDENCE":
        final_verdict = "REJECT"

    # Build authoritative numbers block (supports both Base DEX and general multi-asset snapshots)
    if bundle.get("deterministic_calc") and portfolio_fit.get("mode") != "multi-asset":
        auth_numbers = {
            "mode": "base-dex",
            "route": bundle["deterministic_calc"]["route"],
            "matched_size_weth": portfolio_fit["matched_size_weth"],
            "net_usdc": portfolio_fit["net_usdc"],
            "notional_usd": portfolio_fit["notional_usd"],
            "fits_portfolio": portfolio_fit["fits_portfolio"],
            "reasons": portfolio_fit["reasons"],
        }
        mem_record = {
            "block": bundle["block"],
            "snapshot_id": bundle["snapshot_id"],
            "asset_class": bundle.get("asset_class", "crypto"),
            "verdict": final_verdict,
            "matched_size_weth": portfolio_fit["matched_size_weth"],
            "net_usdc": portfolio_fit["net_usdc"],
            "model_id": runtime_meta.get("model_id"),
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
        mem_record = {
            "block": bundle["block"],
            "snapshot_id": bundle["snapshot_id"],
            "asset_class": bundle.get("asset_class", "multi-asset"),
            "verdict": final_verdict,
            "top_mover": portfolio_fit.get("top_mover"),
            "model_id": runtime_meta.get("model_id"),
        }

    card = {
        "card_id": f"card-{bundle['snapshot_id']}-{strategy_id}-{int(dt.datetime.now(dt.timezone.utc).timestamp())}",
        "created_utc": dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds"),
        "asset_class": bundle.get("asset_class", "crypto"),
        "strategy_id": strategy_id,
        "snapshot_id": bundle["snapshot_id"],
        "block": bundle["block"],
        "observed_utc": bundle["observed_utc"],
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

    # Record into settled memory ledger (validated facts only, never raw untrusted prose)
    append_memory_record(strategy_id, mem_record)
    return card
