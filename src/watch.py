"""Continuous autonomous research daemon (`./alphalock watch`) with auto-settlement & soak metrics.

Keeps the local model broker warm across cycles, runs OpenShell A -> Nemotron Decision 8B ->
OpenShell B -> Validator on a fixed interval, automatically settles prior open cards against
newly observed prices (updating OpenClaw MEMORY.md), and logs soak health metrics.
"""
from __future__ import annotations

import datetime as dt
import json
import signal
import time
from pathlib import Path
from typing import Any

from .broker import DEFAULT_BROKER_PORT, LocalLlamaManager, LocalModelBroker
from .config import AUDIT_DIR, CARDS_DIR, UserProfile, ensure_dirs, load_profile
from .memory_engine import load_settlements, settle_card_outcome
from .notifier import format_card_summary


def auto_settle_open_cards(new_bundle: dict[str, Any]) -> list[dict[str, Any]]:
    """Compare any unsettled multi-asset cards against newly observed live prices."""
    instruments = new_bundle.get("instruments") or []
    if not instruments or not CARDS_DIR.exists():
        return []

    price_map = {str(i.get("symbol")): float(i["price"]) for i in instruments if i.get("price") is not None}
    already_settled = {s.get("card_id") for s in load_settlements()}
    new_ts = int(new_bundle.get("block") or time.time())
    settled_results: list[dict[str, Any]] = []

    for card_path in sorted(CARDS_DIR.glob("*.json")):
        try:
            card = json.loads(card_path.read_text())
        except Exception:
            continue
        cid = card.get("card_id", "")
        if not cid or cid in already_settled:
            continue
        # Only settle cards older than the current snapshot
        if int(card.get("block") or 0) >= new_ts:
            continue
        am = card.get("alpha_metrics") or {}
        ranked = am.get("ranked_universe") or []
        if not ranked:
            continue
        top = ranked[0]
        sym = str(top.get("symbol", ""))
        entry_price = float(top.get("price") or 0.0)
        if sym not in price_map or entry_price <= 0:
            continue

        now_price = price_map[sym]
        direction = str(top.get("direction", "MOMENTUM_LONG"))
        cost_bps = float(top.get("modeled_cost_bps", 5.0))
        raw_move_bps = ((now_price - entry_price) / entry_price) * 10_000.0
        if "SHORT" in direction:
            gross_realized_bps = -raw_move_bps
        else:
            gross_realized_bps = raw_move_bps
        realized_net_bps = round(gross_realized_bps - cost_bps, 2)

        note = (
            f"Auto-settled {sym} ({direction}): entry {entry_price:.4f} -> later {now_price:.4f} "
            f"(raw {raw_move_bps:+.2f} bps, net after {cost_bps:.2f} bps cost: {realized_net_bps:+.2f} bps)."
        )
        res = settle_card_outcome(
            card_id=cid,
            realized_edge_bps=realized_net_bps,
            market_note=note,
            later_ref=f"snapshot:{new_bundle['snapshot_id']}",
        )
        settled_results.append(res)
        already_settled.add(cid)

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
                    "alpha_score": (res["card"].get("alpha_metrics") or {}).get("alpha_score"),
                    "elapsed_s": round(time.monotonic() - t0, 1),
                })

                # Auto-settle any prior unsettled cards against this fresh market snapshot
                settled = auto_settle_open_cards(res["bundle"])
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
