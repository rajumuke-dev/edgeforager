"""Closed-loop outcome settlement, mistake reflection, and OpenClaw MEMORY.md learning engine.

Evaluates past research decisions against real subsequent market evolution without
rewriting original decisions. Distills validated mistakes (FALSE_POSITIVE / MISSED_OPPORTUNITY)
into structured lessons and syncs them to OpenClaw's workspace MEMORY.md so future
investigations actively recall and correct past judgment errors.
"""
from __future__ import annotations

import datetime as dt
import fcntl
import json
import math
import re
import tempfile
from pathlib import Path
from typing import Any

from .calculator import FIXED_SIZES_WETH, evaluate_route
from .collector import load_archived_block
from .config import CARDS_DIR, MEMORY_DIR, ensure_dirs
from .sandbox import ANALYST_HOME

SETTLEMENTS_PATH = MEMORY_DIR / "settlements.jsonl"
LESSONS_PATH = MEMORY_DIR / "lessons.jsonl"


LIVE_SOURCE = "live-openshell-a"
BLOCK_SOURCES = {"archive", "pinned-openshell-a"}


class DuplicateSettlement(ValueError):
    """Another watch process or earlier cycle already graded this decision."""


def is_production_strategy(name: str | None) -> bool:
    return isinstance(name, str) and bool(name) and not re.match(
        r"^(?:demo|test|verify|m[12])(?:[-_.]|$)", name, re.I,
    )


def utc_seconds(value: Any) -> float | None:
    """Require timezone-aware timestamps. An unknown time is never evidence."""
    try:
        stamp = dt.datetime.fromisoformat(value)
        return stamp.timestamp() if stamp.tzinfo is not None else None
    except (TypeError, ValueError, OverflowError, OSError):
        return None


def _read_records(path: Path) -> list[dict[str, Any]]:
    if not path.exists():
        return []
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]


def load_settlements() -> list[dict[str, Any]]:
    """Full ledger for audit and duplicate detection. Use build_recall_bundle for model input."""
    return _read_records(SETTLEMENTS_PATH)


def load_lessons() -> list[dict[str, Any]]:
    """Default dashboard view excludes all test, unverified and replay lessons."""
    return _visible_memory()[1]


def find_card(card_id: str) -> dict[str, Any]:
    if not card_id or "/" in card_id or "\x00" in card_id:
        raise ValueError("Invalid card ID")
    path = CARDS_DIR / f"{card_id}.json"
    if not path.exists():
        matches = [p for p in CARDS_DIR.glob("*.json") if p.stem.startswith(card_id)]
        if not matches:
            raise FileNotFoundError(f"No card found matching '{card_id}' in {CARDS_DIR}")
        if len(matches) != 1:
            raise ValueError("Ambiguous card prefix. Use a unique card ID.")
        path = matches[0]
    return json.loads(path.read_text())


def classify_outcome(verdict: str, realized_edge_bps: float) -> str:
    v = verdict.upper()
    if v == "REVIEW":
        return "HIT" if realized_edge_bps > 0 else "FALSE_POSITIVE"
    if v in ("REJECT", "EXPIRED"):
        return "MISSED_OPPORTUNITY" if realized_edge_bps >= 15.0 else "CORRECT_REJECT"
    return "NEUTRAL"


def compute_track_record(settlements: list[dict[str, Any]] | None = None) -> dict[str, Any]:
    rows = settlements if settlements is not None else _visible_memory()[0]
    if not rows:
        return {
            "total_settled": 0,
            "hits": 0,
            "false_positives": 0,
            "correct_rejects": 0,
            "missed_opportunities": 0,
            "avg_prediction_error_bps": 0.0,
        }
    counts = {"HIT": 0, "FALSE_POSITIVE": 0, "CORRECT_REJECT": 0, "MISSED_OPPORTUNITY": 0}
    errs = []
    for r in rows:
        oc = r.get("outcome_class", "")
        if oc in counts:
            counts[oc] += 1
        if "prediction_error_bps" in r:
            errs.append(float(r["prediction_error_bps"]))
    return {
        "total_settled": len(rows),
        "hits": counts["HIT"],
        "false_positives": counts["FALSE_POSITIVE"],
        "correct_rejects": counts["CORRECT_REJECT"],
        "missed_opportunities": counts["MISSED_OPPORTUNITY"],
        "avg_prediction_error_bps": round(sum(errs) / len(errs), 2) if errs else 0.0,
    }


def analyst_workspace(*, production: bool, bedrock: bool) -> Path:
    """Never reuse a local tool workspace for cloud inference or a live one for replay."""
    if bedrock:
        return MEMORY_DIR / ("bedrock-live" if production else "bedrock-replay")
    return ANALYST_HOME / "workspace" if production else MEMORY_DIR / "replay"


def sync_openclaw_memory_md(recall: dict[str, Any] | None = None, *, bedrock: bool = False) -> Path:
    """Render the same filtered view as the model. Never stage a test run in the live workspace."""
    ensure_dirs()
    if recall is None:
        recall = build_recall_bundle(source_mode=LIVE_SOURCE, strategy_id=None)
    track = recall["track_record"]
    lessons = recall["relevant_lessons"]

    lines = [
        "# EdgeForager Validated Research Memory",
        "",
        "This file is maintained ONLY by the trusted host validator from settled, verified market outcomes.",
        "Raw untrusted external text is never written here.",
        "Base outcomes measure later paper quotes. They do not establish fills, profit or delivery.",
        "",
        "## Settled Track Record",
        f"- Total settled decisions: {track['total_settled']}",
        f"- Hits: {track['hits']} | False Positives: {track['false_positives']} | "
        f"Correct Rejects: {track['correct_rejects']} | Missed Opportunities: {track['missed_opportunities']}",
        f"- Mean prediction error: {track['avg_prediction_error_bps']:+.2f} bps",
        "",
        "## Distilled Lessons from Past Mistakes",
    ]
    if not lessons:
        lines.append("- No settled mistakes recorded yet.")
    else:
        for les in lessons[-20:]:
            lines.append(
                f"- [{les['asset_class']} · {les['outcome_class']}] {les['instrument']} "
                f"(expected {les['expected_edge_bps']:+.2f} bps -> realized {les['realized_edge_bps']:+.2f} bps): "
                f"{les['lesson']}"
            )

    ws_dir = analyst_workspace(production=recall["production"], bedrock=bedrock)
    ws_dir.mkdir(parents=True, exist_ok=True)
    mem_path = ws_dir / "MEMORY.md"
    with tempfile.NamedTemporaryFile(mode="w", dir=ws_dir, delete=False) as tmp:
        tmp.write("\n".join(lines) + "\n")
    Path(tmp.name).replace(mem_path)
    return mem_path


def settle_card_outcome(
    card_id: str,
    realized_edge_bps: float,
    market_note: str = "",
    later_ref: str = "",
    custom_lesson: str | None = None,
    *,
    available_block: int | None = None,
    quote_evidence: dict[str, Any] | None = None,
) -> dict[str, Any]:
    """Record verified evidence or an audit-only manual result, once per decision."""
    ensure_dirs()
    card = find_card(card_id)
    am = card.get("alpha_metrics") or {}
    expected = float(am.get("expected_edge_bps", 0.0))
    if not math.isfinite(expected) or not math.isfinite(realized_edge_bps):
        raise ValueError("Outcome figures must be finite")
    verdict = card["verdict"]
    if (card.get("rejected_by_validator") is not False or card.get("model_verdict", verdict) != verdict
            or verdict not in ("REVIEW", "REJECT")):
        raise ValueError("Unvalidated or abstained decisions cannot be graded")
    if am.get("direction") in {"EVENT_WATCH", "FLAT"}:
        raise ValueError("A watch-only observation has no position to settle")

    source = card.get("source_mode")
    strategy = card.get("strategy_id")
    verification = "manual"
    if available_block is not None:
        if source not in BLOCK_SOURCES or available_block <= card["block"]:
            raise ValueError("A replay needs a later verified block")
        verification = "archive-route"
    elif quote_evidence is not None:
        if source != LIVE_SOURCE or not is_production_strategy(strategy):
            raise ValueError("A live outcome needs a production strategy and live quotes")
        verification = "live-quote"
        if quote_evidence.get("kind") == "base-dex":
            available_block = quote_evidence["later_block"]
            if type(available_block) is not int or available_block <= card["block"]:
                raise ValueError("A Base outcome must strictly follow the original block")
    realized = round(realized_edge_bps, 2)
    outcome = classify_outcome(verdict, realized)
    if quote_evidence and quote_evidence.get("kind") == "base-dex":
        # Keep the measurement even for forced rejections. A later price cannot
        # retroactively make an unfunded or ineligible decision an analyst error.
        if quote_evidence.get("entry_eligible") is not True:
            outcome = "INELIGIBLE"
    error = round(realized - expected, 2)
    settlement = {
        "settled_utc": dt.datetime.now(dt.timezone.utc).isoformat(),
        "card_id": card["card_id"],
        "snapshot_id": card["snapshot_id"],
        "block": card["block"],
        "available_block": available_block,
        "quote_evidence": quote_evidence,
        "verification": verification,
        "source_mode": source,
        "strategy_id": strategy,
        "asset_class": am.get("asset_class") or card.get("asset_class"),
        "instrument": quote_evidence["symbol"] if quote_evidence else am.get("instrument") or card["snapshot_id"],
        "original_verdict": verdict,
        "expected_edge_bps": expected,
        "realized_edge_bps": realized,
        "prediction_error_bps": error,
        "outcome_class": outcome,
        "later_ref": later_ref,
        "market_note": market_note,
    }
    # Keep hand-entered performance and prose auditable, never in the learning channel.
    lesson = None
    if verification == "manual":
        settlement["manual_lesson"] = custom_lesson
    elif outcome in ("FALSE_POSITIVE", "MISSED_OPPORTUNITY"):
        label = "Overestimated" if outcome == "FALSE_POSITIVE" else "Underestimated"
        lesson = {
            **settlement,
            "lesson": f"{label} edge by {abs(error):.2f} bps. {market_note}",
        }

    with (MEMORY_DIR / ".settlement.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        for row in load_settlements():
            if row.get("card_id") == card["card_id"]:
                raise DuplicateSettlement(f"Card already settled: {card['card_id']}")
            if quote_evidence and (row.get("quote_evidence") or {}).get("entry_key") == quote_evidence["entry_key"]:
                raise DuplicateSettlement("Quote already settled for this strategy and direction.")
        with SETTLEMENTS_PATH.open("a") as stream:
            stream.write(json.dumps(settlement, allow_nan=False) + "\n")
        if lesson:
            with LESSONS_PATH.open("a") as stream:
                stream.write(json.dumps(lesson, allow_nan=False) + "\n")

    view = build_recall_bundle(
        source_mode=source, strategy_id=strategy,
        cutoff_block=available_block + 1 if verification == "archive-route" else None,
    )
    path = sync_openclaw_memory_md(view, bedrock=(card.get("runtime") or {}).get("backend") == "bedrock")
    return {"settlement": settlement, "lesson": lesson, "memory_md": str(path)}


def settle_dex_follow_block(card_id: str, delta_blocks: int = 1) -> dict[str, Any]:
    """Requote the exact original route and size at a later archived block."""
    card = find_card(card_id)
    if type(delta_blocks) is not int or delta_blocks <= 0:
        raise ValueError("The follow-up must be a strictly later block")
    later_block = int(card["block"]) + delta_blocks
    nums = card["authoritative_numbers"]
    route = nums["route"]
    buy, sell = route["buy_pool"], route["sell_pool"]
    size_idx = FIXED_SIZES_WETH.index(float(nums["matched_size_weth"]))
    later_raw = load_archived_block(later_block, use_follow=True)
    if later_raw["b"] != later_block:
        raise ValueError("Mismatched follow-up block")
    leg = evaluate_route(later_raw, buy, sell, size_index=size_idx)
    realized = round(float(leg["net_usdc"]) / float(leg["buy_usdc"]) * 10_000.0, 2)
    note = (
        f"Requoted fixed route {buy}->{sell} at B+{delta_blocks} (block {later_block}). "
        f"Net quote {leg['net_usdc']:+.4f} USDC ({realized:+.2f} bps)."
    )
    return settle_card_outcome(
        card_id=card["card_id"],
        realized_edge_bps=realized,
        market_note=note,
        later_ref=f"block:{later_block}",
        available_block=later_block,
    )


def _visible_memory(
    asset_class: str | None = None,
    cutoff_block: int | None = None,
    strategy_id: str | None = None,
    source_mode: str = LIVE_SOURCE,
    cutoff_utc: str | None = None,
) -> tuple[list[dict[str, Any]], list[dict[str, Any]]]:
    """Scope both statistics and examples to the same information available at decision time."""
    # Mixed live snapshots can use a Base height as their ID. Never treat it as Unix time.
    cutoff_time = utc_seconds(cutoff_utc) if cutoff_utc is not None else None
    if source_mode == LIVE_SOURCE and (cutoff_block is not None or cutoff_utc is not None) and cutoff_time is None:
        return [], []
    eligible = {}
    for row in load_settlements():
        strategy = row.get("strategy_id")
        if not strategy or row.get("source_mode") != source_mode:
            continue
        if strategy_id is None:
            if not is_production_strategy(strategy):
                continue
        elif strategy != strategy_id:
            continue
        if asset_class and asset_class != "all" and row.get("asset_class") != asset_class:
            continue
        if source_mode in BLOCK_SOURCES:
            available = row.get("available_block")
            if row.get("verification") != "archive-route" or type(available) is not int:
                continue
            if available <= row["block"] or (cutoff_block is not None and available >= cutoff_block):
                continue
        elif source_mode == LIVE_SOURCE:
            settled_time = utc_seconds(row.get("settled_utc"))
            if row.get("verification") != "live-quote" or settled_time is None:
                continue
            if cutoff_time is not None and settled_time >= cutoff_time:
                continue
            # A newly imported duplicate or reorg can have a later wall clock yet
            # refer to the same or an earlier Base block. Require both cutoffs.
            if (row.get("quote_evidence") or {}).get("kind") == "base-dex":
                if row["quote_evidence"].get("entry_eligible") is not True:
                    continue
                available = row.get("available_block")
                if (type(available) is not int or available <= row["block"]
                        or (cutoff_block is not None and available >= cutoff_block)):
                    continue
        else:
            continue
        eligible[row["card_id"]] = row

    lessons = []
    for item in _read_records(LESSONS_PATH):
        match = eligible.get(item.get("card_id"))
        if match and all(item.get(k) == v for k, v in match.items()):
            lessons.append(item)
    return list(eligible.values()), lessons


def build_recall_bundle(
    asset_class: str | None = None,
    cutoff_block: int | None = None,
    *,
    strategy_id: str | None = "default",
    source_mode: str = "archive",
    cutoff_utc: str | None = None,
) -> dict[str, Any]:
    """Only verified earlier outcomes enter the analyst's files and aggregate statistics."""
    rows, lessons = _visible_memory(asset_class, cutoff_block, strategy_id, source_mode, cutoff_utc)
    # Keep raw proof on the host and exclude today's wall clock from historical replays.
    available_key = "settled_utc" if source_mode == LIVE_SOURCE else "available_block"
    fields = ("card_id", "block", available_key, "asset_class", "instrument", "original_verdict",
              "outcome_class", "expected_edge_bps", "realized_edge_bps")
    return {
        "production": source_mode == LIVE_SOURCE and (strategy_id is None or is_production_strategy(strategy_id)),
        "track_record": compute_track_record(rows),
        "relevant_lessons": [{k: row[k] for k in (*fields, "lesson")} for row in lessons[-10:]],
        "all_lessons_count": len(lessons),
        "settled_records": [{k: row[k] for k in fields} for row in rows[-10:]],
    }
