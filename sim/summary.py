"""Make a small, content-free B11 table from the local simulator report."""
import json
from pathlib import Path
from statistics import median
import sys


def rows(report):
    case, = [r for r in report["reports"] if r["case"]["id"] == "long-chat"]
    if case["status"] != "passed offline" or not case["cleanup"]:
        raise ValueError("incomplete benchmark")
    measurements = case["observed"]["metrics"]["runs"]
    if len(measurements) != 15:
        raise ValueError("expected five complete matched waves")
    groups = {}
    for i, run in enumerate(measurements):
        size = run["messages"]
        samples = run["samples"]
        cycles = [sample for sample in samples if sample["stage"] == "cycle"]
        if len(cycles) != 10 or samples[-1]["stage"] != "closed":
            raise ValueError("missing phase")
        data = {
            "wave": i // 3 + 1,
            "messages": size,
            "database": run["storedBytes"],
            "ready": samples[0]["extra"]["ready_us"],
            "peak": run["peakKiB"],
            "stage": run["stageOfPeak"],
            "settled": run["settledKiB"],
            "growth": cycles[-1]["rssKiB"] - cycles[0]["rssKiB"],
            "tracked": run["trackedPeak"],
            "io": dict(line.split(": ") for line in run["io"].splitlines()),
            "closed": samples[-1],
        }
        if data["closed"]["stats"]["current"] or data["closed"]["fds"] > 3:
            raise ValueError("resources left open")
        groups.setdefault(size, []).append(data)
    if sorted(groups) != [1000, 100000, 1000000] or any(len(v) != 5 for v in groups.values()):
        raise ValueError("missing history size")
    return groups


if __name__ == "__main__":
    path = Path(sys.argv[1] if len(sys.argv) > 1 else "target/sim/release.json")
    data = json.loads(path.read_text())
    groups = rows(data)
    print("| Messages | Trial | SQLite bytes | Ready µs | Peak KiB | First peak | Settled KiB | Δ 10→100 KiB | Tracked peak bytes | Read bytes | Written bytes |")
    print("| ---: | ---: | ---: | ---: | ---: | --- | ---: | ---: | ---: | ---: | ---: |")
    for size, cases in groups.items():
        for r in cases:
            print("| {messages} | {wave} | {database} | {ready} | {peak} | {stage} | {settled} | {growth} | {tracked} | {io[read_bytes]} | {io[write_bytes]} |".format(**r))
    for size, cases in groups.items():
        print(size, "peak maximum", max(r["peak"] for r in cases), "settled median",
              median(r["settled"] for r in cases), "ready median",
              median(r["ready"] for r in cases), file=sys.stderr)
