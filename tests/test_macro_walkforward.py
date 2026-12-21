import unittest
from examples import macro_walkforward as walk
from examples import size_replay


class WalkForward(unittest.TestCase):
    def test_no_same_or_previous_date_rate(self):
        d = walk.DAY
        values = {d: 3, 2*d: 4, 3*d: 0, 4*d: -1}
        self.assertEqual(walk.yield_change(values, 4*d), 1)
        self.assertIsNone(walk.yield_change(values, 3*d))

    def test_future_target_never_trains_its_own_forecast(self):
        d = walk.DAY
        rows, dollar, rates = [], {}, {}
        for i in range(1, 26):
            t = i*d
            rates[t] = i
            dollar[t] = 100
            dollar[t+3600] = 102
            rows.append(dict(day=t, entry=t+3600, exit=t+7200, previous=8, price=10,
                             later=11, seen=t, source="event", signal=.6))
        panel = dict(instrument="test", rows=rows)
        rows[-1]["later"] = 9
        scores = walk.score(panel, dollar, rates, rates)
        self.assertEqual(scores["matched"], 22)
        self.assertEqual(scores["total"]["n"], 2)
        self.assertEqual(scores["total"]["macro"], 1)
        rows[-1]["seen"] = rows[-1]["entry"]+1
        with self.assertRaises(ValueError):
            walk.score(panel, dollar, rates, rates)

    def test_locked_leg_cannot_swap_to_a_different_route(self):
        def quote(block, profitable=False, reverse=False):
            row = dict(b=block, t=block*2, base=100, l1=0)
            for p in size_replay.POOLS:
                sell = 200 if profitable and p == ("U1" if reverse else "P1") else 80
                row[p] = [1, 100, sell, 1000, 800]
            return row

        grid = {b: quote(b, b == 900) for b in (450, 900, 1350)}
        follow = {b: quote(b, True, True) for b in (901, 930)}
        extra = {b: quote(b) for b in (450, 900)}
        results = size_replay.run(grid, follow, extra, {b: dict(tx=2, failed=1) for b in extra})
        self.assertEqual(results["signals"]["expanded"]["net"], 1)
        self.assertEqual(results["signals"]["expanded"]["net_2s"], 0)
        self.assertEqual(results["signals"]["expanded"]["net_60s"], 0)
