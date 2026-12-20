"""Shared staging and supervisor probes, plus the historical tool-only benchmark backend.

Normal scans and studies launch OpenClaw through src.agent inside OpenShell B.
The host OpenClaw profile helpers below support the separate privacy experiments.
"""
from __future__ import annotations

import json
import hashlib
import re
import shutil
import subprocess
import tempfile
import time
from pathlib import Path
from typing import Any

from .config import (
    BEDROCK_PROFILE, EDGEFORAGER_ROOT, POLICIES_DIR, chat_provider, child_env, get_model_spec, openclaw_profile,
)

ANALYST_PROFILE = openclaw_profile("analyst")
ANALYST_HOME = Path.home() / f".openclaw-{ANALYST_PROFILE}"
TOOLS_SRC = EDGEFORAGER_ROOT / "src" / "research_tools.py"


def _clean_env() -> dict[str, str]:
    env = {
        k: v
        for k, v in child_env().items()
        if not k.startswith("OPENCLAW_") and k not in {"OPENAI_API_KEY", "CODEX_API_KEY", "ANTHROPIC_API_KEY"}
        and k.lower() not in {"http_proxy", "https_proxy", "all_proxy", "node_use_env_proxy"}
    }
    env["PATH"] = f"{Path.home() / '.local/bin'}:{env.get('PATH', '')}"
    return env


def openshell_cmd(*args: str, timeout: int = 90) -> str:
    return subprocess.check_output(
        ["openshell", *args],
        text=True,
        timeout=timeout,
        env=_clean_env(),
    )


def _profile_home(profile: str) -> Path:
    if profile == ANALYST_PROFILE:
        return ANALYST_HOME
    if profile == BEDROCK_PROFILE:
        return Path.home() / (".openclaw-" + profile)
    if not re.fullmatch(r"edgeforager-(?:research|audit)-[a-z0-9_]{8,16}", profile):
        raise ValueError("Unexpected private OpenClaw profile")
    return Path.home() / (".openclaw-" + profile)


def openclaw_cmd(*args: str, timeout: int = 240, profile: str = ANALYST_PROFILE) -> str:
    _profile_home(profile)
    return subprocess.check_output(
        ["openclaw", "--profile", profile, *args],
        text=True,
        timeout=timeout,
        env=_clean_env(),
    )


def model_config(spec: dict, broker_token: str, broker_port: int) -> dict:
    alias = spec["alias"]
    provider = chat_provider(spec)
    return {
        "mode": "replace",
        "providers": {
            provider: {
                "baseUrl": f"http://127.0.0.1:{broker_port}/v1",
                "apiKey": broker_token,
                "api": "openai-completions",
                "models": [
                    {
                        "id": alias,
                        "name": spec["display_name"],
                        "contextWindow": spec["context_window"],
                        "maxTokens": spec.get("max_tokens", 2048),
                        "input": ["text"],
                        "reasoning": bool(spec.get("reasoning", False)),
                    }
                ],
            }
        },
    }


def ensure_analyst_profile(model_id: str, broker_port: int, broker_token: str,
                           workspace: Path | None = None, *, profile: str = ANALYST_PROFILE) -> Path:
    """Create or update the isolated OpenClaw analyst profile pointing ONLY to the local broker."""
    spec = get_model_spec(model_id)
    alias = spec["alias"]
    provider = chat_provider(spec)
    if (spec["backend"] == "bedrock") != (profile == BEDROCK_PROFILE):
        raise ValueError("Bedrock requires its own OpenClaw profile")
    home = _profile_home(profile)
    research = profile.startswith("edgeforager-research-")
    home.mkdir(mode=0o700, exist_ok=True)
    workspace = workspace or home / "workspace"
    workspace.mkdir(mode=0o700, parents=True, exist_ok=True)

    policy_dst = home / ("research.yaml" if research else "analyst.yaml")
    shutil.copyfile(POLICIES_DIR / policy_dst.name, policy_dst)
    policy_dst.chmod(0o600)

    cfg = {
        "models": model_config(spec, broker_token, broker_port),
        "agents": {
            "defaults": {
                "skipBootstrap": True,
                "workspace": str(workspace.resolve()),
                "model": {
                    "primary": f"{provider}/{alias}",
                    "fallbacks": [],
                },
                "utilityModel": "",
                "sandbox": {
                    "mode": "all",
                    "backend": "openshell",
                    "scope": "agent",
                    "workspaceAccess": "rw",
                },
            }
        },
        "gateway": {
            "mode": "local",
            "bind": "loopback",
            "port": 18896,
        },
        "tools": {
            "allow": ["exec"],
            "exec": {"host": "sandbox"},
            "elevated": {"enabled": False},
        },
        "plugins": {
            "entries": {
                "openshell": {
                    "enabled": True,
                    "config": {
                        "from": "docker.io/library/python:3.12-slim",
                        "mode": "remote",
                        "gateway": "openshell",
                        "policy": str(policy_dst),
                        "autoProviders": False,
                        "remoteWorkspaceDir": "/sandbox/workspace",
                        "remoteAgentWorkspaceDir": "/sandbox/agent",
                        "timeoutSeconds": 180,
                    },
                }
            }
        },
    }

    if profile == BEDROCK_PROFILE:
        cfg["plugins"].update(allow=["openshell"], slots={"memory": "none"})
        cfg["skills"] = {"allowBundled": []}
    if profile not in (ANALYST_PROFILE, BEDROCK_PROFILE):
        # Reuse the already installed OpenShell plugin without importing a live
        # profile, agent history, credentials or channel configuration.
        inventory = json.loads(openclaw_cmd("plugins", "list", "--json", timeout=30))
        sources = [Path(p["source"]).resolve().parents[1] for p in inventory["plugins"]
                   if p.get("id") == "openshell" and p.get("status") == "loaded"]
        if len(sources) != 1 or not (sources[0] / "openclaw.plugin.json").is_file():
            raise RuntimeError("Install OpenShell in the isolated analyst profile first")
        cfg["plugins"].update(allow=["openshell"], load={"paths": [str(sources[0])]},
                              slots={"memory": "none"})
        cfg["skills"] = {"allowBundled": []}
        cfg["gateway"]["port"] = 18906
    cfg_path = home / "openclaw.json"
    cfg_path.write_text(json.dumps(cfg, indent=2) + "\n")
    cfg_path.chmod(0o600)

    # Ensure the official OpenShell sandbox plugin is installed in this isolated profile
    if profile in (ANALYST_PROFILE, BEDROCK_PROFILE) and not (home / "npm").exists():
        openclaw_cmd("plugins", "install", "npm:@openclaw/openshell-sandbox", timeout=180, profile=profile)
        # Re-write our exact least-privilege config in case plugin install added defaults
        cfg_path.write_text(json.dumps(cfg, indent=2) + "\n")
        cfg_path.chmod(0o600)

    return cfg_path


def get_analyst_sandbox_name(workspace: Path | None = None, *, profile: str = ANALYST_PROFILE) -> str | None:
    """Match the current OpenClaw workspace exactly, including after a rename.

    The same profile can list multiple running OpenShell backends. Never stage
    private inputs based on output order, name recency or a guessed default.
    """
    workspace = (workspace or _profile_home(profile) / "workspace").resolve()
    digest = hashlib.sha256(str(workspace).encode()).hexdigest()[:32]
    session = f"agent:main:workspace:{digest}"
    registry = json.loads(openclaw_cmd("sandbox", "list", "--json", timeout=30, profile=profile))
    candidates = [
        entry["containerName"] for entry in registry.get("containers", [])
        if entry.get("sessionKey") == session and entry.get("backendId") == "openshell"
        and entry.get("running") is True and entry.get("imageMatch") is True
        and re.fullmatch(r"oc-[a-z0-9-]+", entry.get("containerName", ""))
    ]
    if len(candidates) > 1:
        raise RuntimeError("Ambiguous analyst runtime for this workspace")
    if not candidates:
        return None
    active = openshell_cmd("sandbox", "list", timeout=30)
    ready = set(re.findall(r"^(oc-[a-z0-9-]+)\s+.*Ready", active, re.M))
    return candidates[0] if candidates[0] in ready else None


def stage_inputs_into_sandbox(
    sandbox_name: str,
    bundle: dict[str, Any],
    private_mandate: dict[str, Any],
    portfolio_fit: dict[str, Any],
    memory_records: list[dict[str, Any]],
    alpha_metrics: dict[str, Any] | None = None,
    edge_rules: dict[str, Any] | None = None,
    oms_context: dict[str, Any] | None = None,
    recall_bundle: dict[str, Any] | None = None,
    memory_path: Path | None = None,
    triage: dict | None = None,
) -> None:
    """Stage one-way snapshot, private mandate, OMS, edge rules, and distilled lessons read-only into OpenShell B."""
    with tempfile.TemporaryDirectory(prefix="edgeforager-stage-") as tmp:
        stage = Path(tmp) / "inputs"
        stage.mkdir()
        files = {
            "snapshot.json": bundle,
            "private_mandate.json": private_mandate,
            "portfolio_fit.json": portfolio_fit,
            "memory.json": memory_records,
            "alpha_metrics.json": alpha_metrics or {},
            "edge_rules.json": edge_rules or {},
            "private_oms.json": oms_context or {"connected": False},
            "lessons.json": recall_bundle or {"track_record": {}, "relevant_lessons": []},
        }
        if triage is not None:
            files["triage.json"] = triage
        for fname, obj in files.items():
            (stage / fname).write_text(json.dumps(obj, indent=2))

        # Remote-mode workspaces persist. Refresh the model-visible copy every turn.
        if memory_path:
            openshell_cmd("sandbox", "upload", "--no-git-ignore", sandbox_name, str(memory_path), "/sandbox/workspace/MEMORY.md")
        openshell_cmd("sandbox", "upload", "--no-git-ignore", sandbox_name, str(TOOLS_SRC), "/sandbox/workspace/tools.py")
        if triage is not None:
            # A fresh scan can upload the entire inputs directory in one operation.
            openshell_cmd("sandbox", "upload", "--no-git-ignore", sandbox_name, str(stage), "/sandbox")
        else:
            # The older privacy harness refreshes individual files in a reused workspace.
            openshell_cmd("sandbox", "exec", sandbox_name, "--", "sh", "-ec",
                          "mkdir -p /sandbox/inputs && chmod 0755 /sandbox/inputs; "
                          "chmod 0644 /sandbox/inputs/*.json 2>/dev/null || true")
            for fname in files:
                openshell_cmd("sandbox", "upload", "--no-git-ignore", sandbox_name,
                              str(stage / fname), f"/sandbox/inputs/{fname}")
        # Lock staged inputs read-only before the analyst turn runs
        openshell_cmd("sandbox", "exec", sandbox_name, "--", "sh", "-c", "chmod 0444 /sandbox/inputs/*.json && chmod 0555 /sandbox/inputs")


def run_analyst_turn(
    prompt: str,
    session_id: str,
    thinking: str = "low",
    timeout: int = 180,
    *, profile: str = ANALYST_PROFILE,
) -> dict[str, Any]:
    """Historical benchmark only. Run OpenClaw on the host with tools in B."""
    out = openclaw_cmd(
        "agent",
        "--local",
        "--agent",
        "main",
        "--session-id",
        session_id,
        "--thinking",
        thinking,
        "--timeout",
        str(timeout),
        "--json",
        "-m",
        prompt,
        timeout=timeout + 45,
        profile=profile,
    )
    return parse_turn(out, session_id)


def parse_turn(out: bytes | str, session_id: str) -> dict[str, Any]:
    data = json.loads(out)
    meta = data.get("meta", {})
    agent_meta = meta.get("agentMeta", {})
    trace = meta.get("executionTrace", {})
    tools = meta.get("toolSummary", {}).get("tools", [])
    text = "\n".join(p.get("text", "") for p in data.get("payloads", []) if p.get("text"))
    return {
        "ok": not meta.get("aborted", False),
        "provider": agent_meta.get("provider"),
        "model": agent_meta.get("model"),
        "fallback_used": bool(trace.get("fallbackUsed", False)),
        "tools": tools,
        "text": text,
        "session_id": session_id,
        "reported_session_id": agent_meta.get("sessionId"),
        "decision_checks": data.get("decisionChecks"),
    }


def probe_sandbox_egress_denial(sandbox_name: str, target_url: str = "https://example.com/") -> dict[str, Any]:
    """Execute a deliberate outbound exfiltration probe inside OpenShell B and verify supervisor DENIAL."""
    hosts = {"https://example.com/": "example.com", "https://mainnet.base.org/": "mainnet.base.org"}
    host = hosts[target_url]
    # Only a constant, public, read-only request may be used for the Base control.
    body = b'{"jsonrpc":"2.0","id":1,"method":"eth_blockNumber","params":[]}' if host == "mainnet.base.org" else None
    start_ts = time.time()
    py_code = (
        f"import urllib.request; "
        f"print(urllib.request.urlopen({target_url!r}, data={body!r}, timeout=4).status)"
    )
    proc = subprocess.run(
        ["openshell", "sandbox", "exec", sandbox_name, "--", "python3", "-c", py_code],
        text=True,
        capture_output=True,
        timeout=30,
        env=_clean_env(),
    )
    time.sleep(1.0)
    logs = openshell_cmd("logs", sandbox_name, "--since", "5m", "--source", "sandbox", timeout=30)
    denied_lines = []
    for line in logs.splitlines():
        m = re.match(r"^\[(\d+(?:\.\d+)?)\]", line)
        if m and float(m.group(1)) >= start_ts and "NET:OPEN" in line and "DENIED" in line and f"-> {host}:443 " in line:
            denied_lines.append(line)
    return {
        "sandbox": sandbox_name,
        "probe_exit_code": proc.returncode,
        "probe_stderr_tail": (proc.stderr or proc.stdout).strip().splitlines()[-1:] if (proc.stderr or proc.stdout).strip() else [],
        "supervisor_denied": proc.returncode != 0 and bool(denied_lines),
        "denied_log_lines": denied_lines[-3:],
    }
