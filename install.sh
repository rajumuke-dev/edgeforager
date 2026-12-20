#!/usr/bin/env bash
# Install from a checkout on either a local Linux host or an SSH session.
set -euo pipefail
umask 077
ROOT="$(cd "$(dirname "$0")" && pwd)"
cd "$ROOT"
check=0 replay=0 bedrock=0 pyspark=0
extras=()
for option in "$@"; do
  case "$option" in
    --check) check=1 ;;
    --replay) replay=1 ;;
    --bedrock) bedrock=1; extras+=(bedrock) ;;
    --pyspark) pyspark=1; extras+=(pyspark) ;;
    --help|-h)
      echo 'Usage: ./install.sh [--check] [--replay] [--bedrock] [--pyspark]'
      echo '  --check    Read-only prerequisite check. No installation or model calls.'
      echo '  --replay   Skip OpenClaw, OpenShell and profile setup.'
      echo '  --bedrock  Install AWS support. New scan profiles select GPT-OSS 20B.'
      echo '  --pyspark  Install optional parallel replay support. Requires a full JDK 17+.'
      exit 0 ;;
    *) echo "Unknown option $option. See ./install.sh --help" >&2; exit 2 ;;
  esac
done

export PYTHONDONTWRITEBYTECODE=1
python3 -c 'import sys; sys.exit(0 if sys.version_info >= (3,11) else "Install Python 3.11 or newer.")'
if (( ! replay )); then
  for cli in openclaw openshell; do
    command -v "$cli" >/dev/null || { echo "Missing $cli. See docs/getting-started.md or use --replay." >&2; exit 1; }
    "$cli" --version
  done
  openshell status >/dev/null || { echo 'Start the OpenShell gateway and retry. See docs/getting-started.md.' >&2; exit 1; }
fi
if (( pyspark )); then
  python3 -c 'from src.spark_replay import check_java
try: check_java()
except ValueError as e: raise SystemExit(str(e))'
fi

python=python3
if [[ -f .venv/.edgeforager ]]; then python=.venv/bin/python; fi
if (( ${#extras[@]} )); then
  if (( ! check )); then
    if [[ ! -x .venv/bin/python ]]; then
      python3 -m venv .venv || { echo 'Install Python venv support and retry.' >&2; exit 1; }
    fi
    python=.venv/bin/python
    "$python" - "${extras[@]}" <<'PY'
import subprocess, sys, tomllib
with open("pyproject.toml", "rb") as f:
    extras = tomllib.load(f)["project"]["optional-dependencies"]
packages = [dep for name in sys.argv[1:] for dep in extras[name]]
subprocess.run([sys.executable, "-m", "pip", "install", *packages], check=True)
PY
    touch .venv/.edgeforager
  fi
  if (( bedrock )); then
    "$python" -c 'import botocore.session' || { echo 'Run ./install.sh --bedrock first.' >&2; exit 1; }
  fi
  if (( pyspark )); then
    "$python" -c 'from pyspark import SparkContext' || { echo 'Install with --pyspark first.' >&2; exit 1; }
  fi
fi
if (( ! replay )); then
  "$python" ./edgeforager models list
  if (( ! bedrock )); then
    "$python" - "$check" <<'PY'
import os, sys
from src.config import PROFILE_PATH, list_models, llama_server_path, load_profile
models = list_models("chat")
if sys.argv[1] == "1" and PROFILE_PATH.exists():
    selected = load_profile().active_chat_model
    models = [m for m in models if m["id"] == selected]
    if not models or models[0]["backend"] == "bedrock":
        raise SystemExit("Check the selected model with ./edgeforager models list. Use --check --bedrock for AWS.")
if any(m["backend"] == "external-openai" for m in models):
    print("Operator endpoint configured. Verify it is running before scanning.")
elif any(m["installed"] for m in models):
    server = llama_server_path()
    if not server.is_file() or not os.access(server, os.X_OK):
        raise SystemExit("Set EDGEFORAGER_LLAMA_SERVER to an executable llama-server or put it on PATH.")
else:
    raise SystemExit("No local chat model found. Check that all GGUF shards are present and nonempty. See docs/getting-started.md for local setup, --bedrock or --replay.")
PY
  fi
fi
if (( check )); then
  echo "Prerequisite check passed. Inference and credentials were not tested."
  exit 0
fi

mkdir -p "$HOME/.local/bin"
for name in edgeforager alphalock; do
  dest="$HOME/.local/bin/$name"
  if [[ ( -e "$dest" && ! -L "$dest" ) || ( "$replay" == 1 && -L "$dest" ) ]]; then
    echo "Keeping existing $dest. Use ./edgeforager in this checkout."
  else
    ln -sfn "$ROOT/edgeforager" "$dest"
  fi
done
if (( ! replay )); then
  profile_path="$("$python" -c 'from src.config import PROFILE_PATH; print(PROFILE_PATH)')"
  if [[ -f "$profile_path" ]]; then
    echo "Existing profile preserved at $profile_path"
  elif (( bedrock )); then
    ./edgeforager setup --non-interactive --model bedrock-oss-20b --no-decision-model
  else
    ./edgeforager setup
  fi
fi
echo "Ready. See docs/getting-started.md for the first run."
