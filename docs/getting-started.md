# Installation by environment

[README](../README.md) · [Features and dashboard](features.md) · [FAQ](faq.md) · [Troubleshooting](#troubleshooting)

Start with a Polymarket and Kalshi watch on your own computer. The full private analyst and dashboard use a Linux host. The desktop installer works from any directory. Run analyst commands from the repository root or the extracted Linux package.

| Your environment | Where to start | What to look for |
|---|---|---|
| Linux, Windows or macOS | [Install and choose an OpenClaw model](desktop.md) | A private localhost link to a running quote dashboard and an analysis from your model |
| Linux with a connected OpenShell gateway | [Start the Linux analyst](#from-live-quotes-to-a-research-card) | A timestamped quote in **Findings** |
| Linux GPU or DGX Spark | [Check the GPU, model and gateway](linux-gpu.md), then run `./install.sh --gpu` with an installed catalog model | A baseline on **Alerts** after you start research |
| Existing Ubuntu EC2 instance | [Use the prebuilt package](ec2-developer.md#first-login-on-a-fresh-host) with a connected gateway, or [build from source](#prepare-a-fresh-ubuntu-ec2-instance) | A quote on the [forwarded dashboard](ec2-developer.md#open-the-dashboard) |
| New Amazon EC2 workspace | [Launch a temporary trial](ec2-launch.md) with your team’s launcher | A private dashboard and a live NVDA quote |
| Linux with Rust and [build tools](rust-install.md) | [Replay the bundled quotes](#first-replay) without a GPU, model or gateway | One signal with a one-minute follow-up |

For the Linux sandbox workflow, choose a [local model or endpoint](#local-inference) or [Amazon Bedrock](#amazon-bedrock). EC2 resources and Bedrock calls can incur charges. Hosted inference sends prompts and tool results to AWS, including any private data they contain.

## Prediction market watch

On Linux with a [connected OpenShell gateway](#prepare-for-analyst-scans), run the following from the project directory.

```bash
./edgeforager setup
./edgeforager dashboard
```

Accept the default watch. Open the [dashboard](http://127.0.0.1:18895/) and choose **Start research**. Look in **Alerts** after the first scan. The watch can run without installing model weights. [Pair Telegram](telegram.md) if you want phone alerts. For an existing profile, follow the [manual setup instructions](operations.md#prediction-market-price-alerts).

## From live quotes to a research card

The Linux analyst needs a [connected OpenShell gateway](#prepare-for-analyst-scans). With a [prebuilt Ubuntu package](rust-install.md) or a [source checkout and build tools](rust-install.md#ubuntu-build-tools), run `./edgeforager dashboard --preview` from the project directory. Keep the terminal open and visit [Findings](http://127.0.0.1:18895/). The public preview needs no GPU, model or AWS account.

1. In **Findings**, look for **Latest public snapshot**. The first image download can take a few minutes. Open **Choose data feeds**, pick your markets and review the public request preview. Providers can see symbols, search terms and timing. Click **Save collection**, return to **Findings** and select **Refresh quotes**.
2. For a new profile, expand **Add research and phone alerts**. Choose an [installed local model](linux-gpu.md) or [configure Bedrock access](#amazon-bedrock). Click **Copy · Create profile** and run the command in a second terminal in the same checkout. Keep both terminals on the same host and profile.
3. In **Settings → Private instructions**, enter a question about your selected markets. Save it and return to **Findings**.
4. For a local model, copy **Run one scan** and run it in the second terminal. For Bedrock, enter your authorized region and [test model access](#amazon-bedrock) before running the scan. Check **Activity** for progress, then [read the research card](features.md#read-the-evidence) in **Findings**.

## Choose a host

### Local DGX Spark

Open a terminal as your normal Linux user. Keep local weights in `~/Models`. Check `~/Models/README.md` and `~/Models/catalog.json` before adding models. The installer leaves model files untouched.

### EC2 over SSH

Use a Linux instance with a writable home directory and an approved SSH connection. The OpenShell microVM configuration requires usable KVM. Check [AWS nested virtualization support](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/amazon-ec2-nested-virtualization.html) with your administrator when choosing a virtual host. Historical replay and a standalone Bedrock probe can run without KVM.

From your laptop, use your assigned SSH alias or adapt the [AWS SSH example](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/connect-linux-inst-ssh.html). Verify the host fingerprint and keep the private key on your laptop.

```bash
chmod 400 ~/.ssh/research.pem
ssh -o ExitOnForwardFailure=yes -L 127.0.0.1:18895:127.0.0.1:18895 \
  -i ~/.ssh/research.pem ubuntu@YOUR_EC2_HOST
```

This SSH command forwards the dashboard to your laptop. Keep the session open. Run the remaining host commands **inside the SSH session**. The instance stores your profile and cards even when inference is local. Use a dedicated account and encrypted storage for sensitive work. Keep the dashboard port private. Compute and storage charges can continue after disconnection.

### Prepare a fresh Ubuntu EC2 instance

The test host was an Ubuntu 24.04 x86_64 `m8i.2xlarge` in Ireland with nested virtualization enabled, 50 GiB of encrypted storage and an instance role. This is a tested configuration, not a minimum. We used SSH over Systems Manager with no security group ingress. Use an approved private connection and outbound access for the package registries, sandbox images, market feeds and AWS APIs. The [AWS nested virtualization guide](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/amazon-ec2-nested-virtualization.html) covers supported instance families.

**For a source build with sudo.** Without sudo, use the [prebuilt package](ec2-developer.md#first-login-on-a-fresh-host) on a host with a connected gateway. On a dedicated new instance, sign in as the regular Ubuntu user who will run the app. Open this checkout and review the [host preparation script](../deploy/ec2/prepare-ubuntu.sh). It uses sudo for build packages, OpenShell and KVM group membership. It installs Rust if needed, sets up a local VM gateway on loopback and starts its systemd user service. It creates no AWS resources. Public quotes need no instance role. Systems Manager access has separate requirements.

```bash
./deploy/ec2/prepare-ubuntu.sh --install --preview
./install.sh --preview
```

To prepare for research too, use `./deploy/ec2/prepare-ubuntu.sh --install` without the preview flag. This also installs missing AWS CLI v2, Node and OpenClaw tools. The script checks the public preview prerequisites. [Bedrock access](ec2-developer.md#add-amazon-ergo) is optional and separate.

If the gateway cannot use KVM after the group change, sign out of all sessions, sign back in and repeat the first command before continuing. A lingering systemd user manager may also need a fresh session. After a reboot, use `systemctl --user start openshell-gateway`. For the [Bedrock probe and live scan](#first-look-with-amazon-ergo), open a second session in the checkout using the same profile. Stop the instance when finished to avoid idle compute charges. Storage can still cost money.

## First replay

To try an example without a live feed, replay a recorded WETH/USDC quote on Base. Would the price gap between two exchanges still cover costs a minute later?

Use a checkout containing `Cargo.toml`, `rust/` and `config/`. On Linux, install a recent stable Rust toolchain with Cargo, a C compiler, CMake and binutils. The [installation guide](rust-install.md) covers minimum versions and existing installations.

```bash
./install.sh --check --replay
./edgeforager backtest --idea config/ideas/small-gap.json \
  --holdout-from 2026-12-05T00:45:00Z --as-of 2026-12-05T00:47:00Z
```

The first launch builds the release binary and needs access to uncached dependencies. In the JSON output, `strategy` should show one signal, one observed follow-up and zero positive follow-ups. The [same route](base-calibration.md#a-real-example) no longer covered costs a minute later. This example needs no profile, GPU, model or cloud account.

## Collection controls

To explore a new plan without changing an existing installation, use a separate directory. Set the same environment variable in each terminal you use for this example.

```bash
export EDGEFORAGER_HOME="$HOME/.edgeforager-demo"
./edgeforager dashboard
```

Open [the dashboard](http://127.0.0.1:18895/), then select **Settings → Data feeds**. Choose markets and instruments, enter any public search terms and review the public request preview before saving. Saving does not contact the feeds. Use **Settings → Private instructions** after profile setup for the analyst’s research question. A provider can observe requested symbols, keywords, IP address and timing.

The CLI edits the same `collection.json` file. Run these commands in a second terminal to save a plan and inspect it locally.

```bash
export EDGEFORAGER_HOME="$HOME/.edgeforager-demo"
./edgeforager collection --markets stocks,commodities \
  --stocks NVDA,AMD,TSLA --commodities CL=F,GC=F \
  --topics "semiconductors,oil supply" --hacker-news true --rss fed,hn \
  --interval 300 --news-interval 1800
./edgeforager collection
./edgeforager collect --dry-run
```

Use `collection --dry-run` with proposed changes to see the settings without saving. Use `collect --dry-run` to see the public plan for a scan. Once OpenShell is ready, `./edgeforager collect` fetches one live snapshot without running the analyst.

| Control | Behavior |
|---|---|
| `--markets` | Comma-separated `stocks`, `commodities`, `prediction-markets`, `crypto` or `all`. Use `--venues` to narrow the selection to matching providers. |
| `--venues` | Available values are `equities-public`, `futures-energy`, `polymarket` and `base-dex`. Specifying only venues selects their markets. |
| `--stocks`, `--commodities` | Up to 32 distinct uppercase symbols per market. Use Yahoo Finance ticker conventions. |
| `--event-ids`, `--event-limit` | Up to 30 distinct numeric Polymarket event IDs. Leave IDs empty to request active events. The limit ranges from 1 to 30. |
| `--topics`, `--hacker-news` | Up to 12 comma-separated public search terms. An empty list uses [market defaults](../config/sources.json). Use `--hacker-news false` to stop searches. |
| `--rss`, `--base-status` | Approved news feeds are `fed`, `markets`, `cpi`, `jobs` and `hn`. Pass `--rss ""` to clear them. Base status can be disabled with `--base-status false`. |
| `--extras` | Optional `macro,releases,books,execution,reference` measurements. [See coverage and limitations](operations.md#plan-from-a-private-question). |
| `--interval`, `--news-interval` | Target intervals in seconds. A persistent watcher checks news and status on the first eligible market cycle. A slow cycle can delay the next one. |
| `--retention-days` | Zero retains history. A positive value of up to 3,650 deletes eligible older Rust snapshots and public news after successful scans. Cards and lessons remain. |

An active watcher reloads collection settings between cycles. **Restart the watcher after changing the private mandate or model.** A command-line `--asset-class` overrides the saved markets for that command. The `all` override selects every market. Omit it to use your chosen subset.

The Base pair, pools and both WETH quote sizes are fixed. Dedicated live `crypto` scans recheck the original route and size after the decision, at least a minute after the first quote and within five minutes. Combined scans rank the general market instruments. [Collection continues during analysis](operations.md#collection-during-analysis). Public price gaps can trigger up to five extra observations. A finite live Base command can stay open for nearly five minutes after the last primary capture to finish scheduled checks. The [local history tool](operations.md#searching-local-history) lets the live researcher look for prior evidence privately.

### Research controls

Check the status badge at the top right of any tab. **Running** shows the current task, including collection, scan analysis, historical research or an idea test. **Monitoring** means the watcher or schedule is on between scans. **Paused** and **Stopped** describe the research controls. An independent idea test can still run while research is paused. **Status unavailable** means the dashboard could not refresh its status. Click the badge to open **Activity** and check collections and feed errors.


Open **Findings** on the dashboard for the same data directory as the workers. Pause and stop persist across reloads and dashboard restarts.

* **Pause research** lets an active scan or study finish. A continuous watcher releases its managed model between cycles and waits for **Resume research**. The watcher keeps its command-line options and remaining cycle count.
* **Stop** requests cancellation at the next safe point. An outstanding request or sandbox cleanup can take time. **Restart research** becomes available once the workers exit. Saved findings, reports, collection settings and private instructions stay in place.
* **Start research** and **Restart research** use the saved local profile and its alert settings. With the default profile and an active `edgeforager-scan.timer`, the dashboard requests a scan now and keeps the timer schedule. Otherwise it starts a continuous watcher. Restart uses saved settings and starts a fresh scan even if the previous task was a one-off study.

While paused or stopped, scheduled `watch` and `swarm --once` invocations skip their work. The timers stay installed. Manual `run` and `research` commands report the hold. Standalone `collect` and offline backtests remain available. With a Bedrock profile, **Enable research** clears the hold so you can launch a new hosted run from the CLI with an explicit region.

### Working hours

To run only from 8 a.m. to 8 p.m., open **Settings → Working hours**, check **Limit research to these hours**, leave **Start** at **08:00** and **End** at **20:00**, then select **Save working hours**. The limit is off by default. Times follow the research machine’s local clock, including daylight saving changes. An end time earlier than the start runs overnight.

The limit applies to every mandate in this profile. At 20:00 EdgeForager stops admitting work, requests cancellation at the next safe point and pauses automatic alerts. An outstanding request or cleanup can take time. A continuous watcher starts fresh at 08:00. Timers resume on their next eligible tick. Manual **Pause** and **Stop** stay in effect. Saving hours alone does not start research.

To remove the limit, uncheck the box and save. You can also [manage working hours from the terminal](operations.md#daily-working-hours).

## Prepare for analyst scans

1. Install [OpenClaw](https://docs.openclaw.ai/install) and [OpenShell](https://github.com/ai-openshell/openshell) on the host. Start the OpenShell gateway and check the tools below. For a microVM host, confirm access to `/dev/kvm`.
2. Allow the gateway to pull `docker.io/library/debian:trixie-slim` for the public collector and `ghcr.io/openclaw/openclaw:2026.12.16` for the analyst. The [collector policy](../policies/collector.yaml) lists approved endpoints. The [analyst policy](../policies/agent.yaml) has no public network destinations.
3. Choose local inference or Bedrock. The host relays model requests from the sandbox. OpenClaw and the analyst’s tools run inside OpenShell B.

```bash
openclaw --version
openshell --version
openshell status
./install.sh --check
```

## Local inference

Use `./edgeforager models list` to see the available models. For managed models, compare [models.json](../config/models.json) with the paths in your library. A **READY** label indicates that the GGUF files, including all expected shards, exist and are nonempty. Install a compatible [llama.cpp server](https://github.com/ggml-org/llama.cpp/tree/master/tools/server) on your path or set `EDGEFORAGER_LLAMA_SERVER` to its absolute path.

For an existing local server, use the [operator endpoint configuration](private-model.md#set-up-an-operator-endpoint). The server must advertise its alias at `/v1/models` and support streaming tool calls at `/v1/chat/completions`. An **ENDPOINT** label indicates a configured server. The operator controls its logs and data handling.

Create a profile. Choose local-only alerts and an installed chat model or configured local endpoint. A new profile can leave the paper USDC balance blank. If you use `./install.sh --analyst` instead, it creates missing command links, starts setup only for new profiles and preserves existing profiles.

```bash
./edgeforager setup
./edgeforager resources
./edgeforager collect --dry-run
./edgeforager run --live
```

For an archive-based analyst test, run `./edgeforager run --asset-class crypto --strategy test-local`. It still needs an analyst model, a configured WETH size and the OpenShell gateway. To monitor the saved markets for five live cycles, run `./edgeforager watch --cycles 5 --no-live-decision`. Omit the cycle limit for continuous monitoring. The optional specialist is a separate service.

## Amazon Bedrock

**Each hosted scan sends prompts and tool results to AWS.** These may include portfolio details, research instructions, positions and previous lessons. Use synthetic data first. Each scan can make several billable requests. Local model failures never trigger automatic cloud inference.

Install AWS CLI v2 with support for `aws configure export-credentials`. Use an authorized instance role or a named profile on the execution host, such as `export AWS_PROFILE=my-profile`. Keep credentials out of EdgeForager settings and Git. Choose a region with access to the selected model and [Bedrock Runtime](https://docs.aws.amazon.com/bedrock/latest/userguide/inference-chat-completions.html). The host signs each request using temporary or configured credentials.

### First look with Amazon Ergo

Use `./install.sh --check --ergo` for a preflight that includes AWS identity. For an isolated trial, set the same new data directory in both host terminals.

```bash
export EDGEFORAGER_HOME="$HOME/.edgeforager-ergo-demo"
./install.sh --ergo --preview
```

Open [Findings](http://127.0.0.1:18895/). The preview collects the saved public feeds once. A timestamp identifies when each quote was observed. It starts no watcher and sends no prompts. If the port is in use, choose another with `--preview=18918` and forward that port instead. If AWS identity verification fails, the preview remains available. Review the instance role or refresh your named SSO session before attempting inference.

| CLI choice | Bedrock identifier | Setup |
|---|---|---|
| `bedrock-ergo` | `global.amazon.ergo-1.0` | `./install.sh --ergo` for new profiles |
| `bedrock-oss-20b` | `openai.gpt-oss-20b-1:0` | `./install.sh --bedrock` for new profiles |
| `bedrock-oss-120b` | `openai.gpt-oss-120b-1:0` | `./edgeforager models use bedrock-oss-120b` after setup |

The catalog lists integrated models. **Only a successful probe verifies streaming tool access for the current identity and region.** [Amazon Ergo 1.0](https://docs.aws.amazon.com/bedrock/latest/userguide/model-card-amazon-ergo-1-0.html) is open-weight. This integration uses global cross-region inference, including from Ireland. Requests can be processed worldwide. Do not use this profile for region-restricted data.

In a second host terminal, run the billable synthetic probe. Only proceed to the separate live command if you accept the charges and data transfer. Use your authorized source region.

```bash
export EDGEFORAGER_HOME="$HOME/.edgeforager-ergo-demo"
./edgeforager models probe bedrock-ergo --bedrock-region eu-west-1
# Optional paid scan after tool_call_verified is true
./edgeforager run --live --model bedrock-ergo --bedrock-region eu-west-1
```

For [private phone alerts](telegram.md#pair-a-dedicated-bot), run `./edgeforager alerts pair --qr` on the host. Phone delivery is optional.

### GPT-OSS

The following **billable synthetic probe** checks for a streamed tool call without sending a portfolio or executing the returned tool. Replace the example region with your authorized region.

```bash
./edgeforager models probe bedrock-oss-20b --bedrock-region eu-west-1
```

Look for `"tool_call_verified": true`. For a full scan, complete the [sandbox prerequisites](#prepare-for-analyst-scans) first. The following creates a separate paper profile, then analyzes a historical Base quote using hosted inference.

```bash
export EDGEFORAGER_HOME="$HOME/.edgeforager-bedrock-demo"
./install.sh --bedrock
./edgeforager config show
./edgeforager run --asset-class crypto --strategy test-bedrock --bedrock-region eu-west-1
```

A fresh Bedrock installation selects `bedrock-oss-20b`, local delivery and no local specialist. Existing profiles keep their model. Use `./edgeforager models use bedrock-oss-20b` or select `bedrock-oss-120b` if authorized. **Every hosted run or watch requires an explicit region.** For one paid live cycle, run `./edgeforager watch --asset-class crypto --cycles 1 --bedrock-region eu-west-1`. The included systemd services do not opt in to AWS.

Use `unset EDGEFORAGER_HOME` to return to your default data directory. Historical research studies, automatic studies and sandbox verification use local models.

## Parallel backtests

The Rust engine shares the same historical data across worker threads. Repeat `--idea` to evaluate a batch.

```bash
./edgeforager backtest --engine parallel \
  --idea config/ideas/small-gap.json --idea config/ideas/news.json \
  --holdout-from 2026-12-05T00:45:00Z --as-of 2026-12-05T00:47:00Z
```

Two ideas produce a JSON array in command-line order. One idea produces one object. Omit `--engine parallel` to run serially.

## View results over SSH

Run `./edgeforager dashboard --terminal` on the host. For a browser view, start `./edgeforager dashboard` on the same host with the same data directory. In a second terminal on your laptop, forward the dashboard over SSH.

```bash
ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:18895:127.0.0.1:18895 \
  -i ~/.ssh/research.pem ubuntu@YOUR_EC2_HOST
```

Open [the dashboard](http://127.0.0.1:18895/) on your laptop. The dashboard has no user login. Keep it on loopback, avoid shared hosts and stop both processes with Ctrl+C when finished.

## Troubleshooting

| Symptom | Check |
|---|---|
| Build fails | Check Rust and Cargo versions, CMake, C compiler, writable checkout and access to missing crates. |
| OpenShell disconnected | Check `openshell status`, VM driver availability and KVM access on microVM hosts. |
| Missing weights | Verify model paths, split GGUF files and the server executable. |
| AWS credential or HTTP 403 error | Verify the active identity, region and model permissions before retrying a billable probe. |
| Different markets than expected | Run `./edgeforager collection` and `./edgeforager collect --dry-run` in the same data directory as the watcher. Check for an explicit market override. |

The [Rust install guide](rust-install.md) describes offline tests, upgrades and the native replay benchmark. Historical Python benchmark reports apply to earlier versions. Verify your own gateway, model and permissions before relying on a live deployment.
