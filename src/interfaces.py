"""Extensible plugin interfaces (Protocols) and local user-plugin loader for EdgeForager.

Allows traders and open-source contributors to add new market adapters, unstructured
feeds, custom quantitative edge scorers, OMS connectors, or notification channels
under ~/.edgeforager/plugins/ without modifying EdgeForager's core code.
"""
from __future__ import annotations

import importlib.util
from pathlib import Path
from typing import Any, Protocol, runtime_checkable

from .config import USER_HOME

PLUGINS_DIR = USER_HOME / "plugins"


@runtime_checkable
class MarketAdapter(Protocol):
    """Public market data adapter (runs ONLY inside OpenShell A, zero private state)."""
    name: str
    asset_class: str
    public_hosts: list[str]

    def fetch(self) -> tuple[list[dict[str, Any]], list[str]]:
        """Return (normalized_instruments, error_messages)."""
        ...


@runtime_checkable
class FeedAdapter(Protocol):
    """Public unstructured text/social/news feed adapter (runs ONLY inside OpenShell A)."""
    name: str
    public_hosts: list[str]

    def fetch(self, topic: str) -> tuple[list[dict[str, Any]], list[str]]:
        """Return (untrusted_posts, error_messages)."""
        ...


@runtime_checkable
class EdgeScorer(Protocol):
    """Custom quantitative edge scorer (runs deterministically on trusted host, outside LLM)."""
    name: str

    def score(
        self,
        bundle: dict[str, Any],
        portfolio_fit: dict[str, Any],
        portfolio: dict[str, Any],
        oms_context: dict[str, Any] | None = None,
    ) -> dict[str, Any]:
        """Return a dict conforming to the universal AlphaMetrics schema."""
        ...


@runtime_checkable
class OMSConnector(Protocol):
    """Strictly local private OMS / broker / orderbook connector (NEVER exposed to OpenShell A)."""
    name: str

    def load_context(self) -> dict[str, Any]:
        """Return sanitized positions, open_orders, trade_record, and orderbook dict."""
        ...


@runtime_checkable
class Notifier(Protocol):
    """Host-side delivery channel (strictly outside OpenShell B)."""
    name: str

    def send(self, card: dict[str, Any], scheduled_only: bool = True) -> dict[str, Any]:
        ...


def load_user_plugin_scorer(plugin_name: str, plugins_dir: Path = PLUGINS_DIR) -> EdgeScorer | None:
    """Dynamically load a user-defined EdgeScorer from ~/.edgeforager/plugins/<plugin_name>.py.

    The plugin module should define a `SCORER` object implementing `EdgeScorer` (with `.score(...)`).
    """
    path = plugins_dir / f"{plugin_name}.py"
    if not path.exists():
        return None
    spec = importlib.util.spec_from_file_location(f"edgeforager_user_plugin_{plugin_name}", path)
    if spec is None or spec.loader is None:
        return None
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    scorer = getattr(mod, "SCORER", None)
    if scorer is not None and isinstance(scorer, EdgeScorer):
        return scorer
    raise TypeError(f"Plugin {path} must export a 'SCORER' implementing EdgeScorer.score(...).")
