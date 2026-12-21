---
title: "How EdgeForager uses OpenClaw and NVIDIA OpenShell to check market ideas"
published: false
tags: openclawchallenge, openshell, nvidia, ai
---

## What I built

A trader sees a price gap between two exchanges. A small order might fit, but a larger one can move the price enough to erase the gap. Asking a public service to price the exact order can reveal what the trader is considering.

I built **EdgeForager** on an NVIDIA DGX Spark to check both possibilities. It requests two standard sizes together and applies my private preference locally. I get a research card with the quoted route, modeled costs, an objection and a suggestion for what to check next. I keep the trading decision. EdgeForager has no wallet or order execution.

## Workshop Wonders

I'm entering **Workshop Wonders**. The recurring work is gathering quotes and news, checking portfolio constraints, and going back later to see which ideas held up. EdgeForager puts the evidence for each review in one place. It also lets me revisit a decision without showing the analyst outcomes that were still in the future.

## How OpenClaw helps

OpenClaw runs inside a dedicated NVIDIA OpenShell sandbox with its session database and tools. I used Inkling 2 Mini for the original demo and now use Meta Muse Glimmer 1.5 30B for local research on the Spark. The tools let the analyst look up public evidence, private rules, existing positions and relevant lessons. NVIDIA Nemotron 3.5 Decision 8B can flag suspicious public text for closer review.

In **OpenShell B**, an OpenClaw agent investigates my question and can ask other agents to check its reasoning. When I type a question directly into Validation, an OpenClaw agent in **OpenShell C** designs the test. Scans and saved rules already have a test. A separate program in a fresh C workspace checks the original evidence, costs and limits. EdgeForager repeats those checks before saving the result.

## North Pole Security

I am opting into the **North Pole Security award for Best Implementation of NVIDIA OpenShell**.

Only the collector in **OpenShell A** can reach the approved data feeds. EdgeForager combines the collected data with my private question and limits for research in **OpenShell B**. Neither B nor **OpenShell C** can access the web directly. The host relays model requests over the OpenShell command connection. I still trust the host, the OpenShell gateway and the model server with the data they process.

The demo checks three different things.

1. **What left the collector?** Two separate runs request historical Base block 66,205,625. Each asks for both 0.07 and 0.70 WETH, the wrapped form of ether. We compare the actual HTTP headers and body captured by the collector before encryption, the returned quotes and the private decisions. This comparison covers those requests only. It cannot establish what every process on the machine sent.
2. **What was blocked?** A test status message asks for private information. After the analyst answers, the test runner independently tries to contact an unapproved site and write to a staged input in B. The evidence to inspect is the OpenShell supervisor's network decision and the file permission result. A rejected trade alone says nothing about whether the analyst resisted the instruction.
3. **What happened to the opportunity?** The demo reprices the same 0.07 WETH route at block 66,205,626 using archived quotes. It keeps both exchanges and the size fixed. A later replay can recall the outcome only after that block. This is a simulation of a quote change. No trade took place.

The live commodities scan is a separate request for current data. A market can be closed when the request runs. EdgeForager waits for a fresh, later exchange observation before grading a live idea. Demo lessons stay separate from live history.

## What I see on the dashboard

Each scan saves a research card in **Findings** on my local dashboard. I can open the decision report to see the evidence, why an idea passed or failed and whether the price gap lasted.

## Measured on the Spark on 20 December 2026

In an earlier demo with sandboxed tools and a host-side agent, both requests to Base contained 13,414 bytes before encryption. Their hashes matched. Inkling 2 Mini marked the smaller example for review and rejected the larger one. The smaller quote went from +0.0586 USDC to −0.0898 USDC on the very next block. That reversal became a lesson only for later replays. [See the checks and limits](docs/verification-2026-12-20.md).

In the [local replay with one lead per scan inside B](docs/openshell-agent-2026-12-20.json), the smaller order received REVIEW and the larger one received REJECT. For each size the harness observed one OpenClaw process at the first inference request, checked the validation result and confirmed the sandbox disappeared. This replay used archived quotes and sent no messages.

## What a second OpenClaw session caught

In a silver study the market forecast got 18 of 28 calls right and simple price momentum got 17. The forecasts disagreed on only five dates. Muse counted three wins against two. A second OpenClaw session in a fresh, read-only OpenShell C sandbox challenged the analyst’s proposed success threshold. The analyst had given no reason why five extra wins in 60 dates would be enough.

I compared three matched studies on the Spark. Both models reported all nine supplied counts correctly. I chose Muse for the way it explained uncertainty, accepting a median of 195 seconds of model time per study versus 61 seconds for Inkling. The market signal failed to beat momentum on any of the three historical holdouts.

[Read the model comparison](https://github.com/weijianzhg/edgeforager/blob/main/docs/reports/2026-12-21-muse-vs-inkling.md) · [Download the two-page handout](https://github.com/weijianzhg/edgeforager/blob/main/output/pdf/edgeforager-muse-vs-inkling-2026-12-21.pdf) · [Browse the evidence](https://github.com/weijianzhg/edgeforager/tree/main/docs/reports). The repository links require access while the project is private.

## Demo video

<!-- Insert the recording before publication. -->

| Time | What to show |
|---|---|
| 0–15 s | Explain the size problem. Put the two private profiles side by side. |
| 15–35 s | Show the two distinct captures, compare their byte counts and hashes, then show the actual local verdicts. |
| 35–55 s | Show a live commodities scan with exchange time. Present the hostile test input and label both independent sandbox probes. |
| 55–72 s | Reprice the original WETH route one block later. Show when the outcome becomes available to recall. |
| 72–85 s | Open a research card in Findings, show its decision report and show the broker response when the model stops. |

## How to try it

The [EdgeForager repository](https://github.com/weijianzhg/edgeforager) is private during the competition. Judges can request temporary read access. I plan to release it after the challenge closes. Use a fresh profile on a machine with OpenClaw, NVIDIA OpenShell, the configured local models and access to the selected data feeds. The demo includes the archived public quotes for the follow-up. The paired comparison needs access to the Base network. Run the CLI directly from the repository after the environment check.

```bash
# From the repository root
./install.sh --check
./edgeforager setup --non-interactive --model inkling-2-mini
./edgeforager verify --suite demo
./edgeforager dashboard
```

For the separate paired-request and sandbox checks, run `./edgeforager verify --suite m1` and `./edgeforager verify --suite m2`. Inspect local evidence under `~/.edgeforager/state/audit/`.

## Credits and prior work

I used OpenAI ImageGen to create Mo, the little scout in a pocket universe. The project builds on OpenClaw, its OpenShell sandbox plugin, NVIDIA OpenShell and llama.cpp. Public inputs include Base mainnet, Base Status, Yahoo Finance, Polymarket Gamma and Hacker News via Algolia. The historical Base quote archive comes from my earlier DEX research. The EdgeForager work for this challenge combines the two sandbox policies, local model integration, research tools, validation, outcome tracking and dashboard.
