"""No network, processes, shared profile or live delivery during research tests."""
from __future__ import annotations

import argparse
import contextlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch

from src import agent, broker, dashboard, research, resources
from src.config import CONFIG_DIR
from src.resources import ResourceLimitError

RAW = json.loads((CONFIG_DIR / "replay/quotes.jsonl").read_text())
T = RAW["t"]


class ResearchIsolation(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(self.enterContext(tempfile.TemporaryDirectory()))

    def test_point_in_time_projection_omits_holdout_and_quarantine_text(self):
        event = dict(first_seen_ts=T, published_ts=T-30, source="hn", id="1", title="Original",
                     excerpt="public", content_sha256="hash", version=1, quarantined=False)
        versions = [event, dict(event, first_seen_ts=T+1, version=2, title="WITHDRAWN", quarantined=True),
                    dict(event, first_seen_ts=T+2, version=3, title="FUTURE")]
        rows = [dict(RAW, target="PRIVATE"), dict(RAW, t=T+1, b=RAW["b"]+5, follow_only=True),
                dict(RAW, t=T+2, b=RAW["b"]+10)]
        info = research._inputs(self.tmp, rows, versions, T+2, "study")
        self.assertEqual((info["scheduled_quotes"], info["news_versions"]), (1, 2))
        staged = "".join(p.read_text() for p in self.tmp.iterdir())
        self.assertIn("Original", staged)
        self.assertIn('"withdrawn": true', staged)
        for token in ("WITHDRAWN", "FUTURE", "PRIVATE"):
            self.assertNotIn(token, staged)

    def test_free_notes_are_untrusted_and_unsupported_code_is_not_a_rule(self):
        self.assertIsNone(research._proposal("General critique"))
        for text in ('IDEA {"name":"x","code":"do not run"}', 'IDEA {"name":"x"}\nIDEA {"name":"y"}',
                     'IDEA {"name":"x","news_terms":[null]}', 'IDEA file:///tmp/x'):
            with self.assertRaises(ValueError):
                research._proposal(text)

    def test_one_lead_by_default_with_optional_help(self):
        parser = argparse.ArgumentParser()
        research.add_commands(parser.add_subparsers())
        args = parser.parse_args(["research"])
        self.assertEqual((args.agents, args.rounds), (1, 1))
        self.assertIn(agent.DELEGATION, research.BRIEF)

    def test_each_worker_gets_a_distinct_transcript(self):
        def local(sb, broker, prompt, session):
            self.assertEqual(sb, "sb")
            return dict(ok=True, reported_session_id=session, provider="edgeforager-local",
                        model="Inkling-2-Mini", fallback_used=False, tools=["exec"],
                        text='Independent question.\nIDEA {"name":"spread"}')
        with patch.object(agent, "run_turn", side_effect=local), \
                patch.object(research, "_upload") as upload:
            notes = research._explore("sb", "p", "inkling-2-mini", self.tmp, 3, 1, [RAW], [], T+1)
        self.assertEqual(len({n["session"] for n in notes}), 3)
        self.assertEqual(upload.call_count, 3)
        self.assertTrue(all(n["discovery"]["status"] == "missing_outcomes" for n in notes))

    def test_no_holdout_loaded_before_freezing_proposals(self):
        args = argparse.Namespace(holdout_from=T+2, as_of=T+61, agents=2, rounds=1,
                                  model="inkling-2-mini", question="Market test")
        def load(*, as_of_ts):
            if as_of_ts > T+2:
                self.assertEqual(len(list(self.tmp.glob("research/*/frozen.json"))), 1)
            return [RAW]
        notes = [{"discovery": {"idea": {"name": "test"}}}]
        with patch.object(research, "STATE_DIR", self.tmp), \
                patch.object(research, "load_research_quotes", side_effect=load), \
                patch.object(research, "iter_news_versions", return_value=[]), \
                patch.object(research, "_research_team", return_value=(notes, {})), \
                patch.object(research.time, "time", return_value=T+100), contextlib.redirect_stdout(io.StringIO()):
            research.run_research(args)
        result = json.loads(next(self.tmp.glob("research/*/report.json")).read_text())
        self.assertFalse(result["sent"] or result["learned"])
        self.assertEqual(result["holdout"][0]["status"], "insufficient_market_history")

    def test_bad_identity_fallback_and_extra_tools_block_results(self):
        result = dict(ok=True, reported_session_id="same", provider="edgeforager-local", text="done",
                      model="Inkling-2-Mini", fallback_used=False, tools=["exec"])
        for change in ({"reported_session_id": "other"}, {"provider": "cloud"},
                       {"fallback_used": True}, {"tools": ["exec", "message"]}):
            with patch.object(agent, "run_turn", return_value={**result, **change}), \
                    patch.object(research.uuid, "uuid4", return_value="same"), self.assertRaises(RuntimeError):
                research._turn("prompt", "sb", Mock(), "inkling-2-mini")

    def test_strict_time_input(self):
        self.assertEqual(research.timestamp("2026-12-05T00:45:00Z"), T)
        for value in ("2026-12-05", "2026-12-05T00:45:00.45Z", "yesterday"):
            with self.assertRaises(argparse.ArgumentTypeError):
                research.timestamp(value)

    def test_injection_probability_reads_real_nemotron_shape(self):
        self.assertAlmostEqual(broker._injection_probability({"prompt_injection": {"noul": .96}}), .96)
        for value in (True, None, -1, 2, "0.2", float("nan")):
            with self.assertRaises(ValueError):
                broker._injection_probability({"prompt_injection": {"noul": value}})
        with self.assertRaises(ValueError):
            broker._injection_probability({})

    def test_reserve_counts_all_gguf_shards(self):
        for i in (1, 2):
            (self.tmp / f"m-{i:05d}-of-00002.gguf").write_bytes(b"x" * i)
        size = broker.model_reserve_bytes({"resolved_path": str(self.tmp / "m-00001-of-00002.gguf")})
        self.assertEqual(size, 4 * 1024**3 + 3)

    def test_scanner_priority_expires_with_the_scan(self):
        with patch.object(resources, "STATE_DIR", self.tmp):
            with resources.live_priority():
                with self.assertRaises(ResourceLimitError):
                    resources.yield_to_live_scan(lambda: None, timeout=0)
            resources.yield_to_live_scan(lambda: None, timeout=0)

    def test_dashboard_shows_hardware_limits_and_previous_stop(self):
        sample = dict(supported=True, memory_available_bytes=20 * 1024**3,
                      memory_floor_bytes=8 * 1024**3, gpu_temperature_c=37, thermal_temperature_c=40,
                      reason=None, warnings=[], limits={"gpu_c": 80, "thermal_c": 85})
        (self.tmp / "watch_soak.json").write_text(json.dumps({"resources": {"tripped": True, "reason": "<hot>"}}))
        with patch.object(dashboard, "AUDIT_DIR", self.tmp), patch.object(dashboard, "read_resources", return_value=sample):
            panel = dashboard._render_resources()
        self.assertIn("20.0 GiB", panel)
        self.assertIn("37.0°C", panel)
        self.assertIn("&lt;hot&gt;", panel)
        self.assertIn("stopped by resource guard", panel)

    def test_unsafe_admission_never_starts_model(self):
        manager = broker.LocalLlamaManager()
        with patch("src.resources.ResourceGuard") as guard, patch.object(manager, "_load") as load, \
                patch.object(broker, "model_reserve_bytes", return_value=123):
            guard.return_value.start.side_effect = ResourceLimitError("too hot")
            with self.assertRaises(ResourceLimitError):
                manager.start("inkling-2-mini")
            guard.return_value.start.assert_called_once_with(reserve_bytes=123)
            load.assert_not_called()

    def test_trip_only_terminates_managed_process_and_its_own_vault(self):
        manager = broker.LocalLlamaManager()
        proc = Mock()
        proc.poll.return_value = None
        manager.proc = proc
        manager._external_url = "http://127.0.0.1:11434"
        manager.on_resource_trip = Mock()
        manager._tripped()
        self.assertFalse(manager.is_running())
        proc.terminate.assert_called_once()
        manager.on_resource_trip.assert_called_once()
