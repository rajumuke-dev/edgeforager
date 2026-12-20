"""Offline checks of the HTTP comparison. No external sockets, models or sandbox."""
import hashlib
import http.client
import io
import json
import tempfile
import unittest
import urllib.request
from copy import deepcopy
from pathlib import Path
from unittest.mock import Mock, patch

from src import collector, collector_worker as worker
from src.calculator import evaluate_snapshot


BLOCK = 66205625


def collect_mock_http(capture_id, extra_header=None, block=BLOCK):
    """Run the real Python HTTP serializer with a fake socket and response."""
    capture = worker.RequestCapture()
    sock = Mock()
    response = io.BytesIO(b'{"result": "observed"}')
    response.reason, response.code, response.info = "OK", 200, lambda: {}
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    if extra_header:
        opener.addheaders.append(extra_header)
    with patch.object(urllib.request, "urlopen", opener.open), \
            patch.object(http.client.HTTPSConnection, "connect", lambda conn: setattr(conn, "sock", sock)), \
            patch.object(http.client.HTTPSConnection, "getresponse", return_value=response), \
            patch("sys.audit", side_effect=lambda event, *args: capture(event, args)):
        worker._rpc(worker.base_rpc_body(block))
    report = capture.report(capture_id, block, quotes_only=block is None)
    writes = b"".join(call.args[0] for call in sock.sendall.call_args_list)
    return report, writes


def bundle(capture):
    raw = {"b": BLOCK, "t": 1796431500, "base": 1_000_000, "l1": 500_000_000}
    raw.update({pool: [2**96, 100, 101, 1000, 1001] for pool in worker.POOLS})
    return {
        "source_mode": "pinned-openshell-a",
        "collector_sandbox": collector.COLLECTOR_SANDBOX,
        "request_capture": capture,
        "request_sha256": capture["request_sha256"],
        "block": BLOCK,
        "raw_quotes": raw,
        "deterministic_calc": evaluate_snapshot(raw),
    }


class TestPairedRequests(unittest.TestCase):
    def test_stale_sandbox_handoff_rejected_before_staging(self):
        def fake_shell(cmd, **kwargs):
            if "download" in cmd:
                Path(cmd[-1]).write_text(json.dumps({"asset_class": "crypto", "request_capture": {"capture_id": "old"}}))

        with patch.object(collector, "ensure_dirs"), \
                patch.object(collector, "ensure_collector_sandbox", return_value=collector.COLLECTOR_SANDBOX), \
                patch.object(collector.subprocess, "check_call", side_effect=fake_shell), \
                patch.object(collector.subprocess, "check_output"):
            with self.assertRaisesRegex(RuntimeError, "stale"):
                collector.collect_live_in_openshell_a(pinned_block=BLOCK)

    def test_archived_request_is_labeled_as_a_descriptor(self):
        raw = bundle({"request_sha256": ""})["raw_quotes"]
        with tempfile.TemporaryDirectory() as td, patch.object(collector, "ensure_dirs"), \
                patch.object(collector, "AUDIT_DIR", Path(td)), patch.object(collector, "STAGED_DIR", Path(td)), \
                patch.object(collector, "load_archived_block", return_value=raw):
            archived = collector.collect_public_bundle(BLOCK)
            receipt = json.loads((Path(td) / "collector_requests.jsonl").read_text())
        for record in (archived, receipt):
            self.assertNotIn("request_sha256", record)
            self.assertIn("descriptor_sha256", record)
        self.assertFalse(archived["status_feed"]["available"])

    def test_hash_includes_actual_serialized_headers_and_payload(self):
        a, sent = collect_mock_http("a" * 32)
        b, sent_again = collect_mock_http("b" * 32)
        proof = collector.verify_paired_requests(bundle(a), bundle(b), BLOCK)
        self.assertEqual(sent, sent_again)
        self.assertEqual(proof["captured_bytes"], len(sent))
        self.assertEqual(proof["request_sha256"], hashlib.sha256(sent).hexdigest())
        self.assertEqual(proof["request_count"], 1)
        body = json.loads(sent.partition(b"\r\n\r\n")[2])
        self.assertEqual(body["params"][1], hex(BLOCK))
        for size in worker.AMOUNTS:
            self.assertIn(worker._w(size), body["params"][0]["data"])
        changed, _ = collect_mock_http("c" * 32, ("X-Extra", "changed"))
        with self.assertRaisesRegex(ValueError, "differed"):
            collector.verify_paired_requests(bundle(a), bundle(changed), BLOCK)

    def test_rejects_replay_stale_and_missing_evidence(self):
        first = bundle(collect_mock_http("a" * 32)[0])
        second = bundle(collect_mock_http("b" * 32)[0])
        for invalid in [first, {"source_mode": "archive", "request_sha256": first["request_sha256"]},
                        dict(second, source_mode="archive"), dict(second, block=BLOCK + 1),
                        dict(second, request_capture={}), dict(second, raw_quotes={})]:
            with self.assertRaises(ValueError):
                collector.verify_paired_requests(first, invalid, BLOCK)
        for key, value in [("body_sha256", "0" * 64), ("request_count", 0), ("captured_bytes", 10)]:
            bad = deepcopy(second)
            bad["request_capture"][key] = value
            with self.assertRaises(ValueError):
                collector.verify_paired_requests(first, bad, BLOCK)

    def test_quote_only_recheck_has_one_public_request_for_both_sizes(self):
        report, sent = collect_mock_http("d" * 32, block=None)
        collector._validate_base_capture(report, None)
        self.assertEqual(report["request_count"], 1)
        body = json.loads(sent.partition(b"\r\n\r\n")[2])
        self.assertEqual(body["params"][1], "latest")
        for size in worker.AMOUNTS:
            self.assertIn(worker._w(size), body["params"][0]["data"])
        with self.assertRaises(ValueError):
            collector._validate_base_capture(report, BLOCK)
        with self.assertRaises(ValueError):
            collector.collect_live_in_openshell_a(pinned_block=BLOCK, quotes_only=True)

    def test_missing_wrong_or_extra_http_requests_cannot_pass(self):
        _, sent = collect_mock_http("a" * 32)
        for data in [b"", sent[:-1], sent.replace(b"mainnet.base.org", b"example.com"), sent + sent]:
            capture = worker.RequestCapture()
            capture("http.client.send", (None, data))
            with self.assertRaises(RuntimeError):
                capture.report("a" * 32, BLOCK)
        with patch.object(worker, "_rpc", return_value="0x"), \
                patch.object(worker, "_decode", return_value=[[BLOCK + 1]] * 24):
            with self.assertRaisesRegex(RuntimeError, "block"):
                worker.fetch_base_dex_quotes(BLOCK)

    def test_exchange_time_cannot_be_replaced_with_collection_time(self):
        row = {"chart": {"result": [{"meta": {"regularMarketPrice": 1.5}}]}}
        with patch.object(urllib.request, "urlopen", side_effect=lambda *a, **k: io.BytesIO(json.dumps(row).encode())):
            quotes, errors = worker.fetch_yahoo_quotes("stocks")
        self.assertTrue(quotes)
        self.assertFalse(errors)
        self.assertTrue(all(q["observed_ts"] == 0 for q in quotes))
        event = [{"id": "4", "markets": [{"id": "7", "clobTokenIds": '["8", "9"]',
                                          "outcomes": ["Down", "Up"], "outcomePrices": [0.2, 0.8]}]}]
        with patch.object(urllib.request, "urlopen", return_value=io.BytesIO(json.dumps(event).encode())):
            quotes, _, errors = worker.fetch_polymarket_events()
        self.assertFalse(errors)
        quote = quotes[0]
        self.assertIsNone(quote["observed_ts"])
        self.assertEqual((quote["market_id"], quote["outcome_id"], quote["outcome_name"]), ("7", "8", "Down"))
