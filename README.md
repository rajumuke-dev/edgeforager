# AlphaLock

**Private, local-first quantitative market research on a DGX Spark — powered by OpenClaw, two-OpenShell isolation, switchable local models, and NVIDIA Nemotron 3.5 Decision 8B.**

No trading keys. No cloud inference fallback. No alpha leakage.

> **Open-source release plan:** This repository is kept private during the OpenClaw Challenge Round 2 submission window and will be made public/open-source immediately after the hackathon closes (24 December 2026 at 07:59 GMT).

---

## Architecture

```text
Public Markets (Stocks, Oil/Energy Futures, Polymarket, Base DEX) + Unstructured Feeds (HN, Status)
             |
             v
  OpenShell A (policies/collector.yaml)   Fixed public manifest ONLY. Zero private mandate/portfolio/OMS.
             |
             v
  Trusted Host Importer & Triage          Sanitizes untrusted text · Deterministic Decimal/bps math
             |                            NVIDIA Nemotron 3.5 Decision 8B (BF16) triage on GB10 GPU
             |                            Stages read-only /sandbox/inputs + narrow tools.py
             v
  OpenShell B (policies/analyst.yaml)     Isolated OpenClaw analyst with ZERO public internet egress.
             |                            Talks ONLY to fail-closed local model broker (127.0.0.1:18890).
             |                            Reads private Edge Rules, OMS/OrderBook/Trades, and MEMORY.md.
             v
  Trusted Host Validator & Memory         Verifies citations & numbers; never upgrades failed checks.
             |                            Settles outcomes against real market evolution -> MEMORY.md.
             v
  Local Dashboard & Opt-In Channels       100% local CSP-hardened UI (127.0.0.1:18895).
                                          Optional host-side OpenClaw Telegram/WhatsApp delivery.
```

---

## Quick Start (Day-1 Setup)

```bash
cd alphalock
./install.sh          # Checks OpenClaw/OpenShell/models, links CLI, runs interactive setup
```

Or run non-interactive setup:

```bash
alphalock init --non-interactive \
  --interests commodities,stocks,prediction-markets,crypto \
  --venues futures-energy,equities-public,polymarket,base-dex \
  --model inkling-2-mini
```

## Core Commands (8 Clean Verbs)

```bash
# 1. Inspect status, edge rules, private OMS, and OpenClaw plugins
alphalock config show --plugins

# 2. Customize your own edge definition & connect private OMS / Order Book / Trade History
alphalock config edge --style mean_reversion --min-edge-bps 10 --min-ratio 2.0 --require-catalyst \
  --thesis "Fade stretched 5-day highs unless backed by a verified catalyst."
alphalock config connect --trades /path/to/trades.csv --positions /path/to/oms.json --orderbook /path/to/orderbook.json

# 3. Switch local open models anytime (zero cloud fallback)
alphalock models list
alphalock models use nemotron-3.5-lightning

# 4. Run live research across any asset class (or continuously with auto-settlement)
alphalock run --asset-class commodities --live --live-decision
alphalock run --asset-class stocks --live --live-decision
alphalock run --asset-class prediction-markets --live --live-decision
alphalock watch --asset-class all --interval 60 --cycles 5

# 5. Open the unified ranked dashboard (web or terminal)
alphalock dashboard              # Local web UI (http://127.0.0.1:18895/)
alphalock dashboard --terminal   # Ranked findings table in terminal

# 6. Settle mistakes & inspect OpenClaw learning memory
alphalock memory settle --card-id <prefix> --realized-bps -145.0 --note "Reversed without catalyst"
alphalock memory show
```

## Verification & Reproducible Demo

```bash
alphalock verify --suite m1 --test-model-switch   # Paired privacy, OpenShell denial, model switch, fail-closed 503
alphalock verify --suite m2                       # OpenShell A live, Nemotron Decision 8B, hostile source, validator
alphalock verify --suite demo                     # Full 5-act competition demo with recorded audit evidence
```
