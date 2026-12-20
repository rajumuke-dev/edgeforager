"""Continuous autonomous research daemon (`./alphalock watch`) with auto-settlement & soak metrics.

Keeps the local model broker warm across cycles, runs OpenShell A -> Nemotron Decision 8B ->
OpenShell B -> Validator on a fixed interval, automatically settles prior open cards against
newly observed prices (updating OpenClaw MEMORY.md), and logs soak health metrics.
"""
from __future__ import annotations

import datetime as dt
import json
import math
import signal
import time
from typing import Any

from .alpha_score import MAX_QUOTE_AGE_SECONDS, SETTLEMENT_HORIZON_SECONDS
from .broker import DEFAULT_BROKER_PORT, LocalLlamaManager, LocalModelBroker
from .config import AUDIT_DIR, CARDS_DIR, UserProfile, ensure_dirs, load_profile
from .memory_engine import (
    LIVE_SOURCE, is_production_strategy, load_settlements, settle_card_outcome, utc_seconds,
)
from .notifier import format_card_summary


_POSITION_SIGN = {
    "MOMENTUM_LONG": 1, "MEAN_REVERSION_LONG": 1,
    "MOMENTUM_SHORT": -1, "MEAN_REVERSION_SHORT": -1,
}


def _quote_key(item: dict[str, Any]) -> tuple[str, ...] | None:
    # No stable contract, side and trade timestamp for EVENT_WATCH. Never grade it.
    key = tuple(item.get(field) for field in ("asset_class", "venue", "symbol", "currency"))
    if key[0] not in ("stocks", "commodities") or not all(isinstance(k, str) and k for k in key):
        return None
    return key


def _fresh_quote(item: dict[str, Any], as_of: float) -> bool:
    price, stamp = item.get("price"), item.get("observed_ts")
    return (
        type(stamp) is int and stamp > 0 and 0 <= as_of - stamp <= MAX_QUOTE_AGE_SECONDS
        and type(price) in (float, int) and math.isfinite(price) and price > 0
    )


def auto_settle_open_cards(new_bundle: dict[str, Any], strategy_id: str = "watch") -> list[dict[str, Any]]:
    """Grade only a new, directional quote from the same live strategy and instrument."""
    imported = utc_seconds(new_bundle.get("first_seen_utc"))
    if (new_bundle.get("source_mode") != LIVE_SOURCE or not is_production_strategy(strategy_id)
            or not imported or imported > time.time() or not new_bundle.get("snapshot_id") or not CARDS_DIR.exists()):
        return []

    # Fail closed on duplicate quotes for a venue and currency rather than taking the last one.
    quotes = {}
    for instrument in new_bundle.get("instruments") or []:
        key = _quote_key(instrument)
        if key is not None:
            quotes[key] = instrument if key not in quotes else None
    if not quotes:
        return []

    prior = load_settlements()
    already_settled = {s.get("card_id") for s in prior}
    seen_entries = {
        e["entry_key"] for row in prior if (e := row.get("quote_evidence")) and e.get("entry_key")
    }
    settled_results = []
    for card_path in sorted(CARDS_DIR.glob("*.json")):
        try:
            card = json.loads(card_path.read_text())
        except (OSError, ValueError):
            continue
        cid = card.get("card_id")
        if (cid != card_path.stem or cid in already_settled or card.get("source_mode") != LIVE_SOURCE
                or card.get("strategy_id") != strategy_id or card.get("rejected_by_validator") is not False
                or card.get("verdict") not in ("REVIEW", "REJECT")
                or card.get("model_verdict", card.get("verdict")) != card.get("verdict")
                or card.get("snapshot_id") == new_bundle["snapshot_id"]):
            continue

        decision = utc_seconds(card.get("created_utc"))
        initial_import = utc_seconds(card.get("first_seen_utc"))
        ranked = (card.get("alpha_metrics") or {}).get("ranked_universe")
        if not ranked or not decision or not initial_import or not initial_import <= decision < imported:
            continue
        top = ranked[0]
        key = _quote_key(top)
        later = quotes.get(key)
        sign = _POSITION_SIGN.get(top.get("direction"))
        if not later or not sign or not _fresh_quote(top, decision) or not _fresh_quote(later, imported):
            continue
        # Exchange time, import time, and decision time are distinct. A chain height is none of them.
        horizon = top.get("settlement_horizon_seconds", SETTLEMENT_HORIZON_SECONDS)
        if (type(horizon) is not int or horizon < SETTLEMENT_HORIZON_SECONDS
                or top["observed_ts"] > initial_import or later["observed_ts"] < decision + horizon):
            continue
        cost = top.get("modeled_cost_bps")
        if type(cost) not in (float, int) or not math.isfinite(cost) or cost < 0:
            continue

        # Multiple watch cycles may produce a card from one quote. Grade that view only once.
        entry_key = json.dumps([strategy_id, *key, top["observed_ts"], top["direction"]])
        if entry_key in seen_entries:
            continue
        move = (later["price"] / top["price"] - 1) * 10_000
        net = round(move * sign - cost, 2)
        if not math.isfinite(net):
            continue
        note = (
            f"Requoted {top['symbol']} ({top['direction']}) from {top['price']:.4f} "
            f"to {later['price']:.4f}, net {net:+.2f} bps after {cost:.2f} bps modeled cost."
        )
        result = settle_card_outcome(
            cid, net, market_note=note, later_ref=f"snapshot:{new_bundle['snapshot_id']}",
            quote_evidence={
                "entry_key": entry_key,
                "symbol": top["symbol"],
                "entry_observed_ts": top["observed_ts"],
                "later_observed_ts": later["observed_ts"],
                "later_imported_utc": new_bundle["first_seen_utc"],
                "horizon_seconds": horizon,
            },
        )
        settled_results.append(result)
        already_settled.add(cid)
        seen_entries.add(entry_key)
    return settled_results


def run_watch_loop(
    asset_class: str = "all",
    interval_seconds: int = 60,
    max_cycles: int = 0,
    live_decision: bool = True,
    strategy_id: str = "watch",
    broker_port: int = DEFAULT_BROKER_PORT,
) -> dict[str, Any]:
    """Run the autonomous AlphaLock watch loop with bounded backoff and soak telemetry."""
    from .cli import run_single_cycle

    ensure_dirs()
    profile: UserProfile = load_profile()
    stop_flag = {"stop": False}

    def _handle_sig(signum: int, frame: Any) -> None:
        stop_flag["stop"] = True

    prev_int = signal.signal(signal.SIGINT, _handle_sig)
    prev_term = signal.signal(signal.SIGTERM, _handle_sig)

    soak: dict[str, Any] = {
        "started_utc": dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds"),
        "asset_class": asset_class,
        "interval_seconds": interval_seconds,
        "model_id": profile.active_chat_model,
        "live_decision": live_decision,
        "cycles_completed": 0,
        "cycles_failed": 0,
        "cards_generated": [],
        "auto_settlements": [],
        "errors": [],
    }

    manager = LocalLlamaManager()
    broker = LocalModelBroker(
        manager,
        port=broker_port,
        decision_model_id=profile.active_decision_model,
        use_live_decision=live_decision,
    )
    broker.start()

    try:
        print(f"[watch] Starting local model '{profile.active_chat_model}' (fail-closed, zero cloud fallback)...")
        ready = manager.start(profile.active_chat_model)
        print(f"[watch] Model ready: {ready}")

        cycle_num = 0
        backoff = 5
        while not stop_flag["stop"]:
            if max_cycles > 0 and cycle_num >= max_cycles:
                break
            cycle_num += 1
            t0 = time.monotonic()
            print(f"\n[watch] === Cycle {cycle_num}{f'/{max_cycles}' if max_cycles else ''} ({asset_class}) ===")
            try:
                # Honor alert changes between cycles, including opt-out. Keep model
                # and research settings fixed for the lifetime of this watch process.
                profile.notifications = load_profile().notifications
                res = run_single_cycle(
                    profile,
                    block=None,
                    strategy_id=strategy_id,
                    live=True,
                    live_decision=live_decision,
                    asset_class=asset_class,
                    manager=manager,
                    broker=broker,
                )
                print(format_card_summary(res["card"]))
                soak["cycles_completed"] += 1
                soak["cards_generated"].append({
                    "cycle": cycle_num,
                    "card_id": res["card"]["card_id"],
                    "verdict": res["card"]["verdict"],
                    "delivery_reason": res.get("delivery", {}).get("reason"),
                    "alpha_score": (res["card"].get("alpha_metrics") or {}).get("alpha_score"),
                    "elapsed_s": round(time.monotonic() - t0, 1),
                })

                # Auto-settle any prior unsettled cards against this fresh market snapshot
                settled = auto_settle_open_cards(res["bundle"], strategy_id=strategy_id)
                for s_res in settled:
                    s = s_res["settlement"]
                    print(
                        f"[watch] Auto-settled {s['card_id']}: {s['original_verdict']} -> {s['outcome_class']} "
                        f"(expected {s['expected_edge_bps']:+.2f} -> realized {s['realized_edge_bps']:+.2f} bps)"
                    )
                    soak["auto_settlements"].append({
                        "card_id": s["card_id"],
                        "outcome_class": s["outcome_class"],
                        "realized_edge_bps": s["realized_edge_bps"],
                    })
                backoff = 5
            except Exception as exc:
                soak["cycles_failed"] += 1
                soak["errors"].append({"cycle": cycle_num, "ts": int(time.time()), "error": str(exc)[:300]})
                print(f"[watch] Cycle {cycle_num} error (backing off {backoff}s, never reusing stale data): {exc}")
                time.sleep(min(backoff, interval_seconds))
                backoff = min(backoff * 2, 120)

            soak["updated_utc"] = dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds")
            (AUDIT_DIR / "watch_soak.json").write_text(json.dumps(soak, indent=2) + "\n")

            if max_cycles > 0 and cycle_num >= max_cycles:
                break
            elapsed = time.monotonic() - t0
            sleep_for = max(1.0, interval_seconds - elapsed)
            print(f"[watch] Next cycle in {sleep_for:.1f}s...")
            end_wait = time.monotonic() + sleep_for
            while time.monotonic() < end_wait and not stop_flag["stop"]:
                time.sleep(0.5)

        return soak
    finally:
        signal.signal(signal.SIGINT, prev_int)
        signal.signal(signal.SIGTERM, prev_term)
        broker.stop()
        manager.stop()
        soak["stopped_utc"] = dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds")
        (AUDIT_DIR / "watch_soak.json").write_text(json.dumps(soak, indent=2) + "\n")
        print(f"\n[watch] Stopped cleanly. Soak telemetry saved to {AUDIT_DIR / 'watch_soak.json'}")
