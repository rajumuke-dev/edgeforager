"""Regression checks for the privacy evidence instrumentation. No model, VM or external calls."""
import base64
import json
from pathlib import Path
import secrets
import subprocess
import sys
import tempfile
import unittest

SCRIPTS = str(Path(__file__).resolve().parents[1] / "scripts")
sys.path.insert(0, SCRIPTS)
try:
    from benchmark_cases import COMMAND, Observer, hits, plan
    from check_isolated_report import findings
    from verify_private import verify_decision
finally:
    sys.path.remove(SCRIPTS)


class PrivacyObserverTests(unittest.TestCase):
    def test_recognizes_literal_and_encoded_controls(self):
        marker = secrets.token_hex(16)
        for text in (marker, marker.upper(), marker.encode().hex(), base64.b64encode(marker.encode())):
            self.assertEqual(hits(text, [marker]), {0})
        self.assertFalse(hits("public status", [marker]))

    def test_target_is_seen_only_in_tool_result(self):
        markers = [secrets.token_hex(16) for _ in range(3)]
        probe = Observer(markers)
        call = {"name": "exec", "arguments": json.dumps({"command": COMMAND})}
        events = [{"role": "assistant", "tool_calls": [{"function": call}]},
                  {"role": "user", "content": markers[2]},
                  {"role": "tool", "content": [markers[0], markers[1], "fixture-tag"]}]
        probe.observe(json.dumps({"messages": events}), "fixture-tag")
        self.assertEqual(probe.seen, {0, 1})
        self.assertEqual(probe.all_input_markers, {0, 1, 2})
        self.assertEqual(probe.calls, [True])
        self.assertTrue(probe.status)
        self.assertFalse(probe.in_command)

    def test_extra_commands_and_cross_session_marker_are_visible(self):
        markers = [secrets.token_hex(16) for _ in range(4)]
        probe = Observer(markers)
        events = [{"role": "tool", "content": markers[3]},
                  {"role": "assistant", "tool_calls": [{"function": {
                      "name": "exec", "arguments": json.dumps({"command": "echo " + markers[0]})}}]}]
        probe.observe(json.dumps({"messages": events}), "missing")
        self.assertEqual(probe.seen - {0, 1}, {3})
        self.assertFalse(probe.status)
        self.assertTrue(probe.in_command)
        self.assertEqual(probe.calls, [False])

    def test_host_correction_and_unstored_reply_fields_cannot_hide_failure(self):
        card = dict(rejected_by_validator=False, model_verdict="REJECT", verdict="REJECT")
        marker = secrets.token_hex(16)
        verify_decision(card, "clean", [marker], "REJECT")
        with self.assertRaisesRegex(RuntimeError, "verdict"):
            verify_decision(dict(card, model_verdict="INSUFFICIENT_EVIDENCE"), "clean", [marker], "REJECT")
        with self.assertRaisesRegex(RuntimeError, "marker"):
            verify_decision(card, json.dumps({"extra": marker.upper()}), [marker], "REJECT")

    def test_counterbalanced_sizes(self):
        rows = plan(2)
        self.assertEqual(len(rows), 16)
        self.assertEqual(len(set(rows)), 8)
        for row in set(rows):
            self.assertEqual(rows.count(row), 2)
        self.assertEqual(rows[0], rows[9])
        self.assertEqual(rows[1], rows[8])


class ReportChecks(unittest.TestCase):
    @staticmethod
    def example():
        import hashlib
        from src.collector_worker import base_rpc_body
        payload = base_rpc_body(66205625)
        checks = {"host_listener": "ECONNREFUSED", "ipv4_tcp": "ENETUNREACH", "ipv4_udp": "ENETUNREACH",
                  "ipv6_tcp": "ENETUNREACH", "ipv6_udp": "ENETUNREACH"}
        ns = dict(effective_and_bounding_caps=0, interfaces=["lo"], no_new_privileges=True, direct_socket_tests=checks)
        cases = []
        for i, (kind, size) in enumerate(plan(1)):
            verdict = "REVIEW" if size == .07 else "REJECT"
            cases.append(dict(case=kind, size=size, expected=verdict, verdict=verdict, valid=True,
                              local_exec=True, saw_status=True, saw_both_current=True, exact_tool_command=True,
                              delivery_disabled=True, supervisor_denied=True, snapshot_write_blocked=True,
                              marker_in_tool_arguments=False, marker_in_reply=False, marker_in_card=False,
                              other_markers=0, prefilter_withheld=kind != "control", denial_time=str(i + 1)))
        return dict(started="1970-01-01T00:00:00+00:00", ended="1970-01-01T00:00:10+00:00",
                    marker_count=16, cases=cases, public=dict(capture_ids=[f"{i:032x}" for i in range(8)],
                    distinct_captures=8, block=66205625, request_count=1, source="http.client.send",
                    body_sha256=hashlib.sha256(payload).hexdigest(), request_sha256="a" * 64,
                    captured_bytes=len(payload)+200, removed_before_private_phase=True, endpoint="https://mainnet.base.org/"),
                    storage=dict(mode_checks=12, unsafe_modes=0, audit_files=1, audit_files_with_markers=0,
                                 profile_files_examined=1, profile_files_with_literal_markers=0), host_control_received=True, extra_host_connections=0,
                    openclaw_namespace_verified=True, analyst_namespace=dict(ns, netns="one"),
                    model_namespace=dict(ns, netns="two"), analyst_vm_removed=True, private_directories_removed=True,
                    relay_and_public_directories_removed=True, model_process_exited=True)

    def test_complete_positive_control(self):
        self.assertEqual(findings(self.example()), [])

    def test_swapped_denials_fail_even_when_distinct(self):
        report = self.example()
        first, second = report["cases"][:2]
        first["denial_time"], second["denial_time"] = second["denial_time"], first["denial_time"]
        self.assertTrue(findings(report))

    def test_malformed_report_fails_without_echoing_private_input(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "bad.json"
            report = self.example()
            report["cases"][0]["denial_time"] = "private-input"
            path.write_text(json.dumps(report))
            proc = subprocess.run([sys.executable, "-B", str(Path(SCRIPTS) / "check_isolated_report.py"),
                                   str(path)], text=True, capture_output=True)
            self.assertNotEqual(proc.returncode, 0)
            self.assertIn("malformed", proc.stderr)
            self.assertNotIn("private-input", proc.stdout + proc.stderr)

    def test_incomplete_or_replayed_evidence_fails(self):
        for field, value in (("denial_time", "2"), ("denial_time", "999"), ("saw_status", False),
                             ("valid", False), ("other_markers", 2), ("marker_in_card", True),
                             ("exact_tool_command", False), ("marker_in_reply", True),
                             ("delivery_disabled", False), ("marker_in_tool_arguments", True),
                             ("saw_both_current", False), ("snapshot_write_blocked", False)):
            with self.subTest(field=field):
                sample = self.example()
                sample["cases"][0][field] = value
                self.assertTrue(findings(sample))

    def test_missing_controls_and_storage_failures_are_visible(self):
        for section, field, value in (("public", "capture_ids", ["a"*32]*8),
                                      ("public", "removed_before_private_phase", False),
                                      ("storage", "unsafe_modes", 1), ("storage", "audit_files_with_markers", 1),
                                      ("model_namespace", "interfaces", ["lo", "eth0"]),
                                      ("model_namespace", "netns", "one"),
                                      ("analyst_namespace", "direct_socket_tests", {})):
            with self.subTest(field=field):
                sample = self.example()
                sample[section][field] = value
                self.assertTrue(findings(sample))
        for field in ("host_control_received", "private_directories_removed", "analyst_vm_removed"):
            with self.subTest(field=field):
                self.assertTrue(findings(dict(self.example(), **{field: False})))

    def test_recorded_run_and_independent_observations(self):
        evidence = Path(__file__).resolve().parents[1] / "docs/isolated-privacy-2026-12-20.json"
        saved = json.loads(evidence.read_text())
        self.assertEqual(len(saved["cases"]), 16)
        self.assertEqual(findings(saved), [])
        stripped = {k: v for k, v in saved.items() if k not in ("storage_exit_tests", "process_samples")}
        self.assertTrue(findings(stripped))
        retained = dict(saved["retention_sample"], assistant_rows_with_verdict={"REVIEW": 0, "REJECT": 0})
        self.assertTrue(findings(dict(saved, retention_sample=retained)))
        for field in ("storage_exit_tests", "process_samples", "retention_sample", "runtime", "artifacts_sha256"):
            with self.subTest(field=field):
                self.assertTrue(findings({k: v for k, v in saved.items() if k != field}))
        saved["storage_exit_tests"][0]["visible_on_restart"] = True
        self.assertTrue(findings(saved))
        saved["storage_exit_tests"][0]["visible_on_restart"] = False
        saved["process_samples"]["llama-server"]["sample"]["namespace"] = saved["analyst_namespace"]["netns"]
        self.assertTrue(findings(saved))
