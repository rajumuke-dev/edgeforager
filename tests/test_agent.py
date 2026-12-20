"""Offline checks for whole-agent isolation, broker framing and validator vetoes."""
import base64
import io
import json
from pathlib import Path
import tempfile
import time
import unittest
from unittest.mock import Mock, patch

from src import agent, cli, config, decision_checks, sandbox, validator


class AgentTests(unittest.TestCase):
    def test_profile_excludes_credentials_and_channels(self):
        for model in ("inkling-2-mini", "bedrock-oss-20b"):
            spec = dict(config.get_model_spec(model), api_key="operator-secret")
            cfg = agent.agent_config(spec)
            self.assertNotIn("operator-secret", json.dumps(cfg))
            self.assertNotIn("channels", cfg)
            self.assertFalse(cfg["plugins"]["enabled"])
            self.assertEqual(cfg["tools"]["allow"], ["exec"])
            self.assertFalse(cfg["tools"]["elevated"]["enabled"])
            self.assertEqual(cfg["agents"]["defaults"]["model"]["fallbacks"], [])
            self.assertEqual(list(cfg["models"]["providers"]), [config.chat_provider(spec)])

    def test_refuse_wider_policy_before_upload_and_delete_on_failure(self):
        for network in ({}, {"public": {}}):
            calls = []
            def command(*args, **kwargs):
                calls.append(args)
                if args[:2] == ("policy", "get"):
                    return json.dumps({"status": "effective", "sandbox": args[-1],
                                       "policy": {"version": 1, "network_policies": network}})
            with patch.object(sandbox, "openshell_cmd", side_effect=command), self.assertRaises(RuntimeError):
                with agent.analyst_sandbox():
                    self.assertFalse(network)
                    raise RuntimeError("interrupted")
            name = calls[0][3]
            self.assertIn("--no-auto-providers", calls[0])
            self.assertIn("--no-keep", calls[0])
            self.assertEqual(calls[-1], ("sandbox", "delete", name))
            self.assertEqual(any(call[1] == "upload" for call in calls), not network)

    def test_private_inputs_are_staged_together_without_host_credentials(self):
        uploads = []
        def command(*args):
            if args[:2] == ("sandbox", "upload") and args[-1] == "/sandbox":
                uploads.append({p.name: json.loads(p.read_text()) for p in Path(args[-2]).iterdir()})

        with patch.object(sandbox, "openshell_cmd", side_effect=command):
            sandbox.stage_inputs_into_sandbox("b", {"block": 1}, {}, {}, [], triage={"decision": "TEST"})
        self.assertEqual(len(uploads), 1)
        self.assertEqual(uploads[0]["triage.json"], {"decision": "TEST"})
        self.assertEqual(uploads[0]["snapshot.json"], {"block": 1})
        self.assertNotIn("openclaw.json", uploads[0])

    def test_no_host_retry_on_sandbox_error(self):
        gateway = Mock()
        gateway.manager.active_spec = config.get_model_spec("inkling-2-mini")
        with patch.object(agent.subprocess, "Popen", side_effect=OSError) as start, \
                patch.object(sandbox, "openclaw_cmd") as host, self.assertRaises(OSError):
            agent.run_turn("ef-b-test", gateway, "private", "session")
        command = start.call_args.args[0]
        self.assertEqual(command[:3], ["openshell", "sandbox", "exec"])
        self.assertNotIn("private", command)
        host.assert_not_called()

    def test_route_is_fixed_and_token_stays_on_host(self):
        chat = b'{"messages":[{"role":"user","content":"test"}]}'
        proc = Mock(stdin=io.BytesIO(), stdout=io.BytesIO(b"chat " + base64.b64encode(chat) + b"\nresult e30=\n"))
        proc.wait.return_value = 0
        response = io.BytesIO(b"data: [DONE]\n\n")
        response.headers = Mock()
        response.headers.get_content_type.return_value = "text/event-stream"
        with patch.object(agent, "local_open", return_value=response) as post:
            agent._exchange(proc, Mock(port=1234, token="private"), {"session": "x"}, time.monotonic()+3)
        request = post.call_args.args[0]
        self.assertEqual(request.full_url, "http://127.0.0.1:1234/v1/chat/completions")
        self.assertEqual(request.get_header("Authorization"), "Bearer private")
        self.assertEqual(request.data, chat)
        self.assertNotIn(b"private", proc.stdin.getvalue())

    def test_unexpected_or_missing_inference_cannot_return_a_turn(self):
        media = b'{"messages":[{"content":[{"type":"image_url"}]}]}'
        for data in (b"", b"result e30=\n", b"get e30=\n", b"chat " + base64.b64encode(media) + b"\n"):
            proc = Mock(stdin=io.BytesIO(), stdout=io.BytesIO(data))
            with patch.object(agent, "local_open") as post, self.assertRaises((RuntimeError, ValueError)):
                agent._exchange(proc, Mock(), {"session": "x"}, time.monotonic()+3)
            post.assert_not_called()

    def test_both_roles_require_matching_model_tool_and_session(self):
        spec = config.get_model_spec("inkling-2-mini")
        for role in ("analyst", "validator"):
            for bad in ({"reported_session_id": "stale"}, {"fallback_used": True},
                        {"tools": ["exec", "message"]}, {"provider": "other"}, {"model": "other"}):
                turn = dict(ok=True, model=spec["alias"], tools=["exec"], provider=config.chat_provider(spec),
                            reported_session_id="x", fallback_used=False)
                with patch.object(agent, "run_turn", return_value={**turn, **bad}), \
                        patch.object(cli.uuid, "uuid4", return_value="x"), self.assertRaises(RuntimeError):
                    cli._scan_turn("b", Mock(request_log=[]), spec, role, "prompt", None)


class ReviewTests(unittest.TestCase):
    def setUp(self):
        self.folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.enterContext(patch.object(validator, "CARDS_DIR", self.folder))
        self.enterContext(patch.object(validator, "ensure_dirs"))
        self.bundle = dict(snapshot_id="sample", block=1, observed_utc="2026-12-18T15:30:00+00:00")
        self.fit = dict(mode="multi-asset", fits_portfolio=True, reasons=[])
        self.metrics = dict(expected_edge_bps=10, conviction_tier="HIGH")
        self.draft = dict(snapshot_id="sample", block=1, verdict="REVIEW")
        self.review = dict(**self.draft, approved=True, reason="Costs and limits checked.")

    def decide(self, review, *, tamper=False):
        for name, value in (("snapshot", self.bundle), ("portfolio_fit", self.fit),
                            ("alpha_metrics", self.metrics), ("edge_rules", {})):
            (self.folder / (name + ".json")).write_text(json.dumps(value))
        draft = json.dumps(self.draft)
        result = decision_checks.prepare_review(draft, self.folder)
        return validator.validate_and_build_card(
            self.bundle, self.fit, draft, {"agent_runtime": "openshell-b", "backend": "llama-server"},
            alpha_metrics=self.metrics, sandbox_checks={} if tamper else result["checks"], review_text=review)

    def test_only_explicit_matching_approval_can_pass(self):
        self.assertEqual(self.decide(json.dumps(self.review))["verdict"], "REVIEW")
        for bad in ({"approved": False}, {"approved": "true"}, {"block": True},
                    {"snapshot_id": "wrong"}, {"verdict": "REJECT"}, {"reason": " "}):
            card = self.decide(json.dumps({**self.review, **bad}))
            self.assertTrue(card["rejected_by_validator"])
            self.assertEqual(card["verdict"], "REJECT")
        for bad in ("", "{}", "yes", "[]"):
            self.assertEqual(self.decide(bad)["verdict"], "REJECT")

    def test_validator_cannot_override_host_or_upgrade_a_rejection(self):
        approved = json.dumps(self.review)
        self.assertEqual(self.decide(approved, tamper=True)["verdict"], "REJECT")
        self.fit["fits_portfolio"] = False
        self.assertEqual(self.decide(approved)["verdict"], "REJECT")
        self.fit["fits_portfolio"] = True
        self.metrics["expected_edge_bps"] = -1
        self.assertEqual(self.decide(approved)["verdict"], "REJECT")
        self.metrics["expected_edge_bps"] = 1
        self.draft["verdict"] = "REJECT"
        self.assertEqual(self.decide(approved)["verdict"], "REJECT")
