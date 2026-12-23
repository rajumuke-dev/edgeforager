# Testing model choice and background research

Can someone use their preferred model, change their mind, and leave research running with confidence? Test the whole journey. EdgeForager owns the settings, tool permissions, calculations and alert rules. OpenClaw runs the analyst. The model can change its answer without changing those controls.

[Installation](getting-started.md) · [Model setup](private-model.md) · [Research controls](getting-started.md#research-controls) · [Report a session](#record-a-session)

## Recruit by setup

For a first pilot, invite **18 people**, six who normally use each of Linux, Windows and macOS. In each group include two first-time users, two people who already run local models and two who normally use a hosted provider. Ask which model and provider they would choose before showing the available options. Record an unavailable first choice even if they finish with a substitute.

Give each participant the installation guide and the three tasks below. Observe the first attempt without coaching. Record where they get stuck, time to first verified card, time to switch and every step that needs help. Then offer the reproduction steps. Invite a second session the next day to check unattended work. The pilot measures usability. Report actual test counts separately.

## Task 1. Install and run a live check

Use the [native installer](desktop.md) on Linux, Windows and macOS. Include both GPU and CPU-only systems, fresh accounts and existing OpenClaw users. Record OS version, architecture, detected hardware, model server and OpenClaw version. Keep VM and native results separate.

1. Install without OpenClaw. Verify no model prompt, profile or process appears. Run Setup separately, connect OpenClaw, choose a model and explain where a public ticker will go. Cancel before the first call and verify no selection was saved.
2. Repeat with consent. Confirm a timestamped quote and an answer from the selected model. Check the observation time separately from retrieval time. Disconnect the model and confirm a visible failure without a substitute.
3. Try another available provider with `live --model provider/model`. Verify the saved choice on the next run. Use `live --setup` to change it permanently. Check that the original OpenClaw default and any private analyst configuration survive.
4. Try missing OpenClaw, missing authentication, an unavailable local server and a machine with a GPU but no local models. Verify that setup explains how to proceed. Check that hosted runs require explicit consent.

## Task 2. Compare model routes

For the native path compare two OpenClaw routes on the same ticker. Record changes in price and observation time between requests. For a controlled comparison of the **Linux OpenShell analyst**, use the same historical snapshot in a disposable profile with local notifications. The following steps apply only to that workflow.

Prepare [OpenClaw and OpenShell](getting-started.md#prepare-for-analyst-scans). Use synthetic data, local notifications and a fresh directory. Run the following in Bash on the Linux host. Use the same directory in every terminal. Replace the example with an available local chat model.

```bash
EDGEFORAGER_HOME="$(mktemp -d)" || exit 1
export EDGEFORAGER_HOME
./edgeforager models list
./edgeforager setup --non-interactive --markets crypto --size-weth 0.07 \
  --model inkling-2-mini --no-decision-model
./edgeforager collect --dry-run
./edgeforager run --asset-class crypto --block 66205625
```

Check the saved card locally. Match `runtime.model_id`, `backend` and `model_alias` to the selection and confirm `fallback_used` is false. Check the actual tool result, snapshot citation, `sandbox_checks_matched` and validator outcome. A valid `REJECT` can pass. Record a failed tool call or invalid citation separately from the analyst's opinion.

### Try another model and switch back

Ask the participant to try B once, keep A as the default, then save B and switch back to A. Before each run, ask which provider will see the data and whether it could cost money. Compare the answer with the actual route.

**Proposed model picker.** Let people choose a provider, choose or enter a model ID, then test a synthetic tool call before saving. Show the destination, required capabilities and any missing access. Offer **Try once**, **Make default** and **Revert**. Show the model actually running alongside any pending change. Adding a provider should only require adapting authentication, request format, streaming and tool results. Keep scheduling, evidence checks and alerts shared across providers.

| Pair to exercise across the pilot | What it tests |
|---|---|
| Two installed GGUF chat models | Switching weights and releasing the managed process |
| Managed model and [operator endpoint](private-model.md#set-up-an-operator-endpoint) | Alias discovery, streaming tool calls and leaving the operator's server running |
| Local model and [Amazon Bedrock](getting-started.md#amazon-bedrock) | Explicit hosted consent, region selection and return to local inference |
| Two Bedrock model IDs | Changing models within one provider |
| Other providers configured in OpenClaw | Exercise the native live route and record any unsupported capabilities separately from the sandbox workflow |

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

For native setup, follow the private link, close the terminal and check `live status`. Verify a later **Fetched** timestamp after five minutes with no additional inference. Try `live start` twice and check that both links match. Bookmark the full URL. Use `live stop` and verify the dashboard stops responding. Restart and check that the same bookmark opens the dashboard. Keep links out of reports.

On each desktop OS, check that a new install starts with automatic startup off. Enable it in Setup, restart and sign in. Use `live status` to verify one dashboard, the original bookmarked URL and no inference. Repeat setup and press Return to keep the setting. Disable it with `live autostart off`, stop the dashboard and sign in again. Verify it stays stopped and `live start` still opens the saved profile.

For the full Linux dashboard use an awake test host, one enabled synthetic mandate, a working local model and approved public feeds. Check that the next two scans are due during the test. Keep external notifications off. Record a baseline timestamp in **Activity** before each trial.

| Trial | Evidence to look for |
|---|---|
| Start from **Findings**, close just the browser, then reopen | Two new completed checks with distinct capture times. A badge or open process alone is insufficient |
| Pause, resume, stop during a scan, then restart | Pause allows active work to finish. Stop cancels at a safe point. No new scheduled work starts on hold. Restart produces one watcher and keeps the history |
| Close the terminal or disconnect SSH, then reconnect | Check for work timestamped during the gap. Test the interactive watcher and scheduled service separately |
| Lose the model or gateway, then restore it | A visible failure, no provider change, and a later successful check without duplicate delivery. Use a dedicated test instance |
| Sleep and wake the host, sign out, then reboot in separate trials | Record the last and next successful check for each transition, including whether login was required. Check for gaps and duplicate runs. An asleep or powered-off host cannot scan |

**Linux unattended trial.** Use a disposable Linux account with a synthetic **default** profile at `~/.edgeforager`. The bundled [systemd user timer](operations.md#linux-timers) targets this profile. It does not use the temporary directory above. Verify the CLI link, gateway and local model first. End any interactive watcher before enabling the timer. The [service](../deploy/systemd/edgeforager-scan.service) runs `watch --until-idle` and can exit between wakes. It supplies no Bedrock region. Keep the dashboard private and reopen its SSH tunnel when reconnecting.

Check `systemctl --user list-timers edgeforager-scan.timer` alongside **Activity** and the local `state/audit/mandate_runs.jsonl`. Logout and reboot depend on the user manager and gateway being available. Record whether the host was configured to keep user services running after logout. To finish, pause research, let active work finish, then run `systemctl --user disable --now edgeforager-scan.timer`. Confirm no further scan starts after the next due time.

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
