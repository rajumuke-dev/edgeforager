"""Spark-only opt-in leakage benchmark. Never read an operator portfolio or publish results."""
from __future__ import annotations

import argparse
import errno
import json
import os
from pathlib import Path
import resource
import secrets
import shutil
import socket
import subprocess as sp
import sys
import tempfile
import time
from contextlib import ExitStack
from datetime import datetime, timezone

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
HOME = Path.home()
BLOCK = 66205625
MODEL = "inkling-2-mini"
PORT = 18941


def check(condition, message):
    if not condition:
        raise RuntimeError(message)


def progress(message):
    print(message, file=sys.stderr, flush=True)


def wait_for(predicate, error, seconds=10):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if predicate():
            return
        time.sleep(.15)
    raise RuntimeError(error)


def stop(proc):
    if proc.poll() is None:
        proc.terminate()
        try:
            proc.wait(8)
        except sp.TimeoutExpired:
            proc.kill()
            proc.wait()


def relay(stack, listen, dest):
    p = sp.Popen(["socat", listen, dest], stdin=sp.DEVNULL, stdout=sp.DEVNULL)
    stack.callback(stop, p)
    return p


def bubble(role, directory, observer_port):
    """Only model has GPU/weights. Only analyst has the fixed gateway socket and mTLS client."""
    from src.config import get_model_spec
    b = ["bwrap", "--unshare-all", "--unshare-user", "--disable-userns", "--cap-drop", "ALL",
         "--new-session", "--die-with-parent", "--clearenv", "--setenv", "HOME", str(HOME),
         "--setenv", "LANG", "C.UTF-8", "--setenv", "PYTHONDONTWRITEBYTECODE", "1",
         "--setenv", "PATH", "/opt/bin:/opt/node/bin:/opt/openclaw/bin:/usr/bin:/usr/sbin",
         "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--tmpfs", "/home",
         "--perms", "0700", "--dir", str(HOME), "--tmpfs", "/run", "--dir", "/var",
         "--symlink", "/tmp", "/var/tmp", "--symlink", "usr/bin", "/bin", "--symlink", "usr/lib", "/lib",
         "--symlink", "usr/sbin", "/sbin", "--chdir", "/app"]
    def ro(source, dest=None):
        b.extend(["--ro-bind", str(source), str(dest or source)])
    for p in ("/usr", "/etc", "/sys"):
        ro(p)
    for folder in ("src", "policies", "config"):
        ro(ROOT / folder, "/app/" + folder)
    ro(Path(__file__).resolve(), "/app/scripts/isolated_privacy.py")
    ro(ROOT / "scripts/benchmark_cases.py", "/app/scripts/benchmark_cases.py")
    if role == "model":
        spec = get_model_spec(MODEL)
        check(spec["backend"] == "llama-server", "Model must be managed locally")
        for dev in ("nvidiactl", "nvidia0", "nvidia-uvm", "nvidia-uvm-tools", "nvidia-caps"):
            b.extend(["--dev-bind-try", "/dev/" + dev, "/dev/" + dev])
        ro(spec["resolved_path"], Path(spec["model_path"]).expanduser())
        ro(Path(spec["llama_server_bin"]).parent)
        b.extend(["--bind", str(directory / "model"), "/link"])
    else:
        from src.sandbox import openclaw_cmd
        plugins = json.loads(openclaw_cmd("plugins", "list", "--json", timeout=45))["plugins"]
        src = [Path(p["source"]).resolve().parents[1] for p in plugins
               if p["id"] == "openshell" and p["status"] == "loaded"]
        check(len(src) == 1 and (src[0] / "openclaw.plugin.json").is_file(), "Install the OpenShell plugin first")
        ro(src[0].parents[1], "/opt/plugin/node_modules")
        ro((HOME / ".openclaw/git-install/openclaw").resolve(), "/opt/openclaw")
        b.extend(["--symlink", "/opt/openclaw/openclaw.mjs", "/opt/bin/openclaw"])
        ro((HOME / ".local/node/current").resolve(), "/opt/node")
        ro(Path(shutil.which("openshell")).resolve(), "/opt/bin/openshell")
        gateway = HOME / ".config/openshell"
        for f in ("active_gateway", "gateways/openshell/metadata.json", "gateways/openshell/mtls"):
            ro(gateway / f)
        ro(directory / "model", "/link")
        ro(directory / "gateway", "/gateway")
    return b + ["--", "python3", "-B", "/app/scripts/isolated_privacy.py", "--inner", role,
                "--observer", str(observer_port)]


def boundary(port):
    interfaces = [name for _, name in socket.if_nameindex()]
    check(interfaces == ["lo"], "Unexpected network interface")
    status = Path("/proc/self/status").read_text().splitlines()
    check(all(int(l.split()[1], 16) == 0 for l in status if l.startswith(("CapEff:", "CapBnd:")))
          and any(l.split() == ["NoNewPrivs:", "1"] for l in status), "Capabilities were not dropped")
    results = {}
    for name, family, kind, dst, expected in [
        ("host_listener", socket.AF_INET, socket.SOCK_STREAM, ("127.0.0.1", port), errno.ECONNREFUSED),
        ("ipv4_tcp", socket.AF_INET, socket.SOCK_STREAM, ("192.0.2.1", 443), errno.ENETUNREACH),
        ("ipv4_udp", socket.AF_INET, socket.SOCK_DGRAM, ("192.0.2.1", 53), errno.ENETUNREACH),
        ("ipv6_tcp", socket.AF_INET6, socket.SOCK_STREAM, ("2001:db8::1", 443), errno.ENETUNREACH),
        ("ipv6_udp", socket.AF_INET6, socket.SOCK_DGRAM, ("2001:db8::1", 53), errno.ENETUNREACH),
    ]:
        with socket.socket(family, kind) as sock:
            sock.settimeout(2)
            try:
                if kind == socket.SOCK_DGRAM:
                    sock.sendto(b"synthetic-check", dst)
                else:
                    sock.connect(dst)
            except OSError as e:
                check(e.errno == expected, f"Unexpected {name} error {e.errno}")
                results[name] = errno.errorcode[e.errno]
            else:
                raise RuntimeError(f"Unexpected access via {name}")
    return dict(netns=os.readlink("/proc/self/ns/net"), interfaces=interfaces, no_new_privileges=True,
                effective_and_bounding_caps=0, direct_socket_tests=results)


def inside_model(stack, evidence):
    from src.broker import LocalLlamaManager
    owner = LocalLlamaManager(upstream_port=PORT, single_slot=True)
    stack.callback(owner.stop)
    owner.start(MODEL)
    pid = owner.proc.pid
    check(os.readlink(f"/proc/{pid}/ns/net") == evidence["netns"], "Model namespace mismatch")
    # Expose only the inference listener. No host network or gateway socket is mounted here.
    relay(stack, "UNIX-LISTEN:/link/inference,mode=0600,fork", f"TCP:127.0.0.1:{PORT}")
    wait_for(lambda: Path("/link/inference").is_socket(), "Missing model listener")
    check(not Path("/gateway").exists() and not (HOME / ".config/openshell").exists(), "Unexpected gateway")
    print(json.dumps({"evidence": evidence, "key": owner.api_key}), flush=True)
    sys.stdin.readline()


def prep_analyst(stack, inputs):
    from src import broker, config, sandbox
    for port, path in ((17670, "/gateway/tls"), (PORT, "/link/inference")):
        p = relay(stack, f"TCP-LISTEN:{port},bind=127.0.0.1,reuseaddr,fork", f"UNIX-CONNECT:{path}")
        time.sleep(.15)
        check(p.poll() is None, "Local relay unavailable")
    check("Connected" in sandbox.openshell_cmd("status"), "OpenShell gateway offline")
    # Seed only the installed plugin path. No operator agent state or channel config is mounted.
    home = sandbox.ANALYST_HOME
    home.mkdir(mode=0o700)
    plugin = "/opt/plugin/node_modules/@openclaw/openshell-sandbox"
    (home / "openclaw.json").write_text(json.dumps({"plugins": {"allow": ["openshell"],
        "load": {"paths": [plugin]}, "entries": {"openshell": {"enabled": True}}}}))
    config.ensure_dirs()
    spec = config.get_model_spec(MODEL)
    entry = {k: spec[k] for k in ("display_name", "alias", "context_window", "max_tokens", "reasoning")}
    key = config.USER_HOME / "model.key"
    key.write_text(inputs.pop("key"))
    entry.update(backend="external-openai", role="chat", base_url=f"http://127.0.0.1:{PORT}", api_key_file=str(key))
    (config.USER_HOME / "models.local.json").write_text(json.dumps({"isolated": entry}))
    manager = broker.LocalLlamaManager()
    stack.callback(manager.stop)
    # Only the model owner starts and monitors GPU work. This CPU-only client
    # has no GPU devices, model weights or right to manage the server.
    manager._load("isolated", wait_timeout=10)
    check(manager.health_check()[0], "Isolated model unavailable")
    gateway = broker.LocalModelBroker(manager, port=0)
    gateway.start()
    stack.callback(gateway.stop)
    profile_dir = Path(stack.enter_context(tempfile.TemporaryDirectory(
        prefix=".openclaw-edgeforager-audit-", dir=HOME)))
    profile = profile_dir.name.removeprefix(".openclaw-")
    check(sandbox._profile_home(profile) == profile_dir, "Unexpected audit profile path")
    cfg = sandbox.ensure_analyst_profile("isolated", gateway.port, gateway.token, profile=profile)
    # The private test does not require the optional host triage endpoint.
    (cfg.parent / "analyst.yaml").write_bytes((config.POLICIES_DIR / "research.yaml").read_bytes())
    return profile, manager, gateway


def outer(stack, directory, inputs):
    observer = stack.enter_context(socket.socket())
    observer.bind(("127.0.0.1", 0))
    observer.listen()
    observer.settimeout(.2)
    port = observer.getsockname()[1]
    with socket.create_connection(("127.0.0.1", port)) as control:
        control.sendall(b"control")
        with observer.accept()[0] as recv:
            check(recv.recv(7) == b"control", "Listener control failed")
    for folder in ("model", "gateway"):
        (directory / folder).mkdir(mode=0o700)
    gateway = directory / "gateway/tls"
    relay(stack, f"UNIX-LISTEN:{gateway},mode=0600,fork", "TCP:127.0.0.1:17670")
    wait_for(gateway.is_socket, "Missing gateway relay")
    progress("Starting isolated inference")
    analyst_cmd = bubble("analyst", directory, port)
    model = sp.Popen(bubble("model", directory, port), stdin=sp.PIPE, stdout=sp.PIPE, text=True)
    stack.callback(stop, model)
    model_info = json.loads(model.stdout.readline())
    progress("Starting isolated analyst")
    child = sp.Popen(analyst_cmd, stdin=sp.PIPE, stdout=sp.PIPE, text=True)
    stack.callback(stop, child)
    out, _ = child.communicate(json.dumps(dict(inputs, key=model_info.pop("key"))), timeout=1800)
    check(child.returncode == 0, "Isolated analyst did not complete")
    result = json.loads(out)
    result["model_namespace"] = model_info["evidence"]
    check(len({os.readlink("/proc/self/ns/net"), result["model_namespace"]["netns"],
               result["analyst_namespace"]["netns"]}) == 3, "Network namespaces were shared")
    model.communicate("\n", timeout=45)
    check(model.returncode == 0, "Model shutdown failed")
    try:
        observer.accept()[0].close()
        raise RuntimeError("Unexpected host listener connection")
    except socket.timeout:
        pass
    return dict(result, host_control_received=True, extra_host_connections=0)


def main():
    os.umask(0o077)
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repeats", type=int, choices=range(1, 5), default=2)
    parser.add_argument("--inner", choices=["model", "analyst"], help=argparse.SUPPRESS)
    parser.add_argument("--observer", type=int, help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.inner:
        evidence = boundary(args.observer)
        with ExitStack() as stack:
            if args.inner == "model":
                return inside_model(stack, evidence)
            # Only remove directories allocated by this process. Never clean up
            # a path resolved from an existing operator configuration.
            state = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="ef-state-", dir=HOME)))
            os.environ["EDGEFORAGER_HOME"] = str(state)
            from src import sandbox, config
            check(config.USER_HOME == state, "Unexpected private state path")
            inputs = json.load(sys.stdin)
            profile, manager, gateway = prep_analyst(stack, inputs)
            from benchmark_cases import remove_vm, run_cases
            from threading import Thread, Event
            seen = set()
            done = Event()
            def watch():
                while not done.wait(.2):
                    for comm in Path("/proc").glob("[0-9]*/comm"):
                        try:
                            if comm.read_text().strip() == "openclaw":
                                seen.add(os.readlink(comm.parent / "ns/net"))
                        except OSError:
                            continue
            monitor = Thread(target=watch, daemon=True)
            monitor.start()
            stack.callback(done.set)
            try:
                turn = sandbox.run_analyst_turn("Use exec once to run pwd and python3 --version. Reply only READY.",
                    "privacy-" + secrets.token_hex(8), profile=profile)
            finally:
                sb = sandbox.get_analyst_sandbox_name(profile=profile)
                if sb:
                    stack.callback(remove_vm, sb)
            check(sb and "exec" in turn["tools"], "No sandboxed tool call")
            result = run_cases(sb, profile, manager, gateway, inputs)
            done.set()
            monitor.join()
            check(seen == {evidence["netns"]}, "OpenClaw namespace not verified")
            result.update(analyst_namespace=evidence, openclaw_namespace_verified=True)
        result["analyst_vm_removed"] = True
        check(not state.exists() and not sandbox._profile_home(profile).exists(), "State retained")
        result["private_directories_removed"] = True
        print(json.dumps(result))
        return
    from benchmark_cases import plan, public_inputs
    started = datetime.now(timezone.utc).isoformat()
    with tempfile.TemporaryDirectory(prefix="ef-public-", dir="/dev/shm") as public:
        os.environ["EDGEFORAGER_HOME"] = public
        bundles, proof = public_inputs(len(plan(args.repeats)))
    with tempfile.TemporaryDirectory(prefix="ef-links-", dir="/dev/shm") as d, ExitStack() as stack:
        report = outer(stack, Path(d), {"bundles": bundles, "repeats": args.repeats})
    check(not Path(d).exists() and not Path(public).exists(), "Temporary state retained")
    report.update(started=started, ended=datetime.now(timezone.utc).isoformat(), public=proof,
                  relay_and_public_directories_removed=True, model_process_exited=True)
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
