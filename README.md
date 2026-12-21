# EdgeForager

<a href="docs/mascot.md"><img align="right" src="src/assets/mo-solo.png" width="104" alt="Mo, the EdgeForager scout"></a>

**EdgeForager is a self-hosted tool for market research.** Ask a question and get a research card with sources, the strongest objection and a suggested next check. Each card links to the quotes and news the analyst saw, so you can check the reasoning even after prices change.

**Research only.** EdgeForager has no wallet, holds no signing keys and places no orders.

[Installation by environment](docs/getting-started.md) · [Features and dashboard](docs/features.md) · [FAQ](docs/faq.md)

## Try it offline

Would a price gap between two exchanges still cover costs a minute later? Replay a recorded WETH/USDC quote on Base.

You’ll need Linux and the [Rust build tools](docs/rust-install.md). The first build may download dependencies. Once built, the replay runs offline without a GPU, model or account.

```bash
git clone https://github.com/weijianzhg/edgeforager.git
cd edgeforager
./install.sh --check --replay
./edgeforager backtest --idea config/ideas/small-gap.json \
  --holdout-from 2026-12-05T00:45:00Z --as-of 2026-12-05T00:47:00Z
```

Look under `strategy` for `"signals": 1`, `"observed": 1` and `"positive": 0`. A minute later, the [price gap on the same route](docs/base-calibration.md#a-real-example) no longer covered costs.

For live research, follow the [Linux GPU or DGX Spark guide](docs/linux-gpu.md) or [start on Amazon EC2](docs/ec2-launch.md).

## How a market scan works

OpenClaw investigates your question using saved quotes and news. NVIDIA OpenShell separates collection, analysis and verification so the analyst cannot change the original evidence or grade its own answer.

[![The Rust host saves public data from the collector, gives OpenClaw a copy with private instructions, repeats the verifier’s checks and sends results to the local dashboard and optional Telegram alerts.](docs/market-scan.jpg)](docs/market-scan.jpg)

[Architecture](ARCHITECTURE.md) · [Example reports](docs/reports/README.md) · [Contributing](CONTRIBUTING.md) · [Apache 2.0](LICENSE) · [Third-party terms](CONTRIBUTING.md#third-party-terms)
