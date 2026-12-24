# How EdgeForager checks an idea

**OpenClaw runs the AI agents.** One agent investigates your question. It can ask a helper to look for mistakes. If you type a question directly into Validation, a different OpenClaw agent turns it into a test.

**NVIDIA OpenShell keeps the work separate.** It gives each step its own workspace and limits which files and websites it can reach. EdgeForager moves information between the workspaces and checks the answers.

[![OpenShell A collects data. In B an OpenClaw agent explores the idea. In C OpenClaw can design a test for a typed question and a separate program checks the numbers. Scan results appear as research cards on the dashboard.](docs/architecture.png)](docs/architecture.svg)

[Choose data feeds](docs/operations.md#choose-what-to-collect) · [Try validation](docs/validation.md) · [Run the checks](docs/operations.md#integration-tests)

## 1. Collect the data in OpenShell A

Imagine two exchanges show different prices for the same thing. Could you buy it on one and sell it on the other for more? First you need to know what prices were available at the same time.

The [collector](rust/collection.rs) reads your selection of **data feeds** and records when it received each observation. Only workspace A can contact the [approved sources](policies/collector.yaml). The current connections include the following.

| Data feed | What it provides |
|---|---|
| Uniswap and PancakeSwap on Base | Prices for buying and selling two different amounts, plus estimated network costs |
| Yahoo Finance | Prices for stocks, funds and commodities |
| Polymarket | Prices for possible outcomes of an event and how much trading there has been |
| Federal Reserve, BLS, CNBC and Hacker News | Announcements, releases, headlines and discussions |
| Treasury and BLS | Nominal and real yields, CPI-U and payroll levels |
| Polymarket CLOB and trade data | Optional depth on both outcomes and recent trade windows |
| Gold API and Coinbase | Independent spot references with timestamp differences |
| Base RPC | Optional additional sizes, round-trip time and block receipt counts |

The [private planner](rust/evidence.rs) proposes public settings and checks actual observations against requested inputs. Its local model can suggest symbols and gaps. Only reviewed, validated public settings reach A. See [planning and limits](docs/operations.md#plan-from-a-private-question).

EdgeForager sends the collector a [list of what to request](rust/plan.rs). Providers can see the selected symbols, search terms, timing and network address. Your private question, holdings and spending limits stay out of those requests. For the two exchanges on Base, the collector asks about both standard amounts so the request does not reveal which one you chose.

For prediction market movement alerts, a deterministic price comparison identifies which public contracts need a fresh check of both best asks. Only validated ticker or token identifiers go to a separate public sandbox. The host evaluates each side’s available value and filters out missing or stale quotes before delivery. This check places no orders.

The optional `event-news` feed uses fixed Google News topic searches during catalogue collection. The host matches headlines locally after the price and liquidity checks. It can show a venue rule excerpt or end time without a news request. The staged receipt stores a count and hash of the articles. Only the displayed context is kept with qualifying moves.

A [public scheduler](rust/scan/schedule.rs) hands off each new snapshot without waiting for the private model. If either standard amount shows a positive cross-exchange difference before gas, the collector can take five additional observations in the same public sandbox. They are marked as follow-ups. The provider can infer the public sampling rule.

**What moves to step 2?** A copy of the data as it appeared at the time, including sources and any missing information. EdgeForager saves that copy so later changes to a news story cannot rewrite what the agent saw.

## 2. Explore the idea in OpenShell B

The [OpenClaw researcher](rust/analyst.rs) receives the saved data, your private question and your limits. [EdgeForager](rust/scan.rs) calculates costs and checks whether the amount fits your budget. The agent can compare the prices and look at what happened to similar ideas in the past.

For local live scans the host prepares a [bounded history](rust/research/history.rs) of earlier evidence. The agent can search prices, screened news, quotes and settled outcomes inside B. Search terms stay in the private environment. Missing data produces a gap in the evidence. No search starts a public request.

With a local model, the researcher can ask another OpenClaw agent to check a specific point. For example, would buying a larger amount erase the price difference? Both agents work from the same evidence in B. OpenShell blocks them from contacting the data providers.

**What moves to step 3?** A proposed answer and a reference to the exact data behind it. EdgeForager keeps the researcher’s explanation, strongest objection and suggested next check for the card. It closes the research workspace and supplies its own records to the checker.

## 3. Check the idea in OpenShell C

If you select **Use a question instead** in a finding’s historical test and enter a question, an [OpenClaw agent](rust/analyst.rs) in C turns it into a test. For “Did the price gap last a minute?”, it specifies which prices to compare, how much to buy and how long to wait. It cannot see the prices reserved for scoring. EdgeForager saves the test and closes that workspace.

Scans and saved rules already have a test, so they skip the design step. In every case, a [separate program](rust/research/validation.rs) in a fresh OpenShell C workspace checks the original evidence against your rules. The agent cannot grade its own idea.

For eligible price gaps on Base, the program also checks earlier examples. It compares the same exchanges and amount one minute later and accounts for fees and other costs. If there are too few examples, the result says **insufficient evidence**. [See the recorded examples](docs/validation.md#what-the-recorded-data-showed).

**Where does the answer go?** [EdgeForager](rust/decisions.rs) repeats the checks and saves a research card in **Findings** on the [local dashboard](http://127.0.0.1:18895/#/findings). You can open **View decision report** to see the evidence and why an idea was accepted for review or rejected. A later observation can show whether the price difference remained. A missing observation stays unknown.

Select **Test this finding against historical data** on a supported finding or saved report to run a test or view **Validation history**. A [study](rust/research/study.rs) that sets aside data for testing also includes the result in its report. New data can add [follow-up results after 1, 7 and 30 days](docs/validation.md#storage-and-follow-up).

The diagram uses [recorded prices from 5 December 2026](docs/base-calibration.md#a-real-example). After estimated costs, the first comparison showed a gain of 0.0586 USDC. A minute later it showed a loss of 0.1208 USDC. The illustration rounds those amounts to cents using $1 per USDC. No trade took place.

## Technical details

### How OpenShell separates the workspaces

The [launcher](rust/analyst/sandbox.rs) verifies a [policy with no public network destinations](policies/agent.yaml) before staging private data in B or C. Each OpenClaw turn starts with a temporary profile, one provider, no fallback and no host plugins. The researcher can use `read`, `write`, `edit`, `exec` and `process`. The test designer has only `read`.

Staged files start with read-only permissions, but B has a writable workspace and can run shell commands. The host treats its output as untrusted and checks the reported model, provider, session, fallback and tool use. It requests sandbox deletion after use. Deletion alone cannot establish secure erasure.

### Where OpenClaw sends questions

Each agent calls a loopback adapter inside its sandbox. The adapter passes bounded text chat requests over the standard input and output of `openshell sandbox exec`. The [host transport](rust/analyst/model.rs) pins the model and destination, supplies credentials and checks response completion. It records request metadata separately from prompts.

- **Local inference** uses a managed `llama-server` on an ephemeral loopback port or a [trusted operator endpoint](docs/private-model.md). A watcher reuses the model across cycles. The resource guard monitors memory and temperature and can stop the managed child.
- **Amazon Bedrock** requires a Bedrock model and `--bedrock-region` on each run or watcher. AWS CLI v2 resolves credentials on the host. Rust signs HTTPS requests to the regional Bedrock Runtime endpoint. The Ergo profile routes globally and can process data outside the source region. **Prompts and tool results can include private portfolio data, history and instructions. AWS charges can apply.**

Host processes, model services, OpenShell, local storage and the dashboard remain trusted. The agent sandbox policy cannot control a host model server's own logging or network access.

### How Base price checks work

For a dedicated live Base scan, the collector requests 0.07 and 0.70 WETH. The host selects the route and size privately. The collector keeps checking both sizes on its public schedule. The host selects a fresh observation after the decision and at least one minute after the original quote, within the five-minute deadline. Analysis time affects which observations qualify for delivery. Shared resources, source delays and timer restarts can still affect network timing. [Paper settlements](rust/decisions/memory.rs) compare the original route and size with later evidence. Each new scan can draw on outcomes that were already settled when the scan began.

### What the dashboard stores

The broker records each successful request with its session and latency. Tool results are observed in the next request and deduplicated within each session. The trace omits system messages, hidden reasoning and provider credentials. It includes the assigned task, recognized operations, tool result fingerprints and helper session labels. Private scan commands and raw helper replies stay out of the trace. Study arguments and results are excerpted at 2,048 and 4,096 characters respectively. Each session stops adding tool details after reaching 64 KiB and marks the omission. Treat all model and tool text as untrusted.

EdgeForager stores snapshots in `state/staged`, news revisions in SQLite, cards in `state/cards`, decision traces in `state/traces` and the [validation history](rust/research/validation/runs.rs) in `state/validations`. Decision traces persist after the original snapshots expire. The local dashboard lists reports at `GET /api/reports` and serves individual reports at `GET /api/reports/{id}`. It joins records by card ID and checks snapshot and session identity. It links later paper outcomes when available. A missing record stays unknown.

Study reports contain the discovery file hashes and each researcher's start, finish, available board files, calls and response. Runtime data stays out of the peer board. The dashboard sorts events by UTC time and splits the timeline into lanes only for recorded overlapping session intervals. The intervals include sandbox setup and tool use. Tools are timestamped when the broker sees their results. The dashboard preserves the order of older untimed entries without assigning synthetic times.

### Telegram delivery

The host checks a single owner destination before dispatch. An existing OpenClaw account uses its configured Telegram sender. With a [dedicated bot](rust/decisions/telegram.rs), the host makes HTTPS POST requests to `api.telegram.org` for `getMe`, `getWebhookInfo` and `sendMessage`. The token stays in an owner-only file outside the agents’ workspaces. Optional QR pairing uses one additional `getUpdates` request to match a random private Start link when no OpenClaw owner is configured. Pairing sends a one-time code. Automatic messages use fixed templates. Telegram sees the recipient and timing, plus any market facts or counts the owner enables. The dashboard never accepts a bot token or a destination.

The digest groups qualifying markets by a hash of the notification settings, the daily window and a hashed market identifier in `state/alerts.sqlite3`. Digest processing drops windows older than the last complete day. The delivery ledger reserves a send before making a network request to avoid duplicate messages after interruptions.

### What the tests cover

The [Rust verification suites](rust/verify.rs) compare independent requests for the same pinned Base block, check supervisor denials and staged file permissions, and exercise validation and model shutdown. Request hashes cover the bytes supplied to TLS. They cannot establish what every process transmitted. An offline archive has no live request evidence.

The [earlier agent replay](docs/openshell-agent-2026-12-20.json), [endpoint experiment](docs/privacy-evidence.md) and [16-session privacy benchmark](docs/isolated-privacy.md) are historical Python results. The separate network namespaces in the benchmark are specific to that experiment. See [current test commands](docs/operations.md#integration-tests) for the Rust runtime.
