"""Prepare the desktop release from native binaries in a clean staging directory."""
import hashlib
from pathlib import Path
import re
import sys
import tomllib


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def release_tag():
    version = tomllib.loads(Path("Cargo.toml").read_text())["package"]["version"]
    return f"v{version}"


def prepare(folder, repo, tag):
    if not re.fullmatch(r"v\d+\.\d+\.\d+", tag) or tag != release_tag():
        raise SystemExit(f"Expected release tag {release_tag()}")
    if not re.fullmatch(r"[\w.-]+/[\w.-]+", repo):
        raise SystemExit("Expected owner/repository")
    if {p.name for p in folder.iterdir()} != BINARIES:
        raise SystemExit("Expected exactly six desktop binaries")
    hashes = {name: digest(folder / name) for name in sorted(BINARIES)}
    for extension in ("sh", "ps1"):
        script = Path(__file__).with_name("install." + extension)
        content = script.read_text().replace("@TAG@", tag).replace("@REPO@", repo)
        for name, sha in hashes.items():
            content = content.replace(f"@{name}@", sha)
        (folder / script.name).write_text(content)
        hashes[script.name] = digest(folder / script.name)
    (folder / "SHA256SUMS").write_text("".join(f"{sha}  {name}\n" for name, sha in hashes.items()))


BINARIES = {
    f"edgeforager-{system}-{arch}" + (".exe" if system == "windows" else "")
    for system in ("linux", "macos", "windows")
    for arch in ("arm64", "x64")
}


if __name__ == "__main__":
    prepare(Path(sys.argv[1]), sys.argv[2], sys.argv[3] if len(sys.argv) > 3 else release_tag())
