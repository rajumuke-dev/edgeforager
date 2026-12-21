"""Offline checks for the standalone example collector."""
import unittest
from unittest.mock import patch

from examples.commodity_history import last_up, relative


class CommodityHistory(unittest.TestCase):
    def test_uses_last_pre_entry_second_across_pages(self):
        def trade(ts, outcome, price):
            return dict(timestamp=ts, outcome=outcome, price=price, condition_id="id")

        first = dict(data=[trade(20, "Up", 1), trade(19, "Up", .6)],
                     pagination=dict(has_more=True, next_cursor="next"))
        last = dict(data=[trade(19, "Down", .2), trade(18, "Up", .1)],
                    pagination=dict(has_more=False))
        with patch("examples.commodity_history.get", side_effect=[first, last]) as api:
            self.assertEqual(last_up({"conditionId": "id"}, 10, 20), (19, .7))
            self.assertEqual(api.call_args.kwargs["cursor"], "next")
        with patch("examples.commodity_history.get", return_value=last):
            self.assertEqual(last_up({"conditionId": "id"}, 10, 18), (None, None))

    def test_relative_prices_and_missing_signals(self):
        a = dict(seen=11, signal=.7, entry=15, exit=20, source="a",
                 previous=200, price=220, later=225)
        b = dict(a, seen=12, signal=.4, source="b", previous=10, price=10, later=12)
        rows = list(relative({1: a, 2: a, 3: a}, {2: b, 3: dict(b, seen=None, signal=None)}))
        self.assertEqual(len(rows), 2)
        self.assertEqual(rows[0]["signal"], .3)
        self.assertEqual(rows[0]["seen"], 12)
        self.assertEqual(rows[0]["price"], 22)
        self.assertEqual(rows[0]["later"], 18.75)
        self.assertIsNone(rows[1]["signal"])
