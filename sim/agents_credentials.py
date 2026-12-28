"""Two synthetic client scopes share only the loopback origin."""
import http.server
import json
import os
from pathlib import Path
import pty
import subprocess
import tempfile
import termios
import threading
import time

from agents_terminal import Console
from credential import own_terminal
from side_terminal import BASE, BINARY

KEYS = {"reader": "token-for-local-read-56791", "writer": "token-for-local-write-62910"}


class Secure(Console):
    def __init__(self, home, *args):
        self.buf = bytearray()
        self.fd, slave = pty.openpty()
        self.child = subprocess.Popen([BINARY, *args], cwd=home, env={"HOME": home},
                                      stdin=slave, stdout=slave, stderr=slave,
                                      preexec_fn=own_terminal)
        os.close(slave)

    def credential(self, account):
        self.see("input hidden")
        end = time.monotonic() + 5
        while termios.tcgetattr(self.fd)[3] & termios.ECHO:
            assert time.monotonic() < end
            time.sleep(0.005)
        self.send(KEYS[account])


def clean(data):
    assert all(token.encode() not in data for token in KEYS.values()), "credential reached a forbidden sink"


def run():
    calls, errors = [], []

    class Peer(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            try:
                assert self.path == "/v1/chat"
                raw = self.rfile.read(int(self.headers["content-length"]))
                clean(raw)
                model = json.loads(raw)["model"]
                assert self.headers["authorization"] == "Bearer " + KEYS[model]
                assert len(self.headers.get_all("authorization")) == 1
                calls.append(model)
                reply = "Echo " + " ".join(KEYS.values())
                fragments = [reply[:15], reply[15:42], reply[42:]]
                data = "".join("data: " + json.dumps({"choices": [{"delta": {"content": part},
                                   "finish_reason": "stop" if idx == 2 else None}]}) + "\n\n"
                               for idx, part in enumerate(fragments)) + "data: [DONE]\n\n"
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data.encode())
            except Exception as e:
                errors.append(type(e).__name__)

    with tempfile.TemporaryDirectory() as home, http.server.HTTPServer(("127.0.0.1", 0), Peer) as peer:
        project, private, file = (Path(home, p) for p in ("project", "private", "file"))
        project.mkdir()
        private.mkdir(mode=0o700)
        url = f"http://127.0.0.1:{peer.server_port}/v1/chat"
        targets = {account: {"host": "desktop", "backend": {"kind": "api", "profile": dict(
            BASE, id=account, account=account, model=account, credential="prompt",
            stream=True, endpoint=url, preset="coding")}} for account in KEYS}
        role = {"name": "test", "targets": list(KEYS), "select": {"mode": "always_ask"}}
        file.write_text(json.dumps({"config": {"revision": 1, "roles": {"test": role}, "targets": targets}}))
        file.chmod(0o600)
        p = Secure(home, "agents", private, project, file)
        thread = threading.Thread(target=peer.serve_forever, args=(0.02,), daemon=True)
        thread.start()
        try:
            for account in KEYS:
                p.credential(account)
            p.tree()
            children = []
            for account in ("writer", "reader", "writer"):
                p.send("@test/" + account + " Return a response")
                child = p.start()
                children.append(child)
                approval = p.approval()
                assert approval["destination"]["account"] == account
                clean(json.dumps(approval).encode())
                p.answer(approval)
                status = p.status()
                assert status["receipt"]["child"] == child and status["state"] == "finished"
                assert status["error"] is None
                p.send("/agent-result " + child)
                report = p.match('"summary": "([^"]+)"')
                clean(report.encode())
                assert "[redacted]" in report
            p.send("exit")
            p.done()
            assert calls == ["writer", "reader", "writer"] and not errors
            for child in children:
                data = subprocess.check_output([BINARY, "sessions", private, "export", child],
                                               env={"HOME": home}, cwd=home, timeout=5)
                clean(data)
                assert b"[redacted]" in data
            for entry in private.iterdir():
                if entry.is_file():
                    clean(entry.read_bytes())
            print("Two account scopes, three authorized requests, split echoes, reports, exports and disk passed")
        finally:
            if p.child.poll() is None:
                p.child.kill()
                p.child.wait()
            peer.shutdown()
            thread.join()


if __name__ == "__main__":
    run()
