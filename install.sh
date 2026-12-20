#!/usr/bin/env bash
# One-command installer for EdgeForager on a fresh DGX Spark or Linux workstation.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
CHECK_ONLY=0
if [[ "${1:-}" == "--check" ]]; then
  CHECK_ONLY=1
fi

echo "=== EdgeForager Installer & Environment Check ==="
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

chmod +x "$ROOT/edgeforager"
"$ROOT/edgeforager" models list

if [[ "$CHECK_ONLY" == "1" ]]; then
  echo "=== Environment check passed ==="
  exit 0
fi

mkdir -p "$HOME/.local/bin"
# Retain the original command for installed timers and existing scripts.
for command_name in edgeforager alphalock; do
  ln -sf "$ROOT/edgeforager" "$HOME/.local/bin/$command_name"
  echo "Linked CLI -> $HOME/.local/bin/$command_name"
done

profile_path="$(cd "$ROOT" && python3 -c 'from src.config import PROFILE_PATH; print(PROFILE_PATH)')"
if [[ ! -f "$profile_path" ]]; then
  echo "No private profile found yet. Launching interactive setup..."
  "$ROOT/edgeforager" init
else
  echo "Existing private profile preserved at $profile_path"
fi

echo "Try edgeforager config show or edgeforager dashboard"
