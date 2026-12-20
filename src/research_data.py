"""Read-only public Base history for local discovery and host-side replay.

The archive is a reconstruction of historical chain state. Live observations
add a second clock from the host. Never infer an earlier import from a file's
mtime or from today's replay time.
"""
from __future__ import annotations

import datetime as dt
import json
from pathlib import Path

from .calculator import FIXED_SIZES_WETH, POOLS
from .config import CONFIG_DIR, REPO_ROOT, STAGED_DIR

_GRID = ("maker-study/older/older.jsonl", "probability/archive/prior.jsonl",
         "earlier.jsonl", "quotes.jsonl")
_FOLLOW = ("earlier-follow.jsonl", "follow.jsonl")
_FIELDS = ("b", "t", "base", "l1", *POOLS)


def _check_cutoff(ts: int) -> None:
    if type(ts) is not int or ts <= 0:
        raise ValueError("A positive Unix timestamp in seconds is required")


def _before(row: dict, cutoff: int) -> bool:
    if not isinstance(row, dict) or type(row.get("t")) is not int or row["t"] <= 0:
        raise ValueError("Invalid Base observation time")
    return row["t"] < cutoff


def validate_quote(raw: dict) -> dict:
    """Project only fixed public multicall fields, never private or arbitrary metadata."""
    if not isinstance(raw, dict):
        raise ValueError("Invalid Base observation")
    for key in ("b", "t", "base", "l1"):
        value = raw.get(key)
        minimum = 1 if key in ("b", "t") else 0
        if type(value) is not int or not minimum <= value < 2**256:
            raise ValueError("Invalid Base observation field")
    for key in POOLS:
        values = raw.get(key)
        if (type(values) is not list or len(values) != 1 + 2 * len(FIXED_SIZES_WETH)
                or any(type(v) is not int or not 0 < v < 2**256 for v in values)):
            raise ValueError("Missing or invalid Base pool quote")
    return {key: list(raw[key]) if key in POOLS else raw[key] for key in _FIELDS}


def _timestamp(value: str) -> float:
    parsed = dt.datetime.fromisoformat(value)
    if parsed.tzinfo is None:
        raise ValueError("Missing timestamp offset")
    return parsed.timestamp()


def _live_quote(bundle: dict, cutoff: int) -> dict | None:
    if (not isinstance(bundle, dict) or bundle.get("source_mode") != "live-openshell-a"
            or bundle.get("venue") != "base-dex" or bundle.get("asset_class") != "crypto"):
        return None
    imported = _timestamp(bundle["first_seen_utc"])
    if imported >= cutoff:
        return None
    raw = validate_quote(bundle["raw_quotes"])
    if (type(bundle["block"]) is not int or bundle["block"] != raw["b"]
            or _timestamp(bundle["observed_utc"]) != raw["t"] or raw["t"] > imported):
        return None

    desc = bundle["request_descriptor"]
    receipt = bundle["request_capture"]
    if not isinstance(desc, dict) or not isinstance(receipt, dict):
        return None
    count = receipt.get("request_count")
    if (type(count) is not int or count < 1 or desc.get("source_mode") != bundle["source_mode"]
            or desc.get("asset_class") != "crypto" or desc.get("has_base_dex") is not True
            or desc.get("block_or_ts") != raw["b"]):
        return None
    # Before the explicit flag, a recheck issued a single Base RPC without a
    # status/news request. Never promote a single-request record to a signal.
    follow = desc.get("quotes_only", count == 1)
    if type(follow) is not bool or (count == 1 and not follow):
        return None
    return {**raw, "first_seen_ts": int(imported), "follow_only": follow}


def merge_quote(index: dict[int, dict], row: dict) -> None:
    """Merge a verified row with explicit first_seen_ts and follow_only metadata."""
    prior = index.get(row["b"])
    if prior is not None:
        if any(row[key] != prior[key] for key in _FIELDS):
            raise ValueError(f"Conflicting Base observations at block {row['b']}")
        # Repeated checks cannot backdate the first scheduled capture.
        if (prior["follow_only"], prior["first_seen_ts"]) <= (row["follow_only"], row["first_seen_ts"]):
            return
    index[row["b"]] = row


def load_research_quotes(*, as_of_ts: int, archive: Path | None = None,
                         staged: Path | None = None) -> list[dict]:
    """Read scheduled and outcome-only quotes strictly before the supplied cutoff."""
    _check_cutoff(as_of_ts)
    if archive is None:
        archive = REPO_ROOT / "dex-lab"
        if not all((archive / name).is_file() for name in _GRID):
            archive = CONFIG_DIR / "replay"
    trusted = {}
    for name in (*_GRID, *_FOLLOW):
        path = archive / name
        if not path.is_file() or path.is_symlink():
            continue
        with path.open() as stream:
            for line in stream:
                if not line.strip():
                    continue
                record = json.loads(line)
                if _before(record, as_of_ts):
                    raw = validate_quote(record)
                    merge_quote(trusted, {**raw, "first_seen_ts": raw["t"], "follow_only": name in _FOLLOW})

    live = {}
    for path in (staged if staged is not None else STAGED_DIR).glob("*.json"):
        if path.is_symlink() or not path.is_file():
            continue
        try:
            row = _live_quote(json.loads(path.read_text()), as_of_ts)
        except (ValueError, TypeError, KeyError, OverflowError, OSError):
            # A capture may still be in progress. It is never evidence until complete.
            continue
        if row is not None and row["b"] not in trusted:
            merge_quote(live, row)
    return sorted((*trusted.values(), *live.values()), key=lambda row: (row["t"], row["b"]))


def discovery_rows(rows: list[dict], cutoff_ts: int) -> list[dict]:
    """Only these point-in-time scheduled rows may be staged for hypothesis discovery."""
    _check_cutoff(cutoff_ts)
    selected = {}
    for row in rows:
        if not _before(row, cutoff_ts) or row.get("follow_only", False) is not False:
            continue
        seen = row.get("first_seen_ts", row["t"])
        if type(seen) is int and row["t"] <= seen < cutoff_ts:
            merge_quote(selected, {**validate_quote(row), "first_seen_ts": seen, "follow_only": False})
    return sorted(selected.values(), key=lambda row: (row["t"], row["b"]))
