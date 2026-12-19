#!/usr/bin/env bash
# One-command installer for AlphaLock on a fresh DGX Spark or Linux workstation.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
CHECK_ONLY=0
if [[ "${1:-}" == "--check" ]]; then
  CHECK_ONLY=1
fi

echo "=== AlphaLock Installer & Environment Check ==="
python3 --version
command -v openclaw >/dev/null || { echo "Error: openclaw CLI not found on PATH." >&2; exit 1; }
command -v openshell >/dev/null || { echo "Error: openshell CLI not found on PATH." >&2; exit 1; }
openclaw --version
openshell --version

if openshell status >/dev/null 2>&1; then
  echo "OpenShell gateway: Connected"
else
  echo "Warning: OpenShell gateway is not running. Start it with: systemctl --user start openshell-gateway.service"
fi

chmod +x "$ROOT/alphalock"
"$ROOT/alphalock" models list

if [[ "$CHECK_ONLY" == "1" ]]; then
  echo "=== Environment check passed ==="
  exit 0
fi

mkdir -p "$HOME/.local/bin"
ln -sf "$ROOT/alphalock" "$HOME/.local/bin/alphalock"
echo "Linked CLI -> $HOME/.local/bin/alphalock"

if [[ ! -f "$HOME/.alphalock/profile.json" ]]; then
  echo "No private profile found yet. Launching interactive setup..."
  "$ROOT/alphalock" init
else
  echo "Existing private profile preserved at $HOME/.alphalock/profile.json"
fi

echo "Done! Try: alphalock config show | alphalock run --asset-class commodities --live | alphalock dashboard"
