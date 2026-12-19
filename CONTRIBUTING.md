# Contributing to AlphaLock

AlphaLock is built with **zero mandatory third-party Python dependencies** so it runs cleanly inside minimal OpenShell microVMs and on any workstation.

## Running Tests Locally

Fast deterministic unit tests (no GPU, no internet, no OpenShell required):

```bash
python3 -m unittest discover -s tests -v
```

Full end-to-end verification on a machine with OpenClaw + OpenShell + local models:

```bash
alphalock verify --suite m1 --test-model-switch
alphalock verify --suite m2
alphalock verify --suite demo
```

## Extending AlphaLock for Your Own Workflow

All extension points are defined as typed Python `Protocol`s in `src/interfaces.py`:

### 1. Add a Custom Local Model (Ollama, vLLM, MLX-LM, or New GGUF)
Edit `config/models.json`. For any local OpenAI-compatible server (e.g., Ollama on port `11434`):

```json
"my-ollama-model": {
  "role": "chat",
  "backend": "external-openai",
  "base_url": "http://127.0.0.1:11434",
  "api_key": "ollama",
  "display_name": "My Local Ollama Model",
  "alias": "qwen3:32b",
  "model_path": "/dev/null",
  "context_window": 32768,
  "max_tokens": 2048,
  "reasoning": true
}
```
Then run `alphalock models use my-ollama-model`.

### 2. Write a Custom Quantitative Edge Scorer Plugin
Drop a Python file at `~/.alphalock/plugins/my_factor.py` exporting a `SCORER` matching `EdgeScorer`:

```python
class MyFactorScorer:
    name = "my_factor"
    def score(self, bundle, portfolio_fit, portfolio, oms_context=None):
        return {
            "schema_version": 1,
            "asset_class": bundle.get("asset_class", "stocks"),
            "instrument": "MY_SIGNAL",
            "expected_edge_bps": 35.0,
            "modeled_cost_bps": 5.0,
            "edge_to_cost_ratio": 7.0,
            "alpha_score": 82.0,
            "conviction_tier": "HIGH",
        }

SCORER = MyFactorScorer()
```

### 3. Add a New Public Market or Feed Adapter
1. Add the public host + strict `GET`/`POST` path rule to `policies/collector.yaml`.
2. Add the fixed public universe entry to `config/sources.json`.
3. Implement the fetcher in `src/collector_worker.py` (must use Python stdlib only and accept zero private user state).

## Pull Request Guidelines
- Preserve the two-OpenShell boundary: never pass private profile, OMS, or prompt data into OpenShell A.
- Keep deterministic calculations outside the LLM and covered by unit tests in `tests/`.
