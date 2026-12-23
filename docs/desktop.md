# EdgeForager on Windows and macOS

Run **backtest**, **score-panel** and **evidence** natively on your computer. They need no Linux installation, model, SSH account or GPU. For live quotes, OpenClaw analysis and unattended monitoring, use **connect** or **remote** with a Linux host. That host keeps the profile, model, sandbox and scan history.

## Get the desktop CLI

Use a trusted build for your operating system and processor. For a CI build, download the matching EdgeForager artifact, unzip it and extract the inner `.tar.gz` archive. Keep the executable and `config` directory together. Open a terminal in that directory.

To build from the repository instead, install stable Rust and a C compiler for bundled SQLite. Use the MSVC Rust toolchain and Visual Studio C++ build tools on Windows or Xcode Command Line Tools on macOS. Run `cargo build --release --locked --bin edgeforager` from the repository root. In the commands below, substitute `.\target\release\edgeforager.exe` on Windows or `./target/release/edgeforager` on macOS for the packaged executable. Stay in the repository root for the relative idea paths.

## First offline check

On Windows, use PowerShell.

```powershell
.\edgeforager.exe backtest --idea config/ideas/small-gap.json --holdout-from 2026-12-05T00:45:00Z --as-of 2026-12-05T00:47:00Z
.\edgeforager.exe evidence --question "Compare NVDA with QQQ"
```

On macOS, use Terminal.

```bash
./edgeforager backtest --idea config/ideas/small-gap.json --holdout-from 2026-12-05T00:45:00Z --as-of 2026-12-05T00:47:00Z
./edgeforager evidence --question "Compare NVDA with QQQ"
```

Look for one signal, one observation and zero positive follow-ups under `strategy`. The second command suggests public inputs locally using the default feed catalog. It makes no model or market request. For a historical signal panel, run `score-panel --help`. For a batch of ideas, repeat `--idea` and add `--engine parallel`.

## Use a Linux host for live research

Install EdgeForager on a Linux host you control and complete setup there. Check that `~/.local/bin/edgeforager` points to the intended installation. The account needs a POSIX-compatible login shell. Use a dedicated account, verify the host fingerprint and confirm that `ssh research-box` works from the desktop. Replace `research-box` below with your SSH alias or `user@host`. Set any special key or SSH port in your OpenSSH configuration.

Run these examples from macOS Terminal. On Windows use `.\edgeforager.exe` in place of `./edgeforager`.

```bash
./edgeforager remote research-box models list
./edgeforager remote research-box config show
./edgeforager connect research-box
```

Open http://127.0.0.1:18895/ after SSH connects. Keep the terminal open. **Connect** starts a dashboard on the Linux host and forwards it to this computer's loopback interface. If the host already has a dashboard running, add `--existing`. Use `--port 18900` to change the port on both ends. The dashboard checks the browser’s host and port, so they must match the remote listener. Keep both computers private. The dashboard has no separate sign-in.

**Remote** runs a single EdgeForager command with the Linux user's environment. All paths, saved model changes, credentials and charges apply on that host. For example, `./edgeforager remote research-box models use inkling-2-mini` selects that model for subsequent runs if installed. Restart a watcher to pick up a new model. Keep keys and sensitive text out of command arguments. For interactive setup, use an ordinary SSH login. Bedrock calls require explicit region selection and may incur charges.

## Keep research running

Closing the tunnel disconnects the dashboard. A foreground watch command can also end when SSH disconnects. For unattended scans [configure the Linux user timer](https://github.com/weijianzhg/edgeforager/blob/main/docs/operations.md#linux-timers) on the host with a local model and the default profile. Check that the user manager and gateway remain available after logout. Record the latest successful check in **Activity**, disconnect and reconnect after two scheduled checks. Confirm new timestamps during the gap. A sleeping desktop can leave work running on a separate awake host. The desktop CLI installs no local background service.
