"""Additional local handoff scaling diagnostic. Use a disposable CLI store only."""
import json
import os
from pathlib import Path
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import time

BINARY = Path("target/debug/antigem").absolute()


def run(home):
    def cli(*args, data=None):
        raw = subprocess.check_output([BINARY, "thread", home, *args], env={}, cwd=home,
                                      input=json.dumps(data).encode(), timeout=45)
        return json.loads(raw)

    def origin(name):
        binding = dict(threadId=name, sessionId=name, host="local", workspace="project",
                       ownerGeneration=1, provider=name, profile=name, account=name)
        cli("session", data=binding)
        return dict(local=binding, runtime="rust", model="basic", instance=name, native_id=name, generation=1)

    src, dest = origin("first"), origin("second")
    cli("create", "visible", data=src)
    template = json.dumps(dict(source=src, receipt="receipt-NUM",
                               parts=[dict(position=0, **{"class": "text"})]), separators=(",", ":"))
    limits = dict(window=8192, history=4096, instructions=0, tools=0, attachments=0, overhead=50,
                  response=512, margin=50)
    offer = dict(target=dest, evidence="empty", authorized=True, quiescent=True, allow_model_change=False,
                 profile_revision=1, tools_revision=1, limits=limits)
    previous = 0
    for size in (1000, 100000, 1000000):
        # Bypass per-turn fsync only for bulk synthetic fixture preparation.
        connection = sqlite3.connect(home / "agent.sqlite")
        with connection:
            connection.execute("""WITH RECURSIVE r(n) AS
                (VALUES(?) UNION ALL SELECT n+1 FROM r WHERE n<?)
                INSERT INTO messages(session,position,role,preview,bytes)
                SELECT 'first',n,'note','bounded',7 FROM r""", (previous + 1, size))
            connection.execute("""INSERT INTO portable_turns
                SELECT 'visible',position,session,'receipt-'||position,3,position,
                CAST(replace(replace(?,'NUM',position),'"position":0','"position":'||position) AS BLOB)
                FROM messages WHERE session='first' AND position>?""", (template, previous))
            connection.execute("UPDATE portable_routes SET cursor=?,last_source=? WHERE session='first'",
                               (size, size))
            connection.execute("UPDATE portable_threads SET tip=?,revision=revision+? WHERE id='visible'",
                               (size, size - previous))
        connection.close()
        previous = size
        elapsed, peaks = [], []
        for iteration in range(3):
            nonce = f"preview-{size}-{iteration}"
            revision = cli("visible", "status")["revision"]
            plan = dict(nonce=nonce, revision=revision, request="current", offer=offer, policy="smart", after=0)
            with tempfile.TemporaryFile(dir=home) as out:
                start = time.monotonic_ns()
                with subprocess.Popen([BINARY, "thread", home, "visible", "preview"], cwd=home, env={},
                                      stdin=subprocess.PIPE, stdout=out) as proc:
                    proc.stdin.write(json.dumps(plan).encode())
                    proc.stdin.close()
                    _, status, result = os.wait4(proc.pid, 0)
                    proc.returncode = os.waitstatus_to_exitcode(status)
                    assert proc.returncode == 0
                elapsed.append((time.monotonic_ns() - start) // 1000)
                peaks.append(result.ru_maxrss // (1024 if sys.platform == "darwin" else 1))
                out.seek(0)
                review = json.load(out)
            included = review["manifest"]["included"]
            assert 0 < len(included) <= 128 and included == list(range(size - len(included) + 1, size + 1))
            assert len(review["text"].encode()) < 4500
            assert cli("visible", "decline", nonce)["current"]["native"] == src
        print(f"{size} turns, {len(included)} previews of messages in final packet, "
              f"median {statistics.median(elapsed)} us, wait4 max {max(peaks)} KiB")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        run(Path(directory))
