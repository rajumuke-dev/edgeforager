# Contributing to EdgeForager

Start with the [offline replay](README.md#try-it-offline) and the [architecture](ARCHITECTURE.md). The [engineering priorities](docs/improvements.md) describe known issues and the behavior a fix should demonstrate.

## Run the tests

Use Linux and Python 3.11 or later. The offline tests and CLI use only the standard library. Run these commands from the repository root.

```bash
python3 -m unittest discover -s tests -v
python3 ./edgeforager --help
```

For a focused change, select one test file. For example, after changing order sizing, run `python3 -m unittest discover -s tests -p 'test_sizing.py'`.

Changes to model routing, sandbox policies or public requests also need [integration checks](docs/operations.md#integration-tests). Report which checks ran and which needed hardware or services you did not have.

## Find the right code

| Area | Start here |
|---|---|
| CLI and scan lifecycle | [Commands](src/cli.py) · [Watcher](src/watch.py) |
| Public feeds | [Worker](src/collector_worker.py) · [Import and screening](src/collector.py) · [Source catalog](config/sources.json) |
| Private analysis | [OpenClaw profile](src/sandbox.py) · [Local broker](src/broker.py) · [Analyst tools](src/research_tools.py) |
| Prices and decisions | [Calculator](src/calculator.py) · [Scoring](src/alpha_score.py) · [Validator](src/validator.py) |
| Historical research | [Studies](src/research.py) · [Replay](src/idea_replay.py) · [Memory](src/memory_engine.py) |
| Results and messages | [Dashboard](src/dashboard.py) · [Confirmation](src/dex_alerts.py) · [Delivery](src/notifier.py) |

## Use a local model server

For an existing OpenAI-compatible server, create `models.local.json` in your [active profile directory](docs/operations.md#existing-installations). Use a new model ID. This example assumes the local server exposes a tool-capable model under the alias `qwen3:32b`. Set the alias and limits to match your server. The broker appends `/v1/chat/completions` to the loopback URL.

```json
{
  "my-ollama-model": {
    "role": "chat",
    "backend": "external-openai",
    "base_url": "http://127.0.0.1:11434",
    "api_key": "ollama",
    "display_name": "My local model",
    "alias": "qwen3:32b",
    "context_window": 32768,
    "max_tokens": 2048,
    "reasoning": true
  }
}
```

The example uses a placeholder token. For authentication, replace `api_key` with `api_key_file` pointing to a file owned by your user with mode 0600. Start the endpoint separately and select it with `./edgeforager models use my-ollama-model` after setup. Use a server you trust with private inputs. Keep credentials out of the repository.

## Add a public feed

1. Add the public instrument list to [config/sources.json](config/sources.json) and implement the corresponding fixed requests in [the worker](src/collector_worker.py). The catalog alone does not change the worker.
2. Limit the [collector policy](policies/collector.yaml) to the required host, HTTP method and path. Leave the [analyst policy](policies/analyst.yaml) closed to public sites.
3. Include a small synthetic fixture or a sample you have permission to redistribute. Test malformed and stale responses and confirm that changing private positions or prompts cannot change the public request.

## Extend scoring

The [interfaces](src/interfaces.py) define the `EdgeScorer` protocol and a loader for a local Python module exporting `SCORER`. A module under `~/.edgeforager/plugins/` runs with host privileges when loaded. The [scan path](src/cli.py) currently calls [the built-in scorer](src/alpha_score.py) directly. Adding a file alone will not change live results.

Keep costs, funding checks and position limits deterministic. Test threshold values and missing data. A model verdict must never override a failed validation check.

## Before opening a pull request

- Describe the user-visible change, how to reproduce it and the tests you ran.
- Flag changes to network access, data retention, model routing or alert delivery. Document any new endpoints in the [architecture](ARCHITECTURE.md).
- Use synthetic examples. Remove keys, private paths, positions, recipient IDs and raw session logs from screenshots and fixtures.
- If you change [the diagram](docs/architecture.svg), update [the PNG](docs/architecture.png) too. On Linux with GDK Pixbuf and the SVG loader installed, run `gdk-pixbuf-thumbnailer -s 1680 docs/architecture.svg docs/architecture.png`.

## Contribution terms

You retain copyright in your original work. Under section 5 of the [Apache License 2.0](LICENSE), contributions intentionally submitted for inclusion in EdgeForager are licensed under the same terms unless you explicitly state otherwise or a separate agreement applies.

Submit only material you have the right to contribute. For third-party code or data, include its source, applicable license and any required notices in your pull request.
