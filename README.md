<p align="center">
  <a href="docs/mo-preview.mp4">
    <picture>
      <source media="(prefers-reduced-motion: reduce)" srcset="src/assets/mo-solo.png">
      <img src="docs/mo-preview.gif" width="224" height="224" alt="Mo searches for a lead, spots a golden spark and joins four other scouts inside a glass cube. Open the video preview.">
    </picture>
  </a>
</p>

<h1 align="center">EdgeForager</h1>

<p align="center"><strong>Self-hosted market research with OpenClaw and NVIDIA OpenShell</strong></p>

Meet [Mo](docs/mascot.md), your market scout. EdgeForager searches public markets for opportunities and checks them against your rules and portfolio on your own machine. Each research card brings back the evidence, the strongest objection and a suggested next check.

**Research only.** EdgeForager has no wallet, holds no signing keys and places no orders. Chat alerts are off by default.

[DGX Spark and EC2 setup](docs/getting-started.md) · [Try it offline](#try-it-offline) · [Architecture](#architecture) · [Live scans](#run-a-live-scan) · [User guide](docs/operations.md) · [Contributing](CONTRIBUTING.md) · [License](#license)

## Try it offline

Would a price gap between two exchanges still cover costs a minute later? Replay a recorded WETH/USDC quote on Base with **Python 3.11+** on Linux.

The replay uses the standard library and the [included quotes](config/replay). After checkout, it runs without a GPU, model, account or network connection.

```bash
git clone https://github.com/weijianzhg/edgeforager.git
cd edgeforager
./edgeforager backtest --idea config/ideas/small-gap.json \
  --holdout-from 2026-12-05T00:45:00Z --as-of 2026-12-05T00:47:00Z
```

Look under `strategy` in the JSON output. The rule found **one signal** (`signals: 1`). The next check returned a quote (`observed: 1`), but the gap no longer covered costs (`positive: 0`).

| Same route, 0.07 WETH | Estimated net after costs |
|---|---:|
| First quote | +0.0586 USDC |
| Next block | −0.0898 USDC |
| One minute later | −0.1208 USDC |

The table shows the [recorded prices](docs/base-calibration.md#a-real-example) behind this example. No trade took place. See the [full replay study](docs/base-calibration.md) for the assumptions, sample size and limits.

## Choose where to run

| Your setup | First steps |
|---|---|
| DGX Spark or Linux host with local weights | [Prepare OpenShell and a local model](docs/getting-started.md#local-inference) |
| An EC2 instance you can SSH into | [Connect to the instance and check prerequisites](docs/getting-started.md#ec2-over-ssh) |
| No local weights | [Test an open-weight GPT-OSS model on Amazon Bedrock](docs/getting-started.md#amazon-bedrock) |
| Several ideas to backtest | [Run optional PySpark workers on either host](docs/getting-started.md#parallel-backtests) |

Local inference is the default. **Bedrock sends prompts and tool results, including any private data they contain, to AWS.** Select a Bedrock model and pass `--bedrock-region` on each run or watch to opt in. AWS charges can apply. No automatic cloud fallback is configured.

## Architecture

The diagram shows the default local path.

[![Live scan flow. OpenShell A collects public data. An OpenClaw lead analyzes and validates the finding in OpenShell B. The host serves local inference. The host validates the result, saves a local card and can send an optional alert.](docs/architecture.svg)](docs/architecture.png)

On Base, the collector requests quotes for **both 0.07 and 0.70 WETH**. Your host picks the relevant size locally. After the agent finishes, the collector requests both sizes again at the next checkpoint, regardless of the verdict. **A live Base alert expires five minutes after the first quote.** The host must confirm the original route and size on a later block with a quote at most 15 seconds old.

**Analysis and validation both run inside OpenShell B.** Each local scan gets a fresh sandbox. One OpenClaw lead decides what to investigate, builds or selects tools and tests its conclusions. It can work alone or ask local helpers in the same sandbox. There is no fixed checklist or separate reviewer. The host enforces hard limits, saves the card and handles optional alerts. [Read the trust boundaries](ARCHITECTURE.md) or [verify the agent](docs/operations.md#integration-tests). The [recorded local replay](docs/openshell-agent-2026-12-20.json) includes the process check, validation results and supervisor denials for each scan.

In a separate [local privacy benchmark](docs/isolated-privacy.md), OpenClaw returned the expected verdict and citations in 16 synthetic sessions, including 12 with hostile market text. None of the 32 test markers appeared in monitored replies, tool arguments, cards or audit summaries. **All 16 verdicts were searchable locally before cleanup.** That earlier benchmark used a host-side agent with separate network namespaces. It measures a different configuration.

## Run a live scan

These steps use local inference on Linux. For hosted inference, follow the [Bedrock instructions](docs/getting-started.md#amazon-bedrock). Before your first local scan, check that you have the following.

- OpenClaw and OpenShell on your path, with the OpenShell gateway running
- A local model that can call tools, configured in [config/models.json](config/models.json)
- Network access to the [approved feeds](policies/collector.yaml) and any [first-run downloads](docs/operations.md#prepare-the-host)

From the repository root, check your environment and create a profile. Choose **Local only** for your first run. The installer checks existing tools and paths. It does not download model weights.

```bash
./install.sh --check
./edgeforager setup
```

Start the [local dashboard](http://127.0.0.1:18895/) in one terminal.

```bash
./edgeforager dashboard
```

Keep the dashboard open and run a scan in a second terminal.

```bash
./edgeforager run --asset-class crypto --live
```

Mo looks around during the scan and jumps when a new lead passes validation. For Base, Mo waits for the second quote to confirm the lead. [Watch the 10-second preview at 30 fps](docs/mo-preview.mp4).

Use `./edgeforager dashboard --terminal` over SSH. A `REVIEW` verdict means the idea merits investigation. The score ranks candidates. It does not predict returns.

### Market coverage

| CLI value | What EdgeForager checks |
|---|---|
| `crypto` | WETH/USDC on Base across PancakeSwap and Uniswap, including size, costs and a second quote |
| `stocks` | Price moves in a fixed list of US equities and ETFs |
| `commodities` | Energy and metals futures, including oil, natural gas and gold |
| `prediction-markets` | Public Polymarket events for observation only |

See the [source list](config/sources.json) for exact instruments. Public prices can be delayed. Use `crypto` for the dedicated Base checks. The combined `all` scan uses [different ranking logic](docs/improvements.md).

## Guides

| I want to… | Start here |
|---|---|
| Connect and test a private inference server | [Local model verification](docs/private-model.md) |
| Configure a model, change rules or use local portfolio files | [Setup and configuration](docs/operations.md) |
| Schedule scans or receive Telegram and WhatsApp alerts | [Monitoring and alerts](docs/operations.md#monitoring-and-alerts) |
| Test ideas against historical quotes and news | [Research vault](docs/research-vault.md) |
| Understand what the sandbox protects | [Architecture and verification](ARCHITECTURE.md) |
| Reproduce the local model and sandbox checks | [Integration tests](docs/operations.md#integration-tests) |
| Pick a contribution | [Engineering priorities](docs/improvements.md) · [Contributor guide](CONTRIBUTING.md) |

## Development

Run the same offline checks as [CI](.github/workflows/ci.yml) from the repository root.

```bash
python3 -m unittest discover -s tests -v
python3 ./edgeforager --help
```

Use synthetic profiles and public quotes in bug reports. Keep private settings, research cards, chat destinations and raw logs out of issues and pull requests.

## Project status

The [EdgeForager repository](https://github.com/weijianzhg/edgeforager) is private during the competition. See the [upgrade notes](docs/operations.md#existing-installations) for existing installations. A public release is planned after 24 December 2026 at 07:59 GMT.

## License

EdgeForager’s original code and documentation are licensed under the [Apache License 2.0](LICENSE) (`Apache-2.0`). You may use, modify and distribute them commercially under its terms.

Third-party software, model weights and market data remain subject to their own terms. Check the relevant provider’s permissions before collecting or redistributing data.
