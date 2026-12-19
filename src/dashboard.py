"""Local-only, zero-external-asset dashboard for EdgeLock (127.0.0.1:18895).

Strict CSP: no external scripts, fonts, images, or telemetry ever leave the Spark.
"""
from __future__ import annotations

import html
import json
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

from .config import AUDIT_DIR, CARDS_DIR, PROFILE_PATH, list_models, load_profile
from .edge_rules import load_edge_rules
from .memory_engine import compute_track_record, load_lessons
from .oms_bridge import load_oms_context

DEFAULT_DASHBOARD_PORT = 18895


def _load_recent_jsonl(path: Path, limit: int = 12) -> list[dict[str, Any]]:
    if not path.exists():
        return []
    lines = [l for l in path.read_text().splitlines() if l.strip()]
    return [json.loads(l) for l in lines[-limit:]][::-1]


def _load_cards(limit: int = 20) -> list[dict[str, Any]]:
    if not CARDS_DIR.exists():
        return []
    files = sorted(CARDS_DIR.glob("*.json"), key=lambda p: p.stat().st_mtime, reverse=True)[:limit]
    return [json.loads(f.read_text()) for f in files]


def render_dashboard_html() -> str:
    profile = load_profile().to_dict() if PROFILE_PATH.exists() else {}
    cards = _load_cards()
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

    scored_cards = [c for c in cards if c.get("alpha_metrics")]
    scored_cards.sort(
        key=lambda c: (c["alpha_metrics"].get("alpha_score", 0.0), c["alpha_metrics"].get("expected_edge_bps", -9999.0)),
        reverse=True,
    )
    lb_rows = "".join(
        f"<tr><td><strong>{float(c['alpha_metrics'].get('alpha_score', 0.0)):.1f}</strong></td>"
        f"<td><code>{esc(c['alpha_metrics'].get('conviction_tier', ''))}</code></td>"
        f"<td>{esc(c.get('verdict', ''))}</td>"
        f"<td>{esc(c['alpha_metrics'].get('asset_class', ''))}</td>"
        f"<td><code>{float(c['alpha_metrics'].get('expected_edge_bps', 0.0)):+.2f} bps</code></td>"
        f"<td><code>${float(c['alpha_metrics'].get('expected_pnl_usd', 0.0)):+.2f}</code></td>"
        f"<td>{esc(c['alpha_metrics'].get('instrument', ''))}</td></tr>"
        for c in scored_cards[:10]
    )

    cards_html = []
    for c in cards:
        nums = c.get("authoritative_numbers", {})
        am = c.get("alpha_metrics") or {}
        ac = c.get("asset_class", "crypto")
        verdict = c.get("verdict", "UNKNOWN")
        badge_cls = "ok" if verdict == "REVIEW" else "rej"
        flags = "".join(f"<div class='flag'>Validator: {esc(f)}</div>" for f in c.get("validator_flags", []))
        if am:
            metrics_str = (
                f"Alpha Score: <strong>{float(am.get('alpha_score', 0.0)):.1f}/100 ({esc(am.get('conviction_tier', ''))})</strong> · "
                f"Net Edge: <code>{float(am.get('expected_edge_bps', 0.0)):+.2f} bps</code> "
                f"(cost <code>{float(am.get('modeled_cost_bps', 0.0)):.2f} bps</code>, "
                f"<code>{float(am.get('edge_to_cost_ratio', 0.0)):.2f}x</code>) · "
                f"Est PnL: <code>${float(am.get('expected_pnl_usd', 0.0)):+.2f}</code> · "
                f"Model: <code>{esc(c.get('runtime', {}).get('model_id'))}</code>"
            )
        elif nums.get("mode") == "multi-asset":
            top = nums.get("top_mover") or {}
            metrics_str = (
                f"Asset class: <code>{esc(ac)}</code> · "
                f"Instruments: <code>{esc(nums.get('instrument_count'))}</code> · "
                f"Top mover: <code>{esc(top.get('symbol', 'n/a'))} ({esc(top.get('price'))} / {float(top.get('change_pct') or 0.0):+.2f}%)</code> · "
                f"Model: <code>{esc(c.get('runtime', {}).get('model_id'))}</code>"
            )
        else:
            route = nums.get("route", {})
            metrics_str = (
                f"Route: <code>{esc(route.get('buy_pool'))} → {esc(route.get('sell_pool'))}</code> · "
                f"Size: <code>{esc(nums.get('matched_size_weth'))} WETH</code> · "
                f"Net: <code>{nums.get('net_usdc', 0.0):+.4f} USDC</code> · "
                f"Model: <code>{esc(c.get('runtime', {}).get('model_id'))}</code>"
            )
        cards_html.append(f"""
        <div class="card">
          <div class="card-head">
            <span class="badge {badge_cls}">{esc(verdict)}</span>
            <strong>{esc(ac)} · {esc(c.get('snapshot_id'))}</strong>
            <span class="muted">{esc(c.get('strategy_id'))} · {esc(c.get('observed_utc'))}</span>
          </div>
          <div class="metrics">{metrics_str}</div>
          <p>{esc(c.get('analyst_summary'))}</p>
          <p class="obj"><strong>Strongest objection:</strong> {esc(c.get('strongest_objection'))}</p>
          {flags}
        </div>
        """)

    models_rows = "".join(
        f"<tr><td><code>{esc(m['id'])}</code></td><td>{esc(m['role'])}</td><td>{esc(m['display_name'])}</td>"
        f"<td>{'READY' if m['installed'] else 'MISSING'}</td></tr>"
        for m in models
    )

    col_rows = "".join(
        f"<tr><td><code>{esc(r.get('snapshot_id'))}</code></td><td><code>{esc(r.get('request_sha256', '')[:16])}</code></td>"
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
        else "<p class='muted'>Run <code>./edgelock verify-m2</code> to generate the live security proof report.</p>"
    )

    return f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>EdgeLock · Private Local Research</title>
<style>
  body {{ font-family: system-ui, -apple-system, sans-serif; background: #0b0f14; color: #e6edf3; margin: 0; padding: 24px; line-height: 1.5; }}
  h1, h2 {{ margin: 0 0 12px 0; }}
  .wrap {{ max-width: 1080px; margin: 0 auto; }}
  .banner {{ background: #111923; border: 1px solid #243244; border-radius: 10px; padding: 16px 20px; margin-bottom: 20px; }}
  .grid {{ display: grid; grid-template-columns: 1fr 1fr; gap: 16px; margin-bottom: 20px; }}
  .panel {{ background: #111923; border: 1px solid #243244; border-radius: 10px; padding: 16px; }}
  .card {{ background: #111923; border: 1px solid #243244; border-radius: 10px; padding: 14px 16px; margin-bottom: 12px; }}
  .card-head {{ display: flex; align-items: center; gap: 10px; margin-bottom: 6px; }}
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
</style>
</head>
<body>
<div class="wrap">
  <div class="banner">
    <h1>EdgeLock · Private Research Dashboard</h1>
    <div class="muted">100% Local on DGX Spark · Strict CSP (zero external scripts/fonts/telemetry) · Active chat model: <code>{esc(profile.get('active_chat_model', 'unset'))}</code> · Decision specialist: <code>{esc(profile.get('active_decision_model', 'unset'))}</code></div>
  </div>
  <div class="grid">
    <div class="panel">
      <h2>Local Model Catalog</h2>
      <table><tr><th>ID</th><th>Role</th><th>Model</th><th>Status</th></tr>{models_rows}</table>
    </div>
    <div class="panel">
      <h2>Independent Collector Audit (OpenShell A)</h2>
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
      <ul style="margin:6px 0 0 18px;padding:0;font-size:13px;">{lessons_html or '<li class="muted">No settled mistake lessons yet. Run <code>./edgelock settle</code>.</li>'}</ul>
    </div>
  </div>
  <div class="panel" style="margin-bottom:20px;">
    <h2>Cross-Asset Alpha Leaderboard (Consistent Edge Quantification)</h2>
    <table><tr><th>Score</th><th>Tier</th><th>Verdict</th><th>Class</th><th>Net Edge</th><th>Est PnL</th><th>Instrument</th></tr>{lb_rows or '<tr><td colspan="7" class="muted">No quantified cards yet.</td></tr>'}</table>
  </div>
  <h2>Local Research Cards ({len(cards)})</h2>
  {''.join(cards_html) or '<p class="muted">No cards yet. Run <code>./edgelock run</code>.</p>'}
  <div class="panel" style="margin-top:20px;">
    <h2>Security & Isolation Proof (OpenShell A + B + Nemotron Decision 8B + Validator)</h2>
    {proof_html}
  </div>
</div>
</body>
</html>"""


def serve_dashboard(port: int = DEFAULT_DASHBOARD_PORT) -> None:
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args: Any) -> None:
            pass

        def do_GET(self) -> None:
            if self.path not in ("/", "/index.html"):
                self.send_error(404)
                return
            body = render_dashboard_html().encode("utf-8")
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "no-store")
            self.send_header("X-Content-Type-Options", "nosniff")
            self.send_header("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'")
            self.end_headers()
            self.wfile.write(body)

    server = ThreadingHTTPServer(("127.0.0.1", port), Handler)
    print(f"EdgeLock local dashboard listening on http://127.0.0.1:{port}/ (Ctrl-C to stop)")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
