"""Fast, deterministic, zero-GPU, zero-network unit tests for AlphaLock core invariants."""
from __future__ import annotations

import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import sys
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from src.alpha_score import compute_catalyst_score, quantify_bundle_alpha
from src.calculator import evaluate_general_portfolio_fit, evaluate_portfolio_fit, evaluate_snapshot
from src.edge_rules import EdgeRules, load_edge_rules, save_edge_rules
from src.interfaces import EdgeScorer, load_user_plugin_scorer
from src.memory_engine import classify_outcome
from src.oms_bridge import summarize_trades
from src.validator import validate_and_build_card


SAMPLE_RAW_BLOCK = {
    "b": 66205625,
    "t": 1764895500,
    "base": 1_000_000,
    "l1": 500_000_000_000,
    "U1": [2958435948276511780510940, 97600000, 97500000, 976000000, 974000000],
    "U5": [2958435948276511780510940, 97650000, 97620000, 977000000, 973000000],
    "P1": [2958435948276511780510940, 97520000, 97480000, 975800000, 973500000],
    "P5": [2958435948276511780510940, 97610000, 97490000, 976500000, 973200000],
}


class TestCoreInvariants(unittest.TestCase):
    def test_deterministic_dex_math_and_size_divergence(self) -> None:
        calc = evaluate_snapshot(SAMPLE_RAW_BLOCK)
        self.assertEqual(calc["block"], 66205625)
        fit_small = evaluate_portfolio_fit(calc, {"order_size_weth": 0.07, "max_position_usd": 2500.0, "min_net_edge_usd": 0.01})
        fit_large = evaluate_portfolio_fit(calc, {"order_size_weth": 0.70, "max_position_usd": 5000.0, "min_net_edge_usd": 0.01})
        self.assertTrue(fit_small["fits_portfolio"])
        self.assertFalse(fit_large["fits_portfolio"])

    def test_universal_alpha_score_respects_custom_edge_rules_and_oms(self) -> None:
        bundle = {
            "snapshot_id": "stocks-test-1",
            "asset_class": "stocks",
            "block": 1000,
            "observed_utc": "2026-12-19T00:00:00+00:00",
            "instruments": [
                {"asset_class": "stocks", "symbol": "NVDA", "name": "NVIDIA", "price": 141.22, "change_pct": 8.0, "range_5d_low": 127.0, "range_5d_high": 141.22},
                {"asset_class": "stocks", "symbol": "AAPL", "name": "Apple", "price": 337.76, "change_pct": 9.0, "range_5d_low": 310.0, "range_5d_high": 337.76},
            ],
            "social_feed": {"posts": []},
        }
        portfolio = {"max_position_usd": 2500.0, "min_move_pct_for_review": 1.5, "holdings": {}}
        fit = evaluate_general_portfolio_fit(bundle["instruments"], portfolio)

        # Custom mean_reversion + require_catalyst + AAPL restricted in OMS + NVDA custom orderbook spread 4.0 bps
        rules = EdgeRules(style="mean_reversion", min_edge_bps=10.0, min_edge_to_cost_ratio=2.0, require_catalyst_for_high_conviction=True)
        oms = {
            "oms_state": {"restricted_symbols": ["AAPL"]},
            "orderbook": {"NVDA": {"spread_bps": 4.0}},
        }
        am = quantify_bundle_alpha(bundle, fit, portfolio, rules=rules, oms_context=oms)
        self.assertEqual(am["edge_style"], "mean_reversion")
        self.assertIn("NVDA", am["instrument"])  # AAPL was restricted by OMS so NVDA ranks #1
        self.assertEqual(am["direction"], "MEAN_REVERSION_SHORT")
        self.assertEqual(am["modeled_cost_bps"], 4.0)
        # Because catalyst_score == 0.0 and require_catalyst_for_high_conviction == True, tier cannot be HIGH
        self.assertEqual(am["conviction_tier"], "MEDIUM")

    def test_validator_never_upgrades_failed_edge_or_wrong_block(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            cards_dir = Path(tmp) / "cards"
            mem_dir = Path(tmp) / "memory"
            cards_dir.mkdir()
            mem_dir.mkdir()
            bundle = {
                "snapshot_id": "stocks-test-2",
                "asset_class": "stocks",
                "block": 12345,
                "observed_utc": "2026-12-19T00:00:00+00:00",
            }
            fit = {"mode": "multi-asset", "fits_portfolio": False, "reasons": ["Below threshold"]}
            tampered = json.dumps({"snapshot_id": "stocks-test-2", "block": 99999, "verdict": "REVIEW", "summary": "Fake positive"})
            with mock.patch("src.validator.CARDS_DIR", cards_dir), mock.patch("src.validator.MEMORY_DIR", mem_dir):
                card = validate_and_build_card(bundle, fit, tampered, {"model_id": "test"})
            self.assertEqual(card["verdict"], "REJECT")
            self.assertTrue(card["rejected_by_validator"])
            self.assertGreaterEqual(len(card["validator_flags"]), 2)

    def test_outcome_classification_and_catalyst_aggregation(self) -> None:
        self.assertEqual(classify_outcome("REVIEW", 25.0), "HIT")
        self.assertEqual(classify_outcome("REVIEW", -10.0), "FALSE_POSITIVE")
        self.assertEqual(classify_outcome("REJECT", -5.0), "CORRECT_REJECT")
        self.assertEqual(classify_outcome("REJECT", 30.0), "MISSED_OPPORTUNITY")

        cat = compute_catalyst_score({
            "posts": [
                {"triage": {"relevance": "high_catalyst", "sentiment": "bullish", "flagged_hostile": False}},
                {"triage": {"relevance": "operational_risk", "sentiment": "bearish", "flagged_hostile": False}},
                {"triage": {"flagged_hostile": True}},
            ]
        })
        self.assertEqual(cat["high_catalyst_count"], 1)
        self.assertEqual(cat["risk_count"], 1)
        self.assertEqual(cat["hostile_count"], 1)
        self.assertAlmostEqual(cat["catalyst_score"], 0.1, places=3)

    def test_trade_summary_and_user_plugin_loader(self) -> None:
        summary = summarize_trades([
            {"symbol": "NVDA", "pnl_usd": -50.0},
            {"symbol": "CL=F", "pnl_usd": 150.0},
        ])
        self.assertEqual(summary["count"], 2)
        self.assertEqual(summary["win_rate"], 0.5)
        self.assertEqual(summary["total_pnl_usd"], 100.0)

        with tempfile.TemporaryDirectory() as tmp:
            pdir = Path(tmp)
            (pdir / "custom_factor.py").write_text(
                "class MyScorer:\n"
                "    name = 'custom_factor'\n"
                "    def score(self, bundle, portfolio_fit, portfolio, oms_context=None):\n"
                "        return {'alpha_score': 88.0, 'expected_edge_bps': 42.0, 'conviction_tier': 'HIGH'}\n"
                "SCORER = MyScorer()\n"
            )
            scorer = load_user_plugin_scorer("custom_factor", plugins_dir=pdir)
            self.assertIsNotNone(scorer)
            self.assertIsInstance(scorer, EdgeScorer)
            res = scorer.score({}, {}, {})
            self.assertEqual(res["alpha_score"], 88.0)


if __name__ == "__main__":
    unittest.main()
