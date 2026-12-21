import unittest
from types import SimpleNamespace
from unittest.mock import patch

from examples.event_history import BUCKET, panel, prices


class EventHistory(unittest.TestCase):
    def test_pagination_and_settlement(self):
        def point(ts, price, width=BUCKET):
            return dict(timestamp=ts, price=price, resolution_seconds=width)

        pages = [dict(data=[point(0, .5)], pagination=dict(has_more=True, next_cursor="next")),
                 dict(data=[point(BUCKET, .6), point(2 * BUCKET, 1, 0)],
                      pagination=dict(has_more=False))]
        with patch("examples.event_history.get", side_effect=pages) as api:
            self.assertEqual(prices("100"), {0: .5, BUCKET: .6})
            self.assertEqual(api.call_args.kwargs["cursor"], "next")
        with patch("examples.event_history.get", return_value=pages[0]):
            with self.assertRaises(ValueError):
                prices("100")

    def test_exact_prior_buckets_and_expiry(self):
        day = 86400
        args = SimpleNamespace(start=day, end=day*3, baseline=14, minute=30, hour=15,
                               until=18, market=123, index=0, direction=-1)
        bars = {day + 14*3600 + 1800: 51, day + 15*3600 + 1800: 52}
        events = {0: .2, BUCKET: .3, day: .8, day+BUCKET: .9}
        result = panel("XYZ", events, bars, args, day*2)
        self.assertEqual(result["baseline_offset"], 52200)
        first, later = result["rows"]
        self.assertEqual(first["signal"], -.1)
        self.assertEqual(first["price"], 52)
        self.assertEqual(first["previous"], 51)
        self.assertIsNone(first["later"])
        self.assertIsNone(later["signal"])
        del events[BUCKET]
        self.assertIsNone(panel("XYZ", events, bars, args, day*2)["rows"][0]["signal"])
