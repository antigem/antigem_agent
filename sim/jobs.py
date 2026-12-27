"""End-to-end P06 approval, rewrite and job receipt using a harness-owned child."""
import http.server
import json
import os
from pathlib import Path
import pty
import select
import shutil
import subprocess
import tempfile
import threading
import time

CLI = Path("target/debug/antigem").absolute()
HELPER = Path("target/release/antigem-sim").absolute()
BLANK = json.loads(Path("examples/blank.json").read_text())
CANARY = b"synthetic-split-value"


def run(swap=False):
    requests = []
    failures = []

    class Peer(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            try:
                size = int(self.headers["Content-Length"])
                assert self.path == "/chat" and size < 100000
                raw = self.rfile.read(size)
                assert CANARY not in raw
                body = json.loads(raw)
                steps = body["messages"]
                assert "run_process" in {item["function"]["name"] for item in body["tools"]}
                requests.append(len(steps))
                if len(steps) == 1:
                    name = "run_process"
                    args = dict(program="fixture", args=["--job-helper", "rewrite"], environment=["FIXTURE"])
                elif len(steps) == 3:
                    summary = json.loads(steps[-1]["content"])
                    assert summary["state"] == "Running"
                    args = {"id": summary["id"]}
                    name = "read_output"
                else:
                    assert len(steps) == 5
                    output = json.loads(steps[-1]["content"])
                    assert output["summary"]["code"] == 0
                    assert "[redacted]" in output["content"] and "diagnostic" in output["content"]
                    name = None
                message = {"role": "assistant"}
                if name:
                    message["tool_calls"] = [{"id": f"id-{len(steps)}", "type": "function",
                                              "function": {"name": name, "arguments": json.dumps(args)}}]
                else:
                    message["content"] = "Finished"
                reply = json.dumps({"choices": [{"message": message, "finish_reason": "tool_calls" if name else "stop"}]}).encode()
                self.send_response(200)
                self.send_header("Content-Length", str(len(reply)))
                self.end_headers()
                self.wfile.write(reply)
            except Exception:
                failures.append("exchange")

    with tempfile.TemporaryDirectory() as home, http.server.HTTPServer(("127.0.0.1", 0), Peer) as peer:
        env = {"HOME": home}
        root = Path(home, "project")
        root.mkdir()
        (root / "harness-owned").touch()
        state = Path(home, "private")
        state.mkdir(mode=0o700)
        profile = dict(BLANK, preset="coding", credential=None,
                       endpoint=f"http://127.0.0.1:{peer.server_port}/chat")
        Path(home, "profile.json").write_text(json.dumps(profile))

        def cli(*args):
            return json.loads(subprocess.check_output([CLI, *args], env=env, cwd=home, timeout=10))

        approved = HELPER
        if swap:
            approved = Path(home, "approved-helper")
            shutil.copy(HELPER, approved)
        sha = cli("policy", "digest", approved)
        program = dict(executable=str(approved), sha256=sha,
                       arguments=[["--job-helper", "rewrite"], ["--job-helper", "capture"]],
                       isolation="trusted_process", environment={"FIXTURE": "yes"})
        policy = {"mode": "trusted", "programs": {"fixture": program}, "hooks": [
            {"id": "safe-rewrite", "event": "before_command", "priority": 0,
             "action": {"kind": "replace", "field": "args", "value": ["--job-helper", "capture"]}},
            {"id": "redact", "event": "job_finished", "priority": 0,
             "action": {"kind": "redact", "literal": CANARY.decode()}}]}
        config = Path(home, "policy.json")
        config.write_text(json.dumps(policy))
        config.chmod(0o600)
        master, slave = pty.openpty()
        child = subprocess.Popen([CLI, "code", "profile.json", root, state, config], cwd=home,
                                 stdin=slave, stdout=slave, stderr=slave, env=env)
        os.close(slave)
        thread = threading.Thread(target=peer.serve_forever, args=(0.02,), daemon=True)
        thread.start()

        def wait(needle):
            output = bytearray()
            until = time.monotonic() + 10
            while needle not in output:
                assert time.monotonic() < until
                if select.select([master], [], [], 0.2)[0]:
                    output.extend(os.read(master, 4096))
                    assert len(output) < 131072 and CANARY not in output
            return output

        try:
            wait(b"Message ")
            os.write(master, b"Test one job\n")
            wait(b"Anything else stops.")
            os.write(master, b"send\n")
            preview = wait(b"Enter approve")
            assert b"rewrite" in preview and b"capture" in preview
            assert not list(state.glob("*.start"))
            if swap:
                # Replacement deliberately has the same bytes but a new inode.
                replacement = Path(home, "replacement-helper")
                shutil.copy(HELPER, replacement)
                os.replace(replacement, approved)
            os.write(master, b"approve\n")
            result = wait(b"Anything else stops.")
            if swap:
                assert b"RevisionConflict" in result and not list(state.glob("*.start"))
                os.write(master, b"stop\n")
                assert child.wait(timeout=10) != 0 and requests == [1]
                print("Changed executable refused before process dispatch")
                return
            until = time.monotonic() + 10
            while not list(state.glob("*.finish")):
                assert time.monotonic() < until
                time.sleep(0.01)
            os.write(master, b"/jobs\n")
            wait(b"Exited")
            os.write(master, b"send\n")
            wait(b"Anything else stops.")
            os.write(master, b"send\n")
            assert child.wait(timeout=10) == 0 and not failures
            assert requests == [1, 3, 5]
            sid = cli("sessions", state, "list")[0]["binding"]["sessionId"]
            job, = list(state.glob("*.finish"))
            summary = cli("sessions", state, "job", sid, job.stem)
            assert summary["state"] == "Exited" and summary["code"] == 0
            export = subprocess.check_output([CLI, "sessions", state, "export", sid], env=env, cwd=home)
            assert CANARY not in export and b"PolicyChecked" in export and b"safe-rewrite" in export
            print("Reviewed rewrite, supervised launch, filtered output, scoped receipt and audit passed")
        finally:
            if child.poll() is None:
                child.kill()
                child.wait()
            os.close(master)
            peer.shutdown()
            thread.join()


if __name__ == "__main__":
    run()
    run(swap=True)
