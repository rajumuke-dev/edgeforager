"""Standalone entry point copied into OpenShell B. No host paths or credentials."""
import base64
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import subprocess
import sys
import threading


class Chat(BaseHTTPRequestHandler):
    """Serial loopback adapter. Only chat bodies cross the exec pipe to the host."""

    def log_message(self, *args):
        pass

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        if self.path != "/v1/chat/completions" or not 0 < length <= 2_000_000:
            self.send_error(400)
            return
        body = self.rfile.read(length)
        print("chat", base64.b64encode(body).decode("ascii"), flush=True)
        # The broker can return a stream of server-sent events or a JSON reply.
        kind = sys.stdin.readline().strip()
        if kind not in ("stream", "json"):
            self.send_error(503)
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream" if kind == "stream" else "application/json")
        self.end_headers()
        while True:
            line = sys.stdin.readline()
            if line == "\n":
                return
            if not line:
                raise EOFError("Broker disconnected")
            self.wfile.write(base64.b64decode(line.strip(), validate=True))


def main():
    os.umask(0o077)
    job = json.loads(sys.stdin.readline())
    with HTTPServer(("127.0.0.1", 0), Chat) as server:
        config = job["config"]
        provider, = config["models"]["providers"].values()
        provider["baseUrl"] = f"http://127.0.0.1:{server.server_port}/v1"
        path = Path("/tmp") / job["role"] / "openclaw.json"
        path.parent.mkdir(exist_ok=True)
        path.write_text(json.dumps(config))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        result = subprocess.run(
            ["openclaw", "agent", "--local", "--agent", "main", "--session-id", job["session"],
             "--thinking", "low", "--timeout", str(job["timeout"]), "--json", "-m", job["prompt"]],
            cwd="/sandbox/workspace", stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
            timeout=job["timeout"] + 20, stderr=subprocess.DEVNULL,
            env={"HOME": "/sandbox", "TMPDIR": "/tmp", "SQLITE_TMPDIR": "/tmp", "PATH": "/usr/local/bin:/usr/bin:/bin",
                 "OPENCLAW_STATE_DIR": str(path.parent), "OPENCLAW_CONFIG_PATH": str(path)},
        )
        server.shutdown()
        if result.returncode:
            raise SystemExit("OpenClaw exited without a result")
        output = json.loads(result.stdout)
        if job["role"] == "analyst":
            draft = "\n".join(item["text"] for item in output.get("payloads", []) if item.get("text"))
            checks = subprocess.check_output(
                ["python3", "-I", "/sandbox/checks.py"], input=draft.encode(), timeout=10)
            output["decisionChecks"] = json.loads(checks)
        print("result", base64.b64encode(json.dumps(output).encode()).decode("ascii"), flush=True)


if __name__ == "__main__":
    main()
