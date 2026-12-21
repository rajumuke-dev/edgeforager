# EdgeForager reports

## Market research

[Collection quality and forecast comparisons](2026-12-21-collection-rounds.md) · 21 December 2026 · [Measurements](2026-12-21-collection-rounds.json)

[Event prices, commodity forecasts and DEX gaps](2026-12-21-market-evidence.md) · 21 December 2026 · [Measurements](2026-12-21-market-evidence.json)

## Choosing a local model

**[Muse Glimmer 1.5 vs Inkling 2 Mini](2026-12-21-muse-vs-inkling.md)** · 21 December 2026

Use Muse for research and Inkling for quick checks. The silver study shows why we preferred Muse’s judgement even though Inkling took about a third of the time.

[One-page PDF](../../output/pdf/edgeforager-muse-vs-inkling-2026-12-21.pdf) · [Measurements and file fingerprints](2026-12-21-muse-vs-inkling.json) · [Configure local inference](../private-model.md)

## Hackathon evidence

| Question | Where to look |
|---|---|
| What did the second OpenClaw session catch? | [The silver study](2026-12-21-muse-vs-inkling.md#what-we-tested) |
| Did changing the private order size change the public request? | [Paired requests and the next-block outcome](../verification-2026-12-20.md) · historical build |
| Which permissions did the harness test? | [Isolation benchmark](../isolated-privacy.md) · [OpenShell agent measurements](../openshell-agent-2026-12-20.json) |
| How can I check the Rust implementation? | [Rust verification](../rust-verification.md) · [Validation method](../validation.md) |

## Repeat the comparison

<details>
<summary>Check the recorded numbers offline</summary>

Run this from the repository root to verify the timing totals and counts. The [JSON](2026-12-21-muse-vs-inkling.json) contains aggregate host scores, input fingerprints and individual request times. It excludes private prompts, session identifiers, model transcripts and raw market data. These checks establish internal consistency. They cannot independently authenticate the source logs.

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
</details>

<details>
<summary>Test another local model on the same inputs</summary>

We ran [the original comparison](https://github.com/weijianzhg/edgeforager/pull/9) with local llama.cpp, low reasoning effort and no provider fallback. Use the [merged code](https://github.com/weijianzhg/edgeforager/tree/3f17f42f215ebda7e47991e39727f2de12cf2d39) as a reference. We used Inkling 2 Mini NVFP4 and a text-only Q4_K_M conversion of [Muse Glimmer 1.5 30B](https://huggingface.co/meta-models/Muse-Glimmer-1.5-30B/tree/4bc2b4050e6e7ea0d989131dbe55d7eb5b1a72aa) made with llama.cpp b13252.

For each study we compared the last Polymarket trade before 08:00 UTC with the midnight-to-08:00 price trend and a forecast that always picked up. We scored the move from 08:00 to 17:00 UTC. For the ratio, a higher gold Up price than silver Up price predicted gold would outperform silver. Historical timestamps cannot confirm what was available live.

Earlier Inkling runs used the wrong denominator on gold and failed a tool check on silver. We made the common dates and disagreements explicit before the six completed runs in the report. The timing comparison excludes those earlier attempts.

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

For a stronger comparison, alternate the order on repeated runs, hold both prompts fixed and hide model names while scoring. Record failures, elapsed time and unsupported claims alongside correct counts. Add another model by replacing one ID with a local model from `models list`. Save the results in a new dated report.
</details>

## Adding another comparison

Keep this page as the index. Add a dated Markdown report and a small table or JSON file with the measured results. Link them here so a later run preserves the earlier decision.

- State the decision, exact model variants, hardware, code revision and who judged the answers.
- Give each model identical input files and the same prompt. Record exceptions, failed attempts and retries. Separate request time from elapsed time.
- Include a concrete example of a useful correction and a mistake. Separate model interpretation from host calculations and unseen outcomes.
- Give readers a way to check the arithmetic and repeat the study. Keep private questions, raw traces, credentials, identifiers and restricted datasets out of the published files.

For personal research, open **Reports** on your own dashboard. The [research vault guide](../research-vault.md#read-a-completed-study) explains how to inspect a saved study.
