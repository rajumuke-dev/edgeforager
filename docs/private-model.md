# Running with a private model

EdgeForager can launch an installed GGUF model with `llama-server` or connect to an OpenAI-compatible service you operate on the same machine. Both routes use the [Rust host transport](../rust/analyst/model.rs). OpenClaw runs inside OpenShell B. The host forwards its requests and keeps the endpoint key out of B.

For a [Linux GPU or DGX Spark](linux-gpu.md), run `./install.sh --gpu` with an installed preset or use `./install.sh --gpu=/path/to/chat.gguf`.

## Which model should I choose?

We use Muse Glimmer 1.5 30B for research. It was more careful about drawing conclusions from a small sample. For quick checks, Inkling 2 Mini took about a third of the model time. [See the comparison](reports/2026-12-21-muse-vs-inkling.md) or [run it yourself](reports/README.md#repeat-the-comparison).

## Use a managed model

Check the paths in [config/models.json](../config/models.json) and set `EDGEFORAGER_LLAMA_SERVER` if the server binary lives elsewhere. Plain `--gpu` uses installed weights. Select `--gpu=starter` to fetch missing starter weights for a new profile. The catalog checks every expected GGUF shard for a nonempty file. A successful startup also requires enough memory and cooling headroom.

```bash
./edgeforager models list
./edgeforager resources
./edgeforager setup
```

For a study with Meta Muse Glimmer 1.5, use `./edgeforager research --model muse-glimmer-1.5-30b`. The preset expects a text-only Q4_K_M GGUF converted from [Meta’s 1.5 BF16 checkpoint](https://huggingface.co/meta-models/Muse-Glimmer-1.5-30B). Keep the original Muse Glimmer checkpoint separate. The preset uses the installed llama.cpp server with the model's native tool template and low reasoning effort. The study flag applies to both analyst and reviewer and leaves the saved profile unchanged.

Choose an installed model and **Local only** for notifications. To switch an existing profile, run `./edgeforager models use inkling-2-mini` if that model is installed. Restart any watcher. EdgeForager starts its own process on an ephemeral loopback port and stops that child on normal exit.

## Set up an operator endpoint

1. Start a tool-capable local server with `GET /v1/models` and `POST /v1/chat/completions`. Confirm the exact alias and context length. Streaming responses must finish with `data: [DONE]`.
2. Create `models.local.json` in the [active data directory](operations.md#existing-installations). Use a new model ID. Adapt the following example to your server.

```json
{
  "fund-local": {
    "role": "chat",
    "backend": "external-openai",
    "base_url": "http://127.0.0.1:8000",
    "api_key_file": "~/.config/edgeforager/model.key",
    "display_name": "Local research model",
    "alias": "research-model",
    "context_window": 20480,
    "max_tokens": 2048,
    "reasoning": false
  }
}
```

3. Use a regular key file owned by the account running EdgeForager with permissions `0600`. Omit the field if the server accepts the default bearer token `local`. Keep keys outside the checkout. The base URL must be a bare HTTP origin on `127.0.0.1` or `localhost` with a port. The host normalizes localhost to IPv4 loopback, ignores environment proxies and refuses redirects.
4. Run `./edgeforager models list`, then `./edgeforager models use fund-local` with an existing profile. Operator servers stay running when EdgeForager exits. The alias check confirms the advertised ID. You remain responsible for which weights are loaded, outbound connectivity, logging and caches.

To analyze the bundled historical Base quote with this endpoint, use a test profile with a paper size set. The model receives the selected profile's private context.

```bash
./edgeforager run --asset-class crypto --block 66205625 --model fund-local
```

## Reproduce the checks

The first two commands exercise local policy, model and protocol checks. The third requires a connected OpenShell gateway and the OpenClaw image. It starts a temporary loopback server, uses a synthetic profile and archived snapshot, requests a real OpenClaw tool call inside B and checks that the host and guest agree. It requires no model weights, cloud credentials or live market requests.

```bash
cargo test --release --locked --bin edgeforager analyst::
cargo test --release --locked --test analyst
cargo test --release --locked --test analyst -- --ignored
```

For a managed model and live network checks, see [integration tests](operations.md#integration-tests). The [older Spark experiment](privacy-evidence.md) and [16-session benchmark](isolated-privacy.md) document earlier Python configurations. Their results do not verify this Rust build or your endpoint.

## Protect local data

Keep the dashboard private and restrict access to host processes, OpenClaw state, model caches, sandboxes, backups and the EdgeForager data directory. Separate operating-system accounts and machines or VMs can help isolate unrelated users. Sandbox deletion cannot guarantee removal of every copy. Review the [trust boundaries](../ARCHITECTURE.md) before using sensitive data.
