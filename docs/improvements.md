# Alpha Lock engineering priorities

Reviewed 20 December 2026. These are proposed changes. The [architecture diagram](../ARCHITECTURE.md) describes the current system.

**Start with the evidence behind each alert.** The scheduled Base scan can send an alert but has no automatic way to check whether the same opportunity survived. A second issue is that the historical demo passed a lower alert threshold than production uses.

## What the archive showed

I replayed 2,689 public Base observations from 20 November to 18 December 2026 with the [current calculator](../src/calculator.py), default portfolio, default scoring rules, 0.07 WETH and no social input. This was an offline quote and scoring check. It did not simulate model verdicts or actual fills.

| Check | Result |
|---|---:|
| Positive net quotes after modeled costs | 14 of 2,689 |
| Positive on the same route one block later | 7 of 14 |
| Positive after five blocks | 1 of 14 |
| Positive after 25 blocks | 0 of 14 |
| Scores reaching the demo minimum of 45 | 1 of 2,689 |
| Scores reaching the default live minimum of 70 | 0 of 2,689 |

The highest score was 49.9 at block 66,205,625. A successful demo message shows the delivery path works. That example would not have cleared the default live score threshold. Different feeds, rules and sampling times can change the distribution. Only the [demo samples](../config/replay) are bundled here. The full research archive remains outside the repository.

## Recommended sequence

### 1. Make the order size and available balance unambiguous

[Portfolio fit](../src/calculator.py) rounds unsupported sizes to one of two public quote sizes. On the demo block, a request for 0.30 WETH with an explicit zero USDC balance passed using a 0.07 WETH quote. Reject unsupported sizes or require explicit acceptance of a size bucket. Distinguish an unknown balance from a reported zero.

The current route maximizes the small quote. Comparing routes at 0.70 WETH improved the larger quote in 1,722 of 2,689 observations. None turned positive. Keep the same route for controlled comparisons and choose the best route for the actual size during live research. Both sizes are already collected together, so local selection can preserve the public request pattern.

**Acceptance test** — Zero available funds cannot pass. A different requested size never silently substitutes a quote. A live comparison uses the best eligible route for that size.

### 2. Check live crypto signals against later prices

[The timer](../deploy/systemd/alphalock-scan.service) runs crypto. [Live settlement](../src/watch.py) covers stocks and futures. [DEX replay](../src/memory_engine.py) already preserves the original route and size when checking a later archived block.

Record the quote block, decision time and first block available after the decision. Acquire follow-up observations on a fixed public schedule for the whole universe. Select the route and size locally. Never use an earlier observation as evidence that a trader could have acted after seeing an alert.

**Acceptance test** — A missing or stale follow-up stays pending. Each verified outcome is counted once and becomes visible only to subsequent decisions.

### 3. Measure alert quality before changing thresholds

[The notifier](../src/notifier.py) applies different thresholds to live and demo cards. Show which gate stopped each candidate, how many cleared each gate and the proportion still positive at the chosen horizon. Evaluate on a later time period held out from calibration. Keep the existing threshold until the measurements justify a change.

**Acceptance test** — A replay report separates score eligibility, model review, delivery and subsequent outcomes. The dashboard explains quiet periods without sending extra messages.

### 4. Use one eligibility check before ranking

The [all-markets path](../src/cli.py) collects Base quotes but routes the bundle to the general scorer. [General scoring](../src/alpha_score.py) ranks first, so an old closing quote can occupy the top spot before the sender checks its age. Produce a common candidate record per market. Filter stale, restricted and unsupported candidates before ranking. Keep movement-based scores separate from estimates of executable net proceeds.

**Acceptance test** — A mixed snapshot evaluates every supported market once. A stale stock cannot hide a fresh eligible candidate.

### 5. Separate the run mode from the strategy name

[Strategy prefixes](../src/memory_engine.py) currently influence private context, learning and delivery. Pass an explicit live, replay or verification mode from the [CLI](../src/cli.py). Keep strategy names as identifiers. Give the CLI, watcher and verification suites one shared owner for model startup, port locking and cleanup.

**Acceptance test** — Renaming a strategy cannot change access to the portfolio or delivery rules. A second run detects a busy broker without leaving a model process behind.

### 6. Store a decision and its outcome consistently

[The watcher](../src/watch.py) rereads saved cards, while [the memory engine](../src/memory_engine.py) writes outcomes and lessons separately. Keep the raw observations for audit. Index pending cards, record the outcome and lesson in a single SQLite transaction, and generate the scoped OpenClaw memory view from that data.

**Acceptance test** — Interrupting and retrying a settlement leaves one outcome, one eligible lesson and an unchanged original decision.
