# Rust migration checks on DGX Spark

These checks used disposable profiles on 20 December 2026. Delivery was disabled. The [setup guide](rust-install.md) and [operations guide](operations.md) describe how to reproduce the checks. The Python code and earlier standalone calibration and audit scripts remain in Git history at `fd30713`. The Rust application uses its own backtest, verification commands and tests.

## Native replay

The original migration comparison ran one warm-up pair and seven measured pairs with the same archive, small-gap rule and cutoff. The JSON reports agreed across all 12,097 scheduled observations. Median wall time was 345.97 ms for the Python CLI and 51.65 ms for the Rust CLI, a factor of 6.70 including startup. The comparison used the local historical archive, which is larger than the bundled examples. A separate comparison checked the two size calculations at 12,541 historical blocks.

Network access, sandbox startup and inference are outside this benchmark. End-to-end scan speed depends on those steps. Parallel backtests run locally with Rayon. The [current benchmark](../examples/replay_benchmark.rs) compares serial and parallel Rust execution.

## Collection and analysis

- A combined stocks and Base scan requested three symbols, two public topics, Fed RSS, Base status and both quote sizes. The collector reported eight successful requests. After an earlier model HTTP 400, a combined evidence lookup reduced the number of tool calls. The rerun produced a validated local card.
- The M1 paired check at block 66205625 captured identical outbound request bytes for two private paper sizes. The analyst returned REVIEW for 0.07 WETH and REJECT for 0.70 WETH. The host validated both. A request after model shutdown failed as expected.
- M2 exercised live collection, an OpenShell A destination denial, local Nemotron triage and a real OpenClaw session in OpenShell B. The analyst sandbox blocked the network and snapshot-write probes. The validator rejected a negative edge and a mismatched block citation.
- A live Base watcher cycle obtained its second quote 63 seconds after the first. The second observation followed the decision. The initial finding failed the cost check, and the host recorded the recheck without sending a message.
- The offline suites check plan projection, input validation, saved settings, stale edits, replay and decision logic. The opt-in integration test runs OpenClaw in OpenShell against a loopback model fixture.
- Chromium checks covered the dashboard from 320 to 1280 pixels wide. They exercised navigation, the clipboard action, public request previews, settings persistence, invalid symbols and private instructions.

These checks cover the listed cases. Provider availability and model outputs can vary. Live AWS Bedrock billing and external Telegram or WhatsApp delivery were not exercised.

## Independent collection and local history · 20 December 2026

Two disposable live Base scans used OpenShell, OpenClaw and a synthetic loopback model with a deliberate 17-second delay on each first response. External delivery was disabled. These checks exercised the development build during implementation.

| Check | Observed result |
|---|---|
| Collection during inference | Initial block 73,083,331 arrived at 22:50:42 UTC. The next scheduled block 73,083,435 arrived at 22:51:03 while the fixture was still delaying its response. The first card was saved at 22:51:13. |
| Local history inside B | The first search covered 12,541 prior Base observations. The second covered 12,542, including the first scan and excluding the later confirmation already on disk. Both searches returned two rows. |
| Post-decision checks | Both cards recorded a recheck, at blocks 73,083,753 and 73,084,055 respectively. Both had delivery disabled. The five independent checks following the last primary had block timestamps 64, 124, 184, 244 and 289 seconds later. All seven public request hashes matched. |
| Extra sampling | In a separate test build the trigger was forced on one ordinary public snapshot. Five later heads arrived with block timestamps 1, 5, 15, 30 and 44 seconds after the initial block. All six public request hashes matched. Each extra record had the original trigger block and `quotes_only=true`. |

The forced trigger exercises sampling and handoff. The production trigger is tested separately with recorded and synthetic quotes. These checks do not measure the frequency of natural events, prove confidentiality of all traffic or assess investment performance. The sandbox shell also returned a warning about a denied write to `/proc/self/oom_score_adj` alongside the tool output. The history results reached the model and both cards completed without relaxing permissions.
