"""Offline deployment checks. Optional integration checks never use actual AWS credentials."""
import contextlib
import http.client
import importlib.util
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import urllib.error
from unittest.mock import patch

from src import bedrock, broker, cli, config, collector, notifier, sandbox, spark_replay, watch


class BedrockTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.enterContext(patch.object(config, "USER_HOME", self.root))
        self.model = "bedrock-oss-20b"
        self.profile = config.UserProfile(active_chat_model=self.model)

    def test_opt_in_before_collection_and_no_automatic_fallback(self):
        with patch.object(cli, "collect_live_in_openshell_a") as collect, \
                patch.object(bedrock, "BedrockChat") as client:
            for region in (None, "", "https://example.org", "us-west-2.invalid", "eu-west-1/path"):
                with self.assertRaises(bedrock.BedrockError):
                    cli.run_single_cycle(self.profile, live=True, bedrock_region=region)
            with self.assertRaises(bedrock.BedrockError):
                broker.scan_manager("inkling-2-mini", "eu-west-1")
            with self.assertRaises(bedrock.BedrockError):
                broker.LocalLlamaManager().start(self.model)
            client.assert_not_called()
            collect.assert_not_called()

    def test_watch_rejects_invalid_limits_before_starting(self):
        for kwargs in ({"max_cycles": -1}, {"interval_seconds": 0}, {"interval_seconds": -1}):
            with self.assertRaisesRegex(ValueError, "--cycles"), patch.object(watch, "load_profile") as load:
                watch.run_watch_loop(bedrock_region="eu-west-1", **kwargs)
            load.assert_not_called()

    def test_config_inspects_the_selected_profile(self):
        with patch.object(cli, "PROFILE_PATH", self.root), patch.object(cli, "load_profile", return_value=self.profile), \
                patch.object(cli, "get_analyst_sandbox_name") as lookup, patch.object(cli, "load_oms_context", return_value={}), \
                patch.object(cli, "CARDS_DIR", self.root), patch.object(cli, "load_edge_rules", return_value=cli.EdgeRules()), \
                patch.object(cli, "openclaw_cmd", return_value="[]") as plugins, contextlib.redirect_stdout(io.StringIO()):
            cli.main(["config", "show", "--plugins"])
        self.assertEqual(lookup.call_args.args[0].name, "bedrock-live")
        for command in (lookup, plugins):
            self.assertEqual(command.call_args.kwargs["profile"], config.BEDROCK_PROFILE)

    def test_local_catalog_cannot_replace_a_cloud_route(self):
        path = self.root / "models.local.json"
        for invalid in ([], {"desk": None}, {"desk": {"backend": "bedrock", "role": "chat"}},
                        {self.model: {"backend": "external-openai", "role": "chat"}}):
            path.write_text(json.dumps(invalid))
            with self.assertRaises(ValueError):
                config.list_models()

    def test_access_denied_redacts_service_details(self):
        error = urllib.error.HTTPError("https://example.invalid", 403, "sensitive", {}, io.BytesIO(b"data"))
        client = bedrock.BedrockChat.__new__(bedrock.BedrockChat)
        client.alias = "test"
        with patch.object(client, "open", side_effect=error), self.assertRaises(bedrock.BedrockError) as caught:
            client.probe()
        self.assertIn("403", str(caught.exception))
        self.assertNotIn("sensitive", str(caught.exception))

    def test_aws_credentials_excluded_from_children_and_analyst(self):
        with patch.dict(os.environ, AWS_SESSION_TOKEN="synthetic", AWS_PROFILE="example",
                        AWS_ACCESS_KEY_ID="test", AWS_SECRET_ACCESS_KEY="test"):
            for env in (sandbox._clean_env(), collector._openshell_env(), notifier.openclaw_command("")[1]):
                self.assertFalse(any(key.startswith("AWS_") for key in env))
        self.assertFalse(notifier.valid_profile(config.BEDROCK_PROFILE))
        with patch.object(Path, "home", return_value=self.root), patch.object(sandbox, "openclaw_cmd"):
            with self.assertRaises(ValueError):
                sandbox.ensure_analyst_profile(self.model, 1234, "local")
            path = sandbox.ensure_analyst_profile(self.model, 1234, "local", profile=config.BEDROCK_PROFILE)
        cfg = json.loads(path.read_text())
        self.assertEqual(cfg["agents"]["defaults"]["model"]["fallbacks"], [])
        provider, = cfg["models"]["providers"].values()
        self.assertEqual(provider["baseUrl"], "http://127.0.0.1:1234/v1")
        self.assertEqual(cfg["tools"]["allow"], ["exec"])

    def test_cloud_broker_pins_model_and_fails_closed(self):
        self.enterContext(patch.object(broker, "ensure_dirs"))
        self.enterContext(patch.object(broker, "AUDIT_DIR", self.root))
        client = self.enterContext(patch.object(bedrock, "BedrockChat")).return_value
        manager = broker.scan_manager(self.model, "eu-west-1")
        manager.start(self.model)
        self.addCleanup(manager.stop)
        gateway = broker.LocalModelBroker(manager, port=0)
        gateway.start()
        self.addCleanup(gateway.stop)

        def chat(token):
            with contextlib.closing(http.client.HTTPConnection("127.0.0.1", gateway.port, timeout=3)) as conn:
                conn.request("POST", "/v1/chat/completions", json.dumps({
                    "model": "other", "messages": [{"role": "user", "content": "private-marker"}]
                }), {"Authorization": "Bearer " + token})
                response = conn.getresponse()
                return response.status, response.read()

        self.assertEqual(chat("wrong")[0], 401)
        client.open.assert_not_called()
        stream = io.BytesIO(b"data: [DONE]\n\n")
        stream.status, stream.headers = 200, {"Content-Type": "text/event-stream"}
        client.open.return_value = stream
        self.assertEqual(chat(gateway.token), (200, b"data: [DONE]\n\n"))
        self.assertEqual(json.loads(client.open.call_args.args[0])["model"], "openai.gpt-oss-20b-1:0")
        gateway.check_bedrock_turn(0)
        start = len(gateway.request_log)
        with self.assertRaises(bedrock.BedrockError):
            gateway.check_bedrock_turn(start)
        partial = b'data: {"choices":[]}\n\n'
        stream = io.BytesIO(partial)
        stream.status, stream.headers = 200, {"Content-Type": "text/event-stream; charset=utf-8"}
        client.open.return_value = stream
        self.assertEqual(chat(gateway.token), (200, partial))
        self.assertEqual(gateway.request_log[-1]["status"], 503)
        with self.assertRaises(bedrock.BedrockError):
            gateway.check_bedrock_turn(start)
        client.open.side_effect = RuntimeError("private-marker")
        status, body = chat(gateway.token)
        self.assertEqual(status, 503)
        self.assertNotIn(b"private-marker", body)
        manager.stop()
        self.assertEqual(chat(gateway.token)[0], 503)
        self.assertEqual(client.open.call_count, 3)
        self.assertNotIn("private-marker", (self.root / "broker_meta.jsonl").read_text())

    def test_probe_rejects_truncated_tool_call(self):
        client = bedrock.BedrockChat.__new__(bedrock.BedrockChat)
        client.alias = "test"
        call = {"function": {"name": "check", "arguments": '{"value":42}'}}
        event = {"choices": [{"delta": {"tool_calls": [call]}}]}
        response = io.BytesIO(("data: " + json.dumps(event) + "\n\n").encode())
        with patch.object(client, "open", return_value=response), self.assertRaisesRegex(bedrock.BedrockError, "ended"):
            client.probe()

    @unittest.skipUnless(importlib.util.find_spec("botocore"), "optional AWS SDK")
    def test_signed_probe_uses_fixed_endpoint_and_synthetic_data(self):
        from botocore.credentials import Credentials

        with patch("botocore.session.get_session") as session, patch("urllib.request.build_opener") as opener:
            session.return_value.get_credentials.return_value = Credentials("test", "test", "session")
            event = {"choices": [{"delta": {"tool_calls": [
                {"function": {"name": "check", "arguments": '{"value":42}'}}
            ]}}]}
            opener.return_value.open.return_value = io.BytesIO(("data: " + json.dumps(event) + "\n\ndata: [DONE]\n\n").encode())
            with patch.object(cli, "load_profile", side_effect=AssertionError), contextlib.redirect_stdout(io.StringIO()):
                cli.main(["models", "probe", self.model, "--bedrock-region", "eu-west-1"])
            request = opener.return_value.open.call_args.args[0]
            self.assertEqual(request.full_url, "https://bedrock-runtime.eu-west-1.amazonaws.com/openai/v1/chat/completions")
            self.assertIn("/eu-west-1/bedrock/aws4_request", request.get_header("Authorization"))
            self.assertEqual(request.get_header("X-amz-security-token"), "session")


class InstallTests(unittest.TestCase):
    def setUp(self):
        self.home = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.env = dict(os.environ, HOME=str(self.home), EDGEFORAGER_HOME=str(self.home / "data"))

    def run_cli(self, *args):
        return subprocess.check_output(args, cwd=config.EDGEFORAGER_ROOT, env=self.env, text=True)

    def test_split_weights_require_every_shard(self):
        with patch.dict(os.environ, self.env), patch.object(config, "USER_HOME", self.home / "data"):
            model = "qwen4-35b-a3b"
            first = Path(config.get_model_spec(model)["resolved_path"])
            first.parent.mkdir(parents=True)
            parts = list(config.gguf_parts(first))
            self.assertEqual(len(parts), 3)
            parts[0].write_bytes(b"first")
            parts[2].write_bytes(b"last")
            for content in (None, b"", b"middle"):
                if content is not None:
                    parts[1].write_bytes(content)
                spec = config.get_model_spec(model)
                listed = next(m for m in config.list_models() if m["id"] == model)
                self.assertEqual(spec["installed"], bool(content))
                self.assertEqual(listed["installed"], bool(content))

    def test_reject_invalid_operator_endpoint_during_setup(self):
        entry = {"backend": "external-openai", "role": "chat", "alias": "demo", "display_name": "test",
                 "context_window": 8192}
        with patch.object(config, "USER_HOME", self.home):
            for url in ("https://example.org:1234", "http://localhost:0", "http://127.0.0.1:1234/v1"):
                entry["base_url"] = url
                (self.home / "models.local.json").write_text(json.dumps({"desk": entry}))
                with self.assertRaisesRegex(ValueError, "loopback"):
                    config.list_models()

    def test_readonly_check_and_new_profile_without_weights(self):
        self.run_cli("./install.sh", "--check", "--replay")
        self.assertFalse(list(self.home.iterdir()))
        self.run_cli(sys.executable, "./edgeforager", "setup", "--non-interactive", "--model", "bedrock-oss-20b")
        path = self.home / "data/profile.json"
        profile = json.loads(path.read_text())
        self.assertFalse(profile["use_decision_model"])
        self.assertEqual(profile["notifications"]["mode"], "local")
        self.assertEqual(path.stat().st_mode & 0o777, 0o600)
        self.assertIn("[AWS", self.run_cli(sys.executable, "./edgeforager", "models", "list"))

    def test_replay_install_does_not_redirect_timers(self):
        link = self.home / ".local/bin/edgeforager"
        link.parent.mkdir(parents=True)
        old = self.home / "other-checkout/edgeforager"
        link.symlink_to(old)
        self.run_cli("./install.sh", "--replay")
        self.assertEqual(link.readlink(), old)

    def test_installer_preserves_existing_profile_and_works_without_gpu(self):
        for name in ("openclaw", "openshell"):
            tool = self.home / name
            tool.write_text("#!/bin/sh\nexit 0\n")
            tool.chmod(0o700)
        self.env["PATH"] = str(self.home) + os.pathsep + self.env["PATH"]
        self.run_cli(sys.executable, "./edgeforager", "setup", "--non-interactive", "--owner", "sample")
        path = self.home / "data/profile.json"
        before = path.read_bytes()
        (self.home / "data/models.local.json").write_text(json.dumps({"test": {
            "backend": "external-openai", "role": "chat", "alias": "demo", "display_name": "test",
            "base_url": "http://127.0.0.1:3333", "context_window": 8192,
        }}))
        # The default model is missing. An unrelated endpoint must not mask that failure.
        check = subprocess.run(["./install.sh", "--check"], cwd=config.EDGEFORAGER_ROOT, env=self.env,
                               capture_output=True, text=True)
        self.assertNotEqual(check.returncode, 0)
        self.assertIn("No local chat model", check.stderr)
        self.assertIn("preserved", self.run_cli("./install.sh"))
        self.assertEqual(path.read_bytes(), before)
        self.assertTrue((self.home / ".local/bin/edgeforager").is_symlink())
        self.run_cli("./edgeforager", "models", "use", "test")
        self.assertIn("check passed", self.run_cli("./install.sh", "--check"))

    def test_batch_keeps_input_order_and_single_result_shape(self):
        prefix = [sys.executable, "./edgeforager", "backtest", "--holdout-from", "2026-12-05T00:45:00Z",
                  "--as-of", "2026-12-05T00:47:00Z", "--idea", "config/ideas/small-gap.json"]
        one = json.loads(self.run_cli(*prefix))
        self.assertEqual(one["strategy"]["signals"], 1)
        batch = [*prefix, "--idea", "config/ideas/news.json"]
        expected = json.loads(self.run_cli(*batch))
        self.assertEqual(expected[0], one)
        self.assertNotEqual(expected[1]["idea"], one["idea"])
        if os.getenv("EDGEFORAGER_TEST_PYSPARK") == "1":
            self.assertEqual(json.loads(self.run_cli(*batch, "--engine", "pyspark")), expected)

    def test_spark_environment_is_scoped_even_on_failure(self):
        with patch.dict(os.environ, {"AWS_PROFILE": "sample", "SPARK_LOCAL_IP": "original"}, clear=True):
            with self.assertRaises(RuntimeError), spark_replay._worker_environment():
                self.assertNotIn("AWS_PROFILE", os.environ)
                self.assertEqual(os.environ["SPARK_LOCAL_IP"], "127.0.0.1")
                raise RuntimeError("worker failure")
            self.assertEqual(dict(os.environ), {"AWS_PROFILE": "sample", "SPARK_LOCAL_IP": "original"})

    def test_requires_full_java_installation(self):
        with patch("subprocess.check_output", return_value="java.base@21"):
            with self.assertRaisesRegex(ValueError, "JAVA_HOME"):
                spark_replay.check_java()
