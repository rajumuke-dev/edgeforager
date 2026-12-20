"""Exploratory, host-only Base re-quotes for bounded, declarative research ideas.

All times are Unix seconds. A decision at t may use that block and only news
published AND recorded before t. No quote at or beyond as_of_ts is visible.
The measured quantity is the later simulated net quote on the original route.
"""
from __future__ import annotations

from bisect import bisect_left, bisect_right
from collections import defaultdict
from itertools import accumulate
from math import fsum

from .calculator import FIXED_SIZES_WETH, best_cross_venue_route, evaluate_route, validate_order_size_weth
from .research_data import merge_quote, validate_quote


def _text(value: object, limit: int) -> bool:
    return isinstance(value, str) and 0 < len(value) <= limit and value.isprintable() and bool(value.strip())


def validate_idea(idea: dict) -> dict:
    """Only bounded numbers and literal text. No expressions, code or retrieval requests."""
    if type(idea) is not dict or len(idea) > 6 or set(idea) - {
        "name", "size_weth", "min_net_bps", "news_terms", "lookback_seconds", "horizon_seconds",
    }:
        raise ValueError("Unsupported idea fields")
    if not _text(idea.get("name"), 96):
        raise ValueError("Expected a short idea name")
    size = validate_order_size_weth(idea.get("size_weth", 0.07))
    edge = idea.get("min_net_bps", 0)
    if type(edge) not in (int, float) or not -10_000 <= edge <= 10_000:
        raise ValueError("Invalid min_net_bps")
    terms = idea.get("news_terms", [])
    if type(terms) is not list or len(terms) > 8 or not all(_text(term, 64) for term in terms):
        raise ValueError("Expected at most eight short, literal news_terms")
    window = idea.get("lookback_seconds", 3600)
    horizon = idea.get("horizon_seconds", 60)
    if type(window) is not int or not 1 <= window <= 604_800:
        raise ValueError("Invalid lookback_seconds")
    if type(horizon) is not int or not 1 <= horizon <= 86_400:
        raise ValueError("Invalid horizon_seconds")
    return {
        "name": idea["name"].strip(), "size_weth": size, "min_net_bps": edge,
        "news_terms": list(dict.fromkeys(term.strip() for term in terms)),
        "lookback_seconds": window, "horizon_seconds": horizon,
    }


def _timestamp(x: object) -> bool:
    return type(x) is int and 0 < x <= 253_402_300_799


def _quotes(rows: list[dict], cutoff: int) -> list[dict]:
    """Ignore future records before checking for duplicates or computing prices."""
    by_block = {}
    for row in rows:
        if type(row) is not dict or not _timestamp(row.get("t")):
            raise ValueError("Invalid quote time")
        if row["t"] >= cutoff:
            continue
        # Raw archive rows model prices as of the block. For live data, permit
        # only a recorded, fresh import visible before the replay cutoff.
        seen = row.get("first_seen_ts", row["t"])
        if not _timestamp(seen) or not row["t"] <= seen < cutoff or seen - row["t"] > 15:
            continue
        follow = row.get("follow_only", False)
        if type(follow) is not bool:
            raise ValueError("Invalid quote role")
        merge_quote(by_block, {**validate_quote(row), "first_seen_ts": seen, "follow_only": follow})
    ordered = [by_block[b] for b in sorted(by_block)]
    if any(a["t"] > b["t"] for a, b in zip(ordered, ordered[1:])):
        raise ValueError("Quote time goes backwards as block height increases")
    return ordered


def _news_windows(times: list[int], versions: list[dict], idea: dict):
    """Produce (available, matched) counts at each time, without exposing article text.

    A revision closes the previous interval even if quarantined or undated.
    One-second ties respect the archive sequence. Ambiguous ties are excluded.
    """
    stories = defaultdict(dict)
    for row in versions:
        if type(row) is not dict:
            continue
        seen = row.get("first_seen_ts")
        if not _timestamp(seen) or not times or seen >= times[-1]:
            continue
        source, item = row.get("source"), row.get("id")
        if not _text(source, 256) or not _text(item, 256):
            continue
        history = stories[source, item]
        version = row.get("version", 0)
        if type(version) is not int or version < 0:
            version, row = 0, None
        key = (seen, version)
        history[key] = row if key not in history or history[key] == row else None

    available = [0] * (len(times) + 1)
    matched = [0] * (len(times) + 1)
    terms = [term.casefold() for term in idea["news_terms"]]
    for history in stories.values():
        # Work back through each version's visibility interval. Only the interval
        # end can depend on the next observation, never its contents.
        until = times[-1]
        for key in sorted(history, reverse=True):
            seen, _ = key
            row = history[key]
            end, until = until, seen
            if not row or row.get("quarantined") is not False or not _timestamp(row.get("published_ts")):
                continue
            published = row["published_ts"]
            start = bisect_right(times, max(seen, published))
            stop = bisect_right(times, min(end, published + idea["lookback_seconds"]))
            if start >= stop:
                continue
            title, excerpt = row.get("title", ""), row.get("excerpt", "")
            if not isinstance(title, str) or not isinstance(excerpt, str):
                continue
            text = (title[:1000] + "\n" + excerpt[:4000]).casefold()
            if not text.strip():
                continue
            available[start] += 1
            available[stop] -= 1
            if any(term in text for term in terms):
                matched[start] += 1
                matched[stop] -= 1
    # The extra slot closes intervals at the end of the timeline.
    available.pop()
    matched.pop()
    return zip(accumulate(available), accumulate(matched))


def _summary(results: list[tuple[int, float] | None]) -> dict:
    observed = [r for r in results if r is not None]
    positive = sum(bps > 0 for _, bps in observed)
    count = len(observed)
    return {
        "signals": len(results), "observed": count, "missing": len(results) - count, "positive": positive,
        "positive_fraction": positive / count if count else None,
        "mean_net_bps": round(fsum(bps for _, bps in observed) / count, 6) if count else None,
        "min_elapsed_seconds": min((delay for delay, _ in observed), default=None),
        "max_elapsed_seconds": max((delay for delay, _ in observed), default=None),
    }


def backtest_idea(idea: dict, rows: list[dict], news_versions: list[dict], *, as_of_ts: int) -> dict:
    """Check an idea against public block-time quotes. Selective re-quotes must carry follow_only=True.

    News terms match any literal substring of the then-visible title or excerpt.
    The baseline ignores news. The covered baseline requires a visible article,
    irrespective of its text. Both use the same economic filter and horizon.
    """
    idea = validate_idea(idea)
    if not _timestamp(as_of_ts):
        raise ValueError("Expected a positive as_of_ts in Unix seconds")
    quotes = _quotes(rows, as_of_ts)
    times = [row["t"] for row in quotes]
    size = FIXED_SIZES_WETH.index(idea["size_weth"])
    horizon = idea["horizon_seconds"]
    lag = min(15, horizon // 10)
    observations = with_news = matched = 0
    baseline, covered, strategy = [], [], []
    for row, (active, matches) in zip(quotes, _news_windows(times, news_versions, idea)):
        if row["follow_only"]:
            continue
        observations += 1
        with_news += active > 0
        matched += matches > 0
        _, buy, sell = best_cross_venue_route(row, size)
        leg = evaluate_route(row, buy, sell, size)
        edge = leg["net_usdc"] / leg["buy_usdc"] * 10_000
        if edge < idea["min_net_bps"] or (edge == 0 and idea["min_net_bps"] == 0):
            continue

        # Fix the signal and route before looking up its first eligible outcome.
        selected = not idea["news_terms"] or matches > 0
        target = row["t"] + horizon
        i = bisect_left(times, max(target, row["first_seen_ts"] + 1))
        outcome = None
        if i < len(quotes) and times[i] <= target + lag:
            later = evaluate_route(quotes[i], buy, sell, size)
            outcome = (times[i] - row["t"], later["net_usdc"] / later["buy_usdc"] * 10_000)
        baseline.append(outcome)
        if active:
            covered.append(outcome)
        if selected:
            strategy.append(outcome)

    if not observations:
        status = "insufficient_market_history"
    elif idea["news_terms"] and (not with_news or (baseline and not covered)):
        status = "insufficient_news_history"
    elif not baseline:
        status = "no_market_signals"
    elif not strategy:
        status = "no_matching_news"
    elif all(outcome is None for outcome in strategy):
        status = "missing_outcomes"
    else:
        status = "exploratory"
    return {
        "status": status, "exploratory": True, "measurement": "same_route_net_quote_after_costs",
        "idea": idea, "as_of_ts": as_of_ts, "horizon_seconds": horizon, "max_lag_seconds": lag,
        "observations": observations,
        "news_coverage": {"observations_with_news": with_news, "observations_matching_terms": matched},
        "baseline": _summary(baseline), "covered_baseline": _summary(covered), "strategy": _summary(strategy),
    }
