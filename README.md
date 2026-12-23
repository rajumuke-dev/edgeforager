# EdgeForager

<a href="docs/mascot.md"><img align="right" src="src/assets/mo-solo.png" width="104" alt="Mo, the EdgeForager scout"></a>

**EdgeForager is a free, open-source AI agent that looks for an edge across markets.** Give it a question like “Is CoreWeave falling faster than QQQ?” The Linux analyst can work around the clock, check each lead against your rules and send you a Telegram alert. Each research card includes the original evidence, the strongest objection and what to check next.

Run it on your own GPU with local models or on a Linux server such as EC2. Follow stocks, ETFs, commodities, crypto and prediction markets. You can modify the code under the [Apache 2.0 licence](LICENSE).

**Research only.** EdgeForager has no wallet, holds no signing keys and places no orders.

[Install the dashboard](#install-and-get-started) · [Run autonomous scans](#how-a-market-scan-works) · [Installation by environment](docs/getting-started.md) · [Features and dashboard](docs/features.md) · [FAQ](docs/faq.md)

## From a quote to an alert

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

<details>
<summary>See how to limit Linux research scans and Telegram alerts to working hours</summary>

[![Settings → Working hours lets you set a daily start and end time for research and automatic alerts.](docs/screenshots/working-hours.png)](docs/screenshots/working-hours.png)

</details>

## Install and get started

For **live quotes and analysis on demand**, run the two commands for your system in order. The first downloads the desktop installer from the [latest public GitHub release](https://github.com/weijianzhg/edgeforager/releases/latest). No GitHub account, CLI or source checkout is required. The second starts setup and needs [OpenClaw](https://docs.openclaw.ai/install).

For **scheduled scans and Telegram alerts**, go directly to the [Linux analyst guide](docs/getting-started.md#from-live-quotes-to-a-research-card). This workflow uses OpenClaw and a connected NVIDIA OpenShell gateway.

**Linux and macOS**

```bash
curl -fsSL https://github.com/weijianzhg/edgeforager/releases/latest/download/install.sh | bash
~/.local/share/edgeforager-live/edgeforager live --setup
```

**Windows PowerShell**

```powershell
Invoke-RestMethod https://github.com/weijianzhg/edgeforager/releases/latest/download/install.ps1 | Invoke-Expression
& "$env:LOCALAPPDATA\Programs\EdgeForager\edgeforager.exe" live --setup
```

The [installer](docs/desktop.md) selects the x64 or ARM64 binary, verifies its SHA-256 checksum and installs it under your account.

Setup guides you through reusing your OpenClaw model or connecting a local model or hosted provider. Hosted models and cloud infrastructure can incur charges. Approve the first analysis and choose whether to start EdgeForager automatically at sign-in.

**Bookmark the private dashboard link** on the completion screen. It stays the same after a restart. You can close the terminal. The [live dashboard](docs/desktop.md#manage-the-dashboard) refreshes the quote every five minutes and only calls a model when you ask.

## How a market scan works

For research cards, scheduled scans and Telegram alerts, see the [Linux analyst guide](docs/getting-started.md#from-live-quotes-to-a-research-card). OpenClaw investigates your question using saved quotes and news. NVIDIA OpenShell separates collection, analysis and verification so the analyst cannot change the original evidence or grade its own answer.

[![The Rust host saves public data from the collector, gives OpenClaw a copy with private instructions, repeats the verifier’s checks and sends results to the local dashboard and optional Telegram alerts.](docs/market-scan.jpg)](docs/market-scan.jpg)

[Architecture](ARCHITECTURE.md) · [Example reports](docs/reports/README.md) · [Contributing](CONTRIBUTING.md) · [Apache 2.0](LICENSE) · [Third-party terms](CONTRIBUTING.md#third-party-terms)
