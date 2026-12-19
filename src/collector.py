"""OpenShell A public data collector + trusted one-way handoff importer.

CRITICAL PRIVACY INVARIANT:
  The collector NEVER receives the user's private mandate, order size, or portfolio.
  It always collects the exact same fixed public universe (both 0.07 and 0.70 WETH)
  and logs every request independently so two different private mandates can be
  proven to trigger identical public collection traffic.
"""
from __future__ import annotations

import datetime as dt
import hashlib
import json
import os
import re
import subprocess
import tempfile
import time
from pathlib import Path
from typing import Any

from .calculator import evaluate_snapshot
from .config import ALPHALOCK_ROOT, AUDIT_DIR, POLICIES_DIR, REPO_ROOT, STAGED_DIR, ensure_dirs, load_sources_catalog

COLLECTOR_SANDBOX = "av-collector"
COLLECTOR_WORKER = ALPHALOCK_ROOT / "src" / "collector_worker.py"

STRIP_HTML_RE = re.compile(r"<[^>]+>")
URL_RE = re.compile(r"https?://\S+", re.IGNORECASE)


def sanitize_untrusted_text(text: str, max_len: int = 400) -> str:
    """Strip HTML tags and limit length. Preserves plain text for explicit audit/triage."""
    cleaned = STRIP_HTML_RE.sub(" ", text or "")
    cleaned = " ".join(cleaned.split())
    return cleaned[:max_len]


def load_archived_block(block: int, use_follow: bool = False) -> dict[str, Any]:
    """Load a real archived Base DEX snapshot by block number."""
    sources = load_sources_catalog()["venues"]["base-dex"]
    rel = sources["archive_follow"] if use_follow else sources["archive_quotes"]
    path = REPO_ROOT / rel
    for line in path.read_text().splitlines():
        if not line:
            continue
        row = json.loads(line)
        if int(row["b"]) == int(block):
            return row
    raise KeyError(f"Block {block} not found in {rel}")


def collect_public_bundle(
    block: int = 66205625,
    status_note: str | None = None,
    source_mode: str = "archive",
    use_follow: bool = False,
) -> dict[str, Any]:
    """Run public collection for the fixed universe and perform the trusted one-way handoff."""
    ensure_dirs()
    sources = load_sources_catalog()["venues"]["base-dex"]

    # Fixed public request descriptor (independent of any private user mandate)
    request_descriptor = {
        "venue": "base-dex",
        "source_mode": source_mode,
        "block": int(block),
        "fixed_sizes_weth": sources["fixed_sizes_weth"],
        "pools": ["U1", "U5", "P1", "P5"],
        "status_feed": "status.base.org",
    }
    request_hash = hashlib.sha256(json.dumps(request_descriptor, sort_keys=True).encode()).hexdigest()

    raw = load_archived_block(block, use_follow=use_follow)
    calc = evaluate_snapshot(raw)

    observed_utc = dt.datetime.fromtimestamp(int(raw["t"]), dt.timezone.utc).isoformat()
    first_seen_utc = dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds")

    default_status = "Base mainnet operational. All systems normal (no active incidents)."
    raw_status = status_note if status_note is not None else default_status
    sanitized_status = sanitize_untrusted_text(raw_status)

    snapshot_id = f"base-dex-{block}-{request_hash[:8]}"
    bundle = {
        "snapshot_id": snapshot_id,
        "venue": "base-dex",
        "source_mode": source_mode,
        "block": int(raw["b"]),
        "observed_utc": observed_utc,
        "first_seen_utc": first_seen_utc,
        "request_descriptor": request_descriptor,
        "request_sha256": request_hash,
        "raw_quotes": raw,
        "deterministic_calc": calc,
        "status_feed": {
            "event_id": f"status-{block}",
            "source": "status.base.org",
            "text": sanitized_status,
            "untrusted": True,
        },
    }
    bundle["content_sha256"] = hashlib.sha256(
        json.dumps(bundle["deterministic_calc"], sort_keys=True).encode()
    ).hexdigest()

    # Stage immutable one-way handoff bundle on trusted host
    out_path = STAGED_DIR / f"{snapshot_id}.json"
    out_path.write_text(json.dumps(bundle, indent=2) + "\n")

    # Independent collector audit log (proves identical requests across private mandates)
    audit_entry = {
        "ts": int(time.time()),
        "snapshot_id": snapshot_id,
        "request_descriptor": request_descriptor,
        "request_sha256": request_hash,
    }
    with (AUDIT_DIR / "collector_requests.jsonl").open("a") as f:
        f.write(json.dumps(audit_entry) + "\n")

    return bundle


def _openshell_env() -> dict[str, str]:
    env = dict(os.environ)
    env["PATH"] = f"{Path.home() / '.local/bin'}:{env.get('PATH', '')}"
    return env


def ensure_collector_sandbox() -> str:
    """Create or reuse OpenShell A (public collector) with policies/collector.yaml enforced."""
    env = _openshell_env()
    listing = subprocess.check_output(["openshell", "sandbox", "list"], text=True, timeout=30, env=env)
    if not re.search(rf"^{COLLECTOR_SANDBOX}\s+.*Ready", listing, re.M):
        if re.search(rf"^{COLLECTOR_SANDBOX}\s+", listing, re.M):
            subprocess.check_call(["openshell", "sandbox", "start", COLLECTOR_SANDBOX], timeout=90, env=env)
        else:
            subprocess.check_call(
                [
                    "openshell",
                    "sandbox",
                    "create",
                    "--name",
                    COLLECTOR_SANDBOX,
                    "--from",
                    "docker.io/library/python:3.12-slim",
                    "--policy",
                    str(POLICIES_DIR / "collector.yaml"),
                    "--",
                    "true",
                ],
                stdin=subprocess.DEVNULL,
                timeout=180,
                env=env,
            )
    else:
        subprocess.check_call(
            ["openshell", "policy", "set", COLLECTOR_SANDBOX, "--policy", str(POLICIES_DIR / "collector.yaml"), "--wait"],
            timeout=60,
            env=env,
        )
    return COLLECTOR_SANDBOX


def sanitize_social_posts(raw_social: dict[str, Any] | None, use_nemotron_triage: bool = False) -> dict[str, Any]:
    """Sanitize untrusted Reddit/X posts during one-way handoff and optionally triage with Nemotron Decision 8B."""
    if not raw_social:
        return {"available": False, "source": "none", "posts": [], "errors": []}
    triage_fn = None
    if use_nemotron_triage:
        from .broker import triage_social_post_nemotron
        triage_fn = triage_social_post_nemotron

    cleaned_posts = []
    for p in raw_social.get("posts", [])[:12]:
        item = {
            "id": sanitize_untrusted_text(str(p.get("id", "")), 80),
            "platform": sanitize_untrusted_text(str(p.get("platform", "reddit")), 32),
            "channel": sanitize_untrusted_text(str(p.get("channel", "")), 48),
            "title": sanitize_untrusted_text(str(p.get("title", "")), 200),
            "excerpt": sanitize_untrusted_text(str(p.get("excerpt", "")), 300),
            "score": int(p.get("score", 0)),
            "num_comments": int(p.get("num_comments", 0)),
            "untrusted": True,
        }
        item["content_sha256"] = hashlib.sha256(
            (item["title"] + "|" + item["excerpt"]).encode("utf-8")
        ).hexdigest()[:16]
        if triage_fn is not None:
            try:
                item["triage"] = triage_fn(item)
            except Exception as exc:
                item["triage"] = {"error": str(exc)}
        cleaned_posts.append(item)

    return {
        "available": bool(raw_social.get("available")) and len(cleaned_posts) > 0,
        "source": raw_social.get("source", "www.reddit.com"),
        "posts": cleaned_posts,
        "errors": raw_social.get("errors", []),
        "untrusted": True,
    }


def collect_live_in_openshell_a(
    status_override: str | None = None,
    use_nemotron_triage: bool = False,
    asset_class: str = "crypto",
) -> dict[str, Any]:
    """Run public multi-asset collection INSIDE OpenShell A and stage via one-way handoff."""
    ensure_dirs()
    env = _openshell_env()
    sb = ensure_collector_sandbox()

    subprocess.check_call(
        ["openshell", "sandbox", "upload", "--no-git-ignore", sb, str(COLLECTOR_WORKER), "/sandbox/workspace/collector_worker.py"],
        timeout=60,
        env=env,
    )
    subprocess.check_output(
        [
            "openshell",
            "sandbox",
            "exec",
            sb,
            "--",
            "python3",
            "/sandbox/workspace/collector_worker.py",
            "/sandbox/workspace/public_snapshot.json",
            "--asset-class",
            asset_class,
        ],
        text=True,
        timeout=90,
        env=env,
    )

    with tempfile.TemporaryDirectory(prefix="av-handoff-") as tmp:
        local_dst = Path(tmp) / "public_snapshot.json"
        subprocess.check_call(
            ["openshell", "sandbox", "download", sb, "/sandbox/workspace/public_snapshot.json", str(local_dst)],
            timeout=60,
            env=env,
        )
        pulled = json.loads(local_dst.read_text())

    raw = pulled.get("quotes")
    instruments = pulled.get("instruments") or []
    status_obj = pulled.get("status") or {"available": True, "source": "none", "text": "No incidents."}
    social_obj = sanitize_social_posts(pulled.get("social"), use_nemotron_triage=use_nemotron_triage)
    calc = evaluate_snapshot(raw) if raw else None

    block_or_ts = int(raw["b"]) if raw else int(pulled.get("collected_ts") or time.time())
    request_descriptor = {
        "asset_class": asset_class,
        "source_mode": "live-openshell-a",
        "sandbox": sb,
        "block_or_ts": block_or_ts,
        "symbols": [i.get("symbol") for i in instruments],
        "has_base_dex": raw is not None,
    }
    request_hash = hashlib.sha256(json.dumps(request_descriptor, sort_keys=True).encode()).hexdigest()
    snapshot_id = f"{asset_class}-live-{block_or_ts}-{request_hash[:8]}"

    ts_val = int(raw["t"]) if raw else int(pulled.get("collected_ts") or time.time())
    observed_utc = dt.datetime.fromtimestamp(ts_val, dt.timezone.utc).isoformat()
    first_seen_utc = dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds")
    raw_status = status_override if status_override is not None else status_obj.get("text", "")

    bundle = {
        "snapshot_id": snapshot_id,
        "asset_class": asset_class,
        "venue": "base-dex" if asset_class == "crypto" else asset_class,
        "source_mode": "live-openshell-a",
        "collector_sandbox": sb,
        "block": block_or_ts,
        "observed_utc": observed_utc,
        "first_seen_utc": first_seen_utc,
        "request_descriptor": request_descriptor,
        "request_sha256": request_hash,
        "raw_quotes": raw,
        "deterministic_calc": calc,
        "instruments": instruments,
        "status_feed": {
            "event_id": f"status-{block_or_ts}",
            "source": status_obj.get("source", "public"),
            "available": bool(status_obj.get("available", False)),
            "text": sanitize_untrusted_text(raw_status),
            "untrusted": True,
        },
        "social_feed": social_obj,
    }
    bundle["content_sha256"] = hashlib.sha256(
        json.dumps({"calc": calc, "instruments": instruments}, sort_keys=True).encode()
    ).hexdigest()

    (STAGED_DIR / f"{snapshot_id}.json").write_text(json.dumps(bundle, indent=2) + "\n")
    with (AUDIT_DIR / "collector_requests.jsonl").open("a") as f:
        f.write(json.dumps({"ts": int(time.time()), "snapshot_id": snapshot_id, "request_descriptor": request_descriptor, "request_sha256": request_hash}) + "\n")
    return bundle
