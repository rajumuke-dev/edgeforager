"""Offline quote lineage checks, using the recorded Base sample only."""
import datetime as dt
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from src import research_data as data


def utc(ts):
    return dt.datetime.fromtimestamp(ts, dt.timezone.utc).isoformat()


class ResearchDataTests(unittest.TestCase):
    def setUp(self):
        self.temp = self.enterContext(tempfile.TemporaryDirectory())
        self.archive = Path(self.temp) / "archive"
        self.archive.mkdir()
        self.staged = Path(self.temp) / "staged"
        self.staged.mkdir()
        example = data.CONFIG_DIR / "replay"
        self.grid = json.loads((example / "quotes.jsonl").read_text())
        self.follow = [json.loads(x) for x in (example / "follow.jsonl").read_text().splitlines()]
        self.t = self.grid["t"]

    def rows(self, until=None):
        return data.load_research_quotes(as_of_ts=until or self.t + 100,
                                         archive=self.archive, staged=self.staged)

    def put(self, path, *rows):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("".join(json.dumps(row) + "\n" for row in rows))

    def live(self, raw, delay=2, follow=False):
        return {
            "asset_class": "crypto", "venue": "base-dex", "source_mode": "live-openshell-a",
            "block": raw["b"], "observed_utc": utc(raw["t"]), "first_seen_utc": utc(raw["t"] + delay),
            "request_capture": {"request_count": 1 if follow else 3},
            "request_descriptor": {
                "asset_class": "crypto", "has_base_dex": True, "source_mode": "live-openshell-a",
                "block_or_ts": raw["b"], "quotes_only": follow,
            },
            "raw_quotes": {**raw, "notes": "PRIVATE", "holdings": {"USDC": 10000}},
            "social_feed": {"posts": [{"title": "PRIVATE"}]},
        }

    def test_public_archive_deduplicates_grid_and_keeps_selective_rows_out_of_discovery(self):
        for name in data._GRID:
            self.put(self.archive / name, self.grid)
        self.put(self.archive / "earlier-follow.jsonl", self.follow[0], self.grid)
        self.put(self.archive / "follow.jsonl", *self.follow)
        self.assertEqual(self.rows(self.t), [])
        rows = self.rows()
        self.assertEqual([q["b"] for q in rows], [self.grid["b"], *(x["b"] for x in self.follow)])
        self.assertEqual([q["follow_only"] for q in rows], [False] + [True] * len(self.follow))
        self.assertEqual(data.discovery_rows(rows, self.t + 100), [rows[0]])
        self.assertEqual(data.discovery_rows(rows, self.t), [])
        self.assertEqual(rows[0]["first_seen_ts"], self.t)

    def test_packaged_sample_is_available_without_the_full_research_workspace(self):
        with patch.object(data, "REPO_ROOT", Path(self.temp)):
            rows = data.load_research_quotes(as_of_ts=self.t + 100, staged=self.staged)
        self.assertEqual(len(rows), 1 + len(self.follow))
        self.assertEqual([q["b"] for q in data.discovery_rows(rows, self.t + 1)], [self.grid["b"]])

    def test_staged_data_is_private_by_default_and_cut_off_at_import_in_both_views(self):
        self.put(self.staged / "first.json", self.live(self.grid, delay=7))
        self.put(self.staged / "repeat.json", self.live(self.grid, delay=9))
        self.assertEqual(self.rows(self.t + 7), [])
        rows = self.rows(self.t + 8)
        self.assertEqual(rows, [{**self.grid, "first_seen_ts": self.t + 7, "follow_only": False}])
        self.assertEqual(self.rows(), rows)
        self.assertEqual(data.discovery_rows(rows, self.t + 7), [])
        self.assertEqual(data.discovery_rows([{**rows[0], "extra": "PRIVATE"}], self.t + 8), rows)

    def test_old_and_new_rechecks_never_drive_discovery(self):
        legacy = self.live(self.follow[0], follow=True)
        legacy["request_descriptor"].pop("quotes_only")
        legacy["status_feed"] = {"available": False, "source": "none"}
        self.put(self.staged / "legacy.json", legacy)
        self.put(self.staged / "fresh.json", self.live(self.follow[1], follow=True))
        self.assertEqual(len(self.rows()), 2)
        self.assertEqual(data.discovery_rows(self.rows(), self.t + 100), [])
        self.put(self.staged / "primary.json", self.live(self.follow[0], delay=8))
        self.assertEqual(data.discovery_rows(self.rows(), self.t + 8), [])
        self.assertEqual(data.discovery_rows(self.rows(), self.t + 9)[0]["first_seen_ts"], self.t + 8)

    def test_foreign_broken_and_incomplete_captures_are_excluded(self):
        sample = self.live(self.grid)
        for i, change in enumerate((
            {"venue": "elsewhere"}, {"source_mode": "pinned-openshell-a"}, {"source_mode": "archive"},
            {"asset_class": "all"}, {"block": self.grid["b"] + 1}, {"observed_utc": utc(self.t + 1)},
            {"first_seen_utc": "bad"}, {"first_seen_utc": "2026-12-05T00:45:00"},
            {"first_seen_utc": utc(self.t - 1)}, {"request_descriptor": None}, {"request_capture": {}},
            {"raw_quotes": {**self.grid, "U1": []}}, {"raw_quotes": {**self.grid, "l1": False}},
            {"raw_quotes": {**self.grid, "P5": [True, 1, 1, 1, 1]}},
        )):
            self.put(self.staged / f"{i}.json", {**sample, **change})
        (self.staged / "partial.json").write_text('{"source_mode":')
        self.assertEqual(self.rows(), [])

    def test_live_can_neither_override_archive_nor_create_ambiguous_duplicates(self):
        self.put(self.staged / "bad.json", self.live({**self.grid, "l1": self.grid["l1"] + 1}))
        self.put(self.staged / "other.json", self.live(self.grid))
        with self.assertRaisesRegex(ValueError, "Conflicting Base"):
            self.rows()
        self.put(self.archive / "quotes.jsonl", self.grid)
        self.assertEqual(self.rows()[0]["l1"], self.grid["l1"])
        self.put(self.archive / "earlier.jsonl", {**self.grid, "l1": self.grid["l1"] + 1})
        with self.assertRaisesRegex(ValueError, "Conflicting Base"):
            self.rows()

    def test_future_receipts_cannot_change_earlier_results_even_if_they_are_corrupt(self):
        later = {**self.follow[-1], "P1": None}
        self.put(self.archive / "quotes.jsonl", self.grid, later)
        prior = self.rows(later["t"])
        self.assertEqual(len(prior), 1)
        late_import = {**self.grid, "P5": [], "first_seen_ts": later["t"]}
        self.assertEqual(data.discovery_rows([*prior, later, late_import], later["t"]), prior)

    def test_bad_archive_and_invalid_cutoff_fail_closed(self):
        for raw in ({**self.grid, "U1": [-1] * 5}, {"b": 123}, None):
            self.put(self.archive / "quotes.jsonl", raw)
            with self.assertRaises(ValueError):
                self.rows()
        for ts in (True, -1, 1.5, "bad"):
            with self.assertRaises(ValueError):
                data.discovery_rows([], ts)
