"""Interactive host-only OpenClaw setup. Never copy credentials into EdgeForager."""
from __future__ import annotations

from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, replace
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
from typing import Any

from .config import NotificationConfig, openclaw_profile
from .notifier import (
    ALERT_PROFILES, _send, openclaw_command, selected_profile, valid_account, valid_profile, valid_target,
)


@dataclass(frozen=True)
class Connection:
    profile: str
    channel: str
    account: str
    ready: bool

    @property
    def title(self) -> str:
        return "WhatsApp" if self.channel == "whatsapp" else "Telegram"

    def label(self) -> str:
        status = "connected" if self.ready else "connection unverified"
        return f"{self.title} · {self.profile or 'main'} / {self.account} · {status}"


def _json(profile: str, *args: str) -> Any:
    """Never display channel dumps, plugin messages, contact data or stderr."""
    command, env = openclaw_command(profile)
    try:
        proc = subprocess.run([*command, *args, "--json"], env=env, text=True,
                              timeout=12, capture_output=True)
        if proc.returncode == 0:
            return json.loads(proc.stdout)
    except (OSError, subprocess.TimeoutExpired, ValueError):
        pass
    return None


def _root(profile: str) -> Path:
    return Path.home() / (f".openclaw-{profile}" if profile else ".openclaw")


def _configured(profile: str) -> set[tuple[str, str]]:
    inventory = _json(profile, "channels", "list")
    chat = inventory.get("chat") if isinstance(inventory, dict) else None
    pairs = set()
    if isinstance(chat, dict):
        for channel in ("whatsapp", "telegram"):
            entry = chat.get(channel, [])
            ids = entry.get("accounts") if isinstance(entry, dict) else entry
            if isinstance(ids, list):
                pairs.update((channel, account) for account in ids if valid_account(account))
    else:
        # Some CLI versions cannot load the plugin when the gateway is down.
        # Read only identifiers. This fallback never establishes a connection.
        try:
            config = json.loads((_root(profile) / "openclaw.json").read_text())
            for channel in ("whatsapp", "telegram"):
                entry = config.get("channels", {}).get(channel)
                if isinstance(entry, dict) and entry and entry.get("enabled") is not False:
                    ids = entry.get("accounts") or ["default"]
                    pairs.update((channel, account) for account in ids if valid_account(account))
        except (OSError, ValueError, TypeError, AttributeError):
            pass
    return pairs


def _accounts(profile: str, channel: str = "") -> list[Connection]:
    flags = ["--channel", channel] if channel else []
    status = _json(profile, "channels", "status", *flags, "--timeout", "6000")
    groups = status.get("channelAccounts") if isinstance(status, dict) else None
    if not isinstance(groups, dict):
        return []
    result = []
    for ch in ([channel] if channel else ["whatsapp", "telegram"]):
        rows = groups.get(ch)
        if not isinstance(rows, list):
            continue
        for row in rows:
            if not isinstance(row, dict) or not valid_account(row.get("accountId")):
                continue
            ready = (row.get("running") is True and row.get("enabled") is not False
                     and row.get("configured") is not False and row.get("connected") is not False)
            if ch == "whatsapp":
                ready = ready and row.get("linked") is True and row.get("connected") is True
            if ready or row.get("configured") or row.get("linked"):
                result.append(Connection(profile, ch, row["accountId"], ready))
    return result


def _inventory(profile: str) -> list[Connection]:
    candidates = {(ch, aid): Connection(profile, ch, aid, False) for ch, aid in _configured(profile)}
    if candidates:
        for row in _accounts(profile):
            candidates[row.channel, row.account] = row
    return sorted(candidates.values(), key=lambda row: (not row.ready, row.channel, row.account))


def discover_connections() -> list[Connection]:
    """Read only native inventories and status. Never enumerate accounts from credentials."""
    if not shutil.which("openclaw"):
        return []
    profiles = [""]
    for config in sorted(Path.home().glob(".openclaw-*/openclaw.json")):
        name = config.parent.name.removeprefix(".openclaw-")
        if not name or not valid_profile(name) or config.parent.is_symlink() or config.is_symlink():
            continue
        # Skip clearly unrelated profiles. Let OpenClaw resolve JSON5 or includes.
        try:
            parsed = json.loads(config.read_text())
            if (isinstance(parsed, dict) and "$include" not in parsed
                    and not parsed.get("channels") and not parsed.get("plugins")):
                continue
        except (OSError, ValueError):
            pass
        profiles.append(name)
    with ThreadPoolExecutor(max_workers=3) as pool:
        return [row for group in pool.map(_inventory, profiles) for row in group]


def _whatsapp_number(value: Any) -> str | None:
    if not isinstance(value, str):
        return None
    jid = re.fullmatch(r"([1-9][0-9]{7,14})(?::[0-9]+)?@s\.whatsapp\.net", value)
    if jid:
        return "+" + jid[1]
    return value if value.startswith("+") and valid_target("whatsapp", value) else None


def whatsapp_self_target(account: str = "default", profile: str | None = None) -> str | None:
    """Use the linked account's own identity only, never an allowlist or a recent chat."""
    if profile is None:
        profile = openclaw_profile("alerts")
    if not valid_account(account) or not valid_profile(profile):
        return None
    me = _json(profile, "directory", "self", "--channel", "whatsapp", "--account", account)
    if isinstance(me, dict) and me.get("id"):
        if me.get("accountId", account) != account or me.get("channel", "whatsapp") != "whatsapp":
            return None
        return _whatsapp_number(me["id"])
    # Older plugins implement no directory self. Read only the canonical account
    # path, refusing a symlink, external auth directory or arbitrary JID.
    directory = _root(profile) / "credentials" / "whatsapp" / account
    path = directory / "creds.json"
    try:
        if path.resolve() != path:
            return None
        return _whatsapp_number(json.loads(path.read_text())["me"]["id"])
    except (OSError, KeyError, ValueError, TypeError, RuntimeError):
        return None


def telegram_owner_target(profile: str = "") -> str | None:
    """Offer a DM shortcut only for one exact match between both owner lists."""
    if not valid_profile(profile):
        return None

    def singleton(entries: Any) -> str | None:
        if not isinstance(entries, list) or len(entries) != 1:
            return None
        match = re.fullmatch(r"(?:telegram:)?([1-9][0-9]{4,19})", str(entries[0]))
        return match[1] if match else None

    try:
        config = json.loads((_root(profile) / "openclaw.json").read_text())
        owner = singleton(config["commands"]["ownerAllowFrom"])
        telegram = config["channels"]["telegram"]
        allowed = singleton(telegram["allowFrom"])
        effective = telegram.get("accounts", {}).get("default", {}).get("allowFrom", telegram["allowFrom"])
        return owner if owner and owner == allowed == singleton(effective) else None
    except (OSError, ValueError, KeyError, TypeError, AttributeError):
        return None


def _choose(options: list[str], prompt: str, default: int = 0) -> int:
    for i, option in enumerate(options, 1):
        print(f"  {i}. {option}")
    while True:
        raw = input(f"{prompt} [{default+1}] ").strip()
        if not raw:
            return default
        if raw in {str(i) for i in range(1, len(options)+1)}:
            return int(raw) - 1
        print("Enter a number from the list.")


def _yes(prompt: str) -> bool:
    return input(prompt + " [y/N] ").strip().lower() in {"y", "yes"}


def _interactive(profile: str, *args: str) -> bool:
    """Hand the terminal to OpenClaw's native wizard or QR login. No token arguments."""
    if not sys.stdin.isatty() or not sys.stdout.isatty():
        return False
    command, env = openclaw_command(profile)
    try:
        return subprocess.run([*command, "channels", *args], env=env).returncode == 0
    except OSError:
        return False


def _link() -> Connection | None:
    choice = _choose(["WhatsApp", "Telegram", "Cancel"], "Which channel?")
    if choice == 2:
        return None
    channel = ("whatsapp", "telegram")[choice]
    profile_choice = _choose(["EdgeForager alerts", "Main OpenClaw"], "Use which profile?",
                             default=0 if channel == "whatsapp" else 1)
    profile = (openclaw_profile("alerts"), "")[profile_choice]
    print("OpenClaw will guide you through linking. Enter any credentials only in its own setup.")
    if not _interactive(profile, "add", "--channel", channel):
        print("OpenClaw setup did not finish.")
        return None
    options = [c for c in _inventory(profile) if c.channel == channel]
    if not options:
        print("OpenClaw did not report a configured account.")
        return None
    return options[_choose([c.label() for c in options], "Choose the account you linked")]


def _start_alert_gateway(conn: Connection) -> bool:
    """Opt in to a dedicated loopback service. Never start, install or replace main."""
    if (conn.profile not in ALERT_PROFILES or conn.channel not in {"whatsapp", "telegram"}
            or not valid_account(conn.account) or not sys.stdin.isatty() or not sys.stdout.isatty()):
        return False
    if not _yes("Install or start EdgeForager’s local alerts service on port 19872 "
                "and disable incoming messages for this alerts account?"):
        return False
    settings = {"dmPolicy": "disabled", "groupPolicy": "disabled"}
    if conn.channel == "whatsapp":
        settings["selfChatMode"] = True
    patch = {
        "gateway": {"mode": "local", "bind": "loopback", "port": 19872},
        "channels": {conn.channel: {"accounts": {conn.account: settings}}},
    }
    command, env = openclaw_command(conn.profile)

    def run(*args: str, data: str | None = None) -> bool:
        try:
            proc = subprocess.run([*command, *args], env=env, text=True, input=data,
                                  timeout=90, capture_output=True)
            return proc.returncode == 0
        except (OSError, ValueError, subprocess.TimeoutExpired):
            return False

    # Patch merges with native account credentials. No force flag or port override on main.
    return (run("config", "patch", "--stdin", data=json.dumps(patch))
            and run("gateway", "install", "--port", "19872", "--json")
            and run("gateway", "start", "--json"))


def _connected(conn: Connection) -> bool:
    if conn.ready:
        return True
    if conn.profile in ALERT_PROFILES:
        accounts = _accounts(conn.profile, conn.channel)
        if not accounts:
            if not _start_alert_gateway(conn):
                return False
            accounts = _accounts(conn.profile, conn.channel)
        if replace(conn, ready=True) in accounts:
            return True
    if conn.channel == "whatsapp" and _yes("Open WhatsApp QR login for this account now?"):
        if not _interactive(conn.profile, "login", "--channel", "whatsapp", "--account", conn.account):
            return False
    return replace(conn, ready=True) in _accounts(conn.profile, conn.channel)


def _masked(target: str) -> str:
    return "ending in " + target.split("@")[0][-4:]


def _directory(conn: Connection, kind: str) -> str | None:
    rows = _json(conn.profile, "directory", kind, "list", "--channel", conn.channel,
                 "--account", conn.account, "--limit", "25")
    options = {}
    for row in rows[:25] if isinstance(rows, list) else []:
        if not isinstance(row, dict):
            continue
        target = str(row.get("id") or "")
        if conn.channel == "whatsapp" and kind == "peers":
            target = _whatsapp_number(target) or ""
        if not valid_target(conn.channel, target):
            continue
        # Keep untrusted display names single-line and remove terminal escapes.
        label = re.sub(r"[^\w .'-]", "", str(row.get("name") or ""))[:32]
        if sum(c.isdigit() for c in label) >= 5:
            label = ""
        options[target] = f"{label or 'Chat'} ({_masked(target)})"
    if not options:
        print("No compatible chats were returned. You can enter the target manually.")
        return None
    choice = _choose(["Back", *options.values()], "Which chat should receive the alerts?")
    return list(options)[choice-1] if choice else None


def _recipient(conn: Connection) -> str | None:
    self_id = None
    if conn.channel == "whatsapp":
        self_id = whatsapp_self_target(conn.account, conn.profile)
    else:
        if conn.account == "default":
            self_id = telegram_owner_target(conn.profile)
        print("Open the Telegram bot and send /start first. Use your chat ID, never a bot token.")
    options = ["Enter the target manually", "Choose a contact", "Choose a group", "Cancel"]
    if self_id:
        label = "My own WhatsApp chat" if conn.channel == "whatsapp" else "Telegram owner chat"
        options.insert(0, f"{label} ({_masked(self_id)})")
    while True:
        # Never let Enter select an inferred Telegram recipient.
        index = _choose(options, "Where should alerts go?", default=int(bool(self_id) and conn.channel == "telegram"))
        if self_id and index == 0:
            return self_id
        index -= int(bool(self_id))
        if index == 3:
            return None
        if index in (1, 2):
            target = _directory(conn, "peers" if index == 1 else "groups")
            if target:
                return target
            continue
        hint = "Number with +country code or group JID" if conn.channel == "whatsapp" else "Numeric Telegram chat ID"
        target = input(f"{hint} (blank to go back) ").strip()
        if valid_target(conn.channel, target):
            return target
        if target:
            print("Invalid target. Check the country code or chat ID.")


def test_setup_notification(notif: NotificationConfig) -> dict[str, Any]:
    """Send one harmless setup check only after explicit operator consent."""
    status = "invalid-config"
    profile = selected_profile(notif)
    if (notif.mode == "openclaw-channel" and valid_profile(profile)
            and valid_account(notif.account) and valid_target(notif.channel, notif.target)):
        expected = Connection(profile, notif.channel, notif.account, True)
        if expected in _accounts(profile, notif.channel):
            status = _send(notif, "EdgeForager · Setup test\nThis chat is ready for research alerts. No trade was placed.")
        else:
            status = "disconnected"
    return {"delivered_externally": status == "sent", "reason": status, "mode": notif.mode}


def configure_notifications(existing: NotificationConfig | None = None) -> NotificationConfig:
    """Offer existing gateways first. No implicit linking, tests or recipient selection."""
    prior = existing or NotificationConfig()
    if not shutil.which("openclaw") or not sys.stdin.isatty() or not sys.stdout.isatty():
        print("Run setup in a terminal with OpenClaw installed to configure messaging.")
        return prior
    print("\nLooking for existing OpenClaw connections…")
    connections = discover_connections()
    options = [row.label() for row in connections]
    keep = ["Keep current settings"] if existing else []
    choice = _choose(keep + ["Local only", *options, "Link a new channel in OpenClaw"],
                     "Reuse a connection or choose another option?" if connections else "Choose notifications")
    index = choice - len(keep)
    if index < 0:
        return prior
    if index == 0:
        return NotificationConfig()
    conn = connections[index-1] if index <= len(connections) else _link()
    if not conn or not _connected(conn):
        if conn:
            command = " ".join(openclaw_command(conn.profile)[0])
            print(f"Connection unverified. Check the gateway with `{command} channels status`.")
        print("Notification settings unchanged.")
        return prior
    target = _recipient(conn)
    if not target:
        return prior
    print(f"Selected {conn.title} chat {_masked(target)}. Everyone in that chat can see alerts.")
    details = _choose(["Private reminder only", "Public market opportunity and explanation"],
                      "What should leave this computer?")
    config = replace(prior, mode="openclaw-channel", channel=conn.channel, account=conn.account,
                     openclaw_profile=conn.profile, target=target, scheduled_only=not bool(details))
    if _yes("Send a single setup test to this chat now?"):
        outcome = test_setup_notification(config)
        print(f"Setup test {outcome['reason']}.")
    return config
