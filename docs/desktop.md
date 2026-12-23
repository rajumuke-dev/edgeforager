# Live research on Linux, Windows and macOS

Choose a ticker and a model. EdgeForager fetches a public quote, checks the symbol and previous close, and asks OpenClaw for an interpretation, a limitation and a suggested next check. The result includes the source, observation time and model. This path runs directly on your computer without SSH, KVM or a second machine.

## Install

1. [Install OpenClaw](https://docs.openclaw.ai/install) and open a fresh terminal. Run `openclaw onboard` if you haven’t connected a model. Keep credentials in OpenClaw. Check that `openclaw infer model run --help` lists `--prompt-stdin`.
2. Extract a trusted build for your OS and processor. For GitHub Actions artifacts, unzip the download and extract the inner `.tar.gz` file. Keep the folder together.
3. Run the installer below as your regular user. It copies the CLI and bundled configuration to your account, then starts setup. It leaves existing Linux analyst settings and your OpenClaw default unchanged.

| System | Installer | Run again |
|---|---|---|
| Windows | Open `Install.cmd` | In PowerShell use `& "$env:LOCALAPPDATA\Programs\EdgeForager\edgeforager.exe" live` |
| macOS | Open `Install.command` | In Terminal use `~/.local/share/edgeforager-live/edgeforager live` |
| Linux | Run `./install.sh --live` | Use `~/.local/share/edgeforager-live/edgeforager live` |

From a source checkout the same installers build with stable Rust, Cargo and a C compiler. Use Visual Studio C++ build tools on Windows or Xcode Command Line Tools on macOS. Linux builds also need CMake and binutils. If a build is unavailable for your architecture, test from source before relying on it.

## Choose a model

Setup reads [OpenClaw’s model list](https://docs.openclaw.ai/cli/models). Hardware detection only changes the order of suggestions.

- **GPU detected.** Start a local server that fits your memory. Connect it through OpenClaw, for example using an existing llama.cpp or Ollama server. Check `openclaw models list --local`. The GPU check cannot confirm model fit or acceleration.
- **No GPU detected.** Use `openclaw onboard` to sign into your preferred provider. Existing CPU or local servers remain selectable. Hosted inference can incur charges.

Choose a number or type an exact `provider/model` from `openclaw models list`. Enter a public ticker such as `NVDA` or `BTC-USD`. Review the destination and confirm one call. EdgeForager saves just the model ID and ticker in `~/.edgeforager/live.json` after a successful response. If setup fails or you decline, the previous choice survives.

## Switch or repeat

Append these options to the **Run again** command above.

| Option | Effect |
|---|---|
| `--check` | Show the hardware recommendation and available routes without requesting a quote or inference |
| `--setup` | Choose and test a new saved model or ticker |
| `--model provider/model --symbol AAPL` | Try a different route and ticker once |
| `--model provider/model --allow-hosted` | Authorize one hosted run without the interactive prompt. Charges may apply |

For background use, schedule the installed program with the `live` argument through Task Scheduler, a launchd agent or a systemd user timer. Use your regular account with OpenClaw on PATH, capture the JSON output in a private file and prevent overlapping runs. Use an explicit model and `--allow-hosted` only if you intend to pay for each scheduled call. Disable the job in the same scheduler to stop. Installing alone schedules nothing. The machine must be awake.

## What leaves the machine

Yahoo Finance sees the requested symbol. [OpenClaw inference](https://docs.openclaw.ai/cli/infer) receives a fixed question and the public quote fields through standard input. EdgeForager does not send private cards, holdings, instructions or raw news. The command runs one text completion. It has no trading tools or alert delivery. Quotes can be delayed or from a closed market. Compare the observation and retrieval times.

OpenClaw owns endpoint configuration, accounts and credentials. Verify where a local server forwards data. Local routes use direct CLI inference with `--local`. If a gateway owns that profile, use a separate OpenClaw profile without a running gateway for direct inference. Hosted runs use OpenClaw’s normal transport. EdgeForager rejects a reported model mismatch or fallback. That check happens after inference and cannot recall data already sent.

The full private analyst, OpenShell sandboxes, dashboard and integrated timers remain a separate Linux setup. Keep sensitive research in that workflow.
