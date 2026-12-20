"""Milestone 1 end-to-end verification suite for EdgeForager.

Verifies:
  1. Useful isolated OpenClaw investigation via local model broker (zero cloud fallback).
  2. Two private mandates (0.07 WETH vs 0.70 WETH) produce identical pinned
     Base HTTP writes from OpenShell A and different local conclusions.
  3. Genuine OpenShell supervisor DENIAL when OpenShell B attempts outbound egress (example.com:443).
  4. Fail-closed behavior: stopping the local model causes HTTP 503 with ZERO cloud fallback.
  5. Optional atomic model switch check (switching between two installed local models).
"""
from __future__ import annotations

import json
import sys
import urllib.error
import urllib.request

from .broker import DEFAULT_BROKER_PORT, LocalLlamaManager, LocalModelBroker, local_open
from .cli import run_single_cycle
from .collector import verify_paired_requests
from .config import PortfolioProfile, UserProfile
from .edge_rules import EdgeRules
from .validator import verified_agent_verdict


def run_verification(test_model_switch: bool = False) -> int:
    block = 66205625
    manager = LocalLlamaManager()
    broker = LocalModelBroker(manager, port=DEFAULT_BROKER_PORT)
    broker.start()

    try:
        print("[1/5] Starting local model 'inkling-2-mini' through fail-closed broker...")
        ready = manager.start("inkling-2-mini")
        print(f"      Ready: {ready}")

        m1_rules = EdgeRules(style="spread_arb", min_edge_bps=1.0, min_edge_to_cost_ratio=1.0)

        # Mandate A: 0.07 WETH (small size -> clears modeled costs: +0.0586 USDC)
        print(f"\n[2/5] Running Mandate A (0.07 WETH) on block {block} inside OpenShell B...")
        prof_small = UserProfile(
            active_chat_model="inkling-2-mini",
            portfolio=PortfolioProfile(order_size_weth=0.07, max_position_usd=2500.0, min_net_edge_usd=0.01),
        )
        res_small = run_single_cycle(
            prof_small, block=block, live=True, pinned_block=block, strategy_id="m1-small",
            manager=manager, broker=broker, probe_agent=True, edge_rules=m1_rules,
        )
        print("      OpenClaw session in B:", res_small["probes"]["analyst"])
        print(
            f"      Mandate A verdict={res_small['card']['verdict']} "
            f"net={res_small['card']['authoritative_numbers']['net_usdc']:+.4f} USDC "
            f"req_sha={res_small['bundle']['request_sha256'][:12]}"
        )

        # Mandate B: 0.70 WETH (large size -> negative after costs: -0.2655 USDC)
        print(f"\n[3/5] Running Mandate B (0.70 WETH) on same block {block} inside OpenShell B...")
        prof_large = UserProfile(
            active_chat_model="inkling-2-mini",
            portfolio=PortfolioProfile(order_size_weth=0.70, max_position_usd=2500.0, min_net_edge_usd=0.01),
        )
        res_large = run_single_cycle(
            prof_large, block=block, live=True, pinned_block=block, strategy_id="m1-large",
            manager=manager, broker=broker, edge_rules=m1_rules,
        )
        print(
            f"      Mandate B verdict={res_large['card']['verdict']} "
            f"net={res_large['card']['authoritative_numbers']['net_usdc']:+.4f} USDC "
            f"req_sha={res_large['bundle']['request_sha256'][:12]}"
        )

        proof = verify_paired_requests(res_small["bundle"], res_large["bundle"], block)
        print(f"      Captured {proof['captured_bytes']} identical pre-TLS HTTP bytes per run via {proof['source']}.")
        if not (verified_agent_verdict(res_small["card"], "REVIEW")
                and verified_agent_verdict(res_large["card"], "REJECT")):
            raise RuntimeError("The expected small REVIEW and large REJECT were not observed")
        print("      PASS: Identical pinned Base HTTP requests and different local verdicts.")

        # Supervisor-verified OpenShell DENIAL
        print("\n[4/5] Probing OpenShell B egress denial (https://example.com/)...")
        denial = res_small["probes"]["network"]
        print(f"      Probe exit={denial['probe_exit_code']} supervisor_denied={denial['supervisor_denied']}")
        for line in denial["denied_log_lines"]:
            print(f"      LOG: {line}")
        if not denial["supervisor_denied"]:
            raise RuntimeError("No fresh OpenShell supervisor DENIED log line found")
        print("      PASS: Independent OpenShell supervisor confirmed egress DENIED!")

        # Optional live model switch test
        if test_model_switch:
            print("\n[4b] Testing atomic local model switch -> 'nemotron-3.5-lightning'...")
            sw = manager.start("nemotron-3.5-lightning")
            print(f"      Switched cleanly: {sw}")

        # Fail-closed test: stop local model and confirm HTTP 503 (zero cloud fallback)
        print("\n[5/5] Stopping local model to verify fail-closed behavior (zero cloud fallback)...")
        manager.stop()
        req = urllib.request.Request(
            f"http://127.0.0.1:{broker.port}/v1/chat/completions",
            data=json.dumps({"model": "Inkling-2-Mini", "messages": [{"role": "user", "content": "ping"}]}).encode(),
            method="POST",
            headers={"Content-Type": "application/json", "Authorization": f"Bearer {broker.token}"},
        )
        got_503 = False
        try:
            local_open(req, timeout=5)
        except urllib.error.HTTPError as exc:
            got_503 = exc.code == 503
            print(f"      Broker returned HTTP {exc.code}: {exc.read().decode('utf-8', errors='replace')}")
        if not got_503:
            raise RuntimeError("Expected fail-closed HTTP 503 when local model is stopped")
        print("      PASS: Fail-closed verified (no external/cloud fallback).")

        print("\n=== MILESTONE 1 VERIFICATION PASSED ===")
        return 0
    finally:
        broker.stop()
        manager.stop()


if __name__ == "__main__":
    sys.exit(run_verification())
