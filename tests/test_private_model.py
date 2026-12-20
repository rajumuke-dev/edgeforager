"""Real loopback sockets and random synthetic inputs. No weights or remote services."""
import http.client
import json
import os
import secrets
import tempfile
import threading
import unittest
from contextlib import ExitStack
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from unittest.mock import patch

from src import broker, config


class Endpoint(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", "0")))
        self.server.calls.append((self.path, body, self.headers.get("Authorization")))
        if self.path == self.server.redirect:
            self.send_response(302)
            self.send_header("Location", self.server.location)
        else:
            self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps({"data": [{"id": self.server.alias}]}).encode())

    do_POST = do_GET


class PrivateModel(unittest.TestCase):
    def setUp(self):
        self.stack = ExitStack()
        self.addCleanup(self.stack.close)
        self.root = Path(self.stack.enter_context(tempfile.TemporaryDirectory()))
        for name in ("USER_HOME", "AUDIT_DIR"):
            self.stack.enter_context(patch.object(broker, name, self.root))
        self.stack.enter_context(patch.object(broker, "ensure_dirs"))
        self.upstream, self.observer = self.endpoint(), self.endpoint()
        self.upstream.location = self.observer.url + "/redirect"
        self.marker = secrets.token_hex(16)
        self.spec = dict(alias="desk", role="chat", backend="external-openai",
                         base_url=self.upstream.url, api_key=secrets.token_hex(16))
        self.manager = broker.LocalLlamaManager()
        self.gateway = broker.LocalModelBroker(self.manager, port=0)
        self.gateway.start()
        self.addCleanup(self.gateway.stop)
        self.addCleanup(self.manager.stop)
        self.stack.enter_context(patch.object(broker, "get_model_spec", return_value=self.spec))
        self.stack.enter_context(patch.dict(os.environ, {"no_proxy": "*", "NO_PROXY": "*"}))
        self.manager._load("desk", 1)

    def endpoint(self):
        server = ThreadingHTTPServer(("127.0.0.1", 0), Endpoint)
        server.url = f"http://127.0.0.1:{server.server_port}"
        server.alias, server.redirect, server.calls = "desk", None, []
        thread = threading.Thread(target=server.serve_forever, args=(0.02,), daemon=True)
        thread.start()
        self.stack.callback(server.server_close)
        self.stack.callback(server.shutdown)
        return server

    def chat(self, token=None):
        conn = http.client.HTTPConnection("127.0.0.1", self.gateway._server.server_port, timeout=4)
        try:
            conn.request("POST", "/v1/chat/completions", json.dumps({
                "model": "unselected", "messages": [{"role": "user", "content": self.marker}]
            }), {"Authorization": "Bearer " + (token or self.gateway.token)})
            response = conn.getresponse()
            response.read()
            return response.status
        finally:
            conn.close()

    def test_direct_model_and_metadata_only(self):
        self.assertEqual(self.chat(), 200)
        path, body, auth = self.upstream.calls[-1]
        self.assertEqual(path, "/v1/chat/completions")
        self.assertEqual(auth, "Bearer " + self.spec["api_key"])
        self.assertEqual(json.loads(body)["model"], "desk")
        self.assertIn(self.marker.encode(), body)
        log = (self.root / "broker_meta.jsonl").read_text()
        for private in (self.marker, self.spec["api_key"], self.gateway.token):
            self.assertNotIn(private, log)

    def test_proxy_ignored(self):
        # Positive control: the observer accepts synthetic data on its own socket.
        control = http.client.HTTPConnection("127.0.0.1", self.observer.server_port, timeout=3)
        control.request("POST", "/control", self.marker)
        control.getresponse().read()
        control.close()
        self.assertEqual(self.observer.calls.pop()[1], self.marker.encode())
        with patch.dict(os.environ, {"http_proxy": self.observer.url, "HTTP_PROXY": self.observer.url,
                                    "no_proxy": "", "NO_PROXY": ""}), patch("urllib.request._opener", None):
            self.assertEqual(self.chat(), 200)
        self.assertEqual(len(self.observer.calls), 0)
        self.assertEqual(len(self.upstream.calls), 2)

    def test_health_redirect_refused(self):
        self.upstream.redirect = "/v1/models"
        status = self.chat()
        self.assertEqual(len(self.observer.calls), 0)
        self.assertEqual(status, 503)
        self.assertEqual(len(self.upstream.calls), 1)

    def test_chat_redirect_refused(self):
        self.upstream.redirect = "/v1/chat/completions"
        status = self.chat()
        self.assertEqual(len(self.observer.calls), 0)
        self.assertEqual(status, 503)

    def test_no_request_on_bad_auth_or_stop(self):
        self.assertEqual(self.chat("wrong"), 401)
        self.manager.stop()
        self.assertEqual(self.chat(), 503)
        self.assertFalse(self.upstream.calls)

    def test_unexpected_model_gets_no_prompt(self):
        self.upstream.alias = "wrong"
        self.assertEqual(self.chat(), 503)
        self.assertEqual([c[0] for c in self.upstream.calls], ["/v1/models"])

    def test_require_plain_loopback_origin(self):
        for url in ["https://example.invalid", "http://localhost:3/path", "http://127.0.0.1:0",
                    "http://127.0.0.1:65536", "http://localhost:8000?query", "http://localhost:abc",
                    "http://127.0.0.1:88@other.invalid", "http://127.0.0.1:88#fragment"]:
            with self.subTest(url=url), self.assertRaises(ValueError):
                self.spec["base_url"] = url
                self.manager._load("desk", 1)
        self.spec["base_url"] = "http://localhost:8000/"
        self.manager._load("desk", 1)
        self.assertEqual(self.manager.upstream_url, "http://127.0.0.1:8000")


class PrivateSettings(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.enterContext(patch.object(config, "USER_HOME", self.root))

    def test_local_catalog_has_no_dummy_weights_or_key_in_list(self):
        row = {"role": "chat", "backend": "external-openai", "display_name": "Desk",
               "alias": "local-desk", "base_url": "http://127.0.0.1:8000",
               "context_window": 8192, "api_key_file": "/private/test-only"}
        path = self.root / "models.local.json"
        path.write_text(json.dumps({"my-test-desk": row}))
        spec = config.get_model_spec("my-test-desk")
        self.assertIsNone(spec["resolved_path"])
        self.assertEqual(broker.model_reserve_bytes(spec), 0)
        self.assertNotIn(row["api_key_file"], json.dumps(config.list_models("chat")))
        path.write_text(json.dumps({"inkling-2-mini": row}))
        with self.assertRaises(ValueError):
            config.load_model_catalog()

    def test_key_owner_only(self):
        path = self.root / "endpoint.key"
        path.write_text("synthetic-token\n")
        spec = {"api_key_file": str(path)}
        path.chmod(0o644)
        with self.assertRaises(ValueError):
            broker._endpoint_key(spec)
        path.chmod(0o600)
        self.assertEqual(broker._endpoint_key(spec), "synthetic-token")
        path.write_text("a\nb")
        with self.assertRaises(ValueError):
            broker._endpoint_key(spec)

    def test_disposable_profile_uses_analyst_policy_and_no_delivery(self):
        from src import sandbox, notifier
        name = "edgeforager-audit-abcdef01"
        plugin = self.root / "plugin"
        plugin.mkdir()
        (plugin / "openclaw.plugin.json").write_text("{}")
        inventory = {"plugins": [{"id": "openshell", "status": "loaded",
                                  "source": str(plugin / "dist/main.js")}]}
        with patch.object(Path, "home", return_value=self.root), \
                patch.object(sandbox, "openclaw_cmd", return_value=json.dumps(inventory)) as command:
            path = sandbox.ensure_analyst_profile("inkling-2-mini", 18890, "test-token", profile=name)
        command.assert_called_once_with("plugins", "list", "--json", timeout=30)
        cfg = json.loads(path.read_text())
        self.assertEqual(cfg["plugins"]["allow"], ["openshell"])
        self.assertEqual(cfg["agents"]["defaults"]["model"]["fallbacks"], [])
        self.assertEqual(cfg["tools"]["allow"], ["exec"])
        self.assertFalse(cfg["tools"]["elevated"]["enabled"])
        self.assertEqual((path.parent / "analyst.yaml").read_bytes(),
                         (config.POLICIES_DIR / "analyst.yaml").read_bytes())
        self.assertNotIn("channels", cfg)
        self.assertFalse(notifier.valid_profile(name))
        self.assertFalse(notifier.valid_profile("edgeforager-research-testing1"))

    def test_supervisor_requires_current_tcp_event_for_right_destination(self):
        from src import sandbox
        target = "https://mainnet.base.org/"
        log = "[100.5] NET:OPEN [MED] DENIED python -> mainnet.base.org:443 [policy:-]"
        with patch.object(sandbox.time, "time", return_value=100), patch.object(sandbox.time, "sleep"), \
                patch.object(sandbox.subprocess, "run") as proc, patch.object(sandbox, "openshell_cmd") as logs:
            proc.return_value.returncode = 1
            proc.return_value.stderr = "test"
            for line in (log.replace("100.5", "99.1"), log.replace("mainnet.base.org", "example.com"),
                         log.replace("NET:OPEN", "NET:REFUSE"), log.replace("443", "80")):
                logs.return_value = line
                self.assertFalse(sandbox.probe_sandbox_egress_denial("test", target)["supervisor_denied"])
            logs.return_value = log
            self.assertTrue(sandbox.probe_sandbox_egress_denial("test", target)["supervisor_denied"])
            proc.return_value.returncode = 0
            self.assertFalse(sandbox.probe_sandbox_egress_denial("test", target)["supervisor_denied"])

    def test_fresh_collector_is_persistent_and_has_no_auto_providers(self):
        from src import collector
        self.assertLessEqual(len(collector.COLLECTOR_SANDBOX), 19)
        with patch.object(collector.subprocess, "check_output", return_value=""), \
                patch.object(collector.subprocess, "check_call") as create:
            collector.ensure_collector_sandbox()
        cmd = create.call_args.args[0]
        self.assertIn("--detach", cmd)
        self.assertIn("--no-auto-providers", cmd)
        self.assertNotIn("true", cmd)

    def test_model_environment_proxy_settings_do_not_reach_analyst(self):
        from src import sandbox
        names = ("HTTPS_PROXY", "http_proxy", "all_proxy", "NODE_USE_ENV_PROXY", "OPENAI_API_KEY")
        with patch.dict(os.environ, dict.fromkeys(names, "synthetic")):
            self.assertFalse(set(names).intersection(sandbox._clean_env()))
