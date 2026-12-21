# Run EdgeForager on Amazon Web Services

Launch a temporary Ubuntu workspace in **Ireland (eu-west-1)**, see a live NVDA quote, then optionally ask Amazon Ergo to review it. The dashboard stays on loopback. The developer needs no sudo, personal keys on the instance or IAM editing permissions.

| Where you are starting | What to do |
| --- | --- |
| Your team gave you a launcher name and a developer role | [Start a trial](#start-a-trial) |
| Your team needs to provide a launcher | [Deploy the stack once per developer](#platform-owner-setup) |
| You have an existing Linux login or only want public quotes | [Use the existing host](ec2-developer.md) |

**Costs and data.** Starting a trial incurs EC2, storage, public IPv4 and possible network charges. The default shutdown timer is 60 minutes. [Terminate explicitly](#finish-the-trial) when done. Bedrock requests are separately billable. [Amazon Ergo's global profile](https://docs.aws.amazon.com/bedrock/latest/userguide/model-card-amazon-ergo-1-0.html) can process data outside Ireland. Use only data your team approves for global processing.

## Start a trial

1. From a trusted **EdgeForager CI** run for the commit you plan to use, [download the artifact](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/download-workflow-artifacts) named `EdgeForager-Ubuntu-x86_64`. Extract the outer ZIP. Keep the `.tar.gz` and its `.sha256` file together. If the artifact has expired, a maintainer can [build it from source](ec2-developer.md#build-a-package-for-your-team).
2. On your laptop, open the same revision of the repository. You need Bash, OpenSSH, OpenSSL, jq, sha256sum or shasum, [AWS CLI v2](https://docs.aws.amazon.com/cli/latest/userguide/getting-started-install.html) and the [Session Manager plugin](https://docs.aws.amazon.com/systems-manager/latest/userguide/session-manager-working-with-install-plugin.html). The Ubuntu binary runs on EC2.
3. From the repository root, use your assigned AWS profile. If your team uses IAM Identity Center, run `aws sso login --profile "$AWS_PROFILE"` after setting the profile. Verify the account and role before launching.

```bash
export AWS_PROFILE=my-developer-profile
aws sts get-caller-identity
session-manager-plugin --version
```

Replace `YOUR_LAUNCHER` with the **Launcher** output supplied by the platform owner. Adjust the archive path to the directory where you extracted the ZIP.

```bash
./deploy/ec2/trial.sh start YOUR_LAUNCHER "$HOME/Downloads/EdgeForager-Ubuntu-x86_64.tar.gz"
```

Keep this terminal open and visit [Findings](http://127.0.0.1:18895/). Look for a timestamped **NVDA** quote. **Refresh quotes** requests another public snapshot. Market providers see the instruments, topics, IP address and timing. Startup creates a separate paper profile without sending prompts or alerts.

The client verifies the archive checksum, requests one instance, waits for SSH, uploads the package and starts OpenShell in the developer's home directory. The template supplies KVM access and AWS CLI v2. OpenClaw runs inside the analyst sandbox. The first image pull can take a few minutes.

## Try Amazon Ergo

Open a second local terminal in the checkout and set the same `AWS_PROFILE`. Run the synthetic streaming probe only if you approve a small billable request.

```bash
./deploy/ec2/trial.sh probe
```

Look for `"tool_call_verified": true`. A live scan sends the selected data, prompts, tool results and any saved private context to AWS. To run it once, use

```bash
./deploy/ec2/trial.sh scan
```

Check **Findings** and the returned JSON. Expect `card.runtime.model_alias` to be `global.amazon.ergo-1.0`, `card.runtime.fallback_used` to be false and `card.sandbox_checks_matched` to be true. A **REJECT** verdict means the research found insufficient reason to proceed. EdgeForager places no trades.

The dashboard's copied `./edgeforager` commands run **on the instance**. Use `./deploy/ec2/trial.sh shell`, then `cd ~/edgeforager` to run them.

## Test your phone

| Goal | Command on your laptop | What happens |
| --- | --- | --- |
| Check an existing local Telegram connection | `./deploy/ec2/trial.sh phone-test` | Checks for a verified live Ergo card on EC2, then sends one fixed test message through your local EdgeForager owner chat. Confirm receipt on your phone. |
| Deliver alerts directly from EC2 | `./deploy/ec2/trial.sh pair` | Pairs a separate Telegram bot on the temporary host. Run research after pairing to generate eligible alerts. |

**Existing chat.** The local option requires a working EdgeForager CLI and paired owner in this checkout's environment. Only the verification result crosses the tunnel during this check. The bot token, chat ID and card contents stay on their respective hosts. The command allows one send attempt per trial. EC2 alert settings remain unchanged.

**New bot.** Follow the [dedicated bot instructions](../README.md#pair-a-dedicated-bot). Disable group invitations, enter the new token only at the hidden terminal prompt, scan the private QR code, tap **Start** and enter the verification code on the host. The host stores the dedicated token. Never reuse the main OpenClaw token. After pairing, you can run `./edgeforager alerts test` from the remote checkout to send a real test alert. Termination removes the trial disk and pairing. Revoke the test token through BotFather when finished.

## Finish the trial

**Ctrl+C closes the tunnel. The instance can keep running.** Save any findings you need before termination, which deletes the encrypted root volume and all trial profiles. Run from your laptop with the same profile.

```bash
./deploy/ec2/trial.sh terminate
```

Expect `shutting-down` or `terminated`. The scheduled shutdown runs inside the guest. Check `shutdown --show` from the remote shell. Ask the platform owner to verify termination after a boot failure, reboot or lost client state.

## Troubleshooting

| Symptom | Next step |
| --- | --- |
| Launcher access denied | Compare `aws sts get-caller-identity` with the intended developer role. Ask for the **Launcher** function name and **DeveloperPolicy** assignment from the same stack. |
| SSH still waiting | Allow time for the SSM agent to register. Check the Session Manager plugin, subnet egress, EC2 Instance Connect and the host's SSM role. Keep port 22 closed to the internet. |
| Transfer interrupted | Repeat the same start command. The laptop stores a request ID, SSH key and instance ID in `~/.local/state/edgeforager/ec2`. Keep that directory private. The client trusts the first host key over the authenticated tunnel and pins it for the trial. |
| Tunnel dropped or port busy | Use `./deploy/ec2/trial.sh dashboard` to reconnect. For another port, set `export EDGEFORAGER_PORT=18943` before starting or reconnecting and open [that port](http://127.0.0.1:18943/). |
| Bedrock returns 403 or 429 | Check the instance role, organization restrictions on global inference and model quotas. Public quotes remain usable without inference. |
| No phone alert | Check which machine owns the bot. The local test requires a live card with matching checks and no model fallback. For a dedicated EC2 bot, check **Settings → Alerts** on the trial dashboard. |

## Platform owner setup

Use **one dedicated stack and role per trusted developer**. Everyone with the same developer policy can connect to and terminate that stack's tagged instances. Each person with a shell on the host can use the instance role. Use normal quotas and budget controls. Distinct request IDs can launch multiple instances.

### 1. Select a subnet and Ubuntu image

Use an approved provisioning identity with CloudFormation, EC2, Lambda and IAM provisioning permissions. Choose a subnet in eu-west-1 with internet egress and capacity for `m8i.2xlarge` with [nested virtualization](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/amazon-ec2-nested-virtualization.html). The template requests a public IPv4 address for egress and a 50 GiB encrypted gp3 volume. It creates a security group with zero inbound rules. Outbound access is needed for AWS APIs, AWS CLI downloads, GitHub releases, Docker Hub, GHCR, public feeds and optionally Telegram.

Use an approved Canonical Ubuntu 24.04 amd64 image with the SSM agent and EC2 Instance Connect. To list recent candidates, run

```bash
export AWS_PROFILE=my-platform-profile AWS_REGION=eu-west-1
aws sts get-caller-identity
aws ec2 describe-images --owners 099720109477 \
  --filters 'Name=name,Values=ubuntu/images/hvm-ssd-gp3/ubuntu-noble-24.04-amd64-server-*' \
            'Name=state,Values=available' \
  --query 'reverse(sort_by(Images,&CreationDate))[:5].[ImageId,Name,CreationDate]' --output table
```

### 2. Deploy and grant access

Review [launch.yaml](../deploy/ec2/launch.yaml). Replace the subnet, image and developer role name below. Use an existing, dedicated role with an organization-approved trust policy. The deployment script validates image ownership, finds the subnet's VPC and deploys with `CAPABILITY_IAM`.

```bash
stack=EdgeForager-Developer
role=YOUR_DEDICATED_ROLE_NAME
./deploy/ec2/deploy-stack.sh "$stack" YOUR_SUBNET_ID YOUR_UBUNTU_AMI
```

The stack creates a launch template, network group, instance profile and roles, a Lambda launcher and an unattached managed policy. The developer invokes a fixed launch configuration. Only the launcher needs to pass the EC2 role. The developer policy grants [temporary SSH key upload](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/ec2-instance-connect-configure-IAM-role.html) as `developer`, [SSH over Session Manager](https://docs.aws.amazon.com/systems-manager/latest/userguide/session-manager-getting-started-enable-ssh-connections.html) and termination within the stack. The instance role covers the SSM agent and [Ergo invocation](https://docs.aws.amazon.com/bedrock/latest/userguide/global-cross-region-inference.html).

For a directly managed IAM role, [attach the policy](https://docs.aws.amazon.com/cli/latest/reference/iam/attach-role-policy.html) after reviewing the role's other permissions. For centrally managed access, use your organization's assignment process.

```bash
policy=$(aws cloudformation describe-stacks --stack-name "$stack" \
  --query 'Stacks[0].Outputs[?OutputKey==`DeveloperPolicy`].OutputValue | [0]' --output text)
aws iam attach-role-policy --role-name "$role" --policy-arn "$policy"
aws cloudformation describe-stacks --stack-name "$stack" \
  --query 'Stacks[0].Outputs[?OutputKey==`Launcher`].OutputValue | [0]' --output text
```

Give the developer the **Launcher** function name, developer sign-in instructions and the trusted package revision. A launch template ID alone cannot be passed to `trial.sh start`.

### 3. Retire the stack

Instances created by the launcher are outside CloudFormation. Verify that all trials are terminated before deleting the stack. In the same provisioning shell, inspect the following list and reconcile any remaining hosts with their owners.

```bash
stack_id=$(aws cloudformation describe-stacks --stack-name "$stack" --query 'Stacks[0].StackId' --output text)
aws ec2 describe-instances --filters "Name=tag:EdgeForagerStack,Values=$stack_id" \
  --query 'Reservations[].Instances[].[InstanceId,State.Name]' --output table
```

Remove the developer assignment through the original access system. For the directly attached role above, retire the resources with

```bash
aws iam detach-role-policy --role-name "$role" --policy-arn "$policy"
aws cloudformation delete-stack --stack-name "$stack"
aws cloudformation wait stack-delete-complete --stack-name "$stack"
```
