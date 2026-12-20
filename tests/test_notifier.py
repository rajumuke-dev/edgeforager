"""Host notification boundary. No real recipients, network, CLI or model required."""
from copy import deepcopy
from dataclasses import replace
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from src import notifier
from src.config import NotificationConfig


NOW = 1796431500


def receipt(**fields):
    return subprocess.CompletedProcess([], 0, json.dumps({
        "action": "send", "channel": "whatsapp",
        "payload": {"result": {"messageId": "example-receipt"}}, **fields,
    }))


class TestOpportunityAlerts(unittest.TestCase):
    def setUp(self):
        root = self.enterContext(tempfile.TemporaryDirectory())
        self.enterContext(patch.object(Path, "home", return_value=Path(root)))
        self.enterContext(patch.object(notifier, "STATE_DIR", Path(root)))
        self.now = self.enterContext(patch("src.notifier.time.time", return_value=NOW))
        self.cli = self.enterContext(patch("src.notifier.subprocess.run", return_value=receipt()))
        self.config = NotificationConfig(mode="openclaw-channel", channel="whatsapp",
                                         target="+12025550101", scheduled_only=False)
        self.card = {
            "source_mode": "live-openshell-a", "strategy_id": "watch", "verdict": "REVIEW", "model_verdict": "REVIEW",
            "validator_flags": [], "rejected_by_validator": False,
            "authoritative_numbers": {"mode": "multi-asset", "fits_portfolio": True,
                                      "held_exposure": ["PRIVATE"]},
            "alpha_metrics": {
                "conviction_tier": "HIGH", "alpha_score": 82, "expected_edge_bps": 20,
                "suggested_notional_usd": 71234, "expected_pnl_usd": 11476, "instrument": "PRIVATE",
                "ranked_universe": [{"asset_class": "stocks", "venue": "equities-public",
                                     "symbol": "NVDA", "currency": "USD", "observed_ts": NOW,
                                     "name": "PRIVATE", "price": 141.22, "change_pct": 8}],
            },
            "analyst_summary": "PRIVATE", "strongest_objection": "PRIVATE",
        }

    def test_local_by_default_and_rejects_ambiguous_recipients(self):
        self.assertFalse(notifier.deliver_card(self.card, NotificationConfig())["delivered_externally"])
        for target in ("", "Me", "0123", "123456@newsletter", "+12025550101\nmore"):
            self.assertEqual(notifier.deliver_card(self.card, replace(self.config, target=target))["reason"],
                             "invalid-config")
        self.cli.assert_not_called()

    def test_only_verified_fresh_opportunities(self):
        for change in (dict(verdict="REJECT"), dict(model_verdict="REJECT"), dict(source_mode="archive"),
                       dict(strategy_id="demo-commodities"), dict(rejected_by_validator=True),
                       dict(validator_flags=["wrong block"])):
            self.assertFalse(notifier.deliver_card(dict(self.card, **change), self.config)["delivered_externally"])
        for key, value in [("alpha_score", 69), ("conviction_tier", "LOW"), ("expected_edge_bps", -1),
                           ("expected_edge_bps", float("nan"))]:
            card = deepcopy(self.card)
            card["alpha_metrics"][key] = value
            self.assertFalse(notifier.deliver_card(card, self.config)["delivered_externally"])
        for key, value in [("observed_ts", NOW-1201), ("observed_ts", NOW+100), ("observed_ts", None),
                           ("venue", "unknown"), ("symbol", "PRIVATE"), ("asset_class", "prediction-markets")]:
            card = deepcopy(self.card)
            card["alpha_metrics"]["ranked_universe"][0][key] = value
            self.assertFalse(notifier.deliver_card(card, self.config)["delivered_externally"])
        self.cli.assert_not_called()

    def test_only_fixed_public_facts_and_host_profile(self):
        config = replace(self.config, account="office")
        with patch.dict("os.environ", {"OPENCLAW_CONFIG_PATH": "PRIVATE"}):
            response = notifier.deliver_card(self.card, config)
        self.assertTrue(response["delivered_externally"])
        self.assertNotIn(config.target, str(response))
        cmd = self.cli.call_args.args[0]
        self.assertEqual(cmd[:5], ["openclaw", "--profile", "edgeforager-alerts", "message", "send"])
        self.assertEqual(cmd[cmd.index("--account")+1], "office")
        self.assertEqual(cmd[cmd.index("--target")+1], config.target)
        self.assertNotIn("OPENCLAW_CONFIG_PATH", self.cli.call_args.kwargs["env"])
        text = cmd[cmd.index("--message")+1]
        self.assertIn("NVDA", text)
        self.assertIn("up 8.00%", text)
        self.assertIn("reverses", text)
        for value in ["PRIVATE", "71234", "11476", "DEMO"]:
            self.assertNotIn(value, text)

    def test_reminder_only_never_discloses_market_facts(self):
        config = replace(self.config, scheduled_only=True)
        self.assertTrue(notifier.deliver_card(self.card, config)["delivered_externally"])
        self.assertNotIn("NVDA", str(self.cli.call_args.args[0]))

    def test_replay_needs_explicit_demo_and_cannot_repeat(self):
        card = dict(self.card, source_mode="pinned-openshell-a", block=66205625,
                    observed_utc="2026-12-05T00:45:00+00:00",
                    authoritative_numbers={"mode": "base-dex", "route": {"buy_pool": "P1", "sell_pool": "U5"},
                                           "fits_portfolio": True, "net_usdc": .058577, "matched_size_weth": .07},
                    alpha_metrics={"alpha_score": 49, "expected_edge_bps": 6.01, "conviction_tier": "MEDIUM",
                                   "direction": "CROSS_VENUE_ARB", "instrument": "WETH 0.07 PRIVATE"})
        self.now.return_value += 1000000
        self.assertEqual(notifier.deliver_card(card, self.config)["reason"], "wrong-source")
        self.assertEqual(notifier.deliver_card(card, replace(self.config, scheduled_only=True),
                                               demo=True)["reason"], "demo-disabled")
        self.assertEqual(notifier.deliver_card(card, self.config, demo=True)["reason"], "sent")
        self.now.return_value += 86400
        self.assertEqual(notifier.deliver_card(card, self.config, demo=True)["reason"], "duplicate")
        self.cli.assert_called_once()
        text = notifier.format_opportunity(card, demo=True)
        for value in ["DEMO", "Historical", "PancakeSwap", "Uniswap", "66,205,625", "network costs"]:
            self.assertIn(value, text)
        for value in ["PRIVATE", "0.07", ".058577", "6.01"]:
            self.assertNotIn(value, text)
        card["authoritative_numbers"]["route"]["buy_pool"] = "PRIVATE"
        self.assertEqual(notifier.deliver_card(card, self.config, demo=True)["reason"], "invalid-card")

    def test_cooldown_and_deduplication_across_observations(self):
        self.assertEqual(notifier.deliver_card(self.card, self.config)["reason"], "sent")
        self.assertEqual(notifier.deliver_card(self.card, self.config)["reason"], "duplicate")
        for advance, reason in [(60, "cooldown"), (3600, "sent")]:
            self.now.return_value = NOW + advance
            self.card["alpha_metrics"]["ranked_universe"][0]["observed_ts"] = NOW + advance
            self.assertEqual(notifier.deliver_card(self.card, self.config)["reason"], reason)
        self.assertEqual(self.cli.call_count, 2)

    def test_pending_or_ambiguous_receipts_must_not_retry(self):
        for n, outcome in enumerate([receipt(deliveryStatus="pending"), receipt(sentBeforeError=True),
                                     receipt(dryRun=True), receipt(payload={}),
                                     subprocess.TimeoutExpired("fake", 60)]):
            cfg = replace(self.config, account=f"test{n}")
            self.cli.side_effect = [outcome]
            result = notifier.deliver_card(self.card, cfg)
            self.assertFalse(result["delivered_externally"])
            self.assertIn(result["reason"], ["pending", "unconfirmed"])
            self.assertEqual(notifier.deliver_card(self.card, cfg)["reason"], "duplicate")
        self.assertEqual(self.cli.call_count, 5)

    def test_confirmed_failure_retries_only_on_later_cycle(self):
        self.cli.side_effect = [receipt(deliveryStatus="failed", payload={}), receipt()]
        self.assertEqual(notifier.deliver_card(self.card, self.config)["reason"], "failed")
        self.assertEqual(notifier.deliver_card(self.card, self.config)["reason"], "cooldown")
        self.now.return_value += 61
        self.assertEqual(notifier.deliver_card(self.card, self.config)["reason"], "sent")

    def test_telegram_demo_uses_explicit_main_profile_and_verifies_receipt(self):
        self.cli.return_value = receipt(channel="telegram", payload={"result": {"messageId": 84}})
        notif = replace(self.config, channel="telegram", target="1234567", openclaw_profile="")
        card = dict(self.card, source_mode="pinned-openshell-a", strategy_id="demo-small", block=66205625,
                    observed_utc="2026-12-05T00:45:00+00:00",
                    authoritative_numbers={"mode": "base-dex", "route": {"buy_pool": "P1", "sell_pool": "U5"},
                                           "fits_portfolio": True, "net_usdc": .058577},
                    alpha_metrics={"alpha_score": 49.9, "expected_edge_bps": 6.01, "conviction_tier": "MEDIUM",
                                   "direction": "CROSS_VENUE_ARB"})
        self.assertEqual(notifier.deliver_card(card, notif)["reason"], "wrong-source")
        self.assertEqual(notifier.deliver_card(card, notif, demo=True)["reason"], "sent")
        self.cli.assert_called_once()
        cmd = self.cli.call_args.args[0]
        self.assertNotIn("--profile", cmd)
        self.assertIn("telegram", cmd)
        self.assertIn("Historical replay", cmd[cmd.index("--message")+1])
