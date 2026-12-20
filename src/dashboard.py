"""Local-only, zero-external-asset dashboard for EdgeForager (127.0.0.1:18895).

Strict CSP: no external scripts, fonts, images, or telemetry ever leave the Spark.
"""
from __future__ import annotations

import hashlib
import html
import json
import time
from collections import Counter, deque
from collections.abc import Iterator
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

from .config import AUDIT_DIR, CARDS_DIR, PROFILE_PATH, list_models, load_profile, model_status
from .edge_rules import load_edge_rules
from .memory_engine import LIVE_SOURCE, compute_track_record, is_production_strategy, load_lessons, utc_seconds
from .oms_bridge import load_oms_context
from .resources import dashboard_activity, read_resources

DEFAULT_DASHBOARD_PORT = 18895
ASSETS = Path(__file__).with_name("assets")
MO_IMAGE = ASSETS / "mo.png"
MO_SVG = (ASSETS / "mo.svg").read_text(encoding="utf-8")


def _audit_rows(path: Path) -> Iterator[dict[str, Any]]:
    """An audit writer can still be appending the last record during a refresh."""
    try:
        with path.open("rb") as stream:
            for line in stream:
                try:
                    row = json.loads(line)
                except ValueError:
                    continue
                if isinstance(row, dict):
                    yield row
    except FileNotFoundError:
        return


def _load_recent_jsonl(path: Path, limit: int = 12) -> list[dict[str, Any]]:
    return list(reversed(deque(_audit_rows(path), maxlen=limit)))


_DEX_BLOCKS = {
    "costs": "The price gap did not cover costs",
    "funding": "Funding check failed",
    "portfolio": "Outside portfolio limits",
    "edge-rules": "Below your minimum trading requirements",
    "score": "Score too low",
    "model": "The model did not flag it for review",
    "validator": "Review failed validation",
    "missing-recheck": "No fresh quote to confirm the price",
    "recheck-costs": "The price gap disappeared after costs on recheck",
    "recheck-limits": "Fresh quote failed the limits check",
    "delivery": "Alert delivery unconfirmed",
}
_DEX_DELIVERY = {
    "disabled": "External alerts turned off",
    "duplicate": "Duplicate alert suppressed",
    "cooldown": "Too soon after a previous alert",
    "stale-quote": "Quote expired before sending",
    "invalid-config": "Check alert settings",
    "failed": "Alert delivery failed",
    "pending": "Alert delivery pending",
}


def _render_resources() -> str:
    """Show a point-in-time host reading, plus last scanner peak when available."""
    sample = read_resources()
    if not sample["supported"]:
        return '<section class="panel"><h2>Local resources</h2>Monitoring unavailable on this host.</section>'
    def units(value, divisor=1, suffix="°C"):
        return f"{value / divisor:.1f}{suffix}" if type(value) in (int, float) else "Unavailable"
    limit = sample["limits"]
    values = {
        "Available memory": units(sample["memory_available_bytes"], 1024**3, " GiB"),
        "Memory reserve": units(sample["memory_floor_bytes"], 1024**3, " GiB"),
        "GPU": units(sample["gpu_temperature_c"]),
        "Hottest thermal zone": units(sample["thermal_temperature_c"]),
    }
    last = ""
    try:
        previous = json.loads((AUDIT_DIR / "watch_soak.json").read_text()).get("resources") or {}
        if previous.get("tripped"):
            last = "Last scan stopped by resource guard. " + str(previous.get("reason", ""))
        elif previous.get("samples"):
            last = ("Last scan · Peak GPU " + units(previous["peak_gpu_c"])
                    + " · Lowest available memory " + units(previous["min_available_bytes"], 1024**3, " GiB"))
    except (OSError, ValueError, AttributeError, KeyError, TypeError):
        pass
    cells = "".join(f"<div><dt>{label}</dt><dd>{value}</dd></div>" for label, value in values.items())
    detail = sample["reason"] or " · ".join(sample["warnings"])
    return (f'<section class="panel"><h2>Local resources · At page load</h2><dl class="dex-counts">{cells}</dl>'
            f'<div>Application stop limits · GPU {limit["gpu_c"]}°C · Thermal zone {limit["thermal_c"]}°C</div>'
            f'<div class="muted">{html.escape(last)}</div><div class="flag">{html.escape(detail)}</div></section>')


def _render_auto_swarm(path: Path, *, now: float | None = None) -> str:
    """Read only the scheduler summary. Never load agent text or follow a report path."""
    now = time.time() if now is None else now
    try:
        row = json.loads(path.read_text())
    except FileNotFoundError:
        return ""
    except (OSError, ValueError, RecursionError):
        row = None
    if not isinstance(row, dict):
        row = {}

    def stamp(ts: float) -> str:
        return datetime.fromtimestamp(ts, timezone.utc).strftime("%d %b %Y, %H:%M UTC")

    checked = utc_seconds(row.get("checked_utc"))
    state = row.get("status")
    reason = row.get("reason")
    if not checked or not 0 < checked <= now:
        state, reason = "unknown", "No valid check time is available."
        updated = ""
    else:
        updated = f'Last check · {stamp(checked)}'
        if now - checked > 900:
            state, reason = "stale", "No update for over 15 minutes. Current activity is unknown."
        elif state not in ("running", "waiting", "completed", "failed", "paused"):
            state, reason = "unknown", "The latest check could not be read."
    if not isinstance(reason, str) or not reason.isprintable() or len(reason) > 240:
        reason = ""
    last = utc_seconds(row.get("last_success_utc"))
    summary = "No completed study recorded."
    if last and 0 < last <= now:
        summary = f"Last completed study · {stamp(last)}"
        count = row.get("last_proposals")
        if type(count) is int and 0 <= count < 1_000_000:
            summary += f" · {count:,} proposal" + ("" if count == 1 else "s")
    badge = {"running": "badge ok", "completed": "badge ok", "failed": "badge rej",
             "stale": "badge rej"}.get(state, "score")
    return (f'<section class="panel dex"><div class="card-head"><h2>Automatic research swarm</h2>'
            f'<span class="{badge}">{state.capitalize()}</span><span class="muted">{updated}</span></div>'
            f'<div>{html.escape(reason)}</div><div class="metrics">{summary}</div></section>')


def _render_dex_alerts(path: Path, *, now: float | None = None) -> str:
    """Show only aggregate statistics and fixed labels, never raw card or delivery data."""
    now = time.time() if now is None else now
    metrics = {
        "scans": "Scans", "net_positive": "Positive after costs", "score_pass": "Passed score",
        "validated_review": "Validated reviews", "confirmed": "Confirmed on recheck", "sent": "Alerts sent",
    }
    counts: Counter[str] = Counter()
    reasons: Counter[str] = Counter()
    latest = None
    for row in _audit_rows(path):
        stamp = utc_seconds(row.get("created_utc"))
        stage = row.get("stage")
        if stamp is None or stamp > now or not isinstance(stage, str) or not stage:
            continue
        if latest is None or stamp > latest:
            latest = stamp
        if stamp < now - 86400:
            continue
        counts["scans"] += 1
        counts.update(key for key in metrics if key != "scans" and row.get(key) is True)
        if row.get("net_positive") is True and row.get("rechecked") is True:
            counts["positive_rechecked"] += 1
            counts["positive_again"] += row.get("recheck_positive") is True
        if row.get("recheck_error"):
            counts["recheck_errors"] += 1
        if stage != "sent":
            reason = _DEX_BLOCKS.get(stage, "Other reason")
            if stage == "delivery":
                reason = _DEX_DELIVERY.get(str(row.get("delivery")), reason)
            reasons[reason] += 1

    last = ""
    if latest is not None:
        when = datetime.fromtimestamp(latest, timezone.utc).strftime("%d %b %Y, %H:%M UTC")
        last = f'<span class="muted">Last recorded scan · {html.escape(when)}</span>'
    body = '<div class="muted">No scans recorded in the last 24 hours.</div>'
    if counts["scans"]:
        cells = "".join(
            f"<div><dt>{html.escape(label)}</dt><dd>{counts[key]:,}</dd></div>"
            for key, label in metrics.items()
        )
        body = f'<dl class="dex-counts">{cells}</dl>'
        if counts["net_positive"]:
            body += (f'<div class="metrics">Positive first quotes with a follow-up · '
                     f'{counts["positive_rechecked"]:,} of {counts["net_positive"]:,} · '
                     f'Positive again · {counts["positive_again"]:,}</div>')
        if counts["recheck_errors"]:
            body += f'<div class="metrics">Follow-up requests that failed · {counts["recheck_errors"]:,}</div>'
        if reasons:
            items = " · ".join(f"{html.escape(reason)} ({n:,})" for reason, n in reasons.most_common(3))
            body += f'<div class="metrics"><strong>Why scans didn’t trigger alerts</strong> · {items}</div>'
    return (f'<section class="panel dex"><div class="card-head"><h2>Base WETH/USDC alerts · Last 24 hours</h2>'
            f'{last}</div>{body}</section>')


def _load_cards(limit: int = 20) -> list[dict[str, Any]]:
    if not CARDS_DIR.exists():
        return []
    files = sorted(CARDS_DIR.glob("*.json"), key=lambda p: p.stat().st_mtime, reverse=True)[:limit]
    return [json.loads(f.read_text()) for f in files]


def _revision() -> str:
    """Detect new cards and completed DEX rechecks without rereading the ledger on every poll."""
    def modified(path: Path) -> int:
        try:
            return path.stat().st_mtime_ns
        except FileNotFoundError:
            return 0

    return "-".join(str(modified(path)) for path in (
        CARDS_DIR, AUDIT_DIR / "dex_alerts.jsonl", AUDIT_DIR / "auto_swarm.json",
    ))


def _latest_live(cards: list[dict[str, Any]]) -> dict[str, Any] | None:
    latest = None
    latest_ts = 0.0
    now = time.time()
    for card in cards:
        if card.get("source_mode") != LIVE_SOURCE or not is_production_strategy(card.get("strategy_id")):
            continue
        ts = utc_seconds(card.get("created_utc"))
        if ts and latest_ts < ts <= now:
            latest, latest_ts = card, ts
    return latest


def _mo_result(cards: list[dict[str, Any]]) -> tuple[str, str]:
    """Return a fixed message and an opaque token only for a validated lead."""
    latest = _latest_live(cards)
    if latest is None:
        note = ("I’ll bring my findings here after your first live scan." if not cards
                else "I couldn’t find a live scan among these cards.")
        return note, ""

    when = datetime.fromtimestamp(utc_seconds(latest["created_utc"]), timezone.utc).strftime("%d %b %Y, %H:%M UTC")
    note = "I couldn’t verify the evidence in this scan."
    lead = ""
    if latest.get("rejected_by_validator") is False and latest.get("validator_flags") == []:
        verdict = latest.get("verdict")
        if verdict == "REVIEW":
            card_id = latest.get("card_id")
            dex = (latest.get("authoritative_numbers") or {}).get("mode") == "base-dex"
            if dex and not any(row.get("card_id") == card_id and row.get("confirmed") is True
                               for row in _audit_rows(AUDIT_DIR / "dex_alerts.jsonl")):
                note = "I haven’t confirmed this lead on a second quote."
            else:
                note = "I found a lead worth a closer look."
                if card_id:
                    lead = hashlib.sha256(card_id.encode()).hexdigest()[:16]
        elif verdict == "REJECT":
            note = "I checked this lead and ruled it out."
        elif verdict == "EXPIRED":
            note = "This lead expired before I could confirm it."
    return f"{note} <span>Last live card · {when}</span>", lead


def render_dashboard_html() -> str:
    profile = load_profile().to_dict() if PROFILE_PATH.exists() else {}
    revision = _revision()
    cards = _load_cards()
    report, lead = _mo_result(cards)
    collector_logs = _load_recent_jsonl(AUDIT_DIR / "collector_requests.jsonl", limit=8)
    proof_path = AUDIT_DIR / "m2_proof.json"
    m2_proof = json.loads(proof_path.read_text()) if proof_path.exists() else None
    models = list_models()
    edge_rules = load_edge_rules().to_dict()
    oms_ctx = load_oms_context()
    track = compute_track_record()
    lessons = load_lessons()

    def esc(v: Any) -> str:
        return html.escape(str(v))

    # Unified ranked findings: sort all cards by alpha_score & expected_edge_bps
    ranked_cards = sorted(
        cards,
        key=lambda c: (
            float((c.get("alpha_metrics") or {}).get("alpha_score", -1.0)),
            float((c.get("alpha_metrics") or {}).get("expected_edge_bps", -9999.0)),
        ),
        reverse=True,
    )

    findings_html = []
    for idx, c in enumerate(ranked_cards, start=1):
        nums = c.get("authoritative_numbers", {})
        am = c.get("alpha_metrics") or {}
        ac = c.get("asset_class", "crypto")
        verdict = c.get("verdict", "UNKNOWN")
        badge_cls = "ok" if verdict == "REVIEW" else "rej"
        flags = "".join(f"<div class='flag'>Validator: {esc(f)}</div>" for f in c.get("validator_flags", []))
        review = c.get("validator_review")
        review_html = (f"<p><strong>OpenClaw validator</strong> · {esc(review.get('reason'))}</p>"
                       if review else "")
        if am:
            score_badge = f"<span class='score'>{float(am.get('alpha_score', 0.0)):.1f}/100 · {esc(am.get('conviction_tier', ''))}</span>"
            title_str = esc(am.get("instrument") or c.get("snapshot_id"))
            metrics_str = (
                f"Class: <code>{esc(ac)}</code> · "
                f"Net Edge: <code>{float(am.get('expected_edge_bps', 0.0)):+.2f} bps</code> "
                f"(cost <code>{float(am.get('modeled_cost_bps', 0.0)):.2f} bps</code>, "
                f"<code>{float(am.get('edge_to_cost_ratio', 0.0)):.2f}x</code>) · "
                f"Est PnL: <code>${float(am.get('expected_pnl_usd', 0.0)):+.2f}</code> · "
                f"Model: <code>{esc(c.get('runtime', {}).get('model_id'))}</code>"
            )
        elif nums.get("mode") == "multi-asset":
            score_badge = "<span class='score muted'>UNSCORED</span>"
            top = nums.get("top_mover") or {}
            title_str = f"{esc(ac)} · {esc(top.get('symbol', c.get('snapshot_id')))}"
            metrics_str = (
                f"Instruments: <code>{esc(nums.get('instrument_count'))}</code> · "
                f"Top mover: <code>{esc(top.get('symbol', 'n/a'))} ({esc(top.get('price'))} / {float(top.get('change_pct') or 0.0):+.2f}%)</code> · "
                f"Model: <code>{esc(c.get('runtime', {}).get('model_id'))}</code>"
            )
        else:
            score_badge = "<span class='score muted'>UNSCORED</span>"
            route = nums.get("route", {})
            title_str = f"WETH/USDC ({esc(route.get('buy_pool'))} → {esc(route.get('sell_pool'))})"
            metrics_str = (
                f"Size: <code>{esc(nums.get('matched_size_weth'))} WETH</code> · "
                f"Net: <code>{nums.get('net_usdc', 0.0):+.4f} USDC</code> · "
                f"Model: <code>{esc(c.get('runtime', {}).get('model_id'))}</code>"
            )
        findings_html.append(f"""
        <div class="card">
          <div class="card-head">
            <span class="rank">#{idx}</span>
            {score_badge}
            <span class="badge {badge_cls}">{esc(verdict)}</span>
            <strong>{title_str}</strong>
            <span class="muted">{esc(c.get('strategy_id'))} · {esc(c.get('observed_utc'))}</span>
          </div>
          <div class="metrics">{metrics_str}</div>
          <p>{esc(c.get('analyst_summary'))}</p>
          <p class="obj"><strong>Strongest objection:</strong> {esc(c.get('strongest_objection'))}</p>
          {review_html}
          {flags}
        </div>
        """)

    models_rows = "".join(
        f"<tr><td><code>{esc(m['id'])}</code></td><td>{esc(m['role'])}</td><td>{esc(m['display_name'])}</td>"
        f"<td>{model_status(m)}</td></tr>"
        for m in models
    )

    col_rows = "".join(
        f"<tr><td><code>{esc(r.get('snapshot_id'))}</code></td><td><code>{esc(r['request_sha256'][:16] if r.get('request_capture') else 'no capture')}</code></td>"
        f"<td>{esc(r.get('request_descriptor', {}).get('source_mode'))}</td></tr>"
        for r in collector_logs
    )

    lessons_html = "".join(
        f"<li><strong>[{esc(l.get('asset_class'))} · {esc(l.get('outcome_class'))}]</strong> "
        f"{esc(l.get('instrument'))}: {esc(l.get('lesson'))}</li>"
        for l in lessons[-6:][::-1]
    )

    proof_html = (
        f"<pre>{esc(json.dumps(m2_proof, indent=2))}</pre>"
        if m2_proof
        else "<p class='muted'>Run <code>edgeforager verify --suite m2</code> to generate the live security proof report.</p>"
    )

    return f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>EdgeForager · Private market research</title>
<script src="/mo.js" defer></script>
<link rel="icon" href="/mo.png" type="image/png">
<style>
  body {{ font-family: system-ui, -apple-system, sans-serif; background: #0b0f14; color: #e6edf3; margin: 0; padding: 24px; line-height: 1.5; }}
  h1, h2 {{ margin: 0 0 12px 0; }}
  .wrap {{ max-width: 1080px; margin: 0 auto; }}
  .banner {{ display: flex; align-items: center; gap: 18px; background: radial-gradient(circle at 8% 50%, #302654, transparent 30%), #111923; border: 1px solid #303454; border-radius: 14px; padding: 20px; margin-bottom: 20px; }}
  .banner h1 {{ margin: 0; font-size: 32px; letter-spacing: -1px; }}
  .banner p {{ margin: 3px 0; overflow-wrap: anywhere; }}
  .banner [hidden] {{ display: none; }}
  #report span {{ display: block; color: #a6b6c9; font-size: 13px; }}
  .banner strong, .banner a {{ color: #77e2cc; }}
  .banner a {{ display: inline-block; margin-top: 4px; font-size: 14px; }}
  .grid {{ display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 16px; margin-bottom: 20px; }}
  .panel {{ background: #111923; border: 1px solid #243244; border-radius: 10px; padding: 16px; overflow-x: auto; }}
  .dex {{ margin-bottom: 20px; }}
  .dex h2, .dex .metrics {{ margin: 0; }}
  .dex-counts {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(140px, 1fr)); gap: 8px; margin: 10px 0; }}
  .dex-counts dt {{ font-size: 13px; color: #9fb3c8; }}
  .dex-counts dd {{ margin: 0; color: #79c0ff; font-size: 21px; font-weight: 600; }}
  .card {{ background: #111923; border: 1px solid #243244; border-radius: 10px; padding: 14px 16px; margin-bottom: 12px; }}
  .card-head {{ display: flex; align-items: center; gap: 10px; margin-bottom: 6px; flex-wrap: wrap; }}
  .rank {{ font-weight: 700; color: #58a6ff; font-family: ui-monospace, monospace; font-size: 13px; }}
  .score {{ background: #1a2636; border: 1px solid #2f435c; color: #79c0ff; padding: 2px 8px; border-radius: 6px; font-weight: 700; font-size: 12px; font-family: ui-monospace, monospace; }}
  .badge {{ padding: 2px 8px; border-radius: 6px; font-weight: 700; font-size: 12px; }}
  .badge.ok {{ background: #123b26; color: #56d364; }}
  .badge.rej {{ background: #3d161a; color: #ff7b72; }}
  .metrics {{ font-size: 13px; color: #9fb3c8; margin-bottom: 8px; }}
  .obj {{ color: #d2a8ff; font-size: 13px; margin: 6px 0 0 0; }}
  .flag {{ color: #ffa657; font-size: 12px; margin-top: 6px; }}
  .muted {{ color: #8b949e; font-size: 13px; }}
  table {{ width: 100%; border-collapse: collapse; font-size: 13px; }}
  th, td {{ text-align: left; padding: 6px 8px; border-bottom: 1px solid #1f2b3a; }}
  pre {{ background: #0d131a; padding: 12px; border-radius: 8px; overflow-x: auto; font-size: 12px; }}
  code {{ font-family: ui-monospace, SFMono-Regular, monospace; }}
  @media (max-width: 760px) {{
    body {{ padding: 12px; overflow-wrap: anywhere; }}
    .grid {{ grid-template-columns: minmax(0, 1fr); }}
    .banner {{ padding: 14px; gap: 10px; align-items: flex-start; }}
    #mo {{ width: 32%; height: auto; }}
    .banner h1 {{ font-size: clamp(20px, 6.2vw, 24px); }}
    h2 {{ font-size: 19px; }}
  }}
</style>
</head>
<body>
<div class="wrap">
  <header class="banner" data-revision="{revision}">
    {MO_SVG}
    <div>
      <h1>EdgeForager</h1>
      <p role="status"><strong>Mo</strong> · <span id="activity" hidden></span><span id="report" data-lead="{lead}">{report}</span></p>
      <a href="#findings">View research cards ({len(cards)}) ↓</a>
    </div>
  </header>
  <main>
  {_render_dex_alerts(AUDIT_DIR / "dex_alerts.jsonl")}
  {_render_auto_swarm(AUDIT_DIR / "auto_swarm.json")}
  {_render_resources()}
  <div class="grid">
    <div class="panel">
      <h2>Local Model Catalog</h2>
      <p class="muted">Chat model · <code>{esc(profile.get('active_chat_model', 'unset'))}</code><br>Decision specialist · <code>{esc(profile.get('active_decision_model', 'unset'))}</code></p>
      <table><tr><th>ID</th><th>Role</th><th>Model</th><th>Status</th></tr>{models_rows}</table>
    </div>
    <div class="panel">
      <h2>Collector HTTP request audit (OpenShell A)</h2>
      <table><tr><th>Snapshot</th><th>Request SHA</th><th>Mode</th></tr>{col_rows}</table>
    </div>
  </div>
  <div class="grid">
    <div class="panel">
      <h2>User Edge Rules & Private OMS</h2>
      <p class="muted">Style: <code>{esc(edge_rules.get('style'))}</code> · Min Edge: <code>{esc(edge_rules.get('min_edge_bps'))} bps</code> · Min Ratio: <code>{esc(edge_rules.get('min_edge_to_cost_ratio'))}x</code></p>
      <p style="font-size:13px;">{esc(edge_rules.get('personal_thesis'))}</p>
      <p class="muted">OMS Connected: <code>{esc(oms_ctx.get('connected'))}</code> · Historical Trades: <code>{esc(oms_ctx.get('trade_record', {}).get('count', 0))}</code> (Win rate: <code>{esc(oms_ctx.get('trade_record', {}).get('win_rate'))}</code>) · Restricted: <code>{esc(', '.join(oms_ctx.get('oms_state', {}).get('restricted_symbols', [])) or 'none')}</code></p>
    </div>
    <div class="panel">
      <h2>OpenClaw Learning Memory (Settled Outcomes)</h2>
      <p class="muted">Settled: <code>{esc(track.get('total_settled'))}</code> · Hits: <code>{esc(track.get('hits'))}</code> · False Positives: <code>{esc(track.get('false_positives'))}</code> · Mean Err: <code>{float(track.get('avg_prediction_error_bps', 0.0)):+.2f} bps</code></p>
      <ul style="margin:6px 0 0 18px;padding:0;font-size:13px;">{lessons_html or '<li class="muted">No verified mistakes recorded yet.</li>'}</ul>
    </div>
  </div>
  <h2 id="findings">Ranked Research Findings ({len(ranked_cards)})</h2>
  {''.join(findings_html) or '<p class="muted">No findings yet. Run <code>./edgeforager run --live</code>.</p>'}
  <div class="panel" style="margin-top:20px;">
    <h2>Security & Isolation Proof (OpenShell A + B + Nemotron Decision 8B + Validator)</h2>
    {proof_html}
  </div>
  </main>
</div>
</body>
</html>"""


def serve_dashboard(port: int = DEFAULT_DASHBOARD_PORT) -> None:
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args: Any) -> None:
            pass

        def do_GET(self) -> None:
            if self.path == "/mo.png":
                body = MO_IMAGE.read_bytes()
                content_type = "image/png"
            elif self.path == "/mo.js":
                body = (ASSETS / "mo.js").read_bytes()
                content_type = "text/javascript; charset=utf-8"
            elif self.path == "/mo.json":
                body = json.dumps({**dashboard_activity(), "revision": _revision()}).encode()
                content_type = "application/json"
            elif self.path in ("/", "/index.html"):
                body = render_dashboard_html().encode("utf-8")
                content_type = "text/html; charset=utf-8"
            else:
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "private, max-age=3600" if content_type == "image/png" else "no-store")
            self.send_header("X-Content-Type-Options", "nosniff")
            self.send_header("Content-Security-Policy", "default-src 'none'; script-src 'self'; connect-src 'self'; img-src 'self'; style-src 'unsafe-inline'; frame-ancestors 'none'")
            self.end_headers()
            self.wfile.write(body)

    server = ThreadingHTTPServer(("127.0.0.1", port), Handler)
    print(f"EdgeForager local dashboard listening on http://127.0.0.1:{port}/ (Ctrl-C to stop)")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
