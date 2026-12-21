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

[Start on AWS](docs/ec2-launch.md) · [Install Rust](docs/rust-install.md) · [Try it offline](#try-it-offline) · [Validate an idea](docs/validation.md) · [Choose what to collect](#choose-what-to-collect) · [Run a live scan](#run-a-live-scan) · [Telegram alerts](#set-up-telegram-alerts) · [DGX Spark and EC2 setup](docs/getting-started.md) · [Contributing](CONTRIBUTING.md)

[![Example archive finding in the local dashboard with Findings, Test an idea, Settings and Activity](docs/dashboard.png)](docs/dashboard.png)

[Reports and hackathon evidence](docs/reports/README.md) · [Muse vs Inkling](docs/reports/2026-12-21-muse-vs-inkling.md) · [Mobile dashboard](docs/dashboard-mobile.png) · [Collection settings](docs/collection.png) · [Rust verification results](docs/rust-verification.md)

The dashboard has four tabs.

| Tab | Use it to |
|---|---|
| [Findings](http://127.0.0.1:18895/#/findings) | Review ranked findings or open [saved reports](http://127.0.0.1:18895/#/reports) for supporting evidence. |
| [Test an idea](http://127.0.0.1:18895/#/validation) | Try a hypothesis against saved quotes and inspect previous tests. |
| [Settings](http://127.0.0.1:18895/#/collection) | Choose data feeds, give the analyst private instructions or configure [Telegram alerts](#set-up-telegram-alerts). |
| [Activity](http://127.0.0.1:18895/#/system) | Check scan progress, feed errors, available models and system resources. |

View [research history and coverage](docs/research-vault.md#research-register-and-experiment-selection) with `./edgeforager swarm --register`. Automatic studies run when an eligible question has enough evidence. Public collection continues while the model waits.

## Start on a Linux GPU or DGX Spark

On Ubuntu 24.04 with a working NVIDIA driver and KVM access, start from a matching EdgeForager package or a [source checkout](docs/rust-install.md).

```bash
./install.sh --gpu=starter
```

For a fresh profile this sets up OpenShell, installs a missing CUDA `llama-server` and gets Qwen 3.5 4B. Allow up to 3.6 GB for the runtime and weights, plus sandbox images. The installer verifies a local tool call before opening [Findings](http://127.0.0.1:18895/). Check the quote and select **Start research**.

Already have a server and model? Run `./install.sh --gpu` for a catalog preset or `./install.sh --gpu=/path/to/chat.gguf` for your own file. See the [Linux GPU guide](docs/linux-gpu.md) for requirements, checks and separate profiles.

## First live snapshot on EC2

**Need a new instance?** Use the [developer launch template](docs/ec2-launch.md) to start a dedicated, time-limited trial with Amazon Ergo and a private dashboard.

**Fresh Ubuntu 24.04 x86_64 instance?** Use the [prebuilt developer package instructions](docs/ec2-developer.md#first-login-on-a-fresh-host) and run `./install.sh --developer`. With KVM access this installs OpenShell in your home and starts live quotes without sudo.

Already have a build and a connected gateway? In the checkout, run

```bash
./install.sh --preview
```

[Forward port 18895 over SSH](docs/ec2-developer.md#open-the-dashboard) and open [Findings](http://127.0.0.1:18895/). Look for a timestamped quote. Choose **Refresh quotes** to fetch another snapshot. The preview skips the setup wizard, AWS sign-in and model calls. It uses a connected OpenShell gateway. Market providers can see requested symbols and topics.

**Building from source?** See [Ubuntu host preparation](docs/getting-started.md#prepare-a-fresh-ubuntu-ec2-instance). For optional research, expand **Add research and phone alerts** or follow the [EC2 access guide](docs/ec2-developer.md#add-amazon-ergo). Bedrock calls are billable and Amazon Ergo can route data globally.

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

Type a question into **Test an idea** and an OpenClaw agent in OpenShell C turns it into a test. You can also select **Validate this hypothesis** in a study report to reuse a saved rule. A separate program runs the test on saved prices in a fresh OpenShell workspace. Set your horizon, venue, minimum quoted size, payoff target and friction assumptions under **Validation mandate**. A saved mandate also applies to future live Base reviews.

The historical verifier currently measures Base WETH/USDC quote persistence. For the [recorded four-week sample](docs/validation.md#what-the-recorded-data-showed), nine of 14 positive small quotes passed the dislocation filter. None of those nine stayed positive for one minute. The default ten-outcome minimum kept the result at **insufficient evidence**.

[Validation guide and CLI](docs/validation.md) · [Before and after](docs/validation.md#before-and-after)

## Choose what to collect

Run `./edgeforager dashboard` and open [the local dashboard](http://127.0.0.1:18895/). Select **Settings → Data feeds**, choose markets and feeds, review the **Public request preview** and click **Save collection**. After local setup, open **Findings** and select **Start research** when you're ready.

Start with any question in **Settings → Private instructions**. [Review suggested data feeds](docs/operations.md#plan-from-a-private-question) before saving changes. See [what extra data improved in testing](docs/reports/2026-12-21-collection-rounds.md).

To monitor several questions, choose **+ New mandate**. Give it a name and a private question. New mandates start paused. The system suggests feeds from the question, or copies the selected feeds if no target is recognized or suggestions are disabled. Review **Data feeds**, save any changes and select **Enable mandate**. Switch mandates on either settings tab to edit the question and feeds independently. Pausing or deleting a mandate preserves past findings. The first mandate can be renamed or paused.

The vertical list shows all mandates and supports search above six entries. There is no fixed mandate count. The dashboard watcher and `./edgeforager watch` run every enabled mandate. Full analyses take turns on the local model, so a busy system can collect more often than it reviews each question. Identical public plans share a collection, with separate private analysis and findings. Each mandate has its own market and news intervals. Retention, portfolio, model and Telegram preferences are shared. Activity shows the last result and last valid card for each active mandate. The single-plan commands `collection`, `collect`, `run` and an explicit `watch --asset-class` use the first mandate as their starting point.

**Pause research** lets the current scan or study finish and blocks new work until you select **Resume research**. **Stop** also requests cancellation. Once cleanup finishes, **Restart research** starts a fresh scan with the saved settings. Findings and reports stay available throughout. See [research controls](docs/getting-started.md#research-controls) for schedule and CLI behavior.

| Public setting | What you can choose |
|---|---|
| Stocks and ETFs | Up to 32 Yahoo Finance symbols, such as NVDA, AMD and TSLA |
| Commodity futures | Up to 32 futures symbols, including CL=F for oil and GC=F for gold |
| Prediction markets | Active Polymarket events or specific numeric event IDs, with a limit of 1–30 |
| Crypto | WETH/USDC on Base across Uniswap and PancakeSwap, with optional network status |
| Discussions and news | Hacker News topics, macro and market news, selected AI lab announcements, adoption reports and CoreWeave and Oracle investor releases |
| Benchmarks and adoption | QQQ as a comparison only and Hugging Face download counts as a proxy for open model adoption |
| Schedule and history | Separate market and news intervals, plus a retention period for public history |

The CLI controls the first mandate’s settings. This example saves a stock and futures watchlist, requests market scans every five minutes and checks news every thirty minutes. Both commands below work without contacting market providers.

```bash
./edgeforager collection --markets stocks,commodities \
  --stocks NVDA,AMD,TSLA --commodities CL=F,GC=F \
  --topics "semiconductors,oil supply" --hacker-news true --rss fed \
  --interval 300 --news-interval 1800
./edgeforager collect --dry-run
```

The [public schedule](docs/operations.md#collection-during-analysis) continues during analysis. A price gap on Base can trigger up to five additional observations of both sizes. The local live analyst can [search prior evidence](docs/operations.md#searching-local-history) without making an external request.

**Providers can see the instruments, search terms and timing.** Keep holdings, risk limits and research questions out of public topics. After setup, use **Settings → Private instructions** for a question such as “Does the price move in AMD increase the semiconductor exposure I already have?” The analyst receives those instructions. The collector only receives the public plan.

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

Open [**Findings → For review**](http://127.0.0.1:18895/#/reviews) to see all saved `REVIEW` decisions, newest first, including historical replays. The badge counts decisions, so the same market can appear more than once. Select **Research mandate** to narrow either **Ranked findings** or **For review**. **No recorded mandate** includes older decisions without a mandate ID. The selection only changes what you see. The default ranked view shows the latest decision for each enabled mandate at its current revision. Select a mandate to see more decisions. Ranked views collapse repeat observations of the same instrument at the same timestamp and put incomplete evidence after clean results. Saved reviews retain their full history.

Open **Ranked findings** to inspect each verdict and its evidence. A `REVIEW` verdict means an idea merits investigation. The score ranks candidates and does not predict returns.

Select **View decision report** on any finding to see the saved snapshot, analyst recommendation, review checks and any later paper outcome. **Findings → Saved reports** lists recent decisions and completed studies. A decision link stays tied to that card even if another scan uses the same block.

The run timeline follows the recorded UTC timestamps. When two researcher sessions overlap, their activity appears side by side for that interval. It returns to one column as soon as a single session remains. A dash means the event time was unavailable. The existing research scheduler still runs workers sequentially.

Reports are private. Study tool arguments and results can contain research text. Decision traces retain named checks, selected results and fingerprints in place of raw portfolio tool output. Expand a call in the timeline to inspect the task or returned evidence. The report marks missing history and truncated excerpts. Only completed studies and saved decisions have reports.

**Bedrock sends prompts and tool results, including private data they contain, to AWS.** Hosted inference requires a Bedrock model and an explicit `--bedrock-region` on each run or watch. AWS charges can apply. Local scans have no automatic cloud fallback.

## Set up Telegram alerts

Alerts are optional. Create a profile with `./edgeforager setup` first. Choose **Local only** during initial setup if you plan to pair a new bot. Use one of the following options for a single private Telegram chat.

### Pair a dedicated bot

1. In Telegram, open [@BotFather](https://t.me/BotFather). Send `/newbot` and follow the prompts. Keep the token private.
2. Send `/setjoingroups` to BotFather, select the new bot and disable group invitations. Leave this dedicated bot disconnected from webhooks and other clients.
3. Run `./edgeforager alerts pair --qr` in a private terminal on the host with `systemd-ask-password` installed. Enter the token only at the hidden prompt. Scan the private QR code with your phone, tap **Start**, then press Enter on the host within five minutes. If there is already a single OpenClaw owner, open the bot and tap **Start** directly. The terminal uses that owner without a QR code.
4. Enter the eight-digit Telegram code in that terminal within five minutes. Pairing replaces the previous destination and selects private reminders. Check **Settings → Alerts** for confirmation.

The QR option reads pending Telegram updates once to match the random Start link. It ignores unrelated messages. To avoid that lookup, tap **Start** and use `./edgeforager alerts pair` with your numeric Telegram ID. Never share the QR code, link, token or verification code.

### Use an existing OpenClaw bot

Run `./edgeforager setup --alerts-only` and select the existing Telegram connection. The default account must use `dmPolicy: "allowlist"`. The sole Telegram sender in `channels.telegram.allowFrom` must match the sole owner in `commands.ownerAllowFrom`. Any default-account override must agree. Group destinations are blocked. The shared bot keeps its existing command permissions.

### Verify delivery and choose when to receive alerts

Run `./edgeforager alerts status` to check the configuration without showing the chat ID. Run `./edgeforager alerts test` to **send one real test message**. Check the private chat on your phone. If delivery fails, confirm you tapped **Start** on the correct bot and check the [Telegram setup requirements](docs/operations.md#private-telegram-alerts).

Start `./edgeforager dashboard` and open [Settings → Alerts](http://127.0.0.1:18895/#/alerts). Choose **Immediate**, **Daily digest** or **Muted**. To save, run `./edgeforager alerts code` on the host and paste the single-use code into **Owner approval** within five minutes. Only people you trust should have access to the host account.

![Telegram delivery options and private reminder preview with an example profile](docs/telegram-alerts.png)

The **Phone preview** shows an example without messaging your chat. Immediate stock and futures alerts include the quote time, move from the reference close and price levels to check on a fresh quote. Base alerts identify the route and the two blocks checked. Private reminders omit these details.

Open **Findings** and select **Start research** if monitoring is off. **Settings → Alerts** shows delivery for each mandate. Every enabled mandate uses the paired chat. Pausing or changing a mandate prevents its pending findings from triggering immediate alerts. Immediate alerts require a fresh, validated finding and default to a minimum score of 70 with a one-hour cooldown per market. The daily digest checks the previous 24 hours on the first watch cycle after 08:00 UTC and skips empty days. **Send a private reminder only** hides market details and counts. Telegram still sees the destination and timing.

## How EdgeForager works

**OpenClaw** runs the agents that investigate ideas and design tests. **NVIDIA OpenShell** gives each step a separate workspace and controls what it can reach. Only the collector can contact data providers.

[![OpenShell A collects data. In B an OpenClaw agent explores the idea. In C OpenClaw can design a test for a typed question and a separate program checks the numbers. Scan results appear as research cards on the dashboard.](docs/architecture.png)](docs/architecture.svg)

For a scan, open **Findings** on the local dashboard. Each research card links to the evidence behind the answer. For a question you enter directly in **Test an idea**, see **Validation history**.

[Follow the data through the three steps](ARCHITECTURE.md) · [See when OpenClaw designs a test](ARCHITECTURE.md#3-check-the-idea-in-openshell-c)

## Development

Run the offline checks from the repository root.

```bash
cargo fmt --all -- --check
cargo test --locked --all-targets
node --test tests/*.test.cjs
./edgeforager --help
```

See [parallel backtests](docs/getting-started.md#parallel-backtests), [the replay benchmark](docs/rust-install.md#check-correctness-and-measure-offline-replay) and [contribution guidelines](CONTRIBUTING.md). Keep private settings, chat destinations, cards and raw logs out of issues and pull requests.

## License

EdgeForager’s original code and documentation are licensed under the [Apache License 2.0](LICENSE). The embedded [Inter](rust/web/inter-OFL.txt), [JetBrains Mono](rust/web/jetbrainsmono-OFL.txt) and [Source Serif 4](rust/web/sourceserif4-OFL.txt) fonts include their Open Font Licenses. Third-party software, model weights and market data remain subject to their own terms. Check the relevant provider’s permissions before collecting or redistributing data.
