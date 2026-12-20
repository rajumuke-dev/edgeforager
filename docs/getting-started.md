# Getting started on a DGX Spark or Amazon EC2

EdgeForager runs on the Linux machine where you enter the commands. Pick the machine first, then choose where the analyst model runs. A DGX Spark can use Bedrock, and an EC2 host with suitable hardware can serve its own model.

| Goal | What you need | Start here |
|---|---|---|
| Try a recorded example | Linux and Python 3.11+ | [First replay](#first-replay) |
| Keep inference on your machine | OpenClaw, OpenShell and a tool-capable local model | [Local inference](#local-inference) |
| Scan without downloading weights | OpenClaw, OpenShell and authorized Bedrock access | [Amazon Bedrock](#amazon-bedrock) |
| Compare several historical ideas in parallel | Full JDK 17+ and PySpark, no model | [Parallel backtests](#parallel-backtests) |

**Privacy and cost.** For local inference, the host relays requests from OpenShell B to a loopback model server. The public collector still contacts market feeds. A Bedrock scan sends analyst prompts and tool results to AWS. They can include portfolio details, mandate, orders, positions, lessons and other staged data. Each scan can make several paid requests. Use synthetic data first. Only use Bedrock for data you are authorized to share. Even with local inference on EC2, the instance stores your data. EdgeForager places no orders.

## Choose a host

### Local DGX Spark

Open a terminal on the Spark as your normal Linux user. For local models use the existing library under `~/Models`. Check its README and catalog if present before adding weights. The installer never downloads weights or changes model files. Continue to [First replay](#first-replay).

### EC2 over SSH

Ask the instance owner for an existing Linux host, its SSH username and address, and the approved connection method. You need a writable home directory and permission to install any missing prerequisites. For the tested OpenShell microVM configuration the host also needs usable KVM. On virtual EC2 hosts, ask the administrator to check [AWS nested virtualization support](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/amazon-ec2-nested-virtualization.html) and enable it on a supported instance if required. An ordinary SSH login alone does not grant KVM or Bedrock access. Replay and the Bedrock probe work without KVM.

From your laptop, use your assigned SSH alias or adapt this [EC2 SSH example](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/connect-linux-inst-ssh.html). Verify the host fingerprint with the administrator. Keep the private key on your laptop.

```bash
chmod 400 ~/.ssh/research.pem
ssh -i ~/.ssh/research.pem ubuntu@YOUR_EC2_HOST
```

Run the remaining commands **inside the SSH session**. The Ubuntu example uses `ubuntu`. Amazon Linux commonly uses `ec2-user`. Use a dedicated account and encrypted storage for sensitive work. No public application ports are needed. EC2 compute and storage charges may continue after you disconnect.

## First replay

Check `python3 --version`. Use Python 3.11 or newer. On a fresh Ubuntu 24.04 host an administrator can install the basics with `sudo apt-get install git python3 python3-venv`. Clone with an account that has access, or use an authorized checkout supplied by the instance owner. Skip the clone if you already have one.

```bash
git clone https://github.com/weijianzhg/edgeforager.git
cd edgeforager
./install.sh --check --replay
./edgeforager backtest --idea config/ideas/small-gap.json \
  --holdout-from 2026-12-05T00:45:00Z --as-of 2026-12-05T00:47:00Z
```

Under `strategy` expect one signal, one observed follow-up and zero positive follow-ups. The replay prints JSON and creates no research card. This is enough to explore the included data without a model, AWS account, GPU or Java.

## Prepare for analyst scans

Skip this section for backtests. Both options start with one OpenClaw lead per scan. With local inference, the lead can ask for help inside the same sandbox. The agent, tools and rule checks run inside OpenShell B. The host CLI supports optional channel setup and alerts.

1. Install the [OpenClaw CLI](https://docs.openclaw.ai/install) and [OpenShell CLI and gateway](https://github.com/ai-openshell/openshell/blob/main/docs/about/installation.mdx) for your Linux architecture. The tested versions were OpenClaw 2026.12.16 and OpenShell 0.1.12. For the microVM path use a package with the VM driver, such as the [0.1.12 Linux package](https://github.com/ai-openshell/openshell/releases/tag/v0.1.12). The [0.1.13 core release](https://github.com/ai-openshell/openshell/releases/tag/v0.1.13) omits the drivers. If you lack installation privileges, ask the host owner to prepare these tools.
2. Run the checks below. For the microVM path, confirm the Linux user can access `/dev/kvm`. A connected gateway alone does not prove a sandbox will start.
3. Allow the gateway to pull `ghcr.io/openclaw/openclaw:2026.12.16` for B and `docker.io/library/python:3.12-slim` for A. Check that the gateway supports bidirectional `sandbox exec --no-tty --no-login-shell` with the [agent check](operations.md#integration-tests). Live collection also needs the [approved feeds](../policies/collector.yaml). Keep the broker and dashboard on loopback.

```bash
openclaw --version
openshell --version
openshell status
test -r /dev/kvm && test -w /dev/kvm && echo 'KVM accessible'
```

The scan installer links the checkout under `~/.local/bin` and preserves an existing EdgeForager profile. A replay install leaves existing command links in place. Keep the checkout in place. Optional Python packages go into `.venv` and the launcher uses them automatically. Add `--check` to check installed prerequisites without installing packages, configuring a profile or calling a model.

## Local inference

1. Run `./edgeforager models list`. For managed models, compare the GGUF locations in [models.json](../config/models.json) with your library. For split models, put every numbered shard in the same directory. A **READY** label checks that the files exist and are nonempty. Install a compatible [llama.cpp server](https://github.com/ggml-org/llama.cpp/tree/master/tools/server) on your path, or set `export EDGEFORAGER_LLAMA_SERVER=/absolute/path/to/llama-server`. For an existing local service, follow [operator endpoint setup](private-model.md) instead.
2. Run the commands below. In the setup wizard choose **Local only** for alerts and a **READY** chat model or configured **ENDPOINT**. Leave the USDC paper balance blank for the first test. An optional decision specialist is unnecessary for this example.
3. Look for the selected model, `provider=edgeforager-local`, a saved card and disabled alerts. The first scan uses a historical quote. The second contacts live feeds and requests another quote after analysis, within the five-minute alert window.

```bash
./install.sh --check
./install.sh
./edgeforager resources
./edgeforager run --asset-class crypto --strategy test-local
./edgeforager run --asset-class crypto --live
```

To change an existing profile, use `./edgeforager models use inkling-2-mini` with an installed model ID. A missing or stopped local model never triggers cloud inference.

## Amazon Bedrock

A CPU-only host can use this route. Ask your administrator for a region with GPT-OSS access and an [IAM role with Bedrock Runtime permissions](https://docs.aws.amazon.com/bedrock/latest/userguide/endpoints.html) for the selected model. The relevant actions are `bedrock:InvokeModel` and `bedrock:InvokeModelWithResponseStream`. For example, the 20B foundation model ARN in Ireland is `arn:aws:bedrock:eu-west-1::foundation-model/openai.gpt-oss-20b-1:0`.

- On EC2, prefer an attached instance role with limited access. The SDK resolves its temporary credentials on the instance.
- For an existing named AWS profile on the execution host, set `export AWS_PROFILE=my-profile`. For IAM Identity Center, refresh it with `aws sso login --profile my-profile` if needed. Keep credentials out of EdgeForager configuration and Git.
- Allow HTTPS to the [regional Bedrock Runtime chat endpoint](https://docs.aws.amazon.com/bedrock/latest/userguide/inference-chat-completions.html). The host broker signs requests. OpenShell B keeps the same network policy.

**Try a synthetic request first.** This installs the optional SDK and checks a streamed function call. The probe is billable. It uses no portfolio or sandbox and never executes the returned tool. Change the example region to match your authorization.

```bash
./install.sh --replay --bedrock
./edgeforager models probe bedrock-oss-20b --bedrock-region eu-west-1
```

Expect `Bedrock streamed the expected tool call`. For GPT-OSS 120B, substitute `bedrock-oss-120b`. To try a full analyst run, complete [scan prerequisites](#prepare-for-analyst-scans) first. Use a fresh account or a separate data directory for paper tests. The following example keeps a new demo profile separate from the default one. The EdgeForager data directory persists across runs. Each scan gets a fresh OpenClaw profile inside B.

```bash
export EDGEFORAGER_HOME="$HOME/.edgeforager-bedrock-demo"
./install.sh --bedrock
./edgeforager models list
./edgeforager run --asset-class crypto --strategy test-bedrock --bedrock-region eu-west-1
```

A new profile selects `bedrock-oss-20b` with sample holdings, local alerts and no local specialist. If the profile already exists, check the starred model and delivery settings before proceeding. Use `./edgeforager models use bedrock-oss-20b` to switch models. **Every Bedrock run or watch requires an explicit region**, including when the model is saved. The command grants permission for that process to send analyst data to AWS. The included systemd timers do not grant this permission.

Check for `provider=edgeforager-bedrock`, a saved card and `Alert: disabled` with a fresh sample profile. The model's verdict can vary. For a live scan or one monitoring cycle, choose one command below. Omitting the cycle limit or setting `--cycles 0` starts ongoing paid inference. Stop it with Ctrl+C.

```bash
./edgeforager run --asset-class crypto --live --bedrock-region eu-west-1
./edgeforager watch --asset-class crypto --cycles 1 --bedrock-region eu-west-1
```

Use `unset EDGEFORAGER_HOME` to return to the default data directory after the demo. The private research vault, automatic studies and local verification suites retain their local model requirements.

## Parallel backtests

DGX Spark is a computer. PySpark is an optional Python interface to Apache Spark. Either host can run the same backtests with two local workers. Each worker gets the complete replay history and evaluates independent ideas. This mode needs enough memory for those copies and the JVM. It does not configure a cluster, call Bedrock or launch OpenClaw.

Install a full [Java 17+ JDK](https://spark.apache.org/docs/latest/api/python/getting_started/install.html), for example `sudo apt-get install openjdk-21-jdk-headless` on Ubuntu 24.04. Check `java -version` and set `JAVA_HOME` to the JDK directory if needed. The first PySpark download is several hundred megabytes.

```bash
./install.sh --replay --pyspark
./edgeforager backtest --engine pyspark \
  --idea config/ideas/small-gap.json --idea config/ideas/news.json \
  --holdout-from 2026-12-05T00:45:00Z --as-of 2026-12-05T00:47:00Z
```

Two ideas produce a JSON array in command-line order. One idea produces one object. Omit `--engine pyspark` to compare the same ideas with the standard Python engine. Spark startup warnings can appear on standard error.

## View results over SSH

Run `./edgeforager dashboard --terminal` on the host. For a browser view on a private instance, open a second terminal **on your laptop** and forward the dashboard port through SSH.

```bash
ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:18895:127.0.0.1:18895 \
  -i ~/.ssh/research.pem ubuntu@YOUR_EC2_HOST
```

Run `./edgeforager dashboard` in the original remote shell with the same data directory, then open [the dashboard](http://127.0.0.1:18895/) on your laptop. The dashboard has no authentication. Avoid shared hosts and keep the port closed to public traffic. Stop the dashboard and tunnel with Ctrl+C in their respective terminals.

## Troubleshooting

| Symptom | What to check |
|---|---|
| Python cannot create a virtual environment | Install the matching Python venv package. Check that the checkout is writable. |
| OpenShell disconnected | For a systemd user installation try `systemctl --user start openshell-gateway.service`, then `openshell status`. Check the VM driver and KVM access if sandbox creation fails. |
| Weights missing | Check paths, split GGUF files and the server executable. Use an operator endpoint or the explicit Bedrock option if the host has no weights. |
| AWS login or HTTP 403 error | Check the role or selected profile on the execution host, region, invocation permissions and model availability. Repeat the synthetic probe. |
| Java gateway failed | Use a full JDK with `jdk.incubator.vector`. Check `JAVA_HOME` and start a shell without Spark Connect or submit overrides. |
| Port 18890 in use | Finish any other scan or watcher on this host before starting a new one. |

See [operations](operations.md) for profiles, monitoring and alerts, and [architecture](../ARCHITECTURE.md) for data boundaries.

## What was tested

In a previous test with sandboxed tools and host-side OpenClaw on 20 December 2026, a Linux DGX Spark running Python 3.12 completed the recorded case with local Inkling 2 Mini and with Bedrock GPT-OSS 20B in `eu-west-1`. Both cards recorded sandboxed `exec`, valid citations and no fallback. A single live Bedrock monitoring cycle collected both quotes, saved a card and settled the result with delivery disabled. GPT-OSS 120B passed the streamed tool-call probe. The two-idea replay produced identical JSON using Python and PySpark 4.3.0 with Corretto 21.

The installer was also checked in a fresh Linux home without model weights. The EC2 instructions have not been exercised on a running instance. Check SSH, KVM, the OpenShell gateway and IAM access on your own host before relying on live scans.
