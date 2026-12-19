# AlphaLock Architecture & Long-Term Design

AlphaLock is designed to be a **long-term, extensible open-source framework** for private, local-first market research—not just a single-venue script.

## Non-Negotiable Security Invariants

1. **Two-Box Isolation (OpenShell A ≠ OpenShell B):**
   - **OpenShell A (`policies/collector.yaml`)** fetches a *fixed public universe* on a schedule. It NEVER receives private mandates, order sizes, holdings, OMS state, or analyst outputs.
   - **OpenShell B (`policies/analyst.yaml`)** runs the OpenClaw research analyst with **zero public internet egress**, **zero DNS to external hosts**, and **read-only staged inputs** (`/sandbox/inputs/`).
2. **Fail-Closed Local-Only Inference (`src/broker.py`):**
   - All model calls route through the loopback broker (`127.0.0.1:18890`).
   - Supports both managed `llama-server` (GGUF) and any operator-run local OpenAI-compatible server (`backend: "external-openai"` — Ollama, vLLM, MLX-LM, SGLang) strictly on `127.0.0.1`.
   - Non-loopback endpoints are rejected; if the local model stops, the broker returns `HTTP 503` with zero cloud fallback.
3. **Deterministic Math Outside the LLM (`src/calculator.py`, `src/alpha_score.py`, `src/validator.py`):**
   - Prices, gas/spread costs, basis-point net edge, and `alpha_score` (`0–100`) are computed deterministically in Python.
   - The independent host validator verifies citations and enforces a hard floor: the LLM can downgrade, object, or abstain, but can **never** upgrade a failed cost, OMS-restriction, or edge check.
4. **Validated-Only Memory (`src/memory_engine.py`):**
   - Original decision cards are immutable (append-only).
   - Outcomes are settled against real subsequent market evolution; only validated facts and distilled lessons are synced into OpenClaw's `MEMORY.md`—never raw untrusted web/social prose.

## Long-Term Open-Source Roadmap

- **Pluggable Adapter Ecosystem (`src/interfaces.py`):** Community `MarketAdapter`, `FeedAdapter`, `EdgeScorer`, `OMSConnector`, and `Notifier` plugins loaded from `~/.alphalock/plugins/`.
- **Storage Backend Abstraction:** Keep transparent append-only JSON/JSONL as the default; add optional SQLite/DuckDB backend for multi-year backtesting and cross-strategy analytics.
- **Hardware Portability:** First-class support for NVIDIA DGX Spark (GB10), consumer CUDA GPUs (llama.cpp / vLLM), and Apple Silicon Macs (Ollama / MLX-LM) with OpenShell or Docker fallback sandboxing.
- **Live OMS Connectors:** Read-only local connectors for Interactive Brokers TWS/Gateway, FIX drop-copy logs, CCXT read-only portfolio snapshots, and custom CSV/Parquet exports.
