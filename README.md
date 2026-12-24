# EdgeForager

<a href="docs/mascot.md"><img align="right" src="src/assets/mo-solo.png" width="104" alt="Mo, the EdgeForager scout"></a>

**EdgeForager is a free, open-source AI agent for market research.** Monitor Polymarket, Kalshi, stocks, ETFs, commodities and crypto on your own machine. Use OpenClaw with a local or hosted model to investigate a move.

[Install the dashboard](#install-and-get-started) · [Try the prediction market watch](#try-the-watch-from-source) · [See example reports](docs/reports/README.md) · [FAQ](docs/faq.md) · [Discussions](https://github.com/weijianzhg/edgeforager/discussions)

**Research only.** EdgeForager has no wallet, holds no signing keys and places no orders.

## Watch Polymarket and Kalshi

The starter watch checks politics, elections, AI and economic contracts every ten minutes without calling a model. The [desktop dashboard](docs/desktop.md) shows price moves, liquidity on both sides and a related headline or venue rule when available. The [Linux analyst](docs/getting-started.md#prediction-market-watch) can also send Telegram alerts.

**36-second demo with simulated prices and an example alert.** To follow along, [install from `main`](#try-the-watch-from-source). The v0.2.0 desktop release predates this feature.

https://github.com/user-attachments/assets/6c54886a-1bb8-4ebe-921a-019a301535dc

## What would trigger an alert?

Suppose a contract on a June rate cut goes from **40¢ to 47¢** on Polymarket. That’s a **17.5% relative rise**. EdgeForager compares each contract with its previous price on the same venue, then checks for at least $100 available at both the best YES ask and the best NO ask.

![Illustrative alert for a simulated June rate cut contract showing the price move, liquidity and venue rules](docs/screenshots/prediction-example.jpg)

The first scan records a baseline. [Later scans](docs/operations.md#prediction-market-price-alerts) flag moves strictly over 15% with both prices from 10¢ to below 90¢. A related story gives background. It cannot establish why the price changed.

**On first setup**, press Enter to keep the watch or answer **no** to skip it. You can edit, pause or delete it later. Existing profiles keep their settings.

<details>
<summary>See a stock research card and its Telegram alert</summary>

At 16:51 UTC on 22 December 2026, EdgeForager recorded CoreWeave (CRWV) at **$52.015**, down **5.19%** from the previous close. The Linux analyst flagged the move for review. The Findings card shows an estimated edge of 52.83 basis points before costs and 42.83 after costs.

[![Findings flags CRWV for review at 16:51:03 UTC with a score of 89.3 out of 100 and a cost estimate of 10 basis points.](docs/screenshots/findings.png)](docs/screenshots/findings.png)

Four minutes later, the Linux analyst sent the [Telegram alert](docs/telegram.md) below. It compares CRWV with QQQ and suggests what to check if the price drops below the **$51.70** session low. Beside it, the [live dashboard](docs/desktop.md) for Linux, macOS and Windows shows the same saved quote with an example summary.

<table>
  <tr>
    <th width="38%">Live dashboard</th>
    <th width="62%">Alert received in Telegram</th>
  </tr>
  <tr>
    <td valign="top"><a href="docs/screenshots/quote.png"><img src="docs/screenshots/quote.png" alt="Live dashboard showing CRWV at $52.015, down 5.19% from the $54.86 previous close at 16:51 UTC."></a></td>
    <td valign="top"><a href="docs/screenshots/telegram-alert.jpg"><img src="docs/screenshots/telegram-alert.jpg" alt="EdgeForager alert in Telegram showing CRWV down 5.19%, 3.52 percentage points behind QQQ, and suggesting a check near the $51.70 session low."></a></td>
  </tr>
</table>

</details>

<details>
<summary>See how to limit Linux research scans and Telegram alerts to working hours</summary>

[![Settings → Working hours lets you set a daily start and end time for research and automatic alerts.](docs/screenshots/working-hours.png)](docs/screenshots/working-hours.png)

</details>

## Install and get started

[Installation by environment](docs/getting-started.md) · [Features and dashboard](docs/features.md) · [Run autonomous scans](#how-a-market-scan-works)

For **desktop monitoring and analysis on demand**, run the two commands for your system in order. The first downloads the desktop installer from the [latest public GitHub release](https://github.com/weijianzhg/edgeforager/releases/latest). No GitHub account, CLI or source checkout is required. The second starts setup and needs [OpenClaw](https://docs.openclaw.ai/install).

For **scheduled scans and Telegram alerts**, go directly to the [Linux analyst guide](docs/getting-started.md#prediction-market-watch). This workflow uses OpenClaw and a connected NVIDIA OpenShell gateway.

**macOS** (Apple Silicon & Intel universal binary)

```bash
curl -fsSL https://github.com/weijianzhg/edgeforager/releases/latest/download/install.sh | bash
~/.local/share/edgeforager-live/edgeforager live --setup
```

**Linux** (x64 & ARM64)

```bash
curl -fsSL https://github.com/weijianzhg/edgeforager/releases/latest/download/install.sh | bash
~/.local/share/edgeforager-live/edgeforager live --setup
```

**Windows** (PowerShell, x64 & ARM64)

```powershell
Invoke-RestMethod https://github.com/weijianzhg/edgeforager/releases/latest/download/install.ps1 | Invoke-Expression
& "$env:LOCALAPPDATA\Programs\EdgeForager\edgeforager.exe" live --setup
```

The [installer](docs/desktop.md) automatically detects your operating system and processor architecture, verifies the SHA-256 checksum and installs EdgeForager under your account.

**Bookmark the private dashboard link** on the completion screen. It stays the same after a restart. You can close the terminal. The [live dashboard](docs/desktop.md#manage-the-dashboard) refreshes the quote every five minutes and only calls a model when you ask.

### Try the watch from source

To try changes on `main` before the next tagged release, clone the repository and run the platform installer and setup script. Building from source requires stable Rust, Cargo and a C compiler (Xcode Command Line Tools on macOS, Visual Studio C++ Build Tools on Windows, or CMake and binutils on Linux). Setup requires [OpenClaw](https://docs.openclaw.ai/install).

**macOS and Linux**

```bash
git clone https://github.com/weijianzhg/edgeforager.git
cd edgeforager
./install.sh
./setup.sh
```

**Windows (PowerShell or Command Prompt)**

```powershell
git clone https://github.com/weijianzhg/edgeforager.git
cd edgeforager
.\Install.cmd
.\Setup.cmd
```

You can also download a prebuilt artifact from the latest [CI workflow run](docs/desktop.md#development-builds) instead of compiling locally.

The setup wizard on `main` detects your GPU and memory:
- **Capable GPU detected** (8+ GiB discrete VRAM on Linux/Windows, or 16+ GiB unified memory on Apple Silicon) — recommends installing or connecting a **local model** so you have full control and privacy on your own machine with no API fees.
- **Standard machine (no capable GPU)** — recommends choosing a **hosted model provider** (such as Anthropic, OpenAI, Google Gemini or Amazon Bedrock) through OpenClaw. Hosted models and cloud infrastructure can incur charges.

Press Enter at each step to follow the recommended path, approve the first analysis and choose whether to start EdgeForager automatically at sign-in.

## How a market scan works

For research cards, scheduled scans and Telegram alerts, see the [Linux analyst guide](docs/getting-started.md#from-live-quotes-to-a-research-card). OpenClaw investigates your question using saved quotes and news. NVIDIA OpenShell separates collection, analysis and verification so the analyst cannot change the original evidence or grade its own answer.

[![The Rust host saves public data from the collector, gives OpenClaw a copy with private instructions, repeats the verifier’s checks and sends results to the local dashboard and optional Telegram alerts.](docs/market-scan.jpg)](docs/market-scan.jpg)

[Architecture](ARCHITECTURE.md) · [Example reports](docs/reports/README.md) · [Contributing](CONTRIBUTING.md) · [Apache 2.0](LICENSE) · [Third-party terms](CONTRIBUTING.md#third-party-terms)

## Get involved

If EdgeForager helps your research, star the repository so you can find it again.

- [Share your setup](https://github.com/weijianzhg/edgeforager/discussions/categories/show-and-tell) or [ask a question](https://github.com/weijianzhg/edgeforager/discussions/categories/q-a). Keep private dashboard links, credentials and positions out of public posts.
- [Choose a good first issue](https://github.com/weijianzhg/edgeforager/issues?q=is%3Aissue%20is%3Aopen%20label%3A%22good%20first%20issue%22) or [test a model or operating system](docs/compatibility-testing.md).
