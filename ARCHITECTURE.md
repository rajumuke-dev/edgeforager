# AlphaLock architecture

![Alpha Lock architecture diagram](docs/architecture.svg)

[Full-size PNG](docs/architecture.png) · [Editable SVG](docs/architecture.svg) · [Engineering priorities](docs/improvements.md)

The supplied timer runs one crypto scan on Base every five minutes. Approved public quotes enter through OpenShell A. OpenClaw on the host directs research tools in OpenShell B. The host decides whether a validated result qualifies for an optional message. The arrows between OpenClaw and B represent tool requests and responses.

## What runs where

| Component | Data and responsibilities | Boundary |
|---|---|---|
| OpenShell A | Fetches the selected public market universe, status and discussion feeds | [Collector policy](policies/collector.yaml) restricts endpoints. The collector receives the asset class and, for a historical check, a block number. Private portfolio inputs stay out of its command. |
| Trusted host | Runs OpenClaw, the local model broker, scoring, optional Nemotron triage, validation, storage and the dashboard | These processes can handle sensitive information. OpenShell B's policy does not cover the host, its plugins or local model servers. |
| OpenShell B | Executes the analyst's `exec` tool on staged quotes, rules, portfolio data and filtered history | [Analyst policy](policies/analyst.yaml) permits Python to call the local broker's health and triage routes. Public web and messaging destinations are outside that policy. |
| Optional host sender | Sends a template-based notification through a separately configured channel | The sender reuses the selected OpenClaw Telegram or WhatsApp account. A new WhatsApp connection defaults to the separate `alphalock-alerts` profile. Channel credentials and the destination are excluded from the staged analyst profile. |

[OpenClaw orchestration](src/sandbox.py) runs on the host. The analyst profile selects one local provider with no configured fallback. Its tools run inside B. The host stages the inputs with read-only permissions. The tool workspace is writable. The file permission probe tests one staged input, so its result applies to that file and operation.

The [broker](src/broker.py) supports managed `llama-server` and operator-run loopback endpoints. A local endpoint is a trust decision. Review any server or plugin before letting it process private data.

## What the checks establish

- **Paired HTTP requests.** For two private sizes, [the worker](src/collector_worker.py) independently queries the same historical Base block. Each public request asks for both sizes. A Python audit hook hashes the serialized HTTP headers and body immediately before TLS. [The importer](src/collector.py) checks distinct capture IDs, one complete request per run, the expected body and block, matching request hashes and identical returned quotes. This comparison covers those worker calls. It cannot rule out timing signals, other processes or traffic outside Python's HTTP client. An archive descriptor records no network activity.
- **Sandbox enforcement.** After the analyst turn, the verification harness independently attempts an outbound connection and a write to a staged input. Inspect the supervisor denial and file permission error separately. A model's `REJECT` verdict concerns the research idea and does not establish how it handled a hostile instruction.
- **Application checks.** The [validator](src/validator.py) requires a matching snapshot ID, integer block and valid verdict. A `REVIEW` must also pass the deterministic cost, score and portfolio checks. Model commentary is separate from computed figures. The stopped-model check tests whether the broker returns HTTP 503.

## Research memory

[Automatic live grading](src/watch.py) covers stocks and futures. It requires a fresh later exchange quote for the same instrument, venue and currency, at least 60 seconds after the decision. Repeated, missing or stale observations cannot settle a card. Watch-only prediction events have no assumed position. Repeated views of a single entry quote are graded once per strategy and direction. The scheduled crypto scan can issue alerts. Its quotes are only graded in the separate historical replay today.

[Recall](src/memory_engine.py) filters examples and totals by source, strategy and applicable asset class. Live outcomes must be settled before the next snapshot's import time. In a historical replay, the outcome block must precede the replay decision block. Repricing uses the original route and size. Manual outcomes remain audit-only. Replay memory is written separately from the live OpenClaw workspace.

## Optional external delivery

[The host sender](src/notifier.py) checks freshness, validation, portfolio fit and score. Live defaults are 70/100 and a one-hour cooldown per topic and destination. Local receipts suppress duplicate sends. The selected Telegram or WhatsApp chat can receive a reminder or an explanation composed from approved public fields. The sender omits model prose, account holdings and position sizes. Even a reminder reveals timing. A historical demo uses separate eligibility and duplicate tracking.

## Extension points

[Interfaces](src/interfaces.py) define market, feed, scoring, portfolio and notification integrations. Local plugins run with host privileges. Future work includes longer-term storage and additional read-only portfolio adapters.
