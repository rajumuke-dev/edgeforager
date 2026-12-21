#!/usr/bin/env bash
# User-only installation. The caller passes --check to prohibit writes and downloads.
set -euo pipefail
umask 077
cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")/../.."
export PATH="$HOME/.local/bin:$PATH"
check=0
if [[ "${1:-}" == --check ]]; then check=1; shift; fi

die() { echo "$*" >&2; exit 1; }
matches() { [[ "$(sha256sum < "$1" | cut -d' ' -f1)" == "$2" ]]; }
download() {
  local url=$1 file=$2 digest=$3
  echo "Downloading ${url##*/}" >&2
  curl -q --fail --location --proto '=https' --proto-redir '=https' --retry 3 \
    --connect-timeout 20 --progress-bar --output "$file" "$url"
  matches "$file" "$digest" || die "Checksum mismatch for ${url##*/}. Nothing from this download was installed."
}
space() {
  local available
  available=$(df -PB1 "$1" | awk 'END {print $4}')
  (( available >= $2 )) || die "Free at least $3 GB on the filesystem containing $1 and retry."
}
probe() {
  local devices
  devices=$(timeout 15 "$1" --list-devices 2>&1) || die "Cannot start $1. Check your GPU driver or set EDGEFORAGER_LLAMA_SERVER. See docs/linux-gpu.md."
  grep -Eq '^[[:space:]]*(CUDA|ROCm|Vulkan|SYCL|HIP)[0-9]+:' <<< "$devices" ||
    die "No GPU visible to $1. Check the driver and llama.cpp backend. See docs/linux-gpu.md."
}

# Never overwrite an existing runtime, including a dangling symlink.
install_server() {
  local server link prefix platform runtime_sha server_sha base name
  server=$(./edgeforager models server)
  if command -v -- "$server" >/dev/null; then
    probe "$server"
    echo "Using installed $server" >&2
    return
  fi
  [[ -z "${EDGEFORAGER_LLAMA_SERVER+x}" ]] || die "Check EDGEFORAGER_LLAMA_SERVER. The specified binary is unavailable."
  link="$HOME/.local/bin/llama-server"
  prefix="$HOME/.local/opt/edgeforager-llama-b13581"
  [[ ! -e "$link" && ! -L "$link" ]] || die "Existing $link needs attention. No files changed."
  if [[ ! -e "$prefix" && ! -L "$prefix" ]]; then
    source /etc/os-release
    [[ "$ID" == ubuntu && "$VERSION_ID" == 24.04 ]] || die "Automatic CUDA setup supports Ubuntu 24.04. See docs/linux-gpu.md for other hosts."
    case "$(uname -m)" in
      aarch64)
        platform=13.5-arm64
        runtime_sha=0463c1928452e8ae8628a441f600e2ff3376225f14ea3c8fa00f215d7aec1def
        server_sha=336929b1c08e9822b613c1ed101d0a0303cc657e8e24caf53ec0094d789eb757 ;;
      x86_64)
        platform=12.8-x64
        runtime_sha=733149affee1d6072a28751c5a378d28433dd738de9ee9713bd1f171cfdbab86
        server_sha=0c0cf77d16195e8e76b9b0157e44605d478d938d6b63a471dbc29129804846cd ;;
      *) die "Automatic CUDA setup requires x86_64 or ARM64." ;;
    esac
    timeout 10 nvidia-smi -L 2>/dev/null | grep -q '^GPU ' || die "NVIDIA GPU unavailable. Check nvidia-smi and the host driver first."
    (( ! check )) || die "Missing llama-server. Omit --check to install a verified local CUDA build (up to 850 MB download)."
    mkdir -p "$HOME/.local/opt"
    space "$HOME/.local/opt" 2200000000 2.2
    temp=$(mktemp -d "$HOME/.local/opt/ef-llama.XXXXXXXX")
    mkdir "$temp/bin"
    base=https://github.com/ggml-org/llama.cpp/releases/download/b13581
    name="llama-b13581-bin-ubuntu-cuda-$platform.tar.gz"
    download "$base/$name" "$temp/server.tar.gz" "$server_sha"
    download "$base/cudart-$name" "$temp/runtime.tar.gz" "$runtime_sha"
    for archive in server runtime; do
      tar --no-same-owner --strip-components=1 -xzf "$temp/$archive.tar.gz" -C "$temp/bin"
    done
    probe "$temp/bin/llama-server"
    mv -Tn "$temp/bin" "$prefix"
    [[ ! -e "$temp/bin" ]] || die "Another installation created $prefix. Retry."
  else
    probe "$prefix/llama-server"
  fi
  (( ! check )) || die "Missing $link. Omit --check to link the installed server."
  mkdir -p "$HOME/.local/bin"
  ln -sT "$prefix/llama-server" "$link"
  echo "Ready at $link" >&2
}

install_model() {
  local file=$HOME/Models/Projects/Qwen3.5-4B-Q4_K_M/Qwen3.5-4B-Q4_K_M.gguf
  local digest=00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4
  local base=https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/e87f176479d0855a907a41277aca2f8ee7a09523
  if [[ -e "$file" || -L "$file" ]]; then
    echo "Verifying existing Qwen 3.5 4B weights…" >&2
    [[ -f "$file" ]] && matches "$file" "$digest" || die "Unexpected file at $file. Left untouched. Choose a trusted GGUF with --gpu=PATH."
  else
    (( ! check )) || die "Missing Qwen 3.5 4B. Omit --check to download 2.74 GB or pass --gpu=PATH."
    mkdir -p "${file%/*}"
    space "${file%/*}" 2800000000 2.8
    weights=$(mktemp "${file%/*}/.edgeforager.XXXXXXXX")
    download "$base/${file##*/}" "$weights" "$digest"
    # Publish only the complete verified file, without replacing a concurrent install.
    ln -T "$weights" "$file"
  fi
  printf '%s\n' "$file"
}

temp='' weights=''
cleanup() {
  if [[ -n "$temp" ]]; then find "$temp" -depth -delete; fi
  if [[ -n "$weights" ]]; then rm -f -- "$weights"; fi
}
trap cleanup EXIT
(( $# <= 1 )) || die "Unexpected starter arguments."
case "${1:-}" in
  '') install_server ;;
  --model) install_model ;;
  *) die 'Unexpected starter option.' ;;
esac
