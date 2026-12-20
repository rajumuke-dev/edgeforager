#!/usr/bin/env bash
# Build in the checkout. Never activate a service or replace an existing command.
set -euo pipefail
umask 077
root="$(dirname -- "$(readlink -f -- "${BASH_SOURCE[0]}")")"
cd "$root"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
check=0 replay=0 bedrock=0
for option in "$@"; do
  case "$option" in
    --check) check=1 ;;
    --replay) replay=1 ;;
    --bedrock) bedrock=1 ;;
    --pyspark) echo 'Parallel replay is built in. Use backtest --engine parallel.' ;;
    --help|-h)
      echo 'Usage: ./install.sh [--check] [--replay] [--bedrock]'
      echo '  --check    Check build and runtime tools without building or installing.'
      echo '  --replay   Build for offline use. Skip OpenClaw, OpenShell and profile setup.'
      echo '  --bedrock  Check AWS CLI v2 and select GPT-OSS 20B for a new live profile.'
      exit 0 ;;
    *) echo "Unknown option $option. See ./install.sh --help" >&2; exit 2 ;;
  esac
done

require_tool() {
  command -v "$1" >/dev/null || {
    echo "Missing $1. See docs/rust-install.md." >&2
    exit 1
  }
}
for tool in cargo rustc cc ar cmake; do require_tool "$tool"; done
minimum=1.94.1
version="$(rustc --version | cut -d' ' -f2)"
if [[ "$(printf '%s\n' "$minimum" "$version" | sort -V | head -n1)" != "$minimum" ]]; then
  echo "Install Rust $minimum or newer for the locked dependencies (found $version)." >&2
  exit 1
fi
cargo --version
if (( ! replay )); then
  for tool in timeout openclaw openshell; do require_tool "$tool"; done
  openclaw --version
  openshell --version
  openshell status >/dev/null || { echo "Start the OpenShell gateway or use --replay." >&2; exit 1; }
  if (( bedrock )); then
    require_tool aws
    [[ "$(aws --version 2>&1)" == aws-cli/2.* ]] || { echo "Install AWS CLI v2 for Bedrock." >&2; exit 1; }
  fi
fi
if (( check )); then
  echo "Tool checks passed. Model files, inference and credentials were not tested."
  exit 0
fi

cargo build --release --locked --target-dir "$root/target" --bin edgeforager
mkdir -p "$HOME/.local/bin"
for name in edgeforager alphalock; do
  dest="$HOME/.local/bin/$name"
  if [[ -L "$dest" || -e "$dest" ]]; then
    if [[ ! "$dest" -ef "$root/edgeforager" ]]; then
      echo "Keeping existing $dest. Use $root/edgeforager to run this checkout."
    fi
  else
    ln -sT "$root/edgeforager" "$dest"
  fi
done
if (( ! replay )); then
  ./edgeforager models list
  data="${EDGEFORAGER_HOME:-${ALPHALOCK_HOME:-}}"
  if [[ -z "$data" ]]; then
    data="$HOME/.edgeforager"
    if [[ ! -e "$data/profile.json" && -f "$HOME/.alphalock/profile.json" ]]; then
      data="$HOME/.alphalock"
    fi
  elif [[ "$data" == '~/'* ]]; then
    data="$HOME/${data:2}"
  fi
  if [[ -e "$data/profile.json" || -L "$data/profile.json" ]]; then
    echo "Existing profile preserved at $data/profile.json"
  elif (( bedrock )); then
    ./edgeforager setup --non-interactive --model bedrock-oss-20b --no-decision-model
  else
    ./edgeforager setup
  fi
fi
echo "Ready. See docs/rust-install.md for first use."
