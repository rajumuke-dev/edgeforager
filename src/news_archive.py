"""Host-only, append-only history of screened public text, including withdrawals.

Never backdate a version to the publisher's timestamp. A rediscovery of the
same item after an edit is a *new* version, even if its text reverts.
"""
from __future__ import annotations

import json
import math
import sqlite3
import time
from collections.abc import Iterator
from contextlib import closing
from typing import Any

from .config import STATE_DIR

NEWS_PATH = STATE_DIR / "news.sqlite3"


def record_news_versions(items: list[dict[str, Any]], *, asset_class: str) -> list[dict[str, Any]]:
    """Append screened items in host arrival order. Never accept a supplied first-seen time."""
    if not items:
        return []
    NEWS_PATH.parent.mkdir(mode=0o700, exist_ok=True, parents=True)
    records = []
    with closing(sqlite3.connect(NEWS_PATH)) as db, db:
        db.execute("BEGIN IMMEDIATE")
        db.execute("""CREATE TABLE IF NOT EXISTS news (
                       version INTEGER PRIMARY KEY, asset TEXT NOT NULL, source TEXT NOT NULL,
                       item TEXT NOT NULL, seen INTEGER NOT NULL, payload TEXT NOT NULL)""")
        db.execute("CREATE INDEX IF NOT EXISTS news_latest ON news(asset,source,item,version)")
        # Rounded up because the replay clock has whole-second resolution. A
        # stalled or rewound clock must not place an edit before an older read.
        now = time.time()
        current_seen = math.ceil(now)
        last = db.execute("SELECT seen FROM news ORDER BY version DESC LIMIT 1").fetchone()
        if last and current_seen < last[0]:
            raise ValueError("Host clock moved backwards during news capture")
        for item in items:
            row = {k: v for k, v in item.items() if k not in ("first_seen_ts", "version")}
            published = row.get("published_ts")
            if type(published) is not int or not 0 < published <= now:
                row.update(quarantined=True, reason="invalid-publication-time")
            if row.get("quarantined") is not False:
                row.update(quarantined=True, title="", excerpt="")
                row.pop("triage", None)
            payload = json.dumps(row, sort_keys=True, allow_nan=False)
            key = (asset_class, row["source"], row["id"])
            previous = db.execute("""SELECT version, seen, payload FROM news
                                     WHERE asset=? AND source=? AND item=?
                                     ORDER BY version DESC LIMIT 1""", key).fetchone()
            if previous and previous[2] == payload:
                version, seen = previous[:2]
            else:
                seen = current_seen
                version = db.execute("""INSERT INTO news(asset,source,item,seen,payload)
                                        VALUES (?,?,?,?,?)""", (*key, seen, payload)).lastrowid
            records.append(dict(row, first_seen_ts=seen, version=version))
    return records


def _read(asset_class: str, cutoff: int | None = None) -> Iterator[dict[str, Any]]:
    if not NEWS_PATH.is_file():
        return
    # Selecting the latest known revision first is essential. Filtering
    # quarantined rows in the subquery would resurrect superseded articles.
    if cutoff is None:
        query = "SELECT version, seen, payload FROM news WHERE asset=? ORDER BY seen, version"
        params = (asset_class,)
    else:
        query = """SELECT version, seen, payload FROM news WHERE version IN (
                     SELECT MAX(version) FROM news WHERE asset=? AND seen<=? GROUP BY source,item)
                   ORDER BY seen DESC, version DESC"""
        params = (asset_class, cutoff)
    with closing(sqlite3.connect(NEWS_PATH.resolve().as_uri() + "?mode=ro", uri=True)) as db:
        for version, seen, payload in db.execute(query, params):
            yield dict(json.loads(payload), version=version, first_seen_ts=seen)


def iter_news_versions(*, asset_class: str = "crypto") -> Iterator[dict[str, Any]]:
    """Host replay only. Includes withdrawals. Never stage the full stream in a past decision."""
    yield from _read(asset_class)


def get_news_as_of(cutoff_ts: int, *, asset_class: str = "crypto", limit: int = 100) -> list[dict[str, Any]]:
    """Latest eligible text and contemporaneous metadata per item at this UTC epoch second."""
    if type(cutoff_ts) is not int or type(limit) is not int or limit < 0:
        raise ValueError("Expected integer Unix seconds and a nonnegative integer limit")
    result = []
    for row in _read(asset_class, cutoff_ts):
        if len(result) >= limit:
            break
        if not row["quarantined"] and 0 < row["published_ts"] <= cutoff_ts:
            result.append(row)
    return result
