# Install EdgeForager and open your dashboard

## Install the package

Use the [two commands in the README](../README.md#install-and-get-started) from any directory. They install the live dashboard for x64 or ARM64 on Linux (built on Ubuntu 24.04), macOS or Windows. For Linux research cards and Telegram alerts, use the [analyst guide](getting-started.md#from-live-quotes-to-a-research-card).

The release is public. You can install without a GitHub account or the GitHub CLI. To inspect the installer first, download `install.sh` or `install.ps1` from the [latest release](https://github.com/weijianzhg/edgeforager/releases/latest) and review it before running it. [OpenClaw](https://docs.openclaw.ai/install) is required for setup.

The installer verifies the matching executable against the SHA-256 embedded in that release's installer, checks that it runs, then installs it in your account. It leaves your shell settings, models, dashboard configuration and startup preference alone. You can install before adding OpenClaw. To upgrade, stop the dashboard with `live stop`, repeat the install line and run `live start` to keep your settings.

### Development builds

Choose a trusted build for your operating system and processor. For [GitHub Actions downloads](https://github.com/weijianzhg/edgeforager/actions/workflows/ci.yml), open a successful build and choose the matching artifact. Unzip the download and extract the inner `.tar.gz`. Keep the files together. Run **Install** under your own account. It verifies that the executable runs and copies it to your account. You can install without OpenClaw, credentials or a model.

| System | Install | Run setup separately |
|---|---|---|
| Windows | Open `Install.cmd` | Open `Setup.cmd` |
| Linux and macOS | Run `./install.sh` | Run `./setup.sh` |

If a build is unavailable for your processor, these installers also build from a source checkout. Install stable Rust, Cargo and a C compiler. Use Visual Studio C++ build tools on Windows or Xcode Command Line Tools on macOS. Linux builds also need CMake and binutils.

## Run setup

Run `setup` on macOS/Windows (or `live --setup` / `live setup` on any platform). The wizard automatically detects your operating system, processor architecture and GPU hardware:

| Hardware detected | Recommendation |
|---|---|
| Apple Silicon with 16+ GiB unified memory (macOS), or discrete NVIDIA/AMD/Intel Arc GPU with 8+ GiB VRAM (Linux/Windows) | **Local model** — full control and privacy on your machine with no API fees (e.g. Ollama or llama.cpp) |
| Standard machine without a capable GPU (or limited VRAM / unified memory) | **Hosted model provider** — choose Anthropic, OpenAI, Google Gemini, Amazon Bedrock, etc. through OpenClaw |

1. Setup checks for OpenClaw and prints OS-specific install guidance if it is missing. If missing, [install OpenClaw](https://docs.openclaw.ai/install), reopen the terminal and run **Setup** again. Use a version with `openclaw infer model run --prompt-stdin`.
2. Press **Enter** to accept the hardware-recommended connection, reuse an existing [OpenClaw model](https://docs.openclaw.ai/cli/models), or browse your available text models. You can also enter an exact `provider/model`. Reusing a model leaves your OpenClaw default unchanged.
3. To connect a **new** model, select local or hosted. Both open [OpenClaw’s model wizard](https://docs.openclaw.ai/cli/configure). It can update your OpenClaw default. For a local model, start a local server such as Ollama or llama.cpp first. For hosted inference, sign in to your preferred provider. EdgeForager reloads the available models when the wizard closes.
4. Choose a public ticker and approve one analysis and the background dashboard. Hosted calls may incur charges. EdgeForager checks for a successful answer from the selected model before saving. Cancelling preserves the previous EdgeForager settings.
5. On a new profile, press Enter to keep the Polymarket and Kalshi watch. Answer **no** or use `live --setup --no-starter` to skip it.
6. Choose whether to start the dashboard automatically at desktop sign-in. Press Return to keep the current setting. It starts off for new installations.
7. When **Setup complete** appears, open and bookmark the full private link starting with `http://127.0.0.1:`. Keep it private. Anyone on the machine with the link can read this dashboard.

You can always override the hardware recommendation and choose either a local model or a hosted provider. Check model memory requirements and verify where your server forwards prompts.

## Prediction markets

The first scan records prices. Every ten minutes the dashboard compares YES prices on each venue separately. A move over 15% qualifies when both prices are at least 10¢ and under 90¢ and each fresh best ask has $100 or more available before fees. The latest scan appears above your ticker. A restart, edit or resume begins a new baseline. Desktop results stay in memory. The Linux analyst supports Telegram and stored receipts.

While running, the watch directly requests public data from Polymarket and Kalshi and makes up to five fixed Google News searches per scan. Each scan can make hundreds of requests. The watch matches headlines locally from the past 24 hours and uses venue details when available. No watch data goes to the ticker model. Pausing or deleting hides the results immediately on refresh. Requests already in flight may finish. The watch checks for changes before requesting each additional page, headline feed or order book.

## Manage the dashboard

You can close the terminal. The dashboard runs in your current user session and checks the public quote every five minutes. The page reloads every minute. Check the **Fetched** time because failed refreshes leave the last successful quote visible. The analysis shows its own original quote and timestamp. Background refreshes never call a model.

Use the following command for your platform, replacing `status` with another action below.

| System | Find your dashboard link |
|---|---|
| Windows PowerShell | `& "$env:LOCALAPPDATA\Programs\EdgeForager\edgeforager.exe" live status` |
| macOS or Linux | `~/.local/share/edgeforager-live/edgeforager live status` |

| Action after `live` | Effect |
|---|---|
| `starter edit --minutes 20 --name "Macro watch"` | Rename the watch and change the interval (10 to 1440 minutes) |
| `starter edit --news false` | Use venue background alone. Set to `true` to include related headlines |
| `starter pause` or `starter resume` | Stop or restart prediction scans while keeping ticker updates |
| `starter delete` | Remove the watch. Running setup again leaves it deleted |
| `autostart status` | Check whether EdgeForager has a sign-in entry |
| `autostart on` | Enable startup at the next desktop sign-in |
| `autostart off` | Remove the sign-in entry and keep the current dashboard running |
| `stop` | Stop the current dashboard and quote checks. Do this before upgrading |
| `start` | Restart after stopping or rebooting. Running twice returns the same link |
| `--setup` | Run setup again and switch the saved model or ticker |
| `--check` | Show hardware guidance and routes without a quote or inference |
| Omit the action | Run a new analysis and update the dashboard |
| `--model provider/model --symbol AAPL` | Try a model and ticker once without changing the dashboard |
| `--model provider/model --allow-hosted` | Approve one hosted call without an interactive prompt |

## After a restart

Use the same bookmark after a restart. With automatic startup on, sign in to your desktop and open the bookmark. Otherwise run `live start` first. Use `live status` to recover the link while the dashboard is running. Sign-in resumes quote checks without starting a model server or sending a model request.

If another app is using the saved port, EdgeForager keeps your bookmark. If you were changing models or tickers, it also keeps the previous working setup. Close the conflicting app, run `live start` and confirm the dashboard is running before using the bookmark. Run setup again to apply a change that failed.

This setting applies to your account. It uses an XDG desktop autostart entry on Linux, a LaunchAgent on macOS or a Startup shortcut on Windows. Your operating system can block a startup item. Check your login settings if the dashboard stays stopped. A headless Linux session or a machine still at the login screen needs a separate service. Checks pause during sleep.

To stop now and stay stopped, run `live autostart off` and then `live stop`. Do both before uninstalling. Your saved configuration remains available.

## Data and permissions

Yahoo Finance receives the ticker. [OpenClaw inference](https://docs.openclaw.ai/cli/infer) receives a fixed question and public quote fields. Credentials stay in OpenClaw. Use an OpenClaw profile without fallback models. EdgeForager checks before inference and discards reported mismatches. It cannot control forwarding inside a provider.

The optional watch settings live in `live-starter.json`. The saved choice and latest analysis are in `~/.edgeforager/live.json`. EdgeForager keeps the port and random key in `live-session.json` for this profile, including while stopped. Keep that file and the bookmark private. To replace a shared link, stop the dashboard, remove only `live-session.json`, then run `live start` and update your bookmark. The read-only dashboard listens on loopback. The separate Linux OpenShell workflow handles private cards, multi-feed analysis, alerts and integrated timers.
