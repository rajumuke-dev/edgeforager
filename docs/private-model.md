# Running with a private model

[Recorded Spark test, results and limits](privacy-evidence.md) · [Machine-readable evidence](private-model-run-2026-12-20.json)

EdgeForager can use a tool-capable model served by an operator on the same machine. The host relays chat requests from the agent inside OpenShell B to the local broker. The broker checks the advertised model alias and sends inference requests to a fixed IPv4 loopback endpoint. The name `external-openai` describes the server protocol and ownership. It does not select a cloud provider. The operator controls what the server does with prompts, caches, model weights and logs.

## Set up an operator endpoint

Use a dedicated operating-system account and a separate machine or VM for each confidentiality boundary. Install and review OpenShell and the OpenClaw sandbox image before introducing sensitive inputs. Keep the dashboard off on shared hosts. Its loopback listener has no user authentication.

1. Start the operator's server on `127.0.0.1`. It must support `GET /v1/models`, `POST /v1/chat/completions`, streaming and tool calls. Confirm the model ID and actual context limit. Disable external inference, telemetry, prompt logging and unrelated tools at the server. Restrict outbound access independently of the application.
2. Create `models.local.json` in the [active EdgeForager home](operations.md#existing-installations), normally `~/.edgeforager`. Set the directory to mode 0700. The following is a complete example for a fictional local server. Replace the alias, port, context length and owner-only key path with the server's settings. Omit `api_key_file` only if the server accepts the literal token `local`. Use a file owned by the service user with mode 0600. Never put live keys in the repository.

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

3. Confirm the entry with `./edgeforager models list`. Choose local-only delivery during setup. After setup select it with `./edgeforager models use fund-local`. The broker accepts a bare HTTP origin on 127.0.0.1 or localhost and normalizes localhost to 127.0.0.1. It rejects redirects and ignores environment proxies. The alias check cannot attest which weights were loaded.
4. To keep the test to one inference service, use the synthetic test below. For ordinary monitoring, leave `--live-decision` off for `run` and specify `--no-live-decision` for `watch`. The optional Nemotron specialist is a separate local service. Automatic spare-capacity studies require a managed model.

## Reproduce the checks

Run from the checkout. The offline suite uses loopback HTTP servers and synthetic markers. It needs no model, credentials or public feed.

```bash
python3 -B -m unittest discover -s tests -p test_private_model.py -v
```

The separate historical integration test runs OpenClaw on the host with sandboxed tools. It requires a local OpenShell gateway, the OpenShell plugin already installed in the dedicated analyst profile, and public Base access from the collector. It uses two temporary sandboxes, a temporary profile and fresh synthetic data. It does not load a live user profile, trading history or chat recipient. The default launches the installed Inkling 2 Mini server on port 18941, registers it as an operator endpoint, then stops that server. An operator can instead select an existing endpoint. In that case only the broker disconnects for the outage test. The operator's server stays running.

```bash
# Choose one. Adjust the catalog path for an upgraded installation.
python3 -B scripts/verify_private.py
python3 -B scripts/verify_private.py --endpoint ~/.edgeforager/models.local.json fund-local
```

A different model can fail the expected verdict or citation check even if the isolation tests would have passed. An incomplete run does not establish a pass. Keep raw output private. The script requests deletion of the two sandboxes it created and closes temporary directories on ordinary exit. Check for retained logs and sandbox resources after an interruption. File removal does not establish secure erasure.

## Additional isolation on DGX Spark

The [16-session benchmark](isolated-privacy.md) adds two network namespaces and tests ordinary and abrupt exits. It uses the bundled model definition for the locally installed Inkling 2 Mini. The `--endpoint` check above does not add those boundaries to your server. In the benchmark all 16 decisions were searchable in OpenClaw before cleanup, even though the literal markers were absent from the profile files we examined.

## What the operator must protect

- **The trusted host.** Host plugins, the local broker, model servers, dashboard and optional sender run outside the analyst sandbox. Monitor and restrict those processes at the OS or infrastructure layer. Use a separately controlled collector network for market access. Do not share a persistent analyst workspace between unrelated funds.
- **Local evidence.** Treat OpenClaw session files, sandbox workspaces, model caches, research cards, memory, audit data, source imports, backups and crash dumps as confidential. Use encrypted storage, access control and a retention policy. Exclude the directories from cloud sync and external log forwarding. Test recovery and deletion on the actual deployment.
- **Observable metadata.** The provider can see the market, two public sizes, request timing and source network. Live market selection and timing can reveal interests. Keep messaging disabled. Even a templated alert can reveal that an internal condition was met.
- **Limits of the test.** A literal marker check cannot rule out transformed information, side channels or other processes. The two runs use fresh sessions in one temporary analyst profile. They are a regression check for accidental carryover, not isolation between hostile tenants. A malicious host or a model service that forwards prompts is outside this test.

See the [architecture](../ARCHITECTURE.md) for the ordinary scan flow and the [OpenClaw OpenShell documentation](https://docs.openclaw.ai/gateway/openshell) for where plugins run.
