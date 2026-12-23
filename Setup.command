#!/bin/sh
set -eu
export PATH="$HOME/.local/bin:$PATH:/opt/homebrew/bin:/usr/local/bin"
exe="$HOME/.local/share/edgeforager-live/edgeforager"
if [ ! -x "$exe" ]; then
    echo "Run Install.command first." >&2
    exit 1
fi
result=0
"$exe" live --setup || result=$?
if [ "$(uname -s)" = Darwin ] && [ -t 0 ]; then
    printf 'Press Return to close this window. '
    read -r _ || true
fi
exit "$result"
