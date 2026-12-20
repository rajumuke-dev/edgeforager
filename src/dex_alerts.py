"""Host-only checks and gate counts for Base research alerts."""
from __future__ import annotations

import json
import math
from dataclasses import dataclass
from typing import Any

from .alpha_score import quantify_base_dex_alpha
from .calculator import evaluate_portfolio_fit, evaluate_snapshot, size_key_weth
from .config import AUDIT_DIR
from .edge_rules import EdgeRules
from .memory_engine import LIVE_SOURCE, utc_seconds

DEX_RECHECK_SECONDS = 60
MAX_DEX_AGE_SECONDS = 5 * 60
MAX_DEX_CAPTURE_AGE_SECONDS = 15


def recheck_delay(observed: int, now: float) -> float:
    """Use the next minute checkpoint and reserve time for the final collection."""
    elapsed = max(0.0, now - observed)
    checkpoint = max(1, math.ceil(elapsed / DEX_RECHECK_SECONDS)) * DEX_RECHECK_SECONDS
    target = min(checkpoint, MAX_DEX_AGE_SECONDS - MAX_DEX_CAPTURE_AGE_SECONDS)
    # Give the RPC head a second to advance. Late decisions get one immediate refresh.
    return max(1.0, target + 1 - elapsed)


@dataclass(frozen=True)
class DexRecheck:
    """A second independent cost and risk screen for a specific paper decision."""
    card_id: str
    block: int
    observed: int
    buy: str
    sell: str
    size: float
    net_usdc: float
    eligible: bool
    score: float

    def matches(self, card: dict) -> bool:
        numbers = card["authoritative_numbers"]
        decision = utc_seconds(card["created_utc"])
        origin = utc_seconds(card["observed_utc"])
        return bool(
            self.card_id == card["card_id"] and self.block > card["block"]
            and origin and decision and origin <= decision < self.observed
            and DEX_RECHECK_SECONDS <= self.observed - origin <= MAX_DEX_AGE_SECONDS
            and numbers["route"] == {"buy_pool": self.buy, "sell_pool": self.sell}
            and numbers["matched_size_weth"] == self.size
        )


def score_recheck(card: dict, later: dict, settlements: list[dict], portfolio: dict,
                  rules: EdgeRules) -> DexRecheck | None:
    """Only re-score the quote accepted by live settlement. Never reselect the route."""
    settled = next((r["settlement"] for r in settlements
                    if r["settlement"]["card_id"] == card["card_id"]), None)
    if not settled or settled["verification"] != "live-quote" or later.get("source_mode") != LIVE_SOURCE:
        return None
    evidence = settled["quote_evidence"]
    numbers = card["authoritative_numbers"]
    route = numbers["route"]
    buy, sell = route["buy_pool"], route["sell_pool"]
    raw = later["raw_quotes"]
    size = numbers["matched_size_weth"]
    if (evidence["kind"] != "base-dex" or evidence["later_block"] != raw["b"]
            or evidence["later_observed_ts"] != raw["t"] or evidence["size_weth"] != size
            or evidence["buy_pool"] != buy or evidence["sell_pool"] != sell
            or portfolio["order_size_weth"] != size):
        return None
    calc = evaluate_snapshot(raw, forced_route=(buy, sell))
    if calc["sizes"][size_key_weth(size)]["net_usdc"] != evidence["net_usdc"]:
        return None
    fit = evaluate_portfolio_fit(calc, portfolio)
    # No new public news request and no carry-over of the first quote's catalyst.
    metrics = quantify_base_dex_alpha({"deterministic_calc": calc}, fit, portfolio, rules)
    eligible = (fit["usdc_balance_status"] == "sufficient" and fit["fits_portfolio"]
                and metrics["conviction_tier"] in ("MEDIUM", "HIGH") and metrics["expected_edge_bps"] > 0)
    return DexRecheck(card["card_id"], raw["b"], raw["t"], buy, sell, size, fit["net_usdc"],
                      eligible, metrics["alpha_score"])


def record_screen(card: dict, check: DexRecheck | None, min_score: float,
                  delivery: dict, collection_error: str | None = None) -> dict[str, Any]:
    """Record one local funnel row, with the first failed gate and no channel metadata."""
    nums, am = card["authoritative_numbers"], card["alpha_metrics"]
    positive = nums["net_usdc"] > 0
    funded = nums["usdc_balance_status"] == "sufficient"
    fit = positive and funded and nums["fits_portfolio"]
    rules = fit and am["conviction_tier"] != "NO_EDGE"
    score = rules and am["conviction_tier"] in ("MEDIUM", "HIGH") and min_score <= am["alpha_score"] <= 100
    model = card["model_verdict"] == "REVIEW"
    validated = (model and card["verdict"] == "REVIEW" and not card["validator_flags"]
                 and not card["rejected_by_validator"])
    matched = check is not None and check.matches(card)
    confirmed = bool(score and validated and matched and check.eligible and min_score <= check.score <= 100)
    sent = delivery["delivered_externally"]
    stages = (
        ("costs", positive), ("funding", funded), ("portfolio", fit), ("edge-rules", rules),
        ("score", score), ("model", model), ("validator", validated), ("missing-recheck", matched),
        ("recheck-costs", check is not None and check.net_usdc > 0), ("recheck-limits", confirmed),
        ("delivery", sent),
    )
    row = {
        "card_id": card["card_id"], "created_utc": card["created_utc"],
        "stage": next((name for name, ok in stages if not ok), "sent"), "delivery": delivery["reason"],
        "net_positive": positive, "portfolio_pass": fit, "rules_pass": rules, "score_pass": score,
        "model_review": model, "validated_review": validated, "rechecked": check is not None,
        "recheck_positive": check.net_usdc > 0 if check else None,
        "recheck_block": check.block if check else None, "recheck_error": collection_error,
        "confirmed": confirmed, "sent": sent,
    }
    AUDIT_DIR.mkdir(mode=0o700, parents=True, exist_ok=True)
    with (AUDIT_DIR / "dex_alerts.jsonl").open("a") as stream:
        stream.write(json.dumps(row, allow_nan=False) + "\n")
    return row
