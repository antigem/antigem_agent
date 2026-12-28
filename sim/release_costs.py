"""Linux CLI startup and idle measurements. Run after package_review.py."""
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import time

BASE = Path(__file__).resolve().parents[1]
INSPECTION = BASE / "target/inspection"
RECORDING = (BASE / "examples/replay.json").read_bytes()


def require(ok, detail):
    if not ok:
        raise ValueError(detail)


def observe(proc):
    root = Path("/proc", str(proc.pid))
    status = dict(line.split(":", 1) for line in (root / "status").read_text().splitlines())
    require(int(status["Threads"]) == 1, "unexpected idle worker")
    require(not (root / "task" / str(proc.pid) / "children").read_text().strip(), "child at rest")
    fds = list((root / "fd").iterdir())
    require(not any(p.readlink().as_posix().startswith("socket:") for p in fds), "socket at rest")
    stat = (root / "stat").read_text().split()
    return dict(rssKiB=int(status["VmRSS"].split()[0]), hwmKiB=int(status["VmHWM"].split()[0]),
                cpuTicks=int(stat[13]) + int(stat[14]), fds=len(fds), threads=int(status["Threads"]),
                voluntary=int(status["voluntary_ctxt_switches"]),
                involuntary=int(status["nonvoluntary_ctxt_switches"]))


def launch(binary, home):
    start = time.monotonic_ns()
    proc = subprocess.Popen([binary, "replay"], cwd=home, env={}, stdin=subprocess.PIPE,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    require(proc.stderr.readline() == b"Ready for offline replay\n", "missing ready event")
    return proc, (time.monotonic_ns() - start) // 1000


def finish(proc):
    stdout, err = proc.communicate(RECORDING, timeout=15)
    require(not proc.returncode and not err, "replay failed")
    events = [json.loads(line) for line in stdout.splitlines()]
    require(events[-1]["kind"] == "Completed" and
            [e["seq"] for e in events] == list(range(1, len(events) + 1)), "replay did not complete once")


def measure(home):
    packages = json.loads((INSPECTION / "packages.json").read_bytes())
    names = ["lean", "default", "full"]
    results = {}
    for name in names:
        digest = hashlib.sha256((INSPECTION / name / "antigem").read_bytes()).hexdigest()
        require(digest == packages["variants"][name]["sha256"], "changed binary")
        results[name] = dict(sha256=digest, launch=[], idle=[])
    for i in range(11):
        for name in names[i % 3:] + names[:i % 3]:
            proc, ready = launch(INSPECTION / name / "antigem", home)
            with proc:
                snapshot = observe(proc)
                finish(proc)
            results[name]["launch"].append(dict(readyUs=ready, **snapshot))
    for name in names:
        print(name, "startup us", [r["readyUs"] for r in results[name]["launch"]], flush=True)
    # Wait on the same empty input for every build. No periodic CLI work.
    processes = {}
    try:
        for name in names:
            processes[name], _ = launch(INSPECTION / name / "antigem", home)
        start = time.monotonic()
        for point in (0, 300, 900, 1800):
            time.sleep(max(0, start + point - time.monotonic()))
            for name, proc in processes.items():
                require(proc.poll() is None, "idle CLI exited")
                row = dict(atSeconds=round(time.monotonic() - start, 3), **observe(proc))
                results[name]["idle"].append(row)
                print(name, row, flush=True)
        for name, proc in processes.items():
            finish(proc)
            results[name]["completedAfterIdle"] = True
    finally:
        for proc in processes.values():
            if proc.poll() is None:
                proc.terminate()
            proc.wait(timeout=15)
    require(not list(Path(home).iterdir()), "replay created persistent state")
    return results


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as private:
        measurements = measure(private)
    (INSPECTION / "costs.json").write_text(json.dumps(measurements, indent=2) + "\n")
    print("Interleaved launches, idle sampling and terminal replays passed")
