# AlphaLock

Would a public quote still look interesting at **your** order size, after costs and portfolio limits? AlphaLock checks on an NVIDIA DGX Spark and produces a research card for human review. It has no wallet, signing keys or order execution.

The repository is private during the OpenClaw Challenge Round 2 submission window. Open-source release is planned after 24 December 2026 at 07:59 GMT.

## How it works

[![Alpha Lock data flow across the trusted host and both OpenShell sandboxes](docs/architecture.svg)](docs/architecture.png)

1. **OpenShell A** collects public quotes and discussion from approved sources. The Base query includes both standard sizes, 0.07 and 0.70 WETH.
2. **The trusted host** adds your local rules, portfolio and eligible past outcomes. Python computes costs and scores. OpenClaw orchestrates the analyst on the host using a local model such as Inkling 2 Mini. Nemotron 3.5 Decision 8B can triage public text.
3. **OpenShell B** runs OpenClaw's research tools against staged inputs. Its network policy allows specific local broker calls. A separate host validator checks the analyst's citations and proposed verdict.
4. **You** see the results locally. A score ranks leads for review. It does not predict returns.

See [the architecture and limits of the evidence](ARCHITECTURE.md) and the [prioritized engineering review](docs/improvements.md).

## Quick start

Use Python 3.11+, the OpenClaw CLI with its OpenShell plugin, a running OpenShell gateway and locally installed models. Check the paths in [config/models.json](config/models.json). The environment check does not install the CLI or download weights.

```bash
cd alphalock
./install.sh --check
./alphalock models list
# On a fresh installation only. Reinitializing replaces your profile.
./alphalock setup
./alphalock run --asset-class commodities --live --live-decision
./alphalock dashboard
```

The dashboard defaults to [localhost](http://127.0.0.1:18895/). Use `./alphalock dashboard --terminal` for a text view.

### Explore an idea inside the offline vault

The [research guide](docs/research-vault.md) covers independent OpenClaw sessions, news revisions, chronological evaluation and local resource limits. Research can run on demand or when the Spark has spare capacity. Research results stay local and cannot send alerts.

```bash
./alphalock resources
./alphalock research --agents 3
./alphalock backtest --idea config/ideas/news.json
```

### Customize your research

```bash
./alphalock config show --plugins
./alphalock config edge --style mean_reversion --min-edge-bps 10 --min-ratio 2.0 --require-catalyst
./alphalock config connect --trades /path/to/trades.csv --positions /path/to/oms.json --orderbook /path/to/orderbook.json
./alphalock models use nemotron-3.5-lightning
./alphalock watch --asset-class all --interval 60 --cycles 5
./alphalock memory show
```

Monitoring uses public data, which can be delayed. A repeated closing quote cannot settle an earlier idea. Live memory and historical replay use separate views.

### Receive an alert in a chat you already use

Run `./alphalock setup` in a terminal. If you have an Alpha Lock profile, `./alphalock setup --alerts-only` keeps your research settings intact.

1. Pick a detected OpenClaw Telegram or WhatsApp account, keep delivery local, or link a new account with OpenClaw. A new Telegram bot may need a private `/start` message first. For WhatsApp, scan the OpenClaw QR in **Linked devices**. No separate messaging library or bot token is needed in Alpha Lock.
2. Confirm the recipient. You can select your own chat when the linked identity is unambiguous, choose a contact or group, or enter a chat ID. The host saves this routing in a local owner-only profile. It strips notification settings from analyst inputs.
3. Choose a reminder or an explanation of the public opportunity. Send one optional setup test. The demo previews its historical message locally unless you explicitly run `./alphalock verify --suite demo --send-alert` with opportunity details enabled.

A live alert requires a validated `REVIEW`, positive modeled edge, portfolio fit and a score of at least 70/100 by default. Stocks and commodities use a 20-minute freshness limit. Watch-only prediction events are excluded. Repeated quotes are suppressed and each topic has a one-hour cooldown per destination. A labeled historical demo uses its own 45-point threshold and deduplication record. A gateway receipt confirms submission to the messaging service.

For Base, choose exactly **0.07 or 0.70 WETH** and provide a private paper USDC balance during setup. Without a known sufficient balance the sender stays silent. Every live crypto scan schedules a second public quote for both sizes about a minute after the first. The host keeps the original route and size. Both checks must meet the economic and scoring limits. The second quote must follow the decision, be at most 15 seconds old at dispatch and arrive within two minutes of the original price. The dashboard shows 24 hours of gate counts and reasons for withheld messages.

The [scoring report](docs/base-calibration.md) uses 12,097 recorded public Base snapshots. Of 14 positive small quotes in the later replay, none was positive on the same route five seconds later. The scanner measures paper quotes only.

Alerts use fixed wording and public facts. They omit private sizes, holdings, rules, untrusted text and model commentary. Their timing and subject can reveal interests. Delivery is off by default.

### Run a periodic scan on Linux

For continuous monitoring, run `./alphalock watch --asset-class crypto --interval 300`. Alternatively, the example user timer checks Base every five minutes and releases the model after each run. It expects `~/.local/bin/alphalock` from `./install.sh` and a configured profile. Use one watcher at a time. Pause the timer during interactive demos to free the local broker.

```bash
mkdir -p ~/.config/systemd/user
install -m 0644 deploy/systemd/alphalock-scan.* ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now alphalock-scan.timer
systemctl --user list-timers alphalock-scan.timer
# To stop periodic scans
systemctl --user disable --now alphalock-scan.timer
```

### Use spare capacity on the Spark

With the five-minute scan timer running, enable the optional [automatic research swarm](docs/research-vault.md#automatic-studies-on-the-spark). Two independent OpenClaw sessions share one local model. Each new live scan can trigger at most one study. The live scanner has priority.

```bash
install -m 0644 deploy/systemd/alphalock-swarm.* ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now alphalock-swarm.timer
./alphalock swarm
# Stop future studies without interrupting the live scanner
systemctl --user disable --now alphalock-swarm.timer
```

## Verification

```bash
python3 -m unittest discover -s tests -v
./alphalock verify --suite m1 --test-model-switch
./alphalock verify --suite m2
./alphalock verify --suite demo
```

[Read the measured demo results](docs/verification-2026-12-20.md). The unit tests run offline. The integration suites require local inference, OpenShell and access to the public feeds. The optional model switch also needs Nemotron 3.5 Lightning installed. The public block samples for the demo ship in [config/replay](config/replay). Full archives are optional and can be configured in [config/sources.json](config/sources.json).

M1 compares captured requests for a historical Base block. M2 checks public collection, text triage, sandbox restrictions and the validator. The demo combines those research tasks with an archived follow-up quote. Inspect the resulting evidence under `~/.alphalock/state/audit/` before sharing anything.
