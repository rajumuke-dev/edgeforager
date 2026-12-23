# Independent validation

## Before and after

| Step | Previously | With independent validation |
|---|---|---|
| A · Data feeds | Fetch approved feeds and archive both Base sizes | Unchanged. No validation questions or thresholds enter the plan. |
| B · Research | OpenClaw proposed a card and its guest checked the final draft. The host repeated the check. | B proposes a card or a bounded study idea. It can preview limits but has no authority over the final checks. |
| C · Validation | Historical studies could request a host replay. There was no separate validation workspace. | A clean offline worker checks every scan. A local OpenClaw agent can design a test from a question in a separate, disposable C session. Only the clean worker sees the reserved quotes. |
| Host · Decision | Eligibility checks, portfolio limits and an extra live Base quote | The host recomputes C's answer. A live dedicated Base review also requires a passing historical test. The host saves a research card in Findings on the local dashboard. |
| Feedback | Individual paper settlements | Also record cumulative 1, 7 and 30 day results on new signals for each frozen test. |

[Previous design](https://github.com/weijianzhg/edgeforager/blob/1766f7d/docs/architecture.svg) · [Current diagram](architecture.svg) · [Trust boundaries](../ARCHITECTURE.md)

## Ask a question or reuse a proposal

[![Validation of a recorded Base hypothesis with the local validator and a separate worker](validation.png)](validation.png)

Open [Findings](http://127.0.0.1:18895/#/findings) and select **Test this finding against historical data** on a Base WETH/USDC card or its decision report. If the finding has a saved test, the form reuses its rule and dates. Otherwise it checks positive gaps at the recorded size after 60 seconds, using the 30 days before the observation. The test compares each historical opportunity with a later quote on its own route.

In **Findings → Saved reports**, the same button beside a study replay reuses the study rule and its reserved dates. If the study had no reserved period, the test starts at the end of the study. A study with a reserved period also submits proposals automatically.

Review the rule and UTC dates. To change the criteria for this run, expand **Validation mandate**. **Save mandate** also changes the defaults for future studies and live Base reviews. Select **Run historical test** to start. Open **Validation history** in the same window to review results.

To ask a different question, select **Use a question instead**. A local OpenClaw agent in OpenShell C turns your question into a test and explains what could make the result misleading. Inspect the frozen rule to check that it captures your intent. Saved rules and the recorded example bypass model interpretation. A fresh OpenShell C scores the test.

```bash
./edgeforager validate \
  --question 'Do positive 0.07 WETH gaps on Base stay positive after 60 seconds without a news filter?' \
  --holdout-from 2026-11-20T13:00:00Z --as-of 2026-12-18T13:01:00Z
```

To reproduce the single bundled observation without a model or gateway, run the explicit host-only diagnostic.

```bash
./edgeforager validate --offline --idea config/ideas/small-gap.json \
  --holdout-from 2026-12-05T00:45:00Z --as-of 2026-12-05T00:47:00Z
```

The bundled sample has no prior baseline. Inspect `report.diagnostics.last_match` for the recorded follow-up. The status is `INSUFFICIENT_EVIDENCE`. An adjacent complete dex-lab archive supplies additional baseline quotes. Omit `--offline` for the sandbox check. A numeric `--probability` from 0 to 1 is optional with `--idea`. Use `--mandate` with a complete [example JSON](../config/validation-example.json) to override the private defaults for one command.

## What passes

The only historical market verifier is Base WETH/USDC across Uniswap and PancakeSwap. It asks whether the same quote opportunity would still clear costs at a later observation. There are no fills, perps, carry estimates, or historical depth books. Hyperliquid and Polymarket mandates, a positive daily volume floor, a size below the required quoted size or a horizon outside the selected range block qualification. The minimum quoted size is a liquidity proxy. It cannot establish daily volume.

1. **Freeze the test.** Fix the venue, size, minimum initial spread, optional literal news terms, horizon, forecast, mandate and window before loading outcomes. Windows include the start and exclude the end. News uses the last eligible revision already seen and published. A follow-up never initiates a signal.
2. **Identify dislocations.** Calculate the best net spread at the proposed size. A zero minimum requires a strictly positive spread. Use at least 30 earlier scheduled observations already visible within the trailing 30 or 90 days. Require absolute sample Z of at least 2. A constant or missing baseline cannot qualify. Skip overlapping measurement windows.
3. **Measure the base rate.** Match the first later block at or after the horizon and after the signal was seen. Allow up to 10% lateness capped at 15 seconds. Keep the original pools and size. Default to at least ten outcomes and require every qualifying signal to have a follow-up. A missing observation has no return. A hit requires net bps strictly above the invalidation floor. Balanced and high-hit mandates require 50% and 65% hits respectively. Asymmetric requires both wins and losses and a mean positive payoff at least five times the absolute mean loss.
4. **Charge friction once.** The two pool quotes already include fees and size impact. Subtract [estimated two-leg gas](base-calibration.md#calibration-and-limits) and an adjustable extra slippage allowance, initially 1 bp of buy notional. Require positive mean net and mean spread before gas and slippage of at least 2–3 times those incremental costs. A live Base candidate must also clear the current dislocation and net floor, using the configured initial edge minimum and a 60-second test over the preceding 30 days. A failed or unavailable check blocks a review.
5. **Interpret cautiously.** The mean is a sample estimate of net USDC per later quote. Drawdown uses cumulative USDC from zero, and the unannualized Sharpe uses mean net bps divided by sample deviation with a zero benchmark. Undefined metrics remain null. A Brier score requires an explicit probability of exceeding the floor and an observed outcome. It is the average squared probability error for that event.

A historical pass is exploratory. A person may already have inspected the selected period or tried other hypotheses on it. Repeated selection can overfit a holdout, as discussed by [Bailey and colleagues](https://www.davidhbailey.com/dhbpapers/backtest-prob.pdf). Only observations after registration contribute to forward results.

## What the recorded data showed

The four-week archive used for [Base calibration](base-calibration.md) contained 2,689 scheduled quotes from 20 November 2026 at 13:00 UTC through 18 December at 13:00 UTC. It had already been examined. A local validator session proposed the 0.07 WETH, positive initial spread, 60-second rule above. The clean worker and host agreed on the following results with the default mandate.

| Initial filter | Initial matches | Passed dislocation | Positive after 60s | Mean after extra slippage |
|---|---:|---:|---:|---:|
| 0.07 WETH, positive | 14 | 9 | 0 of 9 | −0.1014 USDC |
| 0.07 WETH, ≥0.5 bps | 6 | 6 | 0 of 6 | −0.1257 USDC |
| 0.70 WETH, positive | 0 | 0 | Unknown | Unknown |

All three fall below ten outcomes. No forecast probability was supplied for these runs. The six-observation subset overlaps the first test.

| UTC | Block | Buy → sell | Z | Initial net | Same route at 60s | After extra 1 bp at 60s |
|---|---:|---|---:|---:|---:|---:|
| 27 Nov 18:00 | 63,060,125 | PancakeSwap → Uniswap | 7.10 | +0.012585 | −0.036912 | −0.048597 |
| 3 Dec 12:15 | 65,548,625 | Uniswap → PancakeSwap | 9.56 | +0.024859 | −0.290551 | −0.300665 |
| 5 Dec 00:45 | 66,205,625 | PancakeSwap → Uniswap | 5.08 | +0.058577 | −0.120816 | −0.130591 |

All amounts are USDC. The 5 December quote scored 89.5 in the earlier calibration. The new test shows the poor base rate alongside that initial score. Setting a one-day minimum instead would return `OUTSIDE_MANDATE` for every one-minute rule.

## Storage and follow-up

The local dashboard uses authenticated same-origin POSTs to `/api/validation` and `/api/validation/mandate`. GET `/api/validation` returns defaults and up to 50 recently updated records. Explicit validation jobs run independently of scheduled research. They use saved observations without starting a watcher or requesting quotes. Questions use the configured local model only. A trusted operator endpoint may itself log or forward prompts.

The private defaults are in `validation.json`. Records under `state/validations` include questions, normalized tests, hashes, checks and up to 30 example signals. These persist separately from public snapshot retention. On subsequent dedicated Base collections, the host checks for due 24-hour, 7-day and 30-day windows for sandboxed tests. It measures all new matching signals since registration at the original horizon. Each checkpoint uses retained evidence before that deadline and is written once. Short retention, paused collection and sparse sampling can leave gaps. Keep enough history for the baseline plus the forward window. No automatic trading, rule promotion or model training occurs.
