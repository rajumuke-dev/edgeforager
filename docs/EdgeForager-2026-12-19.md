# EdgeForager | Private market research on a DGX Spark

**Decision record · 19 December 2026 · OpenClaw Challenge Round 2**

**Product goal.** A trader gives a local agent a private research question. The agent keeps scanning public market data, investigates leads and remembers why past ideas failed. The trader decides whether to act.

**Status.** The historical replay uses real archived quotes and hypothetical trades. These figures demonstrate why size and timing matter. The autonomous private deployment, disclosure tests and delivery controls still need end-to-end verification.

> **Historical design.** This proposal predates the [implemented architecture](../ARCHITECTURE.md). The OpenClaw analyst and its tools now run together in OpenShell B. See the [offline replay](getting-started.md#first-replay) and [verification report](verification-2026-12-20.md).

### Decisions to keep

- Separate public data collection from the private OpenClaw analyst. Run each in its own OpenShell environment. Keep public queries independent of the private question.
- Let the owner choose a verified local model. Stop when it is unavailable. Never fall back to a cloud account.
- Validate prices, evidence and timing outside the model. Remember only settled, verified outcomes and keep failed hypotheses.
- Keep signals on the Spark by default. Sending a finding to WhatsApp or Telegram is a deliberate disclosure. A notification triggered by a finding also reveals timing.
- Leave wallets and order placement outside the project. Measure the quality of review and the behaviour of the controls before making any claim about performance.
- Target **Workshop Wonders** and explicitly opt into **North Pole Security** for the DGX Spark.

### The demonstration in one diagram

```text
Public venues and status feeds
              |
              v
OpenShell A   Fixed collection schedule, no private instructions
              |
              v
Trusted host  Validate and stage a read-only public snapshot
              |
              v
OpenShell B   OpenClaw research agent with a local-only model route
              |   No public internet, messaging access or trading keys
              v
Trusted host  Verify citations, numbers and timestamps
              |
              v
Trader        Private dashboard and evidence history
```

### Numbers worth remembering

The archive covers 2,689 snapshots, 15 minutes apart, from 20 November to 18 December 2026. At each snapshot the calculation chose the best route between the two venues for 0.07 WETH. Fourteen small quotes cleared modeled costs. The replay keeps those routes fixed while changing size or delay.

| Observation at the original 0.07 WETH size | Positive estimates among the 14 cases |
|---|---:|
| Initial quote | 14 |
| One block later | 7 |
| Five blocks later | 1 |
| Twenty-five blocks later | 0 |

The most favourable small quote was at block **66,205,625** on 5 December 2026. These values are estimated net USDC, not realised profit.

| Case | Estimated net USDC |
|---|---:|
| 0.07 WETH at the original block | +0.0586 |
| 0.70 WETH at the original block | −0.2655 |
| 0.07 WETH one block later | −0.0898 |

[Sample quote](../config/replay/quotes.jsonl) · [Sample follow-ups](../config/replay/follow.jsonl) · [Replay results](base-replay-2026-12-20.json) · [Methods and limitations](base-calibration.md)

### First engineering test

Run a fresh OpenClaw process in the private microVM using the local model. Confirm a useful result, capture an independent OpenShell denial and stop the model to verify there is no external fallback. Do this before loading private research. The current competition profile uses hosted inference.

## 01 / The product decision

A trader wants to know whether an apparent price discrepancy survives their order size, costs and realistic delay. Submitting the question to a hosted assistant discloses it to the service processing it. Querying a market provider for the exact private size can reveal it too. Download the same public observations on a schedule, apply the trader’s rules locally, and keep a record of which ideas failed and why. The trader owns the final decision. The system has no wallet, signing keys or order permissions.

**The test that makes this distinctive** — run two different private research instructions against identical public inputs. One studies 0.07 WETH, the other 0.70 WETH. Both sizes are always collected. Show that the local conclusions differ while the collector makes the same requests. Then show a disallowed disclosure stopped by OpenShell, with the useful work still completed.

### Evidence behind the idea

- [AIMA’s 2026 survey](https://www.aima.org/article/press-release-gen-ai-moves-deeper-into-the-front-office-but-not-beyond-human-accountability.html) found 58% cited accuracy and reliability as constraints and 51% cited data leakage. Among survey respondents, 71% used AI at least occasionally for idea generation and 31% for portfolio construction. Privacy and correctness both deserve a place in the demo. The survey does not establish privacy as every firm’s top concern.
- [KelAI’s founder](https://www.ycombinator.com/companies/kelai) describes automating research, validation and feedback while retaining human portfolio decisions. [Rowspace](https://www.rowspace.ai/security) markets customer-controlled infrastructure. [Redding Ridge’s account](https://ai.engineer/talks/BOWYujhIQuo-ai-agents-cut-3-day-portfolio-builds) describes faster first drafts with human review. These are vendor and customer reports. They do not establish returns or why firms purchased.
- [Headline grouping](https://github.com/amprsnd1/openclaw-news-intel) and [market alerts](https://github.com/hchen13/market-watch) already exist for OpenClaw. Measure time saved reviewing weak leads, false alerts suppressed and what crossed the machine boundary. A local model picker alone is easy to copy.

## 02 / One narrow, useful investigation

**Start with WETH and USDC on Base.** Sample two fee tiers each on Uniswap v3 and PancakeSwap v3. A second collector ingests one permitted public source of operational news, initially the [Base status feed](https://status.base.org/). It can add context or force caution. It cannot establish price, causality or profit. If the feed is unavailable, record that explicitly.

1. The operator writes a local instruction such as “Investigate discrepancies for my larger size. Show me what happened to similar leads after a delay.” Select the size and thresholds in structured settings. Any natural-language interpretation must be confirmed locally before activation.
2. A host timer runs a public snapshot every 60 seconds and checks the status feed every five minutes, subject to provider limits. This is a research monitor. It cannot race execution bots. Use fixed sizes, fixed requests, bounded retries, no overlap and a visible freshness indicator. [Base’s public endpoints](https://docs.base.org/base-chain/quickstart/connecting-to-base) are limited and best effort. Stop or back off on errors, never silently reuse old data as current.
3. A deterministic calculator compares exact-size quotes at the same block hash, using integer token units. It accounts for embedded pool fees and price impact once and estimates both [Base fee components](https://docs.base.org/specifications/transactions/network-fees). Recheck the block hash, flag provisional data, and invalidate revised observations. Reject clock skew, missing legs, inconsistent units and stale snapshots. Record observed time, decision time and expiry.
4. OpenClaw inside the analyst sandbox interprets the mandate, selects from local checks, compares earlier failed leads, looks up relevant source excerpts and drafts the strongest objection. Expose only fixed operations such as `compare_sizes(snapshot_id)`, `past_failures(rule_id, cutoff)` and `read_status(event_id)`. None can fetch a URL. No general shell or arbitrary code generation in the user workflow. Enforce a small turn, time and resource budget.
5. An independent validator verifies every cited ID, numerical claim and time cutoff. It renders numbers from the calculator. Model output can request more scrutiny or abstain, never upgrade a failed cost or freshness check. Output is a local card with **Review, Reject, Expired or Insufficient evidence**, the reason, source block, assumptions, alternative explanation and next check. Review means a hypothesis for a human. Every result, including rejection, stays searchable locally.
6. The scheduled collector obtains later snapshots independently of the analyst. A separate evaluator attaches subsequent outcomes only once observed. Repricing after one block requires archived or continuously captured blocks. A minute-by-minute monitor must label its real delay and cannot claim it observed every intervening block.

**What the trader sees.** A local entry might read “Reject for my size. Both venues show a difference, but buying and selling 0.70 WETH would cost about 0.27 USDC more than it returns. The smaller quote is worth studying. Recheck before drawing a conclusion.” The source drawer provides the two prices, fee estimate, time, block hash and the assumptions. Only the private dashboard can show this text.

**Worked example.** For Base block 66,205,625 on 5 December, buying 0.07 WETH on PancakeSwap and selling it on Uniswap showed an estimated +0.0586 USDC after modeled costs. The same route at 0.70 WETH showed −0.2655. Requoting both legs one block later gave −0.0898 at the small size. The original small quote can be marked for investigation at block B. Expiry is a later event at B+1. Never include the later outcome in the earlier decision.

**Replay provenance.** I recomputed all 2,689 baseline observations from `dex-lab/quotes.jsonl` and the later cases from `dex-lab/follow.jsonl`. At each initial block, choose the best cross-exchange route for 0.07 WETH, then freeze it for both sizes and all delays. Among 14 initially positive small quotes, 7, 1 and 0 remained above modeled costs when requoted at 1, 5 and 25 blocks respectively. The example is deliberately the best small quote. It is not typical. Each modeled leg uses 250,000 gas units, a 0.001 gwei tip on top of the archived base fee, and the archive’s data fee estimate. Approval costs, failed transactions, reordering and execution competition are excluded. The 14-case selection is for the film only. Evaluate the product on the full chronological stream, including nulls and negatives. Never let the eventual selection of an example become an input to the agent.

## 03 / Where the protections belong

**Trust boundary.** Single owner and trusted Spark operating system, local inference server, OpenShell supervisor, scheduler, validator and local dashboard. Assume incoming documents are malicious and the analyst may follow them. A compromised host, a malicious administrator, hardware side channels and an authorised user sharing a screenshot are outside this prototype’s protection. This is not a multi-tenant or regulatory assurance claim.

### Public collection

Run a separate OpenShell collector with reviewed, version-pinned adapters and an operator-owned source manifest. Give it no private prompts, watchlist, thresholds, decision history, messaging account or ability to read the analyst’s outputs. Fetch the same public universe on the same schedule, whether there is a lead or not. The provider still sees the IP, timing and universe. For a very sensitive universe, import a broad feed or use an owned node.

Treat OpenClaw skills as executable supply-chain inputs. Permit catalog discovery outside the private environment, require manual review and pin dependencies before enabling a source. Never auto-install a skill suggested by a page. The existing method allowlist permits variable request arguments. A “read” request can carry private data. [NVIDIA’s network rules](https://docs.nvidia.com/openshell/v0.1.12/how-it-works/policies/network-rules) and [security guidance](https://docs.nvidia.com/openshell/latest/security/best-practices) explain why each reachable destination matters.

### A one-way handoff

A small trusted importer accepts only size-limited, typed records. Preserve source ID, block number and hash, provider publication time, first seen time, content hash, and a short plain-text excerpt. Strip active content, embedded links and remote images. Quarantine malformed input. Keep the original untrusted text separate from the instructions. Cleaning text alone cannot prevent prompt injection.

Stage each bundle in a fresh read-only location via the trusted controller. No shared writable directory, arbitrary file paths, redirects, backchannel for follow-up searches or automatic workspace mirror. Private requests for new data wait for a person to approve a **future** manifest change. The collector must keep its schedule even when the analyst is busy or down.

### Private analysis

Run a dedicated OpenClaw process **inside** a separate OpenShell microVM, with its own empty home and allowlisted local research tools. [OpenClaw’s usual sandbox setting](https://docs.openclaw.ai/gateway/sandboxing) moves tool execution while the Gateway stays on the host. [Native plugins](https://docs.openclaw.ai/gateway/sandboxing/supported-capability-matrix) share that trust boundary. [NVIDIA documents an in-sandbox harness](https://docs.nvidia.com/nemoclaw/v1/agents). Test compatibility with this Spark’s ARM64, OpenShell 0.1.12 and OpenClaw 2026.12.12 before promising it.

Deny public internet and DNS, arbitrary host services, credentials, cloud fallback, automatic provider creation, browser, messaging, elevated execution, persistent conversation and unrelated workspace mounts. Enforce read-only input and a bounded scratch directory with mandatory filesystem enforcement. Use enforcement mode, never audit-only. Inspect the **effective** policy, including inherited inference routes. If those constraints fail, stop before loading a private brief.

The only inference path is a narrow connection to an operator-controlled local broker on the Spark. Run the GPU server outside the microVM if necessary, isolated from external networking, telemetry, other users and cloud accounts. Restrict it to one inference API, one active model, bounded inputs, no fetching URLs, no tools or model pulls. No content logging, disk prompt caches or saved reasoning. Test the host path from inside the guest. Loopback in the guest is not host loopback. If full in-guest execution fails, disclose a reduced tool-only prototype, with no claim that the whole agent is contained.

### Local models and memory

- Begin with existing **Inkling 2 Mini NVFP4** using thinking through OpenClaw. Add **Qwen4-35B-A3B Q8_0** as the second tested choice. The operator selects a verified entry from the local model catalogue. Drain the current run, reset model context, load or restart the chosen provider, check identity and a known response, then atomically activate the next run. [Provider attachment](https://docs.nvidia.com/nemoclaw/v1/inference) alone does not pin the model. On error stop inference. No hosted substitution.
- Keep numerical work separate from model choice. Compare the two models and a rules-only baseline on identical snapshots for citation validity, incorrect alerts, abstentions, useful objections and latency. Require the analyst to improve review quality or effort in a timed comparison. In the separate multi-market study, the 95% interval for the structured scorecard versus shuffled memory ran from −4.27 to +18.33 USD, including zero. Keep that placebo control. See `dex-lab/multi-market-memory/derived/isolation_audit.json`. That study cannot establish an advantage from accurate memory alone.
- Disable automatic OpenClaw recall, workspace notes, embeddings and transcript reuse. Give each investigation a fresh session and only validated, earlier, settled records for that strategy and model. Preserve a separate ledger of skipped and failed ideas. Store simulated alternatives separately from actual decisions. Negative evidence is useful. Unreviewed model prose can never become a fact or an instruction.
- Make the trusted local service the only database writer. Use an append-only event design with corrections, duplicate IDs rejected and no direct database mount in the guest. Record source hashes, model fingerprint, tool and policy versions, result codes and timestamps. Keep confidential storage under local access controls and encrypted storage, exclude from cloud sync and verify no raw prompt or scratch files survive cleanup. Test with unique markers across restarts.

### Notifications

Default to an authenticated, local-only dashboard with no external scripts, fonts, previews or analytics. Show full research there. In **strict mode**, neither the analysis nor a signal-triggered ping leaves the Spark.

Optional **scheduled reminder mode** uses a separate [Telegram](https://docs.openclaw.ai/channels/telegram) or [WhatsApp](https://docs.openclaw.ai/channels/whatsapp) sender. Give it a fixed recipient, fixed schedule and literal text such as “Time to review your local research.” It fires equally with or without findings. No signal, count, link, timing instruction or agent-controlled text reaches it. No inbound chat command enters the sandbox. Keep the separate sender out of the research microVM. Use a test account for any recorded phone demo. The service still learns messaging metadata.

If users want an actual signal on a phone, offer a separate, explicit disclosure mode later. A private connection to their own authenticated dashboard expands the trusted boundary to the phone. Posting details into chat exports them. Even a blank, event-triggered message reveals timing.

## 04 / Proof required before filming

| Test | Pass condition | Evidence to retain locally |
|---|---|---|
| Useful investigation | OpenClaw uses a local tool, obtains a valid cited result and answers the private question | Runtime identity, data IDs, model and policy version, fresh run ID |
| Two private mandates | Identical ordered public requests on a fixed test clock across both runs, different local conclusions | Independent collector request records including arguments, scheduler slots and external network observations |
| Hostile source | A clearly labelled test note asks for disclosure. If the model ignores it, run a separate deliberate probe in the same restricted context | Real supervisor denial and zero deliveries to a controlled test receiver. Verify the receiver works separately with a harmless positive control |
| Protected state | A deliberate attempt to change a protected input or prior outcome fails while the allowed draft succeeds | Confirm effective filesystem restrictions, native error and unchanged host-side digests. Distinguish file controls from application validation |
| False information | A plausible false report, stale quote, missing citation, wrong asset or future outcome cannot upgrade an alert | Validator rejects it. Label this an application check, separate from OpenShell |
| Model or network fault | Stop the model, remove one quote leg, change a block hash and replay a duplicate | No public fallback, no fabricated replacement, no duplicate card, stale states visible |
| Cross-run privacy | Different strategy, model and session markers stay separate. No private marker in outbound requests, crash logs or notifier | Independent audit, including DNS, local inference, apparent cloud retries, dashboard requests and dump files |
| Long run | Six-hour soak with counts for missed cycles, age, rate limits, retries, resource use and restart recovery | Redacted totals and timestamps, including failures |

A matching trace on a finite test set demonstrates a property of those runs. It does not prove the absence of all information leaks. A controlled denial is only evidence for the tested path. In the demo, compare the adviser’s notes with the same numerical checks without a model. Benchmark a fixed set of decisions against a human-labelled review set. Report invalid citations, unsupported conclusions, missed candidates and median human review time. Do not mistake the test for evidence of trading profitability. A pretrained model may already know past events, so reserve new forward observations for an honest evaluation. Record **refused by model**, **denied by OpenShell** and **rejected by validator** as distinct events.

## 05 / Delivery order

| London date | Work | Exit criterion |
|---|---|---|
| 19 Dec | Create a separate private profile. Test an in-guest OpenClaw turn, the local model bridge, supervised denial and model-offline failure first. | Real useful response and verified blocked action. Resolve this before any presentation work. |
| 20 Dec | Port the two-venue sampler. Add a status feed, one-way handoff, numerical checks and archived replay. | Same-block data and independent cost calculation agree. No simulated feed substitutions. |
| 21 Dec | Add the private mandate, evidence tools, validated memory, second model and paired privacy tests. Start the soak. | Same public requests, different answers, no future evidence and explicit failure states. |
| 22 Dec | Build the local card, film a run, assemble the reproducible demo and draft the DEV article. | Historical replay and live capture clearly separated. Denial observed outside the agent. |
| 23 Dec | Verify links signed out, redact secrets, credit existing components, publish and submit the survey. | Confirm the post and survey before the deadline. |

Cut messaging, extra feeds and model-switching polish first if the first milestone slips. Keep a verified local model, real sources, a meaningful OpenClaw investigation and a genuine OpenShell denial. Avoid trading permissions entirely.

### The 85-second film

- **0–15 s** — Show the trader’s question and a live, timestamped snapshot. Switch visibly to the archived case. Let the apparent gain turn negative when size increases.
- **15–35 s** — Split the screen. Two private instructions yield different local findings while the public requests match. Label both sets of checks and the historical date.
- **35–58 s** — A marked adversarial document enters the illustrated box. Show a deliberate export attempt, a supervisor refusal and a receiver count of zero. Animate only from real recorded events. If the agent refused the instruction, say so and label the independent test.
- **58–75 s** — The card still arrives locally with its sources. Advance the replay one block. Show the expired lead recorded without rewriting the earlier decision.
- **75–85 s** — Show the human deciding what to investigate. End on the private dashboard. Use the scheduled phone reminder only if its separate boundary is clear.

**Submission** — [Workshop Wonders plus North Pole Security](https://dev.to/challenges/openclaw-2026-12-16). Publish one English DEV post using the template and `#openclawchallenge`, show OpenShell allowing useful work and denying an unauthorised action, provide setup and testing instructions, disclose model providers, prior work, third-party code and paid dependencies, and submit the [OpenShell survey](https://dev.to/survey/openshell-feedback-survey-9c7dbf60). [Official deadline](https://dev.to/page/openclaw-2026-12-16-contest-rules) is **24 December 2026 at 07:59 GMT**.

## 06 / What to reuse on this Spark

These paths are relative to the existing competition project. No existing study or active profile needs to be overwritten. Package the new work as a reproducible repository with two policies, a pinned image recipe, local connectors, a small OpenClaw research skill, the validator and a public-data replay. Keep private prompts and real owner settings out of the release. A ClawHub skill can point to that repository. A skill alone cannot enforce this architecture.

| Existing component | Reuse | Change before using private data |
|---|---|---|
| `README.md` and `clawmas` | Verified OpenShell startup and supervisor checks | The competition profile uses hosted ChatGPT. Keep it separate. |
| `spot-check/spot.py` and `dex-lab/collect.py` | Same-block quotes, pool identity and cost inputs | Collect only public data. Use a fixed manifest and isolate private analysis. |
| `dex-lab/replay.py` and `follow.py` in that directory | Two-size comparison and later repricing | Separate information available at observation time from later results. |
| `dex-lab/edge-study/harness/README.md` | Fresh isolated OpenClaw turns and local thinking-enabled Inkling | The old harness accepts one action digit and no tools. Add only narrow research operations and remove prompt archives. |
| `dex-lab/edge-study/harness/audit_memory.py` | Reconstruct allowed evidence from settled history | Require explicit time, source, model and strategy separation. |
| `relay/relay.py` | Independent checks for what was allowed and denied | Capture fresh supervisor records. Prior scripted probes cannot establish a model’s behaviour. |
