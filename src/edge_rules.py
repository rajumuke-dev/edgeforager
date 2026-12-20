"""User-defined edge definition, custom weights, and personal trading insight rules.

Different traders define edge differently (momentum, mean-reversion, spread-arb, catalyst-driven).
Stored strictly locally at ~/.edgeforager/edge_rules.json and NEVER shared with OpenShell A.
"""
from __future__ import annotations

import json
from dataclasses import dataclass, field, asdict
from pathlib import Path
from typing import Any

from .config import USER_HOME, ensure_dirs

EDGE_RULES_PATH = USER_HOME / "edge_rules.json"


@dataclass
class EdgeRules:
    """User-customizable edge philosophy and quantitative weights."""
    style: str = "balanced"  # "momentum" | "mean_reversion" | "catalyst" | "spread_arb" | "balanced"
    personal_thesis: str = (
        "Prefer setups where modeled net edge exceeds costs by at least 2x, "
        "avoid chasing 5-day highs without a verified catalyst, and respect OMS exposure limits."
    )
    # Weights (normalized automatically if user edits them)
    weight_edge: float = 0.45
    weight_cost_efficiency: float = 0.10
    weight_liquidity: float = 0.20
    weight_catalyst: float = 0.15
    weight_portfolio_fit: float = 0.10
    # User-tunable quantitative thresholds
    min_edge_bps: float = 5.0
    min_edge_to_cost_ratio: float = 1.5
    equity_cost_bps: float = 10.0
    futures_cost_bps: float = 5.0
    prefer_mean_reversion: bool = False
    require_catalyst_for_high_conviction: bool = False
    custom_watchlist_notes: dict[str, str] = field(default_factory=dict)

    def to_dict(self) -> dict[str, Any]:
        return asdict(self)

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> "EdgeRules":
        allowed = set(cls.__dataclass_fields__.keys())
        return cls(**{k: v for k, v in data.items() if k in allowed})


def load_edge_rules(path: Path = EDGE_RULES_PATH) -> EdgeRules:
    if not path.exists():
        return EdgeRules()
    return EdgeRules.from_dict(json.loads(path.read_text()))


def save_edge_rules(rules: EdgeRules, path: Path = EDGE_RULES_PATH) -> Path:
    ensure_dirs()
    path.write_text(json.dumps(rules.to_dict(), indent=2) + "\n")
    try:
        path.chmod(0o600)
    except OSError:
        pass
    return path
