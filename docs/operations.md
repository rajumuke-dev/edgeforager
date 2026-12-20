# Running EdgeForager

[Quick start](../README.md) · [Monitoring and alerts](#monitoring-and-alerts) · [Linux timers](#linux-timers) · [Integration tests](#integration-tests) · [Troubleshooting](#troubleshooting)

Run commands from the repository root. The [offline replay](../README.md#try-it-offline) works before you configure anything here.

## Existing installations

Existing AlphaLock checkouts can update the Git remote with `git remote set-url origin https://github.com/weijianzhg/edgeforager.git`. Use `./edgeforager dashboard` without repeating setup. The `alphalock` command remains an alias.

- Fresh installs use `~/.edgeforager/`. EdgeForager reuses an existing `~/.alphalock/` profile in place. When both contain profiles, `~/.edgeforager/` wins.
- `EDGEFORAGER_HOME` and `EDGEFORAGER_LLAMA_SERVER` take precedence over `ALPHALOCK_HOME` and `ALPHALOCK_LLAMA_SERVER`. Existing OpenClaw analyst and alert profiles keep their credentials and history.
- Existing `alphalock-scan.timer` and `alphalock-swarm.timer` installations can continue using the compatibility command. Keep only one set of timers enabled. To switch names, disable the old timers with `systemctl --user disable --now alphalock-swarm.timer alphalock-scan.timer`, let any running jobs finish, then follow [Linux timers](#linux-timers).

## Prepare the host

For a first install, see [DGX Spark and EC2 setup](getting-started.md). The steps below use local inference. For scans without local weights, see [Bedrock setup and data sharing](getting-started.md#amazon-bedrock). The local path needs Python 3.11+, OpenClaw, a running OpenShell gateway, a local chat model with tool support and network access to the [approved feeds](../policies/collector.yaml).

1. Check the model paths and `llama_server_bin` in [config/models.json](../config/models.json). The supplied paths reflect the reference machine. To override the server binary, set `EDGEFORAGER_LLAMA_SERVER` to its absolute path. Alternatively, [configure a local OpenAI-compatible endpoint](private-model.md).
2. Run the checks below. Confirm the gateway is connected. `READY` in the model list means the configured path exists. It does not test inference.
3. Run `./edgeforager setup` interactively. Select **Local only**, choose an installed model and enter paper balances. For Base, use exactly **0.07 or 0.70 WETH**. A blank or insufficient USDC balance prevents Base alerts.

```bash
./install.sh --check
openshell status
./edgeforager models list
./edgeforager resources
```

Setup saves the profile to `~/.edgeforager/profile.json`. Interactive setup can preserve existing research settings. **Non-interactive setup replaces the profile.** To change only delivery preferences, use `./edgeforager setup --alerts-only`.

The first scan can pull the OpenClaw and Python images. Each scan creates one fresh OpenClaw profile in B. Previous analyst profiles stay on disk. The host still writes filtered live `MEMORY.md` in the analyst workspace for compatibility. Review the [host and sandbox boundaries](../ARCHITECTURE.md) before using sensitive inputs.

## Check a market

```bash
./edgeforager run --asset-class crypto --live
./edgeforager dashboard --terminal
./edgeforager memory show
```

A live Base scan allows a five-minute alert window starting at the first quote. For example, a decision after 103 seconds gets a fresh quote just after the two-minute mark. Read the verdict, objection and next check on the card. The [local dashboard](http://127.0.0.1:18895/) is available while `./edgeforager dashboard` is running. Keep it private.

| Verdict | Meaning |
|---|---|
| `REVIEW` | The evidence and portfolio checks support human investigation. |
| `REJECT` | The analyst or a validation rule rejected the idea. Check the reasons on the card. |
| `EXPIRED` | The analyst considers the opportunity too old. |
| `INSUFFICIENT_EVIDENCE` | The available evidence could not support a conclusion. |

### Optional text screening

A single `run` uses deterministic triage by default. To use the local Nemotron 3.5 Decision 8B service, add `--live-decision`. The [broker](../src/broker.py) expects a separately provisioned service at `127.0.0.1:8091`, a user unit named `nemotron-decision.socket` and a key at `~/.config/nemotron-decision/api-key`. The installer supplies none of these.

```bash
./edgeforager run --asset-class commodities --live --live-decision
```

### Change the research rules

Inspect the current settings before making changes. The following example selects mean reversion, requires a catalyst and sets a minimum edge of 10 basis points (0.1%) and a minimum edge-to-cost ratio of 2.

```bash
./edgeforager config show --plugins
./edgeforager config edge --style mean_reversion --min-edge-bps 10 --min-ratio 2.0 --require-catalyst
```

To supply private trade history, positions or order book data, replace the paths below with local files. See the [file reader](../src/oms_bridge.py) for accepted fields. The command imports a copy under `~/.edgeforager/private_oms/`. Reimport to refresh it. Keep private files outside the checkout.

```bash
./edgeforager config connect --trades /path/to/trades.csv \
  --positions /path/to/oms.json --orderbook /path/to/orderbook.json
```

Switch the chat model with `./edgeforager models use nemotron-3.5-lightning` if its weights are installed. Restart any active watcher to load new research settings.

## Monitoring and alerts

Use one watcher at a time. This example stops after five cycles. Omit `--cycles 5` to keep scanning until interrupted. The watcher enables specialist screening by default for local profiles with the specialist enabled, so keep `--no-live-decision` if the [Nemotron service](#optional-text-screening) is unavailable.

```bash
./edgeforager watch --asset-class crypto --interval 300 --cycles 5 --no-live-decision
```

To review the historical record, run `./edgeforager memory show`. Repeated closing prices do not settle a live finding. [Research studies](research-vault.md) and replay outcomes stay separate from live decisions.

### Connect Telegram or WhatsApp

1. Run `./edgeforager setup --alerts-only` with an existing profile. Pick a detected OpenClaw account or link one. Telegram may need a private `/start` message. For WhatsApp, use **Linked devices** to scan the QR code.
2. Confirm the destination, especially for a group chat. Select a reminder or a summary of public facts. A setup test sends a real message if you opt in.
3. To stop external delivery, return to the same menu and select **Local only**. The watcher reads alert preferences between cycles.

The host excludes private sizes, holdings, rules, untrusted text and model commentary from alerts. The topic and timing can still reveal your interests. A gateway receipt records submission to the messaging service.

### Why was an alert withheld?

Check the dashboard for the last 24 hours of scan and delivery decisions. The [sender](../src/notifier.py) applies all relevant checks.

| Check | Default requirement |
|---|---|
| Review | Validated `REVIEW`, portfolio fit, positive modeled edge, medium or high conviction and a score of at least 70/100 |
| Freshness | Stocks and commodities expire after 20 minutes. Prediction events are watch-only. |
| Base confirmation | Sufficient paper USDC and a second qualifying price on the same route and size, after the decision and at least 60 seconds from the first quote. Dispatch must start within five minutes of the first quote and within 15 seconds of the second. |
| Repeat messages | No duplicate quote and a one-hour cooldown per topic and destination |

## Linux timers

The example user services expect a default profile, the local model configuration and `~/.local/bin/edgeforager`. Run `./install.sh` to create or replace both command symlinks. The installer starts interactive setup if the profile is missing. Review the [scan service](../deploy/systemd/edgeforager-scan.service) and its PATH before enabling it. It uses the watcher's default specialist screening.

### Scan Base every five minutes

Stop any foreground watcher first. The timer runs one cycle at a time and releases the managed model between scans. The five-minute alert deadline includes data collection, model startup after the first quote, research and confirmation. The lead may finish early. Longer runs can leave too little idle time for an automatic study.

```bash
mkdir -p ~/.config/systemd/user
install -m 0644 deploy/systemd/edgeforager-scan.* ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now edgeforager-scan.timer
systemctl --user list-timers edgeforager-scan.timer
```

### Use spare capacity on the Spark

With the scan timer running, the [optional research timer](research-vault.md#automatic-studies-on-the-spark) can start one study per new eligible live block. One OpenClaw lead can ask for help using the same local model. The live scanner has priority.

```bash
install -m 0644 deploy/systemd/edgeforager-swarm.* ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now edgeforager-swarm.timer
./edgeforager swarm
```

### Stop scheduled work

Disable the timers you enabled. A service already running can finish its current job.

```bash
systemctl --user disable --now edgeforager-swarm.timer
systemctl --user disable --now edgeforager-scan.timer
```

## Local privacy checks

Use the [endpoint guide](private-model.md) to run a synthetic pair through an operator-hosted model. The [isolated benchmark](isolated-privacy.md) runs a separate DGX Spark experiment with temporary profiles, two network namespaces and disabled delivery. Review its storage findings before introducing private data. Protect both the EdgeForager data directory and OpenClaw session databases, including copies in backups and swap.

To check the archived results offline, run the following from the repository root. The checker validates coverage and consistency. It does not execute a model or authenticate the original host.

```bash
python3 -B scripts/check_isolated_report.py docs/isolated-privacy-2026-12-20.json
```

## Integration tests

Pause other scans and studies and wait for active jobs to finish. Run `python3 -B scripts/verify_agent.py` to check the [full agent](../src/agent.py) using local Inkling 2 Mini, an available port 18971 and a running OpenShell gateway. It uses archived quotes, a temporary data directory and synthetic portfolios. It sends no alerts. During the first model request it samples the OpenClaw process and session database inside B. It records whether the agent previewed the limits and checks that sandbox and host rules agree, the verdict is correct, the supervisor denied a public request, a snapshot write failed and the sandbox was removed. These checks sample the running guest and test specific operations. They cannot establish the absence of other channels.

The [recorded replay with one lead per scan](openshell-agent-2026-12-20.json) used OpenShell 0.1.12, OpenClaw 2026.12.16 and local Inkling 2 Mini on the Spark. The two scans took 60.91 and 53.60 seconds including probes. This archived test measures processing time without waiting for a live confirmation. The analyst time includes the process probe. Total times include sandbox startup, checks and cleanup with a warm model. A live scan also depends on public feeds and machine load. A quote observed before the decision cannot authorize delivery. A new quote cannot extend the five-minute deadline.

A separate delegation check on the Spark used an empty workspace with a random value in `sample.txt`. The lead called `python3 -I /sandbox/worker.py ask 'Read /sandbox/workspace/sample.txt and return the exact string in that file.'` The helper read the file, and the lead returned the matching value. Both used the same local model inside B. This exercise explicitly requested help. Ordinary scans decide whether to delegate.

The following suites also contact public feeds. The [offline tests](../CONTRIBUTING.md#run-the-tests) need none of those services.

| Command | What it exercises | Local models |
|---|---|---|
| `./edgeforager verify --suite m1` | Paired public requests, private verdicts, blocked network access and a stopped model | Inkling 2 Mini |
| `./edgeforager verify --suite m1 --test-model-switch` | Also switches the chat model | Inkling 2 Mini and Nemotron 3.5 Lightning |
| `./edgeforager verify --suite m2` | Public collection, hostile input, denied operations and validation | Inkling 2 Mini and the Decision 8B service |
| `./edgeforager verify --suite demo` | Combined checks and a historical follow-up quote | Inkling 2 Mini and the Decision 8B service |

The demo previews its message locally. Adding `--send-alert` explicitly requests a **real** labeled historical message if opportunity details are enabled. It has a separate 45-point threshold and duplicate tracking.

Compare your results with the [recorded demo](verification-2026-12-20.md). The project includes the [sample quotes](../config/replay) used for replay. An optional larger archive is described in the [calibration study](base-calibration.md#reproduce-the-result).

## Troubleshooting

| Symptom | First check |
|---|---|
| Missing model or server | Compare `./edgeforager models list` with [model paths](../config/models.json) and check the server binary separately. |
| Sandbox fails to start | Check `openshell status` and gateway access to both the OpenClaw and Python images. |
| Broker port in use | Check for a watcher, scheduled scan or verification run using port 18890. |
| Model startup blocked | Inspect `./edgeforager resources` and the [resource limits](research-vault.md#memory-and-temperature). |
| No findings in the dashboard | A standalone backtest prints JSON. Run a live scan to create a research card. |

Private state defaults to `~/.edgeforager/`. Look in `state/cards/` for verdicts, `state/audit/` for evidence and `state/research/` for studies. Treat the entire directory as sensitive. `EDGEFORAGER_HOME` changes EdgeForager's data directory. OpenClaw profiles remain separate.
