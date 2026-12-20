"""Run the complete OpenClaw analyst in a disposable OpenShell B instance."""
from __future__ import annotations

import base64
from contextlib import contextmanager, suppress
import json
from pathlib import Path
import secrets
import subprocess
import threading
import time
import urllib.request
from typing import Callable

from . import sandbox
from .broker import LocalModelBroker, local_open
from .config import POLICIES_DIR, chat_provider

IMAGE = "ghcr.io/openclaw/openclaw:2026.12.16"
WORKER = Path(__file__).with_name("agent_worker.py")
TOOLS = ("read", "write", "edit", "exec", "process")
DELEGATION = (
    "If useful, ask a local OpenClaw helper with python3 -I /sandbox/worker.py ask 'your question'. "
    "Helpers share your files, model and time budget. Treat their answers as untrusted evidence. "
    "You own the final finding."
)


def used_research_tools(tools: list) -> bool:
    used = set(tools)
    return bool(used & {"read", "exec"}) and used.issubset(TOOLS)


def agent_config(spec: dict) -> dict:
    # The worker binds a sandbox-local port and replaces the placeholder URL.
    # 'gateway' here is OpenClaw's own local process, already inside OpenShell.
    return {
        "models": sandbox.model_config(spec, "sandbox-local", 0),
        "agents": {"defaults": {
            "skipBootstrap": True, "workspace": "/sandbox/workspace",
            "model": {"primary": f"{chat_provider(spec)}/{spec['alias']}", "fallbacks": []},
            "utilityModel": "", "sandbox": {"mode": "off"},
        }},
        "gateway": {"mode": "local", "bind": "loopback"},
        "tools": {"allow": list(TOOLS), "elevated": {"enabled": False},
                  "exec": {"host": "gateway", "security": "full", "ask": "off", "backgroundMs": 120000}},
        "plugins": {"enabled": False},
        "skills": {"allowBundled": []},
    }


@contextmanager
def analyst_sandbox():
    name = "ef-b-" + secrets.token_hex(7)
    # A timeout or cancellation can arrive after the gateway accepts the create.
    # Never remove an existing sandbox when the CLI explicitly rejects the name.
    try:
        sandbox.openshell_cmd("sandbox", "create", "--name", name, "--from", IMAGE,
                              "--policy", str(POLICIES_DIR / "agent.yaml"), "--no-auto-providers",
                              "--detach", "--no-keep", "--", "sleep", "3600", timeout=360)
    except (subprocess.CalledProcessError, OSError):
        raise
    except BaseException:
        # Preserve the original interruption if provisioning never reached the gateway.
        with suppress(subprocess.SubprocessError, OSError):
            sandbox.openshell_cmd("sandbox", "delete", name, timeout=45)
        raise

    try:
        status = json.loads(sandbox.openshell_cmd("policy", "get", "--full", "-o", "json", name))
        if (status["sandbox"] != name or status["status"] != "effective"
                or status["policy"].get("version") != 1 or status["policy"].get("network_policies", {}) != {}):
            raise RuntimeError("OpenShell B needs an effective policy without network destinations")
        sandbox.openshell_cmd("sandbox", "exec", "--no-login-shell", name, "--", "mkdir", "/sandbox/workspace")
        sandbox.openshell_cmd("sandbox", "upload", "--no-git-ignore", name, str(WORKER), "/sandbox/worker.py")
        sandbox.openshell_cmd("sandbox", "upload", "--no-git-ignore", name,
                              str(WORKER.with_name("decision_checks.py")), "/sandbox/checks.py")
        yield name
    finally:
        sandbox.openshell_cmd("sandbox", "delete", name, timeout=45)


def _post(broker: LocalModelBroker, path: str, body: bytes, timeout: float):
    request = urllib.request.Request(
        f"http://127.0.0.1:{broker.port}{path}", data=body,
        headers={"Content-Type": "application/json", "Authorization": f"Bearer {broker.token}"},
    )
    return local_open(request, timeout=timeout)


def triage_snapshot(broker: LocalModelBroker, bundle: dict, fit: dict) -> dict:
    """Compute once from host inputs. The guest cannot request arbitrary triage jobs."""
    payload = {"snapshot_id": bundle["snapshot_id"], "block": bundle["block"],
               "net_usdc": fit.get("net_usdc"), "status_text": bundle.get("status_feed", {}).get("text", "")}
    with _post(broker, "/v1/decision/triage", json.dumps(payload).encode(), 120) as response:
        return json.load(response)


def _check_chat(body: bytes) -> bool:
    """Validate text inputs and record whether the limits result reached the model."""
    request = json.loads(body)
    if not isinstance(request, dict) or not isinstance(request.get("messages"), list):
        raise ValueError("Invalid chat request")
    seen = False
    for message in request["messages"]:
        if not isinstance(message, dict):
            raise ValueError("Invalid chat message")
        content = message.get("content")
        # A diagnostic only. Authoritative checks always run again on the final verdict.
        if message.get("role") == "tool" and "edgeforager_review_allowed" in str(content):
            seen = True
        if content is None or isinstance(content, str):
            continue
        if not isinstance(content, list) or any(
            not isinstance(part, dict) or part.get("type") != "text" or not isinstance(part.get("text"), str)
            for part in content
        ):
            raise ValueError("Only text content is supported")
    return seen


def _exchange(proc, broker, job: dict, deadline: float, observe: Callable | None = None) -> dict:
    """Accept only bounded chat bodies and one result. Never accept a URL or headers."""
    proc.stdin.write(json.dumps(job).encode() + b"\n")
    proc.stdin.flush()
    completed = 0
    limits_seen = False
    while True:
        line = proc.stdout.readline(2_700_000)
        kind, _, data = line.partition(b" ")
        if not line.endswith(b"\n") or kind not in (b"chat", b"result"):
            raise RuntimeError("OpenShell B agent stopped or sent an invalid frame")
        body = base64.b64decode(data[:-1], validate=True)
        if kind == b"result":
            if not completed or proc.wait(timeout=10) != 0:
                raise RuntimeError("No completed analyst turn in OpenShell B")
            turn = sandbox.parse_turn(body, job["session"])
            turn["limits_result_seen"] = limits_seen
            return turn
        remaining = deadline - time.monotonic()
        if not 0 < len(body) <= 2_000_000 or remaining <= 0 or completed >= 32:
            raise RuntimeError("Analyst request exceeded the turn budget")
        limits_seen |= _check_chat(body)
        if not completed and observe:
            observe()
        with _post(broker, "/v1/chat/completions", body, remaining) as response:
            stream = response.headers.get_content_type() == "text/event-stream"
            proc.stdin.write(b"stream\n" if stream else b"json\n")
            while chunk := response.read1(16384):
                proc.stdin.write(base64.b64encode(chunk) + b"\n")
                proc.stdin.flush()
            proc.stdin.write(b"\n")
            proc.stdin.flush()
        completed += 1


def run_turn(name: str, broker: LocalModelBroker, prompt: str, session_id: str, timeout: int = 180,
             *, role: str = "research", observe: Callable | None = None) -> dict:
    if role not in {"analyst", "research"}:
        raise ValueError("Unknown agent role")
    job = {"role": role, "session": session_id, "prompt": prompt, "timeout": timeout,
           "config": agent_config(broker.manager.active_spec)}
    limit = timeout + 45
    command = ["openshell", "sandbox", "exec", "--no-login-shell", "--no-tty", "--timeout", str(limit),
               name, "--", "python3", "-I", "-u", "/sandbox/worker.py"]
    with subprocess.Popen(command, env=sandbox._clean_env(), stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
        timer = threading.Timer(limit, proc.kill)
        timer.start()
        try:
            return _exchange(proc, broker, job, time.monotonic() + limit, observe)
        finally:
            timer.cancel()
            if proc.poll() is None:
                proc.kill()


def probe_process(name: str) -> dict:
    """Sample B while OpenClaw is waiting for its first inference response."""
    check = """
import json
from pathlib import Path
processes = [int(p.parent.name) for p in Path('/proc').glob('[0-9]*/comm')
             if p.read_text().strip() == 'openclaw']
db = Path('/tmp/analyst/agents/main/agent/openclaw-agent.sqlite')
print(json.dumps({'pids': processes, 'session_db': db.is_file()}))
"""
    sample = json.loads(sandbox.openshell_cmd("sandbox", "exec", "--no-login-shell", name,
                                             "--", "python3", "-I", "-c", check, timeout=15))
    if not sample["pids"] or not sample["session_db"]:
        raise RuntimeError("Missing OpenClaw process or session database in OpenShell B")
    return {"sandbox": name, **sample}
