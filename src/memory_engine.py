"""Closed-loop outcome settlement, mistake reflection, and OpenClaw MEMORY.md learning engine.

Evaluates past research decisions against real subsequent market evolution without
rewriting original decisions. Distills validated mistakes (FALSE_POSITIVE / MISSED_OPPORTUNITY)
into structured lessons and syncs them to OpenClaw's workspace MEMORY.md so future
investigations actively recall and correct past judgment errors.
"""
from __future__ import annotations

import datetime as dt
import json
from pathlib import Path
from typing import Any

from .calculator import evaluate_route
from .collector import load_archived_block
from .config import CARDS_DIR, MEMORY_DIR, ensure_dirs
from .sandbox import ANALYST_HOME

SETTLEMENTS_PATH = MEMORY_DIR / "settlements.jsonl"
LESSONS_PATH = MEMORY_DIR / "lessons.jsonl"


def load_settlements() -> list[dict[str, Any]]:
    ensure_dirs()
    if not SETTLEMENTS_PATH.exists():
        return []
    return [json.loads(l) for l in SETTLEMENTS_PATH.read_text().splitlines() if l.strip()]


def load_lessons() -> list[dict[str, Any]]:
    ensure_dirs()
    if not LESSONS_PATH.exists():
        return []
    return [json.loads(l) for l in LESSONS_PATH.read_text().splitlines() if l.strip()]


def find_card(card_id: str) -> dict[str, Any]:
    path = CARDS_DIR / f"{card_id}.json"
    if not path.exists():
        # Allow prefix match for convenience
        matches = sorted(CARDS_DIR.glob(f"{card_id}*.json"))
        if not matches:
            raise FileNotFoundError(f"No card found matching '{card_id}' in {CARDS_DIR}")
        path = matches[-1]
    return json.loads(path.read_text())


def classify_outcome(verdict: str, realized_edge_bps: float) -> str:
    v = verdict.upper()
    if v == "REVIEW":
        return "HIT" if realized_edge_bps > 0 else "FALSE_POSITIVE"
    if v in ("REJECT", "EXPIRED"):
        return "MISSED_OPPORTUNITY" if realized_edge_bps >= 15.0 else "CORRECT_REJECT"
    return "NEUTRAL"


def compute_track_record(settlements: list[dict[str, Any]] | None = None) -> dict[str, Any]:
    rows = settlements if settlements is not None else load_settlements()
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


def sync_openclaw_memory_md() -> Path:
    """Sync validated track record and distilled mistake lessons into OpenClaw's workspace MEMORY.md."""
    ensure_dirs()
    track = compute_track_record()
    lessons = load_lessons()

    lines = [
        "# AlphaLock Validated Research Memory",
        "",
        "This file is maintained ONLY by the trusted host validator from settled, verified market outcomes.",
        "Raw untrusted external text is never written here.",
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

    ws_dir = ANALYST_HOME / "workspace"
    ws_dir.mkdir(parents=True, exist_ok=True)
    mem_path = ws_dir / "MEMORY.md"
    mem_path.write_text("\n".join(lines) + "\n")
    return mem_path


def settle_card_outcome(
    card_id: str,
    realized_edge_bps: float,
    market_note: str = "",
    later_ref: str = "",
    custom_lesson: str | None = None,
) -> dict[str, Any]:
    """Settle a past decision against actual market evolution and distill a lesson if it was a mistake."""
    ensure_dirs()
    card = find_card(card_id)
    am = card.get("alpha_metrics") or {}
    expected_bps = float(am.get("expected_edge_bps", 0.0))
    verdict = str(card.get("verdict", "REJECT"))
    ac = str(card.get("asset_class", am.get("asset_class", "crypto")))
    instrument = str(am.get("instrument") or card.get("snapshot_id"))

    outcome_class = classify_outcome(verdict, realized_edge_bps)
    pred_err = round(realized_edge_bps - expected_bps, 2)
    now_iso = dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds")

    settlement = {
        "settled_utc": now_iso,
        "card_id": card["card_id"],
        "snapshot_id": card["snapshot_id"],
        "block": card["block"],
        "asset_class": ac,
        "instrument": instrument,
        "original_verdict": verdict,
        "expected_edge_bps": expected_bps,
        "realized_edge_bps": round(realized_edge_bps, 2),
        "prediction_error_bps": pred_err,
        "outcome_class": outcome_class,
        "later_ref": later_ref,
        "market_note": market_note,
    }
    with SETTLEMENTS_PATH.open("a") as f:
        f.write(json.dumps(settlement) + "\n")

    lesson_rec = None
    if outcome_class in ("FALSE_POSITIVE", "MISSED_OPPORTUNITY"):
        if custom_lesson:
            lesson_text = custom_lesson
        elif outcome_class == "FALSE_POSITIVE":
            lesson_text = (
                f"Overestimated edge by {abs(pred_err):.2f} bps ({expected_bps:+.2f} -> {realized_edge_bps:+.2f} bps). "
                f"{market_note or 'Signal decayed before execution; tighten cost/catalyst confirmation before marking REVIEW.'}"
            )
        else:
            lesson_text = (
                f"Underestimated edge by {abs(pred_err):.2f} bps ({expected_bps:+.2f} -> {realized_edge_bps:+.2f} bps). "
                f"{market_note or 'Review threshold may have been overly conservative for this setup.'}"
            )
        lesson_rec = {
            "settled_utc": now_iso,
            "card_id": card["card_id"],
            "block": card["block"],
            "asset_class": ac,
            "instrument": instrument,
            "outcome_class": outcome_class,
            "expected_edge_bps": expected_bps,
            "realized_edge_bps": round(realized_edge_bps, 2),
            "lesson": lesson_text,
        }
        with LESSONS_PATH.open("a") as f:
            f.write(json.dumps(lesson_rec) + "\n")

    mem_path = sync_openclaw_memory_md()
    return {"settlement": settlement, "lesson": lesson_rec, "memory_md": str(mem_path)}


def settle_dex_follow_block(card_id: str, delta_blocks: int = 1) -> dict[str, Any]:
    """Automatically settle a Base DEX card against the archived later block (B + delta)."""
    card = find_card(card_id)
    blk = int(card["block"])
    nums = card.get("authoritative_numbers", {})
    route = nums.get("route") or {}
    buy, sell = route.get("buy_pool"), route.get("sell_pool")
    size_weth = float(nums.get("matched_size_weth", 0.07))
    size_idx = 1 if abs(size_weth - 0.70) < 0.1 else 0

    later_raw = load_archived_block(blk + delta_blocks, use_follow=True)
    later_leg = evaluate_route(later_raw, buy, sell, size_index=size_idx)
    notional = max(float(later_leg["buy_usdc"]), 1e-6)
    realized_bps = round((float(later_leg["net_usdc"]) / notional) * 10_000.0, 2)
    note = (
        f"Requoted fixed route {buy}->{sell} at B+{delta_blocks} (block {blk + delta_blocks}): "
        f"net decayed to {later_leg['net_usdc']:+.4f} USDC ({realized_bps:+.2f} bps)."
    )
    return settle_card_outcome(
        card_id=card["card_id"],
        realized_edge_bps=realized_bps,
        market_note=note,
        later_ref=f"block:{blk + delta_blocks}",
    )


def build_recall_bundle(asset_class: str | None = None, cutoff_block: int | None = None) -> dict[str, Any]:
    """Build the read-only lessons & track record bundle staged into OpenShell B."""
    settlements = load_settlements()
    lessons = load_lessons()
    if cutoff_block is not None:
        # Strict causal cutoff for historical replays (if block looks like a Base block, filter >= cutoff)
        if cutoff_block < 1_000_000_000:
            settlements = [s for s in settlements if int(s.get("block", 0)) < cutoff_block or int(s.get("block", 0)) > 1_000_000_000]
            lessons = [l for l in lessons if int(l.get("block", 0)) < cutoff_block or int(l.get("block", 0)) > 1_000_000_000]
    if asset_class and asset_class != "all":
        ac_lessons = [l for l in lessons if l.get("asset_class") == asset_class]
    else:
        ac_lessons = lessons
    return {
        "track_record": compute_track_record(settlements),
        "relevant_lessons": ac_lessons[-10:],
        "all_lessons_count": len(lessons),
    }
