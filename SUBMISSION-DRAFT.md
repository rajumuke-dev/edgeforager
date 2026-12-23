# EdgeForager: An autonomous market analyst that can’t approve its own ideas

*This is a submission for the [OpenClaw Challenge: Round 2](https://dev.to/challenges/openclaw-2026-12-16).*

## What it does

You don’t need to work at a hedge fund to have your own research team.

I built [EdgeForager](https://github.com/weijianzhg/edgeforager) for people with more market ideas than time to investigate them. It’s a free, open-source AI agent that looks for an edge across stocks, ETFs, crypto, commodities and prediction markets.

**Was CoreWeave falling faster than QQQ?** On December 22 at 16:51 UTC, EdgeForager recorded CRWV at $52.015, down 5.19%. Four minutes later, a Telegram alert told me it was trailing QQQ by 3.52 percentage points. It also told me what to check next. If CRWV broke the session low of $51.70, would the next quote stay below it?

I could open the research card, inspect the original quotes and read the strongest objection. The trading decision stays with me. EdgeForager has no wallet and places no orders.

## How it works

I wanted the analyst to read public news and apply my private rules. What if an article told it to ignore those rules? On my DGX Spark, I split the work across three NVIDIA OpenShell sandboxes so the analyst has no authority to approve its own idea.

1. **Collect.** The first sandbox fetches approved public feeds. The provider sees the requested symbols. My private research question stays on the host.
2. **Investigate.** In the second sandbox, OpenClaw agents use tools to inspect a read-only snapshot, compare the move with a benchmark and check my constraints. They can propose a finding.
3. **Verify.** A separate program in the third sandbox checks the proposal against the original evidence and limits. The host repeats those checks before saving the card and sending an optional alert.

The Linux analyst can run around the clock on your own GPU or on EC2. You can also set daily working hours.

## Demo

[Watch the EdgeForager walkthrough on YouTube](https://youtu.be/MAsgqPBd-dU)

The 84-second walkthrough pairs a sample question with screenshots from the recorded CoreWeave scan, including the research card and Telegram alert. The permissions test at 0:58 is a separate replay.

## Track

**Workshop Wonders.** EdgeForager automates the repetitive part of research. It gathers quotes, compares each move with a benchmark and saves the evidence behind its conclusions. I can revisit a finding even after prices have moved.

## North Pole Security: NVIDIA OpenShell Award

I’m entering the North Pole Security award. The [independent check at 0:47](https://youtu.be/MAsgqPBd-dU?t=47) is part of a market scan. The [permission test at 0:58](https://youtu.be/MAsgqPBd-dU?t=58) comes from an earlier build. In that test, OpenClaw reviewed archived exchange quotes, flagged the 0.07 WETH case for review and rejected the 0.70 WETH case.

After each decision a separate test program tried two actions inside the analyst sandbox. OpenShell’s supervisor denied the connection to `example.com:443`. A write to the staged snapshot also failed. Here’s the smaller case from the [recorded test](https://github.com/weijianzhg/edgeforager/blob/main/docs/openshell-agent-2026-12-20.json).

```json
{
  "size_weth": 0.07,
  "verdict": "REVIEW",
  "probes": {
    "network": { "supervisor_denied": true },
    "snapshot": { "write_blocked": true }
  }
}
```

### OpenShell feedback

The supervisor log let me distinguish a policy denial from a network outage. Matching the right event meant parsing timestamps, destinations and log text. I’d like a way to retrieve the decision and matching policy rule by request ID so I can test permissions on every build.

## Setup

**Try the desktop dashboard.** The [latest public release](https://github.com/weijianzhg/edgeforager/releases/latest) includes installers for Linux, macOS and Windows. Follow the [two commands for your platform](https://github.com/weijianzhg/edgeforager#install-and-get-started) and choose an OpenClaw model and ticker. The dashboard refreshes quotes every five minutes and runs analysis on demand.

**Reproduce the autonomous workflow.** Start with the [Linux analyst guide](https://github.com/weijianzhg/edgeforager/blob/main/docs/getting-started.md#from-live-quotes-to-a-research-card). You’ll need a connected OpenShell gateway, OpenClaw and a configured model.

1. From the prepared project directory, run `./edgeforager dashboard --preview`. In **Findings**, choose CRWV and QQQ as data feeds, save and refresh the quotes.
2. Select **Add research and phone alerts** and follow the profile setup. In **Settings → Private instructions**, ask “Is CoreWeave falling faster than QQQ?”
3. Copy **Run one scan** into a second terminal. Follow **Activity**, then open the card in **Findings**. Live prices will differ from the recording. [Telegram](https://github.com/weijianzhg/edgeforager/blob/main/docs/telegram.md) is optional.

**Try a historical check without a GPU.** On Linux with [Rust and the build tools](https://github.com/weijianzhg/edgeforager/blob/main/docs/rust-install.md#ubuntu-build-tools), run this from a source checkout.

```bash
./install.sh --check --replay
./edgeforager backtest --idea config/ideas/small-gap.json \
  --holdout-from 2026-12-05T00:45:00Z --as-of 2026-12-05T00:47:00Z
```

Look under `strategy` for one signal, one observed follow-up and zero positive follow-ups. A minute later, the gap no longer covered estimated costs. This exercises the replay engine independently of OpenClaw and OpenShell.

## Credits and disclosures

I built EdgeForager for this challenge using OpenClaw, NVIDIA OpenShell and llama.cpp. On the Spark I ran Meta Muse Glimmer 1.5 30B locally for the CoreWeave scan, with NVIDIA Nemotron 3.5 Decision 8B for triage. The permission test used Inkling 2 Mini. The stock quotes came from Yahoo Finance. The archived Base quotes came from my earlier DEX research. See the [dependencies](https://github.com/weijianzhg/edgeforager/blob/main/Cargo.lock) and [third-party credits](https://github.com/weijianzhg/edgeforager/blob/main/CONTRIBUTING.md#third-party-terms). Local inference requires no paid API. Optional EC2 hosting and Amazon Bedrock inference can incur charges.

I used OpenAI tools for development, the mascot, editing and this write-up. I recorded the narration in one take and used DeepFilterNet, Whisper and FFmpeg for audio cleanup, caption timing and video production.
