# Testing model choice and background research

Can someone use their preferred model, change their mind, and leave research running with confidence? Test the whole journey. EdgeForager owns the settings, tool permissions, calculations and alert rules. OpenClaw runs the analyst. The model can change its answer without changing those controls.

[Installation](getting-started.md) · [Model setup](private-model.md) · [Research controls](getting-started.md#research-controls) · [Report a session](#record-a-session)

## Recruit by setup

For a first pilot, invite **18 people**, six who normally use each of Linux, Windows and macOS. In each group include two first-time users, two people who already run local models and two who normally use a hosted provider. Ask which model and provider they would choose before showing the available options. Record an unavailable first choice even if they finish with a substitute.

Give each participant the installation guide and the three tasks below. Observe the first attempt without coaching. Record where they get stuck, time to first verified card, time to switch and every step that needs help. Then offer the reproduction steps. Invite a second session the next day to check unattended work. The pilot measures usability. Report actual test counts separately.

| Environment | What to try today | What counts as evidence |
|---|---|---|
| Linux, x86-64 and ARM64 | Clean install, offline replay, analyst, background schedule | Record each architecture and GPU or CPU setup separately |
| Windows and macOS | [Native offline CLI](desktop.md) and a private connection to a Linux host | Record the desktop OS and architecture, browser and Linux host separately. Test a fresh package, model selection via SSH, disconnect and reconnect |
| Linux VM or WSL | Check replay and sandbox prerequisites in the guest | Identify the guest and hypervisor. A Linux guest does not establish native desktop support |
| Native Windows and macOS live hosting | Future porting targets | Mark native live hosting unavailable today. A remote dashboard proves client access only |

For native live hosting, start with the desktop replay checks. Then verify private file permissions, resource checks, process cancellation, guest execution and background scheduling on the actual OS. The current host uses [Unix permissions](../rust/analyst/model.rs), [Linux process paths](../rust/main.rs) and [Linux resource counters](../rust/analyst/resources.rs). A native host also needs a Linux-compatible worker for the sandbox. Track replay, analysis and unattended operation separately.

## Task 1. Get a result you can check

Ask the participant to replay the bundled quote, then find out whether an analyst would flag it. Can they explain which parts needed a model and where the question went?

1. Follow [First replay on Linux](getting-started.md#first-replay) or the [desktop check](desktop.md#first-offline-check). Expect one signal, one observation and zero positive outcomes. This checks the host calculation only.
2. Prepare [OpenClaw and OpenShell](getting-started.md#prepare-for-analyst-scans). Use synthetic data, local notifications and a fresh directory. Run the following in Bash on the Linux host. Use the same directory in every terminal. Replace the example with an available local chat model.

```bash
EDGEFORAGER_HOME="$(mktemp -d)" || exit 1
export EDGEFORAGER_HOME
./edgeforager models list
./edgeforager setup --non-interactive --markets crypto --size-weth 0.07 \
  --model inkling-2-mini --no-decision-model
./edgeforager collect --dry-run
./edgeforager run --asset-class crypto --block 66205625
```

3. Check the saved card locally. Match `runtime.model_id`, `backend` and `model_alias` to the selection and confirm `fallback_used` is false. Check the actual tool result, snapshot citation, `sandbox_checks_matched` and validator outcome. A valid `REJECT` can pass. Record a failed tool call or invalid citation separately from the analyst's opinion.

## Task 2. Try another model and switch back

Ask the participant to try B once, keep A as the default, then save B and switch back to A. Before each run, ask which provider will see the data and whether it could cost money. Compare the answer with the actual route.

**Proposed model picker.** Let people choose a provider, choose or enter a model ID, then test a synthetic tool call before saving. Show the destination, required capabilities and any missing access. Offer **Try once**, **Make default** and **Revert**. Show the model actually running alongside any pending change. Adding a provider should only require adapting authentication, request format, streaming and tool results. Keep scheduling, evidence checks and alerts shared across providers.

| Pair to exercise across the pilot | What it tests |
|---|---|
| Two installed GGUF chat models | Switching weights and releasing the managed process |
| Managed model and [operator endpoint](private-model.md#set-up-an-operator-endpoint) | Alias discovery, streaming tool calls and leaving the operator's server running |
| Local model and [Amazon Bedrock](getting-started.md#amazon-bedrock) | Explicit hosted consent, region selection and return to local inference |
| Two Bedrock model IDs | Changing models within one provider |
| Other requested providers, for example direct OpenAI, Anthropic or Google APIs | Record unmet demand by provider and model. Repeat this protocol when an adapter exists |

An OpenAI-compatible loopback interface describes a protocol. It does not establish support for OpenAI or other hosted services. Check whether the operator forwards requests. **Bedrock sends prompts and tool results to AWS and may incur charges.** Only use a hosted model with permission and a spending limit. Use the linked synthetic probe first, then pass `--bedrock-region REGION` on each authorized hosted run or watch. Never put credentials in the test report.

For a local pair, set `A` and `B` to the two configured IDs. Use the fresh profile before starting a watcher. A running watcher keeps its original selection until restarted.

```bash
A=inkling-2-mini
B=fund-local
./edgeforager run --asset-class crypto --block 66205625 --model "$B"
./edgeforager config show
./edgeforager models use "$B"
./edgeforager run --asset-class crypto --block 66205625
./edgeforager models use "$A"
./edgeforager run --asset-class crypto --block 66205625
```

Expect cards from B, B and A. The first `config show` must still say A. Reopen the CLI and check the saved choice, original history, public request plan, paper limits and alert settings. Compare the same archived inputs and host calculations. Allow different wording and objections.

For each new provider, test an unknown ID, unavailable model, missing credentials, rate limit, timeout, truncated stream and missing tool support using fixtures first. Look for an actionable error and a successful retry after correction. Check request destinations independently using test server counters or provider usage records. A card label alone cannot prove where data went. Block release of the affected route on silent fallback, unauthorized calls, leaked secrets or a bypassed validator.

## Task 3. Leave it running and come back

Ask the participant to arrange a check while away, explain what happens if they close the laptop, find the last successful check and turn research off. Record the steps, any administrator help and whether they can tell when research is scheduled, running, waiting, failed or stopped.

Use an awake test host, one enabled synthetic mandate, a working local model and approved public feeds. Check that the next two scans are due during the test. Keep external notifications off. Record a baseline timestamp in **Activity** before each trial.

| Trial | Evidence to look for |
|---|---|
| Start from **Findings**, close just the browser, then reopen | Two new completed checks with distinct capture times. A badge or open process alone is insufficient |
| Pause, resume, stop during a scan, then restart | Pause allows active work to finish. Stop cancels at a safe point. No new scheduled work starts on hold. Restart produces one watcher and keeps the history |
| Close the terminal or disconnect SSH, then reconnect | Check for work timestamped during the gap. Test the interactive watcher and scheduled service separately |
| Lose the model or gateway, then restore it | A visible failure, no provider change, and a later successful check without duplicate delivery. Use a dedicated test instance |
| Sleep and wake the host, sign out, then reboot in separate trials | Record the last and next successful check for each transition, including whether login was required. Check for gaps and duplicate runs. An asleep or powered-off host cannot scan |

**Linux unattended trial.** Use a disposable Linux account with a synthetic **default** profile at `~/.edgeforager`. The bundled [systemd user timer](operations.md#linux-timers) targets this profile. It does not use the temporary directory above. Verify the CLI link, gateway and local model first. End any interactive watcher before enabling the timer. The [service](../deploy/systemd/edgeforager-scan.service) runs `watch --until-idle` and can exit between wakes. It supplies no Bedrock region. Keep the dashboard private and reopen its SSH tunnel when reconnecting.

Check `systemctl --user list-timers edgeforager-scan.timer` alongside **Activity** and the local `state/audit/mandate_runs.jsonl`. Logout and reboot depend on the user manager and gateway being available. Record whether the host was configured to keep user services running after logout. To finish, pause research, let active work finish, then run `systemctl --user disable --now edgeforager-scan.timer`. Confirm no further scan starts after the next due time.

**Proposed experience across platforms.** Offer one opt-in **Run in background** setting with the profile, model, destination, schedule, last success, next check and a visible off switch. Explain separately what runs after closing the window, signing out and restarting. Default to off. Require separate consent and cost limits for unattended hosted calls. Evaluate a systemd user timer on Linux, Task Scheduler on Windows and a launchd agent on macOS. Test enable, status, failure recovery, disable and uninstall under an ordinary account. Verify that disabling survives reboot and removal leaves no scheduled job. For continuous coverage while a laptop sleeps, offer the always-on Linux host option.

## Record a session

Use an anonymous session ID. Copy one record per attempt, including blocked setups. Keep raw profiles, cards, logs, keys, account IDs and private paths out of shared reports.

```text
Session / date / build / OpenClaw and OpenShell versions
Experience / client OS and browser / host OS and architecture / native, VM or remote
Preferred provider and model / attempted A → B / actual backend and model / region if relevant
Task / unassisted, assisted, failed, blocked or untested / elapsed time / help needed
Expected vs observed / verified tool and validator outcome / unexpected calls or charges
Background method / transition / last, next and missed checks in UTC / duplicates / cleanup
Smallest synthetic reproduction / suggested improvement
```

Report first-attempt completions over attempts for each task and environment. Show blocked choices and untested combinations separately. Group requests by distinct people, so repeated attempts by one person do not outweigh other users. Prioritize missing providers and setup steps by how many people they blocked. Before calling a combination supported, reproduce it on a second independent setup and publish the tested scope. Treat loss of settings, duplicate delivery or work continuing after a confirmed stop as release blockers.
