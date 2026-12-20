# EdgeForager engineering priorities

> Historical Python build. The file paths, commands and measurements below refer to the pre-migration project. See the [Rust guide](operations.md) for current instructions.

Reviewed 20 December 2026. See the [current architecture](../ARCHITECTURE.md) and [calibration report](base-calibration.md).

## Completed P0 work

1. **Exact sizing and balance checks.** The [calculator](../src/calculator.py) requires 0.07 or 0.70 WETH and checks funding to the full six USDC decimals. Live research uses the strongest route for that size. A controlled historical comparison keeps both sizes on the same route.
2. **Live Base outcomes.** The [watcher](../src/watch.py) records the first fresh eligible re-quote on the original route and size. It requires a later block, a quote after the decision and a full minute from the initial quote. Forced rejections stay out of lessons. Missing evidence leaves the card ungraded.
3. **Alert quality.** The [replay](base-replay-2026-12-20.json) measures costs, portfolio fit, score and subsequent quotes. The [dashboard](../src/dashboard.py) separates live reviews, confirmation and delivery and explains quiet periods. The default score threshold remains 70. No positive forward quote cleared the one-minute check.

## Remaining improvements

### 4. Use one eligibility check before ranking

The [all-markets path](../src/cli.py) collects Base quotes but routes the bundle to the general scorer. [General scoring](../src/alpha_score.py) ranks first, so an old closing quote can occupy the top spot before the sender checks its age. Produce a common candidate record per market. Filter stale, restricted and unsupported candidates before ranking. Keep movement-based scores separate from estimates of executable net proceeds.

**Acceptance test** — A mixed snapshot evaluates every supported market once. A stale stock cannot hide a fresh eligible candidate.

### 5. Separate the run mode from the strategy name

[Strategy prefixes](../src/memory_engine.py) currently influence private context, learning and delivery. Pass an explicit live, replay or verification mode from the [CLI](../src/cli.py). Keep strategy names as identifiers. Give the CLI, watcher and verification suites one shared owner for model startup, port locking and cleanup.

**Acceptance test** — Renaming a strategy cannot change access to the portfolio or delivery rules. A second run detects a busy broker without leaving a model process behind.

### 6. Store a decision and its outcome consistently

[The watcher](../src/watch.py) rereads saved cards, while [the memory engine](../src/memory_engine.py) writes outcomes and lessons separately. Keep the raw observations for audit. Index pending cards, record the outcome and lesson in a single SQLite transaction, and generate the scoped OpenClaw memory view from that data.

**Acceptance test** — Interrupting and retrying a settlement leaves one outcome, one eligible lesson and an unchanged original decision.
