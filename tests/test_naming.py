"""Fresh and upgraded EdgeForager installations share one set of settings."""
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from src import config, notifier, sandbox


class NamingTests(unittest.TestCase):
    def setUp(self):
        self.home = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.enterContext(patch.object(Path, "home", return_value=self.home))
        self.enterContext(patch.dict(os.environ, {}, clear=True))

    def test_data_home_respects_existing_profiles_and_overrides(self):
        current, legacy = self.home / ".edgeforager", self.home / ".alphalock"
        self.assertEqual(config.data_home(), current)
        legacy.mkdir()
        (legacy / "profile.json").write_text("{}")
        current.mkdir()
        self.assertEqual(config.data_home(), legacy)
        (current / "profile.json").write_text("{}")
        self.assertEqual(config.data_home(), current)
        os.environ["ALPHALOCK_HOME"] = str(self.home / "original")
        self.assertEqual(config.data_home(), self.home / "original")
        os.environ["EDGEFORAGER_HOME"] = str(self.home / "custom")
        self.assertEqual(config.data_home(), self.home / "custom")

    def test_keep_existing_profiles_and_exclude_both_analysts_from_delivery(self):
        for role in ("analyst", "alerts"):
            self.assertEqual(config.openclaw_profile(role), f"edgeforager-{role}")
            (self.home / f".openclaw-alphalock-{role}").mkdir()
            self.assertEqual(config.openclaw_profile(role), f"alphalock-{role}")
        self.assertEqual(notifier.selected_profile(config.NotificationConfig(channel="whatsapp")),
                         "alphalock-alerts")
        for name in ("alphalock-analyst", "EdgeForager-Analyst"):
            self.assertFalse(notifier.valid_profile(name))

    def test_disposable_research_profiles_are_still_narrowly_scoped(self):
        name = "edgeforager-research-4psn_256"
        self.assertEqual(sandbox._profile_home(name), self.home / (".openclaw-" + name))
        for invalid in ("edgeforager-alerts", "../edgeforager-research-4psn_256", "edgeforager-research-"):
            with self.assertRaises(ValueError):
                sandbox._profile_home(invalid)
