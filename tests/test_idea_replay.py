"""Real Base replay fixtures with controlled article timing to test the visibility boundary."""
import json
from pathlib import Path
import unittest

from src.idea_replay import _news_windows, backtest_idea, validate_idea

ARCHIVE = Path(__file__).resolve().parents[1] / "config/replay"
ENTRY = json.loads((ARCHIVE / "quotes.jsonl").read_text())
FOLLOW = [dict(json.loads(line), follow_only=True) for line in (ARCHIVE / "follow.jsonl").read_text().splitlines()]
QUOTES = [ENTRY, *FOLLOW]
T = ENTRY["t"]
IDEA = {"name": "Ethereum spread", "news_terms": ["ethereum"]}
ARTICLE = {
    "id": "one", "source": "fixture", "version": 1, "published_ts": T - 4, "first_seen_ts": T - 3,
    "title": "Ethereum research", "excerpt": "Test of publication timing", "quarantined": False,
}


def replay(*news, rows=QUOTES, idea=IDEA, cutoff=T + 61):
    return backtest_idea(idea, rows, list(news), as_of_ts=cutoff)


class IdeaReplayTests(unittest.TestCase):
    def test_recorded_route_is_fixed_and_followups_are_never_signals(self):
        report = replay(ARTICLE, rows=list(reversed(QUOTES)) + [ENTRY])
        self.assertEqual(report["status"], "exploratory")
        self.assertEqual(report["observations"], 1)
        self.assertEqual(report["strategy"], report["baseline"])
        summary = report["strategy"]
        self.assertEqual((summary["signals"], summary["observed"], summary["positive"]), (1, 1, 0))
        self.assertEqual(summary["positive_fraction"], 0)
        self.assertEqual(summary["min_elapsed_seconds"], 60)
        self.assertAlmostEqual(summary["mean_net_bps"], -0.120816 / 97.748695 * 10_000, places=5)
        self.assertNotIn(ARTICLE["title"], json.dumps(report))
        # A stricter spread or different order size removes this real signal.
        for change in ({"min_net_bps": 10}, {"size_weth": 0.70}):
            self.assertEqual(replay(ARTICLE, idea={**IDEA, **change})["status"], "no_market_signals")

    def test_no_future_publication_arrival_or_unknown_date(self):
        for field in ("first_seen_ts", "published_ts"):
            for bad in (T, T + 1, T + 61, None, True, "yesterday", 0):
                with self.subTest(field=field, bad=bad):
                    report = replay({**ARTICLE, field: bad})
                    self.assertEqual(report["status"], "insufficient_news_history")
                    self.assertEqual(report["strategy"]["signals"], 0)
                    self.assertIsNone(report["strategy"]["positive_fraction"])
                    self.assertEqual(report["baseline"]["observed"], 1)
        # An article learned late cannot reset its publication-age window.
        self.assertEqual(replay(dict(ARTICLE, published_ts=T - 3601))["strategy"]["signals"], 0)
        self.assertEqual(replay(dict(ARTICLE, published_ts=T - 3600))["strategy"]["signals"], 1)

    def test_corrections_never_rewrite_past_or_restore_quarantined_text(self):
        withdrawn = dict(ARTICLE, first_seen_ts=T - 1, quarantined=True, version=2)
        report = replay(withdrawn, ARTICLE)
        self.assertEqual(report["status"], "insufficient_news_history")
        self.assertEqual(report["covered_baseline"]["signals"], 0)
        self.assertEqual(replay(ARTICLE, dict(withdrawn, first_seen_ts=T)), replay(ARTICLE))
        self.assertEqual(replay(ARTICLE, dict(withdrawn, first_seen_ts=T + 1)), replay(ARTICLE))
        edit = dict(withdrawn, title="Unrelated", quarantined=False)
        report = replay(edit, ARTICLE)
        self.assertEqual(report["status"], "no_matching_news")
        self.assertEqual(report["covered_baseline"]["signals"], 1)
        self.assertEqual(report["strategy"]["signals"], 0)
        # Source identity is part of the revision key.
        self.assertEqual(replay(ARTICLE, dict(edit, source="other"))["strategy"]["signals"], 1)
        # Version sequence breaks a same-second tie. An ambiguous tie fails closed.
        self.assertEqual(replay(ARTICLE, dict(edit, first_seen_ts=T - 3))["strategy"]["signals"], 0)
        self.assertEqual(replay(ARTICLE, dict(ARTICLE, title="Other"))["strategy"]["signals"], 0)

    def test_revisions_have_disjoint_visibility_intervals(self):
        clock = [T - 3, T - 2, T - 1, T, T + 1, T + 2, T + 3]
        changed = dict(ARTICLE, first_seen_ts=T - 1, version=2, title="Unrelated")
        removed = dict(ARTICLE, first_seen_ts=T, version=3, published_ts=None)
        restored = dict(ARTICLE, first_seen_ts=T + 1, version=4)
        history = [restored, ARTICLE, removed, changed]
        windows = list(_news_windows(clock, history, validate_idea({**IDEA, "lookback_seconds": 6})))
        self.assertEqual(windows, [(0, 0), (1, 1), (1, 1), (1, 0), (0, 0), (1, 1), (0, 0)])

    def test_live_quote_received_after_cutoff_cannot_influence_signal_or_label(self):
        late = [dict(ENTRY, first_seen_ts=T + 1)]
        self.assertEqual(replay(ARTICLE, rows=late, cutoff=T + 1)["status"], "insufficient_market_history")
        self.assertEqual(replay(ARTICLE, rows=late, cutoff=T + 2)["status"], "missing_outcomes")
        backdated = [dict(ENTRY, first_seen_ts=T - 1)]
        self.assertEqual(replay(ARTICLE, rows=backdated)["observations"], 0)
        self.assertEqual(replay(ARTICLE, rows=FOLLOW)["observations"], 0)

    def test_literal_casefolded_keywords_and_market_only_mode(self):
        self.assertEqual(replay(ARTICLE, idea={**IDEA, "news_terms": [".*"]})["status"], "no_matching_news")
        self.assertEqual(replay(ARTICLE, idea={**IDEA, "news_terms": ["none", "Timing"]})["strategy"]["signals"], 1)
        report = replay(idea={"name": "market only"})
        self.assertEqual(report["strategy"], report["baseline"])
        self.assertEqual(report["covered_baseline"]["signals"], 0)
        self.assertEqual(report["strategy"]["observed"], 1)

    def test_horizon_and_host_arrival_must_both_fit_cutoff(self):
        self.assertEqual(replay(ARTICLE, cutoff=T)["status"], "insufficient_market_history")
        for rows, cutoff in (
            (QUOTES, T + 60),
            ([ENTRY, dict(FOLLOW[-1], first_seen_ts=T + 61)], T + 61),
            ([ENTRY, dict(FOLLOW[-1], first_seen_ts=T + 59)], T + 61),
            ([ENTRY, dict(FOLLOW[-1], first_seen_ts=T + 76)], T + 77),
            ([ENTRY, FOLLOW[-2]], T + 600),
        ):
            report = replay(ARTICLE, rows=rows, cutoff=cutoff)
            self.assertEqual(report["status"], "missing_outcomes")
            self.assertEqual(report["strategy"]["missing"], 1)
            self.assertIsNone(report["strategy"]["mean_net_bps"])
        # At 1s use only the first observation at >= 1s, never a later, better quote.
        result = replay(ARTICLE, idea={**IDEA, "horizon_seconds": 1})
        self.assertEqual(result["strategy"]["max_elapsed_seconds"], 1)
        self.assertEqual(replay(ARTICLE, rows=[dict(ENTRY, first_seen_ts=T + 1), *FOLLOW],
                                idea={**IDEA, "horizon_seconds": 1})["status"], "missing_outcomes")
        self.assertEqual(replay(ARTICLE, idea={**IDEA, "horizon_seconds": 2})["status"], "missing_outcomes")
        almost = replay(ARTICLE, idea={**IDEA, "horizon_seconds": 59})
        self.assertEqual(almost["strategy"]["min_elapsed_seconds"], 60)

    def test_bad_quote_history_and_unsafe_proposals(self):
        for bad in ({"code": "ignored"}, {"news_terms": "ethereum"}, {"news_terms": [""]},
                    {"news_terms": ["x"] * 9}, {"horizon_seconds": True}, {"horizon_seconds": 0},
                    {"min_net_bps": float("nan")}, {"min_net_bps": True}, {"lookback_seconds": -1},
                    {"name": "\x00"}, {"size_weth": 0.2}):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                validate_idea({**IDEA, **bad})
        for row in (dict(ENTRY, l1=0), dict(ENTRY, b=ENTRY["b"] + 2, t=T - 1),
                    dict(ENTRY, U1=[]), dict(ENTRY, t=-1)):
            with self.assertRaises(ValueError):
                replay(ARTICLE, rows=[ENTRY, row])
        with self.assertRaises(ValueError):
            replay(ARTICLE, cutoff=True)
        self.assertEqual(replay(ARTICLE, rows=QUOTES + [{"t": T + 61}]), replay(ARTICLE))
