"""Exercise the laptop client with a fake SSH target and no actual AWS or phone calls."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


@unittest.skipUnless(shutil.which("jq"), "EC2 client requires jq")
class TrialClient(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.script = self.root / "deploy/ec2/trial.sh"
        self.script.parent.mkdir(parents=True)
        shutil.copy("deploy/ec2/trial.sh", self.script)
        self.state = self.root / "state"
        self.state.mkdir()
        self.env = {
            "PATH": f"{self.root}:/usr/bin:/bin",
            "HOME": str(self.root),
            "EDGEFORAGER_TRIAL_DIR": str(self.state),
        }
        self.tool("aws", 'test "$1" = ec2-instance-connect || exit 10\necho True')
        self.tool("ssh", 'test "${!#}" = "python3 -" || exit 11\nexec python3 -')
        self.tool("session-manager-plugin", "exit 12")
        self.tool("edgeforager", """
case "$*" in
  "alerts status") echo '{"configured":true,"authorized":true}' ;;
  "alerts test") echo accepted >> "$HOME/messages" ;;
  *) exit 13 ;;
esac""")
        (self.state / "host").write_text('{"instance":"i-abc123","zone":"eu-west-1a"}')
        (self.state / "key").touch()

    def tool(self, name, contents):
        path = self.root / name
        path.write_text("#!/bin/bash\n" + contents + "\n")
        path.chmod(0o700)

    def invoke(self, *args):
        return subprocess.run([self.script, *args], env=self.env, capture_output=True, text=True)

    def test_phone_test_needs_verified_scan_and_never_retries(self):
        card = self.root / ".edgeforager/state/cards/test.json"
        card.parent.mkdir(parents=True)
        data = {"source_mode": "live-openshell-a", "sandbox_checks_matched": True,
                "runtime": {"model_id": "bedrock-ergo", "fallback_used": True}}
        card.write_text(json.dumps(data))
        self.assertNotEqual(self.invoke("phone-test").returncode, 0)
        self.assertFalse((self.root / "messages").exists())
        data["runtime"]["fallback_used"] = False
        card.write_text(json.dumps(data))
        result = self.invoke("phone-test")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotEqual(self.invoke("phone-test").returncode, 0)
        self.assertEqual((self.root / "messages").read_text(), "accepted\n")

    def test_package_mismatch_stops_before_launch(self):
        package = self.root / "test.tar.gz"
        package.write_bytes(b"invalid")
        Path(str(package) + ".sha256").write_text("bad")
        result = self.invoke("start", "test", package)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("checksum mismatch", result.stderr)
        self.assertFalse((self.state / "request").exists())
