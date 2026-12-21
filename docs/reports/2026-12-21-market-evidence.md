# What survives a second look?

**EdgeForager · 21 December 2026** · [Round scores, coverage and file hashes](2026-12-21-market-evidence.json)

**Gold is worth another test.** Its daily prediction contract beat the morning trend by five correct calls in 55. It lost by one in March. The rate-cut contracts gave no consistent improvement across commodities. **The Base price differences are real in the recorded quotes.** At the smaller size, none of 25 initially positive net quotes were positive one minute later.

These are reconstructed comparisons. The tests estimate directional association and same-route quote persistence. They cannot establish causation, live availability, fills or returns. Several of these periods were studied previously. Treat all results as exploratory.

## Can event prices anticipate later moves?

For the daily contracts, take the last second of trades between 00:00 and 08:00 UTC, convert Down to its Up equivalent and average that second. Above 0.5 predicts a rise. Compare the 08:00 to 17:00 move in Yahoo hourly futures opens with the direction from midnight to 08:00 and an always-up forecast. In the ratio test the larger Up price identifies the predicted outperformer. Contract settlement uses a different window. Dates cover 9 December 2025 through 25 March 2026, where contracts existed.

Each cell shows **signal wins / momentum wins / comparable dates**. These are correct calls, so both forecasts can win on the same date.

| Target | Dec | Jan | Feb | Mar | Combined | Always up | Paired p |
|---|---:|---:|---:|---:|---:|---:|---:|
| Gold | 6 / 4 / 9 | 9 / 7 / 16 | 10 / 8 / 13 | 9 / 10 / 17 | 34 / 29 / 55 | 30 | .302 |
| Silver | 4 / 4 / 8 | 10 / 11 / 15 | 8 / 6 / 13 | 5 / 5 / 12 | 27 / 26 / 48 | 22 | 1.000 |
| Gold/silver | 4 / 5 / 7 | 10 / 11 / 13 | 6 / 6 / 13 | 4 / 6 / 13 | 24 / 28 / 46 | 27 | .481 |

Gold's forecasts differed on only 15 dates. The signal won 10 of those. Of 71 contract dates, 14 lacked a required input and two were ties. For silver those counts were 18 and three of 69. Missing dates could be systematically quieter. Requiring each trade to be at most an hour old reduced gold to 18 versus 16 on 27 dates and silver to 16 versus 15 on 29. A stricter clock reduces coverage sharply.

### A separate event and other targets

For each Fed meeting, a rise in the Yes price of a **25 bp cut** contract between the previous UTC day's first and second 12-hour buckets predicts a rise in the target. This is one outcome, not the full expected rate change. Wait through the end of the second bucket, discard settlement ticks and never carry prices forward. Use the same commodity controls and return window as above. [Polymarket price history](https://docs.polymarket.com/api-reference/markets/get-a-tokens-price-history) describes bucket resolution and the terminal payout record.

| Target | March | June | September | December | Combined | Always up | Paired p |
|---|---:|---:|---:|---:|---:|---:|---:|
| Gold | 28 / 25 / 56 | 16 / 16 / 29 | 21 / 28 / 44 | 12 / 11 / 19 | 77 / 80 / 148 | 74 | .804 |
| Silver | 32 / 33 / 56 | 15 / 13 / 29 | 23 / 27 / 44 | 14 / 9 / 20 | 84 / 82 / 149 | 72 | .899 |
| WTI | 27 / 29 / 53 | 14 / 15 / 28 | 22 / 23 / 44 | 9 / 5 / 20 | 72 / 72 / 145 | 73 | 1.000 |

The June contract lacked 25 daily changes. Across 400 calendar dates, 153 gold dates lacked a required price or signal, including market closures, and 99 more tied. The paired test compares discordant days against a 50/50 split. Serial dependence within just four meetings, repeated comparisons and possible data revisions limit inference. Both up and down predictions for silver had negative average subsequent returns, −9.3 and −33.6 bp respectively. Directional accuracy alone misses move size.

**Portability check.** Using SPY with a 09:30 local baseline and 11:30 to 15:30 US Eastern price window, September's contract scored 29 vs 20 on 44 dates. In the adjacent June and December windows combined it scored 21 vs 22 on 50. A single attractive window would give an unreliable impression.

| Meeting | Gamma market ID, outcome 0 | First date UTC | Exclusive end |
|---|---|---|---|
| March | [654413](https://gamma-api.polymarket.com/markets/654413) | 2025-11-01 | 2026-03-18 |
| June | [906973](https://gamma-api.polymarket.com/markets/906973) | 2026-03-19 | 2026-06-17 |
| September | [2252243](https://gamma-api.polymarket.com/markets/2252243) | 2026-06-18 | 2026-09-16 |
| December | [3215006](https://gamma-api.polymarket.com/markets/3215006) | 2026-09-17 | 2026-12-09 |

September had two similarly worded listings. I used the higher-volume listing identified retrospectively. This choice and the exclusion of meeting days limit generalization. The separate SPY run changes UTC hours on 1 November.

## Do exchange price differences persist?

I deduplicated the four local Base grids by block, covering 14 August to 18 December 2026 at roughly 15-minute intervals. I fetched 838 additional historical block quotes through read-only Base calls and retained them separately from the source archive. Regular quotes alone can generate signals. Follow-ups use the same buy and sell pools, direction and size. I checked elapsed seconds because the archive spans two block cadences.

**Fee-free comparison.** At each block take the widest cross-exchange marginal difference across two Uniswap v3 and two PancakeSwap v3 WETH/USDC pools. I used 5 basis points (0.05%) as an illustrative reporting threshold. Of 12,097 observations, 297 exceeded it. That same route was still above 5 bp in 125 cases at two seconds and 21 at one minute. Only **19 of the 297** had a positive 0.07 WETH quote on that particular route before gas.

| Window, UTC boundaries near 13:00 | Observations | Raw >5 bp | Same route >5 bp at 60s | Best 0.07 before gas | After gas | Net positive at 60s |
|---|---:|---:|---:|---:|---:|---:|
| Aug 14 – Sep 25 | 4,032 | 85 | 8 | 8 | 4 | 0 |
| Sep 25 – Nov 6 | 4,032 | 52 | 5 | 2 | 2 | 0 |
| Nov 6 – Nov 20 | 1,344 | 24 | 0 | 11 | 5 | 0 |
| Nov 20 – Dec 18 | 2,689 | 136 | 8 | 30 | 14 | 0 |

**At a specified size**, choose the best initial route independently across all blocks. The quotes include pool fees and price impact. Subtract the existing two-leg gas model for the net series. Only six small quotes retained more than 1 bp initially. At 0.70 WETH there was one positive quote before and after gas, negative at the two-second recheck.

| 0.07 WETH, original route | Initial | 2 seconds | 6 seconds | 16 seconds | 60 seconds |
|---|---:|---:|---:|---:|---:|
| Positive before gas, among 51 initial positives | 51 | 5 | 5 | 1 | 0 |
| Positive net, among 25 initial positives | 25 | 2 | 1 | 0 | 0 |

These four horizons have full coverage. A gap may close and reopen between observations. At one second the earlier data cannot resolve all signals. Only 19 of 25 net positives have a one-second observation, one positive. The table counts observations, not independent opportunities.

The standard 30-day dislocation filter retained 18 of the 25 small quotes. With 1 bp added slippage and a one-minute horizon the independent OpenShell C verifier and the offline evaluator both returned **FAIL**, 0/18 positive, mean −0.0861 USDC. This is a simulated spread. The [existing gas model](../base-calibration.md) assumes 250,000 gas per leg plus a fixed priority allowance and estimated L1 data cost. [Base network fees](https://docs.base.org/specifications/transactions/network-fees) can also include an operator fee. Inclusion, competition, failed transactions and actual transaction costs were unobserved.

## Pipeline changes and next measurements

1. **Public watchlist.** Preserve active accepting sibling contracts and both token IDs, contract-level volume and liquidity, book spread, expiry, rules fingerprint and metadata time. Keep the first outcome as the primary quote. Flag incomplete or truncated responses. The daily reference now uses a session close. Mixed-market Base snapshots enter replay. Each simulated swap retains tick crossings, post-swap price and quoter gas for diagnostics.
2. **Research.** Use public IDs and target symbols to collect. Keep the private question local. Reject wrong timing, duplicate panel dates and future signals. Compare identical dates, report exclusions, paired disagreement counts, return magnitudes and separate results for later dates. Use absolute block times for DEX follow-ups.
3. **Conclusions.** Keep a correctly cited abstention as insufficient evidence. Block a positive live review based on missing price feeds, a stale top quote or an event attention score alone. A mixed scan still uses one heuristic ranking. A private cross-market question needs matched historical data.
4. **Next priority.** Record timestamped event order books with depth, true first receipt, rule revisions and the full set of mutually exclusive rate outcomes. Match exchange-traded contracts by expiry, roll date and actual session. Add dollar and real-yield controls and timestamps for macro releases. Freeze a comparison before collecting new dates. For DEX, retain block hashes and actual latency, size curves and swap fees, and run matched ordinary-time controls alongside gap-triggered samples. These are remaining gaps.

Three isolated live snapshots on 21 December captured event 770451, five unexpired contracts with two outcome tokens each, GC=F, SI=F, CL=F and the Base grid without feed errors. They covered 32 seconds. This checks plumbing only. The historical tests used deterministic calculations. The OpenClaw integration check used a synthetic model. No private profile or running schedule was changed.

## Repeat locally

On the study machine the snapshot inputs and diagnostics are under `output/research-2026-12-21` in the project. Raw datasets are excluded from Git. With this local directory, run the following from the project root.

```bash
d="$PWD/output/research-2026-12-21"
python3 -B "$d/verify_results.py"
./edgeforager score-panel "$d/metals/gold.json" --holdout-from 2026-03-01T00:00:00Z --as-of 2026-03-26T00:00:00Z
./edgeforager score-panel "$d/SI=F-pool.json" --holdout-from 2026-09-17T00:00:00Z --as-of 2026-12-09T00:00:00Z
EDGEFORAGER_HOME="$d/isolated" EDGEFORAGER_ROOT="$d/archive" target/release/edgeforager backtest --idea "$d/gap-0.07-60.json" --spot-threshold-bps 5 --holdout-from 2026-08-14T12:59:59Z --as-of 2026-12-18T13:00:01Z
```

[Run a different question](../research-vault.md#other-event-and-target-pairs)
