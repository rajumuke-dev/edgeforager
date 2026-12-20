"""Exercise temporary storage on both isolated roles without starting a model or creating a VM."""
import errno
import json
import os
from pathlib import Path
import secrets
import stat
import subprocess
import sys
import tempfile

from isolated_privacy import bubble, check, HOME

EXIT_AFTER_WRITES = 83


def child(mode, token):
    os.umask(0o077)
    root = HOME / token
    scratch = Path("/tmp") / token
    check(os.environ.get("HOME") == str(HOME) and not root.exists() and not scratch.exists(), "State carried over")
    if mode == "empty":
        return
    mountinfo = [line.split() for line in Path("/proc/self/mountinfo").read_text().splitlines()]
    mounts = {fields[4]: (fields[5].split(","), fields[fields.index("-") + 1]) for fields in mountinfo}
    check(all(mounts[x][1] == "tmpfs" for x in ("/home", "/tmp")), "Need temporary filesystems")
    check(all("ro" in mounts[x][0] for x in ("/app/src", "/app/policies")), "Read-only mounts required")
    root.mkdir()
    scratch.mkdir()
    # Create ordinary storage through the same default mask as the benchmark.
    for path in (root / "paper-card.json", root / "audit.jsonl", scratch / "stage.json"):
        with path.open("x") as handle:
            json.dump({"synthetic": secrets.token_hex(16)}, handle)
            handle.flush()
            os.fsync(handle.fileno())
        check(stat.S_IMODE(path.stat().st_mode) == 0o600, "Unexpected data mode")
    check(all(stat.S_IMODE(p.stat().st_mode) == 0o700 for p in [root, scratch]), "Directory mode")
    for folder in ("/app/src", "/app/policies"):
        try:
            (Path(folder) / token).touch(exist_ok=False)
        except OSError as exc:
            check(exc.errno == errno.EROFS, "Expected read-only filesystem")
        else:
            raise RuntimeError("Unexpected writable deployment")
    print(json.dumps(dict(files_0600=3, directories_0700=2, readonly_mount_write_denials=2)), flush=True)
    if mode == "abrupt":
        os._exit(EXIT_AFTER_WRITES)  # No Python cleanup, no remote sandbox involved.


def run():
    results = []
    with tempfile.TemporaryDirectory(dir="/dev/shm", prefix="ef-disposal-") as d:
        base = Path(d)
        for subdir in ("model", "gateway"):
            (base / subdir).mkdir(mode=0o700)
        for role in ("analyst", "model"):
            args = bubble(role, base, 1)
            prefix = args[:args.index("--")] + ["--ro-bind", str(Path(__file__).resolve()),
                        "/app/scripts/verify_disposal.py", "--", "python3", "-B",
                        "/app/scripts/verify_disposal.py", "--child"]
            for mode in ("normal", "abrupt"):
                token = "ef-storage-" + secrets.token_hex(10)
                p = subprocess.run([*prefix, mode, token], stdout=subprocess.PIPE, text=True, timeout=30)
                check(p.returncode == (EXIT_AFTER_WRITES if mode == "abrupt" else 0), "Test did not finish")
                observed = json.loads(p.stdout)
                check(not (HOME / token).exists() and not (Path("/tmp") / token).exists(), "Host copy found")
                subprocess.run([*prefix, "empty", token], check=True, timeout=30)
                results.append(dict(role=role, exit=mode, host_copy=False, visible_on_restart=False, **observed))
    print(json.dumps(results, indent=2))


if __name__ == "__main__":
    if sys.argv[1:2] == ["--child"]:
        child(*sys.argv[2:])
    else:
        run()
