"""Independent Linux release witness. Run only inside a loopback-only guest.
Trace only the simulator and its descendants. Keep no raw trace or payloads.
Run the ordinary untraced release afterwards for performance measurements.
"""
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
SIM = ROOT / "target/release/antigem-sim"
REPORTS = ROOT / "target/sim"
SYSCALLS = "bind,getsockname,connect,sendto,sendmsg,sendmmsg"


def isolated():
    if {p.name for p in Path("/sys/class/net").iterdir()} != {"lo"}:
        raise ValueError("Independent audit requires a Linux guest with loopback only")


def audit(records):
    # Rejoin concurrent calls before interpreting their endpoints.
    unfinished, ports = {}, set()
    connections = binds = addressed = 0
    for line in records:
        head = re.match(r"^\s*(\d+)\s+(.*)", line)
        if not head:
            if line.strip():
                raise ValueError("unexpected trace format")
            continue
        pid, call = head.groups()
        if call.startswith(("--- ", "+++ ")):
            continue
        if call.endswith("<unfinished ...>"):
            if pid in unfinished:
                raise ValueError("nested trace record")
            unfinished[pid] = call.removesuffix("<unfinished ...>")
            continue
        resumed = re.match(r"<\.\.\. (\w+) resumed>(.*)", call)
        if resumed:
            original = unfinished.pop(pid, "")
            if not original.startswith(resumed[1] + "("):
                raise ValueError("missing trace record")
            call = original + resumed[2]
        name = call.partition("(")[0]
        if name not in SYSCALLS.split(","):
            raise ValueError("unknown socket operation")
        families = re.findall(r"sa_family=(\w+)", call)
        if not families:
            if name in ("connect", "bind"):
                raise ValueError("unidentified address")
            continue
        if families == ["AF_UNIX"] and name == "getsockname":
            continue
        if any(f not in ("AF_INET", "AF_INET6") for f in families):
            raise ValueError("unexpected socket family")
        addresses = re.findall(r'(?:inet_addr\(|inet_pton\(AF_INET6, )"([^"]+)"', call)
        numbers = re.findall(r"sin6?_port=htons\((\d+)\)", call)
        if len(addresses) != len(families) or len(numbers) != len(families):
            raise ValueError("incomplete endpoint trace")
        for addr, number in zip(addresses, numbers):
            endpoint = (addr, int(number))
            if not ipaddress.ip_address(addr).is_loopback:
                raise ValueError("non-loopback destination observed")
            if name == "bind":
                if endpoint[1] != 0:
                    raise ValueError("unexpected fixed listener")
                binds += 1
            elif name == "getsockname":
                if endpoint[1] and re.search(r"= 0$", call):
                    ports.add(endpoint)
            else:
                if endpoint not in ports:
                    raise ValueError("destination outside the observed fixture ports")
                connections += name == "connect"
                addressed += 1
    if unfinished or not connections or not binds or not ports:
        raise ValueError("incomplete network witness")
    return dict(loopbackBinds=binds, loopbackConnects=connections, observedLocalEndpoints=len(ports),
                addressedOperations=addressed, outsideDestinations=0)


def main():
    isolated()
    tracer = shutil.which("strace")
    if not tracer:
        raise RuntimeError("strace required for the separate network witness")
    REPORTS.mkdir(parents=True, exist_ok=True)
    output = REPORTS / "network-audit.json"
    output.write_text('{"status":"incomplete"}\n')
    with tempfile.TemporaryDirectory() as root:
        trace = Path(root, "network")
        command = [tracer, "-qq", "-f", "--seccomp-bpf", "-s", "0", "-o", trace, "-e", "trace=" + SYSCALLS,
                   "/usr/bin/env", "-i", SIM, "release"]
        env = {k: os.environ[k] for k in ("LD_LIBRARY_PATH",) if k in os.environ}
        subprocess.run(command, cwd=root, env=env, check=True)
        isolated()
        with trace.open() as log:
            metrics = audit(log)
    summary = json.loads((REPORTS / "release-summary.json").read_bytes())
    if summary["status"] != "passed offline" or summary["externalAttempts"] or summary["realSpendMicros"]:
        raise ValueError("inconsistent release result")
    metrics.update(status="passed offline", sourceSha256=summary["sourceSha256"],
                   binarySha256=hashlib.sha256(SIM.read_bytes()).hexdigest(), executed=summary["executed"],
                   seed=summary["seed"], interfaces=["lo"], traced=SYSCALLS.split(","),
                   tracer=subprocess.check_output([tracer, "-V"], env=env, text=True).splitlines()[0])
    output.write_text(json.dumps(metrics, indent=2) + "\n")
    print("Verified network destinations", metrics)


if __name__ == "__main__":
    main()
