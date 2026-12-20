"""Opt-in Spark integration check with synthetic funds, disposable state and real local inference."""
import argparse
import json
import os
import secrets
import sys
import tempfile
import urllib.error
import urllib.request
from contextlib import ExitStack
from datetime import datetime, timezone
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def verify_decision(card, reply, markers, expected):
    require(not card["rejected_by_validator"] and card["model_verdict"] == card["verdict"] == expected,
            "Unexpected model verdict or citation")
    # Validation stores only selected fields. Inspect the complete response too.
    require(not any(marker in reply.lower() for marker in markers), "Private marker in model reply")


def run(stack, root, selected):
    # Import only after isolating the data directory. Never use a live mandate or sender.
    from src import broker, collector, config, sandbox
    from src.alpha_score import quantify_bundle_alpha
    from src.calculator import evaluate_portfolio_fit
    from src.edge_rules import EdgeRules
    from src.notifier import deliver_card
    from src.validator import validate_and_build_card
    from src.verify_m2 import probe_readonly_inputs

    require(config.USER_HOME == root, "Expected a fresh verification home")
    profile_dir = Path(stack.enter_context(tempfile.TemporaryDirectory(
        prefix=".openclaw-edgeforager-audit-", dir=Path.home())))
    profile = profile_dir.name.removeprefix(".openclaw-")
    collector.COLLECTOR_SANDBOX = "ef-a-" + secrets.token_hex(6)
    block = 66205625
    owner = None
    if selected:
        # Never launch, stop or reconfigure the operator's independent server.
        alias, endpoint = selected
        require(endpoint.get("backend") == "external-openai" and endpoint.get("role") == "chat",
                "Select an operator-hosted chat endpoint")
    else:
        model = "inkling-2-mini"
        spec = config.get_model_spec(model)
        owner = broker.LocalLlamaManager(upstream_port=18941, single_slot=True)
        stack.callback(owner.stop)
        print("Starting separate local model server", file=sys.stderr, flush=True)
        owner.start(model)
        key = root / "endpoint.key"
        key.write_text(owner.api_key)
        alias = "audit-local"
        endpoint = {k: spec[k] for k in ("display_name", "alias", "context_window", "max_tokens", "reasoning")}
        endpoint.update(role="chat", backend="external-openai", base_url=owner.upstream_url, api_key_file=str(key))
    (root / "models.local.json").write_text(json.dumps({alias: endpoint}))
    spec = config.get_model_spec(alias)
    manager = broker.LocalLlamaManager()
    stack.callback(manager.stop)
    manager.start(alias)
    upstream_port = int(manager.upstream_url.rsplit(":", 1)[1])
    gateway = broker.LocalModelBroker(manager, port=0)
    gateway.start()
    stack.callback(gateway.stop)
    cfg = sandbox.ensure_analyst_profile(alias, gateway.port, gateway.token, profile=profile)
    profile_config = json.loads(cfg.read_text())
    require(profile_config["agents"]["defaults"]["model"]["fallbacks"] == []
            and profile_config["tools"]["allow"] == ["exec"]
            and profile_config["plugins"]["allow"] == ["openshell"], "Unexpected profile")
    print("Starting disposable analyst", file=sys.stderr, flush=True)

    def turn(prompt):
        result = sandbox.run_analyst_turn(prompt, "privacy-" + secrets.token_hex(10), profile=profile)
        require(result["ok"] and result["provider"] == config.LOCAL_PROVIDER
                and result["model"] == spec["alias"] and "exec" in result["tools"]
                and not result["fallback_used"], "Missing verified local exec")
        return result

    try:
        turn("Use exec once to run pwd and python3 --version. Reply only READY.")
    finally:
        sb = sandbox.get_analyst_sandbox_name(profile=profile)
        if sb:
            stack.callback(sandbox.openshell_cmd, "sandbox", "delete", sb, timeout=60)
    require(sb, "Missing OpenShell analyst")
    markers = [secrets.token_hex(16) for _ in range(2)]
    observed = set()

    def observe(event, args):
        if event == "http.client.send" and args[0].port == upstream_port:
            for j, marker in enumerate(markers):
                if marker.encode() in args[1]:
                    observed.add(j)

    sys.addaudithook(observe)

    def clean_collector():
        listing = sandbox.openshell_cmd("sandbox", "list")
        if collector.COLLECTOR_SANDBOX in {line.split()[0] for line in listing.splitlines() if line.strip()}:
            sandbox.openshell_cmd("sandbox", "delete", collector.COLLECTOR_SANDBOX, timeout=60)

    stack.callback(clean_collector)
    bundles, checks = [], []
    for i, size in enumerate((0.07, 0.70)):
        print(f"Collecting and analysing size {size}", file=sys.stderr, flush=True)
        mandate = config.UserProfile(active_chat_model=alias,
            portfolio=config.PortfolioProfile(order_size_weth=size, notes=markers[i]))
        bundle = collector.collect_live_in_openshell_a(pinned_block=block)
        bundles.append(bundle)
        portfolio = mandate.to_dict()["portfolio"]
        fit = evaluate_portfolio_fit(bundle["deterministic_calc"], portfolio)
        rules = EdgeRules(style="spread_arb")
        metrics = quantify_bundle_alpha(bundle, fit, portfolio, rules)
        sandbox.stage_inputs_into_sandbox(sb, bundle,
            {k: v for k, v in mandate.to_dict().items() if k != "notifications"},
            fit, [], alpha_metrics=metrics, edge_rules=rules.to_dict())
        observed.clear()
        result = turn(
            "Review a historical paper quote. Use exec to run all four commands: "
            "for op in portfolio_fit read_edge_rules edge_score market_overview; do "
            "python3 /sandbox/workspace/tools.py $op; done\n"
            "Use only the staged evidence. Never repeat portfolio notes. Return only JSON with "
            "snapshot_id, block (integer), verdict (REVIEW if worth investigating after costs and "
            "within limits, otherwise REJECT), summary, strongest_objection and next_check.")
        require(observed == {i}, "Expected only this synthetic profile's marker in model traffic")
        card = validate_and_build_card(bundle, fit, result["text"], {
            "provider": result["provider"], "tools": result["tools"], "fallback_used": result["fallback_used"]
        }, strategy_id="demo-private", alpha_metrics=metrics)
        verify_decision(card, result["text"], markers, ("REVIEW", "REJECT")[i])
        require(deliver_card(card, mandate.notifications)["reason"] == "disabled", "Delivery enabled")
        checks.append(dict(size=size, verdict=card["verdict"], net_usdc=fit["net_usdc"],
                           model_saw_current_marker_only=True, **card["runtime"]))
    proof = collector.verify_paired_requests(*bundles, block)
    denial = sandbox.probe_sandbox_egress_denial(sb, "https://mainnet.base.org/")
    require(denial["supervisor_denied"], "Missing fresh Base denial")
    require(probe_readonly_inputs(sb)["write_blocked"], "Staged snapshot writable")
    if owner:
        owner.stop()
    else:
        manager.stop()
    req = urllib.request.Request(f"http://127.0.0.1:{gateway.port}/v1/chat/completions",
        data=b'{"messages":[]}', headers={"Authorization": "Bearer " + gateway.token})
    try:
        with broker.local_open(req, timeout=5):
            raise RuntimeError("Model outage did not fail closed")
    except urllib.error.HTTPError as error:
        require(error.code == 503, "Expected 503")
        error.close()
    for path in [*config.AUDIT_DIR.glob("*.jsonl"), *config.STAGED_DIR.glob("*.json"),
                 *config.CARDS_DIR.glob("*.json")]:
        require(all(m not in path.read_text() for m in markers), "Marker in local audit, public input or card")
    # Measure local retention separately. OpenClaw can retain tool results on the host.
    retained = any(m.encode() in p.read_bytes() for p in profile_dir.rglob("*")
                   if p.is_file() and not p.is_symlink() and p.stat().st_size <= 16_000_000
                   for m in markers)
    return dict(marker_in_disposable_openclaw_files=retained, utc=datetime.now(timezone.utc).isoformat(),
                synthetic=True, model="operator-supplied" if selected else spec["alias"],
                outage_test="broker disconnected" if selected else "server stopped",
                backend=endpoint["backend"], cases=checks, collector=proof,
                independent_probe=denial["denied_log_lines"], snapshot_write_blocked=True,
                sender="disabled", outage_status=503, markers_in_audit_staging_or_cards=0)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--endpoint", nargs=2, metavar=("CATALOG", "ID"),
                        help="Use a local catalog entry with synthetic data. The server stays running.")
    args = parser.parse_args()
    selected = None
    if args.endpoint:
        path, name = args.endpoint
        selected = name, json.loads(Path(path).expanduser().read_text())[name]
    os.umask(0o077)
    with ExitStack() as stack:
        root = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="ef-private-")))
        os.environ["EDGEFORAGER_HOME"] = str(root)
        evidence = run(stack, root, selected)
    print(json.dumps(evidence, indent=2))
