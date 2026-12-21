# Use Muse for research

We chose **Muse Glimmer 1.5 30B** because it explained why the prediction market’s narrow win on silver could be luck. **Use Inkling 2 Mini for quick checks.** It reported the same nine scores correctly in about a third of the time.

| Model | Best for | Median model time per study |
|---|---|---:|
| Meta Muse Glimmer 1.5 30B | Judging the evidence | 3 min 15 s |
| Inkling 2 Mini | Checking figures | 1 min 1 s |

## What we tested

We tested whether prediction markets could forecast changes in gold, silver and the gold/silver price ratio. EdgeForager scored the forecasts. On the same NVIDIA DGX Spark, each model interpreted the results, then reviewed its draft in a fresh OpenClaw session.

**Silver showed the difference.** In January and February, the prediction market got 18 of 28 days right. Following the morning price trend got 17 right. The forecasts agreed on 23 days. On the five days they differed, the market won three and the trend won two.

- **Inkling** answered “Yes, modestly” when asked if the market added value. It acknowledged the result could be noise, but also gave a conflicting count that included two ties.
- **Muse** found “no demonstrated edge beyond momentum.” It used the same 28 days throughout. A 3–2 split is as close to a tie as five calls can get. Its reviewer questioned the proposed cutoff of five extra wins in 60 days.

On the 12 silver dates we held back in March, **both forecasts got five right**. Across all three March tests, the prediction market never beat the morning trend.

*21 December 2026 · We knew the model names and judged one completed run per model per study. We ran Inkling first and clarified the reviewer’s tool instructions before testing Muse. Times include analysis and review, excluding setup and waits for scans.*

[One-page PDF](../../output/pdf/edgeforager-muse-vs-inkling-2026-12-21.pdf) · [Measurements](2026-12-21-muse-vs-inkling.json) · [Repeat the comparison](README.md#repeat-the-comparison)
