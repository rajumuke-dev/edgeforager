# EdgeForager research vault

Use the research vault to test a market hypothesis against past data. One OpenClaw lead chooses its methods, builds tools and checks its conclusions in a temporary sandbox. It can consult other local OpenClaw sessions when useful. The host tests proposed rules separately. Results stay local and cannot trigger alerts or change the live scanner.

For a shareable example, see the [recorded model comparison](reports/2026-12-21-muse-vs-inkling.md). The [report index](reports/README.md) separates selected evidence from the private reports on your dashboard.

## Read a completed study

Open [Reports](http://127.0.0.1:18895/#/reports) on the local dashboard. Filter by automatic or manual runs. The archive checks for new reports every 15 seconds while visible. Select a report to keep it open and bookmark its local link.

**Replay results** count how many quotes met the rule, how many had a later quote on the same route and how many stayed positive after modeled costs. Missing follow-ups are excluded from the measured count. Discovery uses the data available to the analyst. A holdout, when present, tests the proposal on a separate period.

**Analyst notes** contain model-written observations. Compare them with the recorded replay before drawing conclusions. Expand **Full report JSON** for the saved evidence. Reports can include private research questions and stay on the local dashboard.

## Start a study

Run these from the EdgeForager project. The standalone backtest reads local data without loading a model. The research command needs the configured local model and a gateway that can start the OpenClaw image.

```bash
./edgeforager resources
./edgeforager backtest --idea config/ideas/news.json
./edgeforager research --question "Investigate whether recent discussion precedes gaps that remain visible a minute later."
```

To keep a later period completely out of the researchers' files, choose an exclusive discovery cutoff and a later exclusive end. The host evaluates the frozen proposals on the later period only after the researchers finish.

```bash
./edgeforager research --agents 2 --holdout-from 2026-11-20T13:00:00Z --as-of 2026-12-18T13:01:00Z
./edgeforager backtest --idea config/ideas/small-gap.json --holdout-from 2026-11-20T13:00:00Z --as-of 2026-12-18T13:01:00Z
```

Manual studies use the existing OpenShell turn allowance of up to 30 minutes per session. Automatic studies still fit the remaining scan window. Waiting for a live scan consumes the current turn, and process cleanup time is reserved for shutdown.

The host prints the private study directory under `~/.edgeforager/state/research/`. Read `report.json` for the model notes, measured results, coverage and supervisor check. `frozen.json` lists the exact rules the host accepted. `resources.json` records memory headroom and peak temperatures. Treat worker text as untrusted, including any commands or links it contains. Reports can include your private question.

## Review and recall

A second session of the same local model reviews the analyst's draft and discovery measurements in a fresh read-only OpenShell C sandbox. It has no access to the research workspace, personal OpenClaw profile or reserved outcomes. Both sessions can make the same error. Use the host measurements to check their claims. Automatic studies can finish without review when the live scan needs the machine. The report records this explicitly.

For Base studies the host builds a temporary OpenClaw memory-core index using keyword search with embeddings and session history disabled. The query comes from the scheduled WETH rule or the asset name for a manual study. OpenClaw ranks eligible records. Both sessions receive the ranked structured matches and counts across the eligible archive. Search can miss every positive example. The totals distinguish missing follow-ups from measured negative results. Missing CLI support leaves recall unavailable and research can continue. The existing register still decides when enough new evidence warrants a study.

- **Observation** records measured counts. Only completed automatic discovery reports from before the cutoff contribute to the register. Private questions, free text and holdout scores stay out.
- **Hypothesis** labels a replayed rule that received a separate critique. A critique can reject the analyst's interpretation. The label implies no endorsement.
- **Validated** applies only to a registered price test verified in OpenShell C that passed both its original mandate and its completed 30-day follow-up with the same frozen specification. Failed or inconclusive follow-ups remain observations. Only numeric summaries of registered study or live price tests can cross this boundary. Direct private validation requests and news rules are excluded.

The temporary index is discarded after search. The source records remain local. Prior evidence can overlap and its search rank says nothing about predictive power. To check the installed CLI locally, run `cargo test --locked isolated_openclaw_index -- --ignored`.

## Commodity prediction markets

This optional example tests whether early trades in daily [gold](https://polymarket.com/event/gc-up-or-down-on-december-19-2025) and [silver](https://polymarket.com/event/si-up-or-down-on-february-3-2026) markets anticipate subsequent moves in hourly Yahoo Finance GC=F and SI=F futures proxies. Run collection separately. Polymarket and Yahoo can see the instruments and requested history. The importer reads no private profile or model output. It saves only date, timing, signal, price and contract references. The research command reads local files. No new scheduled requests are installed.

```bash
panels=$(mktemp -d)
python3 examples/commodity_history.py "$panels" --start 2026-01-01 --end 2026-03-26
for name in gold silver relative; do
  ./edgeforager research --panel "$panels/$name.json" \
    --holdout-from 2026-03-01T00:00:00Z --as-of 2026-03-26T00:00:00Z
done
```

Keep the input files for reproducibility. A panel contains an instrument name and rows ordered by UTC date. Each row uses Unix seconds for midnight (`day`), last trade (`seen`), `entry` and `exit`. The importer converts Down trades into Up equivalents and averages trades in the last second from midnight until strictly before entry. It records this as `signal`. Open prices at midnight, entry and exit are `previous`, `price` and `later`. Missing values are null. Use `--hour` and `--until` to change the default 08–17 UTC window before collecting.

An Up price above 0.5 predicts an increase. In the relative study, the gold minus silver Up price predicts the direction of the gold/silver price ratio, with zero as neutral. The host compares each signal with always predicting a rise and following the midnight-to-entry move. All three share the same denominator. Missing dates within the contract sample and ties are shown separately. The relative study uses only common contract dates. Use midnight boundaries since only whole observations inside each period qualify.

The archive is reconstructed. A trade may be stale, a continuous contract can roll, and revised data may differ from what was visible at the time. The prediction contracts measure a different interval from the remaining intraday return. This tests directional information, without assuming a calibrated probability or an executable trade. The model sees only discovery rows. The host scores reserved dates after closing both sessions. Commodity reports remain separate from Base recall and cannot acquire validated status from a historical split. Repeating the same split checks model behavior and supplies no new market evidence.

## Other event and target pairs

Keep the private question in **Private instructions** or pass it to local `research --question`. The public live watchlist uses Gamma **event IDs**. It scans up to 32 eligible binary contracts across the selected events, flags truncation, and identifies rows by `POLY-{event ID}-{market ID}`. Each row retains both outcome tokens. If you use a saved symbol, check the full identity before comparing it with older snapshots. A provider metadata update does not date a trade.

For historical comparisons the optional standalone Python collector accepts a **market ID**, outcome index, one or more symbols and a window. It contacts Gamma, Polymarket Data API and Yahoo Finance directly. Providers can see the selection and timing. The output directory must be new. Only the resulting panel is needed for private scoring. For example, test a rate contract against three futures proxies.

```bash
python3 examples/event_history.py /tmp/event-study --market 2252243 --index 0 \
  --symbols GC=F SI=F CL=F --start 2026-06-18 --end 2026-09-16
./edgeforager score-panel /tmp/event-study/GC=F.json \
  --holdout-from 2026-08-01T00:00:00Z --as-of 2026-09-16T00:00:00Z
./edgeforager research --panel /tmp/event-study/GC=F.json \
  --question "Do changes in the September rate-cut contract anticipate later gold moves beyond momentum?" \
  --holdout-from 2026-08-01T00:00:00Z --as-of 2026-09-16T00:00:00Z
```

Use `--direction -1` for an inverse hypothesis fixed before scoring. For SPY during US daylight time try `--baseline 13 --hour 15 --until 19 --minute 30`. Hours are fixed UTC, so split the study at clock changes. A change panel stores the signed change after applying direction, the baseline offset in seconds and the assumed availability of two completed 12-hour buckets. Historical settlement ticks are excluded. Current contract metadata stays in a separate source file. Inspect event rules and the outcome mapping before interpreting results. The daily metals example accepts `--max-age 3600` to discard older trades before constructing ratios.

With `backtest`, use `--spot-threshold-bps 5` to change the marginal spread diagnostic. In `unfiltered_grid` the widest spot route and best size-specific route are selected independently. The diagnostic threshold leaves strategy selection unchanged. See [the four-window study](reports/2026-12-21-market-evidence.md) for examples, limitations and sources. The Base validation command remains specific to Base. Questions outside the supported feeds need a compatible local panel or a new adapter.

## What each component can do

```mermaid
flowchart TB
    A["OpenShell A · configured public requests, no agent"] --> B["Host · time stamps, deduplication, screening"]
    B --> N["Retained story revisions and quote archive"]
    B --> Q["Quarantine · no suspect text to agents"]
    N --> D["Host · discovery cutoff and scheduled quotes only"]
    D --> R["Disposable OpenShell research vault · shared notes"]
    R --> P["Host · accept data-only rules and freeze proposals"]
    N --> E["Trusted chronological evaluator"]
    P --> E
    E --> F["Private exploratory report"]
    B --> L["Separate live analyst and deterministic checks"]
    L --> M["Optional OpenClaw alert"]
```

- **Collection.** A Base scan requests both quote sizes. Network status, Hacker News topics and the approved RSS feeds are [configurable](operations.md#choose-what-to-collect). Each search requests up to four stories. The host deduplicates, checks instruction patterns and uses local Nemotron when enabled. Suspect text and failed classifications are withheld. A classifier can miss an attack. The vault assumes every snippet and every peer contribution could be hostile.
- **Research.** Each lead session gets a new temporary OpenClaw profile, local provider with no model fallback, separate workspace and the [agent policy](../policies/agent.yaml) with no allowed network endpoints. The host requires an observed OpenShell supervisor denial for a probe before staging study files. The probe tests one destination. It cannot certify the entire machine. OpenClaw sessions and tools run together inside the disposable vault. Local inference runs on the host.
- **Collaboration.** The default is one lead. Use `--agents` to request up to six lead sessions per round, each with optional helpers. Each lead receives a fresh sandbox and uses the same local model. The host passes prior notes and discovery results to later sessions in board files. Additional rounds create fresh conversations. The host supplies no personal holdings, live memory, channel credentials or order interface. The host does not import or run code from scratch space.
- **Evaluation.** Free-form work is welcome. Manual studies can propose a bounded JSON rule on an `IDEA` line. Automatic studies interpret a host-selected price rule. Trusted host code runs both types of replay. The first evaluator supports Base WETH/USDC, the two exact sizes, a minimum modeled spread, optional literal news terms, lookback and horizon. Other hypotheses remain notes. The host records the discovery results before showing them to peers. No evaluation after the holdout boundary is returned to them. Research results cannot update weights, live scanner memory, alert thresholds, Telegram or trades.

## What “known then” means

A discussion published at 09:00 and first recorded at 09:07 is absent from the 09:05 decision. If the headline changes at 09:12, the 09:10 decision can use only the earlier version. When multiple events share a second, the version must be strictly earlier than the decision. A withdrawal closes the prior version. A missing story in a limited search does not prove deletion.

The publication time belongs to the Hacker News discussion. The original publisher may have reported the event earlier. The database begins with actual host captures. Never substitute a current search result, a current comment count or an undated status summary for contemporaneous history. Live crypto uses only recent, still-present, screened versions known before its quote. Missing news coverage gets its own result in the [replay](../rust/research/replay.rs).

The evaluator compares the proposed rule to the same market filter without news and to the subset with visible news. It chooses a route at the first quote and reprices the same size and pools later. Selectively collected follow-up quotes never generate signals. Missing outcomes are unknown. A later quote does not show continuous availability, fills or actual profits.

## Recorded trial · 20 December 2026

Two local Inkling 2 Mini sessions with thinking enabled examined 9,408 historical snapshots. Both identified missing contemporaneous news. The host froze two price rules and evaluated 2,689 later snapshots. The later period was hidden from these sessions but had been examined in earlier project work. This remains an exploratory test. Repeated experimentation and knowledge already in model weights can bias historical results.

| Agent proposal | Later signals | Positive again after 60 seconds |
|---|---:|---:|
| 0.07 WETH with at least 0.5 basis points after costs | 6 | 0 of 6 |
| 0.70 WETH with at least 1 basis point after costs | 0 | No observations |

The trial produced no validated trading opportunity. No wallet or message was involved. The full historical run uses the local `../dex-lab` archive. A fresh checkout contains only the small recorded examples for tests.

## Research register and experiment selection

Run `./edgeforager swarm --register` for a fresh local view of the price tests, available observations and the next question. This read-only command launches no model. The scheduler writes its pre-study snapshot to `~/.edgeforager/state/research/register.json` and updates one daily summary in `research/daily/YYYY-MM-DD.json` on each eligible scan (UTC). A snapshot can lag the latest completed study. The authoritative records are the completed local reports. Removing a report also removes its contribution when the register is rebuilt.

The register combines completed automatic price tests by WETH size, net spread threshold and delay. It retains the latest measured counts and the number of reviews. Names and unused news lookbacks do not create extra experiments. Repeated observations never add to the sample count. Manual studies, news-filtered rules and holdout reports are excluded. Reports without an explicit completion time use the file modification time. Automatic model inputs contain bounded numeric summaries and host-written questions. Prior prose, model-generated names and raw follow-up rows stay outside the next session.

The host checks both sizes at 1, 5, 15, 30, 45, 60, 300 and 600 seconds before starting a study. It counts positive scheduled entries and the subset starting at one basis point or higher. Each follow-up uses the original route, size, timing tolerance and first-seen check from the replay engine. Manual researchers receive just the coverage table from their own discovery period. Automatic researchers also see the measured groups, entry dates, clustering within an hour, how often both sizes were positive, and a summary of absolute mid-price changes from the preceding scheduled quote when it was within 15 seconds of a 15-minute interval. The size comparison and price changes are indirect indicators. They do not measure executable depth or estimate volatility from continuous data.

- A new automatic review needs five measured follow-ups across at least three UTC entry dates. These defaults limit wasted work. They establish no statistical significance or independence.
- New positive follow-ups, a new measured entry of at least one basis point, five more measured outcomes or revised observations at the same count can reopen a rule. For large gaps the host compares the follow-up receipt time with the last discovery cutoff for that size and delay. A review at another delay cannot consume that evidence. Reopened tests precede unexplored delays. A changed block alone cannot trigger a repeat. With no qualifying question, model inference for the automatic study is skipped. Collection and live decisions continue.
- A researcher may nominate a size and delay from the eligible alternatives supplied by the host using the same `IDEA` object. Only grid delays, the two supported sizes, thresholds 0 or 1 and empty news terms can affect priority. A 1 bp nomination needs five measured strong entries. The next study still reports the full positive cohort and the disjoint groups. A nomination expires once the target rule has been reviewed. It cannot bypass eligibility or alter the current replay.
- The report distinguishes the host-selected rule from the model interpretation. Check positive outcomes against the observed denominator and count missing outcomes separately. Delays often share the same entry blocks. A positive reading at two different times says nothing about intervening quotes. Evidence remains exploratory until separately validated.

## Automatic studies on the Spark

The [optional Linux user timer](../deploy/systemd/edgeforager-swarm.timer) runs a low-priority capacity check about a minute after the previous check or study ends. It expects the five-minute `edgeforager-scan.timer`, an existing EdgeForager profile and a managed local llama.cpp model. See the [installation commands](operations.md#linux-timers). Use `./edgeforager swarm` for status or `./edgeforager swarm --once` to request the same guarded check immediately.

- A successful live Base scan must have a new block observed within ten minutes. The matching scheduled quote must pass validation and be present in the discovery data. Each block gets at most one attempt. Missed work never queues.
- The scan model must be idle with at least 165 seconds until the next scheduled start. During the remaining public Base checks, a study can start only after the current systemd invocation has recorded a successful scan and released the model. If systemd leaves the next start blank while the service runs, EdgeForager checks the timer via `busctl --user` and derives the deadline from its last trigger and activation interval. Competing schedules or unavailable timing data defer the study. Manual and automatic studies share a single lock. Each study has at most four minutes and aims to stop 30 seconds before the next scan to allow cleanup.
- Before starting, the host checks three samples over roughly four seconds. GPU utilization must stay at or below 20% across samples, CPU time must be at least half idle, and temperatures must be below 65°C on the GPU and 75°C in the monitored thermal zones. Both temperature readings are required. Keep 10 GiB of free disk and room in memory for two model loads plus the system reserve below.
- CPU and GPU activity determine admission. The guard continues checking memory and temperatures during inference. A new unrelated workload may still contend with a running study. The service never stops another user's work.
- The automatic prompt asks the model to interpret the selected evidence, compare prior research and propose a falsifying check. Manual studies retain the open-ended prompt and helper instructions. The broker declines new research calls in the last five seconds of its time budget. An automatic study that exhausts the broker window records a pause and waits for a fresh scan. It saves no partial report. The host cross-checks the planned counts against a separate pass through the discovery replay before saving the report. This is exploratory work on the same data. Use a separate chronological holdout to check a claim. The swarm cannot trade, send alerts, change the scanner or update its memory.

The Activity tab shows the latest automatic study status. The command also shows the report path relative to `~/.edgeforager/state/research/`. Reports and small manifests persist locally. Automatic runs discard temporary copies of quote and news files after staging and research. The source archive stays intact.

To pause future launches, run `systemctl --user disable --now edgeforager-swarm.timer`. To also end an active study, run `systemctl --user stop edgeforager-swarm.service`. Restart automatic checks with `systemctl --user enable --now edgeforager-swarm.timer`. These controls leave the live scan timer alone.

### First scheduled trial on the earlier Python build

On 20 December 2026 the timer waited during the 09:15 UTC scan and started a two-session study at 09:16:40. Inkling 2 Mini reviewed a dataset with 12,112 scheduled quotes and 12 news versions. OpenShell denied the outbound probe. The study finished at 09:18:45, 77 seconds before the next scheduled scan. GPU temperature peaked at 58°C, the hottest thermal zone reached 66.7°C and available memory stayed at or above 70.8 GiB. There was too little news history to evaluate the one proposed rule. The trial verified scheduling and isolation for this run. It established no trading edge.

## Memory and temperature

EdgeForager checks Linux available memory and applicable cgroup restrictions, the GPU temperature and system thermal zones. The [NVIDIA utility](https://docs.nvidia.com/deploy/nvidia-smi/index.html) supplies the GPU temperature. On this Spark the GPU memory counters returned unavailable, so the guard uses available system memory. The Activity tab shows available memory and GPU temperature.

The following limits are application choices. They leave operating headroom and provide no guarantee against overheating.

- Keep the larger of 8 GiB or 10% of effective memory available. Before a managed model starts, budget its local weight files plus 4 GiB extra. This estimate can differ from actual allocation.
- Block startup at 75°C GPU or 80°C in a thermal zone. Sample about every three seconds while running. Stop at 80°C GPU or 85°C in a thermal zone, insufficient memory, or lost monitoring on the Spark.
- Stop the owned inference process and close the active disposable research vault. An independent model server is disconnected from EdgeForager and left running. No fan, clock, system service or power setting is changed.
- Research yields before new inference requests while the live scanner holds priority. A generation already in progress may finish late. An expired alert cannot be revived by a later price.

The supervised team trial had 35 samples, a 62°C GPU peak, a 68.7°C system zone peak and 71.9 GiB of available memory at its lowest point.
