# Running EdgeForager

[Install the Rust CLI](rust-install.md) · [Collection](#choose-what-to-collect) · [Monitoring and alerts](#monitoring-and-alerts) · [Linux timers](#linux-timers) · [Integration tests](#integration-tests)

Run commands from the checkout. The first launch builds the locked release binary if needed. The [offline replay](rust-install.md#replay-with-the-bundled-data) needs no profile or model.

## Existing installations

EdgeForager stores data in `~/.edgeforager/`. To migrate an existing installation, stop its timers and move the data directory here before starting EdgeForager. Use `EDGEFORAGER_HOME` to select another location and `EDGEFORAGER_LLAMA_SERVER` to override the inference executable.

Until you save `collection.json`, an older profile's interests and venues select matching markets. Check `./edgeforager collect --dry-run` before going live. The installer preserves existing command links. Use `./edgeforager` to target this checkout.

## Prepare the host

For [public quotes only](ec2-developer.md), use `./install.sh --preview` with a connected OpenShell gateway.

For full research, use Linux, Rust 1.94.1 or later, build tools, OpenClaw and a running OpenShell gateway. Check [model paths](../config/models.json) or [configure a local endpoint](private-model.md). The first live scan can pull the Debian and OpenClaw images.

```bash
./install.sh --check
./edgeforager resources
./edgeforager models list
./edgeforager setup
./edgeforager dashboard
```

Choose **Local only** for notifications to keep results on the host. The chat model is a separate choice. For local inference choose an installed model or a trusted endpoint. Select a paper size of 0.07 or 0.70 WETH for Base. A missing or insufficient USDC balance blocks Base alerts.

Open [the local dashboard](http://127.0.0.1:18895/) and keep it private. Run other commands in a second terminal. Over SSH, use `./edgeforager dashboard --terminal` for ranked findings.

## Plan from a private question

In **Settings → Private instructions**, type a research question. The first preview uses local rules. Saving instructions lets an installed managed model check the question in the background. The dashboard shows inferred instruments, potential public feeds and measurements it cannot obtain. **Review suggested feed changes** merges suggestions into the current draft. Check the public preview and choose **Save collection** to change requests. The watcher reads saved changes on its next public cycle. Manually created mandates start paused. Review suggested sources or copy the selected feeds. If no market is recognized, the draft uses the selected feeds. Use the search field above long lists to filter by name, symbol or question.

Use the CLI to inspect the same suggestions without editing settings. Omit the question flag to read standard input. The optional model must be a managed local llama-server model. The planner sends no inference request to a hosted service. The analyst's separate Bedrock opt-in still applies.

```bash
printf '%s\n' 'Does a drought in Brazil lead coffee futures?' | ./edgeforager evidence --model inkling-2-mini
./edgeforager evidence --question 'How do Fed releases affect ticker TLT and gold?'
```

For less familiar symbols, write `ticker XYZ`, `$XYZ` or a futures code like `KC=F`. Use `event 770451` for a specific numeric Polymarket event. Confirm the outcome and expiry. Inferred tickers and venues can be wrong. The collector can request only supported feeds. The model cannot add a domain, submit a transaction, or turn the private question into a public search term.

| Extra | Public observations | Limits |
|---|---|---|
| `downloads` | [Hugging Face download counts](https://huggingface.co/docs/hub/main/en/models-download-stats) for the eight most downloaded text-generation models at capture time | The rolling 30-day totals are a proxy. Never add overlapping windows, assume identical cohorts, or infer distinct users, paid tokens or cloud revenue. |
| `tech-index` | QQQ session return from Yahoo Finance, separately from stock targets | Report stock minus benchmark in percentage points only for USD quotes on the same UTC date within five minutes. Relative price moves alone cannot establish a news effect. |
| `macro` | Treasury 10-year nominal and real rates, Yahoo DX-Y.NYB | Current-year Treasury history, latest five readings. A date alone gives no intraday publication time. |
| `releases` | BLS CPI-U and seasonally adjusted nonfarm payroll levels | Up to 13 months by series. Retains receipt time, skips missing months and caches attempts for three hours per profile to respect [API limits](https://www.bls.gov/developers/api_FAQs.htm). No vintage or consensus-surprise data. |
| `books` | Polymarket bids and asks for both tokens and recent trades | First eight markets, up to ten levels per side and ten trades per market. Overlapping windows can repeat trades. No wallet fields. |
| `execution` | Supplemental Base quotes at 0.02 and 0.35 WETH, RPC elapsed time and receipt counts | Same numbered block and checked pool prices. Whole-block failures and request duration cannot measure route failures or transaction inclusion latency. The two standard sizes still drive automated rechecks. |
| `reference` | Gold API spot gold and silver for GC=F and SI=F, Coinbase ETH/USD book and trades for Base | For delayed metal futures, the collector compares the nearest archived live spot observation within 60 seconds when available. It retains the original comparison, timestamps and source snapshot. The match is retrospective context only and never extends quote freshness. |

Live analysis checks receipt coverage, price age, reference skew, matching market IDs, two-sided books and recent trades. The one-hour trade and 60-second reference skew thresholds are conservative defaults. A missing required observation prevents an affirmative review. A predictive question needs a separate historical comparison. The public collection still follows the approved schedule. Supplemental observations accumulate forward in the staged archive. Use `history measurements` in the local analyst to inspect prior samples or `read_supplement` for the current snapshot.

## Choose what to collect

In **Settings → Data feeds**, select the markets, enter public symbols and topics, then inspect **Public request preview** before choosing **Save collection**. Saving settings does not launch a scan. Providers can see requested symbols, topics and timing. Keep sensitive criteria in **Settings → Private instructions**.

| Control | Available choices |
|---|---|
| Stocks and ETFs | Up to 32 distinct uppercase Yahoo Finance symbols |
| Commodity futures | Up to 32 symbols such as `CL=F`, `GC=F` and `HG=F` |
| Prediction markets | Up to 30 numeric Polymarket event IDs, or leave blank for active events. Set the result limit from 1 to 30. |
| Crypto | WETH/USDC on Base, both public sizes across Uniswap and PancakeSwap. Network status is optional. |
| Discussions | Toggle Hacker News search. Enter up to 12 comma-separated terms, or leave blank for market defaults. |
| RSS and Atom | Federal Reserve (`fed`), CNBC (`markets`), BLS releases (`cpi`, `jobs`) and Hacker News (`hn`). BLS Atom access can return HTTP 403. Monthly levels remain available through `--extras releases`. |
| Lab and issuer news | OpenAI (`openai`), [Anthropic newsroom](https://www.anthropic.com/news) (`anthropic`, read directly from the publisher), Google AI (`google-ai`), Hugging Face (`huggingface`), CoreWeave (`coreweave`) and Oracle (`oracle`). The newest four items per feed go through screening. Anthropic dates have day precision. Midnight UTC marks the publication day. Use the first observation for timing. Investor releases provide context for financing terms and contracts. |
| Adoption reports | `lab-usage` uses a fixed public Google News search for dated lab headlines with user or token counts. Up to six headlines are screened. Verify any number against a primary source. Reports can overlap and publication dates may differ from measurement dates. |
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

Save the analyst's question in **Settings → Private instructions**. The watcher reloads enabled mandates and their public feeds each cycle. Market and news intervals are independent per mandate. The timer uses saved due times and can wait up to 15 seconds for an imminent slot. Only continuous watch staggers the initial turns. On a skipped RSS refresh, non-crypto scans can use cached, screened headlines from selected sources known before the cutoff. These are marked cached and do not count as fresh catalysts. Manually created mandates start paused. Each can be edited or paused separately. Restart any active watcher after changing the model or portfolio. The following example sets a minimum edge of 10 basis points and an edge-to-cost ratio of 2.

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

Use AWS CLI v2 with `aws configure export-credentials`. Each hosted scan requires a Bedrock model and an explicit region. **AWS receives prompts and tool results, which can include private data. Charges may apply.** The optional `models probe` sends a billable synthetic tool request. [Amazon Ergo](getting-started.md#first-look-with-amazon-ergo) uses global cross-region routing.

```bash
./edgeforager models probe bedrock-oss-20b --bedrock-region eu-west-1
./edgeforager run --live --model bedrock-oss-20b --bedrock-region eu-west-1
```

## Monitoring and alerts

```bash
./edgeforager watch --cycles 5 --no-live-decision
```

Omit `--cycles 5` to keep scanning until interrupted. One watcher runs per data directory. It rereads the public settings each cycle. A command-line `--interval` takes precedence. News runs on the first cycle, after relevant plan changes and on the first eligible cycle after the news interval. Slow public feeds can exceed the target interval. Missed collection slots are skipped. The watcher reuses the selected model. Local specialist screening depends on the saved profile and can be disabled with `--no-live-decision`.

### Prediction market price alerts

On a fresh profile, Linux `setup` offers an enabled Polymarket and Kalshi mandate with related news every ten minutes. **Start research** runs it. The CLI’s main research mandate starts paused. Use `watch --cycles 1` to sample the enabled roster once. Single-plan commands such as `collect` and `run --live` still use the main collection.

Answer **no** or pass `--no-starter` to skip the example. Unattended setup includes it unless you supply a custom collection, question or crypto size/balance. Existing desktop and analyst setups keep their choices. In **Settings → Private instructions**, select the watch to rename, edit, pause or delete it. Change its interval and news under **Data feeds**. Editing the question leaves the fixed price and liquidity thresholds unchanged.

To add it manually, open **Settings → Data feeds** for a dedicated mandate. Select only **Prediction markets** and **Polymarket and Kalshi**. Leave event IDs empty and turn off Hacker News and other feeds. Select **Include related news** if you want article links. Check the public request preview, save and enable the mandate.

To preview the same configuration for the default mandate without saving or contacting a provider, run the following command.

```bash
./edgeforager collection --markets prediction-markets --event-ids '' \
  --hacker-news false --rss '' --extras event-moves,event-news --dry-run
```

Remove `,event-news` for venue details alone. Remove `--dry-run` to save. The preset uses both venues and fixed thresholds. A full catalogue scan can take several minutes and make hundreds of requests. A ten-minute scan interval is a useful starting point.

The `event-moves` setting discovers open contracts by Polymarket tags and Kalshi categories and titles for politics, elections, geopolitics, AI and economics. It ignores the manual Polymarket event count. The roster watcher saves the first positive YES trade price for each contract silently. Later scans compare each price with the preceding valid observation on the same venue. Both YES prices must be at least 10¢ and below 90¢. A contract that returns to this range needs one more in-range reading before it can trigger an alert. A move from 40¢ to 47¢ clears the price threshold at +17.5%. Exactly 15% in either direction stays quiet.

For each qualifying price move, the public collector requests the [Polymarket order books](https://docs.polymarket.com/api-reference/market-data/get-order-book) for both outcome tokens or the [Kalshi order book](https://docs.kalshi.com/api-reference/market/get-market-orderbook) for the contract. A Kalshi bid on the opposite outcome supplies an ask at one dollar minus the bid. Providers see the requested public identifiers. The amount and notification settings stay local.

The best YES ask and the best NO ask must **each** have at least $100 equivalent available before fees. At 40¢, that requires 250 shares at that price. Sizes at worse prices do not count. Empty, missing, crossed or stale books cannot trigger an alert. The freshness window is two minutes from the Polymarket book timestamp or Kalshi receipt time. The dashboard separates low liquidity from unavailable data. Quotes can change before execution.

Immediate alerts group qualifying contracts by scan. Each new qualifying move can trigger an alert even during a trading review cooldown. These checks use prices directly, without a model verdict or portfolio score. Pauses, changes to the mandate and gaps longer than two intervals plus five minutes reset the comparison. Times refer to observations. Trades can be older. Brief moves between polls and contracts missing from the selected categories can go unseen. A partial capture still checks available prices and records a coverage warning.

With **Include related news** (`event-news`), detailed movement alerts can include one related headline, publisher, publication time in UTC and article link. This option follows the catalogue scan interval, independently of the general RSS interval. The public collector makes up to five fixed Google News RSS searches for politics, world events, AI, economic data and fuel prices alongside each catalogue scan. It never sends contract titles, triggers or private text to Google. Matching runs locally against a selection of publishers and only considers reports from the 24 hours up to the price observation. A match is background only and cannot establish why a price moved.

When news is off or there is no close match, the alert uses a short excerpt from the venue’s resolution rules or its listed end time if available. Check the full terms at the market link. Missing context never disqualifies a move. Private reminders and daily counts omit this detail.

Check **Alerts** for venue counts and **Activity** for coverage. The local `state/event-moves/` folder holds the rolling baseline and movement receipts, including the displayed context. The receipts stay local after the public snapshot retention period. Price checks generate no trading cards.

### Private Telegram alerts

Open [Settings → Alerts](http://127.0.0.1:18895/#/alerts) on the host. New profiles start with local delivery only. The preview uses an illustrative quote. It never sends a message.

* **Immediate** sends each qualifying trading review once per cooldown. [Prediction market price alerts](#prediction-market-price-alerts) use the separate movement and liquidity checks above. The defaults are a score of 70 or higher and 60 minutes per market.
* **Daily digest** counts distinct qualifying markets in a 24-hour period ending at 08:00 UTC. The first completed watch cycle after the cutoff checks the previous period and skips empty days. A paused scanner cannot send a digest. Only the most recent complete period is eligible. Changes to the destination or settings can exclude earlier observations.
* **Muted** pauses automatic delivery. A manual test still sends a real message.
* **Send a private reminder only** omits public market details and counts. Telegram still sees the time and destination. The other templates share public market facts or the digest count. Holdings, order sizes and analyst text stay out of alerts.

Run `edgeforager alerts code` in the owner's terminal to save preferences. Paste the single-use code into **Owner approval** within five minutes. The dashboard cannot set a recipient or a bot token. Keep the host account private. Anyone able to execute commands as that operating-system user can manage alerts. The loopback dashboard session alone does not authenticate an individual.

**Existing OpenClaw bot.** Run `./edgeforager setup --alerts-only` to select an existing connection. Telegram requires a single matching owner and allowed sender on the default account with the direct-message policy set to `allowlist`. The host rechecks this before sending. Group destinations and other recipients are blocked. Other uses of the shared OpenClaw bot, including inbound commands, retain their existing policies.

**Dedicated send-only bot.** After profile setup, create a fresh bot in [BotFather](https://t.me/BotFather) with `/newbot`. Use [`/setjoingroups`](https://core.telegram.org/bots/features#botfather) to disable group invitations and tap **Start** in the new private chat. Keep this bot separate from gateways, webhooks and other clients. Run `edgeforager alerts pair` in a local Linux terminal with `systemd-ask-password`. Enter the new token at the hidden prompt, then enter the verification code from Telegram. When no existing OpenClaw owner is available, supply your own numeric Telegram user ID or choose [QR pairing](telegram.md#pair-a-dedicated-bot) with `edgeforager alerts pair --qr`. The QR option reads up to 100 pending updates once to match a private Start link. It discards the contents after matching. Pairing switches delivery to the dedicated bot and enables private reminders. The host stores the token in an owner-only `telegram-bot.json` in the profile directory. EdgeForager does not poll for incoming commands. Revoke the token in BotFather if you retire the bot.

Use `edgeforager alerts status` for a redacted check or `edgeforager alerts test` to send one real Telegram message. A receipt means Telegram accepted the message. Check the phone to confirm it arrived. For WhatsApp or local-only delivery, use `./edgeforager setup --alerts-only`.

### Why was an alert withheld?

Inspect **Activity**, the card's **Evidence and checks**, and the [sender](../rust/decisions/alerts.rs). Default gates include a verified `REVIEW`, portfolio fit, freshness, score of at least 70, duplicate suppression and a one-hour cooldown. Prediction events are observation-only. Base also requires a fresh, funded recheck on the original route and size after the decision. A late analyst turn can miss this window.

## Diagnosing incomplete scans

Check **Activity** for each enabled mandate’s last result and last valid card. A completed scan may legitimately report insufficient evidence. Validation failures and execution failures are separate. The local run log lives in `state/audit/mandate_runs.jsonl`. It records the mandate ID and revision, capture, status, card ID if any and completion time. It omits prompts and raw provider errors. The latest invocation summary in `state/audit/watch_soak.json` can be replaced by a later invocation.

On DGX Spark the watcher checks cooling headroom before each local decision model turn, including the first one after a timer wake. It can wait about a minute before the normal admission check. A temperature stop appears in Activity as **Temperature limit reached**. The watcher leaves that attempt failed and keeps the existing safety limits.

### Reading recorded comparisons

Findings and decision reports use retained snapshots. They show up to eight stock or futures moves from the reference close and the dates on the recorded Treasury figures. A requested tech benchmark comparison requires USD returns on the same UTC day, at most five minutes apart. Yield and monthly data freshness is evaluated at capture time.

For mixed feeds the dashboard also shows up to four two-sided Yes book midpoints in the 2%–98% range. Each change in percentage points compares two observed endpoints. It says nothing about trading between those observations. The comparison uses the preceding live decision for the same strategy and mandate revision, completed before the current capture. Contract, outcome and rule identifiers must agree, and both books must be available and at most an hour old at their own captures. When a retained snapshot is unavailable, the dashboard omits the comparison or reports a missing baseline. The display does not rescore old decisions.

For mixed futures and event feeds, contract volume alone cannot qualify a future. Delayed metal prices need a spot observation within 60 seconds of their timestamp. An interval longer than the feed delay can leave gaps. Check the reported time difference before interpreting the comparison.

An explicit alternative such as “or diverges at least 1.5 pp from QQQ” can qualify a stock using aligned quotes. The private minimum still applies. For CoreWeave and Oracle mandates asking for same-session news corroboration, a review requires a screened headline from the issuer or naming the issuer or ticker on the quote's UTC date, no later than the quote. This conservative check does not establish causation. A prior-day disclosure or an industry story without the issuer can still provide background.

Named live scans recall outcomes from the same mandate revision. Stock and futures paper results start at the first matching fresh quote observed after the delivery check, within one hour. The subsequent quote must fall from the requested horizon through five minutes later. Missing or late observations stay unscored. The result records elapsed time. Prices are observations, not fills. Existing settlements are retained.

## Daily working hours

Use **Settings → Working hours** or the following commands in the same profile as the watcher.

```bash
./edgeforager config hours --start 08:00 --end 20:00
./edgeforager config hours
```

Use `./edgeforager config hours --off` to remove the limit. The optional setting lives in `state/research-hours.json`. The research host uses local 24-hour time. The start is inclusive and the end exclusive. For example, `22:00` to `06:00` includes midnight. The two times must differ.

- A continuous watcher releases its managed model and waits outside the window. It discards pending scans and confirmations and resumes with fresh data. Existing requests and cleanup may finish after the cutoff.
- Timer jobs, finite watches, metal reference checks and automatic studies skip closed hours. They exit at the cutoff and need a new invocation to run again. Installed timers keep their normal cadence. Missed scans do not queue up.
- Automatic alerts, including health and daily notifications, are suppressed outside hours. Choose hours that include your daily timer if you want that report. Health checks start a new interval when the window opens.
- Manual `run` and `research` report the hold. Explicit `collect`, idea validation, offline replay and the dashboard remain available. Changing hours preserves manual Pause and Stop and never enables a paused mandate.

## Linux timers

The example [scan service](../deploy/systemd/edgeforager-scan.service) starts a watcher on a five-minute timer. With `watch --until-idle`, the public collector keeps its own schedule if the analyst is busy. The analyst processes enabled mandates in turn. One newer pending collection can replace stale inputs for an unstarted question of the same revision. A public plan shared by several questions is fetched once per round. Once caught up, the watcher completes any remaining Base checks and returns control to the timer. It runs without a ten-minute batch cutoff. Analysis time grows with the number of questions and available hardware. Slow public rounds skip missed slots, and alerts still expire against the original quote times.

On a DGX Spark the local watcher checks for cooling headroom between consecutive live model analyses. The startup and runtime guards remain active. A failed model is released before continuing to another mandate. Check **Activity** for partial cycles and **Settings → Alerts** for the latest decision per mandate.

The service expects a default data directory and a local model. Confirm `readlink -f ~/.local/bin/edgeforager` points to this checkout and stop any foreground watcher first. A persistent watcher maintains different news and market intervals across cycles.

```bash
mkdir -p ~/.config/systemd/user
install -m 0644 deploy/systemd/edgeforager-scan.* ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now edgeforager-scan.timer
systemctl --user list-timers edgeforager-scan.timer
```

The optional `edgeforager-swarm.timer` checks spare capacity for local studies. Install the matching swarm files and enable that timer separately. Use `systemctl --user disable --now edgeforager-scan.timer` to stop future scans. If the service is already running, pause research in the dashboard to let the active turn finish before disabling the timer. Disable the swarm timer separately if enabled.

### Health, daily summaries and spot timing

These optional user timers operate independently of opportunity delivery. They use the same private Telegram owner and honor muted delivery, private reminders and manual pauses. They do not alter opportunity thresholds or consume the opportunity cooldown. Preview locally with `edgeforager alerts health` and `edgeforager alerts daily`. Adding `--notify` enables delivery.

- The health timer checks each enabled mandate every minute. It sends a notice after three consecutive failures or when the last successful check is older than twice its configured interval plus five minutes, with a minimum of 15 minutes. A new mandate starts with a grace period. A later successful check sends one recovery notice. Revisions and manual restarts reset the incident. The timer also detects a stalled or stopped scanner if research is enabled. It cannot send while the machine is off.
- Daily findings arrive at 09:00 Europe/London and cover the preceding UTC calendar day. This includes checks without qualifying opportunities. The report groups scheduled attempts by currently enabled mandate, including earlier revisions of each. It counts retries separately. It omits supplementary quotes, manual studies, raw model text, private questions, position sizes and account balances. The existing opportunity digest remains a separate delivery option.
- The health and daily receipts live under `state/audit/` in `health-delivery.json` and `daily-delivery.json`. A reservation is saved before sending. Unknown delivery results are not replayed automatically. A confirmed failure leaves the notice eligible for retry. Check the service journal if delivery fails.
- The metals timer checks the local schedule every 20 seconds. It requests at most one extra spot price per selected metal midway between scheduled 20-minute futures scans when reference quotes are enabled. If the collector records zero transmitted requests and a connection failure for every selected symbol, it can retry once within the same window. No extra news or analyst turn is requested. Only earlier observations within 60 seconds of the futures timestamp can be matched. Schedule drift and provider gaps can still leave comparisons unavailable.

Install only the timers you want. Disable each with `systemctl --user disable --now` followed by its timer name.

```bash
install -m 0644 deploy/systemd/edgeforager-{health,daily,metals}.{service,timer} ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now edgeforager-health.timer edgeforager-daily.timer edgeforager-metals.timer
```

The scheduled local watcher checks memory and temperature before starting work. With a managed model and the specialist enabled on Spark, it reserves an additional 20 GiB for the specialist alongside the model files, 4 GiB of overhead and the existing system reserve. Under pressure the collector continues price checks, leaves the news poll due, withholds unscreened items and defers inference. Timer retries use 5, 10 and then 15 minutes of backoff, checked on the next due scan. The runtime guard remains active. No other GPU process is stopped.

Yahoo Finance can leave the latest daily close blank overnight, including for the QQQ benchmark. When the regular-session quote matches that daily bar, EdgeForager uses its price and original timestamp. The previous close comes from the session metadata or the immediately preceding bar. A missing reference still blocks the comparison.

Scheduled checks with missing, invalid or more than one-hour-old stock, futures or required QQQ prices record insufficient evidence without creating a scored card. The dashboard separates these checks from the last decision with fresh prices. For stock-only mandates, stale closes outside 15:00–20:00 UTC on weekdays, or on weekends, are treated as waiting for the market. This conservative notification window does not account for exchange holidays. Missing quotes and collection failures remain visible. The ledger preserves the failure category and resource measurements when available.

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
