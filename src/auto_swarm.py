"""One systemd idle check. No queue, catch-up runs, alerts or live learning."""
from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import re
import shutil
import signal
import subprocess
import tempfile
import time
from contextlib import contextmanager
from pathlib import Path

from .broker import model_reserve_bytes
from .config import AUDIT_DIR, CARDS_DIR, STATE_DIR, get_model_spec, load_profile
from .research import execute_study, study_slot
from .resources import ResourceLimitError, read_resources, yield_to_live_scan

GIB = 1024**3
MIN_WINDOW = 165
CLEANUP_MARGIN = 30
QUESTION = (
    "Investigate or challenge a possible WETH/USDC edge using the available market and discussion history. "
    "Choose what is worth investigating and coordinate with peers. Look for contrary evidence or missing data. "
    "Keep the study short. Summarize in two sentences and include one IDEA if warranted. "
    "Leave replay calculations to the host."
)


class WaitForCapacity(Exception):
    """A routine, successful no-op."""


class _StopStudy(BaseException):
    """Unwind model and sandbox cleanup on a deadline or a service stop."""


def _utc() -> str:
    return dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds")


def _scan_window() -> float:
    def systemctl(*args):
        return subprocess.check_output(["systemctl", "--user", *args], text=True, timeout=4).strip()

    names = ("edgeforager-scan.timer", "alphalock-scan.timer")
    timers = json.loads(systemctl("list-timers", *names, "--all", "--no-pager", "-o", "json"))
    scheduled = [row for row in timers if row["unit"] in names and row.get("next")]
    if len(scheduled) != 1:
        raise WaitForCapacity("Waiting for one live scan schedule.")
    timer = scheduled[0]
    service = timer["unit"].removesuffix(".timer") + ".service"
    if systemctl("show", service, "-p", "ActiveState", "--value") != "inactive":
        raise WaitForCapacity("Live scanner is busy or unavailable.")
    next_us = timer["next"]
    remaining = next_us / 1_000_000 - time.time()
    if remaining < MIN_WINDOW:
        raise WaitForCapacity("Leaving the next scan window free.")
    return remaining


def _fresh_block(previous: int) -> int:
    path = AUDIT_DIR / "watch_soak.json"
    if not path.exists():
        raise WaitForCapacity("Waiting for a completed live scan.")
    scan = json.loads(path.read_text())
    if (not scan.get("stopped_utc") or scan.get("asset_class") != "crypto"
            or scan.get("cycles_failed") or not scan.get("cards_generated")):
        raise WaitForCapacity("Waiting for a successful live crypto scan.")
    card_id = scan["cards_generated"][-1]["card_id"]
    if not re.fullmatch(r"[\w.-]+", card_id):
        raise ValueError("Invalid scan ID")
    card = json.loads((CARDS_DIR / f"{card_id}.json").read_text())
    block = card["block"]
    stamp = dt.datetime.fromisoformat(card["observed_utc"])
    if (card.get("source_mode") != "live-openshell-a" or card.get("strategy_id") != "watch"
            or stamp.tzinfo is None or not 0 <= time.time() - stamp.timestamp() <= 600
            or type(block) is not int or block <= previous):
        raise WaitForCapacity("Waiting for new live market data.")
    return block


def _cpu() -> tuple[int, int]:
    fields = Path("/proc/stat").read_text().splitlines()[0].split()
    values = [int(x) for x in fields[1:9]]
    return sum(values), values[3]


def _gpu() -> int:
    raw = subprocess.check_output(
        ["nvidia-smi", "--query-gpu=utilization.gpu", "--format=csv,noheader,nounits"],
        text=True, timeout=3, stderr=subprocess.DEVNULL)
    return max(int(line) for line in raw.splitlines())


def _check_headroom(sample: dict, reserve: int) -> None:
    if (not sample["safe_to_start"] or sample["gpu_temperature_c"] is None
            or sample["thermal_temperature_c"] is None):
        raise WaitForCapacity("Resource guard is holding new workloads.")
    if sample["gpu_temperature_c"] >= 65 or sample["thermal_temperature_c"] >= 75:
        raise WaitForCapacity("Waiting for the Spark to cool.")
    # Leave room for a second model load if a live scan starts unexpectedly.
    if sample["memory_available_bytes"] <= sample["memory_floor_bytes"] + 2 * reserve:
        raise WaitForCapacity("Reserving memory for the live scanner.")


def _check_idle(model: str) -> None:
    spec = get_model_spec(model)
    if spec.get("backend") != "llama-server" or not spec["installed"]:
        raise WaitForCapacity("Automatic studies require an installed managed model.")
    if shutil.disk_usage(STATE_DIR).free < 10 * GIB:
        raise WaitForCapacity("Less than 10 GiB of disk space available.")
    reserve = model_reserve_bytes(spec)
    total, idle = _cpu()
    for n in range(3):
        if n:
            time.sleep(2)
        _check_headroom(read_resources(), reserve)
        if not 0 <= _gpu() <= 20:
            raise WaitForCapacity("GPU is busy.")
    end, end_idle = _cpu()
    if end <= total or not 0.5 <= (end_idle - idle) / (end - total) <= 1:
        raise WaitForCapacity("CPU is busy.")


@contextmanager
def _deadline(seconds: float):
    def interrupt(signum, frame):
        signal.setitimer(signal.ITIMER_REAL, 0)
        raise _StopStudy()

    signals = (signal.SIGTERM, signal.SIGALRM)
    saved = {s: signal.signal(s, interrupt) for s in signals}
    try:
        signal.setitimer(signal.ITIMER_REAL, seconds)
        yield
    finally:
        signal.setitimer(signal.ITIMER_REAL, 0)
        for s, handler in saved.items():
            signal.signal(s, handler)


def _publish(state: dict, status: str, reason: str) -> None:
    state.update(status=status, reason=reason, checked_utc=_utc())
    with tempfile.NamedTemporaryFile("w", dir=AUDIT_DIR, delete=False) as f:
        json.dump(state, f, allow_nan=False)
    os.replace(f.name, AUDIT_DIR / "auto_swarm.json")


def _once(state: dict) -> int:
    try:
        _scan_window()
        block = _fresh_block(state.get("attempted_block", 0))
        model = load_profile().active_chat_model
        _check_idle(model)
        remaining = _scan_window()
        yield_to_live_scan(lambda: None, timeout=0)
        args = argparse.Namespace(question=QUESTION, agents=2, rounds=1, model=model,
                                  as_of=int(time.time()), holdout_from=None)
        state["attempted_block"] = block
        _publish(state, "running", "Two researchers sharing one local model.")
        with _deadline(min(240, remaining - CLEANUP_MARGIN)):
            directory, report = execute_study(args, trigger_block=block)
        state.update(last_success_utc=_utc(), last_report=directory.name + "/report.json",
                     last_proposals=report["tests_requested"])
        _publish(state, "completed", "Private research report saved.")
    except WaitForCapacity as exc:
        _publish(state, "waiting", str(exc))
    except _StopStudy:
        _publish(state, "paused", "Study stopped for service shutdown or the next scan.")
    except ResourceLimitError:
        _publish(state, "paused", "Local resource guard or live priority stopped the study.")
    except Exception as exc:
        # Never publish agent output, command lines or private paths in status.
        _publish(state, "failed", f"Study check failed ({type(exc).__name__}). Will retry automatically.")
        return 1
    return 0


def run(args: argparse.Namespace) -> int:
    path = AUDIT_DIR / "auto_swarm.json"
    if not args.once:
        print(path.read_text() if path.exists() else "No automatic swarm check recorded.")
        return 0
    AUDIT_DIR.mkdir(parents=True, mode=0o700, exist_ok=True)
    try:
        with study_slot():
            state = json.loads(path.read_text()) if path.exists() else {}
            return _once(state)
    except BlockingIOError:
        # Avoid overwriting another process's in-progress record.
        return 0
