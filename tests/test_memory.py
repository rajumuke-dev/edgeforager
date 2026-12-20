"""Offline tests for which outcomes are allowed to teach the analyst."""
from __future__ import annotations

import datetime as dt
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from src import memory_engine as mem, watch
from src.alpha_score import quantify_general_alpha
from src.edge_rules import EdgeRules


def iso(ts):
    return dt.datetime.fromtimestamp(ts, dt.timezone.utc).isoformat()


class TestResearchMemory(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        self.cards, self.ledger = root / "cards", root / "memory"
        self.cards.mkdir()
        self.ledger.mkdir()
        self.enterContext(patch.multiple(
            mem, CARDS_DIR=self.cards, MEMORY_DIR=self.ledger, ANALYST_HOME=root / "openclaw",
            SETTLEMENTS_PATH=self.ledger / "settlements.jsonl",
            LESSONS_PATH=self.ledger / "lessons.jsonl", ensure_dirs=lambda: None,
        ))
        self.enterContext(patch.object(watch, "CARDS_DIR", self.cards))

        self.t = 1_797_631_199
        self.quote = {
            "asset_class": "commodities", "symbol": "NG=F", "venue": "futures-energy",
            "price": 3.571, "change_pct": 5.0, "observed_ts": self.t,
            "currency": "USD", "name": "Untrusted feed text",
        }
        self.metrics = quantify_general_alpha(
            {"asset_class": "all", "instruments": [self.quote]},
            {"fits_portfolio": True}, {}, rules=EdgeRules(),
        )
        self.card = {
            "card_id": "card-a", "snapshot_id": "first", "strategy_id": "watch",
            "asset_class": "all", "source_mode": mem.LIVE_SOURCE,
            "created_utc": iso(self.t + 20), "first_seen_utc": iso(self.t + 5),
            "alpha_metrics": self.metrics, "verdict": "REVIEW", "rejected_by_validator": False,
            "block": 92_000_000,  # Mixed snapshot with Base block and Yahoo instruments.
        }
        self.later = {
            "asset_class": "all", "snapshot_id": "second", "source_mode": mem.LIVE_SOURCE,
            "first_seen_utc": iso(self.t + 100), "block": 92_000_012,
            "instruments": [{**self.quote, "observed_ts": self.t + 95, "price": 3.4}],
        }

    def save(self, **changes):
        card = {**self.card, **changes}
        (self.cards / f"{card['card_id']}.json").write_text(json.dumps(card))
        return card["card_id"]

    def test_same_close_missing_old_future_early_and_wrong_quote_stay_pending(self):
        self.save()
        self.assertEqual(self.metrics["ranked_universe"][0]["observed_ts"], self.t)
        for changes in (
            self.quote, {"observed_ts": None}, {"observed_ts": self.t - 1},
            {"observed_ts": self.t + 101}, {"observed_ts": self.t + 79},
            {"symbol": "CL=F"}, {"venue": "other"}, {"currency": "EUR"},
            {"price": None}, {"price": float("nan")}, {"price": 0.0},
        ):
            with self.subTest(changes=changes):
                update = {**self.later["instruments"][0], **changes}
                self.assertEqual(watch.auto_settle_open_cards({**self.later, "instruments": [update]}), [])
        self.assertEqual(watch.auto_settle_open_cards({
            **self.later, "first_seen_utc": iso(self.t + 24 * 3600),
        }), [])
        self.assertEqual(watch.auto_settle_open_cards({
            **self.later, "instruments": self.later["instruments"] * 2,
        }), [])
        self.assertEqual(mem.load_settlements(), [])

    def test_legacy_demo_wrong_strategy_unvalidated_and_nondirectional_never_graded(self):
        for changes in (
            {"strategy_id": "demo-test"}, {"source_mode": None}, {"source_mode": "archive"},
            {"strategy_id": "other"}, {"rejected_by_validator": True},
            {"verdict": "INSUFFICIENT_EVIDENCE"}, {"created_utc": None},
            {"verdict": "REJECT", "model_verdict": "INSUFFICIENT_EVIDENCE"},
        ):
            with self.subTest(changes=changes):
                self.save(**changes)
                self.assertEqual(watch.auto_settle_open_cards(self.later), [])
        self.save(strategy_id="demo-test")
        self.assertEqual(watch.auto_settle_open_cards(self.later, "demo-test"), [])
        for direction in ("EVENT_WATCH", "FLAT", None):
            self.metrics["ranked_universe"][0]["direction"] = direction
            self.save()
            self.assertEqual(watch.auto_settle_open_cards(self.later), [])

    def test_verified_live_outcomes_scoped_by_availability_strategy_and_asset(self):
        self.save()
        self.save(card_id="card-b")  # Same market event in another watch cycle.
        results = watch.auto_settle_open_cards(self.later)
        self.assertEqual(len(results), 1)
        settled = results[0]["settlement"]
        self.assertEqual(settled["outcome_class"], "FALSE_POSITIVE")
        self.assertEqual(settled["asset_class"], "commodities")
        self.assertNotIn("Untrusted feed", Path(results[0]["memory_md"]).read_text())
        self.assertEqual(watch.auto_settle_open_cards(self.later), [])
        self.assertEqual(mem.compute_track_record()["total_settled"], 1)
        available = mem.utc_seconds(settled["settled_utc"])
        args = dict(asset_class="all", strategy_id="watch", source_mode=mem.LIVE_SOURCE,
                    cutoff_block=92_000_090, cutoff_utc=iso(available + 1))
        visible = mem.build_recall_bundle(**args)
        self.assertEqual(visible["track_record"]["false_positives"], 1)
        self.assertEqual(visible["all_lessons_count"], 1)
        for changes in ({"cutoff_utc": iso(available - 1)}, {"cutoff_utc": None},
                        {"asset_class": "stocks"}, {"strategy_id": "other"}, {"source_mode": "archive"}):
            with self.subTest(changes=changes):
                view = mem.build_recall_bundle(**{**args, **changes})
                self.assertEqual(view["track_record"]["total_settled"], 0)
                self.assertFalse(view["relevant_lessons"])
                self.assertFalse(view["settled_records"])

    def test_newer_exchange_timestamp_can_confirm_an_unchanged_price(self):
        self.save()
        self.later["instruments"][0]["price"] = self.quote["price"]
        self.later["instruments"][0]["observed_ts"] = self.t + 80
        settled = watch.auto_settle_open_cards(self.later)[0]["settlement"]
        self.assertEqual(settled["realized_edge_bps"], -5.0)

    def test_bedrock_settlement_leaves_local_workspace_untouched(self):
        local = mem.sync_openclaw_memory_md()
        local.write_text("local marker")
        self.save(runtime={"backend": "bedrock"})
        result, = watch.auto_settle_open_cards(self.later)
        self.assertEqual(Path(result["memory_md"]), self.ledger / "bedrock-live/MEMORY.md")
        self.assertEqual(local.read_text(), "local marker")
        replay = mem.sync_openclaw_memory_md(mem.build_recall_bundle(source_mode="archive"), bedrock=True)
        self.assertEqual(replay.parent, self.ledger / "bedrock-replay")

    def test_future_replay_results_are_absent_from_all_model_inputs(self):
        production = mem.sync_openclaw_memory_md()
        initial = production.read_text()
        cid = self.save(
            strategy_id="demo-small", asset_class="crypto", source_mode="pinned-openshell-a", block=100,
            alpha_metrics={"expected_edge_bps": 6.0, "direction": "CROSS_VENUE_ARB"},
            authoritative_numbers={"route": {"buy_pool": "P1", "sell_pool": "U5"}, "matched_size_weth": 0.07},
        )
        with patch.object(mem, "load_archived_block", return_value={"b": 105}), \
                patch.object(mem, "evaluate_route", return_value={"buy_usdc": 100, "net_usdc": -0.06}):
            result = mem.settle_dex_follow_block(cid, 5)
            with self.assertRaisesRegex(ValueError, "already settled"):
                mem.settle_dex_follow_block(cid, 5)
            with self.assertRaises(ValueError):
                mem.settle_dex_follow_block(cid, 0)
        self.assertEqual(result["settlement"]["available_block"], 105)
        self.assertEqual(production.read_text(), initial)
        self.assertIn("FALSE_POSITIVE", Path(result["memory_md"]).read_text())
        self.assertEqual(mem.compute_track_record()["total_settled"], 0)
        args = dict(strategy_id="demo-small", source_mode="pinned-openshell-a")
        for block in (101, 105):
            view = mem.build_recall_bundle(cutoff_block=block, **args)
            self.assertFalse(view["settled_records"])
            self.assertFalse(view["relevant_lessons"])
            self.assertEqual(view["track_record"]["total_settled"], 0)
            self.assertNotIn("FALSE_POSITIVE", mem.sync_openclaw_memory_md(view).read_text())
        visible = mem.build_recall_bundle(cutoff_block=106, **args)
        self.assertEqual(visible["all_lessons_count"], 1)
        self.assertEqual(visible["track_record"]["total_settled"], 1)
        self.assertNotIn("settled_utc", visible["settled_records"][0])
        self.assertEqual(visible["settled_records"][0]["available_block"], 105)

    def test_manual_and_legacy_rows_are_audit_only(self):
        cid = self.save()
        row = mem.settle_card_outcome(cid, -5, custom_lesson="not verified", later_ref="block:1")
        self.assertIsNone(row["lesson"])
        self.assertEqual(row["settlement"]["verification"], "manual")
        self.assertNotIn("not verified", Path(row["memory_md"]).read_text())
        with mem.SETTLEMENTS_PATH.open("a") as stream:
            stream.write(json.dumps({"card_id": "old", "block": 1, "outcome_class": "HIT"}) + "\n")
        self.assertEqual(len(mem.load_settlements()), 2)
        self.assertEqual(mem.compute_track_record()["total_settled"], 0)
        self.assertFalse(mem.load_lessons())


if __name__ == "__main__":
    unittest.main()
