# Run EdgeForager with EC2 developer access

[Launch a new instance with Bedrock](ec2-launch.md) if your platform team has provided a trial launcher. The instructions below cover an existing host.

**On a fresh Ubuntu 24.04 x86_64 instance, use the prebuilt package and run `./install.sh --developer`.** The developer needs a regular SSH login, a writable home and access to KVM. No sudo, compiler, AWS CLI, IAM changes, OpenClaw, GPU or model are needed for quotes. Connecting may still require your organization's sign-in.

## First login on a fresh host

Get the [Ubuntu archive and checksum](#build-a-package-for-your-team) for your approved revision.

**Host owner, once per dedicated instance.** Enable [nested virtualization](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/amazon-ec2-nested-virtualization.html) on a supported instance and include the Linux login in the `kvm` group before its first session. For an existing login the owner can run `sudo usermod -aG kvm developer` with the actual username. Allow outbound HTTPS for the [pinned OpenShell package](../deploy/ec2/developer.sh), sandbox images and public market feeds. The dashboard needs no inbound rule. Use an approved private tunnel.

**Developer.** From the directory on your laptop containing the Ubuntu archive and checksum, run the following with your SSH alias. Use an empty destination. The first command checks that the archive matches the supplied checksum. On macOS, replace `sha256sum` with `shasum -a 256`.

```bash
sha256sum -c EdgeForager-Ubuntu-x86_64.tar.gz.sha256 &&
ssh YOUR_EC2_ALIAS 'test ! -e ~/edgeforager && tar -xzf - -C "$HOME"' < EdgeForager-Ubuntu-x86_64.tar.gz
```

```bash
ssh -t -o ExitOnForwardFailure=yes -L 127.0.0.1:18895:127.0.0.1:18895 \
  YOUR_EC2_ALIAS 'cd ~/edgeforager && ./install.sh --developer'
```

Open [Findings](http://127.0.0.1:18895/). On a fresh host the installer checks KVM access for your shell and systemd session, verifies the OpenShell download, extracts it under `~/.local/opt` and starts a loopback gateway as your user. It reuses a connected gateway. It leaves a disconnected installation in place for you to reconnect. The first preview starts automatically. Repeat the same SSH command after signing back in. Ctrl+C stops the dashboard. Run `systemctl --user stop openshell-gateway` to stop your dedicated gateway when idle.

If you only have the source archive, see [build prerequisites](rust-install.md). If your host already has a current build and gateway, [skip installation](#open-the-dashboard).

## What can I do with my access?

| Access you have | What you can do |
| --- | --- |
| EC2 console access only | Check for an approved way to connect. Ask for a login and port forwarding if needed. Even [AmazonEC2FullAccess](https://docs.aws.amazon.com/aws-managed-policy/latest/reference/AmazonEC2FullAccess.html) alone doesn't grant Bedrock invocation or IAM role passing. |
| Shell and a current build, without a gateway | [Replay recorded quotes](getting-started.md#first-replay) using the backtest command. Skip the Rust prerequisite check if the build is current. |
| Shell, build and connected OpenShell gateway | Fetch live quotes, choose public feeds, refresh and inspect results. No AWS API permissions are required by the preview. |
| Plus OpenClaw and an installed local model or endpoint | [Run local research](getting-started.md#local-inference) without Bedrock. |
| Plus OpenClaw, AWS CLI v2 and approved Bedrock access | [Run Amazon Ergo](#add-amazon-ergo) without creating or attaching a role yourself. No local model is needed. |

## Open the dashboard

From your laptop, replace `YOUR_EC2_ALIAS` with your SSH alias and adjust the checkout path if needed. This works with an existing SSH connection configuration, including SSH over Systems Manager.

```bash
ssh -t -o ExitOnForwardFailure=yes -L 127.0.0.1:18895:127.0.0.1:18895 \
  YOUR_EC2_ALIAS 'cd ~/edgeforager && ./install.sh --preview'
```

Keep the terminal open and visit [Findings on your laptop](http://127.0.0.1:18895/). Keep port 18895 private. If it is busy, use `--preview=18918` and change both tunnel ports and the browser URL to 18918.

1. Look for **Latest public snapshot** and the quote time. The first sandbox image download can take a few minutes.
2. Select **Choose data feeds**, review the public requests and save any changes. Return to **Findings → Refresh quotes**. Each refresh fetches once. Providers see symbols, topics, IP address and timing.
3. Stop with Ctrl+C. Saved snapshots remain under `~/.edgeforager` by default. EC2, storage and network charges can continue.

The preview uses your saved feeds or the defaults. For an isolated trial, set `export EDGEFORAGER_HOME="$HOME/.edgeforager-demo"` in each instance terminal before running commands. To check what will be requested first, run `./edgeforager collect --dry-run`.

## If the host isn't ready

Run `./install.sh --check --preview` on the instance. This checks local prerequisites and the gateway without fetching market data. A successful check still needs outbound access for images and data.

| Symptom | Next step |
| --- | --- |
| Missing Cargo or compiler | The source archive needs a [first build](rust-install.md). A host owner can run `./install.sh --replay` in the checkout as the intended user to build without a wizard. |
| Gateway disconnected | Check `openshell status` as the app user. If already configured, start it with `systemctl --user start openshell-gateway`. |
| Missing `/dev/kvm` | Ask for a supported host with nested virtualization. Use the recorded backtest below while waiting. |
| KVM permission denied | Have the host owner check your `kvm` membership. Compare `id` with `systemd-run --user --wait --pipe id`. Both must show `kvm`. |
| Only the shell shows `kvm` | Close all SSH sessions and persistent tunnels and reconnect. If the service still has stale groups, ask the host owner to refresh the user session. On a dedicated test login with no other work running, `systemctl --user exit` stops **all** your user services. Sign out and reconnect afterward. |
| Collection failed | Check the terminal and **Activity** for the failed request. Verify outbound access to the required image registry and feed, then select **Retry collection**. |

**Try a recorded example immediately** with the prebuilt package even without KVM. Expect one signal, one observation and zero positive outcomes under `strategy`.

```bash
./edgeforager backtest --idea config/ideas/small-gap.json \
  --holdout-from 2026-12-05T00:45:00Z --as-of 2026-12-05T00:47:00Z
```

**Request for the platform team**

> Please provide a dedicated Linux login with private SSH port forwarding, a writable home, Ubuntu 24.04 x86_64, nested virtualization and kvm group membership before my first login. Allow outbound access to GitHub releases, sandbox images and public feeds. I only need public quotes to get started. Please keep the dashboard port private.

## Add Amazon Ergo

Use a dedicated, trusted instance. Processes with access to [instance role credentials](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/iam-roles-for-amazon-ec2.html) can use that role's permissions. Use an [existing instance role](https://docs.aws.amazon.com/cli/latest/userguide/cli-configure-metadata.html) when available. If your team instead approves a named SSO profile on this host, set `export AWS_PROFILE=YOUR_PROFILE` and run `aws sso login --profile "$AWS_PROFILE"` on the instance. Keep long-lived keys off the host.

In a second instance terminal, use the same checkout and data directory. Check the active identity with `aws sts get-caller-identity`. This verifies sign-in only. `./edgeforager models list` lists integrations. Only a successful probe verifies model access.

**Only proceed with approval for charges and global routing.** [Amazon Ergo 1.0](https://docs.aws.amazon.com/bedrock/latest/userguide/model-card-amazon-ergo-1-0.html) can process data worldwide, even when invoked from Ireland. Use your approved source region. The probe sends a synthetic tool request and can run before profile creation.

```bash
./edgeforager models probe bedrock-ergo --bedrock-region eu-west-1
```

After a successful probe, expand **Add research and phone alerts** in Findings or create a fresh profile in the terminal. Skip this setup command if you already have a profile.

```bash
./edgeforager setup --non-interactive --model bedrock-ergo --no-decision-model
```

A live scan is separately billable and sends prompts and tool results, potentially including private instructions, to AWS.

```bash
./edgeforager run --live --model bedrock-ergo --bedrock-region eu-west-1
```

If access is denied, keep using the public preview. Ask your platform team to check model availability, account restrictions and [global inference permissions](https://docs.aws.amazon.com/bedrock/latest/userguide/global-cross-region-inference.html). For Ireland, the [example policy](../deploy/ec2/ergo-invoke.json) grants only the two invocation actions for the Ergo profile and its required model resources. Replace both `ACCOUNT_ID` placeholders with the AWS account ID before review. The template grants no EC2, IAM or Systems Manager permissions. Attaching a new role requires separate EC2 permissions and [iam:PassRole](https://docs.aws.amazon.com/IAM/latest/UserGuide/id_roles_use_passrole.html). Using an already attached role needs neither of those permissions.

## Optional phone alerts

Once you have a profile, [pair a dedicated Telegram bot](telegram.md#pair-a-dedicated-bot) with `./edgeforager alerts pair --qr` in a private terminal. You need a bot token and confirmation on your phone. Keep the token and QR code private. Pairing uses outbound Telegram access and requires no public dashboard port. Pairing configures delivery. Run research to produce alerts.


## Build a package for your team

[Download the CI artifact](ec2-launch.md#start-a-trial) for a trusted revision or run the following from a clean checkout on Ubuntu 24.04 x86_64 with [Rust and the build tools](rust-install.md).

```bash
./deploy/ec2/package.sh
```

Distribute both files in `target/ec2/` through your approved channel. The archive includes the tracked checkout and the compiled CLI. The developer installer downloads OpenShell separately at first launch.
