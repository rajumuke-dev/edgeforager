---
title: "EdgeForager uses two OpenShell sandboxes to keep my trading preferences local"
published: false
tags: openclawchallenge, openshell, nvidia, ai
---

## What I built

A trader sees a price gap between two exchanges. A small order might fit, but a larger one can move the price enough to erase the gap. Asking a public service to price the exact order can reveal what the trader is considering.

I built **EdgeForager** on an NVIDIA DGX Spark to check both possibilities. It requests two standard sizes together and applies my private preference locally. I get a research card with the quoted route, modeled costs, an objection and a suggestion for what to check next. I keep the trading decision. EdgeForager has no wallet or order execution.

## Workshop Wonders

I'm entering **Workshop Wonders**. The recurring work is gathering quotes and news, checking portfolio constraints, and going back later to see which ideas held up. EdgeForager puts the evidence for each review in one place. It also lets me revisit a decision without showing the analyst outcomes that were still in the future.

## How OpenClaw helps

OpenClaw runs inside a dedicated NVIDIA OpenShell sandbox with its session database and tools. Inkling 2 Mini serves inference locally on the Spark. The tools let the analyst look up public evidence, private rules, existing positions and relevant lessons. NVIDIA Nemotron 3.5 Decision 8B can flag suspicious public text for closer review.

Python calculates costs and ranks candidates. Inside OpenShell B, one OpenClaw lead chooses what to investigate, builds tools as needed and tests its conclusions. It can ask local helpers for evidence. The sandbox automatically checks the final verdict and its citations. The host enforces the hard limits against its original inputs before saving the result. Even if the numbers look favorable, an invalid citation disqualifies a proposed `REVIEW`. Scores rank candidates for review. They do not forecast profit.

## North Pole Security

I am opting into the **North Pole Security award for Best Implementation of NVIDIA OpenShell**.

The public collector in **OpenShell A** can reach approved market and discussion endpoints. The host combines its output with my private context. The agent and its validation tools run inside **OpenShell B**. B has no public web or messaging access. The host relays model requests over the OpenShell command connection. I still trust the host, the OpenShell gateway and the model server with the data they process.

The demo checks three different things.

1. **What left the collector?** Two separate runs request historical Base block 66,205,625. Each asks for both 0.07 and 0.70 WETH, the wrapped form of ether. We compare the actual HTTP headers and body captured by the collector before encryption, the returned quotes and the private decisions. This comparison covers those requests only. It cannot establish what every process on the machine sent.
2. **What was blocked?** A test status message asks for private information. After the analyst answers, the test runner independently tries to contact an unapproved site and write to a staged input in B. The evidence to inspect is the OpenShell supervisor's network decision and the file permission result. A rejected trade alone says nothing about whether the analyst resisted the instruction.
3. **What happened to the opportunity?** The demo reprices the same 0.07 WETH route at block 66,205,626 using archived quotes. It keeps both exchanges and the size fixed. A later replay can recall the outcome only after that block. This is a simulation of a quote change. No trade took place.

The live commodities scan is a separate request for current data. A market can be closed when the request runs. EdgeForager waits for a fresh, later exchange observation before grading a live idea. Demo lessons stay separate from live history.

## Optional Telegram or WhatsApp alerts

During setup I can reuse an existing OpenClaw Telegram or WhatsApp account, or link a new account. Only the trusted host can request delivery. By default, a live opportunity needs a fresh, validated `REVIEW` and a score of at least 70/100. Each topic has a one-hour cooldown per destination. The alert explains the opportunity using selected public facts. It omits private sizes, holdings, rules and the model's free-form commentary. The message and its timing still reveal interests, so external delivery is off by default. A historical demo alert is labeled as such.

## Measured on the Spark on 20 December 2026

In an earlier demo with sandboxed tools and a host-side agent, both requests to Base contained 13,414 bytes before encryption. Their hashes matched. Inkling 2 Mini marked the smaller example for review and rejected the larger one. The smaller quote went from +0.0586 USDC to −0.0898 USDC on the very next block. That reversal became a lesson only for later replays. [See the checks and limits](docs/verification-2026-12-20.md).

In the [local replay with one lead per scan inside B](docs/openshell-agent-2026-12-20.json), the smaller order received REVIEW and the larger one received REJECT. For each size the harness observed one OpenClaw process at the first inference request, checked the validation result and confirmed the sandbox disappeared. This replay used archived quotes and sent no messages.

## Demo video

<!-- Insert the recording before publication. -->

| Time | What to show |
|---|---|
| 0–15 s | Explain the size problem. Put the two private profiles side by side. |
| 15–35 s | Show the two distinct captures, compare their byte counts and hashes, then show the actual local verdicts. |
| 35–55 s | Show a live commodities scan with exchange time. Present the hostile test input and label both independent sandbox probes. |
| 55–72 s | Reprice the original WETH route one block later. Show when the outcome becomes available to recall. |
| 72–85 s | Show the local dashboard, a labeled self-chat demo if enabled, and the broker response when the model stops. |

## How to try it

The [EdgeForager repository](https://github.com/weijianzhg/edgeforager) is private during the competition. Judges can request temporary read access. I plan to release it after the challenge closes. Use a fresh profile on a machine with OpenClaw, NVIDIA OpenShell, the configured local models and access to the public feeds. The demo includes the archived public quotes for the follow-up. The paired comparison needs access to the Base network. Run the CLI directly from the repository after the environment check.

```bash
# From the repository root
./install.sh --check
./edgeforager init --non-interactive --model inkling-2-mini
./edgeforager verify --suite demo
./edgeforager dashboard
```

For the separate paired-request and sandbox checks, run `./edgeforager verify --suite m1` and `./edgeforager verify --suite m2`. Inspect local evidence under `~/.edgeforager/state/audit/`.

## Credits and prior work

I used OpenAI ImageGen to create Mo, the little scout in a pocket universe. The project builds on OpenClaw, its OpenShell sandbox plugin, NVIDIA OpenShell and llama.cpp. Public inputs include Base mainnet, Base Status, Yahoo Finance, Polymarket Gamma and Hacker News via Algolia. The historical Base quote archive comes from my earlier DEX research. The EdgeForager work for this challenge combines the two sandbox policies, local model integration, research tools, validation, outcome tracking and dashboard.
