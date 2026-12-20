# How market data becomes a research card

A scan starts with the feeds you select in **Collection** and ends with a research card in **Findings** on the local dashboard. The Rust host moves data between three separate OpenShell sandboxes. Each sandbox receives just the inputs for its task.

[![Public feeds enter OpenShell A. Private context joins the snapshot in B. C checks the proposal against original evidence. The host saves the resulting research card in Findings on the local dashboard.](docs/architecture.png)](docs/architecture.svg)

[Configure collection](docs/operations.md#choose-what-to-collect) · [Try validation](docs/validation.md) · [Run the checks](docs/operations.md#integration-tests)

## 1. Collect market data in OpenShell A

The host turns your watchlist and feed settings in `collection.json` into a [public request plan](rust/plan.rs). The [collector](rust/collection.rs) checks the effective sandbox policy before the [worker](rust/feed.rs) contacts the selected [approved feeds](policies/collector.yaml).

| Source | What enters the snapshot |
|---|---|
| Base RPC and network status | Uniswap and PancakeSwap WETH/USDC quotes, block number, gas inputs and optional status |
| Yahoo Finance | Stock, ETF and futures prices, reference closes and recent ranges |
| Polymarket | Event outcomes, prices, volume and liquidity |
| Federal Reserve and Hacker News | Releases, headlines, discussion excerpts and publication times |

Providers can see symbols, search terms, timing and the source network. The public plan excludes your portfolio, research question, private limits and model credentials. For Base, the collector requests both 0.07 and 0.70 WETH so the request does not reveal your chosen size.

**What moves on.** The host verifies the capture ID and request details, screens untrusted text and saves a timestamped snapshot in `state/staged`. It records news revisions in SQLite so a later edit cannot silently change what an earlier researcher saw. Feed errors travel with the snapshot.

## 2. Research a signal in OpenShell B

The [host](rust/scan.rs) combines the snapshot with your question, holdings, rules and previously settled observations. It calculates portfolio fit and estimated costs before the [OpenClaw researcher](rust/analyst.rs) begins. For Base, this is where the host selects the route for your private size.

The researcher can inspect the snapshot, compare sizes and look up past outcomes. With local inference, it can ask a helper a narrower question, such as whether gas would erase a quoted spread. Helpers share B’s evidence, model and time budget. Neither the researcher nor its helpers can request a new public search. A helper’s answer is a second opinion within the same workspace.

**What moves on.** The researcher returns a proposed verdict, snapshot ID and block, summary, strongest objection and suggested next check. The host keeps the prose for the card and requests deletion of B. It passes only the citation and proposed verdict from the draft to C, alongside the host’s own evidence.

## 3. Validate the proposal in OpenShell C

A [fresh Rust worker](rust/research/validation.rs) checks the citation against the original snapshot ID and block. For a proposed `REVIEW`, it also checks portfolio fit, positive modeled edge and a recognized conviction tier. The worker has its own filesystem and runs without a language model.

For an eligible live Base review, the host additionally supplies the private validation mandate and prior quotes. C tests whether historical spreads on the original route and size still covered costs at the one-minute horizon. The current quote stays outside that sample. A missing baseline, insufficient outcomes or a failed mandate check prevents approval. The [worked examples](docs/validation.md#what-the-recorded-data-showed) show why even a large initial gap can fail.

**What moves on.** C returns the checks and any replay measurements. The [host](rust/decisions.rs) repeats the calculations using the original inputs. A disagreement or missing result cannot approve a review.

## Where the results go

The host writes each completed decision to `state/cards` and its evidence to `state/traces` under the same card ID. The [local dashboard](http://127.0.0.1:18895/#/findings) displays the research card in **Findings**, including rejected ideas. **View decision report** opens the original snapshot summary, the researcher’s recommendation, validation checks and any later paper outcome. A new scan of the same block gets a different card ID.

For a dedicated live Base scan, the host requests both sizes again after the decision, at least one minute after the original observation and subject to a five-minute deadline. [Paper settlements](rust/decisions/memory.rs) compare the original route and size with later evidence. A missing quote stays unknown. Each new scan can draw on outcomes that were already settled when the scan began.

## How a direct validation question differs from a scan

The **Validation** tab also works from saved evidence. It does not start collection.

| Starting point | Who defines the test | Where to read the result |
|---|---|---|
| A question in Validation | A local OpenClaw agent in a disposable C sandbox reads the question, supported parameters and mandate. It proposes one rule and an objection, without seeing reserved quotes. | Validation history |
| A saved study hypothesis | The host reuses the exact rule you select in Reports. | Validation history |
| A [study](rust/research/study.rs) with a reserved period | Researchers in B use discovery data. The host closes B and freezes the proposals before opening the reserved period. | The study report and validation history |

For each path, the host fixes the rule, window and constraints before giving the evaluation data to a clean C worker. The test designer and scoring worker never share a workspace. The [validation ledger](rust/research/validation/runs.rs) keeps the results in `state/validations`. Later dedicated Base collections supply new observations for the [1, 7 and 30 day checkpoints](docs/validation.md#storage-and-follow-up).

## Sandbox boundaries

The [launcher](rust/analyst/sandbox.rs) verifies a [policy with no public network destinations](policies/agent.yaml) before staging private data in B or C. Each OpenClaw turn starts with a temporary profile, one provider, no fallback and no host plugins. The researcher can use `read`, `write`, `edit`, `exec` and `process`. The test designer has only `read`.

Staged files start with read-only permissions, but B has a writable workspace and can run shell commands. The host treats its output as untrusted and checks the reported model, provider, session, fallback and tool use. It requests sandbox deletion after use. Deletion alone cannot establish secure erasure.

## Where prompts go

Each agent calls a loopback adapter inside its sandbox. The adapter passes bounded text chat requests over the standard input and output of `openshell sandbox exec`. The [host transport](rust/analyst/model.rs) pins the model and destination, supplies credentials and checks response completion. It records request metadata separately from prompts.

- **Local inference** uses a managed `llama-server` on an ephemeral loopback port or a [trusted operator endpoint](docs/private-model.md). A watcher reuses the model across cycles. The resource guard monitors memory and temperature and can stop the managed child.
- **Amazon Bedrock** requires a Bedrock model and `--bedrock-region` on each run or watcher. AWS CLI v2 resolves credentials on the host. Rust signs HTTPS requests to the regional Bedrock Runtime endpoint. **Prompts and tool results can include private portfolio data, history and instructions. AWS charges can apply.**

Host processes, model services, OpenShell, local storage and the dashboard remain trusted. The agent sandbox policy cannot control a host model server's own logging or network access.

## Local run reports

The broker records each successful request with its session and latency. Tool results are observed in the next request and deduplicated within each session. The trace omits system messages, hidden reasoning and provider credentials. It includes the assigned task, recognized operations, tool result fingerprints and helper session labels. Private scan commands and raw helper replies stay out of the trace. Study arguments and results are excerpted at 2,048 and 4,096 characters respectively. Each session stops adding tool details after reaching 64 KiB and marks the omission. Treat all model and tool text as untrusted.

Decision traces persist with research records after public snapshots expire. The local dashboard lists reports at `GET /api/reports` and serves individual reports at `GET /api/reports/{id}`. It joins records by card ID and checks snapshot and session identity. It links later paper outcomes when available. A missing record stays unknown.

Study reports contain the discovery file hashes and each researcher's start, finish, available board files, calls and response. Runtime data stays out of the peer board. The dashboard sorts events by UTC time and splits the timeline into lanes only for recorded overlapping session intervals. The intervals include sandbox setup and tool use. Tools are timestamped when the broker sees their results. The dashboard preserves the order of older untimed entries without assigning synthetic times.

## Scope of verification

The [Rust verification suites](rust/verify.rs) compare independent requests for the same pinned Base block, check supervisor denials and staged file permissions, and exercise validation and model shutdown. Request hashes cover the bytes supplied to TLS. They cannot establish what every process transmitted. An offline archive has no live request evidence.

The [earlier agent replay](docs/openshell-agent-2026-12-20.json), [endpoint experiment](docs/privacy-evidence.md) and [16-session privacy benchmark](docs/isolated-privacy.md) are historical Python results. The separate network namespaces in the benchmark are specific to that experiment. See [current test commands](docs/operations.md#integration-tests) for the Rust runtime.
