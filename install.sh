#!/usr/bin/env bash
# Build in the checkout. Only --developer can start the user gateway.
set -euo pipefail
umask 077
root="$(dirname -- "$(readlink -f -- "${BASH_SOURCE[0]}")")"
cd "$root"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$HOME/.local/bin:$PATH"
check=0 developer=0 replay=0 bedrock=0 preview=0 port=18895
model=bedrock-oss-20b
for option in "$@"; do
  case "$option" in
    --check) check=1 ;;
    --developer) developer=1 preview=1 ;;
    --replay) replay=1 ;;
    --bedrock) bedrock=1 ;;
    --ergo) bedrock=1 model=bedrock-ergo ;;
    --preview) preview=1 ;;
    --preview=*) preview=1 port="${option#*=}" ;;
    --help|-h)
      echo 'Usage: ./install.sh [--check] [--replay | --bedrock | --ergo | --developer] [--preview[=PORT]]'
      echo '  --check    Check build and runtime tools without building or installing.'
      echo '  --replay   Build for offline use. Skip OpenClaw, OpenShell and profile setup.'
      echo '  --bedrock  Check AWS CLI v2 and select GPT-OSS 20B for a new live profile.'
      echo '  --ergo     Select Amazon Ergo 1.0 (global Bedrock routing) for a new profile.'
      echo '  --developer  Set up OpenShell under your home on Ubuntu EC2, then preview. No sudo.'
      echo '  --preview  Open public quotes without a wizard, AWS or an AI model. Optional =PORT.'
      exit 0 ;;
    *) echo "Unknown option $option. See ./install.sh --help" >&2; exit 2 ;;
  esac
done

if ! [[ "$port" =~ ^[1-9][0-9]{0,4}$ ]] || (( port > 65535 )); then
  echo "Choose a dashboard port from 1 to 65535." >&2
  exit 2
fi
if (( developer && bedrock )); then
  echo "--developer is for public quotes. Set up Bedrock separately." >&2
  exit 2
fi
if (( replay && (bedrock || preview) )); then
  echo "--replay is offline. Omit it for hosted setup or a live preview." >&2
  exit 2
fi
require_tool() {
  command -v "$1" >/dev/null || {
    if [[ "$1" == openshell ]] && (( public_only )); then
      echo "OpenShell is missing. On Ubuntu 24.04 x86_64 with KVM, run ./install.sh --developer to install it without sudo. See docs/ec2-developer.md." >&2
    else
      echo "Missing $1. See docs/rust-install.md." >&2
    fi
    exit 1
  }
}
# Match the launcher freshness check so --check catches outdated builds too.
public_only=0
if (( preview && ! bedrock )); then public_only=1; fi
binary=target/release/edgeforager
if (( ! public_only )) || [[ ! -x "$binary" ]] ||
   [[ -n "$(find rust src/assets Cargo.toml Cargo.lock config/replay -type f -newer "$binary" -print -quit)" ]]; then
  if (( public_only )) && ! command -v cargo >/dev/null; then
    echo "This checkout needs a build. Use the prebuilt Linux x86_64 package or ask the host owner to build it. See docs/ec2-developer.md." >&2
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
if (( developer && ! check )); then
  ./deploy/ec2/developer.sh
fi
if (( ! replay )); then
  for tool in timeout openshell; do require_tool "$tool"; done
  if (( ! public_only )); then
    require_tool openclaw
    openclaw --version
  fi
  if (( ! public_only )) && [[ ! -x /usr/bin/systemd-ask-password ]]; then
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
  if (( public_only )); then
    echo "OpenShell connected. No AWS or model access needed. Start with ./install.sh --preview"
  else
    echo "Tool checks passed. Model files and inference were not tested."
  fi
  exit 0
fi

start_preview() {
  echo "Open http://127.0.0.1:$port/ on this host. Stop with Ctrl+C."
  echo "Over SSH, forward the dashboard port with -L 127.0.0.1:$port:127.0.0.1:$port"
  exec ./edgeforager dashboard --preview --port "$port"
}
if (( public_only )); then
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
  data="${EDGEFORAGER_HOME:-}"
  if [[ -z "$data" ]]; then
    data="$HOME/.edgeforager"
  elif [[ "$data" == '~/'* ]]; then
    data="$HOME/${data:2}"
  fi
  if [[ -e "$data/profile.json" || -L "$data/profile.json" ]]; then
    echo "Existing profile preserved at $data/profile.json"
    if (( bedrock )); then echo "To change the saved model, run ./edgeforager models use $model"; fi
  elif (( bedrock )); then
    ./edgeforager setup --non-interactive --model "$model" --no-decision-model
  else
    ./edgeforager setup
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
