#!/usr/bin/env bash
# User-only native VM gateway for Linux installations. Called by install.sh.
set -euo pipefail
umask 077
cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")/../.."
export PATH="$HOME/.local/bin:$PATH"
connected() {
  timeout 15 openshell status -o json 2>/dev/null | grep -Eq '"status"[[:space:]]*:[[:space:]]*"connected"'
}
if command -v openshell >/dev/null && connected; then
  exit 0
fi
source /etc/os-release
if [[ "$ID" != ubuntu || "$VERSION_ID" != 24.04 || "$EUID" == 0 ]]; then
  echo "Automatic OpenShell installation requires a regular Ubuntu 24.04 login. Otherwise connect an existing OpenShell gateway." >&2
  exit 1
fi
case "$(uname -m)" in
  x86_64) arch=amd64 digest=569556584c17f2a4e79a99ccf2ab0699a513819f640913b204715966ff1d7384 ;;
  aarch64) arch=arm64 digest=9c16016e9d1857c99f09087af6bbf02424205b4e01cb6168a288ecaa810b489d ;;
  *) echo 'Automatic gateway setup supports x86_64 and ARM64.' >&2; exit 1 ;;
esac
systemctl --user show-environment >/dev/null || { echo "Use a normal SSH login with a systemd user session." >&2; exit 1; }
if [[ ! -c /dev/kvm || ! -w /dev/kvm ]] ||
   ! systemd-run --user --quiet --wait --pipe /usr/bin/test -w /dev/kvm; then
  if [[ ! -c /dev/kvm ]]; then
    echo "OpenShell needs KVM. Enable hardware virtualization on bare metal or nested virtualization on a supported VM." >&2
  elif id -nG "$(id -un)" | tr ' ' '\n' | grep -qx kvm; then
    echo "KVM membership is set, but your login or systemd session still lacks access." >&2
    echo "Close all sessions, including SSH tunnels, and log in again. See docs/ec2-developer.md." >&2
  else
    echo "Ask the host owner to grant $(id -un) membership in the kvm group on this instance." >&2
    echo "Sign out of all sessions and reconnect so your systemd user service gets the new group." >&2
  fi
  echo "Try recorded data now without KVM: ./edgeforager backtest --idea config/ideas/small-gap.json --holdout-from 2026-12-05T00:45:00Z --as-of 2026-12-05T00:47:00Z" >&2
  exit 1
fi

prefix="$HOME/.local/opt/edgeforager-openshell-0.1.12"
unit="$HOME/.config/systemd/user/openshell-gateway.service"
cli="$HOME/.local/bin/openshell"
if [[ ! "$cli" -ef "$prefix/usr/bin/openshell" ]] &&
   { command -v openshell >/dev/null || [[ -e "$cli" || -L "$cli" || -e "$unit" || -L "$unit" ]]; }; then
  echo "Existing OpenShell setup found. Reconnect it with openshell status and your gateway settings, then run ./install.sh --preview." >&2
  exit 1
fi
if [[ ! -x "$prefix/usr/bin/openshell" ]]; then
  echo "Installing OpenShell 0.1.12 in your home directory for live public quotes."
  mkdir -p "$HOME/.local/opt"
  temp=$(mktemp -d "$HOME/.local/opt/ef.XXXXXXXX")
  trap 'find "$temp" -depth -delete' EXIT
  curl -fsSL --proto '=https' --proto-redir '=https' --retry 2 \
    "https://github.com/ai-openshell/openshell/releases/download/v0.1.12/openshell_0.1.12-1_${arch}.deb" -o "$temp/openshell.deb"
  echo "$digest  $temp/openshell.deb" | sha256sum -c -
  dpkg-deb -x "$temp/openshell.deb" "$temp/extracted"
  mv -T "$temp/extracted" "$prefix"
fi
mkdir -p "$(dirname "$unit")" "$(dirname "$cli")"
if [[ ! -e "$cli" ]]; then ln -sT "$prefix/usr/bin/openshell" "$cli"; fi
if [[ ! -e "$unit" && ! -L "$unit" ]]; then
  sed -e 's|/usr/bin/openshell-gateway|%h/.local/opt/edgeforager-openshell-0.1.12/usr/bin/openshell-gateway|g' \
      -e 's/^After=default.target/After=network.target/' \
      -e '/^EnvironmentFile=/c\Environment=OPENSHELL_COMPUTE_DRIVER=vm OPENSHELL_BIND_ADDRESS=127.0.0.1' \
    "$prefix/usr/lib/systemd/user/openshell-gateway.service" > "$unit"
fi
systemctl --user daemon-reload
systemctl --user start openshell-gateway
for attempt in {1..20}; do
  if connected; then exit 0; fi
  if ss -Hltn 'sport = :17670' | grep -q '127.0.0.1:17670'; then
    if timeout 10 openshell gateway add --name openshell --local https://127.0.0.1:17670 && connected; then exit 0; fi
  fi
  sleep 1
done
echo "OpenShell did not connect. Check journalctl --user -u openshell-gateway -n 30." >&2
exit 1
