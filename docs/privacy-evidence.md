# Two private decisions, one public request pattern

> Historical Python build. The file paths, commands and measurements below refer to the pre-migration project. See the [Rust guide](operations.md) for current instructions.

**20 December 2026 · DGX Spark · [Recorded result and file hashes](private-model-run-2026-12-20.json)**

See the [16-session privacy benchmark](isolated-privacy.md) for hostile market text, separate model and analyst network boundaries, and the local retention finding.

The collector requested both WETH sizes on Base twice. The analyst received a different synthetic portfolio each time. OpenClaw used the sandboxed `exec` tool in both sessions with Inkling 2 Mini served by a separate local process through the operator endpoint interface.

| Synthetic size | Net after modeled costs | Validated verdict | Collector bytes before TLS | Other profile’s marker seen in the model request |
|---|---:|---|---:|---|
| 0.07 WETH | +0.058577 USDC | REVIEW | 13,416 | No |
| 0.70 WETH | −0.265504 USDC | REJECT | 13,416 | No |

Both profiles had the same balance and $2,500 position limit. These were public queries for historical block 66,205,625 with a common route. No orders or messages were sent. The test exercised the private model interface with publicly available weights.

## What was observed

- **Public side.** Two distinct captures each contained one HTTP request with identical SHA-256 digests and matching raw quotes. The [worker](../src/collector_worker.py) recorded serialized HTTP writes immediately before TLS. Its application code builds the two-size request. OpenShell controls which endpoints that worker can reach. The earlier [pre-rename capture](verification-2026-12-20.md) had a shorter client name and two fewer bytes. The body digest is unchanged.
- **Private side.** Each portfolio carried a different random test string. A Python audit hook on the broker's outgoing model connection saw the intended string during each turn and never the other string. The strings were absent from the generated cards, broker and collector JSONL summaries and staged public JSON files. A literal scan of regular files up to 16 MB each in the temporary OpenClaw profile found neither string. This does not cover encoded or compressed records, every cache or the lifetime of a service. Cards still contain private financial information.
- **Permission difference.** The analyst's tools were allowed to read the staged portfolio. After both decisions a separate test from the same sandbox tried a fixed public query to the Base host. The supervisor logged `NET:OPEN ... DENIED ... mainnet.base.org:443`. The collector had reached this host successfully. The requests used the same destination and different public RPC calls. No private payload was sent as a probe. An independent write-open of the staged snapshot also failed. These are operator checks. They do not show that the model attempted a disclosure.
- **Host side.** The test process and traced children made 146 IPv4 connect attempts including retries. All targeted 127.0.0.1, with 118 for the OpenShell gateway, 21 for the model and seven for the broker. No IPv6 connect calls were observed. This excludes the pre-existing gateway and the sandboxes' own traffic, unconnected datagrams and indirect forwarding. The collector does contact a public service.
- **Outage.** Stopping the separately served model produced HTTP 503 at the broker. The two working OpenClaw turns reported no fallback. The disposable profile restricted plugins to OpenShell and exposed only sandboxed `exec`. Ordinary installations must inspect their own plugin inventory and storage.

## Recheck before the final review

We repeated both sessions at 12:45 UTC using the shared HTTP transport. Both verdicts, the public request digest, the private marker checks, the independent Base denial, the blocked snapshot write and the HTTP 503 outage result matched the earlier run. All 145 traced IPv4 connection attempts targeted loopback, with 118 to the gateway, 20 to the model and seven to the broker. We observed no IPv6 connects. The supervisor warned that only the last 200 lines were available. The fresh denial was present in that window.

The JSON records each run separately. The file hashes identify the source at each measurement. Subsequent review tightened the check to reject a host-corrected verdict and scan the full reply for literal markers, including fields omitted from the card. The original broker and sandbox hashes describe the earlier working tree. The `branch_recheck` section includes the new hashes and aggregate trace counts. We retained the denial destination, event, result and timestamp in place of raw logs.

## What changed during testing

In loopback-only controls against the earlier client, an environment proxy received two requests. A separate listener received one follow-up request in each of the health and inference redirect tests. The controls used synthetic values and local listeners. They establish a routing problem without implying a real portfolio was disclosed. The revised [broker](../src/broker.py) pins a bare local origin, disables environment proxies and blocks redirects. The observer now receives zero requests in each case. The intended model still receives the synthetic input in the positive control. See the [regression tests](../tests/test_private_model.py).

A separate accuracy issue appeared in the smaller card's objection. The model wrote about 1.6 basis points, while the host computed 6.01 from 0.058577 USDC on 97.529156 USDC. The validator checks citations and eligibility. It does not certify every number in prose. Use host figures for calculations and treat the objection as commentary.

## Reproduction and limits

Follow the [operator guide](private-model.md). To reproduce the host observation on Linux, keep the raw trace in a private directory and inspect every IP destination, including failed connections. Expect different port numbers and retry counts.

```bash
umask 077
audit_dir=$(mktemp -d)
strace --seccomp-bpf -f -qq -e trace=connect -o "$audit_dir/connect" \
  python3 -B scripts/verify_private.py > "$audit_dir/result.json"
grep 'AF_INET' "$audit_dir/connect"
```

The [test](../scripts/verify_private.py) uses an explicit four-tool task, disposable local state, a historical block, an independently served local model and disabled delivery. It does not exercise all live markets, the optional specialist, automatic research, production plugins or external delivery. One successful pair cannot establish universal confidentiality or superiority to other systems. A fund should rerun with its own endpoint and verify host and service egress, storage, backups, permissions and retention independently before introducing proprietary data.
