# Features and dashboard

[README](../README.md) · [Installation](getting-started.md) · [FAQ](faq.md)

The [starter mandate](operations.md#prediction-market-price-alerts) tracks Polymarket and Kalshi. Choose **Start research** and look under **Alerts** for the baseline and subsequent price changes. To customize it, select the watch in **Settings → Private instructions** or **Settings → Data feeds**.

For a separate research question, suppose you want to know whether a move in AMD is part of a wider shift in technology stocks. Give the analyst that question privately, choose AMD and a benchmark for the public scan, then open the saved comparison to check whether the quotes were close enough in time.

Run `./edgeforager dashboard` if the dashboard is not already running. Open [the local dashboard](http://127.0.0.1:18895/) or [forward it over SSH](getting-started.md#ec2-over-ssh).

[![A saved finding with the analyst’s reasoning and evidence on the local dashboard](dashboard.png)](dashboard.png)

[Mobile view](dashboard-mobile.png) · [Collection settings](collection.png) · [Example reports](reports/README.md)

## Choose what to collect

1. After [profile setup](getting-started.md#local-inference), open **Settings → Private instructions**. Enter your question and review the [suggested feeds](operations.md#plan-from-a-private-question).
2. In **Settings → Data feeds**, choose markets, symbols and news sources. For the AMD example, select **QQQ benchmark only**. [Supported feeds](operations.md#choose-what-to-collect) include stocks, ETFs, commodity futures, Polymarket events and WETH/USDC quotes on Base.
3. Check **Public request preview**, then select **Save collection**. Providers see symbols, search terms, IP address and timing. Keep your question, holdings and limits out of public search terms.

To follow several questions, select **+ New mandate**. Each mandate pairs a private question with its own feeds and schedule. Manually created mandates start paused. Review the feeds before choosing **Enable mandate**. Mandates share the portfolio, model, retention settings and alert destination. Pausing or deleting one preserves its past findings.

## Run a live scan

With a local model configured, select **Start research** in **Findings**. Open **Activity** to check progress and see the latest result for each enabled mandate. **Pause research** lets the current task finish. **Stop** requests cancellation. [Restart research](getting-started.md#research-controls) starts a new scan with the saved settings.

Public collection can continue while the model works. Mandates with identical public requests share a snapshot and receive separate analyses. The local model reviews them in turn. Check the [collection schedule](operations.md#collection-during-analysis) if new quotes arrive faster than research cards.

For command-line use, run these from the checkout after [local setup](getting-started.md#local-inference). For hosted scans, follow the [Bedrock instructions](getting-started.md#amazon-bedrock) for model selection, region and charges. Hosted prompts and tool results can contain private data.

| Command | Result |
|---|---|
| `./edgeforager collect --dry-run` | Inspect the public request plan without contacting providers |
| `./edgeforager collect` | Save one public snapshot without running the analyst |
| `./edgeforager run --live` | Collect and analyze one snapshot |
| `./edgeforager run --asset-class crypto --live` | Run a dedicated Base scan |
| `./edgeforager watch --cycles 5` | Monitor enabled mandates for five cycles |
| `./edgeforager dashboard --terminal` | Read ranked findings over SSH |

The single-plan commands `collection`, `collect` and `run` start from the first mandate. So does `watch` with an explicit `--asset-class`. See [collection controls](getting-started.md#collection-controls) for filters and overrides.

## Check research activity

**Activity → Latest checks** lists each enabled mandate once, most recent check first. The scan interval is the configured frequency. Collection, model availability and working hours can affect when the next check finishes. Check and collection times use your browser’s local time. Working hours follow the research host’s clock.

- **View decision** opens the report for that check. The row explains alert delivery when a matching record is available.
- **Waiting for market** means fresh quotes are needed. **Previous decision** opens the last saved decision with fresh quotes when available.
- For missing prices or failed checks, look for affected symbols, repeated failures and any retry time. Check **Settings → Data feeds** if a source keeps failing.
- Expand **Technical details** for watch cycles, automatic research, host resources, the selected model and the model catalog.

## Read the evidence

- **Findings → Ranked findings** shows the latest decision for each enabled mandate at its current revision. Filter by **Research mandate** to see more decisions. Open **View decision report** for the saved snapshot, the analyst’s reasoning, independent checks and any later paper outcome.
- **Findings → For review** keeps every `REVIEW` decision, newest first, including historical replays. The same market can appear more than once. A score ranks ideas for investigation and does not predict returns.
- **Findings → Saved reports** lists saved decisions and completed studies. Each report stays tied to the original observation. Expand the timeline to inspect the evidence and any gaps. Reports can contain private research text.

For the AMD example, [check the timestamps](operations.md#reading-recorded-comparisons). A tech benchmark comparison requires USD returns from the same UTC day, recorded no more than five minutes apart. A missing comparison can mean the observations did not line up.

## Test a finding against historical data

On a Base WETH/USDC finding, select **Test this finding against historical data**. The same button appears in its decision report and beside replay rules in saved studies. Review the proposed test and dates, then select **Run historical test**. Close the window to return to the finding. Reopen it and expand **Validation history** to see previous results.

The test uses saved Uniswap and PancakeSwap quotes. For example, did price gaps at the recorded size still cover costs one minute later? You can select **Use a question instead** to ask about a different rule. See [validation examples and limits](validation.md).

Run `./edgeforager swarm --register` to inspect [research history and coverage](research-vault.md#research-register-and-experiment-selection). Automatic studies wait until an eligible question has enough evidence.

## Get alerts

On Linux, [Polymarket and Kalshi movement alerts](operations.md#prediction-market-price-alerts) track changes between consecutive YES trade price observations. View qualifying moves with venue details in the dashboard. The starter enables **Include related news** for a dated headline and article link when a match is available.

[Pair a Telegram bot](telegram.md) to receive qualifying findings in a private chat. In **Settings → Alerts**, choose immediate delivery, a daily digest or muted alerts. Choose **Send a private reminder only** to omit market details and counts. The dashboard works without Telegram.
