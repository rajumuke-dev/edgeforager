"""Exercise idle checks without touching the real scanner, models or scheduler."""
import argparse
import contextlib
import datetime as dt
import io
import json
import signal
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

from src import auto_swarm as a, research, resources
from src.config import CONFIG_DIR


class AutoSwarm(unittest.TestCase):
    def setUp(self):
        self.home = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.enterContext(patch.multiple(a, AUDIT_DIR=self.home, CARDS_DIR=self.home, STATE_DIR=self.home))
        for module in (research, resources):
            self.enterContext(patch.object(module, "STATE_DIR", self.home))
        self.sample = dict(safe_to_start=True, memory_available_bytes=90*a.GIB,
                           memory_floor_bytes=12*a.GIB, gpu_temperature_c=45, thermal_temperature_c=47)
        self.scan = dict(stopped_utc="done", asset_class="crypto", cycles_failed=0,
                         cards_generated=[dict(card_id="card-1")])
        self.now = dt.datetime.now(dt.timezone.utc)
        self.card = dict(source_mode="live-openshell-a", strategy_id="watch",
                         block=42, observed_utc=self.now.isoformat())
        self.write_scan()
        self.args = argparse.Namespace(once=True)
        self.status = self.home / "auto_swarm.json"

    def write_scan(self):
        (self.home / "watch_soak.json").write_text(json.dumps(self.scan))
        (self.home / "card-1.json").write_text(json.dumps(self.card))

    def test_scan_must_be_finished_and_leave_time_for_cleanup(self):
        active = [{"unit": "edgeforager-scan.timer", "next": 1000000000}]
        with patch.object(a.subprocess, "check_output", side_effect=[json.dumps(active), "activating\n"]):
            with self.assertRaises(a.WaitForCapacity):
                a._scan_window()
        for remaining in (None, 100, a.MIN_WINDOW):
            timer = [{"unit": "edgeforager-scan.timer",
                      "next": (1000+remaining)*1000000 if remaining else None}]
            with self.subTest(remaining=remaining), patch.object(a.time, "time", return_value=1000), \
                    patch.object(a.subprocess, "check_output", side_effect=[json.dumps(timer), "inactive\n"]):
                if remaining == a.MIN_WINDOW:
                    self.assertEqual(a._scan_window(), remaining)
                else:
                    with self.assertRaises(a.WaitForCapacity):
                        a._scan_window()

    def test_legacy_timer_and_duplicate_schedules(self):
        timer = {"unit": "alphalock-scan.timer", "next": 1300000000}
        with patch.object(a.time, "time", return_value=1000), patch.object(
            a.subprocess, "check_output", side_effect=[json.dumps([timer]), "inactive"]
        ) as query:
            self.assertEqual(a._scan_window(), 300)
            self.assertIn("alphalock-scan.service", query.call_args.args[0])
        both = [timer, dict(timer, unit="edgeforager-scan.timer")]
        with patch.object(a.subprocess, "check_output", return_value=json.dumps(both)):
            with self.assertRaises(a.WaitForCapacity):
                a._scan_window()

    def test_only_new_completed_live_crypto_scans(self):
        self.assertEqual(a._fresh_block(41), 42)
        with self.assertRaises(a.WaitForCapacity):
            a._fresh_block(42)
        for change in ({"stopped_utc": None}, {"cycles_failed": 1}, {"asset_class": "stocks"},
                       {"cards_generated": []}):
            with self.subTest(change=change), patch.dict(self.scan, change):
                self.write_scan()
                with self.assertRaises(a.WaitForCapacity):
                    a._fresh_block(0)
        for change in ({"source_mode": "replay"}, {"strategy_id": "test"},
                       {"observed_utc": (self.now - dt.timedelta(minutes=11)).isoformat()},
                       {"observed_utc": (self.now + dt.timedelta(minutes=1)).isoformat()}):
            with self.subTest(change=change), patch.dict(self.card, change):
                self.write_scan()
                with self.assertRaises(a.WaitForCapacity):
                    a._fresh_block(0)

    def test_headroom_reserves_scanner_and_checks_both_sensors(self):
        a._check_headroom(self.sample, 20*a.GIB)
        for change in ({"memory_available_bytes": 52*a.GIB}, {"gpu_temperature_c": 65},
                       {"thermal_temperature_c": 75}, {"gpu_temperature_c": None},
                       {"thermal_temperature_c": None}, {"safe_to_start": False}):
            with self.subTest(change=change), self.assertRaises(a.WaitForCapacity):
                a._check_headroom({**self.sample, **change}, 20*a.GIB)

    def test_idle_checks_cpu_gpu_model_and_disk(self):
        for managed, disk, gpu, idle in ((False, 20, [0]*3, 99), (True, 9, [0]*3, 99),
                                         (True, 20, [0, 21, 0], 99), (True, 20, [0]*3, 49),
                                         (True, 20, [0, 20, 10], 50)):
            spec = dict(backend="llama-server" if managed else "external", installed=True)
            with self.subTest(managed=managed, disk=disk, gpu=gpu, idle=idle), \
                    patch.object(a, "get_model_spec", return_value=spec), \
                    patch.object(a, "model_reserve_bytes", return_value=20*a.GIB), \
                    patch.object(a.shutil, "disk_usage", return_value=SimpleNamespace(free=disk*a.GIB)), \
                    patch.object(a, "_gpu", side_effect=gpu), patch.object(a.time, "sleep"), \
                    patch.object(a, "_cpu", side_effect=[(0, 0), (100, idle)]), \
                    patch.object(a, "read_resources", return_value=self.sample):
                if idle == 50:
                    a._check_idle("test")
                else:
                    with self.assertRaises(a.WaitForCapacity):
                        a._check_idle("test")

    def setup_ready(self):
        self.enterContext(patch.object(a, "_scan_window", return_value=230))
        self.enterContext(patch.object(a, "_check_idle"))
        self.enterContext(patch.object(a, "load_profile", return_value=SimpleNamespace(active_chat_model="test")))
        return self.enterContext(patch.object(a, "execute_study",
                                return_value=(self.home / "study-1", {"tests_requested": 1})))

    def test_runs_once_per_block_and_keeps_last_result(self):
        execute = self.setup_ready()
        self.assertEqual(a.run(self.args), 0)
        self.assertEqual(json.loads(self.status.read_text())["status"], "completed")
        self.assertEqual(a.run(self.args), 0)
        execute.assert_called_once()
        study = execute.call_args.args[0]
        self.assertEqual((study.agents, study.rounds, study.model), (2, 1, "test"))
        self.assertEqual(execute.call_args.kwargs["trigger_block"], 42)
        state = json.loads(self.status.read_text())
        self.assertEqual((state["status"], state["last_report"]), ("waiting", "study-1/report.json"))
        self.assertEqual(self.status.stat().st_mode & 0o077, 0)

    def test_no_overlap_or_late_start(self):
        execute = self.setup_ready()
        with research.study_slot():
            self.assertEqual(a.run(self.args), 0)
            self.assertFalse(self.status.exists())
        with resources.live_priority():
            self.assertEqual(a.run(self.args), 0)
        with patch.object(a, "_scan_window", side_effect=[230, a.WaitForCapacity("scanner starting")]):
            self.assertEqual(a.run(self.args), 0)
        execute.assert_not_called()
        self.assertNotIn("attempted_block", json.loads(self.status.read_text()))

    def test_timeout_cleanup_and_no_retry_on_same_block(self):
        execute = self.setup_ready()
        previous = signal.getsignal(signal.SIGALRM)
        execute.side_effect = lambda *args, **kwargs: signal.raise_signal(signal.SIGALRM)
        self.assertEqual(a.run(self.args), 0)
        self.assertEqual(json.loads(self.status.read_text())["status"], "paused")
        self.assertEqual(signal.getsignal(signal.SIGALRM), previous)
        self.assertEqual(signal.getitimer(signal.ITIMER_REAL)[0], 0)
        self.assertEqual(a.run(self.args), 0)
        execute.assert_called_once()

    def test_stop_waits_for_teardown(self):
        markers = []
        with self.assertRaises(a._StopStudy), a._deadline(20):
            with research._finish_cleanup():
                signal.raise_signal(signal.SIGTERM)
                markers.append("closed")
            markers.append("unexpected")
        self.assertEqual(markers, ["closed"])

    def test_fail_closed_without_leaking_details(self):
        execute = self.setup_ready()
        execute.side_effect = RuntimeError("private content")
        self.assertEqual(a.run(self.args), 1)
        self.assertNotIn("private content", self.status.read_text())
        self.assertEqual(json.loads(self.status.read_text())["status"], "failed")

    def test_automated_input_copies_are_disposable(self):
        raw = json.loads((CONFIG_DIR / "replay/quotes.jsonl").read_text())
        args = argparse.Namespace(holdout_from=None, as_of=raw["t"]+1, agents=2, rounds=1,
                                  model="inkling-2-mini", question="Market test")
        with patch.object(research, "load_research_quotes", return_value=[raw]), \
                patch.object(research, "iter_news_versions", return_value=[]), \
                patch.object(research, "_research_team", return_value=([], {})) as team, \
                patch.object(research.time, "time", return_value=raw["t"]+10), \
                contextlib.redirect_stdout(io.StringIO()):
            with self.assertRaisesRegex(ValueError, "eligible scheduled quote"):
                research.execute_study(args, trigger_block=raw["b"]+100)
            team.assert_not_called()
            folder, report = research.execute_study(args, trigger_block=raw["b"])
            self.assertTrue(report["automated"])
            self.assertFalse(report["sent"] or report["learned"])
            self.assertTrue((folder / "frozen.json").is_file())
            self.assertTrue((folder / "report.json").is_file())
            team.side_effect = a._StopStudy()
            with self.assertRaises(a._StopStudy):
                research.execute_study(args, trigger_block=raw["b"])
        self.assertFalse(list(self.home.glob("research/*/*.jsonl")))
