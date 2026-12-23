# Install the Rust CLI

For the desktop dashboard, follow [Install and setup](desktop.md). The [prebuilt Ubuntu package](ec2-developer.md#first-login-on-a-fresh-host) includes the compiled CLI, so you can skip the Rust toolchain.

For source builds use Linux with Bash, GNU coreutils, a C compiler, CMake, binutils and a current stable Rust toolchain. The locked dependencies require Rust 1.94.1 or later. The launcher checks the Cargo bin directory, including the default `~/.cargo/bin`. On a machine with rustup installed, use `rustup update stable` to update the toolchain.

Use [native GPU setup](linux-gpu.md) to verify an installed local model and open the dashboard in one command. This mode runs a synthetic inference check.

## Ubuntu build tools

For the [Linux analyst guide](getting-started.md#from-live-quotes-to-a-research-card), install the following packages if missing.

```bash
sudo apt-get update
sudo apt-get install -y git curl build-essential cmake ca-certificates
```

Install [stable Rust with rustup](https://rustup.rs/) if needed, then open a new terminal. Check `rustc --version` for 1.94.1 or later and `cargo --version` for Cargo. Run the installer as your regular user. If you already have a [prebuilt package](ec2-developer.md#first-login-on-a-fresh-host), skip the build tools.

## Public quotes without setup

On a host with a connected OpenShell gateway, run `./install.sh --check --preview` to check prerequisites and `./install.sh --preview` to fetch public quotes and serve the dashboard. A current release build in the checkout skips the build tools. This path skips the wizard, profile creation, command link, OpenClaw and AWS checks. It saves public snapshots under the configured data directory. See [EC2 developer access](ec2-developer.md) for the SSH tunnel and host requirements.

## Replay with the bundled data

From the checkout, check prerequisites and run an offline study.

```bash
./install.sh --check --replay
./edgeforager backtest --idea config/ideas/small-gap.json \
  --holdout-from 2026-12-05T00:45:00Z --as-of 2026-12-05T00:47:00Z
```

The check does not install anything. The first launch builds the release binary under `target/release` and needs network access for any crates missing from the Cargo cache. Later launches reuse the binary until sources change. A built checkout can replay offline without a model. Use repeated `--idea` arguments with `--engine parallel` for native parallel replay.

Run `./install.sh --replay` to build and install `~/.local/bin/edgeforager` without creating a profile. Existing commands and symlinks are preserved. If the command already points to an older checkout, use `./edgeforager` here. You can also invoke `target/release/edgeforager` directly. Keep the checkout with its configuration and policies available at runtime.

## Live installation

Install OpenClaw and OpenShell, start the OpenShell gateway and select a local model or a local inference endpoint. Run `./install.sh --check` to verify the tools and gateway, then `./install.sh --analyst` to build and set up a new profile. Review availability with `./edgeforager models list`. The installer does not fetch weights or start inference. Hosted installation checks AWS identity with STS.

For Bedrock, use `./install.sh --bedrock` with AWS CLI v2 supporting `aws configure export-credentials`. This selects GPT-OSS 20B only for new profiles. Use [`./install.sh --ergo --preview`](getting-started.md#first-look-with-amazon-ergo) for Amazon Ergo 1.0 and a public snapshot on the dashboard. Ergo can route globally. An AWS identity failure blocks `--check` but still allows preview. Every hosted scan needs explicit `--bedrock-region`. Hosted inference sends prompts and tool results, including private context, to AWS and may incur charges.

## Keep an existing installation separate

Set `EDGEFORAGER_HOME` to a new absolute directory before setup to evaluate this checkout with independent settings. The default directory is `~/.edgeforager/`. The installer leaves existing profiles in place. Review the saved public request plan with `./edgeforager collect --dry-run` before starting live work.

The optional user units under `deploy/systemd` invoke `~/.local/bin/edgeforager`. Confirm which checkout that link selects before installing any units. The scan timer starts a fresh one-cycle watch every five minutes using the saved markets. Use a persistent `./edgeforager watch` process instead if you need different market and news intervals. The swarm timer checks for spare resources and fresh successful crypto scans. Installation does not activate either service.

## Check correctness and measure offline replay

```bash
cargo test --locked --all-targets
cargo build --release --locked
cargo run --release --locked --example replay_benchmark
```

The optional benchmark runs the same batch of two ideas in serial and parallel using the release binary and an isolated temporary profile. It discards a warm-up pair, compares the JSON reports and prints median wall times for seven pairs. Measurements include CLI startup and exclude live feeds and model inference.
