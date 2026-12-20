"""Regression tests for the positive-case validator and workspace scoping."""
import contextlib
import hashlib
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from src import sandbox, validator
from src.cli import main
from src.config import NotificationConfig, UserProfile
from src.verify_m2 import probe_readonly_inputs


class ValidationTests(unittest.TestCase):
    def setUp(self):
        stack = contextlib.ExitStack()
        self.addCleanup(stack.close)
        root = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        stack.enter_context(patch.object(validator, "CARDS_DIR", root))
        stack.enter_context(patch.object(validator, "ensure_dirs"))
        self.bundle = dict(snapshot_id="stocks-live-123", block=123, asset_class="stocks",
                           source_mode="live-openshell-a", observed_utc="2026-12-18T15:30:00+00:00",
                           first_seen_utc="2026-12-18T15:30:10+00:00")
        self.cite = dict(snapshot_id="stocks-live-123", block=123, verdict="REVIEW")

    def decide(self, response):
        return validator.validate_and_build_card(
            self.bundle, dict(fits_portfolio=True, mode="multi-asset", reasons=[]),
            json.dumps(response), {"model_id":"inkling-2-mini"},
            alpha_metrics=dict(expected_edge_bps=12.0, conviction_tier="HIGH"))

    def test_valid_positive(self):
        card = self.decide(self.cite)
        self.assertEqual(card["verdict"], "REVIEW")
        self.assertFalse(card["rejected_by_validator"])
        self.assertEqual(card["source_mode"], "live-openshell-a")
        self.assertEqual(card["first_seen_utc"], self.bundle["first_seen_utc"])

    def test_favorable_economics_never_override_invalid_citations(self):
        for key, bad in [("block", (None, True, 123.4, 124, "123", {}, "oops")),
                         ("snapshot_id", (None, "", "other", []))]:
            for value in bad:
                with self.subTest(field=key, bad=value):
                    data = self.cite.copy()
                    if value is None:
                        del data[key]
                    else:
                        data[key] = value
                    card = self.decide(data)
                    self.assertTrue(card["rejected_by_validator"])
                    self.assertEqual(card["verdict"], "REJECT")

    def test_identical_block_is_not_a_card_identity(self):
        self.assertNotEqual(self.decide(self.cite)["card_id"], self.decide(self.cite)["card_id"])

    def test_only_exact_workspace_matches(self):
        root = Path("/tmp/active").resolve()
        suffix = hashlib.sha256(str(root).encode()).hexdigest()[:32]
        old = dict(containerName="oc-old",running=True,imageMatch=True,backendId="openshell",sessionKey="agent:main:workspace:old")
        new = dict(old, containerName="oc-current", sessionKey="agent:main:workspace:"+suffix)
        with patch.object(sandbox, "openclaw_cmd", return_value=json.dumps({"containers":[old,new]})), \
             patch.object(sandbox, "openshell_cmd", return_value="oc-old   Ready\noc-current   Ready"):
            self.assertEqual(sandbox.get_analyst_sandbox_name(root), "oc-current")
            self.assertIsNone(sandbox.get_analyst_sandbox_name(root / "renamed"))

    def test_probe_failure_is_not_permission_evidence(self):
        with patch("src.verify_m2.subprocess.run") as proc:
            res = proc.return_value
            res.returncode, res.stderr, res.stdout = 1, "sandbox unavailable", ""
            self.assertFalse(probe_readonly_inputs("oc-current")["write_blocked"])
            res.stderr = "PermissionError: [Errno 13] Permission denied: '/sandbox/inputs/snapshot.json'"
            self.assertTrue(probe_readonly_inputs("oc-current")["write_blocked"])

    def test_alerts_only_keeps_portfolio_and_model(self):
        profile = UserProfile(active_chat_model="my-existing-model")
        before = profile.to_dict()
        selected = NotificationConfig(mode="openclaw-channel", channel="telegram", target="12345678")
        with patch("src.cli.PROFILE_PATH") as path, patch("src.cli.load_profile",return_value=profile), \
             patch("src.cli.configure_notifications",return_value=selected), patch("src.cli.save_profile") as save:
            path.exists.return_value = True
            self.assertEqual(main(["setup","--alerts-only"]),0)
            saved = save.call_args.args[0].to_dict()
            self.assertEqual(saved["notifications"]["channel"],"telegram")
            del saved["notifications"], before["notifications"]
            self.assertEqual(saved,before)
