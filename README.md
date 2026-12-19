# EdgeLock

**Private, local-first quantitative market research on a DGX Spark — powered by OpenClaw, two-OpenShell isolation, switchable local models, and NVIDIA Nemotron 3.5 Decision 8B.**

No trading keys. No cloud inference fallback. No alpha leakage.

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
cd edgelock
./install.sh          # Checks OpenClaw/OpenShell/models, links CLI, runs interactive setup
```

Or run non-interactive setup:

```bash
./edgelock setup --non-interactive \
  --interests commodities,stocks,prediction-markets,crypto \
  --venues futures-energy,equities-public,polymarket,base-dex \
  --model inkling-2-mini
```

## Core Commands

```bash
# 1. Switch local open models anytime (zero cloud fallback)
./edgelock models list
./edgelock models use nemotron-3.5-lightning

# 2. Customize your own edge definition & connect private OMS / Order Book / Trade History
./edgelock edge set --style mean_reversion --min-edge-bps 10 --min-ratio 2.0 --require-catalyst \
  --thesis "Fade stretched 5-day highs unless backed by a verified catalyst."
./edgelock oms import-trades /path/to/trades.csv
./edgelock oms import-positions /path/to/oms.json
./edgelock oms import-orderbook /path/to/orderbook.json

# 3. Run live research across any asset class
./edgelock run --asset-class commodities --live --live-decision
./edgelock run --asset-class stocks --live --live-decision
./edgelock run --asset-class prediction-markets --live --live-decision
./edgelock run --asset-class crypto --live --live-decision

# 4. Run continuously with automatic forward outcome settlement & soak metrics
./edgelock watch --asset-class all --interval 60 --cycles 5

# 5. View unified ranked dashboard (web or terminal), settle mistakes, and inspect memory
./edgelock dashboard              # Unified local web dashboard (http://127.0.0.1:18895/)
./edgelock dashboard --terminal   # Ranked findings table in terminal
./edgelock settle --card-id <prefix> --realized-bps -145.0 --note "Reversed without catalyst"
./edgelock memory

# 6. Inspect bundled OpenClaw plugins (x, llama-cpp, telegram, web-readability, deep-research)
./edgelock plugins
```

## Verification & Reproducible Demo

```bash
./edgelock verify --test-model-switch   # Milestone 1: paired privacy, OpenShell denial, model switch, fail-closed 503
./edgelock verify-m2                    # Milestone 2: OpenShell A live, Nemotron Decision 8B, hostile source, validator
./edgelock demo                         # Full 5-act competition demo with recorded audit evidence
```
