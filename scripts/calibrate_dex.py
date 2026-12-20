"""Offline reproduction of the Base WETH/USDC calibration and forward replay.

Run python3 scripts/calibrate_dex.py [--archive ../dex-lab]. By default the
checked-in calibration must match the training data. No user settings, model,
wallet, RPC or notification channel are used.
"""
from __future__ import annotations

import argparse
import json
import math
from dataclasses import asdict
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

from src.alpha_score import dex_scale, quantify_base_dex_alpha
from src.calculator import (
    FIXED_SIZES_WETH, evaluate_live_snapshot, evaluate_portfolio_fit,
    evaluate_snapshot, size_key_weth,
)
from src.config import PortfolioProfile
from src.edge_rules import EdgeRules

CONFIG = ROOT / "config/dex-calibration.json"
GRID = ("maker-study/older/older.jsonl", "probability/archive/prior.jsonl",
        "earlier.jsonl", "quotes.jsonl")
SPLIT_TS = 1795179600  # 2026-11-20 13:00 UTC, shared endpoint belongs to replay
OFFSETS = (1, 5, 25, 75, 300)
QUANTILE = 0.9999


def read_blocks(archive: Path, files: tuple[str, ...]) -> dict[int, dict]:
    blocks = {}
    for name in files:
        with (archive / name).open() as stream:
            for line in stream:
                if line.strip():
                    row = json.loads(line)
                    if blocks.setdefault(row["b"], row) != row:
                        raise ValueError(f"Conflicting observations at block {row['b']}")
    return blocks


def load_grid(archive: Path) -> tuple[list[dict], list[dict]]:
    rows = sorted(read_blocks(archive, GRID).values(), key=lambda r: r["b"])
    train = [r for r in rows if r["t"] < SPLIT_TS]
    forward = [r for r in rows if r["t"] >= SPLIT_TS]
    # 15-minute cadence, allowing a one-second block timestamp transition.
    if (len(train) != 9408 or len(forward) != 2689 or forward[0]["t"] != SPLIT_TS
            or any(b["t"] - a["t"] not in (900, 901) for a, b in zip(rows, rows[1:]))):
        raise ValueError("Expected the complete August–December 2026 15-minute archive")
    return train, forward


def calibrate(train: list[dict]) -> dict:
    sizes = {}
    for size in FIXED_SIZES_WETH:
        key = size_key_weth(size)
        edges = []
        for row in train:
            leg = evaluate_live_snapshot(row, size)["sizes"][key]
            edges.append(10_000 * leg["net_usdc"] / leg["buy_usdc"])
        edges.sort()
        sizes[key] = {
            "reference_bps": edges[math.ceil(len(edges) * QUANTILE) - 1],
            "positive_net": sum(x > 0 for x in edges),
        }
    return {
        "schema_version": 1,
        "train_start_ts": train[0]["t"],
        "train_end_ts": train[-1]["t"],
        "observations": len(train),
        "nearest_rank_quantile": QUANTILE,
        "sizes": sizes,
    }


def screen(calc: dict, portfolio: dict, rules: EdgeRules) -> dict:
    fit = evaluate_portfolio_fit(calc, portfolio)
    metrics = quantify_base_dex_alpha({"deterministic_calc": calc}, fit, portfolio, rules)
    return {
        "block": calc["block"], "timestamp": calc["timestamp"],
        "net_usdc": fit["net_usdc"], "fits": fit["fits_portfolio"],
        "edge_rules": metrics["conviction_tier"] != "NO_EDGE",
        "score": metrics["alpha_score"],
    }


def replay(rows: list[dict], follow: dict[int, dict], size: float) -> dict:
    """Cumulative gates. Look up only the original route at each later block."""
    portfolio = asdict(PortfolioProfile(order_size_weth=size))
    rules = EdgeRules()
    key = size_key_weth(size)
    scale, method = dex_scale(rows[0]["t"], key, rules.min_edge_bps)
    gates = dict(positive_net=0, fits=0, edge_rules=0, score_gte_70=0,
                 repeat_observed=0, repeat_score_gte_70=0)
    checks = {offset: dict(observed=0, positive_net=0) for offset in OFFSETS}
    candidates = []
    over_ten = 0
    for raw in rows:
        calc = evaluate_live_snapshot(raw, size)
        leg = calc["sizes"][key]
        if leg["net_usdc"] <= 0:
            continue
        first = screen(calc, portfolio, rules)
        gates["positive_net"] += 1
        gates["fits"] += first["fits"]
        gates["edge_rules"] += first["edge_rules"]
        eligible = first["edge_rules"] and first["score"] >= 70
        gates["score_gte_70"] += eligible
        over_ten += first["edge_rules"] and leg["net_usdc"] * 10_000 >= 10 * leg["buy_usdc"]

        route = (leg["buy_pool"], leg["sell_pool"])
        later = {}
        for offset in OFFSETS:
            quote = follow.get(raw["b"] + offset)
            if quote is None:
                continue  # Missing re-quotes are unknown, not observed losses.
            if quote["t"] < raw["t"]:
                raise ValueError(f"Time went backwards at block {quote['b']}")
            if offset == 300 and quote["t"] - raw["t"] != 60:
                raise ValueError(f"Not a 60-second quote at block {quote['b']}")
            repeat = evaluate_snapshot(quote, forced_route=route)
            checks[offset]["observed"] += 1
            checks[offset]["positive_net"] += repeat["sizes"][key]["net_usdc"] > 0
            if eligible:
                later[offset] = screen(repeat, portfolio, rules)
        if eligible:
            final = later.get(300)
            gates["repeat_observed"] += final is not None
            if final and final["edge_rules"] and final["score"] >= 70:
                gates["repeat_score_gte_70"] += 1
            candidates.append({"route": route, "initial": first, "follow_by_block_offset": later})
    return {
        "edge_scale_bps": scale, "scale_method": method,
        "gates": gates, "edge_rules_with_10_bps_floor": over_ten,
        "model_reviews": None, "validated_reviews": None, "delivered": None,
        "positive_fraction_at_60s": (checks[300]["positive_net"] / checks[300]["observed"]
                                     if checks[300]["observed"] else None),
        "follow_up_of_all_positive_quotes": checks, "score_gte_70_candidates": candidates,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive", type=Path, default=ROOT.parent / "dex-lab")
    parser.add_argument("--write-calibration", action="store_true",
                        help="Replace config/dex-calibration.json with the training-only fit.")
    args = parser.parse_args()
    try:
        train, forward = load_grid(args.archive)
        # Selected re-quotes must never affect the distribution or signal frequency.
        follow = read_blocks(args.archive, ("follow.jsonl",))
    except (OSError, ValueError) as exc:
        parser.error(f"Verify --archive points to the complete dex-lab archive. {exc}")
    calibration = calibrate(train)
    if args.write_calibration:
        CONFIG.write_text(json.dumps(calibration, indent=2) + "\n")
    elif not CONFIG.exists() or json.loads(CONFIG.read_text()) != calibration:
        parser.error("Training data differs from config. Verify archive before --write-calibration.")
    report = {
        "calibration": calibration,
        "forward_start_ts": forward[0]["t"], "forward_end_ts": forward[-1]["t"],
        "observations": len(forward),
        "sizes": {size_key_weth(size): replay(forward, follow, size) for size in FIXED_SIZES_WETH},
        "limitations": [
            "Historical replay with default portfolio and rules. No social feed or model review.",
            "Quotes include modeled gas. Repeated observations do not establish continuous availability or fills.",
            "No live freshness check, notification delivery or realized profit measurement.",
        ],
    }
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
