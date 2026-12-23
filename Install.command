#!/bin/sh
# Double-click on macOS or run ./Install.command on Linux.
set -eu
umask 077
cd "$(dirname "$0")"
export PATH="$HOME/.local/bin:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
binary=./edgeforager
if [ -f Cargo.toml ]; then
    binary=target/release/edgeforager
    if [ ! -x "$binary" ] || [ -d .git ] || [ -f .git ]; then
        cargo build --release --locked --bin edgeforager
    fi
fi
dest="$HOME/.local/share/edgeforager-live"
mkdir -p "$dest"
cp -R config "$dest/"
install -m 700 "$binary" "$dest/edgeforager"
echo "Installed. Run $dest/edgeforager live to start again."
exec "$dest/edgeforager" live --setup
