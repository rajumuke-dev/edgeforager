#!/usr/bin/env bash
# Build the same checkout the laptop uploads. Never package ~/.edgeforager or build caches.
set -euo pipefail
cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")/../.."
source /etc/os-release
arch=$(uname -m)
if [[ "$ID" != ubuntu || "$VERSION_ID" != 24.04 || ! "$arch" =~ ^(x86_64|aarch64)$ ]]; then
  echo 'Build on Ubuntu 24.04 x86_64 or ARM64 or download the EdgeForager CI artifact.' >&2
  exit 1
fi
if [[ -n "$(git status --porcelain --untracked-files=normal)" ]]; then
  echo 'Package a clean checkout so the executable and archived sources match.' >&2
  exit 1
fi
cargo build --release --locked --target-dir target --bin edgeforager
out=target/ec2
mkdir -p "$out"
package="EdgeForager-Ubuntu-$arch.tar.gz"
archive="$out/${package%.gz}"
git archive --format=tar --prefix=edgeforager/ -o "$archive" HEAD
# git archive uses the commit timestamp. A cached build may predate a docs-only
# commit and would otherwise make the launcher try to rebuild on the EC2 host.
tar --append --file="$archive" --mtime="@$(git show -s --format=%ct HEAD)" \
  --transform='s,^,edgeforager/,' target/release/edgeforager
gzip -f "$archive"
(
  cd "$out"
  sha256sum "$package" > "$package.sha256"
)
echo "Package and SHA-256 checksum ready in $out"
