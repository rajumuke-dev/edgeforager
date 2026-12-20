"""Render scheduler summaries only. Offline, without live settings or services."""
from datetime import datetime, timezone
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch

from src import dashboard


class SwarmDashboardTests(unittest.TestCase):
    NOW = datetime(2026, 12, 20, 12, tzinfo=timezone.utc).timestamp()

    def setUp(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.path = root / "auto_swarm.json"

    def stamp(self, age):
        return datetime.fromtimestamp(self.NOW - age, timezone.utc).isoformat()

    def render(self, **fields):
        row = {"status": "running", "checked_utc": self.stamp(60), "reason": "Checking history.", **fields}
        self.path.write_text(json.dumps(row))
        return dashboard._render_auto_swarm(self.path, now=self.NOW)

    def test_uninstalled_hidden_malformed_status_does_not_break_dashboard(self):
        self.assertEqual(dashboard._render_auto_swarm(self.path), "")
        for payload in ("{", "[]", '{"status": "running"}', "null"):
            self.path.write_text(payload)
            panel = dashboard._render_auto_swarm(self.path, now=self.NOW)
            self.assertIn("Unknown", panel)
            self.assertNotIn("Running", panel)
        for stamp in ([], "invalid", self.stamp(-60), "2026-12-20T11:59:00"):
            self.assertIn("Unknown", self.render(checked_utc=stamp))
        self.assertIn("Unknown", self.render(status={"unsafe": True}))

    def test_states_and_counts_are_distinct_from_prior_completion(self):
        for state in ("running", "waiting", "completed", "failed", "paused"):
            panel = self.render(status=state, reason="GPU in use.", last_proposals=1,
                                last_success_utc=self.stamp(3600))
            self.assertIn(state.capitalize(), panel)
            self.assertIn("GPU in use.", panel)
            self.assertIn("Last completed study · 20 Dec 2026, 11:00 UTC · 1 proposal<", panel)
            self.assertIn("Last check · 20 Dec 2026, 11:59 UTC", panel)
        self.assertIn("0 proposals", self.render(last_success_utc=self.stamp(180), last_proposals=0))
        self.assertNotIn("proposal", self.render(last_success_utc=self.stamp(180), last_proposals=True))

    def test_stale_status_never_claims_active_work(self):
        self.assertIn("Running", self.render(checked_utc=self.stamp(900)))
        stale = self.render(checked_utc=self.stamp(901), reason="Running now.",
                            last_success_utc=self.stamp(920), last_proposals=2)
        self.assertIn("Stale", stale)
        self.assertNotIn("Running", stale)
        self.assertIn("2 proposals", stale)

    def test_only_escaped_short_reason_and_safe_fields_displayed(self):
        rendered = self.render(reason='GPU < 80°C & "idle"', last_report="../../PRIVATE",
                               contributions=["PRIVATE"], last_proposals="PRIVATE")
        self.assertIn("GPU &lt; 80°C &amp; &quot;idle&quot;", rendered)
        self.assertNotIn("PRIVATE", rendered)
        self.assertNotIn("PRIVATE", self.render(reason="PRIVATE" * 100))
        self.assertNotIn("PRIVATE", self.render(reason=["PRIVATE"]))

    def test_page_reads_expected_status_file_without_access_to_profile_or_gpu(self):
        self.render(status="waiting", reason="Live scan in progress.")
        with patch.multiple(
            dashboard, AUDIT_DIR=self.path.parent, PROFILE_PATH=self.path.parent / "profile.json",
            CARDS_DIR=self.path.parent / "cards", list_models=list, load_oms_context=dict,
            compute_track_record=dict, load_lessons=list, load_edge_rules=Mock(),
            _render_resources=Mock(return_value=""),
        ), patch.object(dashboard.time, "time", return_value=self.NOW):
            page = dashboard.render_dashboard_html()
        self.assertIn("Automatic research swarm", page)
        self.assertIn("Live scan in progress.", page)
