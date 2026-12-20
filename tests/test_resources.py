"""Simulated proc/sys files and sensor subprocesses only. No real model loads."""
from __future__ import annotations

import json
from pathlib import Path
import subprocess
import tempfile
import threading
import unittest
from unittest.mock import Mock, patch

from src import resources as r

GIB = 1024**3


class ResourceGuardTests(unittest.TestCase):
    def setUp(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.proc, self.sys = root / "proc", root / "sys"
        self.enterContext(patch.multiple(r, _PROC=self.proc, _SYS=self.sys, _INTERVAL=0.01))
        self.enterContext(patch.object(r.sys, "platform", "linux"))
        self.gpu = self.enterContext(patch.object(r.subprocess, "check_output", return_value="NVIDIA GB10, 44\n"))
        self.enterContext(patch.object(r, "_LOG"))
        self.meminfo = self.proc / "meminfo"
        self.zone = self.sys / "class/thermal/thermal_zone0/temp"
        self.put(self.sys / "class/dmi/id/product_name", "NVIDIA_DGX_Spark")
        self.put(self.zone, "37000")
        self.memory(available=64)

    def put(self, path, text):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def memory(self, available, total=120):
        self.put(self.meminfo, f"MemTotal: {total * 1024**2} kB\nMemAvailable: {available * 1024**2} kB\n")

    def guard(self, on_trip=None):
        guard = r.ResourceGuard(on_trip)
        self.addCleanup(guard.stop)
        return guard

    def test_system_available_ram_and_startup_reserve(self):
        sample = r.read_resources()
        self.assertEqual(sample["memory_available_bytes"], 64 * GIB)
        self.assertEqual(sample["memory_floor_bytes"], 12 * GIB)
        self.assertEqual(sample["thermal_temperature_c"], 37)
        self.assertTrue(sample["safe_to_start"])
        guard = self.guard()
        with self.assertRaises(r.ResourceLimitError):
            guard.start(reserve_bytes=53 * GIB)
        self.assertEqual(guard.report()["status"], "tripped")
        with self.assertRaises(ValueError):
            guard.start(reserve_bytes=-1)
        guard.start(reserve_bytes=50 * GIB)
        self.assertEqual(guard.report()["status"], "running")
        guard.stop()
        guard.stop()
        self.assertEqual(guard.report()["status"], "stopped")
        json.dumps(guard.report(), allow_nan=False)

    def test_nested_cgroups_limit_headroom(self):
        base = self.sys / "fs/cgroup"
        self.put(base / "cgroup.controllers", "cpu memory")
        self.put(self.proc / "self/cgroup", "0::/user.slice/worker\n")
        self.put(base / "user.slice/worker/memory.max", "max")
        self.put(base / "user.slice/memory.max", str(32 * GIB))
        self.put(base / "user.slice/memory.high", str(28 * GIB))
        self.put(base / "user.slice/memory.current", str(21 * GIB))
        sample = r.read_resources()
        self.assertEqual(sample["memory_available_bytes"], 7 * GIB)
        self.assertEqual(sample["memory_floor_bytes"], 8 * GIB)
        with self.assertRaises(r.ResourceLimitError):
            self.guard().start()

    def test_hysteresis_and_unknown_telemetry_prevent_start(self):
        for reading in ("75", "80", "N/A", "nan"):
            self.gpu.return_value = "NVIDIA GB10, " + reading
            with self.subTest(reading=reading), self.assertRaises(r.ResourceLimitError):
                self.guard().start()
        self.gpu.return_value = "NVIDIA GB10, 74"
        self.zone.write_text("80000")
        with self.assertRaises(r.ResourceLimitError):
            self.guard().start()
        self.zone.write_text("79000")
        self.guard().start()
        self.meminfo.unlink()
        with self.assertRaises(r.ResourceLimitError):
            self.guard().start()

    def test_runtime_trip_stops_only_the_owner_once_and_preserves_peak(self):
        stopped = threading.Event()
        callback = Mock()

        def owner():
            guard.stop()  # The owner may itself release its resource monitor.
            callback()
            stopped.set()

        guard = self.guard(owner)
        self.gpu.side_effect = ["NVIDIA GB10, 50", "NVIDIA GB10, 76", "NVIDIA GB10, 80"]
        guard.start()
        self.assertTrue(stopped.wait(2))
        guard.stop()
        with self.assertRaisesRegex(r.ResourceLimitError, "GPU"):
            guard.check()
        callback.assert_called_once_with()
        state = guard.report()
        self.assertEqual(state["peak_gpu_c"], 80.0)
        self.assertEqual(state["samples"], 3)
        self.assertTrue(state["tripped"])
        self.assertEqual(state["min_available_bytes"], 64 * GIB)
        self.assertTrue(r._LOG.warning.called)

    def test_memory_pressure_or_disappearing_dgx_sensor_trips_during_work(self):
        original = r.read_resources()
        for change in (
            {"memory_available_bytes": 8 * GIB}, {"memory_available_bytes": None},
            {"thermal_temperature_c": 85}, {"thermal_temperature_c": None, "thermal_sensors": 0},
            {"gpu_temperature_c": None, "gpu_sensors": 0},
        ):
            called = threading.Event()
            with self.subTest(change=change), patch.object(
                r, "read_resources", side_effect=[original, {**original, **change}]
            ):
                guard = self.guard(called.set)
                guard.start()
                self.assertTrue(called.wait(2))
                with self.assertRaises(r.ResourceLimitError):
                    guard.check()
                guard.stop()

    def test_gpu_timeout_and_platform_compatibility(self):
        self.gpu.side_effect = subprocess.TimeoutExpired("nvidia-smi", 2)
        with self.assertRaisesRegex(r.ResourceLimitError, "GPU"):
            self.guard().start()
        self.gpu.reset_mock()
        with patch.object(r.sys, "platform", "darwin"):
            guard = self.guard()
            guard.start()
            guard.check()
            self.assertEqual(guard.report()["status"], "unsupported")
            self.gpu.assert_not_called()
