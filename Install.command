#!/bin/sh
# Double-click on macOS or run ./Install.command on Linux.
set -eu
umask 077
cd "$(dirname "$0")"
export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH:/opt/homebrew/bin:/usr/local/bin"
binary=./edgeforager
if [ -f Cargo.toml ]; then
    binary=target/release/edgeforager
    if [ ! -x "$binary" ] || [ -d .git ] || [ -f .git ]; then
        cargo build --release --locked --bin edgeforager
    fi
fi
if ! "$binary" live --help >/dev/null; then
    echo "Cannot run this build. Choose the EdgeForager package for $(uname -s) $(uname -m)." >&2
    exit 1
fi
dest="$HOME/.local/share/edgeforager-live"
mkdir -p "$dest"
install -m 700 "$binary" "$dest/edgeforager"
echo "EdgeForager installed for $(uname -s) $(uname -m)."
echo "When ready, run ./Setup.command in this folder."
