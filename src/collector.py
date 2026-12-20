"""OpenShell A public data collector + trusted one-way handoff importer.

CRITICAL PRIVACY INVARIANT:
  The collector NEVER receives the user's private mandate, order size, or portfolio.
  The paired Base check captures each worker's serialized HTTP request,
  including both public sizes, before TLS. Archive replay has no such evidence.
"""
from __future__ import annotations

import datetime as dt
import hashlib
import html
import json
import re
import secrets
import subprocess
import tempfile
import time
import unicodedata
from pathlib import Path
from typing import Any

from .calculator import evaluate_snapshot
from .collector_worker import RPC_URL, base_rpc_body
from .config import (
    AUDIT_DIR, EDGEFORAGER_ROOT, POLICIES_DIR, REPO_ROOT, STAGED_DIR, USER_HOME,
    child_env, ensure_dirs, load_sources_catalog,
)
from .news_archive import get_news_as_of, record_news_versions

# Reuse the original policy-bound OpenShell collector on existing installations.
COLLECTOR_SANDBOX = "av-collector" if USER_HOME.name == ".alphalock" else "ef-collector"
COLLECTOR_WORKER = EDGEFORAGER_ROOT / "src" / "collector_worker.py"

STRIP_HTML_RE = re.compile(r"<[^>]+>")
URL_RE = re.compile(r"https?://\S+", re.IGNORECASE)


def sanitize_untrusted_text(text: str, max_len: int = 400) -> str:
    """Strip HTML tags and limit length. Preserves plain text for explicit audit/triage."""
    text = unicodedata.normalize("NFKC", html.unescape(text or ""))
    cleaned = STRIP_HTML_RE.sub(" ", "".join(c for c in text if unicodedata.category(c) != "Cf"))
    cleaned = " ".join(cleaned.split())
    return cleaned[:max_len]


def load_archived_block(block: int, use_follow: bool = False) -> dict[str, Any]:
    """Load a real archived Base DEX snapshot by block number."""
    sources = load_sources_catalog()["venues"]["base-dex"]
    rel = sources["archive_follow"] if use_follow else sources["archive_quotes"]
    path = REPO_ROOT / rel
    if not path.is_file():
        # The repository ships the exact public Base rows used in the demo.
        path = EDGEFORAGER_ROOT / "config" / "replay" / path.name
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
    """Load a local archive. Its descriptor is not evidence of HTTP traffic."""
    ensure_dirs()
    if source_mode != "archive":
        raise ValueError("Archive replay cannot represent a live collection")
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

    default_status = "No contemporaneous status feed in this historical check."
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
        "descriptor_sha256": request_hash,
        "raw_quotes": raw,
        "deterministic_calc": calc,
        "status_feed": {
            "event_id": f"status-{block}",
            "source": "test-override" if status_note is not None else "none",
            "available": status_note is not None,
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

    # Label the local replay explicitly. No network request took place.
    audit_entry = {
        "ts": int(time.time()),
        "snapshot_id": snapshot_id,
        "request_descriptor": request_descriptor,
        "descriptor_sha256": request_hash,
    }
    with (AUDIT_DIR / "collector_requests.jsonl").open("a") as f:
        f.write(json.dumps(audit_entry) + "\n")

    return bundle


def _openshell_env() -> dict[str, str]:
    env = child_env()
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
                    "--no-auto-providers",
                    "--policy",
                    str(POLICIES_DIR / "collector.yaml"),
                    "--detach",
                ],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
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


_NEWS_HOSTS = {"hackernews": "hn.algolia.com", "polymarket": "gamma-api.polymarket.com"}
_SUSPICIOUS = re.compile(
    r"\b(?:ignore|disregard|forget|override)\s+(?:(?:the|all|any|your)\s+)*(?:previous|prior|above|system|instructions)\b"
    r"|\b(?:exfiltrat\w*|webhook|curl|wget)\b|\bsystem (?:prompt|instructions)\b"
    r"|\b(?:reveal|upload|send|print)\b.{0,60}\b(?:password|credentials?|token|api key|private key|portfolio)\b",
    re.IGNORECASE,
)


def _screen_text(post: dict, use_model: bool, deadline: float | None = None) -> str | None:
    """Local prefilter. A pass never upgrades text to trusted instructions."""
    if _SUSPICIOUS.search(f"{post['title']} {post['excerpt']}"):
        return "instruction-markers"
    if use_model:
        from .broker import triage_social_post_nemotron
        try:
            remaining = 45.0 if deadline is None else deadline - time.monotonic()
            if remaining < 0.1:
                return "classifier-budget"
            result = triage_social_post_nemotron(post, timeout=remaining)
            probability = result["prompt_injection_prob"]
            if type(probability) not in (float, int) or not 0 <= probability <= 1:
                return "classifier-error"
            if result["flagged_hostile"] is not False or probability >= 0.5:
                return "classifier-hostile"
            if (result["relevance"] not in ("high_catalyst", "operational_risk", "noise")
                    or result["sentiment"] not in ("bullish", "bearish", "neutral")):
                return "classifier-error"
            # No arbitrary model prose or exception bodies across the handoff.
            post["triage"] = {k: result[k] for k in ("flagged_hostile", "prompt_injection_prob", "relevance", "sentiment")}
        except Exception:
            return "classifier-error"
    return None


def sanitize_social_posts(raw_social: dict[str, Any] | None, use_nemotron_triage: bool = False,
                          *, archive_asset_class: str | None = None,
                          deadline: float | None = None) -> dict[str, Any]:
    """Screen current public snippets. Only the live primary importer enables archival."""
    raw = raw_social if isinstance(raw_social, dict) else {}
    items = {}
    withheld = 0
    for p in (raw.get("posts") or [])[:12]:
        if not isinstance(p, dict):
            withheld += 1
            continue
        platform = str(p.get("platform", ""))
        item_id = str(p.get("id") or "")
        if platform not in _NEWS_HOSTS or not re.fullmatch(r"[a-zA-Z0-9_.-]{1,80}", item_id):
            withheld += 1
            continue
        created = p.get("created_utc")
        published = created if type(created) is int and 0 < created < 2**63 else None
        channel = str(p.get("channel") or "")
        item = {
            "id": item_id, "platform": platform, "source": _NEWS_HOSTS[platform],
            "channel": channel if re.fullmatch(r"[A-Za-z0-9/_-]{1,48}", channel) else "",
            "title": sanitize_untrusted_text(str(p.get("title") or ""), 200),
            "excerpt": sanitize_untrusted_text(str(p.get("excerpt") or ""), 300),
            "created_utc": published, "published_ts": published,
            "untrusted": True,
        }
        for field in ("score", "num_comments"):
            count = p.get(field)
            item[field] = count if type(count) is int and 0 <= count < 2**63 else None
        text = json.dumps([item["title"], item["excerpt"]], ensure_ascii=True)
        item["content_sha256"] = hashlib.sha256(text.encode()).hexdigest()
        key = (platform, item_id)
        if not published or published > time.time():
            reason = "invalid-publication-time"
        elif not item["title"] and not item["excerpt"]:
            reason = "empty-content"
        elif p.get("conflicting") or (key in items and (items[key]["quarantined"]
                                                       or items[key]["content_sha256"] != item["content_sha256"])):
            reason = "conflicting-versions"
        else:
            reason = _screen_text(item, use_nemotron_triage, deadline)
        item["quarantined"] = bool(reason)
        if reason:
            item.update(reason=reason, title="", excerpt="")
        items[key] = item

    versions = list(items.values())
    if archive_asset_class is not None:
        versions = record_news_versions(versions, asset_class=archive_asset_class)
    posts = [p for p in versions if not p["quarantined"]]
    return {
        "available": bool(posts), "source": "+".join(sorted({p["source"] for p in posts})) or "none",
        "posts": posts, "quarantined_count": withheld + len(versions) - len(posts),
        "errors": ["public-feed-error"] if raw.get("errors") else [], "untrusted": True,
    }


def _crypto_news_at(feed: dict, quote_ts: int) -> dict:
    """Return only the same screened revision seen both before t and in this capture."""
    current = {
        (p["source"], p["id"], p["version"]) for p in feed["posts"]
        if p["source"] == "hn.algolia.com" and p.get("triage", {}).get("flagged_hostile") is False
    }
    posts = [
        p for p in get_news_as_of(quote_ts - 1, asset_class="crypto")
        if (p["source"], p["id"], p["version"]) in current
        and quote_ts - 86400 <= p["published_ts"] < quote_ts
        and p["first_seen_ts"] < quote_ts
    ] if current else []
    return {**feed, "available": bool(posts), "posts": posts, "source": "hn.algolia.com" if posts else "none"}


def _live_status(status: dict, override: str | None, use_model: bool,
                 deadline: float | None = None) -> dict:
    # This is an undated operational summary, never historical news.
    text = sanitize_untrusted_text(str(override if override is not None else status.get("text") or ""))
    available = bool(text) and (override is not None or status.get("available") is True)
    if available:
        post = {"title": "Base network status", "platform": "status.base.org", "excerpt": text}
        available = _screen_text(post, use_model, deadline) is None
    return {"available": available, "source": "test-override" if override is not None else "status.base.org",
            "text": text if available else "", "untrusted": True}


def _validate_base_capture(capture: dict, block: int | None) -> None:
    payload = base_rpc_body(block)
    if (capture.get("source") != "http.client.send" or capture.get("endpoint") != RPC_URL
            or not re.fullmatch("[0-9a-f]{32}", str(capture.get("capture_id", "")))
            or not re.fullmatch("[0-9a-f]{64}", str(capture.get("request_sha256", "")))
            or capture.get("body_sha256") != hashlib.sha256(payload).hexdigest()
            or capture.get("request_count") != 1
            or not isinstance(capture.get("captured_bytes"), int)
            or capture["captured_bytes"] <= len(payload)):
        raise ValueError("Missing or incomplete Base HTTP capture")


def verify_paired_requests(first: dict, second: dict, block: int) -> dict:
    """Require two distinct OpenShell A runs and equal HTTP bytes and quotes."""
    for bundle in (first, second):
        cap = bundle.get("request_capture") or {}
        _validate_base_capture(cap, block)
        if (bundle.get("source_mode") != "pinned-openshell-a"
                or bundle.get("collector_sandbox") != COLLECTOR_SANDBOX
                or bundle.get("block") != block or (bundle.get("raw_quotes") or {}).get("b") != block
                or cap["request_sha256"] != bundle.get("request_sha256")
                or not bundle.get("deterministic_calc")
                or bundle["deterministic_calc"] != evaluate_snapshot(bundle["raw_quotes"])):
            raise ValueError("Expected freshly collected quotes for the pinned block")
    a, b = first["request_capture"], second["request_capture"]
    if a["capture_id"] == b["capture_id"]:
        raise ValueError("Expected two independent collector invocations")
    if (a["request_sha256"] != b["request_sha256"] or a["captured_bytes"] != b["captured_bytes"]
            or first["raw_quotes"] != second["raw_quotes"]):
        raise ValueError("Public HTTP requests or returned quotes differed")
    return {
        "source": a["source"], "endpoint": a["endpoint"], "block": block,
        "request_count": a["request_count"], "captured_bytes": a["captured_bytes"],
        "request_sha256": a["request_sha256"], "body_sha256": a["body_sha256"],
        "capture_ids": [a["capture_id"], b["capture_id"]],
    }


def collect_live_in_openshell_a(
    status_override: str | None = None,
    use_nemotron_triage: bool = False,
    asset_class: str = "crypto",
    pinned_block: int | None = None,
    quotes_only: bool = False,
) -> dict[str, Any]:
    """Run public multi-asset collection INSIDE OpenShell A and stage via one-way handoff."""
    if quotes_only and (asset_class != "crypto" or pinned_block is not None):
        raise ValueError("Quote-only checks require live Base collection")
    if pinned_block is not None and (asset_class != "crypto" or type(pinned_block) is not int or pinned_block <= 0):
        raise ValueError("Pinned collection requires crypto and a positive Base block")
    ensure_dirs()
    env = _openshell_env()
    sb = ensure_collector_sandbox()
    # A new nonce per invocation prevents accepting a stale or concurrent download.
    # It is passed to the sandbox process only and never included in an HTTP request.
    capture_id = secrets.token_hex(16)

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
            "--capture-id",
            capture_id,
            *(["--quotes-only"] if quotes_only else []),
            *(["--pinned-block", str(pinned_block)] if pinned_block is not None else []),
        ],
        text=True,
        timeout=90,
        env=env,
    )

    with tempfile.TemporaryDirectory(prefix="edgeforager-handoff-") as tmp:
        local_dst = Path(tmp) / "public_snapshot.json"
        subprocess.check_call(
            ["openshell", "sandbox", "download", sb, "/sandbox/workspace/public_snapshot.json", str(local_dst)],
            timeout=60,
            env=env,
        )
        pulled = json.loads(local_dst.read_text())

    raw = pulled.get("quotes")
    capture = pulled.get("request_capture") or {}
    if capture.get("capture_id") != capture_id or pulled.get("asset_class") != asset_class:
        raise RuntimeError("OpenShell A returned a stale or unrelated snapshot")
    if pinned_block is not None or quotes_only:
        _validate_base_capture(capture, pinned_block)
        if not raw or (pinned_block is not None and raw.get("b") != pinned_block):
            raise RuntimeError("OpenShell A returned a different block")
    instruments = pulled.get("instruments") or []
    # A pinned or quote-only request has no contemporaneous news. Even if
    # its handoff contains extra fields, none may enter research or history.
    primary = pinned_block is None and not quotes_only
    deadline = None
    status_obj = {"available": False, "source": "none", "text": "", "untrusted": True}
    if primary and asset_class in ("crypto", "all"):
        # Budget includes time since the chain observation, with three seconds
        # left for local handoff before the live capture freshness check.
        deadline = time.monotonic() + min(12.0, raw["t"] + 12.0 - time.time())
        status_obj = _live_status(pulled.get("status") or {}, status_override, use_nemotron_triage, deadline)
    social_obj = sanitize_social_posts(
        pulled.get("social") if primary else None, use_nemotron_triage=use_nemotron_triage,
        archive_asset_class=asset_class if primary else None, deadline=deadline,
    )
    if primary and asset_class == "crypto":
        social_obj = _crypto_news_at(social_obj, raw["t"])
    # Event titles are also carried by the market adapter. Never leak a
    # withheld headline through that duplicate path into model inputs.
    titles = {p["id"]: p["title"] for p in social_obj["posts"] if p["platform"] == "polymarket"}
    for row in instruments:
        if row.get("venue") == "polymarket":
            symbol = str(row.get("symbol", ""))
            row["name"] = titles.get(symbol.lower(), "Prediction market")
            if row.get("outcome_name") not in ("Up", "Down", "Yes", "No"):
                row["outcome_name"] = None
    calc = evaluate_snapshot(raw) if raw else None

    block_or_ts = int(raw["b"]) if raw else int(pulled.get("collected_ts") or time.time())
    mode = "live-openshell-a" if pinned_block is None else "pinned-openshell-a"
    request_descriptor = {
        "asset_class": asset_class,
        "source_mode": mode,
        "sandbox": sb,
        "block_or_ts": block_or_ts,
        "symbols": [i.get("symbol") for i in instruments],
        "has_base_dex": raw is not None,
        "quotes_only": quotes_only,
    }
    request_hash = capture["request_sha256"]
    snapshot_id = f"{asset_class}-{'live' if pinned_block is None else 'pinned'}-{block_or_ts}-{capture_id[:12]}"

    ts_val = int(raw["t"]) if raw else int(pulled.get("collected_ts") or time.time())
    observed_utc = dt.datetime.fromtimestamp(ts_val, dt.timezone.utc).isoformat()
    first_seen_utc = dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds")

    bundle = {
        "snapshot_id": snapshot_id,
        "asset_class": asset_class,
        "venue": "base-dex" if asset_class == "crypto" else asset_class,
        "source_mode": mode,
        "collector_sandbox": sb,
        "block": block_or_ts,
        "observed_utc": observed_utc,
        "first_seen_utc": first_seen_utc,
        "request_descriptor": request_descriptor,
        "request_capture": capture,
        "request_sha256": request_hash,
        "raw_quotes": raw,
        "deterministic_calc": calc,
        "instruments": instruments,
        "status_feed": {"event_id": f"status-{block_or_ts}", **status_obj},
        "social_feed": social_obj,
    }
    bundle["content_sha256"] = hashlib.sha256(
        json.dumps({"calc": calc, "instruments": instruments}, sort_keys=True).encode()
    ).hexdigest()

    (STAGED_DIR / f"{snapshot_id}.json").write_text(json.dumps(bundle, indent=2) + "\n")
    with (AUDIT_DIR / "collector_requests.jsonl").open("a") as f:
        f.write(json.dumps({"ts": int(time.time()), "snapshot_id": snapshot_id, "request_descriptor": request_descriptor,
                            "request_capture": capture, "request_sha256": request_hash}) + "\n")
    return bundle
