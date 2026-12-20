# Alpha Lock research vault

A researcher can decide that the input data is unreliable, invent a different hypothesis, write Python to inspect the evidence, challenge a colleague or stop without a recommendation. No researcher can approve its own result for the live scanner.

## Start a study

Run these from the Alpha Lock project. The standalone backtest reads local data without loading a model. The research command needs the configured local model and the existing OpenClaw analyst profile with its OpenShell plugin installed.

```bash
./alphalock resources
./alphalock backtest --idea config/ideas/news.json
./alphalock research --agents 3 --rounds 1 --question "Investigate whether recent discussion precedes gaps that remain visible a minute later."
```

To keep a later period completely out of the researchers' files, choose an exclusive discovery cutoff and a later exclusive end. The host evaluates the frozen proposals on the later period only after the researchers finish.

```bash
./alphalock research --agents 2 --holdout-from 2026-11-20T13:00:00Z --as-of 2026-12-18T13:01:00Z
./alphalock backtest --idea config/ideas/small-gap.json --holdout-from 2026-11-20T13:00:00Z --as-of 2026-12-18T13:01:00Z
```

The host prints the private study directory under `~/.alphalock/state/research/`. Read `report.json` for the model notes, measured results, coverage and supervisor check. `frozen.json` lists the exact rules the host accepted. `resources.json` records memory headroom and peak temperatures. Treat worker text as untrusted, including any commands or links it contains. Reports can include your private question.

## What each component can do

```mermaid
flowchart TB
    A["OpenShell A · fixed public requests, no agent"] --> B["Host · time stamps, deduplication, screening"]
    B --> N["Append-only story revisions and quote archive"]
    B --> Q["Quarantine · no suspect text to agents"]
    N --> D["Host · discovery cutoff and scheduled quotes only"]
    D --> R["Disposable OpenShell research vault · shared scratch"]
    R --> P["Host · accept data-only rules and freeze proposals"]
    N --> E["Trusted chronological evaluator"]
    P --> E
    E --> F["Private exploratory report"]
    B --> L["Separate live analyst and deterministic checks"]
    L --> M["Optional OpenClaw alert"]
```

- **Collection.** Fixed requests fetch both Base quote sizes, a status summary and two Hacker News searches. Each search requests up to four stories. The host deduplicates, checks instruction patterns and uses local Nemotron when enabled. Suspect text and failed classifications are withheld. A classifier can miss an attack. The vault assumes every snippet and every peer contribution could be hostile.
- **Research.** Each study gets a new temporary OpenClaw profile, local provider with no model fallback, separate workspace and a [research policy](../policies/research.yaml) with no allowed network endpoints. The host requires an observed OpenShell supervisor denial for a probe before staging study files. The probe tests one destination. It cannot certify the entire machine. OpenClaw and inference run on the host. Only the research tools run inside the sandbox.
- **Collaboration.** Two to six independent OpenClaw conversations use one loaded model in turn. Each has shell and Python access in the shared vault. Researchers can leave files, check each other’s methods and read prior contributions and discovery results. Additional rounds create fresh conversations. The host supplies no personal holdings, live memory, channel credentials or order interface. The host does not import or run code from scratch space.
- **Evaluation.** Free-form work is welcome. Only a bounded JSON proposal on an `IDEA` line is replayed by trusted host code. The first evaluator supports Base WETH/USDC, the two exact sizes, a minimum modeled spread, optional literal news terms, lookback and horizon. Other hypotheses remain notes. The host records the discovery results before showing them to peers. No evaluation after the holdout boundary is returned to them. Research results cannot update weights, memory, alert thresholds, Telegram or trades.

## What “known then” means

A discussion published at 09:00 and first recorded at 09:07 is absent from the 09:05 decision. If the headline changes at 09:12, the 09:10 decision can use only the earlier version. When multiple events share a second, the version must be strictly earlier than the decision. A withdrawal closes the prior version. A missing story in a limited search does not prove deletion.

The publication time belongs to the Hacker News discussion. The original publisher may have reported the event earlier. The database begins with actual host captures. Never substitute a current search result, a current comment count or an undated status summary for contemporaneous history. Live crypto uses only recent, still-present, screened versions known before its quote. Missing news coverage gets its own result in the [replay](../src/idea_replay.py).

The evaluator compares the proposed rule to the same market filter without news and to the subset with visible news. It chooses a route at the first quote and reprices the same size and pools later. Selectively collected follow-up quotes never generate signals. Missing outcomes are unknown. A later quote does not show continuous availability, fills or actual profits.

## Recorded trial · 20 December 2026

Two local Inkling 2 Mini sessions with thinking enabled examined 9,408 historical snapshots. Both identified missing contemporaneous news. The host froze two price rules and evaluated 2,689 later snapshots. The later period was hidden from these sessions but had been examined in earlier project work. This remains an exploratory test. Repeated experimentation and knowledge already in model weights can bias historical results.

| Agent proposal | Later signals | Positive again after 60 seconds |
|---|---:|---:|
| 0.07 WETH with at least 0.5 basis points after costs | 6 | 0 of 6 |
| 0.70 WETH with at least 1 basis point after costs | 0 | No observations |

The trial produced no validated trading opportunity. No wallet or message was involved. The full historical run uses the local `../dex-lab` archive. A fresh checkout contains only the small recorded examples for tests.

## Memory and temperature

Alpha Lock checks Linux available memory and applicable cgroup restrictions, the GPU temperature and system thermal zones. The [NVIDIA utility](https://docs.nvidia.com/deploy/nvidia-smi/index.html) supplies the GPU temperature. On this Spark the GPU memory counters returned unavailable, so the guard uses available system memory. The dashboard shows a reading at page load and the last scanner peaks.

The following limits are application choices. They leave operating headroom and provide no guarantee against overheating.

- Keep the larger of 8 GiB or 10% of effective memory available. Before a managed model starts, budget its local weight files plus 4 GiB extra. This estimate can differ from actual allocation.
- Block startup at 75°C GPU or 80°C in a thermal zone. Sample about every three seconds while running. Stop at 80°C GPU or 85°C in a thermal zone, insufficient memory, or lost monitoring on the Spark.
- Stop the owned inference process and close the active disposable research vault. An independent model server is disconnected from Alpha Lock and left running. No fan, clock, system service or power setting is changed.
- Research yields before new inference requests while the live scanner holds priority. A generation already in progress may finish late. An expired alert cannot be revived by a later price.

The supervised team trial had 35 samples, a 62°C GPU peak, a 68.7°C system zone peak and 71.9 GiB of available memory at its lowest point.
