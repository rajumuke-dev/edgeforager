# EdgeForager reports

Start here for recorded tests on NVIDIA DGX Spark. Each entry explains what was measured, what went wrong and how much weight to give the result. These reports are selected summaries. Full study files stay on the machine that ran them.

## Choosing a local model

**[Muse Glimmer 1.5 vs Inkling 2 Mini](2026-12-21-muse-vs-inkling.md)** · 21 December 2026

Three matched commodity studies, six completed reports and a separate memory check. Both models reported all nine headline counts correctly. Muse gave a clearer account of uncertainty on silver. Inkling finished the model work in about a third of the time.

[Two-page PDF for judges](../../output/pdf/edgeforager-muse-vs-inkling-2026-12-21.pdf) · [Measurements and file fingerprints](2026-12-21-muse-vs-inkling.json) · [Configure local inference](../private-model.md)

## Hackathon evidence

| Question | Where to look |
|---|---|
| What did the second OpenClaw session catch? | [Two examples from the model comparison](2026-12-21-muse-vs-inkling.md#what-the-reviewer-caught) |
| Did changing the private order size change the public request? | [Paired requests and the next-block outcome](../verification-2026-12-20.md) · historical build |
| Which permissions did the harness test? | [Isolation benchmark](../isolated-privacy.md) · [OpenShell agent measurements](../openshell-agent-2026-12-20.json) |
| How can I check the Rust implementation? | [Rust verification](../rust-verification.md) · [Validation method](../validation.md) |

## Adding another comparison

Keep this page as the index. Add a dated Markdown report and a small table or JSON file with the measured results. Link them here so a later run preserves the earlier decision.

- State the decision, exact model variants, hardware, code revision and who judged the answers.
- Give each model identical input files and the same prompt. Record exceptions, failed attempts and retries. Separate request time from elapsed time.
- Include a concrete example of a useful correction and a mistake. Separate model interpretation from host calculations and unseen outcomes.
- Give readers a way to check the arithmetic and repeat the study. Keep private questions, raw traces, credentials, identifiers and restricted datasets out of the published files.

For personal research, open **Reports** on your own dashboard. The [research vault guide](../research-vault.md#read-a-completed-study) explains how to inspect a saved study.
