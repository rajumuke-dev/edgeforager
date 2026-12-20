"""Offline checks for whole-agent isolation, broker framing and single-session validation."""
import base64
from contextlib import nullcontext, redirect_stdout
import io
import json
from pathlib import Path
import subprocess
import tempfile
import time
import unittest
from unittest.mock import Mock, patch

from src import agent, agent_worker, cli, config, decision_checks, research_tools, sandbox, validator
from src.resources import ResourceLimitError


class AgentTests(unittest.TestCase):
    def test_profile_excludes_credentials_and_channels(self):
        for model in ("inkling-2-mini", "bedrock-oss-20b"):
            spec = dict(config.get_model_spec(model), api_key="operator-secret")
            cfg = agent.agent_config(spec)
            self.assertNotIn("operator-secret", json.dumps(cfg))
            self.assertNotIn("channels", cfg)
            self.assertFalse(cfg["plugins"]["enabled"])
            self.assertEqual(set(cfg["tools"]["allow"]), {"read", "write", "edit", "exec", "process"})
            self.assertFalse(cfg["tools"]["elevated"]["enabled"])
            self.assertEqual(cfg["agents"]["defaults"]["model"]["fallbacks"], [])
            self.assertEqual(list(cfg["models"]["providers"]), [config.chat_provider(spec)])

    def test_refuse_wider_policy_before_upload_and_delete_on_failure(self):
        for network in ({}, {"public": {}}, None, []):
            calls = []
            def command(*args, **kwargs):
                calls.append(args)
                if args[:2] == ("policy", "get"):
                    return json.dumps({"status": "effective", "sandbox": args[-1],
                                       "policy": {"version": 1, "network_policies": network}})
            with patch.object(sandbox, "openshell_cmd", side_effect=command), self.assertRaises(RuntimeError):
                with agent.analyst_sandbox():
                    self.assertEqual(network, {})
                    raise RuntimeError("interrupted")
            name = calls[0][3]
            self.assertIn("--no-auto-providers", calls[0])
            self.assertIn("--no-keep", calls[0])
            self.assertEqual(calls[-1], ("sandbox", "delete", name))
            self.assertEqual(any(call[1] == "upload" for call in calls), network == {})

    def test_interrupted_create_attempts_cleanup_without_masking_the_interruption(self):
        for interruption in (subprocess.TimeoutExpired("openshell", 360), KeyboardInterrupt()):
            with self.subTest(reason=type(interruption).__name__), patch.object(
                sandbox, "openshell_cmd", side_effect=[interruption, subprocess.CalledProcessError(1, "delete")]
            ) as command, self.assertRaises(type(interruption)):
                with agent.analyst_sandbox():
                    self.fail("Should not stage any data")
            create, delete = command.call_args_list
            self.assertEqual(delete.args, ("sandbox", "delete", create.args[3]))

    def test_rejected_create_never_deletes_a_preexisting_sandbox(self):
        with patch.object(sandbox, "openshell_cmd", side_effect=subprocess.CalledProcessError(1, "create")) as command, \
                self.assertRaises(subprocess.CalledProcessError):
            with agent.analyst_sandbox():
                self.fail("Unexpected existing sandbox")
        command.assert_called_once()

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

    def test_disconnected_helper_does_not_corrupt_the_next_reply(self):
        # Two responses on one shared inference pipe. Disconnect during the first.
        replies = io.StringIO("stream\nYQ==\nYg==\n\njson\ne30=\n\n")
        def request():
            return Mock(headers={"Content-Length": "2"}, path="/v1/chat/completions",
                        rfile=io.BytesIO(b"{}"), wfile=Mock())
        with patch.object(agent_worker.sys, "stdin", replies), redirect_stdout(io.StringIO()):
            helper = request()
            helper.wfile.write.side_effect = BrokenPipeError()
            agent_worker.Chat.do_POST(helper)
            lead = request()
            agent_worker.Chat.do_POST(lead)
            lead.wfile.write.assert_called_once_with(b"{}")
            self.assertEqual(replies.read(), "")

    def test_unexpected_or_missing_inference_cannot_return_a_turn(self):
        media = b'{"messages":[{"content":[{"type":"image_url"}]}]}'
        for data in (b"", b"result e30=\n", b"get e30=\n", b"chat " + base64.b64encode(media) + b"\n"):
            proc = Mock(stdin=io.BytesIO(), stdout=io.BytesIO(data))
            with patch.object(agent, "local_open") as post, self.assertRaises((RuntimeError, ValueError)):
                agent._exchange(proc, Mock(), {"session": "x"}, time.monotonic()+3)
            post.assert_not_called()

    def test_scan_requires_matching_model_tool_and_session(self):
        spec = config.get_model_spec("inkling-2-mini")
        for bad in ({"reported_session_id": "stale"}, {"fallback_used": True},
                    {"tools": ["exec", "sessions_spawn"]}, {"provider": "other"}, {"model": "other"}):
            turn = dict(ok=True, model=spec["alias"], tools=["exec"], provider=config.chat_provider(spec),
                        reported_session_id="x", fallback_used=False)
            with patch.object(agent, "run_turn", return_value={**turn, **bad}), \
                    patch.object(cli.uuid, "uuid4", return_value="x"), self.assertRaises(RuntimeError):
                cli._scan_turn("b", Mock(request_log=[]), spec, "prompt", None)

    def test_resource_stop_takes_priority_over_a_broker_failure(self):
        broker = Mock(request_log=[])
        broker.manager.check_resources.side_effect = [None, ResourceLimitError("Temperature limit")]
        with patch.object(agent, "run_turn", side_effect=OSError("HTTP 503")):
            with self.assertRaisesRegex(ResourceLimitError, "Temperature limit"):
                cli._scan_turn("b", broker, {}, "prompt", None)
            broker.manager.check_resources.side_effect = None
            with self.assertRaisesRegex(OSError, "HTTP 503"):
                cli._scan_turn("b", broker, {}, "prompt", None)

    def test_one_turn_per_scan(self):
        profile = config.UserProfile(active_chat_model="inkling-2-mini")
        manager = Mock()
        gateway = Mock(manager=manager, request_log=[])
        spec = config.get_model_spec(profile.active_chat_model)
        bundle = dict(snapshot_id="sample", block=1, source_mode="archive", first_seen_utc=None)
        def turn(sb, broker, prompt, session, **kwargs):
            self.assertEqual(kwargs["role"], "analyst")
            self.assertIn(agent.DELEGATION, prompt)
            return dict(ok=True, model=spec["alias"], provider=config.chat_provider(spec), tools=["read"],
                        session_id=session, reported_session_id=session, fallback_used=False, text="{}",
                        limits_result_seen=False, decision_checks={"flags": ["Invalid verdict"]})

        with patch.object(agent, "analyst_sandbox", return_value=nullcontext("b")), \
                patch.object(agent, "run_turn", side_effect=turn) as run, \
                patch.object(agent, "triage_snapshot"), patch.object(cli, "stage_inputs_into_sandbox"), \
                patch.object(cli, "build_recall_bundle", return_value={"settled_records": []}), \
                patch.object(cli, "sync_openclaw_memory_md"), patch.object(cli, "quantify_bundle_alpha"), \
                patch.object(cli, "evaluate_general_portfolio_fit"), patch.object(cli, "load_oms_context"), \
                patch.object(cli, "validate_and_build_card") as save:
            for market, source, paper, timeout in (("stocks", "archive", True, 180),
                                                   ("crypto", "live-openshell-a", False, 300),
                                                   ("crypto", "pinned-openshell-a", True, 180)):
                run.reset_mock()
                bundle["source_mode"] = source
                cli._analyze_bundle(bundle, profile, "watch", market, False, 0, manager, gateway, cli.EdgeRules(), paper)
                run.assert_called_once()
                self.assertEqual(run.call_args.kwargs["timeout"], timeout)
                self.assertEqual(save.call_args.kwargs["sandbox_checks"], {"flags": ["Invalid verdict"]})

    def test_research_can_use_files_or_build_tools(self):
        for tools in (["read"], ["write", "exec", "process"], ["read", "edit"]):
            self.assertTrue(agent.used_research_tools(tools))
        for tools in ([], ["write"], ["exec", "message"], ["read", "web_fetch"]):
            self.assertFalse(agent.used_research_tools(tools))
        self.assertNotIn(agent.DELEGATION, cli.build_analyst_prompt("crypto", local=False))

    def test_tool_menu_supports_single_and_combined_requests(self):
        def call(*names):
            output = io.StringIO()
            with patch("sys.argv", ["tools.py", *names]), redirect_stdout(output), \
                    patch.object(research_tools, "_load", side_effect=lambda name: {"file": name}):
                research_tools.main()
            return output.getvalue()
        self.assertIn("edge_score", call("--help"))
        self.assertEqual(set(json.loads(call())), {"market_overview", "edge_score", "portfolio_fit"})
        combined = json.loads(call("edge_score", "read_oms"))
        for name in combined:
            self.assertEqual(combined[name], json.loads(call(name)))
        self.assertEqual(set(combined), {"edge_score", "read_oms"})

    def test_local_helpers_use_fresh_state_and_share_the_turn_deadline(self):
        folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        path = folder / "context.json"
        self.enterContext(patch.object(agent_worker, "HELPER", path))
        def run(state, cfg, session, prompt, timeout):
            self.assertTrue(state.is_dir())
            self.assertLessEqual(timeout, 60)
            identity = dict(sessionId=session, provider="edgeforager-local", model="Inkling-2-Mini")
            return {"meta": {"agentMeta": identity}, "payloads": [{"text": "evidence"}]}
        with patch.object(agent_worker, "run_local", side_effect=run) as launch:
            for model, seconds in (("bedrock-oss-20b", 60), ("inkling-2-mini", -1), ("inkling-2-mini", 60)):
                cfg = agent.agent_config(config.get_model_spec(model))
                path.write_text(json.dumps({"config": cfg, "deadline": time.monotonic() + seconds}))
                if seconds < 0 or model.startswith("bedrock"):
                    with self.assertRaises(SystemExit):
                        agent_worker.ask("check")
                    launch.assert_not_called()
            output = io.StringIO()
            with redirect_stdout(output):
                agent_worker.ask("calculate")
                agent_worker.ask("question")
            self.assertEqual(output.getvalue().splitlines(), ["evidence", "evidence"])
            first, second = launch.call_args_list
            self.assertNotEqual(first.args[2], second.args[2])
            self.assertFalse(first.args[0].exists() or second.args[0].exists())

    def test_limits_diagnostic_counts_tool_results_only(self):
        for role in ("user", "assistant", "tool"):
            message = {"role": role, "content": '{"edgeforager_review_allowed": false}'}
            self.assertEqual(agent._check_chat(json.dumps({"messages": [message]}).encode()), role == "tool")


class DecisionTests(unittest.TestCase):
    def setUp(self):
        self.folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.enterContext(patch.object(validator, "CARDS_DIR", self.folder))
        self.enterContext(patch.object(validator, "ensure_dirs"))
        self.bundle = dict(snapshot_id="sample", block=1, observed_utc="2026-12-18T15:30:00+00:00")
        self.fit = dict(mode="multi-asset", fits_portfolio=True, reasons=[])
        self.metrics = dict(expected_edge_bps=10, conviction_tier="HIGH")
        self.draft = dict(snapshot_id="sample", block=1, verdict="REVIEW")

    def stage(self):
        for name, value in (("snapshot", self.bundle), ("portfolio_fit", self.fit),
                            ("alpha_metrics", self.metrics)):
            (self.folder / (name + ".json")).write_text(json.dumps(value))

    def decide(self, *, tamper=False):
        self.stage()
        draft = json.dumps(self.draft)
        checks = decision_checks.check_staged(self.folder, draft)
        return validator.validate_and_build_card(
            self.bundle, self.fit, draft, {"agent_runtime": "openshell-b", "backend": "llama-server"},
            alpha_metrics=self.metrics, sandbox_checks=None if tamper else checks)

    def test_limits_tool_and_final_checks_agree_on_economics(self):
        for fit, edge, allowed in ((True, 10, True), (True, -1, False), (False, 10, False)):
            self.fit["fits_portfolio"] = fit
            self.metrics["expected_edge_bps"] = edge
            card = self.decide()
            limits = decision_checks.check_staged(self.folder)
            self.assertEqual(limits["edgeforager_review_allowed"], allowed)
            self.assertEqual(card["verdict"] == "REVIEW", allowed)
            self.assertTrue(card["sandbox_checks_matched"])

    def test_ambiguous_or_embedded_json_cannot_authorize_review(self):
        self.stage()
        valid = json.dumps(self.draft)
        invalid = [valid[:-1] + ', "verdict": "REVIEW"}', valid.replace(
            '"verdict":', '"verdict":"REJECT", "verdict":'), "[" + valid + "]",
            "Rejected example " + valid, valid + valid, valid[:-1] + ', "extra": NaN}']
        for text in invalid:
            with self.subTest(text=text):
                checks = decision_checks.check_staged(self.folder, text)
                card = validator.validate_and_build_card(
                    self.bundle, self.fit, text, {"agent_runtime": "openshell-b"},
                    alpha_metrics=self.metrics, sandbox_checks=checks)
                self.assertTrue(card["sandbox_checks_matched"] and card["rejected_by_validator"])
                self.assertNotEqual(card["verdict"], "REVIEW")
        fenced = "```json\n" + valid + "\n```"
        self.assertEqual(decision_checks.check_staged(self.folder, fenced)["verdict"], "REVIEW")

    def test_replay_cannot_credit_the_agent_for_an_automatic_rejection(self):
        self.fit["fits_portfolio"] = False
        for verdict in ("REVIEW", "INSUFFICIENT_EVIDENCE", "REJECT"):
            self.draft["verdict"] = verdict
            card = self.decide()
            self.assertEqual(card["verdict"], "REJECT")
            self.assertEqual(validator.verified_agent_verdict(card, "REJECT"), verdict == "REJECT")
        self.assertFalse(validator.verified_agent_verdict(self.decide(tamper=True), "REJECT"))

    def test_unknown_conviction_tier_blocks_review(self):
        self.metrics["conviction_tier"] = "unknown"
        self.assertEqual(self.decide()["verdict"], "REJECT")
        self.assertFalse(decision_checks.check_staged(self.folder)["edgeforager_review_allowed"])

    def test_final_checks_cannot_be_skipped_or_overridden(self):
        self.assertEqual(self.decide(tamper=True)["verdict"], "REJECT")
        self.draft["block"] = True
        self.assertEqual(self.decide()["verdict"], "REJECT")
        self.draft.update(block=1, verdict="REJECT")
        self.assertEqual(self.decide()["verdict"], "REJECT")
        self.assertEqual(decision_checks.check_staged(self.folder, "")["verdict"], "INSUFFICIENT_EVIDENCE")
