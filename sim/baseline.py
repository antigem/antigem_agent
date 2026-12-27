"""Linux B01 launch probe. Run after cargo build --release from the workspace root."""
import json
import os
from pathlib import Path
from statistics import median
import subprocess
from time import monotonic_ns

binary = Path("target/release/antigem")
recording = json.loads(Path("examples/replay.json").read_bytes())
results = {key: [] for key in ("empty", "completed", "cancelled")}
for _ in range(11):
    for key, samples in results.items():
        data = dict(recording)
        if key == "cancelled":
            data["stop_after"] = 1
        start = monotonic_ns()
        proc = subprocess.Popen([binary, "replay"], stdin=subprocess.PIPE,
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, env={})
        assert proc.stderr.readline().startswith(b"Ready")
        ready = monotonic_ns()
        stats = Path(f"/proc/{proc.pid}/status").read_text().splitlines()
        ready_kib = int(next(l for l in stats if l.startswith("VmHWM:")).split()[1])
        threads = int(next(l for l in stats if l.startswith("Threads:")).split()[1])
        children = Path(f"/proc/{proc.pid}/task/{proc.pid}/children").read_text()
        assert not children
        if key != "empty":
            proc.stdin.write(json.dumps(data).encode())
        proc.stdin.close()
        stream = [json.loads(l) for l in proc.stdout]
        _, status, usage = os.wait4(proc.pid, 0)
        proc.returncode = os.waitstatus_to_exitcode(status)
        end = monotonic_ns()
        if key == "empty":
            assert proc.returncode == 1 and not stream  # EOF without a recording
        else:
            assert proc.returncode == 0 and stream[-1]["kind"].lower() == key
        samples.append([(ready-start)//1000, (end-start)//1000, ready_kib, usage.ru_maxrss, threads])
print("binary bytes", binary.stat().st_size)
for name, samples in results.items():
    print(name, "min, median, max (ready us, harness total us, ready HWM KiB, wait4 peak including launcher KiB, threads at ready)")
    for values in zip(*samples):
        print(min(values), median(values), max(values))
Path("target/b01.json").write_text(json.dumps(results))
