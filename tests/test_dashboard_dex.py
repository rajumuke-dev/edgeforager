"""Private dashboard uses completed audit records, never a live feed or channel."""
from datetime import datetime, timezone
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch

from src import dashboard
from src.dashboard import _load_recent_jsonl, _render_dex_alerts


class DashboardDexTests(unittest.TestCase):
    NOW = datetime(2026, 12, 20, 12, tzinfo=timezone.utc).timestamp()

    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name) / "dex_alerts.jsonl"

    def record(self, stage, seconds_ago=0, **fields):
        stamp = datetime.fromtimestamp(self.NOW - seconds_ago, timezone.utc)
        row = {"created_utc": stamp.isoformat(), "stage": stage, **fields}
        with self.path.open("a") as stream:
            stream.write(json.dumps(row) + "\n")

    def render(self):
        return _render_dex_alerts(self.path, now=self.NOW)

    def test_dashboard_reads_audit_file_without_a_profile(self):
        self.record("delivery", delivery="duplicate")
        with patch.multiple(
            dashboard, AUDIT_DIR=self.path.parent, PROFILE_PATH=self.path.parent / "profile.json",
            CARDS_DIR=self.path.parent / "cards", list_models=list, load_oms_context=dict,
            compute_track_record=dict, load_lessons=list, load_edge_rules=Mock(),
        ), patch.object(dashboard.time, "time", return_value=self.NOW):
            page = dashboard.render_dashboard_html()
        self.assertIn("Base WETH/USDC alerts", page)
        self.assertIn("Duplicate alert suppressed (1)", page)

    def test_missing_and_stale_history_are_distinct_from_scanning(self):
        self.assertIn("No scans recorded", self.render())
        self.assertNotIn("Last recorded scan", self.render())
        self.record("costs", 86401)
        page = self.render()
        self.assertIn("No scans recorded", page)
        self.assertIn("19 Dec 2026, 11:59 UTC", page)
        self.assertNotIn("price gap", page)

    def test_window_counts_and_first_block_reasons(self):
        self.record("costs", 86400)
        self.record("costs", 60)
        self.record("costs", 86401)
        self.record("costs", -10)
        self.record("score", 70, net_positive=True)
        reviewed = dict(net_positive=True, score_pass=True, validated_review=True)
        self.record("sent", 80, **reviewed, confirmed=True, sent=True)
        self.record("recheck-costs", 90, **reviewed)
        page = self.render()
        for label, total in [("Scans", 5), ("Positive after costs", 3), ("Passed score", 2),
                             ("Validated reviews", 2), ("Confirmed on recheck", 1), ("Alerts sent", 1)]:
            self.assertIn(f"<dt>{label}</dt><dd>{total}</dd>", page)
        self.assertIn("20 Dec 2026, 11:59 UTC", page)
        self.assertIn("did not cover costs (2)", page)
        self.assertIn("Score too low (1)", page)
        self.assertIn("on recheck (1)", page)

    def test_positive_quotes_with_and_without_a_followup_are_separate(self):
        self.record("sent", 10, net_positive=True, rechecked=True, recheck_positive=True, sent=True)
        self.record("recheck-costs", 50, net_positive=True, rechecked=True, recheck_positive=False)
        self.record("missing-recheck", 90, net_positive=True, recheck_error="TimeoutError")
        page = self.render()
        self.assertIn("first quotes with a follow-up · 2 of 3 · Positive again · 1", page)
        self.assertIn("requests that failed · 1", page)

    def test_partial_tail_and_invalid_records_do_not_hide_completed_scans(self):
        self.path.write_bytes(b'[]\n{"created_utc":"2026-12-20","stage":"sent"}\n')
        self.record("delivery", delivery="disabled", confirmed=True, sent="false")
        with self.path.open("ab") as stream:
            stream.write(b'{"card_id":"\xf0\x9f')
        page = self.render()
        self.assertIn("<dt>Scans</dt><dd>1</dd>", page)
        self.assertIn("<dt>Alerts sent</dt><dd>0</dd>", page)
        self.assertIn("External alerts turned off (1)", page)
        self.assertEqual(_load_recent_jsonl(self.path, limit=1)[0]["stage"], "delivery")

    def test_raw_fields_never_exposed_and_reasons_limited_to_three(self):
        unsafe = "<script>private</script>"
        self.record(unsafe)
        self.record("delivery", delivery=unsafe, card_id=unsafe, target=unsafe)
        self.record("delivery", delivery="cooldown")
        self.record("delivery", delivery="failed")
        self.record("delivery", delivery="failed")
        page = self.render()
        self.assertNotIn("private", page)
        self.assertIn("Alert delivery failed (2)", page)
        self.assertEqual(page.count("(1)"), 2)
