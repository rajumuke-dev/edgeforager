# Which Base quotes deserve a Telegram alert?

> Historical Python build. The file paths, commands and measurements below refer to the pre-migration project. See the [Rust guide](operations.md) for current instructions.

**20 December 2026 · WETH/USDC on Base · Paper research**

One quote passed the new score of 70 under the default rules. Its estimated gain of 5.9 US cents turned into a loss by the very next block. **None of the 14 positive quotes was positive on the original route one minute later.** A high first score alone gives a person reading a message little reason to act.

## How long the price gap lasted

The later replay covers 2,689 observations from 20 November at 13:00 UTC through 18 December at 13:00 UTC. Each comparison keeps the original buy pool, sell pool and order size. All 14 positive small quotes have a recorded observation at each horizon.

| Observation | Positive after modeled costs, 0.07 WETH |
|---|---:|
| Initial | 14 of 14 |
| Next block, within the same timestamp second | 7 of 14 |
| 1 second later | 1 of 14 |
| 5 seconds later | 0 of 14 |
| 15 seconds later | 0 of 14 |
| 60 seconds later | 0 of 14 |

A positive re-quote only means the spread was there at two observations. The intervening prices and whether an order could fill are unknown. A missing quote stays unknown. These are public swap simulations with a gas estimate, without a wallet or any execution.

## What passed each check

The replay uses the default paper portfolio and edge rules, with no social input. Each row includes only observations that passed the prior checks. The 10 basis point comparison changes only the minimum spread. One basis point equals 0.01%.

| Check | 0.07 WETH | 0.70 WETH |
|---|---:|---:|
| Scheduled observations | 2,689 | 2,689 |
| Net positive | 14 | 0 |
| Portfolio fit including $0.01 minimum | 5 | 0 |
| At least 5 basis points and 1.5× gross edge to modeled gas | 1 | 0 |
| Score at least 70 | 1 | 0 |
| Still passes limits and score at 60 seconds | 0 of 1 | No candidate |
| Local model review, validation and message delivery | Unmeasured | Unmeasured |

With a 10 basis point floor, **zero** observations qualified at either size. This historical exercise never calls the model or contacts a messaging channel. The [machine-readable results](base-replay-2026-12-20.json) use null for unmeasured stages. Live counts and the first reason a message was withheld appear on the local dashboard.

### A real example

At block **66,205,625**, the 0.07 WETH quote favored buying on PancakeSwap and selling on Uniswap. The spread after modeled costs was +0.058577 USDC, or 6.01 basis points. On the same route, the next block measured −0.089846 USDC. Block 66,205,925 measured −0.120816 USDC one minute later. Under the default rules this initial score rose from 49.9 to 89.5. A 10 basis point rule blocks this quote even before rechecking it.

## Calibration and limits

The [offline script](../scripts/calibrate_dex.py) checks for conflicting duplicates and gaps in four public Base archives. It uses 12,097 distinct quarter-hour snapshots. It fits the [frozen reference](../config/dex-calibration.json) on the first 9,408, from 14 August to 20 November 2026 at 12:45 UTC. It keeps later blocks and selectively collected follow-ups out of that fit. The later four weeks had previously been inspected during development, so this is a chronological replay. Prospective evidence comes from ongoing scans.

For each size the host compares cross-venue routes and deducts a two-leg network cost estimate. The swap quotes already reflect pool fees and trade size. The model assumes 250,000 units of gas per leg, the observed base fee plus a fixed tip and an estimate of the L1 fee. Failed transactions, ordering effects and actual fills are outside this estimate.

Only the net spread component of the score changed. For 0.07 WETH, 11 training observations were positive. The 99.99th percentile by nearest rank is the single highest training spread, 5.974 basis points. This is a fragile historical reference. The spread component reaches full weight at the largest of this reference, the user's minimum and 1 basis point. The prior 50 basis point scale still applies to observations within the training period and to sizes with fewer than ten positive training observations. Only one 0.70 WETH training quote was positive. This guard is an engineering choice. The score ranks candidates and has no probability interpretation.

The 70-point default, minimum edge, cost coverage, portfolio limits and messaging cooldown remain in effect. One failed candidate gives too little evidence to lower them. Sampling every five or fifteen minutes also misses events between scans.

## Reproduce the result

From the project root, with the full local public archive available, run the following commands.

~~~bash
python3 -B scripts/calibrate_dex.py --archive ../dex-lab
python3 -B -m unittest discover -s tests
~~~

The script checks the fitted reference against the saved configuration. Regenerating that configuration requires an explicit `--write-calibration`. The repository includes [the example quotes](../config/replay) for the offline tests. The complete raw archive stays in the research workspace. Replays always run separately from notifications and live learning.
