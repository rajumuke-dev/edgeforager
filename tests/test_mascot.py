"""The dashboard scout only reports saved live research."""
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from src import cli, resources
from src.config import UserProfile
from src.dashboard import _mo_result
from src.memory_engine import LIVE_SOURCE


@patch("src.dashboard.time.time", return_value=1797768000)
class ScoutTests(unittest.TestCase):
    live = dict(card_id="private-1", source_mode=LIVE_SOURCE, strategy_id="watch", verdict="REVIEW",
                created_utc="2026-12-20T10:00:00Z", rejected_by_validator=False, validator_flags=[])

    def test_excludes_replay_demo_and_future_cards(self, _):
        cards = [dict(self.live, source_mode="archive"), dict(self.live, strategy_id="demo-small"),
                 dict(self.live, created_utc="2028-01-01T00:00:00Z")]
        self.assertNotIn("found a lead", _mo_result(cards)[0])
        self.assertIn("first live scan", _mo_result([])[0])

    def test_latest_recorded_scan_wins_and_no_private_prose_is_shown(self, _):
        later = dict(self.live, verdict="REJECT", created_utc="2026-12-20T10:20:00Z",
                     analyst_summary="<script>private</script>")
        report = _mo_result([later, self.live])[0]
        self.assertIn("ruled it out", report)
        self.assertIn("10:20 UTC", report)
        self.assertNotIn("private", report)

    def test_review_requires_validation(self, _):
        self.assertIn("found a lead", _mo_result([self.live])[0])
        for bad in ({"rejected_by_validator": True}, {"validator_flags": ["private"]}):
            report = _mo_result([dict(self.live, **bad)])[0]
            self.assertNotIn("found a lead", report)
            self.assertNotIn("private", report)

    def test_new_leads_have_distinct_tokens_and_no_model_text(self, _):
        first = _mo_result([self.live])
        self.assertTrue(first[1])
        self.assertNotIn("private", str(first))
        self.assertEqual(_mo_result([self.live]), first)
        self.assertNotEqual(_mo_result([dict(self.live, card_id="private-2")])[1], first[1])
        for fields in ({"verdict": "REJECT"}, {"source_mode": "archive"},
                       {"strategy_id": "demo-test"}, {"validator_flags": ["x"]}):
            self.assertFalse(_mo_result([dict(self.live, **fields)])[1])

    def test_dex_waits_for_matching_confirmation(self, _):
        card = dict(self.live, authoritative_numbers={"mode": "base-dex"})
        rows = [{"card_id": "other", "confirmed": True}, {"card_id": "private-1", "confirmed": False}]
        with patch("src.dashboard._audit_rows", return_value=rows):
            self.assertFalse(_mo_result([card])[1])
            rows.append({"card_id": "private-1", "confirmed": True})
            self.assertTrue(_mo_result([card])[1])


class ActivityTests(unittest.TestCase):
    def setUp(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.enterContext(patch.object(resources, "STATE_DIR", root))

    def test_active_scans_and_studies_exclude_stale_files(self):
        with resources.scan_activity():
            (resources.STATE_DIR / "activity" / "scan-stale").touch()
            self.assertEqual(resources.dashboard_activity(), {"scans": 1, "study": False})
            with resources.scan_activity(), resources.scan_activity(study=True):
                self.assertEqual(resources.dashboard_activity(), {"scans": 2, "study": True})
        self.assertEqual(resources.dashboard_activity(), {"scans": 0, "study": False})

    def test_live_only_and_exception_cleanup(self):
        for params, expected in (({}, 1), ({"strategy_id": "verify-m2"}, 0), ({"pinned_block": 66205625}, 0)):
            def stop(**kwargs):
                self.assertEqual(resources.dashboard_activity()["scans"], expected)
                raise RuntimeError("offline")
            with patch.object(cli, "collect_live_in_openshell_a", side_effect=stop):
                with self.assertRaisesRegex(RuntimeError, "offline"):
                    cli.run_single_cycle(UserProfile(), live=True, **params)
            self.assertEqual(resources.dashboard_activity()["scans"], 0)
