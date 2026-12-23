"""Smoke-test the release installer with a local stand-in for GitHub CLI."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from prepare import BINARIES, prepare, release_tag

binary = Path(sys.argv[1]).resolve()
windows = os.name == "nt"

with tempfile.TemporaryDirectory(prefix="EdgeForager test ") as name:
    home = Path(name)
    assets = home / "assets"
    assets.mkdir()
    for asset in BINARIES:
        (assets / asset).touch()
    shutil.copyfile(binary, assets / binary.name)
    prepare(assets, "example/test", release_tag())
    for asset in BINARIES - {binary.name}:
        (assets / asset).unlink()
    if windows:
        (home / "gh.cmd").write_text(
            '@echo off\nif "%1"=="auth" exit /b 0\ncopy /b "assets\\%7" "%~9" >nul\n'
        )
        cmd = ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", "Get-Content -Raw assets/install.ps1 | Invoke-Expression"]
        dest = home / "Programs/EdgeForager/edgeforager.exe"
    else:
        gh = home / "gh"
        gh.write_text('#!/bin/sh\nif [ "$1" = auth ]; then exit 0; fi\ncat "assets/$7"\n')
        gh.chmod(0o700)
        cmd = ["bash", "assets/install.sh"]
        dest = home / ".local/share/edgeforager-live/edgeforager"
    env = dict(os.environ, HOME=name, LOCALAPPDATA=name, EDGEFORAGER_HOME=str(home / "profile"),
               PATH=name + os.pathsep + os.environ["PATH"])

    def run():
        return subprocess.run(cmd, cwd=home, env=env, capture_output=True, text=True)

    for _ in range(2):
        result = run()
        assert result.returncode == 0 and "live --setup" in result.stdout, result
        assert dest.read_bytes() == binary.read_bytes()
    (assets / binary.name).write_bytes(b"damaged")
    result = run()
    assert result.returncode != 0 and "SHA-256" in result.stderr, result
    assert dest.read_bytes() == binary.read_bytes()
    assert not (home / "profile").exists()
