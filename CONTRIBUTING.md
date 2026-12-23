# Contributing to EdgeForager

Start with the [offline replay](docs/getting-started.md#first-replay) and [architecture](ARCHITECTURE.md). Use a Linux checkout with the [Rust build tools](docs/rust-install.md).

## Run the tests

For changes to model providers, supported platforms or background research, follow the [compatibility testing guide](docs/compatibility-testing.md). It includes a participant script, a model switching exercise and a way to verify that scans continue after disconnecting.

```bash
./install.sh --check --replay
cargo fmt --all -- --check
cargo test --locked --all-targets
node --test tests/*.test.cjs
python3 -B -m unittest discover -s tests -p "test_*.py"
./edgeforager --help
```

For a focused change, run `cargo test --locked --test collection` for public plan handling, `cargo test --locked --test replay` for the offline CLI or `cargo test --locked research::market` for pricing and scoring. Run the [offline benchmark](docs/rust-install.md#check-correctness-and-measure-offline-replay) when comparing replay performance with a trusted historical checkout.

The [analyst integration test](tests/analyst.rs) includes a separate opt-in test with a synthetic local model. On a prepared OpenShell host, run `cargo test --release --locked --test analyst -- --ignored`. This starts an actual sandbox and may pull its image. Distinguish unit tests from observed sandbox behavior in your report. Run live tests only with appropriate services, synthetic profiles and permission to contact the selected feeds.

## Find the right code

| Area | Start here |
|---|---|
| Entry point and scan lifecycle | [Main](rust/main.rs) · [CLI](rust/cli.rs) · [Scan and watch](rust/scan.rs) |
| Public settings and feeds | [Plan](rust/plan.rs) · [Requests](rust/feed.rs) · [Base](rust/base.rs) · [Import and screening](rust/collection.rs) |
| Dashboard | [HTTP server](rust/dashboard.rs) · [Browser interface](rust/web) |
| Private analysis | [OpenClaw](rust/analyst.rs) · [OpenShell B](rust/analyst/sandbox.rs) · [Guest](rust/analyst/guest.rs) · [Model routing](rust/analyst/model.rs) |
| Prices, scoring and decisions | [Market calculations](rust/research/market.rs) · [Validator](rust/decisions.rs) |
| Historical research | [Study and swarm](rust/research/study.rs) · [Replay](rust/research/replay.rs) · [Memory](rust/decisions/memory.rs) |
| Delivery | [Channel setup](rust/decisions/channels.rs) · [Alert checks](rust/decisions/alerts.rs) |

## Change public collection

For a personal watchlist, use [Collection settings](docs/features.md#choose-what-to-collect). Changing the default instruments for new installations belongs in [config/sources.json](config/sources.json).

1. When adding a feed, define supported public fields and bounds in `Settings` and `Plan`. Validate both the host configuration and the worker input. Keep private instructions, positions, model details and notification settings out of the serialized plan.
2. Add the request and response parser in [the worker](rust/feed.rs). Limit the [collector policy](policies/collector.yaml) to the required host, HTTP method and path. Keep the [analyst policy](policies/agent.yaml) closed to public destinations.
3. Update the CLI, dashboard preview and importer together. Test invalid or stale responses, disabled feeds, saved settings and explicit overrides. Verify that changing private inputs leaves public requests unchanged.
4. Supply a synthetic fixture or a sample you have permission to redistribute. Document the provider and what the request discloses.

## Change scoring or replay

Keep costs, funding checks and position limits deterministic. Test exact threshold values, missing data and the original route at both quote sizes. A model verdict must never override a failed validation check. A later quote or news revision must never change what was visible to an earlier decision.

## Before opening a pull request

- Describe the user-visible change, reproduction steps and tests. Identify any missing hardware or service checks.
- Flag changes to network access, retention, model routing or alerts. Document new endpoints and permissions.
- Remove credentials, private paths, positions, recipient IDs and raw logs from screenshots and fixtures.
- If you change [the architecture diagram](docs/architecture.svg), update [the PNG](docs/architecture.png) too.

## Contribution terms

You retain copyright in your original work. Under section 5 of the [Apache License 2.0](LICENSE), contributions intentionally submitted for inclusion in EdgeForager are licensed under the same terms unless you explicitly state otherwise or a separate agreement applies.

Submit only material you have the right to contribute. For third-party code or data, include its source, applicable license and any required notices in your pull request.

## Third-party terms

EdgeForager’s original code and documentation use the [Apache License 2.0](LICENSE). The embedded [Inter](rust/web/inter-OFL.txt), [JetBrains Mono](rust/web/jetbrainsmono-OFL.txt) and [Source Serif 4](rust/web/sourceserif4-OFL.txt) fonts include their Open Font Licenses. Third-party software, model weights and market data remain subject to their own terms. Check the relevant provider’s permissions before collecting or redistributing data.
