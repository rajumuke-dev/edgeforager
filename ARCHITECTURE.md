# EdgeForager architecture

The trusted Rust host coordinates three independent OpenShell roles. A collects public observations. B runs the OpenClaw researcher. C checks the resulting proposal in a fresh sandbox. All handoffs go through the host, which alone can start the next collection.

[Before and after](docs/validation.md#before-and-after) · [Worked examples](docs/validation.md#what-the-recorded-data-showed)

[![Public collection, private analysis and optional delivery on the local inference path](docs/architecture.svg)](docs/architecture.png)

[Run the checks](docs/operations.md#integration-tests) · [Configure collection](docs/operations.md#choose-what-to-collect) · [Connect a private model](docs/private-model.md)

## Public requests in OpenShell A

The host reads `collection.json` and derives a [public plan](rust/plan.rs) for the current cycle. It includes the selected instruments, event parameters, public search terms and approved feeds. Disabled lists, retention settings, private instructions, holdings, model credentials and alert destinations stay on the host.

The [collector](rust/collection.rs) creates a disposable Debian sandbox, checks the effective policy and uploads the binary and plan. The [worker](rust/feed.rs) validates the plan, fetches from [approved destinations](policies/collector.yaml) and returns a snapshot with a fresh capture ID, request hashes and any feed errors. The host checks the handoff, screens untrusted text, records news revisions in SQLite and stores the snapshot locally. The launcher requests sandbox deletion on exit.

**Providers can see the queries, symbols, timing and source network.** The preview shows the public parameters before a scan. Keep portfolio details and research hypotheses in **Private instructions**. OpenShell B has no interface for requesting an extra public search.

## Private analysis in OpenShell B

1. The [host](rust/scan.rs) calculates portfolio fit, scores the evidence and selects earlier settled lessons. It stages the snapshot, private mandate, rules, portfolio, relevant history, order management data and triage output. It excludes notification settings.
2. The [launcher](rust/analyst/sandbox.rs) creates a fresh OpenShell B and checks for an effective [policy with no outbound destinations](policies/agent.yaml) before uploading private data. The [guest](rust/analyst/guest.rs) starts `openclaw agent --local` with a temporary profile, one provider, no fallback and no host plugins.
3. The lead chooses among `read`, `write`, `edit`, `exec` and `process`. Inside B, `/sandbox/agent agent-worker tools --help` lists research operations and `/sandbox/agent agent-worker tools --limits` previews review eligibility. Local helpers share the workspace, model and time budget. The scan allows 180 seconds and at most 32 model requests.
4. The host takes the draft text and runtime metadata, then requests deletion of B. The preview has no authority over the final decision. Free-form commentary remains unverified.

The workspace is writable. Staged input files start with read-only permissions, but the analyst can run general shell commands. Treat guest output as untrusted. The host checks the reported model, provider, session, fallback and tool use. It requests deletion of B after the turn. Deletion alone cannot establish secure erasure.

## Independent validation in OpenShell C

For a scan, the [host](rust/research/validation.rs) extracts the proposed citation and verdict, drops commentary and supplies the original snapshot ID, block, fit flag, expected edge and conviction tier. A fresh `ef-c-*` sandbox uses the same offline policy as B, its own filesystem and a Rust worker with no model. It checks the citation, integer block, verdict, positive modeled edge, recognized conviction tier and portfolio fit. Every scan requires this step. The [host](rust/decisions.rs) repeats the checks against the originals. A failed launch, disagreement or missing answer cannot approve a review.

A qualifying live Base recommendation additionally requires the [historical gate](docs/validation.md#what-passes). A study with a reserved period closes B and freezes its rules before the host supplies quotes to C. Only the independent replay receives the held-out inputs inside OpenShell. The host recomputes the answer from the same evidence. The original discovery and exploratory replay summaries remain available for comparison.

The Validation tab also accepts direct questions. A separate disposable C sandbox runs a local OpenClaw test designer with only the read tool, the question, supported market parameters and private validation constraints. This session cannot see holdout data, B's workspace, portfolio, raw researcher notes or notification settings. It returns a bounded rule and objection. The host freezes the rule, window and mandate before loading the evaluation evidence into a clean C worker. A saved structured proposal skips the designer entirely. No agent-supplied program runs on the host.

The [validation ledger](rust/research/validation/runs.rs) stores private results and calculates forward checkpoints from retained observations. Historical replays and forward reports are research records. They cannot dispatch messages. See [storage and follow-up](docs/validation.md#storage-and-follow-up).

## Where prompts go

Each agent calls a loopback adapter inside its sandbox. The adapter passes bounded text chat requests over the standard input and output of `openshell sandbox exec`. The [host transport](rust/analyst/model.rs) pins the model and destination, supplies credentials and checks response completion. It records request metadata separately from prompts.

- **Local inference** uses a managed `llama-server` on an ephemeral loopback port or a [trusted operator endpoint](docs/private-model.md). A watcher reuses the model across cycles. The resource guard monitors memory and temperature and can stop the managed child.
- **Amazon Bedrock** requires a Bedrock model and `--bedrock-region` on each run or watcher. AWS CLI v2 resolves credentials on the host. Rust signs HTTPS requests to the regional Bedrock Runtime endpoint. **Prompts and tool results can include private portfolio data, history and instructions. AWS charges can apply.**

Host processes, model services, OpenShell, local storage and the dashboard remain trusted. The agent sandbox policy cannot control a host model server's own logging or network access.

## Live Base confirmation and alerts

A dedicated live `crypto` scan requests both 0.07 and 0.70 WETH across Uniswap and PancakeSwap on Base. The [host calculator](rust/research/market.rs) selects a route for the private size. After analysis, the host requests both sizes at the next minute checkpoint for every verdict, subject to a five-minute deadline. Timing can reveal how long the analyst took. A recheck must be at least a minute after the original observation. Dispatch must start within five minutes of the original and 15 seconds of confirmation. Mixed-market scans use the general analysis path.

The [sender](rust/decisions/alerts.rs) checks the original route and size against a later block observed after the decision. A missing, early or stale recheck blocks delivery. A local card can still be saved. Only the host knows the optional Telegram or WhatsApp destination. Templates exclude the model's prose, holdings and private size. Timing and topic can still reveal interests.

[Settlements](rust/decisions/memory.rs) measure later paper outcomes. [Historical studies](rust/research/study.rs) use separate local-only sessions. The host stages discovery data and previous contributions, then evaluates proposals against later quotes. Neither path places orders.

## Local run reports

The broker records each successful request with its session and latency. Tool results are observed in the next request and deduplicated within each session. The trace omits system messages, hidden reasoning and provider credentials. It includes the assigned task, recognized operations, tool result fingerprints and helper session labels. Private scan commands and raw helper replies stay out of the trace. Study arguments and results are excerpted at 2,048 and 4,096 characters respectively. Each session stops adding tool details after reaching 64 KiB and marks the omission. Treat all model and tool text as untrusted.

Private files in `state/traces` capture the inputs and checks for a saved card. Files in `state/delivery` record the subsequent notification decision. These summaries persist with the research records when public snapshots expire. The local dashboard lists reports at `GET /api/reports` and serves individual reports at `GET /api/reports/{id}`. It joins records by card ID and checks snapshot and session identity. It can also read historical alert and settlement ledgers. A missing record stays unknown.

Study reports contain the discovery file hashes and each researcher's start, finish, available board files, calls and response. Runtime data stays out of the peer board. The dashboard sorts events by UTC time and splits the timeline into lanes only for recorded overlapping session intervals. The intervals include sandbox setup and tool use. Tools are timestamped when the broker sees their results. The dashboard preserves the order of older untimed entries without assigning synthetic times.

## Scope of verification

The [Rust verification suites](rust/verify.rs) compare independent requests for the same pinned Base block, check supervisor denials and staged file permissions, and exercise validation and model shutdown. Request hashes cover the bytes supplied to TLS. They cannot establish what every process transmitted. An offline archive has no live request evidence.

The [earlier agent replay](docs/openshell-agent-2026-12-20.json), [endpoint experiment](docs/privacy-evidence.md) and [16-session privacy benchmark](docs/isolated-privacy.md) are historical Python results. The separate network namespaces in the benchmark are specific to that experiment. See [current test commands](docs/operations.md#integration-tests) for the Rust runtime.
