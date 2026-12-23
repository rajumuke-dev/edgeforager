# EdgeForager

<a href="docs/mascot.md"><img align="right" src="src/assets/mo-solo.png" width="104" alt="Mo, the EdgeForager scout"></a>

**EdgeForager is a self-hosted tool for market research.** Ask a question and get a research card with sources, the strongest objection and a suggested next check. Each card links to the quotes and news the analyst saw, so you can check the reasoning even after prices change.

**Research only.** EdgeForager has no wallet, holds no signing keys and places no orders.

[Installation by environment](docs/getting-started.md) · [Features and dashboard](docs/features.md) · [FAQ](docs/faq.md)

## Install and get started

**Linux, Windows and macOS** can [run live quote analysis with OpenClaw](docs/desktop.md) on the same machine. Setup suggests a local model when it detects a GPU, or a hosted provider otherwise. You choose the route and approve the first call.

1. **Install the package** for your computer with `./install.sh` on Linux and macOS or `Install.cmd` on Windows. Installation stops here.
2. **Run setup** with `./setup.sh` on Linux and macOS or `Setup.cmd` on Windows. Reuse your OpenClaw model or connect a local server or provider. Confirm the first analysis and choose whether to start EdgeForager automatically when you sign in.
3. **Bookmark your dashboard** using the private localhost link on the completion screen. The same link works after a restart. You can close the terminal. EdgeForager refreshes the public quote every five minutes. Model calls stay manual. See [dashboard controls](docs/desktop.md#manage-the-dashboard).

### Full Linux dashboard and private analyst

On Ubuntu 24.04 (x86_64 or ARM64), use a regular account with KVM access and the [build tools](docs/rust-install.md#ubuntu-build-tools). You can get live quotes without a GPU, model or AWS account.

```bash
git clone https://github.com/weijianzhg/edgeforager.git
cd edgeforager
./install.sh --developer
```

The installer sets up OpenShell if needed, builds EdgeForager and starts the local dashboard. Keep the terminal open.

1. Open [Findings](http://127.0.0.1:18895/) and look for a timestamped quote under **Latest public snapshot**.
2. Open **Choose data feeds**, pick your markets and click **Save collection**. Return to **Findings** and select **Refresh quotes**.
3. For your [first research card](docs/getting-started.md#from-live-quotes-to-a-research-card), expand **Add research and phone alerts**. Choose a model and run the **Create profile** command in a second terminal from the same directory.
4. Enter your question under **Settings → Private instructions**. Return to **Findings** and run the **Run one scan** command. [Bedrock scans](docs/getting-started.md#amazon-bedrock) send prompts to AWS and can incur charges.

[Linux GPU and DGX Spark](docs/linux-gpu.md) · [Amazon EC2](docs/ec2-launch.md) · [Remote dashboard over SSH](docs/getting-started.md#view-results-over-ssh)

## How a market scan works

OpenClaw investigates your question using saved quotes and news. NVIDIA OpenShell separates collection, analysis and verification so the analyst cannot change the original evidence or grade its own answer.

[![The Rust host saves public data from the collector, gives OpenClaw a copy with private instructions, repeats the verifier’s checks and sends results to the local dashboard and optional Telegram alerts.](docs/market-scan.jpg)](docs/market-scan.jpg)

[Architecture](ARCHITECTURE.md) · [Example reports](docs/reports/README.md) · [Contributing](CONTRIBUTING.md) · [Apache 2.0](LICENSE) · [Third-party terms](CONTRIBUTING.md#third-party-terms)
