# Which model should review the evidence?

**EdgeForager · NVIDIA DGX Spark · 21 December 2026**

[All reports](README.md) · [Two-page PDF](../../output/pdf/edgeforager-muse-vs-inkling-2026-12-21.pdf) · [Recorded measurements](2026-12-21-muse-vs-inkling.json)

**We chose Meta Muse Glimmer 1.5 30B for research on this Spark.** On silver, Muse explained why an apparent win came down to a single day. We were willing to wait for that explanation. For frequent work where a deadline matters, Inkling 2 Mini was faster and reported the same headline counts correctly. Both are [selectable locally](../private-model.md). The repository default remains Inkling.

## What changed with the model?

One OpenClaw analyst in OpenShell B interpreted each study. A fresh, read-only session in OpenShell C reviewed the draft and the host measurements. Both sessions used the same local model. A separate session can challenge a claim, but the two can share an error. The Rust host computed the outcomes and withheld March data until both sessions finished.

| One analyst plus one reviewer | Inkling 2 Mini NVFP4 | Muse Glimmer 1.5 30B Q4_K_M |
|---|---:|---:|
| Gold | 61.1 s | 177.5 s |
| Silver | 62.4 s | 194.9 s |
| Gold relative to silver | 53.5 s | 216.5 s |
| **Median model time** | **61.1 s** | **194.9 s** |
| Correct headline fractions in the final analyst drafts | 9 of 9 | 9 of 9 |

Model time sums local request durations recorded by the broker. We matched each analyst and reviewer request to one successful broker entry by model and completion time. It excludes startup, sandbox setup and waiting for scan priority. Concurrent workloads can still affect it. Muse took **3.19 times** as long at the median. A scheduled study can run out of time for its review, so check the saved review status when comparing models.

Each draft reported three fractions on the same dates, one each for the market signal, momentum and always up. We checked that all three host fractions appeared in each draft. The analyst saw these counts in the input. Correct reporting measures whether the model used the supplied data faithfully. It says little about its ability to predict prices.

## What the reviewer caught

### Silver had only five informative disagreements

Of 37 January–February contract dates, seven lacked required observations and two were ties. On the 28 comparable dates, the prediction market got 18 right, momentum 17 and always up 16. On 23 dates the market and momentum agreed. **Only five dates could distinguish them.** The market won three and momentum won two.

- **Inkling** reported the correct headline fractions, then also cited a 30-date recount as approximate. Its reviewer questioned the two denominators and gave an approximate sign-test probability of 0.5 without specifying the tail.
- **Muse** kept the 28-date denominator and correctly reported a two-sided exact probability of 1.0. Its reviewer challenged the analyst’s proposed requirement of five extra wins in 60 dates because the threshold had no supporting calculation.

Under a 50/50 split on five independent disagreements, three wins is as close to a tie as possible. Every possible split is at least that far from a tie. That explains the two-sided result. It does **not** establish that the forecasts are equivalent. The independence assumption is uncertain for market data.

### The reviewer also caught a scope error

A separate WETH memory study asked for a review of the supplied summary alone. OpenClaw retrieved six of 21 prior rules. None of the six had a positive follow-up, while the archive summary showed one rule with a positive follow-up among 15 rules with measurements. The summary let Muse notice what retrieval missed.

Muse also read the quote grid and ran an extra calculation. Its reviewer correctly questioned those claims because the draft had gone beyond the requested evidence. The first long attempt timed out during a scheduled scan. After the [timing fix](https://github.com/weijianzhg/edgeforager/commit/58e65e4261b7de6c1ccc1eed5424b4efb917bf94), the original question completed in about eight minutes with byte-identical inputs. This separate check is outside the timing table.

## Did the market signal hold up?

The question was whether the last pre-08:00 UTC trade in a daily Polymarket Up/Down contract anticipated the **remaining** move from 08:00 to 17:00 UTC. Momentum followed the midnight-to-08:00 move. For the relative study, a higher gold Up price predicted a rise in the gold/silver futures price ratio. Always up meant gold would outperform. The host scored the three forecasts on the same dates within each row.

| Study | Period in 2026 | Comparable dates | Market correct | Momentum correct | Always up correct | Omitted |
|---|---|---:|---:|---:|---:|---|
| Gold | Jan–Feb | 29 | 19 | 15 | 21 | 7 missing, 2 ties |
| Silver | Jan–Feb | 28 | 18 | 17 | 16 | 7 missing, 2 ties |
| Gold vs silver | Jan–Feb | 26 | 16 | 17 | 14 | 9 missing, 2 ties |
| Gold | 1–25 Mar | 17 | **9** | **10** | 5 | 1 missing |
| Silver | 1–25 Mar | 12 | **5** | **5** | 3 | 4 missing, 1 tie |
| Gold vs silver | 1–25 Mar | 13 | **4** | **6** | 10 | 4 missing |

The market never beat momentum in March. These are host results shared by both models. The dates overlap across studies and the continuous futures proxies cover a different window from contract settlement. Historical timestamps cannot establish real-time availability. No trades were placed. The next useful test would record synchronised bid and ask quotes and futures prices prospectively.

## How much confidence should a user place in this?

This was an engineering case study with one completed pair per question during [PR #9](https://github.com/weijianzhg/edgeforager/pull/9). The [merged implementation](https://github.com/weijianzhg/edgeforager/tree/3f17f42f215ebda7e47991e39727f2de12cf2d39) is the reference for reruns. We read the drafts and critiques ourselves. We knew the model names. The examples illustrate judgement calls and do not establish a general model ranking.

- The six runs used OpenClaw with local llama.cpp, low reasoning effort and no provider fallback. The [Muse checkpoint](https://huggingface.co/meta-models/Muse-Glimmer-1.5-30B) at revision `4bc2b4050e6e7ea0d989131dbe55d7eb5b1a72aa` was converted locally to a text-only Q4_K_M GGUF with llama.cpp b13252. The JSON records both GGUF fingerprints and model settings.
- Within each pair, the study file, discovery rows and frozen rule matched byte for byte. We ran Inkling first. Before running Muse we clarified that the reviewer had only a read tool. The runs shared the Spark with scheduled scans. These factors limit attribution to the model alone.
- Earlier Inkling runs exposed a wrong denominator on gold and a failed tool check on silver. We made the common denominator and disagreement dates explicit before the paired runs. The table covers completed runs only. It cannot estimate failure rates. Repeating a historical split adds no new dates.

## Check the numbers

From the repository root, Python 3 can verify the timing totals and denominators offline. The [JSON](2026-12-21-muse-vs-inkling.json) contains aggregate host scores, input fingerprints and individual request times. It excludes private prompts, session identifiers, model transcripts and raw market data. These checks establish internal consistency. They cannot independently authenticate the source logs.

```bash
python3 - <<'PY'
import json, statistics
from pathlib import Path
data = json.loads(Path("docs/reports/2026-12-21-muse-vs-inkling.json").read_text())
for model, spec in data["models"].items():
    times = []
    for study in data["studies"].values():
        run = study["runs"][model]
        total = sum(run["analyst_request_ms"] + run["review_request_ms"])
        assert total == run["total_ms"]
        times.append(total)
        for phase in ("discovery", "holdout"):
            s = study[phase]
            assert s["dates"] == s["observed"] + s["missing"] + s["ties"]
            assert s["signal_correct"] - s["momentum_correct"] == (
                s["signal_alone_correct"] - s["momentum_alone_correct"])
    assert statistics.median(times) == spec["median_ms"]
    print(model, spec["median_ms"] / 1000, "seconds")
PY
```

## Run a new comparison

Use the [commodity collector instructions](../research-vault.md#commodity-prediction-markets) once to populate `$panels`. They describe the external requests and the Polymarket and Yahoo Finance sources. Keep the same files for both runs. Newly downloaded history can change. From the same shell, check that each model is installed and run the studies without changing the saved profile.

```bash
./edgeforager models list
for name in gold silver relative; do
  for model in inkling-2-mini muse-glimmer-1.5-30b; do
    ./edgeforager research --model "$model" --panel "$panels/$name.json" \
      --holdout-from 2026-03-01T00:00:00Z --as-of 2026-03-26T00:00:00Z
  done
done
```

For a stronger comparison, alternate the order on repeated runs, hold both prompts fixed and hide model names while scoring. Record failures, elapsed time and unsupported claims alongside correct counts. Add another model by replacing one ID with a local model from `models list`. Keep the results in a [new dated report](README.md#adding-another-comparison).
