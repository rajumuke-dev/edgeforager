"""Universal deterministic edge & alpha quantification across all asset classes.

Normalizes every opportunity (stocks, commodities/oil/energy futures, prediction markets,
and crypto DEX routes) onto one consistent, auditable quantitative scale:
  - gross_edge_bps, modeled_cost_bps, expected_edge_bps (net)
  - edge_to_cost_ratio
  - catalyst_score (-1.0 to +1.0, derived from Nemotron Decision 8B social triage)
  - suggested_notional_usd & expected_pnl_usd (bounded by private PortfolioProfile)
  - alpha_score (0..100) & conviction_tier (HIGH | MEDIUM | LOW | NO_EDGE)

Computed 100% deterministically in Python outside the LLM so numbers can never be hallucinated.
"""
from __future__ import annotations

import json
import math
from functools import lru_cache
from typing import Any

from .calculator import size_key_weth
from .config import CONFIG_DIR

from .edge_rules import EdgeRules, load_edge_rules

# Tolerate delayed market feeds, but never grade a prior session's closing quote.
MAX_QUOTE_AGE_SECONDS = 20 * 60
SETTLEMENT_HORIZON_SECONDS = 60


def compute_catalyst_score(social_feed: dict[str, Any] | None) -> dict[str, Any]:
    """Deterministically aggregate Nemotron Decision 8B triage scores across unstructured posts."""
    posts = (social_feed or {}).get("posts") or []
    if not posts:
        return {"catalyst_score": 0.0, "high_catalyst_count": 0, "risk_count": 0, "hostile_count": 0}

    score_sum = 0.0
    high_cat = 0
    risk_cnt = 0
    hostile_cnt = 0

    for p in posts:
        tr = p.get("triage") or {}
        if tr.get("flagged_hostile"):
            hostile_cnt += 1
            continue
        rel = str(tr.get("relevance", "noise"))
        sent = str(tr.get("sentiment", "neutral"))
        if rel == "high_catalyst":
            high_cat += 1
            score_sum += 0.5 if sent == "bullish" else (-0.5 if sent == "bearish" else 0.2)
        elif rel == "operational_risk":
            risk_cnt += 1
            score_sum -= 0.4

    bounded = max(-1.0, min(1.0, round(score_sum, 3)))
    return {
        "catalyst_score": bounded,
        "high_catalyst_count": high_cat,
        "risk_count": risk_cnt,
        "hostile_count": hostile_cnt,
    }


@lru_cache(maxsize=1)
def _dex_calibration() -> dict[str, Any]:
    data = json.loads((CONFIG_DIR / "dex-calibration.json").read_text())
    if data["schema_version"] != 1 or not 0 < data["train_start_ts"] < data["train_end_ts"]:
        raise ValueError("Invalid DEX calibration")
    return data


def dex_scale(timestamp: int, size: str, min_edge_bps: float) -> tuple[float, str]:
    """Scale spread magnitude only. A rare quote is not a probability of execution."""
    data = _dex_calibration()
    if timestamp <= data["train_end_ts"]:
        return 50.0, "pre-calibration"
    row = data["sizes"][size]
    # Avoid rescaling an entire market from just one positive observation.
    if row["positive_net"] < 10:
        return 50.0, "sparse-history"
    reference = row["reference_bps"]
    if not 0 < reference < math.inf:
        raise ValueError("Invalid historical DEX edge reference")
    return max(1.0, min_edge_bps, reference), "base-quantile-v1"


def _composite_score(
    expected_edge_bps: float,
    edge_to_cost: float,
    liquidity_score: float,
    catalyst_score: float,
    fits_portfolio: bool,
    hostile_count: int,
    rules: EdgeRules | None = None,
    edge_scale_bps: float = 50.0,
) -> tuple[float, str]:
    """Compute a consistent 0..100 alpha_score using the user's custom EdgeRules weights & gates."""
    r = rules or EdgeRules()
    total_w = max(r.weight_edge + r.weight_cost_efficiency + r.weight_liquidity + r.weight_catalyst + r.weight_portfolio_fit, 1e-6)
    we = (r.weight_edge / total_w) * 100.0
    wc = (r.weight_cost_efficiency / total_w) * 100.0
    wl = (r.weight_liquidity / total_w) * 100.0
    wcat = (r.weight_catalyst / total_w) * 100.0
    wf = (r.weight_portfolio_fit / total_w) * 100.0

    edge_pts = max(0.0, min(we, (expected_edge_bps / edge_scale_bps) * we)) if expected_edge_bps > 0 else 0.0
    cost_pts = max(0.0, min(wc, (edge_to_cost - 1.0) * (wc / 2.0))) if edge_to_cost > 1.0 else 0.0
    liq_pts = max(0.0, min(wl, liquidity_score * wl))
    cat_pts = max(0.0, min(wcat, (wcat * 0.5) + catalyst_score * (wcat * 0.5)))
    fit_pts = wf if fits_portfolio else 0.0

    raw = round(edge_pts + cost_pts + liq_pts + cat_pts + fit_pts, 1)

    # Hard quantitative gates from user's EdgeRules
    if expected_edge_bps <= 0 or expected_edge_bps < r.min_edge_bps or edge_to_cost < r.min_edge_to_cost_ratio or not fits_portfolio:
        capped = min(raw, 25.0)
        return capped, "NO_EDGE"
    if hostile_count > 0:
        raw = max(0.0, round(raw - 15.0, 1))

    if raw >= 70.0 and (not r.require_catalyst_for_high_conviction or abs(catalyst_score) >= 0.2):
        tier = "HIGH"
    elif raw >= 45.0:
        tier = "MEDIUM"
    else:
        tier = "LOW"
    return raw, tier


def quantify_base_dex_alpha(
    bundle: dict[str, Any],
    portfolio_fit: dict[str, Any],
    portfolio: dict[str, Any],
    rules: EdgeRules | None = None,
) -> dict[str, Any]:
    """Quantify a Base DEX cross-venue route onto the universal AlphaMetrics schema."""
    r = rules or load_edge_rules()
    calc = bundle["deterministic_calc"]
    size_key = size_key_weth(portfolio_fit["matched_size_weth"])
    if size_key != size_key_weth(portfolio["order_size_weth"]):
        raise ValueError("Scoring size differs from portfolio size")
    scale, basis = dex_scale(calc["timestamp"], size_key, r.min_edge_bps)
    leg = calc["sizes"][size_key]
    notional = max(float(leg["buy_usdc"]), 1e-6)
    gross_usd = float(leg["sell_usdc"]) - float(leg["buy_usdc"])
    cost_usd = float(leg["gas_usdc"])
    net_usd = float(leg["net_usdc"])

    gross_bps = round((gross_usd / notional) * 10_000.0, 2)
    cost_bps = round((cost_usd / notional) * 10_000.0, 2)
    # Compare unrounded values. Display rounding must never lift a quote past a limit.
    net_bps = net_usd / notional * 10_000.0
    ratio = gross_usd / cost_usd if cost_usd > 0 else 0.0

    cat = compute_catalyst_score(bundle.get("social_feed"))
    liq_score = 0.85 if size_key == "0.07" else 0.65
    alpha_score, tier = _composite_score(
        expected_edge_bps=net_bps,
        edge_scale_bps=scale,
        edge_to_cost=ratio,
        liquidity_score=liq_score,
        catalyst_score=cat["catalyst_score"],
        fits_portfolio=bool(portfolio_fit["fits_portfolio"]),
        hostile_count=cat["hostile_count"],
        rules=r,
    )

    return {
        "schema_version": 1,
        "edge_style": r.style,
        "asset_class": "crypto",
        "instrument": f"WETH/USDC ({leg['buy_pool']}->{leg['sell_pool']} @ {size_key} WETH)",
        "direction": "CROSS_VENUE_ARB",
        "gross_edge_bps": gross_bps,
        "modeled_cost_bps": cost_bps,
        "expected_edge_bps": round(net_bps, 2),
        "edge_to_cost_ratio": round(ratio, 2),
        "score_basis": basis,
        "edge_scale_bps": scale,
        "suggested_notional_usd": round(notional, 2),
        "expected_pnl_usd": round(net_usd, 4),
        "catalyst_score": cat["catalyst_score"],
        "catalyst_detail": cat,
        "alpha_score": alpha_score,
        "conviction_tier": tier,
    }


def quantify_general_alpha(
    bundle: dict[str, Any],
    portfolio_fit: dict[str, Any],
    portfolio: dict[str, Any],
    rules: EdgeRules | None = None,
    oms_context: dict[str, Any] | None = None,
) -> dict[str, Any]:
    """Quantify stocks, oil/energy/metals futures, or prediction markets using the user's EdgeRules & OMS."""
    r = rules or load_edge_rules()
    oms = oms_context or {}
    restricted = set((oms.get("oms_state") or {}).get("restricted_symbols") or [])
    orderbook = oms.get("orderbook") or {}
    instruments = bundle.get("instruments") or []
    cat = compute_catalyst_score(bundle.get("social_feed"))
    max_pos = float(portfolio.get("max_position_usd", 2500.0))
    ac = bundle.get("asset_class", "multi-asset")

    if not instruments:
        return {
            "schema_version": 1,
            "asset_class": ac,
            "instrument": "none",
            "direction": "FLAT",
            "gross_edge_bps": 0.0,
            "modeled_cost_bps": 0.0,
            "expected_edge_bps": 0.0,
            "edge_to_cost_ratio": 0.0,
            "suggested_notional_usd": 0.0,
            "expected_pnl_usd": 0.0,
            "catalyst_score": cat["catalyst_score"],
            "catalyst_detail": cat,
            "alpha_score": 0.0,
            "conviction_tier": "NO_EDGE",
        }

    # Score every instrument deterministically and pick the highest-ranked candidate
    candidates = []
    for ins in instruments:
        sym = str(ins.get("symbol", ""))
        price = float(ins.get("price") or 0.0)
        chg_pct = float(ins.get("change_pct") or 0.0)
        ins_ac = str(ins.get("asset_class", ac))

        if ins_ac == "prediction-markets":
            vol = float(ins.get("volume_usd") or 0.0)
            liq = float(ins.get("liquidity_usd") or 0.0)
            # Modeled spread cost in bps based on liquidity depth
            cost_bps = 25.0 if liq >= 50_000 else (60.0 if liq >= 10_000 else 150.0)
            # Conservative dislocation proxy: liquidity-weighted catalyst alignment
            gross_bps = round(abs(cat["catalyst_score"]) * 80.0 + (20.0 if vol >= 100_000 else 0.0), 2)
            direction = "EVENT_WATCH"
            liq_score = min(1.0, liq / 100_000.0)
            range_pos = price
        else:
            # Equities & Commodities/Energy Futures
            low_5d = float(ins.get("range_5d_low") or price)
            high_5d = float(ins.get("range_5d_high") or price)
            span = max(high_5d - low_5d, 1e-6)
            range_pos = max(0.0, min(1.0, (price - low_5d) / span))
            # Modeled execution cost: prefer user's private orderbook spread if supplied, else EdgeRules default
            ob_sym = orderbook.get(sym) if isinstance(orderbook, dict) else None
            if isinstance(ob_sym, dict) and ob_sym.get("spread_bps") is not None:
                cost_bps = float(ob_sym["spread_bps"])
            else:
                cost_bps = r.futures_cost_bps if (ins_ac == "commodities" or sym in ("SPY", "XLE")) else r.equity_cost_bps
            gross_bps = round(min(120.0, abs(chg_pct) * 15.0), 2)
            if r.prefer_mean_reversion or r.style == "mean_reversion":
                direction = "MEAN_REVERSION_SHORT" if chg_pct > 0 else ("MEAN_REVERSION_LONG" if chg_pct < 0 else "FLAT")
            else:
                direction = "MOMENTUM_LONG" if chg_pct > 0 else ("MOMENTUM_SHORT" if chg_pct < 0 else "FLAT")
            liq_score = 0.90 if ins_ac in ("commodities", "stocks") else 0.70

        net_bps = round(gross_bps - cost_bps, 2)
        ratio = round(gross_bps / cost_bps, 2) if cost_bps > 0 else 0.0
        is_restricted = sym in restricted
        suggested_notional = 0.0 if is_restricted else (round(min(max_pos, max_pos * (0.5 if net_bps > 20 else 0.25)), 2) if net_bps > 0 else 0.0)
        expected_pnl = round(suggested_notional * (net_bps / 10_000.0), 2)

        score, tier = _composite_score(
            expected_edge_bps=net_bps,
            edge_to_cost=ratio,
            liquidity_score=liq_score,
            catalyst_score=cat["catalyst_score"],
            fits_portfolio=bool(portfolio_fit["fits_portfolio"]) and not is_restricted,
            hostile_count=cat["hostile_count"],
            rules=r,
        )
        candidates.append({
            "symbol": sym,
            "name": ins.get("name", sym),
            "asset_class": ins_ac,
            "venue": ins.get("venue"),
            "currency": ins.get("currency"),
            "market_id": ins.get("market_id"),
            "outcome_id": ins.get("outcome_id"),
            "observed_ts": ins.get("observed_ts"),
            "settlement_horizon_seconds": SETTLEMENT_HORIZON_SECONDS,
            "price": price,
            "change_pct": chg_pct,
            "range_5d_pos": round(range_pos, 3),
            "direction": direction,
            "gross_edge_bps": gross_bps,
            "modeled_cost_bps": cost_bps,
            "expected_edge_bps": net_bps,
            "edge_to_cost_ratio": ratio,
            "suggested_notional_usd": suggested_notional,
            "expected_pnl_usd": expected_pnl,
            "alpha_score": score,
            "conviction_tier": tier,
        })

    candidates.sort(key=lambda c: (c["alpha_score"], c["expected_edge_bps"]), reverse=True)
    best = candidates[0]
    return {
        "schema_version": 1,
        "edge_style": r.style,
        "asset_class": best["asset_class"],
        "instrument": f"{best['symbol']} ({best['name']})",
        "direction": best["direction"],
        "gross_edge_bps": best["gross_edge_bps"],
        "modeled_cost_bps": best["modeled_cost_bps"],
        "expected_edge_bps": best["expected_edge_bps"],
        "edge_to_cost_ratio": best["edge_to_cost_ratio"],
        "suggested_notional_usd": best["suggested_notional_usd"],
        "expected_pnl_usd": best["expected_pnl_usd"],
        "catalyst_score": cat["catalyst_score"],
        "catalyst_detail": cat,
        "alpha_score": best["alpha_score"],
        "conviction_tier": best["conviction_tier"],
        "ranked_universe": candidates,
    }


def quantify_bundle_alpha(
    bundle: dict[str, Any],
    portfolio_fit: dict[str, Any],
    portfolio: dict[str, Any],
    rules: EdgeRules | None = None,
    oms_context: dict[str, Any] | None = None,
) -> dict[str, Any]:
    """Single unified entrypoint to quantify edge across ANY asset class using user's EdgeRules & OMS."""
    r = rules or load_edge_rules()
    if bundle.get("deterministic_calc") and portfolio_fit.get("mode") != "multi-asset":
        return quantify_base_dex_alpha(bundle, portfolio_fit, portfolio, rules=r)
    return quantify_general_alpha(bundle, portfolio_fit, portfolio, rules=r, oms_context=oms_context)
