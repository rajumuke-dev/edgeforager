"""Check the starter offline with tiny downloads, no real models or GPU."""
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


class Starter(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.home = home = Path(temp.name)
        self.script = home / "deploy/linux/starter.sh"
        self.script.parent.mkdir(parents=True)
        self.weights = home / "Models/Projects/Qwen3.5-4B-Q4_K_M/Qwen3.5-4B-Q4_K_M.gguf"
        self.download = home / "download"
        self.download.write_bytes(b"GGUF test fixture")
        self.calls = home / "attempts"
        self.env = {"HOME": str(home), "PATH": f"{home}:/usr/bin:/bin"}
        self.tool("curl", """echo yes >> "$HOME/attempts"
while test "$1" != --output; do shift; done
cp "$HOME/download" "$2"
""")
        self.tool("df", 'echo "test 0 0 5000000000 0 /"')
        self.tool("edgeforager", 'echo "$HOME/llama-server"')
        self.tool("llama-server", 'echo "CUDA0: test GPU"')
        # Only the test copy accepts this tiny model. Keep the real digest pinned.
        script = Path("deploy/linux/starter.sh").read_text().replace(
            "00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4",
            hashlib.sha256(self.download.read_bytes()).hexdigest(),
        )
        self.script.write_text(script)

    def tool(self, name, body):
        path = self.home / name
        path.write_text("#!/bin/sh\nset -eu\n" + body + "\n")
        path.chmod(0o700)

    def starter(self, *args, ok=True):
        result = subprocess.run(["bash", self.script, *args], env=self.env,
                                text=True, capture_output=True, timeout=10)
        self.assertEqual(result.returncode == 0, ok, result.stderr)
        return result

    def test_check_never_downloads_or_creates_directories(self):
        self.starter("--check")
        self.starter("--check", "--model", ok=False)
        self.assertFalse((self.home / "Models").exists())
        self.assertFalse((self.home / ".local").exists())
        self.assertFalse(self.calls.exists())

    def test_verified_weights_reused_without_rewriting(self):
        path = self.starter("--model").stdout.strip()
        self.assertEqual(path, str(self.weights))
        before = self.weights.stat()
        self.starter("--model")
        self.assertEqual(self.calls.read_text(), "yes\n")
        self.assertEqual(before.st_ino, self.weights.stat().st_ino)
        self.assertEqual(before.st_mtime_ns, self.weights.stat().st_mtime_ns)

    def test_wrong_digest_never_publishes_a_model(self):
        self.download.write_bytes(b"bad")
        self.assertIn("Checksum mismatch", self.starter("--model", ok=False).stderr)
        self.assertEqual(list(self.weights.parent.iterdir()), [])

    def test_mismatched_hardlink_never_overwritten(self):
        self.weights.parent.mkdir(parents=True)
        self.download.write_bytes(b"keep")
        os.link(self.download, self.weights)
        self.starter("--model", ok=False)
        self.assertEqual(self.weights.read_bytes(), b"keep")
        self.assertTrue(self.weights.samefile(self.download))
        self.assertFalse(self.calls.exists())

    def test_cpu_only_server_preserved(self):
        self.tool("llama-server", 'echo "CPU: test"')
        self.assertIn("No GPU", self.starter(ok=False).stderr)
        self.assertFalse(self.calls.exists())
