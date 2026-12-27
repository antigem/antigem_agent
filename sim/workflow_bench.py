"""Matched Linux B06 measurements. Prepare the binaries listed in docs/workflows.md."""
from pathlib import Path
from statistics import median
import subprocess
import os
import sys
import time
import json

MODES = ("native", "structured", "rhai")
DIR = Path("target/p10-variants")
RECORDING = Path("examples/replay.json").read_bytes()
SIM = Path(sys.argv[1] if len(sys.argv) > 1 else "target/release/antigem-sim").resolve()


def startup(mode):
    binary = DIR / mode
    begin = time.monotonic_ns()
    process = subprocess.Popen([binary, "replay"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                               stderr=subprocess.PIPE, env={})
    try:
        assert process.stderr.readline() == b"Ready for offline replay\n"
        ready = time.monotonic_ns()
        data = Path(f"/proc/{process.pid}/status").read_text().splitlines()
        assert int(next(line.split()[1] for line in data if line.startswith("Threads:"))) == 1
        hwm = int(next(line.split()[1] for line in data if line.startswith("VmHWM:")))
        stdout, _ = process.communicate(RECORDING, timeout=5)
        assert process.returncode == 0 and json.loads(stdout.splitlines()[-1])["kind"] == "Completed"
        return {"readyUs": (ready-begin)//1000, "readyKiB": hwm, "binary": binary.stat().st_size}
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()


def sample(case):
    child = subprocess.Popen([SIM, "case", case], env={}, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    high = 0
    end = time.monotonic() + 20
    try:
        while child.poll() is None:
            if time.monotonic() >= end:
                raise TimeoutError(case)
            try:
                if os.readlink(f"/proc/{child.pid}/exe") == str(SIM):
                    lines = Path(f"/proc/{child.pid}/status").read_text().splitlines()
                    high = max(high, next((int(row.split()[1]) for row in lines if row.startswith("VmHWM:")),0))
            except (FileNotFoundError, ProcessLookupError):
                break
            time.sleep(.001)
        assert child.wait(timeout=5) == 0
        row, = json.loads(Path("target/sim/case.json").read_text())["reports"]
        assert row["case"]["id"]==case and row["cleanup"] and row["observed"]["external_attempts"] == 0
        assert high and high<128*1024
        return {"highKiB":high,"elapsedUs":row["elapsedUs"],"metrics":row["observed"]["metrics"]}
    finally:
        if child.poll() is None:
            child.kill()
            child.wait()


def report(data):
    for name, runs in data["startup"].items():
        ready=[r["readyUs"] for r in runs]
        print(name, "bytes",runs[0]["binary"],"ready us",min(ready),median(ready),max(ready),
              "ready KiB",median(r["readyKiB"] for r in runs),file=sys.stderr)
    print("Maximum sampled Linux VmHWM KiB per workload",file=sys.stderr)
    for name,runs in data["cases"].items():
        print(name,max(r["highKiB"] for r in runs),file=sys.stderr)
    trials = [case["metrics"]["trials"] for case in data["cases"]["workflow-corpus"]]
    print("| Task | Mode | Language | Model requests | Service calls | Writes | Denials | Model request bytes | Local bytes | Estimated input | Estimated output | Simulated µ | Median µs |")
    print("| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |")
    for group in zip(*trials):
        row=group[0]
        fields=["task","mode","language","modelRequests","reads","writes","blocked","modelRequestBytes",
                "localResultBytes","estimatedInput","estimatedOutput","simulatedMicros"]
        assert all(all(row[k]==s[k] for k in fields) for s in group)
        values=[row[k] for k in fields]
        values[4]+=values[5]
        values[2]=("direct under "+values[2]) if row["direct"] and values[2] else (values[2] or "direct")
        print("|"," | ".join(str(v) for v in values),"|",median(r["elapsedUs"] for r in group),"|")


if __name__=="__main__":
    data={"startup":{mode:[] for mode in MODES},"cases":{f"workflow-{s}":[] for s in ("corpus","recovery","pressure","limits")}}
    for i in range(11):
        n=i%3
        for mode in MODES[n:]+MODES[:n]:
            data["startup"][mode].append(startup(mode))
        if i<5:
            cases=list(data["cases"])
            for name in cases[i%4:]+cases[:i%4]:
                data["cases"][name].append(sample(name))
    Path("target/workflow-bench.json").write_text(json.dumps(data))
    report(data)
