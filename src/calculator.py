"""Deterministic exact-size quote, fee, and portfolio-fit calculator.

Uses Decimal and integer token units so the LLM never invents prices or net edge.
"""
from __future__ import annotations

from decimal import Decimal as D
from statistics import median
from typing import Any

POOLS = ("U1", "U5", "P1", "P5")
FIXED_SIZES_WETH = (0.07, 0.70)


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


def evaluate_portfolio_fit(calc: dict[str, Any], portfolio: dict[str, Any]) -> dict[str, Any]:
    """Apply the user's private order size and risk limits locally."""
    target_weth = float(portfolio.get("order_size_weth", 0.07))
    size_key = "0.70" if abs(target_weth - 0.70) < abs(target_weth - 0.07) else "0.07"
    leg = calc["sizes"][size_key]
    notional_usd = round(leg["buy_usdc"], 2)
    max_pos = float(portfolio.get("max_position_usd", 2500.0))
    min_edge = float(portfolio.get("min_net_edge_usd", 0.01))
    holdings = portfolio.get("holdings", {})
    usdc_bal = float(holdings.get("USDC", 0.0))

    reasons = []
    if leg["net_usdc"] < min_edge:
        reasons.append(f"Net edge ({leg['net_usdc']:+.4f} USDC) is below min threshold ({min_edge:+.4f} USDC).")
    if notional_usd > max_pos:
        reasons.append(f"Notional (${notional_usd:.2f}) exceeds max_position_usd (${max_pos:.2f}).")
    if usdc_bal and notional_usd > usdc_bal:
        reasons.append(f"Notional (${notional_usd:.2f}) exceeds available USDC balance (${usdc_bal:.2f}).")

    recommended_verdict = "REVIEW" if not reasons else "REJECT"
    return {
        "matched_size_weth": float(size_key),
        "notional_usd": notional_usd,
        "net_usdc": leg["net_usdc"],
        "clears_costs": leg["clears_costs"],
        "fits_portfolio": len(reasons) == 0,
        "recommended_verdict": recommended_verdict,
        "reasons": reasons or [f"Clears modeled costs ({leg['net_usdc']:+.4f} USDC) and portfolio limits."],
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
