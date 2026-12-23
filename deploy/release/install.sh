#!/usr/bin/env bash
# The release build pins the repository, tag and SHA-256 of each executable.
(
set -euo pipefail
umask 077
repo='@REPO@'
tag='@TAG@'
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64)  asset=edgeforager-linux-x64; expected=@edgeforager-linux-x64@ ;;
  Linux-aarch64) asset=edgeforager-linux-arm64; expected=@edgeforager-linux-arm64@ ;;
  Darwin-x86_64) asset=edgeforager-macos-x64; expected=@edgeforager-macos-x64@ ;;
  Darwin-arm64)  asset=edgeforager-macos-arm64; expected=@edgeforager-macos-arm64@ ;;
  *) echo "No EdgeForager build for $(uname -s) $(uname -m)." >&2; exit 1 ;;
esac

dir="$HOME/.local/share/edgeforager-live"
mkdir -p "$dir"
tmp=$(mktemp "$dir/.download.XXXXXXXX")
trap 'rm -f "$tmp"' EXIT
if command -v gh >/dev/null && gh auth status --hostname github.com >/dev/null 2>&1; then
  gh release download "$tag" -R "github.com/$repo" -p "$asset" -O - > "$tmp"
else
  curl -fsSL --proto '=https' "https://github.com/$repo/releases/download/$tag/$asset" -o "$tmp"
fi
if command -v sha256sum >/dev/null; then
  actual=$(sha256sum < "$tmp")
else
  actual=$(shasum -a 256 < "$tmp")
fi
if [[ ${actual%% *} != "$expected" ]]; then
  echo "Invalid SHA-256 for $asset. Installation cancelled." >&2
  exit 1
fi
chmod 700 "$tmp"
"$tmp" live --help >/dev/null
mv -f "$tmp" "$dir/edgeforager"
echo "EdgeForager $tag installed. Run setup separately with"
echo '  ~/.local/share/edgeforager-live/edgeforager live --setup'
)
