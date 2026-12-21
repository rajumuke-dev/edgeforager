# What did the extra data improve?

**EdgeForager · 21 December 2026** · [Round counts and file fingerprints](2026-12-21-collection-rounds.json) · [Earlier study and contract IDs](2026-12-21-market-evidence.md)

The extra feeds caught stale trades and mismatched timestamps in otherwise successful requests. They provided **no consistent forecast improvement**. Across six overlapping panels, the expanded model made 214 correct calls in 468 tests. The same model without dollar and yield inputs made 215. The panels share dates and assets, so this is a descriptive count. A simple morning trend scored 256 of 468. Keep that control in future tests.

## Live coverage

Three collection rounds, followed by one complete analyst run, covered three futures, five contracts in [Polymarket event 770451](https://gamma-api.polymarket.com/events/770451) and four Base pools. The captures spanned 12:38–12:44 UTC in an isolated profile. Each had 27 supplemental fields, 10 two-sided event books, 5 recent trade windows and zero reported feed errors. The first made 33 requests. Each later run made 31 because two monthly BLS readings came from cache. The four runs overlap heavily.

- One contract's newest reported trade exceeded an hour in age in each of the first three captures. Two exceeded that limit in the full run. A recent metadata update cannot repair stale trading evidence.
- In the full run gold and silver futures were 597 and 614 seconds behind their spot references. The ETH/USD reference differed from the Base observation by three seconds. Different instruments, quote currencies and times make those differences unsuitable as tradeable spreads.
- The analyst and separate verifier returned **INSUFFICIENT_EVIDENCE** for a next-day metals forecast. This run preceded the additional deterministic checks for a scored historical comparison and a 60-second reference alignment limit. No orders or alerts were sent.
- The initial BLS Atom requests received HTTP 403. The final runs used the [BLS public data API](https://www.bls.gov/developers/api_FAQs.htm) for CPI-U and payroll levels. A dash in October 2025 CPI was left missing. Monthly readings can be revised and have no release timestamp in this feed. The Fed press feed and CNBC headlines provided dated text. New order books and news cannot be retroactively assigned to prior test dates.

The planner also identified KC=F and missing Brazilian weather data for a drought question. For an electricity-demand question, the managed local model proposed VST and NRG and flagged Texas load and power prices. These were planning checks only. Provider coverage and identifier quality still need review.

## Directional forecasts

Each row counts correct calls on the same test dates. The **base** model uses the sign of the event signal and midnight-to-08:00 momentum. The **expanded** model adds the direction of the dollar index and changes in nominal and real 10-year Treasury yields. **Without event** drops only the prediction-market signal from the expanded model.

| Forecast | Tested | Event alone | Momentum | Base | Expanded | Without event | Change from base |
|---|---:|---:|---:|---:|---:|---:|---:|
| 25 bp cut → gold | 127 | 69 | 75 | 57 | 57 | 54 | 0 |
| 25 bp cut → silver | 128 | 71 | 74 | 64 | 65 | 67 | +1 |
| 25 bp cut → WTI | 124 | 63 | 61 | 52 | 52 | 58 | 0 |
| Daily gold → gold | 35 | 22 | 22 | 18 | 17 | 12 | −1 |
| Daily silver → silver | 28 | 15 | 12 | 12 | 12 | 11 | 0 |
| Daily gold minus silver → ratio | 26 | 10 | 12 | 12 | 11 | 13 | −1 |

**Results moved around by meeting.** The entries below show the change in correct calls when adding macro inputs. The largest gain came in the last WTI window, after declines in both earlier windows.

| Fed contract | March | June | September | December |
|---|---:|---:|---:|---:|
| Gold | +3 | −1 | −3 | +1 |
| Silver | −2 | +2 | −2 | +3 |
| WTI | −3 | −2 | 0 | +5 |

We used the earlier panels' 08:00–17:00 UTC futures moves, omitted ties and missing observations, and required actual Yahoo DX-Y.NYB hourly opens at midnight and entry. Each Fed panel lost one date to missing macro coverage. Use the last two [Treasury daily observations](https://home.treasury.gov/treasury-daily-interest-rate-xml-feed) dated at least two calendar days before entry, within ten days. Fit a separate expanding ridge model per panel with 20 prior matched dates minimum, an intercept, signed features, penalty 5, and a positive call at zero. The initial 20 observations train the first forecast and never count as tests. Prior contracts can train later forecasts. The earlier study's whole-sample counts use different dates.

All six paired sign tests of expanded versus base returned p = 1. The silver gain came from 13 improvements and 12 reversals. The additional comparison dropping event prices was exploratory. It improved three panels and worsened three. The daily gold model's five-call advantage over the version without events still left it five calls behind momentum. These results use current historical series, assumed bucket availability and previously studied periods. They cannot establish live performance or causation.

## Base quote rechecks

We selected the 51 earlier scheduled blocks with a positive 0.07 WETH quote before gas, plus 46 preceding non-signal blocks after removing five overlaps. We fetched two additional sizes at the original block and two and sixty seconds later, giving 291 distinct supplemental block observations. For each grid, choose the highest initial USDC surplus across sizes and cross-exchange routes. Lock both legs and size through rechecks. Recompute the original gas estimate at each block.

| Sample and WETH sizes | Positive before gas | Positive after modeled gas | Still positive at 2s | At 60s |
|---|---:|---:|---:|---:|
| Signals, 0.07 and 0.70 | 51/51 | 25 | 2 | 0 |
| Signals, add 0.02 and 0.35 | 51/51 | 25 | 2 | 0 |
| Previous blocks, original | 0/46 | 0 | 0 | 0 |
| Previous blocks, expanded | 4/46 | 0 | 0 | 0 |

Six of the 25 initially positive net quotes favored an added size. Four favored 0.35 WETH and two favored 0.02. The four extra pre-gas differences in the comparison sample all fell below modeled costs. This sample was selected around known gaps. It cannot estimate how often smaller-size gaps occurred in the entire 12,097-block grid.

The earlier fee-free marginal screen found 297 gaps above 5 bp across that full grid. Sized quotes include pool fees and impact. Modeled net subtracts estimated network costs. No series measures a realized fill. Block receipts showed 1,958 failed transactions among 10,678 in signal blocks (18.3%) and 534 among 3,888 in comparison blocks (13.7%). These are block-wide counts. Submission-to-inclusion time, failures specific to the proposed route and actual gas paid remain unknown. The four observed public RPC round trips ranged from 173 to 186 ms.

## What to test next

Keep recording exact event outcomes, changes in depth and first-seen trade windows. Freeze a new forecast window before collecting the next independent meeting. Compare the event signal against momentum and macro-only forecasts on those future dates. For Base, sample all sizes on an ordinary schedule. Report persistence separately for triggered and scheduled rechecks.

The comparison scripts take local panel files and block archives. The first also fetches public dollar and yield histories. The [JSON report](2026-12-21-collection-rounds.json) records aggregate results and hashes. Raw snapshots and private profiles stay local.

```bash
d=output/research-2026-12-21
python3 -B examples/macro_walkforward.py "$d"/*-pool.json "$d"/metals/*.json
python3 -B examples/size_replay.py "$d/archive/config/replay" "$d/round2"
```
