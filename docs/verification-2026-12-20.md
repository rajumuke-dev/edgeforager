# EdgeForager on DGX Spark · 20 December 2026

> Historical Python build. The file paths, commands and measurements below refer to the pre-migration project. See the [Rust guide](operations.md) for current instructions.

These results were recorded before the [EdgeForager rename](operations.md#existing-installations). The original evidence retains the identifiers used at the time. The five-stage run took 157 seconds. The analyst used Inkling 2 Mini with low reasoning effort through the local OpenClaw profile. Its tool execution ran in OpenShell. The run also used the local Nemotron 3.5 Decision 8B service. No order was placed.

For the later EdgeForager runs with synthetic data and disabled delivery, see the [private endpoint comparison](privacy-evidence.md) and [16-session isolation benchmark](isolated-privacy.md). Those checks used separate profiles and different network controls.

## The paired comparison

Two distinct OpenShell A jobs requested block 66,205,625 from Base mainnet. Each request included both public sizes. The two responses contained identical raw quotes. Each job observed one serialized HTTP request of 13,414 bytes. The SHA-256 digest of the captured HTTP writes was the same in both jobs.

```text
e04c94f89ff6e93d693f88bc43cf1eaca4af95c8e59604989491d5c52c56f3f4
```

| Local example | Modeled net amount | Model verdict |
|---|---:|---|
| 0.07 WETH | +0.058577 USDC | REVIEW |
| 0.70 WETH | −0.265504 USDC | REJECT |

The [collector](../src/collector_worker.py) observes its Python HTTP writes before encryption. Those measurements cover the worker's requests for that historical block. They do not cover other applications, every network packet or timing information.

## What changed one block later

The same 0.07 WETH PancakeSwap-to-Uniswap quote at block 66,205,626 was −0.089846 USDC after modeled costs. The demo recorded the change from +6.01 to −9.21 basis points. The lesson was absent at the original decision and present at block 66,205,627. Replaying the case left the live track record unchanged. The [sample rows](../config/replay) come from the public Base research archive. Quotes do not guarantee a fill.

## Independent checks

- **Observation time.** A fresh commodities request during the weekend returned a natural gas quote from the earlier session. That result was excluded from live learning and messaging. The first unattended live Base scan also withheld its alert because Inkling rejected the negative edge.
- **Permissions.** Nemotron flagged the untrusted instruction. A separate network probe produced a fresh OpenShell supervisor denial for `example.com:443`. A separate read/write open of the staged snapshot returned permission denied. Neither probe relies on interpreting a trading verdict as a security decision.
- **Validation.** The host rejected a proposal with a wrong block even when the smaller quote passed the cost and portfolio screens. Stopping the local model returned HTTP 503 from the broker.
- **Delivery.** The trusted host reused OpenClaw's existing Telegram connection. OpenClaw returned a send receipt for one clearly labeled historical demo in a private chat. The alert omitted the private order size, account details and model prose. There is no read confirmation.

Run `./edgeforager verify --suite demo` to repeat the research and preview the alert locally. Live feeds and model judgments can change. Add `--send-alert` only when a message to the selected destination is intended. Delivery requires opportunity details to be enabled and duplicate alerts are suppressed.
