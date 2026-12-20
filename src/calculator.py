"""Deterministic exact-size quote, fee, and portfolio-fit calculator.

Uses Decimal and integer token units so the LLM never invents prices or net edge.
"""
from __future__ import annotations

import math
from decimal import Decimal as D
from statistics import median
from typing import Any

POOLS = ("U1", "U5", "P1", "P5")
FIXED_SIZES_WETH = (0.07, 0.70)


def validate_order_size_weth(value: Any) -> float:
    """Only the two public quote sizes have measured execution costs."""
    if type(value) not in (int, float) or value not in FIXED_SIZES_WETH:
        raise ValueError("order_size_weth must be exactly 0.07 or 0.70 WETH.")
    return float(value)


def size_key_weth(value: Any) -> str:
    return f"{validate_order_size_weth(value):.2f}"


def _valid_amount(value: Any) -> bool:
    return type(value) in (int, float) and 0 <= value < math.inf


def compute_gas_usdc(raw: dict[str, Any]) -> D:
    """Compute modeled 2-leg Base L2+L1 gas cost in USDC from archived/live block fields."""
    eth_usd = median((D(raw[k][0]) / D(2**96)) ** 2 * D(10**12) for k in POOLS)
    gas_eth = D(2) * (D(250_000) * (D(raw["base"]) + D(1_000_000)) + D(raw["l1"])) / D(10**18)
    return gas_eth * eth_usd


def best_cross_venue_route(raw: dict[str, Any], size_index: int = 0) -> tuple[int, str, str]:
    """Return (gross_usdc_micro, buy_pool, sell_pool) across distinct venues."""
    return max(
        (raw[sell][2 + size_index * 2] - raw[buy][1 + size_index * 2], buy, sell)
        for buy in POOLS
        for sell in POOLS
        if sell[0] != buy[0]
    )


def evaluate_route(raw: dict[str, Any], buy: str, sell: str, size_index: int) -> dict[str, Any]:
    buy_usdc = D(raw[buy][1 + 2 * size_index]) / D(10**6)
    sell_usdc = D(raw[sell][2 + 2 * size_index]) / D(10**6)
    gas_usdc = compute_gas_usdc(raw)
    net_usdc = sell_usdc - buy_usdc - gas_usdc
    return {
        "size_weth": FIXED_SIZES_WETH[size_index],
        "buy_pool": buy,
        "sell_pool": sell,
        "buy_usdc": round(float(buy_usdc), 6),
        "sell_usdc": round(float(sell_usdc), 6),
        "gas_usdc": round(float(gas_usdc), 6),
        "net_usdc": round(float(net_usdc), 6),
        "clears_costs": bool(net_usdc > 0),
    }


def evaluate_snapshot(raw: dict[str, Any], forced_route: tuple[str, str] | None = None) -> dict[str, Any]:
    """Deterministically evaluate both fixed sizes (0.07 and 0.70 WETH) at the same block."""
    if forced_route is None:
        _, buy, sell = best_cross_venue_route(raw, size_index=0)
    else:
        buy, sell = forced_route
    small = evaluate_route(raw, buy, sell, size_index=0)
    large = evaluate_route(raw, buy, sell, size_index=1)
    eth_usd = float(median((D(raw[k][0]) / D(2**96)) ** 2 * D(10**12) for k in POOLS))
    return {
        "block": int(raw["b"]),
        "timestamp": int(raw["t"]),
        "eth_usd_mid": round(eth_usd, 2),
        "route": {"buy_pool": buy, "sell_pool": sell},
        "sizes": {
            "0.07": small,
            "0.70": large,
        },
    }


def evaluate_live_snapshot(raw: dict[str, Any], size_weth: float) -> dict[str, Any]:
    """Select the best route locally for the requested size and compare both sizes on it."""
    index = FIXED_SIZES_WETH.index(validate_order_size_weth(size_weth))
    # Gas is the same across routes in this model, so gross and net rankings agree.
    _, buy, sell = best_cross_venue_route(raw, size_index=index)
    return evaluate_snapshot(raw, forced_route=(buy, sell))


def evaluate_portfolio_fit(calc: dict[str, Any], portfolio: dict[str, Any]) -> dict[str, Any]:
    """Apply the user's private order size and risk limits locally."""
    target_weth = portfolio.get("order_size_weth")
    leg = calc["sizes"][size_key_weth(target_weth)]
    if validate_order_size_weth(leg.get("size_weth")) != target_weth:
        raise ValueError("The quoted WETH size does not match the requested order.")
    # Keep all six USDC decimals. Rounding to cents can approve an underfunded order.
    notional_usd = leg["buy_usdc"]
    if not _valid_amount(notional_usd) or notional_usd == 0:
        raise ValueError("A positive, finite USDC quote is required.")
    max_pos = portfolio.get("max_position_usd", 2500.0)
    min_edge = portfolio.get("min_net_edge_usd", 0.01)
    holdings = portfolio.get("holdings", {})

    reasons = []
    if not _valid_amount(min_edge):
        reasons.append("min_net_edge_usd must be finite and nonnegative.")
    elif not leg["clears_costs"] or not 0 < leg["net_usdc"] < math.inf or leg["net_usdc"] < min_edge:
        reasons.append(f"Net edge ({leg['net_usdc']:+.6f} USDC) fails the cost or minimum edge check ({min_edge:.6f} USDC).")
    if not _valid_amount(max_pos) or max_pos == 0:
        reasons.append("max_position_usd must be finite and positive.")
    elif notional_usd > max_pos:
        reasons.append(f"Notional (${notional_usd:.6f}) exceeds max_position_usd (${max_pos:.6f}).")

    if not isinstance(holdings, dict) or ("USDC" in holdings and not _valid_amount(holdings["USDC"])):
        balance_status = "invalid"
        reasons.append("USDC balance must be a finite, nonnegative number.")
    elif "USDC" not in holdings:
        balance_status = "unknown"
    elif notional_usd > holdings["USDC"]:
        balance_status = "insufficient"
        reasons.append(f"Notional ({notional_usd:.6f} USDC) exceeds available USDC balance ({holdings['USDC']:.6f}).")
    else:
        balance_status = "sufficient"

    fits = not reasons
    if fits:
        reasons.append(f"Clears modeled costs ({leg['net_usdc']:+.6f} USDC) and position limit.")
    if balance_status == "unknown":
        reasons.append("USDC balance unavailable. Funding has not been verified.")
    return {
        "matched_size_weth": target_weth,
        "usdc_balance_status": balance_status,
        "notional_usd": notional_usd,
        "net_usdc": leg["net_usdc"],
        "clears_costs": leg["clears_costs"],
        "fits_portfolio": fits,
        "recommended_verdict": "REVIEW" if fits else "REJECT",
        "reasons": reasons,
    }


def evaluate_general_portfolio_fit(instruments: list[dict[str, Any]], portfolio: dict[str, Any]) -> dict[str, Any]:
    """Deterministic multi-asset screen across stocks, oil/energy futures, and prediction markets.

    Applies the trader's private holdings, max_position_usd, and min_move_pct_for_review locally.
    """
    max_pos = float(portfolio.get("max_position_usd", 2500.0))
    min_move = float(portfolio.get("min_move_pct_for_review", 1.5))
    holdings = portfolio.get("holdings", {})

    scored = []
    held_exposure = []
    for ins in instruments:
        sym = str(ins.get("symbol", ""))
        price = ins.get("price")
        chg = abs(float(ins.get("change_pct") or 0.0))
        vol = float(ins.get("volume_usd") or 0.0)
        qty = float(holdings.get(sym, 0.0))
        if qty and price is not None:
            held_exposure.append({"symbol": sym, "qty": qty, "mark_usd": round(qty * float(price), 2)})
        # For prediction markets, screen by liquidity/volume; for stocks/futures, screen by move %
        if ins.get("asset_class") == "prediction-markets":
            noteworthy = vol >= 50_000.0
        else:
            noteworthy = chg >= min_move
        scored.append({
            "symbol": sym,
            "name": ins.get("name"),
            "asset_class": ins.get("asset_class"),
            "price": price,
            "change_pct": ins.get("change_pct", 0.0),
            "noteworthy": noteworthy,
            "held_qty": qty,
        })

    noteworthy_items = [s for s in scored if s["noteworthy"]]
    top = max(scored, key=lambda s: abs(float(s.get("change_pct") or 0.0))) if scored else None

    reasons = []
    if not scored:
        reasons.append("No public market instruments collected.")
    elif not noteworthy_items:
        reasons.append(f"No instrument cleared the private min_move_pct_for_review ({min_move:.2f}%) or liquidity screen.")
    if max_pos <= 0:
        reasons.append("max_position_usd must be positive.")

    fits = len(reasons) == 0
    return {
        "mode": "multi-asset",
        "instrument_count": len(scored),
        "noteworthy_count": len(noteworthy_items),
        "top_mover": top,
        "held_exposure": held_exposure,
        "max_position_usd": max_pos,
        "min_move_pct_for_review": min_move,
        "fits_portfolio": fits,
        "recommended_verdict": "REVIEW" if fits else "REJECT",
        "reasons": reasons or [f"{len(noteworthy_items)} instrument(s) cleared private move/liquidity threshold within ${max_pos:.0f} max position."],
    }
