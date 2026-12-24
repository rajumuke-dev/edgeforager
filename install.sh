#!/usr/bin/env bash
# Install the desktop package. Linux GPU setup can also start a user gateway.
set -euo pipefail
umask 077
# The desktop installer is shared by macOS and Linux. No model or service setup.
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*)
    echo "Windows detected. Run Install.cmd in this folder (or install.ps1 from PowerShell)." >&2
    exit 1 ;;
esac
if (( $# == 0 )); then
  cd "$(dirname "${BASH_SOURCE[0]}")"
  export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$HOME/.local/bin:$PATH:/opt/homebrew/bin:/usr/local/bin"
  os_label="$(uname -s)"
  if [[ "$os_label" == Darwin ]]; then os_label="macOS"; fi
  arch_label="$(uname -m)"
  case "$arch_label" in
    x86_64) arch_label="x64" ;;
    aarch64|arm64) arch_label="arm64" ;;
  esac
  binary=./edgeforager
  if [[ -f Cargo.toml ]]; then
    binary=target/release/edgeforager
    if [[ ! -x "$binary" || -e .git ]]; then
      cargo build --release --locked --target-dir target --bin edgeforager
    fi
  fi
  if ! "$binary" live --help >/dev/null; then
    echo "Cannot run this build. Choose the EdgeForager package for $os_label ($arch_label)." >&2
    exit 1
  fi
  dest="$HOME/.local/share/edgeforager-live"
  mkdir -p "$dest"
  install -m 700 "$binary" "$dest/edgeforager"
  echo "EdgeForager installed for $os_label ($arch_label). Run ./setup.sh to start the guided setup wizard."
  exit 0
fi

# The OpenShell analyst and deployment options below are Linux-only.
if [[ "$(uname -s)" != Linux ]]; then
  echo "Use ./install.sh to install EdgeForager, then ./setup.sh to configure it."
  [[ "$1" == --help || "$1" == -h ]] && exit 0
  exit 2
fi
root="$(dirname -- "$(readlink -f -- "${BASH_SOURCE[0]}")")"
caller=$PWD
cd "$root"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$HOME/.local/bin:$PATH"
gpu=0 gpu_args=() setup_args=()
check=0 replay=0 bedrock=0 preview=0 port=18895
model=bedrock-oss-20b
for option in "$@"; do
  case "$option" in
    --analyst) ;;
    --no-starter) setup_args=(--no-starter) ;;
    --check) check=1 ;;
    --gpu) gpu=1 preview=1 ;;
    --gpu=?*)
      gpu=1 preview=1
      selected="${option#*=}"
      if [[ "$selected" == *.gguf && "$selected" != /* && "$selected" != '~/'* ]]; then
        selected="$caller/$selected"
      fi
      gpu_args=("$selected") ;;
    --replay) replay=1 ;;
    --bedrock) bedrock=1 ;;
    --ergo) bedrock=1 model=bedrock-ergo ;;
    --preview) preview=1 ;;
    --preview=*) preview=1 port="${option#*=}" ;;
    --help|-h)
      echo 'Run ./install.sh to install EdgeForager, then ./setup.sh to configure it.'
      echo 'Linux options for the full analyst and deployment workflows'
      echo '  --analyst  Build and set up the OpenShell analyst.'
      echo '  --no-starter  Skip the Polymarket and Kalshi example on first analyst setup.'
      echo '  --check    Check build and runtime tools without building or installing.'
      echo '  --replay   Build for offline use. Skip OpenClaw, OpenShell and profile setup.'
      echo '  --bedrock  Check AWS CLI v2 and select GPT-OSS 20B for a new live profile.'
      echo '  --ergo     Select Amazon Ergo 1.0 (global Bedrock routing) for a new profile.'
      echo '  --gpu      Verify a local GPU model and preview live quotes. Optional =MODEL_ID or =/path/to/chat.gguf.'
      echo '  --preview  Open public quotes without a wizard, AWS or an AI model. Optional =PORT.'
      exit 0 ;;
    *) echo "Unknown option $option. See ./install.sh --help" >&2; exit 2 ;;
  esac
done

if ! [[ "$port" =~ ^[1-9][0-9]{0,4}$ ]] || (( port > 65535 )); then
  echo "Choose a dashboard port from 1 to 65535." >&2
  exit 2
fi
if (( gpu && (bedrock || replay) )); then
  echo "--gpu uses a local model. Omit --ergo, --bedrock and --replay." >&2
  exit 2
fi
if (( replay && (bedrock || preview) )); then
  echo "--replay is offline. Omit it for hosted setup or a live preview." >&2
  exit 2
fi
require_tool() {
  command -v "$1" >/dev/null || {
    if [[ "$1" == openshell ]] && (( gpu )); then
      echo "OpenShell is missing. Run the same GPU command without --check for user installation on Ubuntu 24.04 with KVM. See docs/linux-gpu.md." >&2
    elif [[ "$1" == openshell ]] && (( lightweight )); then
      echo "A public preview needs a connected OpenShell gateway. See docs/getting-started.md#prepare-for-analyst-scans." >&2
    else
      echo "Missing $1. See docs/rust-install.md." >&2
    fi
    exit 1
  }
}
# Match the launcher freshness check so --check catches outdated builds too.
lightweight=0
if (( preview && ! bedrock )); then lightweight=1; fi
binary=target/release/edgeforager
needs_build=0
if [[ ! -x "$binary" ]] ||
   [[ -n "$(find rust src/assets Cargo.toml Cargo.lock config/replay -type f -newer "$binary" -print -quit)" ]]; then
  needs_build=1
fi
if (( ! lightweight || needs_build )); then
  if (( lightweight )) && ! command -v cargo >/dev/null; then
    echo "This checkout needs a build. Use the prebuilt Ubuntu package for your architecture or ask the host owner to build it. See docs/ec2-developer.md." >&2
    exit 1
  fi
  for tool in cargo rustc cc ar cmake; do require_tool "$tool"; done
  minimum=1.94.1
  version="$(rustc --version | cut -d' ' -f2)"
  if [[ "$(printf '%s\n' "$minimum" "$version" | sort -V | head -n1)" != "$minimum" ]]; then
    echo "Install Rust $minimum or newer for the locked dependencies (found $version)." >&2
    exit 1
  fi
  cargo --version
fi
if (( gpu )); then
  if (( check && needs_build )); then
    echo "GPU checks need a current CLI. Run ./install.sh --gpu to build or use a prebuilt package." >&2
    exit 1
  fi
  # Fail before provisioning a gateway if the machine cannot run the model.
  if ! report=$(./edgeforager models gpu -- "${gpu_args[@]}" 2>&1 >/dev/null); then
    echo "$report" >&2
    exit 1
  fi
  if (( check )); then
    echo "$report" >&2
  else
    ./deploy/openshell.sh
  fi
fi
if (( ! replay )); then
  for tool in timeout openshell; do require_tool "$tool"; done
  if (( ! lightweight )); then
    require_tool openclaw
    openclaw --version
  fi
  if (( ! lightweight )) && [[ ! -x /usr/bin/systemd-ask-password ]]; then
    echo "Optional Telegram pairing needs systemd-ask-password on this host." >&2
  fi
  openshell --version
  # OpenShell 0.1.12 also returns success when no gateway is registered.
  if ! timeout 15 openshell status -o json | grep -Eq '"status"[[:space:]]*:[[:space:]]*"connected"'; then
    echo "OpenShell is not connected. Check openshell status or use --replay." >&2
    echo "For a new local gateway, run systemctl --user start openshell-gateway then register it once:" >&2
    echo "openshell gateway add --name openshell --local https://127.0.0.1:17670" >&2
    exit 1
  fi
  if (( bedrock )); then
    require_tool aws
    [[ "$(aws --version 2>&1)" == aws-cli/2.* ]] || { echo "Install AWS CLI v2 for Bedrock." >&2; exit 1; }
    if ! AWS_PAGER="" timeout 15 aws sts get-caller-identity >/dev/null 2>&1; then
      echo "Cannot verify AWS identity. Check the instance role or AWS_PROFILE. For SSO, run aws sso login --profile YOUR_PROFILE." >&2
      if (( check )); then exit 1; fi
      echo "Continuing with public data only. Hosted analysis will need AWS access." >&2
    else
      echo "AWS identity verified. Model access still requires a billable probe."
    fi
  fi
fi
if (( check )); then
  if (( gpu )); then
    echo "GPU and gateway detected. Start with ./install.sh --gpu using the same model option to verify a local tool call."
  elif (( lightweight )); then
    echo "OpenShell connected. No AWS or model access needed. Start with ./install.sh --preview"
  else
    echo "Tool checks passed. Model files and inference were not tested."
  fi
  exit 0
fi

data="${EDGEFORAGER_HOME:-$HOME/.edgeforager}"
if [[ "$data" == '~/'* ]]; then data="$HOME/${data:2}"; fi
start_preview() {
  echo "Open http://127.0.0.1:$port/ on this host. Stop with Ctrl+C."
  echo "Over SSH, forward the dashboard port with -L 127.0.0.1:$port:127.0.0.1:$port"
  exec ./edgeforager dashboard --preview --port "$port"
}
if (( gpu )); then
  model=$(./edgeforager models gpu --verify -- "${gpu_args[@]}")
  if [[ ! -e "$data/profile.json" && ! -L "$data/profile.json" ]]; then
    feeds=()
    if (( ${#setup_args[@]} )) && [[ ! -e "$data/collection.json" ]]; then
      feeds=(--markets stocks --stocks NVDA --hacker-news false --rss "")
    fi
    ./edgeforager setup --non-interactive --model "$model" --no-decision-model "${setup_args[@]}" "${feeds[@]}"
  fi
  echo "Local GPU model ready · $model. Select Start research on the dashboard when ready."
  start_preview
fi
if (( lightweight )); then
  echo "Public preview · no profile setup, AWS sign-in or model requests."
  start_preview
fi

cargo build --release --locked --target-dir "$root/target" --bin edgeforager
mkdir -p "$HOME/.local/bin"
dest="$HOME/.local/bin/edgeforager"
if [[ -L "$dest" || -e "$dest" ]]; then
  if [[ ! "$dest" -ef "$root/edgeforager" ]]; then
    echo "Keeping existing $dest. Use $root/edgeforager to run this checkout."
  fi
else
  ln -sT "$root/edgeforager" "$dest"
fi
if (( ! replay )); then
  ./edgeforager models list
  if [[ -e "$data/profile.json" || -L "$data/profile.json" ]]; then
    echo "Existing profile preserved at $data/profile.json"
    if (( bedrock )); then echo "To change the saved model, run ./edgeforager models use $model"; fi
  elif (( bedrock )); then
    ./edgeforager setup --non-interactive --model "$model" --no-decision-model "${setup_args[@]}"
  else
    ./edgeforager setup "${setup_args[@]}"
  fi
fi
if (( preview )); then
  echo "For phone alerts, run ./edgeforager alerts pair --qr in another terminal with the same profile."
  start_preview
fi
if (( replay )); then
  echo "Ready for offline replay. See docs/rust-install.md."
else
  echo "First look without inference: ./install.sh --preview"
fi
