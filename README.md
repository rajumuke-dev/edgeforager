<p align="center">
  <a href="docs/mo-preview.mp4">
    <picture>
      <source media="(prefers-reduced-motion: reduce)" srcset="src/assets/mo-solo.png">
      <img src="docs/mo-preview.gif" width="224" height="224" alt="Mo searches for a lead, spots a golden spark and joins four other scouts inside a glass cube. Open the video preview.">
    </picture>
  </a>
</p>

<h1 align="center">EdgeForager</h1>

<p align="center"><strong>Self-hosted market research with OpenClaw and NVIDIA OpenShell</strong></p>

Meet [Mo](docs/mascot.md), your market scout. Choose your data feeds, then give the OpenClaw agent a private research question. Each research card brings back evidence, the strongest objection and a suggested next check.

**Research only.** EdgeForager has no wallet, holds no signing keys and places no orders. Research cards appear on the local dashboard.

[Install Rust](docs/rust-install.md) · [Try it offline](#try-it-offline) · [Validate an idea](docs/validation.md) · [Choose what to collect](#choose-what-to-collect) · [Run a live scan](#run-a-live-scan) · [DGX Spark and EC2 setup](docs/getting-started.md) · [Contributing](CONTRIBUTING.md)

[![EdgeForager local dashboard with tabs for findings, data collection, private instructions and activity](docs/dashboard.png)](docs/dashboard.png)

[Reports and hackathon evidence](docs/reports/README.md) · [Muse vs Inkling](docs/reports/2026-12-21-muse-vs-inkling.md) · [Mobile dashboard](docs/dashboard-mobile.png) · [Collection settings](docs/collection.png) · [Rust verification results](docs/rust-verification.md)

View [research history and coverage](docs/research-vault.md#research-register-and-experiment-selection) with `./edgeforager swarm --register`. Automatic studies run when an eligible question has enough evidence. Public collection continues while the model waits.

## Try it offline

Would a price gap between two exchanges still cover costs a minute later? Replay a recorded WETH/USDC quote on Base.

Use a Linux checkout containing `Cargo.toml`. The [Rust installer guide](docs/rust-install.md) covers prerequisites and upgrades. The first launch builds the release binary and may download dependencies. Once built, this example uses the [included quotes](config/replay) without a GPU, model, account or network connection.

```bash
./install.sh --check --replay
./edgeforager backtest --idea config/ideas/small-gap.json \
  --holdout-from 2026-12-05T00:45:00Z --as-of 2026-12-05T00:47:00Z
```

Under `strategy`, expect **one signal**, one observed follow-up and zero positive follow-ups. The gap had closed.

| Same route, 0.07 WETH | Estimated net after costs |
|---|---:|
| First quote | +0.0586 USDC |
| Next block | −0.0898 USDC |
| One minute later | −0.1208 USDC |

See the [recorded study](docs/base-calibration.md#a-real-example) for assumptions and limitations. These are simulated quotes. No trade took place.

## Validate an idea

Type a question into **Validation** and an OpenClaw agent in OpenShell C turns it into a test. You can also select **Validate this hypothesis** in a study report to reuse a saved rule. A separate program runs the test on saved prices in a fresh OpenShell workspace. Set your horizon, venue, minimum quoted size, payoff target and friction assumptions under **Validation mandate**. A saved mandate also applies to future live Base reviews.

The historical verifier currently measures Base WETH/USDC quote persistence. For the [recorded four-week sample](docs/validation.md#what-the-recorded-data-showed), nine of 14 positive small quotes passed the dislocation filter. None of those nine stayed positive for one minute. The default ten-outcome minimum kept the result at **insufficient evidence**.

[Validation guide and CLI](docs/validation.md) · [Before and after](docs/validation.md#before-and-after)

## Choose what to collect

Run `./edgeforager dashboard` and open [the local dashboard](http://127.0.0.1:18895/). Select **Collection**, choose markets and feeds, review the **Public request preview** and click **Save collection**. After local setup, open **Findings** and select **Start research** when you're ready.

**Pause research** lets the current scan or study finish and blocks new work until you select **Resume research**. **Stop** also requests cancellation. Once cleanup finishes, **Restart research** starts a fresh scan with the saved settings. Findings and reports stay available throughout. See [research controls](docs/getting-started.md#research-controls) for schedule and CLI behavior.

| Public setting | What you can choose |
|---|---|
| Stocks and ETFs | Up to 32 Yahoo Finance symbols, such as NVDA, AMD and TSLA |
| Commodity futures | Up to 32 futures symbols, including CL=F for oil and GC=F for gold |
| Prediction markets | Active Polymarket events or specific numeric event IDs, with a limit of 1–30 |
| Crypto | WETH/USDC on Base across Uniswap and PancakeSwap, with optional network status |
| Discussions and news | Hacker News search topics, Federal Reserve press releases and Hacker News front-page RSS |
| Schedule and history | Separate market and news intervals, plus a retention period for public history |

The CLI controls the same settings. This example saves a stock and futures watchlist, requests market scans every five minutes and checks news every thirty minutes. Both commands below work without contacting market providers.

```bash
./edgeforager collection --markets stocks,commodities \
  --stocks NVDA,AMD,TSLA --commodities CL=F,GC=F \
  --topics "semiconductors,oil supply" --hacker-news true --rss fed \
  --interval 300 --news-interval 1800
./edgeforager collect --dry-run
```

The [public schedule](docs/operations.md#collection-during-analysis) continues during analysis. A price gap on Base can trigger up to five additional observations of both sizes. The local live analyst can [search prior evidence](docs/operations.md#searching-local-history) without making an external request.

**Providers can see the instruments, search terms and timing.** Keep holdings, risk limits and research questions out of public topics. After setup, use **Private instructions** for a question such as “Does the price move in AMD increase the semiconductor exposure I already have?” The analyst receives those instructions. The collector only receives the public plan.

See [collection controls and overrides](docs/getting-started.md#collection-controls) for venue filters, retention and scheduling.

## Run a live scan

Prepare [local inference](docs/getting-started.md#local-inference) or [Amazon Bedrock](docs/getting-started.md#amazon-bedrock). The local example requires OpenClaw, a running OpenShell gateway and a tool-capable model. Choose the local-only option during setup.

```bash
./install.sh --check
./edgeforager setup
./edgeforager collect --dry-run
```

Choose a command based on what you want to do next.

| Command | Result |
|---|---|
| `./edgeforager collect` | Fetch and archive one public snapshot without running the analyst |
| `./edgeforager run --live` | Collect the saved markets and analyze the snapshot |
| `./edgeforager watch --cycles 5` | Run five live cycles using the saved schedule |
| `./edgeforager run --asset-class crypto --live` | Override the saved markets for one dedicated Base scan |
| `./edgeforager dashboard --terminal` | Read ranked findings over SSH |

Open **Findings** to inspect each verdict and its evidence. A `REVIEW` verdict means an idea merits investigation. The score ranks candidates and does not predict returns.

Select **View decision report** on any finding to see the saved snapshot, analyst recommendation, review checks and any later paper outcome. **Reports** lists recent decisions and completed studies. A decision link stays tied to that card even if another scan uses the same block.

The run timeline follows the recorded UTC timestamps. When two researcher sessions overlap, their activity appears side by side for that interval. It returns to one column as soon as a single session remains. A dash means the event time was unavailable. The existing research scheduler still runs workers sequentially.

Reports are private. Study tool arguments and results can contain research text. Decision traces retain named checks, selected results and fingerprints in place of raw portfolio tool output. Expand a call in the timeline to inspect the task or returned evidence. The report marks missing history and truncated excerpts. Only completed studies and saved decisions have reports.

**Bedrock sends prompts and tool results, including private data they contain, to AWS.** Hosted inference requires a Bedrock model and an explicit `--bedrock-region` on each run or watch. AWS charges can apply. Local scans have no automatic cloud fallback.

## How EdgeForager works

**OpenClaw** runs the agents that investigate ideas and design tests. **NVIDIA OpenShell** gives each step a separate workspace and controls what it can reach. Only the collector can contact data providers.

[![OpenShell A collects data. In B an OpenClaw agent explores the idea. In C OpenClaw can design a test for a typed question and a separate program checks the numbers. Scan results appear as research cards on the dashboard.](docs/architecture.png)](docs/architecture.svg)

For a scan, open **Findings** on the local dashboard. Each research card links to the evidence behind the answer. For a question you enter directly in **Validation**, see **Validation history**.

[Follow the data through the three steps](ARCHITECTURE.md) · [See when OpenClaw designs a test](ARCHITECTURE.md#3-check-the-idea-in-openshell-c)

## Development

Run the offline checks from the repository root.

```bash
cargo fmt --all -- --check
cargo test --locked --all-targets
./edgeforager --help
```

See [parallel backtests](docs/getting-started.md#parallel-backtests), [the replay benchmark](docs/rust-install.md#check-correctness-and-measure-offline-replay) and [contribution guidelines](CONTRIBUTING.md). Keep private settings, chat destinations, cards and raw logs out of issues and pull requests.

## License

EdgeForager’s original code and documentation are licensed under the [Apache License 2.0](LICENSE). The embedded [Inter](rust/web/inter-OFL.txt), [JetBrains Mono](rust/web/jetbrainsmono-OFL.txt) and [Source Serif 4](rust/web/sourceserif4-OFL.txt) fonts include their Open Font Licenses. Third-party software, model weights and market data remain subject to their own terms. Check the relevant provider’s permissions before collecting or redistributing data.
