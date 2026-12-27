"""Linux CLI smoke test. Temporary data, ephemeral loopback and no account."""
import http.server
import json
import os
from pathlib import Path
import pty
import select
import subprocess
import tempfile
import threading
import time

BINARY = Path("target/debug/antigem").absolute()
PROFILE = json.loads(Path("examples/blank.json").read_text())


def exercise(mode):
    requests = []
    failures = []

    class Peer(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            try:
                assert self.path == "/chat"
                assert self.headers.get("Authorization") is None
                n = int(self.headers["Content-Length"])
                assert 0 < n <= 65536
                body = json.loads(self.rfile.read(n))
                assert "SYNTHETIC_PRIVATE" not in json.dumps(body)
                steps = body["messages"]
                requests.append(len(steps))
                args = {"path": "config/retry.txt"}
                if len(requests) == 1:
                    assert args["path"] not in json.dumps(steps)
                    name = "read_file"
                elif len(requests) == 2:
                    assert steps[-1]["tool_call_id"] == "call-1"
                    read = json.loads(steps[-1]["content"])
                    assert read["text"] == "max_attempts=2\n"
                    name = "apply_patch"
                    args.update(revision=read["revision"], old="max_attempts=2", new="max_attempts=3")
                else:
                    assert len(requests) == 3 and steps[-1]["tool_call_id"] == "call-2"
                    assert ("applied" in steps[-1]["content"]) == (mode == "approve")
                    name = None
                message = {"role": "assistant"}
                if name:
                    message["tool_calls"] = [{"id": f"call-{len(requests)}", "type": "function",
                                               "function": {"name": name, "arguments": json.dumps(args)}}]
                else:
                    message["content"] = "Result acknowledged."
                payload = json.dumps({"choices": [{"index": 0, "message": message,
                                                  "finish_reason": "tool_calls" if name else "stop"}]}).encode()
                self.send_response(200)
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)
            except Exception:
                failures.append("unexpected HTTP exchange")

    with tempfile.TemporaryDirectory() as home, http.server.HTTPServer(("127.0.0.1", 0), Peer) as httpd:
        root = Path(home, "project")
        file = root / "config/retry.txt"
        state = Path(home, "journal")
        state.mkdir(mode=0o700)
        file.parent.mkdir(parents=True)
        file.write_text("max_attempts=2\n")
        (root / ".env").write_text("SYNTHETIC_PRIVATE")
        profile = dict(PROFILE, preset="coding", credential=None,
                       endpoint=f"http://127.0.0.1:{httpd.server_port}/chat")
        Path(home, "profile.json").write_text(json.dumps(profile))
        server = threading.Thread(target=httpd.serve_forever, args=(0.02,), daemon=True)
        server.start()
        master, slave = pty.openpty()
        proc = subprocess.Popen([BINARY, "code", "profile.json", root, state], cwd=home,
                                env={"HOME": home}, stdin=slave, stdout=slave, stderr=slave)
        os.close(slave)
        buffer = bytearray()

        def wait(marker, reply):
            end = time.monotonic() + 5
            while marker not in buffer:
                assert time.monotonic() < end, "timed out waiting for " + marker.decode()
                if select.select([master], [], [], 0.25)[0]:
                    buffer.extend(os.read(master, 4096))
                    assert len(buffer) < 65536
            assert b"SYNTHETIC_PRIVATE" not in buffer
            if reply == mode and mode in ("approve", "deny"):
                assert b"-max_attempts=2" in buffer and b"+max_attempts=3" in buffer
                assert file.read_text() == "max_attempts=2\n"
            buffer.clear()
            os.write(master, (reply + "\n").encode())

        try:
            wait(b"Message ", "Change the retry limit to 3.")
            wait(b"Anything else stops.", "send")
            wait(b"Anything else stops.", "stop" if mode == "withhold" else "send")
            if mode != "withhold":
                wait(b"Enter approve", mode)
                wait(b"Anything else stops.", "send")
            status = proc.wait(timeout=5)
            assert status == int(mode == "withhold")
            assert not failures
            assert requests == ([1] if mode == "withhold" else [1, 3, 5])
            assert file.read_text() == ("max_attempts=3\n" if mode == "approve" else "max_attempts=2\n")
            assert len(list(state.glob("*.intent"))) == int(mode == "approve")
            assert len(list(state.glob("*.result"))) == int(mode == "approve")
            print(mode, "passed", len(requests), "loopback requests")
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()
            os.close(master)
            httpd.shutdown()
            server.join()


if __name__ == "__main__":
    for decision in ("approve", "deny", "withhold"):
        exercise(decision)
