# Run EdgeForager on a Linux GPU

If you already have a GPU-enabled `llama-server`, an installed [catalog model](../config/models.json) and a connected OpenShell gateway, open a terminal in EdgeForager and run

```bash
./install.sh --gpu
```

Have your own tool-capable GGUF chat model? Point directly at it. Replace the example path with your file. For a split model choose the first shard.

```bash
./install.sh --gpu="$HOME/Models/chat.gguf"
```

Open [Findings](http://127.0.0.1:18895/). A fresh profile has the [Polymarket and Kalshi watch](operations.md#prediction-market-price-alerts) with local alerts. Choose **Start research** for continuous scans, or use `./edgeforager watch --cycles 1` to record a baseline. For a single NVDA preview and model-backed research instead, pass `--no-starter` with `--gpu` on first setup. The analyst runs inside OpenShell and uses the local GPU through the host. Market feeds see requested symbols and topics. No AWS account or model API key is needed.

**Already using EdgeForager?** The installer preserves your profile, feeds and alert choices. To try a different model or keep an existing Telegram connection separate, first run `export EDGEFORAGER_HOME="$HOME/.edgeforager-gpu-trial"` in every terminal for this trial. Choose an unused directory. Research can send alerts if you reuse a paired profile.

## Prepare a new host

1. **Get the app.** Use the [source build prerequisites](rust-install.md) or extract a trusted Ubuntu 24.04 package for your architecture in an empty directory. The package includes the CLI. The installer can skip Rust, host OpenClaw and the setup wizard. OpenShell fetches the guest image on first use.
2. **Check your GPU.** Run `llama-server --list-devices`. On our DGX Spark the device is `CUDA0: NVIDIA GB10`. If the server lives outside your PATH, export `EDGEFORAGER_LLAMA_SERVER` with its absolute path in each session. EdgeForager starts a private server as needed. Leave other services alone.
3. **Choose weights.** Use a trusted chat GGUF with a tool template and enough context for the task. The custom preset uses 16,384 tokens. EdgeForager never downloads, moves or edits weights. On a shared Spark check `~/Models/README.md` and `~/Models/catalog.json` before adding weights. `./edgeforager models list` shows registered presets.
4. **Allow live collection.** A connected OpenShell gateway is reused. On Ubuntu 24.04 x86_64 and ARM64 a regular login with systemd user services and access to `/dev/kvm` can install the [pinned gateway](../deploy/openshell.sh) in its home automatically. Allow outbound HTTPS for the package, images and feeds. Other distributions need a working gateway first.

### Ubuntu package

With the archive and checksum in the current directory, run

```bash
archive="EdgeForager-Ubuntu-$(uname -m).tar.gz"
sha256sum -c "$archive.sha256" && test ! -e edgeforager && tar -xzf "$archive" && cd edgeforager
```

Use `aarch64` on Spark and `x86_64` on Intel or AMD Linux. To create a package, run `./deploy/ec2/package.sh` from a clean Git checkout on the matching Ubuntu host. Share the two files under `target/ec2/` through a trusted channel.

### If you need llama-server

Follow the [llama.cpp GPU build guide](https://github.com/ggml-org/llama.cpp/blob/master/docs/build.md) for your hardware. For NVIDIA with a compatible driver, CUDA toolkit, C++ compiler and CMake already installed, run these commands from the llama.cpp source directory. Then return to EdgeForager in the same terminal.

```bash
cmake -B build -DGGML_CUDA=ON
cmake --build build --config Release --target llama-server -j 4
export EDGEFORAGER_LLAMA_SERVER="$PWD/build/bin/llama-server"
"$EDGEFORAGER_LLAMA_SERVER" --list-devices
```

## Know what passed

- `./install.sh --check --gpu` checks a current build, device visibility, model files, available host memory, thermal limits and gateway connectivity. It skips installation, model loading and market requests. Include the same `=MODEL_ID` or `=/path/to/chat.gguf` option if needed.
- `./install.sh --gpu` loads the model and checks a streamed tool call with a synthetic question before showing quotes. On success a custom path is saved as `gpu-model.json` in the active data directory. Next time use just `--gpu`. With no saved model, the installer prefers the catalog default when installed, then the smallest installed local chat preset.
- In **Activity**, check the chosen model and feed status. A public quote alone verifies collection. Look for a research card in **Findings** after running a scan. **Connect Telegram** is optional. Follow the [private pairing guide](telegram.md) for phone alerts.
- To finish continuous research, select **Stop** and wait for cleanup. Press Ctrl+C in the dashboard terminal. If you installed a dedicated gateway for this trial, stop it separately with `systemctl --user stop openshell-gateway`.

## If setup stops

| Symptom | Next step |
|---|---|
| No GPU reported | Check the driver and the exact server binary with `--list-devices`. A CPU-only build cannot pass this check. |
| GPU visible but model fails to start | Check free device memory and try a smaller quantization. Host memory estimates do not guarantee that weights and context fit on the GPU. |
| Tool check fails | Use a chat model with streaming function calls and a compatible template. Try `./install.sh --gpu=inkling-2-mini` if installed. |
| KVM unavailable | Ask the host owner to enable virtualization and grant your login KVM access. Reconnect all sessions afterwards. [Replay a recording](getting-started.md#first-replay) in the meantime. |
| Existing gateway disconnected | Check `openshell status` and your user service. Reconnect the existing gateway before retrying. |
| Another model already selected | Use an isolated trial directory as above. Existing operator endpoints use the [private model guide](private-model.md). |
| No weights yet | With a connected gateway use `./install.sh --preview` for public quotes alone. |

For a remote GPU machine, forward the dashboard from your laptop with `ssh -L 127.0.0.1:18895:127.0.0.1:18895 YOUR_HOST`. Keep the session open. If the port is busy, use `--gpu --preview=18951` and change both tunnel ports and the browser URL to 18951.
