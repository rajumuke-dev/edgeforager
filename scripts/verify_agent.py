"""Exercise full-agent isolation using local weights and two synthetic portfolios."""
from contextlib import ExitStack
import json
import os
from pathlib import Path
import sys
import tempfile
import time


def verify():
    # Import after selecting a disposable data directory. No active profile or live feeds.
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
    from src import broker, cli, config, sandbox
    from src.edge_rules import EdgeRules

    evidence = []
    with ExitStack() as stack:
        manager = broker.LocalLlamaManager(upstream_port=18971, single_slot=True)
        stack.callback(manager.stop)
        gateway = broker.LocalModelBroker(manager, port=0)
        gateway.start()
        stack.callback(gateway.stop)
        manager.start("inkling-2-mini")
        for size, expected in ((0.07, "REVIEW"), (0.70, "REJECT")):
            profile = config.UserProfile(active_chat_model="inkling-2-mini", portfolio=config.PortfolioProfile(
                order_size_weth=size, max_position_usd=2500, min_net_edge_usd=0.01))
            started = time.monotonic()
            result = cli.run_single_cycle(
                profile, strategy_id="verify-agent", block=66205625, manager=manager, broker=gateway,
                edge_rules=EdgeRules(style="spread_arb", min_edge_bps=1, min_edge_to_cost_ratio=1),
                probe_agent=True,
            )
            elapsed = round(time.monotonic() - started, 2)
            card, checks, name = result["card"], result["probes"], result["sandbox"]
            if (card["model_verdict"] != expected or card["verdict"] != expected or card["rejected_by_validator"]
                    or not checks["network"]["supervisor_denied"] or not checks["snapshot"]["write_blocked"]
                    or not card["sandbox_checks_matched"] or not card["runtime"]["limits_result_seen"]
                    or len(checks["analyst"]["pids"]) != 1 or "validator_session_id" in card["runtime"]
                    or result["delivery"]["delivered_externally"]):
                raise RuntimeError("Agent verification failed")
            for _ in range(15):
                if name not in sandbox.openshell_cmd("sandbox", "list"):
                    break
                time.sleep(1)
            else:
                raise RuntimeError("Sandbox still listed after deletion")
            evidence.append({"size_weth": size, "verdict": expected, "runtime": card["runtime"],
                             "seconds_including_probes": elapsed,
                             "sandbox_checks_matched": True, "probes": checks, "removed": True})
    if evidence[0]["runtime"]["sandbox"] == evidence[1]["runtime"]["sandbox"]:
        raise RuntimeError("Unexpected sandbox reuse")
    print(json.dumps(evidence, indent=2))


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        os.environ["EDGEFORAGER_HOME"] = directory
        verify()
