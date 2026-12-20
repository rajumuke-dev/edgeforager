"""Configuration, user profile, portfolio, and pluggable model registry for EdgeForager."""
from __future__ import annotations

import json
import os
from dataclasses import dataclass, field, asdict
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parents[2]
EDGEFORAGER_ROOT = Path(__file__).resolve().parents[1]
CONFIG_DIR = EDGEFORAGER_ROOT / "config"
POLICIES_DIR = EDGEFORAGER_ROOT / "policies"

LOCAL_PROVIDER = "edgeforager-local"


def data_home() -> Path:
    """Use one data directory for both CLI names. Never copy a private profile."""
    override = os.environ.get("EDGEFORAGER_HOME") or os.environ.get("ALPHALOCK_HOME")
    if override:
        return Path(override).expanduser()
    current, legacy = Path.home() / ".edgeforager", Path.home() / ".alphalock"
    if not (current / "profile.json").exists() and (legacy / "profile.json").is_file():
        return legacy
    return legacy if legacy.is_dir() and not current.exists() else current


def openclaw_profile(role: str) -> str:
    """Reuse a dedicated OpenClaw profile on upgrade."""
    current, legacy = f"edgeforager-{role}", f"alphalock-{role}"
    home = Path.home()
    if (home / f".openclaw-{legacy}").is_dir() and not (home / f".openclaw-{current}").exists():
        return legacy
    return current


USER_HOME = data_home()
PROFILE_PATH = USER_HOME / "profile.json"
STATE_DIR = USER_HOME / "state"
STAGED_DIR = STATE_DIR / "staged"
CARDS_DIR = STATE_DIR / "cards"
MEMORY_DIR = STATE_DIR / "memory"
AUDIT_DIR = STATE_DIR / "audit"


def load_model_catalog() -> dict[str, Any]:
    return json.loads((CONFIG_DIR / "models.json").read_text())


def load_sources_catalog() -> dict[str, Any]:
    return json.loads((CONFIG_DIR / "sources.json").read_text())


def expand_path(p: str) -> Path:
    return Path(p).expanduser().resolve()


def list_models(role: str | None = None) -> list[dict[str, Any]]:
    """List registered local models and whether their weights exist on disk."""
    catalog = load_model_catalog()
    out = []
    for model_id, spec in catalog["models"].items():
        if role and spec.get("role") != role:
            continue
        weight_path = expand_path(spec["model_path"])
        out.append({
            "id": model_id,
            "role": spec["role"],
            "backend": spec["backend"],
            "display_name": spec["display_name"],
            "alias": spec["alias"],
            "model_path": str(weight_path),
            "installed": weight_path.exists(),
            "notes": spec.get("notes", ""),
        })
    return out


def get_model_spec(model_id: str) -> dict[str, Any]:
    catalog = load_model_catalog()
    if model_id not in catalog["models"]:
        available = ", ".join(sorted(catalog["models"].keys()))
        raise KeyError(f"Unknown model '{model_id}'. Available: {available}")
    spec = dict(catalog["models"][model_id])
    spec["id"] = model_id
    spec["resolved_path"] = str(expand_path(spec["model_path"]))
    spec["installed"] = expand_path(spec["model_path"]).exists()
    spec["llama_server_bin"] = str(expand_path(catalog["llama_server_bin"]))
    return spec


@dataclass
class PortfolioProfile:
    """Strictly local user portfolio/sizing context. NEVER shared with OpenShell A.

    Works across any asset class: stocks, commodities/oil/energy futures, prediction markets, or crypto.
    """
    base_currency: str = "USD"
    capital_usd: float = 25000.0
    max_position_usd: float = 2500.0
    min_move_pct_for_review: float = 1.5
    order_size_weth: float | None = 0.07
    min_net_edge_usd: float = 0.01
    holdings: dict[str, float] = field(default_factory=lambda: {"NVDA": 10.0, "CL=F": 1.0, "USDC": 5000.0})
    notes: str = ""


@dataclass
class NotificationConfig:
    """Delivery preferences. Strict local-only by default; OpenClaw channels are opt-in on host."""
    mode: str = "local"  # "local" | "openclaw-channel"
    channel: str = ""    # e.g. "telegram" | "whatsapp" (configured via OpenClaw on host)
    target: str = ""     # recipient/chat id when mode == "openclaw-channel"
    scheduled_only: bool = True  # reminder only; False opts in to a public-facts opportunity summary
    account: str = "default"
    openclaw_profile: str | None = None  # None = channel default, "" = main OpenClaw
    min_score: float = 70.0
    cooldown_seconds: int = 3600
    max_age_seconds: int = 1200


@dataclass
class UserProfile:
    """Private user configuration stored locally under ~/.edgeforager/profile.json."""
    owner_name: str = "trader"
    interests: list[str] = field(default_factory=lambda: ["commodities", "stocks", "prediction-markets", "crypto"])
    venues: list[str] = field(default_factory=lambda: ["futures-energy", "equities-public", "polymarket", "base-dex"])
    research_mandate: str = (
        "Scan my selected markets for high-conviction moves, catalysts, or pricing dislocations "
        "that fit my portfolio risk limits. Reject weak noise and cite exact public numbers."
    )
    active_chat_model: str = "inkling-2-mini"
    active_decision_model: str = "nemotron-3.5-decision-8b"
    use_decision_model: bool = True
    portfolio: PortfolioProfile = field(default_factory=PortfolioProfile)
    notifications: NotificationConfig = field(default_factory=NotificationConfig)

    def to_dict(self) -> dict[str, Any]:
        return asdict(self)

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> "UserProfile":
        p_raw = data.get("portfolio", {})
        # Preserve unknown balances and sizes instead of substituting demo defaults.
        p_raw = {"holdings": {}, "order_size_weth": None, **p_raw}
        # Keep backwards compatibility with earlier saved profiles
        allowed_p = set(PortfolioProfile.__dataclass_fields__.keys())
        portfolio = PortfolioProfile(**{k: v for k, v in p_raw.items() if k in allowed_p})
        notifications = NotificationConfig(**data.get("notifications", {}))
        allowed_u = set(cls.__dataclass_fields__.keys()) - {"portfolio", "notifications"}
        base = {k: v for k, v in data.items() if k in allowed_u}
        return cls(**base, portfolio=portfolio, notifications=notifications)


def ensure_dirs() -> None:
    for d in (USER_HOME, STATE_DIR, STAGED_DIR, CARDS_DIR, MEMORY_DIR, AUDIT_DIR):
        d.mkdir(parents=True, exist_ok=True)
    try:
        USER_HOME.chmod(0o700)
    except OSError:
        pass


def save_profile(profile: UserProfile, path: Path = PROFILE_PATH) -> Path:
    ensure_dirs()
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(profile.to_dict(), indent=2) + "\n")
    try:
        path.chmod(0o600)
    except OSError:
        pass
    return path


def load_profile(path: Path = PROFILE_PATH) -> UserProfile:
    if not path.exists():
        raise FileNotFoundError(
            f"No EdgeForager profile found at {path}. Run './edgeforager setup' first."
        )
    return UserProfile.from_dict(json.loads(path.read_text()))
