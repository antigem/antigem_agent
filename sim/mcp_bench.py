"""Observe Linux VmHWM for B04 and B05 outside the measured process."""
import json
import os
from pathlib import Path
from statistics import median
import subprocess
import sys
import time


def probe(binary, scenario):
    process = subprocess.Popen([binary, "case", scenario], env={}, stdout=subprocess.PIPE,
                               stderr=subprocess.PIPE)
    path = Path("/proc", str(process.pid))
    peak = 0
    try:
        while process.poll() is None:
            try:
                if os.readlink(path / "exe") == str(binary):
                    status = (path / "status").read_text()
                    peak = max(peak, next((int(row.split()[1]) for row in status.splitlines()
                                           if row.startswith("VmHWM:")), 0))
            except (FileNotFoundError, ProcessLookupError):
                break
            time.sleep(.005)
        assert process.wait(timeout=30) == 0
        assert 0 < peak < 128 * 1024
        report = json.loads(Path("target/sim/case.json").read_text())
        case, = report["reports"]
        assert case["case"]["id"] == scenario and case["status"] == "passed offline"
        assert case["observed"]["external_attempts"] == 0 and case["cleanup"]
        return {"peakKiB": peak, "us": case["elapsedUs"], **case["observed"]["metrics"]}
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()


def benchmark(binary):
    results = {key: [] for key in ("mcp-scale", "mcp-search-prefix", "mcp-live-change")}
    for round_no in range(5):
        order = list(results)
        for key in order[round_no % 3:] + order[:round_no % 3]:
            results[key].append(probe(binary, key))
    for name, values in results.items():
        print(name, "max observed peak KiB", max(v["peakKiB"] for v in values),
              "median total us", median(v["us"] for v in values))
    hits = [n for case in results["mcp-scale"] for n in case["searchUs"]]
    print("search us", min(hits), median(hits), max(hits))
    Path("target/mcp-bench.json").write_text(json.dumps(results))


if __name__ == "__main__":
    benchmark(Path(sys.argv[1] if len(sys.argv) > 1 else "target/release/antigem-sim").resolve())
