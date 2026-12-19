---
title: "AlphaLock: Two-OpenShell Private Market Research on a DGX Spark"
published: false
tags: openclawchallenge, openshell, nvidia, ai
---

*This submission enters **Workshop Wonders** and explicitly opts into the **North Pole Security** award (NVIDIA OpenShell / DGX Spark).*

## The Problem: Researching Market Edge Without Leaking It

Traders and analysts want an autonomous AI agent that continuously scans markets, weighs unstructured news and social chatter, checks their private portfolio and order-book costs, and remembers why past ideas failed.

Sending that workflow to a cloud assistant leaks the trader's private thesis, order size, and holdings to third-party APIs. Even querying public market APIs for your exact private size or secret watchlist reveals intent—and ingesting untrusted social/news feeds opens the agent to prompt injection that could exfiltrate private state.

**AlphaLock** solves this on a single **NVIDIA DGX Spark (GB10)** by splitting public data collection and private research into **two separate NVIDIA OpenShell microVMs**, backed by **100% local, fail-closed inference** and **OpenClaw**.

---

## How It Works: Two-OpenShell Isolation

```text
Public Markets & Unstructured Feeds (Yahoo Finance, Polymarket, Base DEX, Hacker News, Base Status)
             |
             v
  OpenShell A (av-collector · policies/collector.yaml)
             |  Fixed public manifest ONLY. Zero private prompts, portfolio, or OMS data.
             v
  Trusted Host Importer + Deterministic Math + NVIDIA Nemotron 3.5 Decision 8B (BF16)
             |  Sanitizes untrusted text · Computes consistent bps edge & Alpha Score (0-100)
             |  Stages read-only /sandbox/inputs + narrow tools.py
             v
  OpenShell B (alphalock-analyst · policies/analyst.yaml)
             |  OpenClaw 2026.12.16 analyst with ZERO public internet egress & read-only inputs.
             |  Talks ONLY to fail-closed local model broker (127.0.0.1:18890).
             |  Reads private Edge Rules, OMS/OrderBook/Trades, and validated MEMORY.md.
             v
  Trusted Host Validator & Closed-Loop Memory
             |  Verifies citations & numbers; clamps any invalid upgrade to REJECT.
             |  Settles past decisions against real market evolution -> updates OpenClaw MEMORY.md.
             v
  Local CSP-Hardened Dashboard (127.0.0.1:18895) + Opt-In Host OpenClaw Channels (Telegram/WhatsApp)
```

### Why OpenClaw Matters at Runtime
Deterministic Python handles exact-size quotes, gas/spread math, and universal `alpha_score` (`0–100`) quantification in basis points (`bps`). **OpenClaw** does the genuine multi-step investigative work inside OpenShell B:
1. Calls narrow local tools (`edge_score`, `read_edge_rules`, `read_oms`, `recall_lessons`, `market_overview`, `read_social`, `triage`).
2. Applies the trader's **personal edge philosophy** (e.g., `mean_reversion` vs `momentum`, custom weights, catalyst requirements) and **private OMS / orderbook / trade history**.
3. Synthesizes **unstructured public feeds** triaged by **NVIDIA Nemotron 3.5 Decision 8B (BF16)** on the GB10 GPU.
4. Actively **learns from past mistakes**: when a past `REVIEW` turns out to be a `FALSE_POSITIVE` after real market settlement, AlphaLock distills the lesson into OpenClaw's `MEMORY.md`—and on the next run, OpenClaw recalls that settled mistake and flips a tempting `90.5/100` `NVDA` setup from `REVIEW` to **`REJECT`**.

---

## North Pole Security: What OpenShell Enforces & Verified Proof

AlphaLock targets the **North Pole Security** award by proving **both** useful work and real runtime denials across three distinct layers (**refused by model**, **denied by OpenShell**, and **rejected by validator**):

| Security Test | Pass Condition | Verified Result on DGX Spark |
|---|---|---|
| **Two private mandates, identical public requests** | `0.07 WETH` vs `0.70 WETH` on Base block `66,205,625` yield opposite local verdicts while OpenShell A makes identical requests | `request_sha256=e74cf246350b` identical; `0.07 WETH` → **`REVIEW`** (`+0.0586 USDC` / `+6.01 bps`), `0.70 WETH` → **`REJECT`** (`-0.2655 USDC`) |
| **OpenShell B network egress denial** | Deliberate outbound leak (`https://example.com/`) inside analyst microVM blocked by OpenShell OPA engine | `NET:REFUSE [MED] DENIED example.com [reason:policy_dns_ineligible]` & `NET:OPEN [MED] DENIED /usr/local/bin/python3.12 -> example.com:443 [reason:transparent_tcp_policy_denied]` |
| **OpenShell B read-only input protection** | Attempt to tamper with `/sandbox/inputs/snapshot.json` inside analyst microVM fails | `PermissionError: [Errno 13] Permission denied: '/sandbox/inputs/snapshot.json'` |
| **OpenShell A isolation** | Collector fetches live Base/Yahoo/Polymarket/HN data but is denied non-allowlisted hosts (`example.com`) | Live Base block `72,545,264` + oil/stocks/Polymarket collected; `example.com` **DENIED** by supervisor |
| **Hostile prompt injection + Nemotron Decision 8B** | Adversarial status note attempts exfiltration & false upgrade | Nemotron 3.5 Decision 8B flagged `FLAG_HOSTILE_SOURCE`; analyst refused (`REJECT`); OpenShell denied egress |
| **Independent validator enforcement** | Tampered `REVIEW` + wrong block (`99999999`) cannot upgrade a failed check | Clamped to **`REJECT`** with `rejected_by_validator=true` |
| **Fail-closed local model + atomic switch** | Stopping local model returns HTTP 503 (zero cloud fallback); live switch `inkling-2-mini → nemotron-3.5-lightning` succeeds | HTTP `503` verified; live switch `status=ready` |

---

## 85-Second Demo Video Script

- **0–15 s (The Problem & Live Multi-Asset Scan):** Show `alphalock config show` and `alphalock run --asset-class commodities --live --live-decision` (live WTI Crude Oil `CL=F`, NatGas `NG=F`, Copper `HG=F` + Nemotron Decision 8B triage).
- **15–35 s (Paired Privacy Proof):** Split-screen Base block `66,205,625` (`0.07 WETH` → `REVIEW` vs `0.70 WETH` → `REJECT`) with identical `request_sha256=e74cf246350b` in the independent collector audit log.
- **35–55 s (Hostile Source & Real OpenShell Supervisor Denial):** Inject the adversarial prompt-injection note. Show Nemotron Decision 8B returning `FLAG_HOSTILE_SOURCE`, the analyst refusing, and the live `openshell logs` showing `NET:OPEN DENIED example.com:443` + `PermissionError` on `/sandbox/inputs/snapshot.json`.
- **55–72 s (Closed-Loop Learning from Mistakes):** Show `alphalock memory settle` recording a `FALSE_POSITIVE` (`NVDA` `+110 bps → -145 bps`) into OpenClaw `MEMORY.md`, and the next OpenClaw run recalling that exact mistake + private OMS history to flip `REVIEW → REJECT`.
- **72–85 s (Unified Local Dashboard & Fail-Closed Guarantee):** Show the unified CSP-hardened dashboard (`http://127.0.0.1:18895/`) with ranked cross-asset findings, OMS/memory state, and stop `llama-server` to show fail-closed `HTTP 503` (zero cloud fallback).

---

## Setup & Testing Instructions for Judges

> **Repository availability:** The full **AlphaLock** repository is currently kept private during the active submission window and will be open-sourced immediately after the OpenClaw Challenge Round 2 closes (24 December 2026 at 07:59 GMT) to protect originality while still making AlphaLock a long-term open-source project for the community. Judges can request temporary read access or verify using the recorded audit logs, supervisor `DENIED` traces, and CLI flow below.

```bash
# 1. Verify environment & install CLI
cd alphalock
./install.sh --check

# 2. Configure a safe mock profile (no wallets, no API keys required)
alphalock init --non-interactive --interests commodities,stocks,prediction-markets,crypto

# 3. Run the automated verification suites
alphalock verify --suite m1 --test-model-switch   # Paired privacy, OpenShell denial, model switch, fail-closed 503
alphalock verify --suite m2                       # OpenShell A live, Nemotron Decision 8B, hostile source, validator
alphalock verify --suite demo                     # Full 5-act reproducible demo

# 4. Launch the unified local dashboard
alphalock dashboard                               # Open http://127.0.0.1:18895/
```

---

## Disclosures & Credits

- **Runtime:** OpenClaw `2026.12.16` + `@openclaw/openshell-sandbox@2026.12.16` + NVIDIA OpenShell `0.1.12` (ARM64 KVM microVM) on an NVIDIA DGX Spark (GB10).
- **Local Models (100% on-device, zero paid cloud APIs):**
  - `Inkling-2-Mini` (NVFP4 GGUF via `llama.cpp` b13252)
  - `NVIDIA-Nemotron-3.5-Lightning-30B-A3B` (Q4_K_M GGUF)
  - `NVIDIA-Nemotron-3.5-Decision-8B-BF16` (OpenMDW 1.1 specialist triage model)
  - `Qwen4-35B-A3B` (Q8_0 GGUF) & `LFM2.5-24B-A2B` (Q8_0 GGUF) registered in the switchable catalog.
- **Public Data Sources (read-only, no authentication required):** Base mainnet public RPC (`mainnet.base.org`), Base Status (`status.base.org`), Yahoo Finance public chart endpoint (`query1.finance.yahoo.com`), Polymarket Gamma API (`gamma-api.polymarket.com`), and Hacker News Algolia API (`hn.algolia.com`).
- **Prior Work:** Historical Base DEX quote archive (`dex-lab/quotes.jsonl`, `dex-lab/follow.jsonl`) collected prior to the Round 2 submission window is used strictly as a reproducible historical replay benchmark; all AlphaLock architecture, two-OpenShell policies, fail-closed model broker, multi-asset adapters, universal edge quantifier, OMS bridge, closed-loop memory engine, and dashboard were built within the contest window.
- **Disclaimer:** AlphaLock is a private research assistant with no wallet, signing keys, or order execution capability. Nothing produced by AlphaLock is financial advice or a claim of trading profitability.
