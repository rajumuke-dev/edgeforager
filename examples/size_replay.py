#!/usr/bin/env python3
"""Compare route persistence on a supplemental sample from a Base replay."""
import argparse
import json
from collections import Counter
from pathlib import Path

POOLS = ('P1', 'P5', 'U1', 'U5')
ROUTES = [(x, y) for x in POOLS for y in POOLS if x[0] != y[0]]


def load(path):
    rows = {}
    with path.open() as f:
        for q in map(json.loads, f):
            if q['b'] in rows:
                raise ValueError("Repeated block")
            rows[q['b']] = q
    return rows


def cost(q):
    x, y = sorted(q[p][0] for p in POOLS)[1:3]
    return ((x*x+y*y)*((q['base']+1000000)*250000+q['l1'])) >> 192


def route(q, i):
    return max((q[y][i+1]-q[x][i], x, y) for x, y in ROUTES)


def run(grid, follow, extra, receipts):
    blocks = sorted(grid)
    positions = {b: i for i, b in enumerate(blocks)}
    signals = {b for b in blocks if route(grid[b], 1)[0] > 0}
    controls = {blocks[positions[b]-1] for b in signals if positions[b]} - signals
    if signals | controls != set(receipts):
        raise ValueError("Receipt blocks do not match the sample")

    def evaluate(sample, sizes):
        counts = Counter(blocks=len(sample), before_gas=0, net=0, net_2s=0, net_60s=0)
        selected = Counter()
        for b in sorted(sample):
            first = grid[b]
            q = extra[b]
            if q['t'] != first['t'] or any(q[p][0] != first[p][0] for p in POOLS):
                raise ValueError("Mismatched initial state")
            gross, x, y, size, i, expanded = max(
                (*route(q if expanded else first, i), size, i, expanded)
                for size, i, expanded in sizes)
            counts['before_gas'] += gross > 0
            if gross <= cost(first):
                continue
            selected[size] += 1
            counts['net'] += 1
            delta = blocks[positions[b]+1]-b
            if delta not in (450, 4500):
                raise ValueError("Invalid cadence")
            for seconds in (2, 60):
                block = b + seconds*delta//900
                later = (extra if expanded else follow)[block]
                if later['t'] != first['t']+seconds:
                    raise ValueError("Wrong recheck timestamp")
                value = later[y][i+1]-later[x][i]
                counts[f'net_{seconds}s'] += value > cost(later)
                counts[f'before_gas_among_net_{seconds}s'] += value > 0
        return dict(counts, selected_net=dict(selected))

    original = [('0.07', 1, False), ('0.70', 3, False)]
    extended = [('0.02', 1, True), ('0.35', 3, True)]
    return {label: dict(transactions=sum(receipts[b]['tx'] for b in rows),
                        failed=sum(receipts[b]['failed'] for b in rows),
                        original=evaluate(rows, original), expanded=evaluate(rows, original+extended),
                        **{size[0]: evaluate(rows, [size]) for size in original+extended})
            for label, rows in [('signals', signals), ('previous_non_signal', controls)]}


if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('replay', type=Path)
    p.add_argument('supplement', type=Path)
    args = p.parse_args()
    print(json.dumps(run(load(args.replay/'quotes.jsonl'), load(args.replay/'follow.jsonl'),
                         load(args.supplement/'curve.jsonl'), load(args.supplement/'receipts.jsonl')), indent=2))
