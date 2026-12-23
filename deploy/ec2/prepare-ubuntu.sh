#!/usr/bin/env bash
# For a dedicated, fresh Ubuntu 24.04 x86_64 instance with nested virtualization.
# Run as the login user. No cloud infrastructure, inbound rules or model calls.
set -euo pipefail
cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")/../.."
source /etc/os-release
if [[ "$ID" != ubuntu || "$VERSION_ID" != 24.04 || "$(uname -m)" != x86_64 || "$EUID" == 0 ]]; then
  echo "Use an unprivileged login on Ubuntu 24.04 x86_64." >&2
  exit 1
fi
[[ -c /dev/kvm ]] || { echo "Missing /dev/kvm. Enable EC2 nested virtualization on a supported instance." >&2; exit 1; }
systemctl --user show-environment >/dev/null || { echo "Log in with a systemd user session." >&2; exit 1; }
export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"
if [[ "${1:-}" != --install || $# -gt 2 || ( $# == 2 && "$2" != --preview ) ]]; then
  echo "Run $0 --install on a dedicated host to install build tools, AWS CLI, Node, OpenClaw and OpenShell."
  echo "Add --preview for public data only, without AWS CLI, Node or OpenClaw."
  echo "Uses sudo for system packages and KVM membership. Starts a user gateway on loopback."
  exit 2
fi
preview=0
if [[ "${2:-}" == --preview ]]; then preview=1; fi
temp=$(mktemp -d)
trap 'test -n "$temp" && find "$temp" -depth -delete' EXIT
fetch() {
  curl -fsSL --proto '=https' --proto-redir '=https' --retry 2 "$1" -o "$temp/$2"
  printf '%s  %s\n' "$3" "$temp/$2" | sha256sum -c -
}
if ! sudo apt-get update -qq; then
  echo "Host preparation needs sudo and package access. Without sudo, ask the host owner for a connected OpenShell gateway and use the prebuilt package. See docs/ec2-developer.md." >&2
  exit 1
fi
sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y build-essential cmake curl unzip git xz-utils ca-certificates
if ! id -nG "$(id -un)" | tr ' ' '\n' | grep -qx kvm; then
  sudo usermod -aG kvm "$(id -un)"
fi
if (( ! preview )) && ! command -v aws >/dev/null; then
  fetch https://awscli.amazonaws.com/awscli-exe-linux-x86_64-2.44.5.zip aws.zip 3a82acac31f98f4d89e09ac9d2ced10ec21a1092608d433f5b4949bac2688aa5
  unzip -q "$temp/aws.zip" -d "$temp"
  sudo "$temp/aws/install"
fi
if ! command -v cargo >/dev/null; then
  base=https://static.rust-lang.org/rustup/dist/x86_64-unknown-linux-gnu
  checksum=$(curl -fsS "$base/rustup-init.sha256" | cut -d' ' -f1)
  fetch "$base/rustup-init" rustup-init "$checksum"
  chmod +x "$temp/rustup-init"
  "$temp/rustup-init" -y --profile minimal --default-toolchain 1.100.1
fi
if (( ! preview )) && ! command -v openclaw >/dev/null; then
  if ! command -v node >/dev/null; then
    node=node-v26.15.1-linux-x64
    fetch "https://nodejs.org/dist/v26.15.1/$node.tar.xz" node.tar.xz 382e7f8a496c242fcfa2063d23d7904cb5b0629a6cb059e26548f047511e41ae
    mkdir -p "$HOME/.local"
    tar -xJf "$temp/node.tar.xz" -C "$HOME/.local" --strip-components 1
  fi
  npm install --prefix "$HOME/.local" -g openclaw@2026.12.16 --no-fund --no-audit
fi
if ! command -v openshell >/dev/null; then
  fetch https://github.com/ai-openshell/openshell/releases/download/v0.1.12/openshell_0.1.12-1_amd64.deb openshell.deb 569556584c17f2a4e79a99ccf2ab0699a513819f640913b204715966ff1d7384
  sudo dpkg -i "$temp/openshell.deb"
fi
if ! systemd-run --user --quiet --wait --pipe /usr/bin/test -w /dev/kvm; then
  echo "KVM group added. Sign out of all sessions and back in, then rerun $0 $*." >&2
  exit 1
fi
mkdir -p "$HOME/.config/openshell"
envfile="$HOME/.config/openshell/gateway.env"
if [[ ! -e "$envfile" && ! -L "$envfile" ]]; then
  printf '%s\n' OPENSHELL_COMPUTE_DRIVER=vm OPENSHELL_BIND_ADDRESS=127.0.0.1 > "$envfile"
fi
systemctl --user daemon-reload
systemctl --user start openshell-gateway
if ! openshell status -o json | grep -Eq '"status"[[:space:]]*:[[:space:]]*"connected"'; then
  openshell gateway add --name openshell --local https://127.0.0.1:17670
fi
./install.sh --check --preview
echo "Ready to collect public quotes with ./install.sh --preview"
if (( ! preview )); then
  echo "Optional Bedrock identity check: ./install.sh --check --ergo"
fi
