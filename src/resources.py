"""Local admission and cancellation checks for managed model workloads.

These are conservative application thresholds. There is no fan, power or
system configuration control. Only the supplied owner callback can stop work.
"""
from __future__ import annotations

import fcntl
import logging
import math
import subprocess
import sys
import tempfile
import threading
import time
from contextlib import contextmanager
from pathlib import Path
from typing import Callable

from .config import STATE_DIR

_LOG = logging.getLogger(__name__)
_GIB = 1024**3
_INTERVAL = 3.0
_GPU_LIMIT = 80
_ZONE_LIMIT = 85
_COOLDOWN = 5
_PROC = Path("/proc")
_SYS = Path("/sys")


class ResourceLimitError(RuntimeError):
    """Local monitoring prevented a start or requested an orderly stop."""


def _memory() -> tuple[int, int]:
    # GB10 shares system RAM. GPU memory counters may be unavailable.
    lines = (_PROC / "meminfo").read_text().splitlines()
    values = {parts[0]: int(parts[1]) * 1024 for line in lines
              if len(parts := line.split()) == 3 and parts[0] in ("MemTotal:", "MemAvailable:")
              and parts[2] == "kB"}
    total, available = values["MemTotal:"], values["MemAvailable:"]
    if total <= 0 or not 0 <= available <= total:
        raise ValueError("Invalid system memory reading")

    # A tighter parent slice can constrain an otherwise unlimited process.
    root = _SYS / "fs/cgroup"
    if (root / "cgroup.controllers").is_file():
        for line in (_PROC / "self/cgroup").read_text().splitlines():
            if not line.startswith("0::/"):
                continue
            relative = Path(line[4:])
            # A namespaced cgroup mount may expose only the delegated root.
            folder = root if relative.is_absolute() or ".." in relative.parts else root / relative
            while True:
                for name in ("memory.max", "memory.high"):
                    path = folder / name
                    if not path.is_file() or (value := path.read_text().strip()) == "max":
                        continue
                    limit = int(value)
                    used = int((folder / "memory.current").read_text())
                    if min(limit, used) < 0:
                        raise ValueError("Invalid cgroup reading")
                    available = min(available, max(0, limit - used))
                    total = min(total, limit)
                if folder == root:
                    break
                folder = folder.parent
            break
    return total, available


def _temperatures() -> tuple[bool, list[float], list[float]]:
    dgx = False
    for model in (_SYS / "class/dmi/id/product_name", _PROC / "device-tree/model"):
        try:
            dgx |= "dgx spark" in model.read_text(errors="replace").lower().replace("_", " ")
        except OSError:
            pass
    gpu, zones = [], []
    try:
        output = subprocess.check_output(
            ["nvidia-smi", "--query-gpu=name,temperature.gpu", "--format=csv,noheader,nounits"],
            stderr=subprocess.DEVNULL, timeout=2, text=True,
        )
        for line in output.splitlines():
            name, _, value = line.rpartition(",")
            dgx |= "GB10" in name.upper()
            degrees = float(value)
            if not -20 <= degrees <= 150:
                raise ValueError("Invalid GPU temperature")
            gpu.append(degrees)
    except (OSError, subprocess.SubprocessError, ValueError):
        gpu.clear()
    for sensor in (_SYS / "class/thermal").glob("thermal_zone*/temp"):
        try:
            degrees = int(sensor.read_text()) / 1000
            if -20 <= degrees <= 150:
                zones.append(degrees)
        except (OSError, ValueError):
            continue
    return dgx, gpu, zones


def _reason(sample: dict, reserve: int = 0, *, starting: bool = False) -> str | None:
    if not sample["supported"]:
        return None
    available = sample["memory_available_bytes"]
    if available is None:
        return "Available system memory could not be measured."
    if available <= sample["memory_floor_bytes"] + reserve:
        return "Insufficient available memory for the model and system reserve."
    if sample["dgx_spark"] and sample["gpu_temperature_c"] is None:
        return "DGX GPU temperature is unavailable."
    margin = _COOLDOWN if starting else 0
    for name, key, limit in (("GPU", "gpu_temperature_c", _GPU_LIMIT),
                             ("Thermal zone", "thermal_temperature_c", _ZONE_LIMIT)):
        temp = sample[key]
        if temp is not None and temp >= limit - margin:
            return f"{name} temperature {temp:g}°C reached the {limit - margin}°C application limit."
    return None


def read_resources() -> dict:
    """One read-only snapshot. All numbers use bytes or degrees Celsius."""
    supported = sys.platform.startswith("linux")
    dgx, gpu, zones = False, [], []
    total = available = None
    warnings = []
    if supported:
        try:
            total, available = _memory()
        except (OSError, ValueError, KeyError):
            pass
        dgx, gpu, zones = _temperatures()
        if not gpu and not zones:
            warnings.append("No temperature sensors available.")
    else:
        warnings.append("Linux resource monitoring is unavailable on this platform.")
    floor = max(8 * _GIB, math.ceil((total or 0) / 10))
    if available is not None and available <= floor + 2 * _GIB:
        warnings.append("System memory is near the reserve.")
    if max(gpu, default=0) >= _GPU_LIMIT - _COOLDOWN or max(zones, default=0) >= _ZONE_LIMIT - _COOLDOWN:
        warnings.append("Temperature is near the application stop limit.")
    result = {
        "supported": supported, "dgx_spark": dgx, "memory_total_bytes": total,
        "memory_available_bytes": available, "memory_floor_bytes": floor,
        "gpu_temperature_c": max(gpu, default=None), "gpu_sensors": len(gpu),
        "thermal_temperature_c": max(zones, default=None), "thermal_sensors": len(zones),
        "limits": {"gpu_c": _GPU_LIMIT, "thermal_c": _ZONE_LIMIT, "startup_margin_c": _COOLDOWN,
                   "interval_seconds": _INTERVAL},
        "warnings": warnings,
    }
    reason = _reason(result, starting=True)
    return {**result, "safe_to_start": not reason if supported else None, "reason": reason}


class ResourceGuard:
    """One model lifecycle. Preflight includes the extra expected allocation only once."""

    def __init__(self, on_trip: Callable[[], None] | None = None):
        self._on_trip = on_trip
        self._lock = threading.RLock()
        self._stop = threading.Event()
        self._thread: threading.Thread | None = None
        self._data = {"status": "idle", "tripped": False, "samples": 0, "reason": None,
                      "min_available_bytes": None, "peak_gpu_c": None, "peak_thermal_c": None}

    def _observe(self, *, starting: bool) -> bool:
        try:
            sample = read_resources()
        except Exception:
            sample = None
        with self._lock:
            if self._stop.is_set():
                return False
            state = self._data
            if sample is None:
                reason = "Resource monitoring failed."
            else:
                reason = _reason(sample, state["reserve_bytes"] if starting else 0, starting=starting)
                if state.get("dgx_spark") and any(sample[k] < state[k] for k in ("gpu_sensors", "thermal_sensors")):
                    reason = "DGX temperature sensor disappeared."
                if sample["warnings"] and sample["warnings"] != state.get("warnings"):
                    _LOG.warning("EdgeForager: %s", " ".join(sample["warnings"]))
                state.update(sample)
                state["samples"] += 1
                for key, source, reducer in (("min_available_bytes", "memory_available_bytes", min),
                                             ("peak_gpu_c", "gpu_temperature_c", max),
                                             ("peak_thermal_c", "thermal_temperature_c", max)):
                    value = sample[source]
                    if value is not None:
                        state[key] = value if state[key] is None else reducer(value, state[key])
            state["reason"] = reason
            if reason:
                state.update(status="tripped", tripped=True, safe_to_start=False)
                self._stop.set()
                _LOG.warning("EdgeForager paused. %s", reason)
            return bool(reason)

    def start(self, reserve_bytes: int = 0) -> None:
        if type(reserve_bytes) is not int or reserve_bytes < 0:
            raise ValueError("reserve_bytes must be a nonnegative integer")
        with self._lock:
            if self._thread and self._thread.is_alive():
                raise RuntimeError("Resource guard is already active")
            self._stop.clear()
            self._data = {"status": "starting", "tripped": False, "samples": 0, "reason": None,
                          "reserve_bytes": reserve_bytes, "min_available_bytes": None,
                          "peak_gpu_c": None, "peak_thermal_c": None}
            self._observe(starting=True)
            self.check()
            if not self._data["supported"]:
                self._data["status"] = "unsupported"
                return
            self._data["status"] = "running"
            self._thread = threading.Thread(target=self._monitor, name="edgeforager-resources", daemon=True)
            self._thread.start()

    def _monitor(self) -> None:
        while not self._stop.wait(_INTERVAL):
            if self._observe(starting=False):
                if self._on_trip:
                    try:
                        self._on_trip()
                    except Exception:
                        _LOG.error("Resource stop callback failed.")
                return

    def check(self) -> None:
        with self._lock:
            if self._data["tripped"]:
                raise ResourceLimitError(self._data["reason"])

    def stop(self) -> None:
        with self._lock:
            self._stop.set()
            thread = self._thread
            if self._data["status"] == "running":
                self._data["status"] = "stopped"
        if thread and thread is not threading.current_thread():
            thread.join(timeout=3)

    def report(self) -> dict:
        with self._lock:
            return dict(self._data)


@contextmanager
def scan_activity(*, study: bool = False):
    """Publish only the kind of work, independent of warm-up and scheduler priority."""
    activity = STATE_DIR / "activity"
    activity.mkdir(mode=0o700, parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=activity, prefix="study-" if study else "scan-") as handle:
        fcntl.flock(handle, fcntl.LOCK_EX)
        yield


def dashboard_activity() -> dict[str, int | bool]:
    """Count live workers. A crash releases the lock even if the empty file survives."""
    scans = 0
    study = False
    for path in (STATE_DIR / "activity").glob("*"):
        try:
            with path.open("rb") as handle:
                fcntl.flock(handle, fcntl.LOCK_SH | fcntl.LOCK_NB)
        except FileNotFoundError:
            continue
        except BlockingIOError:
            if path.name.startswith("study-"):
                study = True
            elif path.name.startswith("scan-"):
                scans += 1
    return {"scans": scans, "study": study}


@contextmanager
def live_priority():
    """Publish a live scan without waiting for background research."""
    STATE_DIR.mkdir(mode=0o700, parents=True, exist_ok=True)
    with (STATE_DIR / "scan-priority.lock").open("a") as handle:
        fcntl.flock(handle, fcntl.LOCK_SH)
        yield


def yield_to_live_scan(check: Callable[[], None], timeout: float = 90) -> None:
    """Pause new research turns during a scan. Never preempt an unrelated process."""
    STATE_DIR.mkdir(mode=0o700, parents=True, exist_ok=True)
    deadline = time.monotonic() + timeout
    with (STATE_DIR / "scan-priority.lock").open("a") as handle:
        while True:
            check()
            try:
                fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
                return
            except BlockingIOError:
                if time.monotonic() >= deadline:
                    raise ResourceLimitError("Local research deferred for an active live scan.")
                time.sleep(0.5)
