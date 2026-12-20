"""Offline OpenClaw inventory and setup flows. All CLI calls are mocked."""
from dataclasses import replace
import io
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from src import channel_setup as setup
from src.config import NotificationConfig


class TestChannelSetup(unittest.TestCase):
    def setUp(self):
        self.home = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.enterContext(patch.object(Path, "home", return_value=self.home))
        self.which = self.enterContext(patch.object(setup.shutil, "which", return_value="/example/openclaw"))
        self.cli = self.enterContext(patch.object(subprocess, "run", side_effect=AssertionError("Unexpected send")))
        self.stdout = self.enterContext(patch("sys.stdout", new=io.StringIO()))
        self.enterContext(patch("sys.stdin.isatty", return_value=True))
        self.enterContext(patch.object(self.stdout, "isatty", return_value=True))

    def test_discover_main_and_named_profiles_before_linking(self):
        for suffix in ("-work", "-edgeforager-analyst", "-alphalock-analyst", "-bad name"):
            path = self.home / (".openclaw" + suffix)
            path.mkdir()
            (path / "openclaw.json").write_text('{"channels":{"whatsapp":{}}}')

        def fake(profile, *args):
            self.assertIn(profile, ["", "work"])
            if args[:2] == ("channels", "list"):
                chat = {"whatsapp": ["work"]} if profile else {"telegram": {"accounts": ["default"]}}
                return {"chat": chat}
            self.assertEqual(args[:2], ("channels", "status"))
            if profile:
                return {"channelAccounts": {"whatsapp": [{"accountId": "work", "running": True,
                                                           "linked": True, "connected": False}]}}
            return {"channelAccounts": {"telegram": [{"accountId": "default", "running": True}]}}

        with patch.object(setup, "_json", side_effect=fake):
            self.assertEqual(setup.discover_connections(),
                             [setup.Connection("", "telegram", "default", True),
                              setup.Connection("work", "whatsapp", "work", False)])
            with patch("builtins.input", return_value=""):
                self.assertEqual(setup.configure_notifications().mode, "local")
        rendered = self.stdout.getvalue()
        self.assertLess(rendered.index("Telegram"), rendered.index("Link a new channel"))
        self.cli.assert_not_called()

    def test_older_config_fallback_is_unverified(self):
        directory = self.home / ".openclaw"
        directory.mkdir()
        (directory / "openclaw.json").write_text(json.dumps({
            "channels": {"telegram": {"accounts": {"team": {"botToken": "NEVER-PRINT"}}}}
        }))
        with patch.object(setup, "_json", return_value=None):
            self.assertEqual(setup.discover_connections(), [setup.Connection("", "telegram", "team", False)])
            with patch("builtins.input", return_value="2"):
                self.assertEqual(setup.configure_notifications().mode, "local")
        self.assertNotIn("NEVER-PRINT", self.stdout.getvalue())
        self.cli.assert_not_called()

    def test_installed_account_self_only_from_verified_identity(self):
        creds = self.home / ".openclaw-edgeforager-alerts/credentials/whatsapp/default"
        creds.mkdir(parents=True)
        path = creds / "creds.json"
        path.write_text(json.dumps({"me": {"id": "12025550101:2@s.whatsapp.net"}, "secret": "PRIVATE"}))
        with patch.object(setup, "_json", return_value={"status": "unavailable"}):
            self.assertEqual(setup.whatsapp_self_target(), "+12025550101")
            self.assertIsNone(setup.whatsapp_self_target(account="other"))
            self.assertIsNone(setup.whatsapp_self_target(profile="../main"))
            self.assertIsNone(setup.whatsapp_self_target(profile="edgeforager-analyst"))
            path.write_text('{"me":{"id":"123456789@lid"}}')
            self.assertIsNone(setup.whatsapp_self_target())
        with patch.object(setup, "_json", return_value={"id": "+12025550101", "accountId": "other"}):
            self.assertIsNone(setup.whatsapp_self_target())
        self.assertEqual(self.stdout.getvalue(), "")

    def test_reuse_whatsapp_and_decline_test(self):
        conn = setup.Connection("work", "whatsapp", "trader", True)
        with patch.object(setup, "discover_connections", return_value=[conn]), \
                patch.object(setup, "_json", return_value={"id": "+12025550101"}), \
                patch("builtins.input", side_effect=["2", "1", "2", "n"]):
            notif = setup.configure_notifications()
        self.assertEqual(notif.openclaw_profile, "work")
        self.assertEqual(notif.account, "trader")
        self.assertEqual(notif.target, "+12025550101")
        self.assertFalse(notif.scheduled_only)
        self.assertNotIn(notif.target, self.stdout.getvalue())
        self.cli.assert_not_called()

    def test_existing_telegram_directory_and_explicit_test(self):
        conn = setup.Connection("", "telegram", "existing", True)

        def fake(profile, *args):
            self.assertEqual(profile, "")
            self.assertIn("existing", args)
            return [{"name": "My chat", "id": "1234567"}, {"name": "Ignore", "id": "invalid"}]

        self.cli.side_effect = None
        self.cli.return_value = subprocess.CompletedProcess([], 0, json.dumps({
            "action": "send", "channel": "telegram", "messageId": 41,
        }))
        with patch.object(setup, "discover_connections", return_value=[conn]), \
                patch.object(setup, "_accounts", return_value=[conn]), \
                patch.object(setup, "_json", side_effect=fake), \
                patch("builtins.input", side_effect=["2", "2", "2", "1", "yes"]):
            notif = setup.configure_notifications()
        self.assertEqual(notif.target, "1234567")
        self.assertTrue(notif.scheduled_only)
        self.cli.assert_called_once()
        command = self.cli.call_args.args[0]
        self.assertNotIn("--profile", command)
        self.assertIn("existing", command)
        self.assertIn("Setup test", command[command.index("--message")+1])
        self.assertNotIn("1234567", self.stdout.getvalue())

    def test_no_test_when_current_account_differs(self):
        notif = NotificationConfig(mode="openclaw-channel", channel="whatsapp", target="+12025550101")
        with patch.object(setup, "_accounts", return_value=[setup.Connection("", "whatsapp", "other", True)]):
            self.assertEqual(setup.test_setup_notification(notif)["reason"], "disconnected")
            self.assertEqual(setup.test_setup_notification(replace(notif, channel="other"))["reason"],
                             "invalid-config")
        self.cli.assert_not_called()

    def test_new_whatsapp_uses_native_guided_add_and_login(self):
        unlinked = setup.Connection("edgeforager-alerts", "whatsapp", "default", False)
        self.cli.side_effect = None
        self.cli.return_value = subprocess.CompletedProcess([], 0)
        with patch.object(setup, "discover_connections", return_value=[]), \
                patch.object(setup, "_inventory", return_value=[unlinked]), \
                patch.object(setup, "_accounts", side_effect=[[unlinked], [replace(unlinked, ready=True)]]), \
                patch.object(setup, "whatsapp_self_target", return_value=None), \
                patch("builtins.input", side_effect=["2", "1", "1", "1", "y", "1", "+12025550101", "2", "n"]):
            notif = setup.configure_notifications()
        self.assertEqual(notif.openclaw_profile, "edgeforager-alerts")
        self.assertEqual(self.cli.call_count, 2)
        add, login = [call.args[0] for call in self.cli.call_args_list]
        self.assertEqual(add[-3:], ["add", "--channel", "whatsapp"])
        self.assertEqual(login[-5:], ["login", "--channel", "whatsapp", "--account", "default"])

    def test_noninteractive_or_missing_openclaw_leaves_prior_unchanged(self):
        prior = NotificationConfig()
        with patch("sys.stdin.isatty", return_value=False):
            self.assertIs(setup.configure_notifications(prior), prior)
        self.which.return_value = None
        self.assertIs(setup.configure_notifications(prior), prior)
        self.cli.assert_not_called()

    def test_telegram_shortcut_requires_one_matching_direct_owner(self):
        root = self.home / ".openclaw"
        root.mkdir()
        cfg = root / "openclaw.json"
        for owners, allowed, result in [
                (["telegram:123456"], [123456], "123456"),
                (["telegram:123456"], ["*"], None),
                (["telegram:123456"], ["123456", "123457"], None),
                (["telegram:123456"], ["123457"], None),
                (["telegram:-123456"], [-123456], None),
                (["telegram:123456", "telegram:123457"], ["123456"], None)]:
            cfg.write_text(json.dumps({"commands": {"ownerAllowFrom": owners},
                                       "channels": {"telegram": {"allowFrom": allowed}}}))
            self.assertEqual(setup.telegram_owner_target(), result)
        self.cli.assert_not_called()

    def test_dedicated_gateway_only_with_consent_and_recheck(self):
        conn = setup.Connection("edgeforager-alerts", "whatsapp", "default", False)
        with patch("builtins.input", return_value="n"):
            self.assertFalse(setup._start_alert_gateway(conn))
        self.assertFalse(setup._start_alert_gateway(replace(conn, profile="")))
        self.cli.assert_not_called()
        self.cli.side_effect = None
        self.cli.return_value = subprocess.CompletedProcess([], 0)
        with patch("builtins.input", return_value="y"), \
                patch.object(setup, "_accounts", side_effect=[[], [replace(conn, ready=True)]]):
            self.assertTrue(setup._connected(conn))
        self.assertEqual(self.cli.call_count, 3)
        for call in self.cli.call_args_list:
            self.assertEqual(call.args[0][:3], ["openclaw", "--profile", "edgeforager-alerts"])
            self.assertNotIn("--force", call.args[0])
        settings = json.loads(self.cli.call_args_list[0].kwargs["input"])
        self.assertEqual(settings["gateway"], {"mode": "local", "bind": "loopback", "port": 19872})
        self.assertEqual(settings["channels"]["whatsapp"]["accounts"]["default"]["dmPolicy"], "disabled")
