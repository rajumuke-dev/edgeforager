"""Exercise replay with the recorded Base quotes shipped in config/replay."""
import json
import tempfile
import unittest
from pathlib import Path

from scripts.calibrate_dex import ROOT, calibrate, read_blocks, replay, screen
from src.alpha_score import dex_scale
from src.calculator import evaluate_live_snapshot
from src.edge_rules import EdgeRules

ARCHIVE = ROOT / "config/replay"


class TestCalibrationReplay(unittest.TestCase):
    def test_reference_is_frozen_before_forward_period_and_never_replaces_user_floor(self):
        train_end = json.loads((ROOT / "config/dex-calibration.json").read_text())["train_end_ts"]
        self.assertEqual(dex_scale(train_end, "0.07", 5), (50.0, "pre-calibration"))
        self.assertAlmostEqual(dex_scale(train_end + 1, "0.07", 5)[0], 5.973934493475818)
        self.assertEqual(dex_scale(train_end + 1, "0.07", 10)[0], 10)
        self.assertEqual(dex_scale(train_end + 1, "0.70", 5), (50.0, "sparse-history"))

    def test_rules_use_unrounded_net_edge(self):
        raw = read_blocks(ARCHIVE, ("quotes.jsonl",))[66_205_625]
        calc = evaluate_live_snapshot(raw, 0.07)
        leg = calc["sizes"]["0.07"]
        exact = leg["net_usdc"] / leg["buy_usdc"] * 10000
        portfolio = {"order_size_weth": 0.07, "holdings": {"USDC": 2500}}
        self.assertTrue(screen(calc, portfolio, EdgeRules(min_edge_bps=exact - 0.00001))["edge_rules"])
        self.assertFalse(screen(calc, portfolio, EdgeRules(min_edge_bps=exact + 0.00001))["edge_rules"])

    def test_duplicate_boundary_counted_once_and_conflicts_rejected(self):
        grid = read_blocks(ARCHIVE, ("quotes.jsonl", "quotes.jsonl"))
        self.assertEqual(len(grid), 1)
        row = next(iter(grid.values()))
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "blocks.jsonl"
            path.write_text(json.dumps(row) + "\n" + json.dumps({**row, "t": row["t"] + 1}))
            with self.assertRaisesRegex(ValueError, "Conflicting"):
                read_blocks(path.parent, (path.name,))

    def test_sizes_fit_independently(self):
        # At this block the best large route differs from the best small one.
        block = read_blocks(ARCHIVE, ("follow.jsonl",))[66_205_626]
        sizes = calibrate([block])["sizes"]
        self.assertAlmostEqual(sizes["0.07"]["reference_bps"], -0.066975 * 10_000 / 97.502061)
        self.assertAlmostEqual(sizes["0.70"]["reference_bps"], -1.563724 * 10_000 / 975.661703)

    def test_repeat_uses_original_route_and_missing_is_unknown(self):
        rows = list(read_blocks(ARCHIVE, ("quotes.jsonl",)).values())
        follow = read_blocks(ARCHIVE, ("follow.jsonl",))
        full = replay(rows, follow, 0.07)
        self.assertEqual(full["gates"]["repeat_observed"], 1)
        self.assertEqual(full["gates"]["repeat_score_gte_70"], 0)
        follow.pop(66_205_925)
        report = replay(rows, follow, 0.07)
        self.assertEqual(report["edge_rules_with_10_bps_floor"], 0)
        self.assertEqual(report["gates"]["score_gte_70"], 1)
        self.assertEqual(report["gates"]["repeat_observed"], 0)
        checks = report["follow_up_of_all_positive_quotes"]
        self.assertEqual(checks[1], {"observed": 1, "positive_net": 0})
        self.assertEqual(checks[300], {"observed": 0, "positive_net": 0})
        candidate = report["score_gte_70_candidates"][0]
        self.assertEqual(candidate["route"], ("P1", "U5"))
        self.assertEqual(candidate["follow_by_block_offset"][1]["net_usdc"], -0.089846)
        self.assertEqual(replay(rows, follow, 0.70)["gates"]["positive_net"], 0)
