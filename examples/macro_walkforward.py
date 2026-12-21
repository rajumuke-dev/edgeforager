#!/usr/bin/env python3
"""Evaluate historical panels with lagged Treasury and intraday dollar controls."""
import argparse
import json
import math
import urllib.request
import xml.etree.ElementTree as ET
from datetime import datetime, timezone
from pathlib import Path

if __package__:
    from .event_history import opens
else:
    from event_history import opens

DAY = 86400
WARMUP = 20


def treasury(year, real):
    kind = "daily_treasury_" + ("real_" if real else "") + "yield_curve"
    url = ("https://home.treasury.gov/resource-center/data-chart-center/interest-rates/pages/xml"
           f"?data={kind}&field_tdr_date_value={year}")
    with urllib.request.urlopen(url, timeout=30) as response:
        root = ET.fromstring(response.read(4000000))
    result = {}
    for node in root.findall(".//{*}properties"):
        fields = {c.tag.split("}")[-1]: c.text for c in node}
        date = datetime.fromisoformat(fields["NEW_DATE"][:10]).replace(tzinfo=timezone.utc)
        key = int(date.timestamp())
        rate = fields.get("TC_10YEAR" if real else "BC_10YEAR")
        if rate is None:
            continue
        if key in result or date.year != year or not math.isfinite(float(rate)):
            raise ValueError("Invalid Treasury series")
        result[key] = float(rate)
    if not result:
        raise ValueError("No Treasury observations")
    return result


def sign(v):
    return (v > 0) - (v < 0)


def predict(train, x):
    # Solve ridge normal equations by pivoted elimination. Fixed penalty 5,
    # unpenalized intercept, directional inputs in {-1,0,1}.
    n = len(x)
    a = [[sum(r[i]*r[j] for r, y in train) + (5 if i == j and i else 0)
          for j in range(n)] + [sum(r[i]*y for r, y in train)] for i in range(n)]
    for i in range(n):
        p = max(range(i, n), key=lambda j: abs(a[j][i]))
        a[i], a[p] = a[p], a[i]
        a[i] = [v/a[i][i] for v in a[i]]
        for j in range(n):
            if i != j:
                a[j] = [v-a[j][i]*w for v, w in zip(a[j], a[i])]
    return 1 if sum(x[i]*a[i][-1] for i in range(n)) >= 0 else -1


def yield_change(series, day):
    # Exclude both the forecast day and the preceding UTC date.
    history = [series[t] for t in range(day-2*DAY, day-11*DAY, -DAY) if t in series]
    return sign(history[0]-history[1]) if len(history) >= 2 else None


def score(panel, dollar, nominal, real):
    neutral = 0 if panel.get("signal_kind") == "change" or panel["instrument"] == "relative" else .5
    last_exit, eligible, train, tests = 0, 0, [], []
    for r in panel["rows"]:
        day = r["day"]
        entry = r["entry"]
        if not (last_exit < day < entry < r["exit"] < day+DAY):
            raise ValueError("Panel must contain non-overlapping daily forecasts")
        last_exit = r["exit"]
        if None in [r[k] for k in ("price", "previous", "later", "signal", "seen")]:
            continue
        if r["seen"] > entry:
            raise ValueError("Future signal")
        event = sign(r["signal"]-neutral)
        morning = sign(r["price"]-r["previous"])
        target = sign(r["later"]-r["price"])
        if not all([event, morning, target]):
            continue
        eligible += 1
        controls = [yield_change(series, day) for series in (nominal, real)]
        if None in controls or not dollar.get(day) or not dollar.get(entry):
            continue
        x = [1, morning, event, sign(dollar[entry]-dollar[day]), *controls]
        if len(train) >= WARMUP:
            base, enhanced = predict(train, x[:3]), predict(train, x)
            # Drop the event alone to measure its marginal contribution.
            without = predict([(r[:2]+r[3:], y) for r, y in train], x[:2]+x[3:])
            tests.append(dict(day=day, source=r["source"], event=event == target,
                              without_event=without == target,
                              momentum=morning == target, up=target > 0, base=base == target,
                              macro=enhanced == target))
        train.append((x, target))
    return dict(eligible=eligible, matched=len(train), total=counts(tests),
                rounds={s: counts([t for t in tests if t["source"] == s])
                        for s in sorted({t["source"] for t in tests})} if panel.get("signal_kind") == "change" else {})


def counts(tests):
    wins = sum(t["macro"] and not t["base"] for t in tests)
    losses = sum(t["base"] and not t["macro"] for t in tests)
    n = wins+losses
    p = min(1, 2*sum(math.comb(n, i) for i in range(min(wins, losses)+1))/2**n) if n else None
    a = sum(t["macro"] and not t["without_event"] for t in tests)
    b = sum(t["without_event"] and not t["macro"] for t in tests)
    return dict(n=len(tests), wins=wins, losses=losses, paired_p=p, event_gains=a, event_losses=b,
                **{k: sum(t[k] for t in tests) for k in ("event", "momentum", "up", "base", "macro", "without_event")})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("panels", type=Path, nargs="+")
    args = parser.parse_args()
    panels = [json.loads(f.read_text()) for f in args.panels]
    days = [r["day"] for p in panels for r in p["rows"]]
    dollar = opens("DX-Y.NYB", min(days), max(days)+DAY)
    years = {datetime.fromtimestamp(day, timezone.utc).year for day in days + [min(days)-10*DAY]}
    rates = [{k: v for y in years for k, v in treasury(y, real).items()} for real in (False, True)]
    print(json.dumps({f.name: score(p, dollar, *rates) for f, p in zip(args.panels, panels)}, indent=2))


if __name__ == "__main__":
    main()
