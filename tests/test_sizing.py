"""Exercise the portfolio checks against the public Base demo snapshot."""
import argparse
import json
import math
from pathlib import Path
import unittest

from src.cli import _parse_order_size
from src.config import UserProfile
from src.calculator import (
    evaluate_live_snapshot,
    evaluate_portfolio_fit,
    evaluate_snapshot,
    size_key_weth,
    validate_order_size_weth,
)


class ExactSizingTests(unittest.TestCase):
    def setUp(self):
        archive = Path(__file__).resolve().parents[1] / "config/replay/quotes.jsonl"
        self.calc = evaluate_snapshot(json.loads(archive.read_text().splitlines()[0]))

    def fit(self, **overrides):
        return evaluate_portfolio_fit(self.calc, {"order_size_weth": 0.07, **overrides})

    def test_missing_saved_size_and_rounded_cli_input_are_rejected(self):
        profile = UserProfile.from_dict({"portfolio": {"holdings": {"USDC": 1000}}})
        with self.assertRaises(ValueError):
            evaluate_portfolio_fit(self.calc, profile.to_dict()["portfolio"])
        for text in ("0.070000000000000001", "0.3", "NaN", "inf", "bad"):
            with self.assertRaises(argparse.ArgumentTypeError):
                _parse_order_size(text)
        self.assertEqual(_parse_order_size("0.70"), 0.7)

    def test_loading_a_profile_cannot_invent_a_balance(self):
        profile = UserProfile.from_dict({"portfolio": {"order_size_weth": 0.07}})
        fit = evaluate_portfolio_fit(self.calc, profile.to_dict()["portfolio"])
        self.assertEqual(fit["usdc_balance_status"], "unknown")

    def test_shared_route_uses_the_exact_quote_for_each_size(self):
        self.assertEqual(self.calc["route"], {"buy_pool": "P1", "sell_pool": "U5"})
        for size, key, edge, verdict in ((0.07, "0.07", 0.058577, "REVIEW"), (0.70, "0.70", -0.265504, "REJECT")):
            with self.subTest(size=size):
                fit = self.fit(order_size_weth=size)
                self.assertEqual(size_key_weth(size), key)
                self.assertEqual(fit["matched_size_weth"], size)
                self.assertEqual(fit["net_usdc"], edge)
                self.assertEqual(fit["recommended_verdict"], verdict)

    def test_live_route_depends_on_private_size_but_both_legs_use_that_route(self):
        archive = Path(__file__).resolve().parents[1] / "config/replay/follow.jsonl"
        raw = next(row for row in map(json.loads, archive.read_text().splitlines()) if row["b"] == 66205626)
        small = evaluate_live_snapshot(raw, 0.07)
        large = evaluate_live_snapshot(raw, 0.70)
        self.assertEqual(small, evaluate_snapshot(raw))
        self.assertEqual(small["route"], {"buy_pool": "P1", "sell_pool": "U1"})
        self.assertEqual(large["route"], {"buy_pool": "U5", "sell_pool": "P1"})
        for quote in large["sizes"].values():
            self.assertEqual((quote["buy_pool"], quote["sell_pool"]), ("U5", "P1"))
        self.assertGreater(large["sizes"]["0.70"]["net_usdc"], small["sizes"]["0.70"]["net_usdc"])
        self.assertFalse(large["sizes"]["0.70"]["clears_costs"])

    def test_missing_unsupported_or_non_numeric_sizes_have_no_match(self):
        with self.assertRaises(ValueError):
            evaluate_portfolio_fit(self.calc, {})
        for value in (0.30, 0, -0.07, math.nextafter(0.07, 1), 0.70001, None, True, False,
                      [], {}, "0.07", math.inf, -math.inf, math.nan):
            with self.subTest(size=value):
                with self.assertRaises(ValueError):
                    validate_order_size_weth(value)
                with self.assertRaises(ValueError):
                    evaluate_live_snapshot({}, value)
                with self.assertRaises(ValueError):
                    self.fit(order_size_weth=value)

    def test_mismatched_quoted_size_is_rejected(self):
        self.calc["sizes"]["0.07"]["size_weth"] = 0.70
        with self.assertRaises(ValueError):
            self.fit()

    def test_unknown_balance_can_be_reviewed_but_is_not_confirmed(self):
        for fit in (self.fit(), self.fit(holdings={}), self.fit(holdings={"WETH": 0.3})):
            self.assertEqual(fit["usdc_balance_status"], "unknown")
            self.assertTrue(fit["fits_portfolio"])
            self.assertIn("not been verified", " ".join(fit["reasons"]))

    def test_explicit_zero_and_bad_balances_block_review(self):
        for balance in (0, 0.0, None, False, True, -5, "1000", [], {}, math.inf, -math.inf, math.nan):
            with self.subTest(balance=balance):
                fit = self.fit(holdings={"USDC": balance})
                self.assertEqual(fit["usdc_balance_status"],
                                 "insufficient" if type(balance) in (int, float) and balance == 0 else "invalid")
                self.assertEqual(fit["recommended_verdict"], "REJECT")
                self.assertFalse(fit["fits_portfolio"])
        for holdings in (None, [], "USDC"):
            self.assertEqual(self.fit(holdings=holdings)["usdc_balance_status"], "invalid")

    def test_limit_and_balance_checks_use_micro_usdc_precision(self):
        quote = 97.529156
        self.assertEqual(self.fit()["notional_usd"], quote)
        for amount, allowed in ((97.529155, False), (quote, True), (97.529157, True)):
            with self.subTest(amount=amount):
                self.assertEqual(self.fit(max_position_usd=amount)["fits_portfolio"], allowed)
                self.assertEqual(self.fit(holdings={"USDC": amount})["fits_portfolio"], allowed)
        # Also check a cost that rounds down to a whole cent.
        self.calc["sizes"]["0.07"]["buy_usdc"] = 97.530001
        self.assertFalse(self.fit(max_position_usd=97.53)["fits_portfolio"])
        self.assertFalse(self.fit(holdings={"USDC": 97.53})["fits_portfolio"])

    def test_malformed_limits_fail_closed(self):
        for amount in (-1, math.nan, math.inf, -math.inf, None, True, "25"):
            with self.subTest(amount=amount):
                self.assertFalse(self.fit(max_position_usd=amount)["fits_portfolio"])
                self.assertFalse(self.fit(min_net_edge_usd=amount)["fits_portfolio"])
