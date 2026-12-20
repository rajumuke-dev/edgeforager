# Running EdgeForager

[Install the Rust CLI](rust-install.md) · [Collection](#choose-what-to-collect) · [Monitoring and alerts](#monitoring-and-alerts) · [Linux timers](#linux-timers) · [Integration tests](#integration-tests)

Run commands from the checkout. The first launch builds the locked release binary if needed. The [offline replay](rust-install.md#replay-with-the-bundled-data) needs no profile or model.

## Existing installations

EdgeForager stores data in `~/.edgeforager/`. To migrate an existing installation, stop its timers and move the data directory here before starting EdgeForager. Use `EDGEFORAGER_HOME` to select another location and `EDGEFORAGER_LLAMA_SERVER` to override the inference executable.

Until you save `collection.json`, an older profile's interests and venues select matching markets. Check `./edgeforager collect --dry-run` before going live. The installer preserves existing command links. Use `./edgeforager` to target this checkout.

## Prepare the host

Use Linux, Rust 1.94.1 or later, build tools, OpenClaw and a running OpenShell gateway. Check [model paths](../config/models.json) or [configure a local endpoint](private-model.md). The first live scan can pull the Debian and OpenClaw images.

```bash
./install.sh --check
./edgeforager resources
./edgeforager models list
./edgeforager setup
./edgeforager dashboard
```

Choose **Local only** for notifications to keep results on the host. The chat model is a separate choice. For local inference choose an installed model or a trusted endpoint. Select a paper size of 0.07 or 0.70 WETH for Base. A missing or insufficient USDC balance blocks Base alerts.

Open [the local dashboard](http://127.0.0.1:18895/) and keep it private. Run other commands in a second terminal. Over SSH, use `./edgeforager dashboard --terminal` for ranked findings.

## Choose what to collect

In **Collection**, select the markets, enter public symbols and topics, then inspect **Public request preview** before choosing **Save collection**. Saving settings does not launch a scan. Providers can see requested symbols, topics and timing. Keep sensitive criteria in **Private instructions**.

| Control | Available choices |
|---|---|
| Stocks and ETFs | Up to 32 distinct uppercase Yahoo Finance symbols |
| Commodity futures | Up to 32 symbols such as `CL=F`, `GC=F` and `HG=F` |
| Prediction markets | Up to 30 numeric Polymarket event IDs, or leave blank for active events. Set the result limit from 1 to 30. |
| Crypto | WETH/USDC on Base, both public sizes across Uniswap and PancakeSwap. Network status is optional. |
| Discussions | Toggle Hacker News search. Enter up to 12 comma-separated terms, or leave blank for market defaults. |
| RSS | Federal Reserve press releases (`fed`) and Hacker News front page (`hn`) |
| Schedule | Market cycles every 1–86,400 seconds. News and status every 1–604,800 seconds on eligible cycles. |
| Public history | Zero preserves history. A positive limit up to 3,650 days deletes older Rust snapshots and eligible news revisions after successful live work. Cards, lessons and audit logs stay. |

The CLI edits the same settings. This example saves two markets, previews the resulting public plan and collects once without starting an analyst.

```bash
./edgeforager collection --markets stocks,commodities \
  --stocks NVDA,AMD,TSLA --commodities CL=F,GC=F \
  --hacker-news true --topics "semiconductors,oil supply" --rss fed \
  --interval 300 --news-interval 1800
./edgeforager collect --dry-run
./edgeforager collect
```

Use `./edgeforager collection` to inspect saved settings. Add `--dry-run` to a `collection` edit to test it without saving. A per-command `--asset-class` overrides the saved market selection. `all` selects all four markets. Arbitrary URLs require changes to the [worker](../rust/feed.rs) and [OpenShell policy](../policies/collector.yaml).

## Check a market

```bash
./edgeforager run --live
./edgeforager run --asset-class crypto --live
./edgeforager memory show
```

A crypto-only run without `--live` uses archived quotes. Other markets use live collection. Dedicated live Base scans take both sizes on the public schedule for every verdict. The host selects an eligible quote observed after the decision. The original five-minute deadline applies throughout. Dispatch also requires a second quote no more than 15 seconds old. Mixed-market scans use general ranking. A `REVIEW` card invites human investigation. EdgeForager places no orders.

### Collection during analysis

The public scheduler and analyst run concurrently inside each live command. `watch --cycles N` counts N scheduled public attempts. The watcher saves each successful snapshot, keeps the most recent waiting one and counts superseded work in `state/audit/watch_soak.json` under `cycles_skipped`. Slow inference can produce fewer cards than snapshots. The scheduler respects Stop. Pause suspends new primary scans while existing checks can finish. The standalone `collect` command remains independent of research controls.

A dedicated Base scan can use a later regular snapshot for confirmation. If regular scans are farther apart or end, the scheduler targets additional two-size checks 61, 121, 181, 241 and 286 seconds after the latest fresh primary. A new fresh primary resets that schedule. Only a quote observed strictly after the decision, at least 60 seconds after the original and fresh at dispatch can qualify. A late or missing observation blocks delivery. **A one-off live Base run or the last cycle of a finite watch can stay open for nearly five minutes**, even if the decision was quick or failed. This keeps public timing independent of the verdict. The system timer still starts separate invocations. Machine load, downtime and slow providers can affect timing.

For any public plan containing Base, a positive sale-minus-purchase difference before gas across the two exchanges for either standard size triggers extra sampling. `collect`, live `run` and `watch` request both sizes at target offsets of 1, 5, 15, 30 and 45 seconds. A collector allows one burst per minute, with no overlap or recursive triggers. Late slots can be skipped and a failed burst stops early. The actual block time is authoritative. The public audit and staged snapshot record the trigger block and target offset under `request_descriptor.event`. These selective observations have `quotes_only=true`. They can supply later evidence but cannot open new replay signals or trigger alerts. The provider still sees the markets, timing and public pattern. A positive gross difference can disappear after gas.

### Searching local history

On a live local scan, the analyst inside OpenShell B can use these commands. They operate on a temporary read-only copy of evidence known before the snapshot cutoff. No host database is mounted. The analyst decides whether to use the tool.

```bash
/sandbox/agent agent-worker tools history quotes --scheduled-only --size 0.07 --min-net-bps 0
/sandbox/agent agent-worker tools history prices NVDA --limit 3
/sandbox/agent agent-worker tools history news "interest rates" --source www.federalreserve.gov
/sandbox/agent agent-worker tools history outcomes FALSE_POSITIVE
```

Searches support a literal term, an exact source, inclusive `--since` and exclusive `--before` in Unix seconds. Each returns up to 10 rows, newest first, with coverage dates, match count and the number of omitted rows. Quote results count the best routes across all matching rows for the requested size, even when only a few examples are displayed. The data is a bounded sample. Empty results do not establish absence. Quote time refers to the block. Price and news times refer to local receipt. Outcome time refers to settlement.

* Base history includes up to 16,384 earlier quotes, with the best route and modeled net basis points independently for both sizes. Use `--scheduled-only` for signal counts. A later best route can differ from the original route.
* Other markets include up to 4,096 prices from the latest 512 saved snapshots for that market selection.
* News considers up to 512 latest known story versions for that market. Withdrawn and quarantined text stays out. Dedicated crypto history also requires a successful specialist screen.
* Up to 256 prior outcomes come from the same strategy and existing settlement visibility checks.

The additional history file is limited to local live analysis. Hosted scans retain their existing context. A local endpoint operator remains trusted. Archive checks, validation and historical studies use their separate evidence rules. Never interpret a later discovery as evidence available earlier.

### Optional text screening

A single run uses deterministic screening by default. `--live-decision` requests the separately provisioned Nemotron Decision service at `127.0.0.1:8091`. It uses `nemotron-decision.socket` and `~/.config/nemotron-decision/api-key`. Text that fails specialist screening is withheld.

### Change the research rules

Save the analyst's question in **Private instructions**. Restart any active watcher after changing the mandate, model or portfolio. The following example sets a minimum edge of 10 basis points and an edge-to-cost ratio of 2.

```bash
./edgeforager config show
./edgeforager config edge --style mean_reversion --min-edge-bps 10 --min-ratio 2 --require-catalyst
```

To import private data, replace these example paths. The [importer](../rust/decisions/settings.rs) stores copies in `private_oms/` under your data directory. Reimport to refresh them.

```bash
./edgeforager config connect --trades /path/to/trades.csv \
  --positions /path/to/positions.json --orderbook /path/to/orderbook.json
```

### Amazon Bedrock

Use AWS CLI v2 with `aws configure export-credentials`. Each hosted scan requires a Bedrock model and an explicit region. **AWS receives prompts and tool results, which can include private data. Charges may apply.** The optional `models probe` sends a billable synthetic tool request.

```bash
./edgeforager models probe bedrock-oss-20b --bedrock-region eu-west-1
./edgeforager run --live --model bedrock-oss-20b --bedrock-region eu-west-1
```

## Monitoring and alerts

```bash
./edgeforager watch --cycles 5 --no-live-decision
```

Omit `--cycles 5` to keep scanning until interrupted. One watcher runs per data directory. It rereads the public settings each cycle. A command-line `--interval` takes precedence. News runs on the first cycle, after relevant plan changes and on the first eligible cycle after the news interval. Slow public feeds can exceed the target interval. Missed collection slots are skipped. The watcher reuses the selected model. Local specialist screening depends on the saved profile and can be disabled with `--no-live-decision`.

### Connect Telegram or WhatsApp

Run `./edgeforager setup --alerts-only` and select the account, destination and message type. Opting into a setup test sends a real message. Select **Local only** to stop external delivery. The host rereads notification settings before delivery. Templates omit holdings, private sizes and analyst prose. The topic and timing can still disclose interests.

### Why was an alert withheld?

Inspect **Activity**, the card's **Evidence and checks**, and the [sender](../rust/decisions/alerts.rs). Default gates include a verified `REVIEW`, portfolio fit, freshness, score of at least 70, duplicate suppression and a one-hour cooldown. Prediction events are observation-only. Base also requires a fresh, funded recheck on the original route and size after the decision. A late analyst turn can miss this window.

## Linux timers

The example [scan service](../deploy/systemd/edgeforager-scan.service) runs one watch cycle every five minutes with the saved markets. It expects a default data directory and a local model. Confirm `readlink -f ~/.local/bin/edgeforager` points to this checkout and stop any foreground watcher first. A persistent watcher maintains different news and market intervals across cycles.

```bash
mkdir -p ~/.config/systemd/user
install -m 0644 deploy/systemd/edgeforager-scan.* ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now edgeforager-scan.timer
systemctl --user list-timers edgeforager-scan.timer
```

The optional `edgeforager-swarm.timer` checks spare capacity for local studies. Install the matching swarm files and enable that timer separately. Use `systemctl --user disable --now edgeforager-scan.timer` to stop future scans. Disable the swarm timer separately if enabled.

## Integration tests

Run `cargo test --locked --all-targets` for ordinary tests. The [loopback integration test](private-model.md#reproduce-the-checks) uses the real OpenClaw image with a synthetic model. For live checks, pause other scans, confirm model availability and use a separate `EDGEFORAGER_HOME` to keep test evidence apart.

| Command | What it exercises |
|---|---|
| `./edgeforager verify --suite m1` | Paired public Base requests, two private sizes, Inkling 2 Mini verdicts, sandbox probes and managed model shutdown |
| `./edgeforager verify --suite m1 --test-model-switch` | Also starts and stops Nemotron 3.5 Lightning |
| `./edgeforager verify --suite m2` | Live collection, OpenShell denials, hostile text, Decision 8B triage and Inkling 2 Mini validation |
| `./edgeforager verify --suite demo` | Paired checks, live commodities, hostile input, historical settlement and a local alert preview |

Adding `--send-alert` to the demo requests a **real** labeled historical message. The [recorded replay](openshell-agent-2026-12-20.json) and [privacy benchmark](isolated-privacy.md) are historical Python results. Use current test output to assess the Rust build.

## Troubleshooting

- For sandbox failures, check `openshell status`, image access and the effective policies.
- For startup failures, compare `./edgeforager resources` and `./edgeforager models list` with your model paths and server configuration.
- If the dashboard has no cards, run an analyst scan. Collection alone saves public snapshots. Backtests print reports.
- Inspect `state/cards/`, `state/audit/`, `state/staged/` and `state/research/` under the active data directory. Treat the entire directory as sensitive.
