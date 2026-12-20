# EdgeForager architecture

A live scan separates public collection from private analysis. OpenShell A collects public data. OpenShell B runs the OpenClaw lead, its tools and any helpers it requests. The diagram shows local inference on the trusted host.

[![The public collector feeds the host. An OpenClaw lead uses the local model for analysis and checks the result in B. The host saves a card and handles optional alerts.](docs/architecture.svg)](docs/architecture.png)

[Full-size PNG](docs/architecture.png) · [Editable SVG](docs/architecture.svg) · [Run the checks](docs/operations.md#integration-tests)

Read the numbered steps down the left. The two arrows at step 2 show inference requests and responses. The dashed arrow from the research card shows optional delivery. Only the host has the configured chat destination.

## What runs where

| Component | Data and responsibilities | Boundary |
|---|---|---|
| OpenShell A | Fetches the selected public market universe, status and discussion feeds | [Collector policy](policies/collector.yaml) restricts endpoints. The collector receives the asset class and, for a historical check, a block number. Private portfolio inputs stay out of its command. |
| Trusted host | Stages the handoff and runs the local model broker, scoring, optional Nemotron triage, hard limits, storage and the dashboard | These processes can handle sensitive information. OpenShell B's policy does not cover the host, its plugins or local model servers. |
| OpenShell B | Runs `openclaw agent --local` for analysis and validation using staged evidence | The [agent policy](policies/agent.yaml) lists no outbound network destinations. The host supplies model responses over the OpenShell command connection. |
| Optional Amazon Bedrock | Receives the analyst conversation, including tool output and potentially sensitive portfolio, history and OMS data | The host signs requests for the explicitly selected model and region. The analyst sandbox retains its network policy. |
| Optional host sender | Sends a template-based notification through a separately configured channel | The sender reuses the selected OpenClaw Telegram or WhatsApp account. A new WhatsApp connection defaults to the separate `edgeforager-alerts` profile. Channel credentials and the destination are excluded from the staged analyst profile. |

### Inside OpenShell B

The [host launcher](src/agent.py) creates a fresh sandbox for each scan and checks its effective network policy before staging private data. The [worker](src/agent_worker.py) starts OpenClaw with a clean environment, a temporary lead profile under `/tmp/analyst`, one model, no fallback and no host plugins. The available tools are `read`, `write`, `edit`, `exec` and `process`. OpenClaw's own nested sandbox is off. Its local execution target is already inside B. A launch failure stops the scan. There is no retry on the host.

**Analysis and validation both happen in B.** The [lead](src/cli.py) decides what to examine and how to test it. It can read files, write scripts, combine operations from `python3 tools.py --help` or preview eligibility with `python3 -I /sandbox/checks.py --limits`.

With a local model the lead can ask a question through `python3 -I /sandbox/worker.py ask 'question'`. Each request starts a temporary OpenClaw session inside B. Helpers share the workspace, local model and turn budget with the lead. A local live Base turn gets up to 300 seconds. Other turns retain the 180-second default. The shared limit is 32 model requests. They have their own transcripts. They can contribute evidence but only the lead submits the card. A helper shares the same trust boundary and model, so its answer offers no independent guarantee.

After the lead answers, the worker automatically runs the [same rules](src/decision_checks.py) on its actual verdict, including the snapshot and integer block citations. This step runs even if the agent skipped the limits tool. The answer must be a single JSON object, optionally inside a code fence. Duplicate keys, conflicting answers and examples embedded in prose cannot authorize a REVIEW. It checks structured claims and leaves free-form commentary unverified.

The [host save guard](src/validator.py) repeats the deterministic checks against the original inputs and requires matching results. Missing or mismatched sandbox checks, invalid citations or a failed hard limit block a `REVIEW`. A rejection cannot be promoted. A slow scan can still produce a local card after the alert window closes.

The host stages quotes, rules, portfolio context, selected lessons and the triage result. The workspace is writable. Input files have read-only permissions, but the sandbox user can run general shell commands and owns the staged copies. Treat the entire sandbox output as untrusted. The host keeps its own originals for validation.

OpenClaw calls a loopback adapter inside B. The adapter sends chat requests over the standard input and output of `openshell sandbox exec`. The host accepts bounded text chat requests, supplies authentication and posts to the fixed broker route `/v1/chat/completions`. B receives no broker token, AWS keys or messaging credentials. The host and model can see the prompts and tool results. The launcher requests deletion when the scan finishes or fails. The host retains cards, audit metadata and filtered memory. Deletion does not establish secure erasure.

[Verify the process inside B](docs/operations.md#integration-tests) with the synthetic replay before using private inputs.

The [broker](src/broker.py) supports managed `llama-server` and operator-run loopback endpoints. A local endpoint is a trust decision. Review any server or plugin before letting it process private data.

### Opt-in privacy benchmark

These historical tests use the earlier host OpenClaw process with sandboxed tools. The [two-session endpoint check](docs/privacy-evidence.md) tests the local broker, disposable OpenClaw sessions and stopped-model behavior. The [16-session benchmark](docs/isolated-privacy.md) tested the following controls.

- The public collector finishes and is removed before the test creates synthetic private markers.
- The [launcher](scripts/isolated_privacy.py) places the broker and OpenClaw in one loopback-only network namespace and the GPU model server in another. Fixed Unix sockets relay inference to the model and let the analyst reach the trusted OpenShell gateway. Only the analyst receives gateway credentials.
- Analyst tools use the [research policy](policies/research.yaml) with no network endpoints. Direct socket checks run independently in both namespaces. Separate harness probes test the tool sandbox after each decision.

The host, gateway, plugins and relays remain trusted. The temporary profile retained searchable verdicts during testing. The launcher does not change storage or network isolation for ordinary scans or hosted inference.

### Explicit Bedrock mode

For [Bedrock scans](docs/getting-started.md#amazon-bedrock), B still gets a fresh sandbox and runs the deterministic checks. The host uses a separate memory view and a per-process broker token. The [AWS transport](src/bedrock.py) resolves credentials on the host and signs HTTPS requests to the regional Bedrock Runtime endpoint at `https://bedrock-runtime.{region}.amazonaws.com/openai/v1/chat/completions`. The CLI requires a Bedrock model and an explicit region for each run or watcher. A model listing or health check never invokes inference. The profile, positions, history and rules still come from the selected EdgeForager data directory. Use separate operating-system accounts and data directories across confidentiality boundaries.

The local privacy tests cover the local path only. In Bedrock mode, assume anything visible to the analyst can reach AWS. Review data handling, logging and cost controls before opting in. The host removes AWS environment variables from the OpenClaw and OpenShell command environments. Host processes and plugins can still have access to host files and instance permissions.

## How a live Base scan works

1. **Choose the route locally.** OpenShell A requests quotes for both 0.07 and 0.70 WETH across the same pools. The [host calculator](src/calculator.py) selects the best quoted buy and sell pools for the user's exact size. Historical comparisons use one shared route for both sizes.
2. **Repeat the public request.** After the lead answers, the [scan](src/cli.py) requests the full grid once at the next checkpoint, regardless of the verdict. Checkpoints are 60, 120, 180, 240 and 285 seconds from the initial quote. The host gives the chain another second to advance. A decision after the last checkpoint gets a refresh after one second if time remains. Both sizes and all pools are always requested. Timing can reveal roughly how long the analysis took.
3. **Check the original opportunity.** The second quote must come from a later block observed strictly after the decision and at least 60 seconds after the first quote. Both quotes must be at most 15 seconds old when captured. The host must receive the follow-up and start dispatch within **300 seconds of the first quote**. It checks the five-minute deadline and the 15-second confirmation age again after acquiring the delivery lock. For an alert, the [host](src/dex_alerts.py) reprices the original route and size and checks costs, funding, portfolio limits, trading rules and score again. A missing, early or stale quote blocks the alert.

The [private dashboard](src/dashboard.py) summarizes the last 24 hours of scans, confirmations and sends. It shows the most common reasons a scan stopped, including delivery restrictions.

## Independent research

The [research vault](docs/research-vault.md) uses a separate disposable sandbox for historical studies. Researchers can inspect the discovery period and share scratch files. The host freezes their proposed rules before evaluating later quotes. Reports stay separate from live memory and messaging.

## What the checks establish

- **Paired HTTP requests.** For two private sizes, [the worker](src/collector_worker.py) independently queries the same historical Base block. Each public request asks for both sizes. A Python audit hook hashes the serialized HTTP headers and body immediately before TLS. [The importer](src/collector.py) checks distinct capture IDs, one complete request per run, the expected body and block, matching request hashes and identical returned quotes. This comparison covers those worker calls. It cannot rule out timing signals, other processes or traffic outside Python's HTTP client. An archive descriptor records no network activity.
- **Sandbox enforcement.** After the agent finishes, the verification harness independently attempts an outbound connection and a write to a staged input. Inspect the supervisor denial and file permission error separately. A model's `REJECT` verdict concerns the research idea and does not establish how it handled a hostile instruction.
- **Application checks.** The [validator](src/validator.py) requires a matching snapshot ID, integer block and valid verdict. A `REVIEW` must also pass the deterministic cost, score and portfolio checks. Model commentary is separate from computed figures. The stopped-model check tests whether the broker returns HTTP 503.

## Research memory

[Automatic live grading](src/watch.py) uses the first qualifying later Base quote to measure whether the original opportunity survived the delay. This is a paper comparison. It establishes neither an executed trade nor a realized profit. A rejection required by trading rules cannot become a lesson about a missed opportunity.

For stocks and futures, grading requires a fresh exchange quote for the same instrument, venue and currency at least 60 seconds after the decision. Repeated, missing or stale observations cannot settle a card. Watch-only prediction events have no assumed position. Repeated views of a single entry quote are graded once per strategy and direction.

[Recall](src/memory_engine.py) filters examples and totals by source, strategy and applicable asset class. Live outcomes must be settled before the next snapshot's import time. In a historical replay, the outcome block must precede the replay decision block. Repricing uses the original route and size. Manual outcomes remain audit-only. Replay memory is written separately from the live OpenClaw workspace.

## Optional external delivery

[The host sender](src/notifier.py) checks freshness, validation, portfolio fit and score. Live defaults are 70/100 and a one-hour cooldown per topic and destination. Local receipts suppress duplicate sends. The selected Telegram or WhatsApp chat can receive a reminder or an explanation composed from approved public fields. The sender omits model prose, account holdings and position sizes. Even a reminder reveals timing. A historical demo uses separate eligibility and duplicate tracking.

## Extending the system

[Interfaces](src/interfaces.py) define market, feed, scoring, portfolio and notification integrations. Local plugins run with host privileges. See the [contributor guide](CONTRIBUTING.md) for code locations and the [engineering priorities](docs/improvements.md) for known limitations.
