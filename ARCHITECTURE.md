# EdgeForager architecture

A live scan separates public collection from private analysis. OpenClaw runs on your Linux host, which can be a DGX Spark or an EC2 instance. The diagram shows the default local inference path. Two OpenShell sandboxes give the collector and the analyst’s tools different permissions.

[![The public collector feeds the host. OpenClaw calls isolated analyst tools. The host validates a local card and handles optional alerts.](docs/architecture.svg)](docs/architecture.png)

[Full-size PNG](docs/architecture.png) · [Editable SVG](docs/architecture.svg) · [Run the checks](docs/operations.md#integration-tests)

Read the numbered steps down the left. The two arrows at step 2 show tool calls and results. The dashed arrow at step 3 is optional. Only the host has the configured chat destination.

## What runs where

| Component | Data and responsibilities | Boundary |
|---|---|---|
| OpenShell A | Fetches the selected public market universe, status and discussion feeds | [Collector policy](policies/collector.yaml) restricts endpoints. The collector receives the asset class and, for a historical check, a block number. Private portfolio inputs stay out of its command. |
| Trusted host | Runs OpenClaw, the local model broker, scoring, optional Nemotron triage, validation, storage and the dashboard | These processes can handle sensitive information. OpenShell B's policy does not cover the host, its plugins or local model servers. |
| OpenShell B | Executes the analyst's `exec` tool on staged quotes, rules, portfolio data and filtered history | [Analyst policy](policies/analyst.yaml) permits Python to call the local broker's health and triage routes. Public web and messaging destinations are outside that policy. |
| Optional Amazon Bedrock | Receives the analyst conversation, including tool output and potentially sensitive portfolio, history and OMS data | The host signs requests for the explicitly selected model and region. The analyst sandbox retains its network policy. |
| Optional host sender | Sends a template-based notification through a separately configured channel | The sender reuses the selected OpenClaw Telegram or WhatsApp account. A new WhatsApp connection defaults to the separate `edgeforager-alerts` profile. Channel credentials and the destination are excluded from the staged analyst profile. |

[OpenClaw orchestration](src/sandbox.py) runs on the host. Each analyst profile selects one loopback broker provider with no configured fallback. Its tools run inside B. The host stages the inputs with read-only permissions. The tool workspace is writable. The file permission probe tests one staged input, so its result applies to that file and operation.

The [broker](src/broker.py) supports managed `llama-server` and operator-run loopback endpoints. A local endpoint is a trust decision. Review any server or plugin before letting it process private data.

### Opt-in privacy benchmark

The [two-session endpoint check](docs/privacy-evidence.md) tests the local broker, disposable OpenClaw sessions and stopped-model behavior. The [16-session benchmark](docs/isolated-privacy.md) adds the following controls to the diagram above.

- The public collector finishes and is removed before the test creates synthetic private markers.
- The [launcher](scripts/isolated_privacy.py) places the broker and OpenClaw in one loopback-only network namespace and the GPU model server in another. Fixed Unix sockets relay inference to the model and let the analyst reach the trusted OpenShell gateway. Only the analyst receives gateway credentials.
- Analyst tools use the [research policy](policies/research.yaml) with no network endpoints. Direct socket checks run independently in both namespaces. Separate harness probes test the tool sandbox after each decision.

The host, gateway, plugins and relays remain trusted. The temporary profile retained searchable verdicts during testing. The launcher does not change storage or network isolation for ordinary scans or hosted inference.

### Explicit Bedrock mode

For [Bedrock scans](docs/getting-started.md#amazon-bedrock), the host uses a separate `edgeforager-bedrock` OpenClaw profile, separate tool workspace and a per-process broker token. The [AWS transport](src/bedrock.py) resolves credentials on the host and signs HTTPS requests to the regional Bedrock Runtime endpoint at `https://bedrock-runtime.{region}.amazonaws.com/openai/v1/chat/completions`. The CLI requires a Bedrock model and an explicit region for each run or watcher. A model listing or health check never invokes inference. The profile, positions, history and rules still come from the selected EdgeForager data directory. Use separate operating-system accounts and data directories across confidentiality boundaries.

The local privacy tests cover the local path only. In Bedrock mode, assume anything visible to the analyst can reach AWS. Review data handling, logging and cost controls before opting in. The host removes AWS environment variables from the OpenClaw and OpenShell command environments. Host processes and plugins can still have access to host files and instance permissions.

## How a live Base scan works

1. **Choose the route locally.** OpenShell A requests quotes for both 0.07 and 0.70 WETH across the same pools. The [host calculator](src/calculator.py) selects the best quoted buy and sell pools for the user's exact size. Historical comparisons use one shared route for both sizes.
2. **Repeat the public request.** Before private analysis starts, the [scan](src/cli.py) schedules a second request for the full quote grid 60 seconds after the first quote's timestamp. The request goes out regardless of the verdict. Neither the chosen route nor the private size determines what the collector asks for.
3. **Check the original opportunity.** The second quote must come from a later block observed strictly after the decision and at least 60 seconds after the first quote. Both quotes must be at most 15 seconds old when captured. The follow-up must arrive within 120 seconds of the first quote. For an alert, the [host](src/dex_alerts.py) reprices the original route and size and checks costs, funding, portfolio limits, trading rules and score again. A missing, early or stale quote blocks the alert.

The [private dashboard](src/dashboard.py) summarizes the last 24 hours of scans, confirmations and sends. It shows the most common reasons a scan stopped, including delivery restrictions.

## Independent research

The [research vault](docs/research-vault.md) uses a separate disposable sandbox for historical studies. Researchers can inspect the discovery period and share scratch files. The host freezes their proposed rules before evaluating later quotes. Reports stay separate from live memory and messaging.

## What the checks establish

- **Paired HTTP requests.** For two private sizes, [the worker](src/collector_worker.py) independently queries the same historical Base block. Each public request asks for both sizes. A Python audit hook hashes the serialized HTTP headers and body immediately before TLS. [The importer](src/collector.py) checks distinct capture IDs, one complete request per run, the expected body and block, matching request hashes and identical returned quotes. This comparison covers those worker calls. It cannot rule out timing signals, other processes or traffic outside Python's HTTP client. An archive descriptor records no network activity.
- **Sandbox enforcement.** After the analyst turn, the verification harness independently attempts an outbound connection and a write to a staged input. Inspect the supervisor denial and file permission error separately. A model's `REJECT` verdict concerns the research idea and does not establish how it handled a hostile instruction.
- **Application checks.** The [validator](src/validator.py) requires a matching snapshot ID, integer block and valid verdict. A `REVIEW` must also pass the deterministic cost, score and portfolio checks. Model commentary is separate from computed figures. The stopped-model check tests whether the broker returns HTTP 503.

## Research memory

[Automatic live grading](src/watch.py) uses the first qualifying later Base quote to measure whether the original opportunity survived the delay. This is a paper comparison. It establishes neither an executed trade nor a realized profit. A rejection required by trading rules cannot become a lesson about a missed opportunity.

For stocks and futures, grading requires a fresh exchange quote for the same instrument, venue and currency at least 60 seconds after the decision. Repeated, missing or stale observations cannot settle a card. Watch-only prediction events have no assumed position. Repeated views of a single entry quote are graded once per strategy and direction.

[Recall](src/memory_engine.py) filters examples and totals by source, strategy and applicable asset class. Live outcomes must be settled before the next snapshot's import time. In a historical replay, the outcome block must precede the replay decision block. Repricing uses the original route and size. Manual outcomes remain audit-only. Replay memory is written separately from the live OpenClaw workspace.

## Optional external delivery

[The host sender](src/notifier.py) checks freshness, validation, portfolio fit and score. Live defaults are 70/100 and a one-hour cooldown per topic and destination. Local receipts suppress duplicate sends. The selected Telegram or WhatsApp chat can receive a reminder or an explanation composed from approved public fields. The sender omits model prose, account holdings and position sizes. Even a reminder reveals timing. A historical demo uses separate eligibility and duplicate tracking.

## Extending the system

[Interfaces](src/interfaces.py) define market, feed, scoring, portfolio and notification integrations. Local plugins run with host privileges. See the [contributor guide](CONTRIBUTING.md) for code locations and the [engineering priorities](docs/improvements.md) for known limitations.
