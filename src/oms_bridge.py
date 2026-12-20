"""Strictly local integration bridge for private Trading Records, Order Book, and OMS state.

All files stay under ~/.edgeforager/private_oms/ (0700/0600) and are ONLY staged read-only
into OpenShell B (/sandbox/inputs/private_oms.json). NEVER exposed to OpenShell A.
"""
from __future__ import annotations

import csv
import json
from pathlib import Path
from typing import Any

from .config import USER_HOME, ensure_dirs

OMS_DIR = USER_HOME / "private_oms"
TRADES_PATH = OMS_DIR / "trades.json"
POSITIONS_PATH = OMS_DIR / "oms_positions.json"
ORDERBOOK_PATH = OMS_DIR / "orderbook.json"


def _ensure_oms_dir() -> None:
    ensure_dirs()
    OMS_DIR.mkdir(mode=0o700, parents=True, exist_ok=True)


def import_trades_csv(csv_path: Path) -> dict[str, Any]:
    """Import a trader's historical fill/trade log (CSV: timestamp,symbol,side,qty,price,pnl_usd,setup)."""
    _ensure_oms_dir()
    rows: list[dict[str, Any]] = []
    with csv_path.open("r", newline="") as f:
        reader = csv.DictReader(f)
        for r in reader:
            rows.append({
                "timestamp": r.get("timestamp", ""),
                "symbol": str(r.get("symbol", "")).strip(),
                "side": str(r.get("side", "")).strip().upper(),
                "qty": float(r.get("qty") or 0.0),
                "price": float(r.get("price") or 0.0),
                "pnl_usd": float(r.get("pnl_usd") or 0.0),
                "setup": str(r.get("setup", "")).strip(),
            })
    TRADES_PATH.write_text(json.dumps(rows, indent=2) + "\n")
    TRADES_PATH.chmod(0o600)
    return summarize_trades(rows)


def import_oms_positions(json_path: Path) -> dict[str, Any]:
    """Import local OMS snapshot (positions, open_orders, daily_pnl_usd, restricted_symbols)."""
    _ensure_oms_dir()
    data = json.loads(json_path.read_text())
    POSITIONS_PATH.write_text(json.dumps(data, indent=2) + "\n")
    POSITIONS_PATH.chmod(0o600)
    return data


def import_orderbook(json_path: Path) -> dict[str, Any]:
    """Import local order book / depth snapshot (bids, asks, spread_bps per symbol)."""
    _ensure_oms_dir()
    data = json.loads(json_path.read_text())
    ORDERBOOK_PATH.write_text(json.dumps(data, indent=2) + "\n")
    ORDERBOOK_PATH.chmod(0o600)
    return data


def summarize_trades(trades: list[dict[str, Any]]) -> dict[str, Any]:
    if not trades:
        return {"count": 0, "win_rate": None, "total_pnl_usd": 0.0, "by_symbol": {}, "recent": []}
    wins = sum(1 for t in trades if float(t.get("pnl_usd", 0.0)) > 0)
    total_pnl = round(sum(float(t.get("pnl_usd", 0.0)) for t in trades), 2)
    by_sym: dict[str, dict[str, Any]] = {}
    for t in trades:
        sym = t.get("symbol", "UNKNOWN")
        s = by_sym.setdefault(sym, {"trades": 0, "wins": 0, "pnl_usd": 0.0})
        s["trades"] += 1
        if float(t.get("pnl_usd", 0.0)) > 0:
            s["wins"] += 1
        s["pnl_usd"] = round(s["pnl_usd"] + float(t.get("pnl_usd", 0.0)), 2)
    return {
        "count": len(trades),
        "win_rate": round(wins / len(trades), 3),
        "total_pnl_usd": total_pnl,
        "by_symbol": by_sym,
        "recent": trades[-5:],
    }


def load_oms_context() -> dict[str, Any]:
    """Build the sanitized, read-only private OMS + OrderBook + Trade Record bundle for OpenShell B."""
    trades = json.loads(TRADES_PATH.read_text()) if TRADES_PATH.exists() else []
    positions = json.loads(POSITIONS_PATH.read_text()) if POSITIONS_PATH.exists() else {}
    orderbook = json.loads(ORDERBOOK_PATH.read_text()) if ORDERBOOK_PATH.exists() else {}
    return {
        "connected": bool(trades or positions or orderbook),
        "trade_record": summarize_trades(trades),
        "oms_state": {
            "positions": positions.get("positions", {}),
            "open_orders": positions.get("open_orders", []),
            "daily_pnl_usd": positions.get("daily_pnl_usd", 0.0),
            "daily_loss_limit_usd": positions.get("daily_loss_limit_usd"),
            "restricted_symbols": positions.get("restricted_symbols", []),
        },
        "orderbook": orderbook,
    }
