"""Exercise live settlement entirely offline, using recorded public Base quotes."""
from __future__ import annotations

import copy
import datetime as dt
from dataclasses import replace
import subprocess
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from src import cli, dex_alerts, memory_engine as mem, notifier, watch
from src.config import NotificationConfig, UserProfile
from src.alpha_score import quantify_base_dex_alpha
from src.calculator import evaluate_portfolio_fit, evaluate_snapshot
from src.edge_rules import EdgeRules


ARCHIVE = Path(__file__).resolve().parents[1] / "config/replay"
ENTRY = json.loads((ARCHIVE / "quotes.jsonl").read_text())
QUOTES = {row["b"]: row for row in map(json.loads, (ARCHIVE / "follow.jsonl").read_text().splitlines())}
EARLY, FOLLOW = QUOTES[66_205_650], QUOTES[66_205_925]


def iso(t):
    return dt.datetime.fromtimestamp(t, dt.timezone.utc).isoformat()


class TestLiveDex(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        self.cards, ledger = root / "cards", root / "memory"
        self.cards.mkdir()
        self.enterContext(patch.object(dex_alerts, "AUDIT_DIR", root / "audit"))
        ledger.mkdir()
        self.enterContext(patch.multiple(
            mem, CARDS_DIR=self.cards, MEMORY_DIR=ledger, ANALYST_HOME=root / "openclaw",
            SETTLEMENTS_PATH=ledger / "settlements.jsonl", LESSONS_PATH=ledger / "lessons.jsonl",
            ensure_dirs=lambda: None,
        ))
        self.enterContext(patch.object(watch, "CARDS_DIR", self.cards))
        self.clock = self.enterContext(patch.object(watch.time, "time", return_value=FOLLOW["t"] + 2))
        self.follow = {
            "source_mode": mem.LIVE_SOURCE, "asset_class": "crypto", "venue": "base-dex",
            "snapshot_id": "follow", "block": FOLLOW["b"], "raw_quotes": copy.deepcopy(FOLLOW),
            "observed_utc": iso(FOLLOW["t"]), "first_seen_utc": iso(FOLLOW["t"] + 1),
        }
        self.save()

    def save(self, size=0.07, label="REVIEW", **changes):
        calc = evaluate_snapshot(ENTRY)
        portfolio = {"order_size_weth": size, "holdings": {"USDC": 2500}}
        fit = evaluate_portfolio_fit(calc, portfolio)
        metrics = quantify_base_dex_alpha({"deterministic_calc": calc}, fit, portfolio, rules=EdgeRules())
        card = {
            "card_id": "card-a", "snapshot_id": "entry", "strategy_id": "watch",
            "source_mode": mem.LIVE_SOURCE, "asset_class": "crypto", "block": ENTRY["b"],
            "observed_utc": iso(ENTRY["t"]), "first_seen_utc": iso(ENTRY["t"] + 1),
            "created_utc": iso(ENTRY["t"] + 3), "alpha_metrics": metrics,
            "authoritative_numbers": {**fit, "mode": "base-dex", "route": calc["route"]},
            "verdict": label, "model_verdict": label, "rejected_by_validator": False,
            "validator_flags": [], **changes,
        }
        (self.cards / f"{card['card_id']}.json").write_text(json.dumps(card))
        return card

    def run_cycle(self, follow, label="REVIEW"):
        card = self.save(label=label)
        initial = {
            **self.follow, "snapshot_id": "entry", "block": ENTRY["b"], "raw_quotes": ENTRY,
            "observed_utc": card["observed_utc"], "first_seen_utc": card["first_seen_utc"],
        }
        config = NotificationConfig(mode="openclaw-channel", channel="telegram",
                                    target="123456789", scheduled_only=False)
        with patch.object(cli, "collect_live_in_openshell_a", side_effect=[initial, follow]) as collect, \
                patch.object(cli.time, "sleep"), patch.object(cli, "_analyze_bundle", return_value=(card, "B")), \
                patch.object(notifier, "_dispatch") as send:
            result = cli.run_single_cycle(UserProfile(notifications=config), live=True,
                                          strategy_id="watch", edge_rules=EdgeRules())
            self.assertEqual(collect.call_count, 2)
            self.assertEqual(collect.call_args.kwargs, {"asset_class": "crypto", "quotes_only": True})
            send.assert_not_called()
        return result

    def test_full_grid_refresh_uses_the_next_checkpoint_after_research(self):
        start = ENTRY["t"]
        for decision, refresh in ((20, 61), (86.30, 121), (103.24, 121), (155, 181),
                                  (210, 241), (265, 286), (290, 291)):
            with self.subTest(decision=decision), patch.object(cli.time, "sleep") as wait, \
                    patch.object(cli, "collect_live_in_openshell_a") as collect:
                self.clock.return_value = start + decision
                cli._collect_recheck(start)
                self.assertAlmostEqual(wait.call_args.args[0], refresh - decision, places=5)
                collect.assert_called_once_with(asset_class="crypto", quotes_only=True)

    def test_no_refresh_after_expiry_or_delayed_wakeup(self):
        start = ENTRY["t"]
        with patch.object(cli, "collect_live_in_openshell_a") as collect, patch.object(cli.time, "sleep"):
            self.clock.side_effect = [start + 301, start + 250, start + 301]
            for _ in range(2):
                with self.assertRaises(TimeoutError):
                    cli._collect_recheck(start)
            collect.assert_not_called()

    def test_four_minute_analysis_can_confirm_on_a_fresh_quote(self):
        # Simulate a gap that still clears costs at the last planned checkpoint.
        start = ENTRY["t"]
        initial = {**self.follow, "snapshot_id": "entry", "block": ENTRY["b"], "raw_quotes": ENTRY,
                   "observed_utc": iso(start), "first_seen_utc": iso(start + 1)}
        raw = {**ENTRY, "t": start + 286, "b": ENTRY["b"] + 1430}
        follow = {**self.follow, "raw_quotes": raw, "block": raw["b"],
                  "observed_utc": iso(raw["t"]), "first_seen_utc": iso(raw["t"] + 1)}
        self.clock.return_value = start + 1
        def analyze(*args):
            self.clock.return_value = start + 250
            return self.save(created_utc=iso(start + 250)), "B"
        def advance(delay):
            self.clock.return_value += delay + 1
        config = NotificationConfig(mode="openclaw-channel", channel="telegram", target="123456789")
        with patch.object(cli, "collect_live_in_openshell_a", side_effect=[initial, follow]) as collect, \
                patch.object(cli, "_analyze_bundle", side_effect=analyze), \
                patch.object(cli.time, "sleep", side_effect=advance) as wait, \
                patch.object(notifier, "STATE_DIR", self.cards.parent), \
                patch.object(notifier, "_send", return_value="sent") as send:
            result = cli.run_single_cycle(UserProfile(notifications=config), live=True,
                                          strategy_id="watch", edge_rules=EdgeRules())
            self.assertEqual(collect.call_count, 2)
            wait.assert_called_once_with(36)
            self.assertTrue(result["dex_screen"]["confirmed"])
            self.assertEqual(result["delivery"]["reason"], "sent")
            send.assert_called_once()

    def test_fresh_confirmation_cannot_extend_five_minute_deadline(self):
        start = ENTRY["t"]
        card = self.save(created_utc=iso(start + 250))
        check = dex_alerts.DexRecheck(card["card_id"], ENTRY["b"] + 1450, start + 290,
                                      "P1", "U5", 0.07, 0.01, True, 70)
        config = NotificationConfig(mode="openclaw-channel", channel="telegram", target="123456789")
        with patch.object(notifier, "STATE_DIR", self.cards.parent), \
                patch.object(notifier, "_send", return_value="sent") as send:
            self.clock.return_value = start + 300.01
            self.assertEqual(notifier.deliver_card(card, config, dex_check=check)["reason"], "stale-quote")
            self.clock.side_effect = [start + 299, start + 301]
            self.assertEqual(notifier.deliver_card(card, config, dex_check=check)["reason"], "stale-quote")
            send.assert_not_called()
            self.clock.side_effect = None
            self.clock.return_value = start + 300
            self.assertEqual(notifier.deliver_card(card, config, dex_check=check)["reason"], "sent")
            send.assert_called_once()

    def test_integrated_replay_loses_edge_after_positive_first_quote(self):
        result = self.run_cycle(self.follow)
        row = result["dex_screen"]
        self.assertEqual(row["stage"], "recheck-costs")
        self.assertTrue(row["score_pass"] and row["model_review"] and row["validated_review"])
        self.assertTrue(row["rechecked"])
        self.assertFalse(row["recheck_positive"] or row["confirmed"] or row["sent"])
        self.assertEqual(result["delivery"]["reason"], "recheck-failed")
        self.assertEqual(len(result["dex_settlements"]), 1)
        self.assertNotIn("123456789", (dex_alerts.AUDIT_DIR / "dex_alerts.jsonl").read_text())

    def test_timeout_does_not_teach_or_alert(self):
        result = self.run_cycle(TimeoutError("PRIVATE"))
        self.assertEqual(result["dex_screen"]["stage"], "missing-recheck")
        self.assertEqual(result["dex_screen"]["recheck_error"], "TimeoutError")
        self.assertEqual(result["delivery"]["reason"], "missing-recheck")
        self.assertEqual(mem.load_settlements(), [])

    def test_rejection_collects_identical_follow_up(self):
        result = self.run_cycle(self.follow, "REJECT")
        self.assertEqual(result["dex_screen"]["stage"], "model")
        self.assertEqual(len(result["dex_settlements"]), 1)

    def test_unfunded_decision_never_becomes_a_lesson_or_model_win(self):
        nums = self.save()["authoritative_numbers"]
        self.save(label="REJECT", authoritative_numbers={**nums, "usdc_balance_status": "insufficient",
                                                          "fits_portfolio": False})
        measurement = watch.auto_settle_live_dex(self.follow)[0]["settlement"]
        self.assertEqual(measurement["outcome_class"], "INELIGIBLE")
        self.assertEqual(mem.load_lessons(), [])
        self.assertEqual(mem.compute_track_record()["total_settled"], 0)
        self.assertEqual(len(mem.load_settlements()), 1)

    def test_delivery_accepts_only_recent_matching_confirmation(self):
        # Isolate transport semantics. This test double is never part of the market replay.
        card = self.save()
        check = dex_alerts.DexRecheck(card["card_id"], FOLLOW["b"], FOLLOW["t"],
                                       "P1", "U5", 0.07, 0.01, True, 70)
        config = NotificationConfig(mode="openclaw-channel", channel="telegram", target="123456789",
                                    scheduled_only=False)
        receipt = subprocess.CompletedProcess([], 0, json.dumps({
            "action": "send", "channel": "telegram", "payload": {"result": {"messageId": 42}},
        }))
        with patch.object(notifier, "STATE_DIR", self.cards.parent), \
                patch.object(notifier.subprocess, "run", return_value=receipt) as gateway:
            for invalid in (None, replace(check, size=0.70), replace(check, buy="P5"),
                            replace(check, card_id="other"), replace(check, block=ENTRY["b"]),
                            replace(check, observed=FOLLOW["t"] - 1), replace(check, score=69.9),
                            replace(check, net_usdc=0), replace(check, eligible=False)):
                self.assertFalse(notifier.deliver_card(card, config, dex_check=invalid)["delivered_externally"])
            unfunded = copy.deepcopy(card)
            unfunded["authoritative_numbers"]["usdc_balance_status"] = "unknown"
            self.assertEqual(notifier.deliver_card(unfunded, config, dex_check=check)["reason"], "unverified-funding")
            self.clock.return_value = check.observed + 16
            self.assertEqual(notifier.deliver_card(card, config, dex_check=check)["reason"], "stale-quote")
            gateway.assert_not_called()
            self.clock.return_value = check.observed + 2
            self.assertEqual(notifier.deliver_card(card, config, dex_check=check)["reason"], "sent")
            self.assertEqual(notifier.deliver_card(card, config, dex_check=check)["reason"], "duplicate")
            gateway.assert_called_once()
            cmd = gateway.call_args.args[0]
            body = cmd[cmd.index("--message") + 1]
            self.assertIn("60s apart", body)
            self.assertIn("66,205,925", body)
            self.assertNotIn("0.07", body)
            self.assertNotIn("123456789", body)

    def test_first_post_decision_quote_reprices_original_pools_and_sizes_once(self):
        self.save(card_id="card-duplicate")
        self.save(size=0.70, label="REJECT", card_id="large")
        # A different route on the second snapshot must never change the original decision.
        self.follow["deterministic_calc"] = evaluate_snapshot(FOLLOW, forced_route=("U1", "P5"))
        results = watch.auto_settle_live_dex(self.follow)
        by_id = {item["settlement"]["card_id"]: item["settlement"] for item in results}
        self.assertEqual(set(by_id), {"card-a", "large"})
        small, large = by_id["card-a"], by_id["large"]
        self.assertEqual(small["outcome_class"], "FALSE_POSITIVE")
        self.assertEqual(large["outcome_class"], "INELIGIBLE")
        proof = small["quote_evidence"]
        self.assertEqual((proof["buy_pool"], proof["sell_pool"]), ("P1", "U5"))
        self.assertEqual(proof["size_weth"], 0.07)
        self.assertEqual(proof["net_usdc"], -0.120816)
        self.assertEqual(large["quote_evidence"]["net_usdc"], -2.052053)
        self.assertEqual(small["realized_edge_bps"], round(-0.120816 / 97.748695 * 10_000, 2))
        self.assertEqual(proof["block_gap"], 300)
        self.assertEqual(proof["decision_latency_s"], 2)
        self.assertEqual(proof["post_decision_delay_s"], 57)
        self.assertEqual(small["available_block"], FOLLOW["b"])
        self.assertEqual(watch.auto_settle_live_dex(self.follow), [])
        self.assertEqual(watch.auto_settle_live_dex({**self.follow, "snapshot_id": "later-copy"}), [])
        self.assertEqual(len(mem.load_settlements()), 2)
        self.assertEqual(len(mem.load_lessons()), 1)

    def test_early_observation_cannot_consume_the_sixty_second_confirmation(self):
        early = {
            **self.follow, "snapshot_id": "early", "block": EARLY["b"], "raw_quotes": EARLY,
            "observed_utc": iso(EARLY["t"]), "first_seen_utc": iso(EARLY["t"] + 1),
        }
        self.save(created_utc=iso(ENTRY["t"] + 0.5), first_seen_utc=iso(ENTRY["t"]))
        self.clock.return_value = EARLY["t"] + 2
        self.assertEqual(watch.auto_settle_live_dex(early), [])
        self.clock.return_value = FOLLOW["t"] + 2
        self.assertEqual(len(watch.auto_settle_live_dex(self.follow)), 1)
        settled, = mem.load_settlements()
        self.assertEqual(settled["available_block"], FOLLOW["b"])
        self.assertEqual(settled["quote_evidence"]["net_usdc"], -0.120816)

    def test_pre_decision_stale_missing_and_mismatched_inputs_are_ineligible(self):
        for changes in (
            {"source_mode": "pinned-openshell-a"}, {"venue": "other"}, {"snapshot_id": "entry"},
            {"observed_utc": iso(FOLLOW["t"] - 1)}, {"block": ENTRY["b"]},
            {"first_seen_utc": iso(FOLLOW["t"] - 1)}, {"first_seen_utc": iso(FOLLOW["t"] + 3)},
            {"raw_quotes": None}, {"raw_quotes": {**FOLLOW, "base": -1}},
            {"raw_quotes": {**FOLLOW, "P1": [1, 0, 1, 1, 1]}}, {"raw_quotes": {**FOLLOW, "P5": []}},
            {"raw_quotes": {**FOLLOW, "b": ENTRY["b"]}, "block": ENTRY["b"]},
        ):
            with self.subTest(changes=changes):
                self.assertEqual(watch.auto_settle_live_dex({**self.follow, **changes}), [])
        self.clock.return_value = FOLLOW["t"] + 16
        self.assertEqual(watch.auto_settle_live_dex(self.follow), [])
        self.clock.return_value = FOLLOW["t"] + 2
        self.assertEqual(watch.auto_settle_live_dex(self.follow, max_age_seconds=60), [])
        self.assertEqual(mem.load_settlements(), [])
        self.assertEqual(len(watch.auto_settle_live_dex(self.follow, max_age_seconds=61)), 1)

    def test_only_validated_same_strategy_live_decisions_can_be_graded(self):
        for changes in (
            {"strategy_id": "other"}, {"source_mode": "archive"}, {"label": "INSUFFICIENT_EVIDENCE"},
            {"rejected_by_validator": True}, {"model_verdict": "REJECT"}, {"validator_flags": ["bad"]},
            {"created_utc": iso(FOLLOW["t"])}, {"created_utc": iso(FOLLOW["t"] + 0.5)},
            {"first_seen_utc": iso(ENTRY["t"] + 4)}, {"observed_utc": iso(ENTRY["t"] - 16)},
            {"authoritative_numbers": {}}, {"alpha_metrics": {}},
        ):
            with self.subTest(changes=changes):
                self.save(**changes)
                self.assertEqual(watch.auto_settle_live_dex(self.follow), [])
        nums = self.save()["authoritative_numbers"]
        for changes in ({"matched_size_weth": 0.20}, {"notional_usd": 0},
                        {"route": {"buy_pool": "P1", "sell_pool": "P5"}}):
            self.save(authoritative_numbers={**nums, **changes})
            self.assertEqual(watch.auto_settle_live_dex(self.follow), [])
        self.save(strategy_id="demo-crypto")
        self.assertEqual(watch.auto_settle_live_dex(self.follow, "demo-crypto"), [])
        self.assertEqual(mem.load_settlements(), [])

    def test_ceiling_excludes_a_quote_from_the_next_five_minute_cycle(self):
        self.clock.return_value = ENTRY["t"] + 301
        follow = {
            **self.follow, "block": ENTRY["b"] + 1500,
            "raw_quotes": {**FOLLOW, "b": ENTRY["b"] + 1500, "t": ENTRY["t"] + 300},
            "observed_utc": iso(ENTRY["t"] + 300), "first_seen_utc": iso(ENTRY["t"] + 301),
        }
        self.assertEqual(watch.auto_settle_live_dex(follow), [])
        self.assertEqual(mem.load_settlements(), [])

    def test_live_recall_requires_both_earlier_settlement_and_earlier_block(self):
        result = watch.auto_settle_live_dex(self.follow)[0]["settlement"]
        available = mem.utc_seconds(result["settled_utc"])
        args = dict(source_mode=mem.LIVE_SOURCE, strategy_id="watch", asset_class="crypto",
                    cutoff_block=FOLLOW["b"] + 1, cutoff_utc=iso(available + 1))
        for changes in ({"cutoff_block": FOLLOW["b"]}, {"cutoff_utc": iso(available - 1)},
                        {"strategy_id": "other"}, {"asset_class": "stocks"}):
            with self.subTest(changes=changes):
                view = mem.build_recall_bundle(**{**args, **changes})
                self.assertEqual(view["track_record"]["total_settled"], 0)
                self.assertEqual(view["relevant_lessons"], [])
                self.assertEqual(view["settled_records"], [])
        view = mem.build_recall_bundle(**args)
        self.assertEqual(view["track_record"]["total_settled"], 1)
        self.assertEqual(len(view["relevant_lessons"]), 1)


if __name__ == "__main__":
    unittest.main()
