"""Drive the terminal's hidden prompt with a synthetic credential and echo peer."""
import fcntl
import http.server
import json
import os
from pathlib import Path
import pty
import select
import subprocess
import tempfile
import termios
import threading
import time

BINARY = Path("target/debug/antigem").absolute()
FIXTURE = json.loads(Path("examples/blank.json").read_text())
SENTINEL = "simulated-key-for-local-echo"
received = []


class Peer(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        n = int(self.headers["Content-Length"])
        assert 1 <= n < 65536
        raw = self.rfile.read(n)
        assert self.path == "/v1/test" and SENTINEL.encode() not in raw
        assert self.headers.get("Authorization") == "Bearer " + SENTINEL
        received.append(self.path)
        chunks = [
            {"choices": [{"delta": {"content": SENTINEL[:9]}}]},
            {"choices": [{"delta": {"content": SENTINEL[9:]}, "finish_reason": "stop"}]},
        ]
        body = "".join("data: " + json.dumps(v) + "\n\n" for v in chunks) + "data: [DONE]\n\n"
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body.encode())


def own_terminal():
    os.setsid()
    fcntl.ioctl(0, termios.TIOCSCTTY, 0)


def run():
    with tempfile.TemporaryDirectory() as home, http.server.HTTPServer(("127.0.0.1", 0), Peer) as peer:
        root, state = Path(home, "project"), Path(home, "state")
        root.mkdir()
        state.mkdir(mode=0o700)
        profile = dict(FIXTURE, endpoint=f"http://127.0.0.1:{peer.server_port}/v1/test",
                       preset="coding", credential="prompt", stream=True)
        Path(home, "profile.json").write_text(json.dumps(profile))
        env = {"HOME": home}

        def cli(*args):
            return subprocess.check_output([BINARY, *args], env=env, cwd=home, timeout=5)

        cli("resources", state, "set", "/resources/disk/trace_mib", "1")
        master, slave = pty.openpty()
        child = subprocess.Popen([BINARY, "code", "profile.json", root, state],
                                 stdin=slave, stdout=slave, stderr=slave, preexec_fn=own_terminal,
                                 cwd=home, env=env)
        os.close(slave)
        thread = threading.Thread(target=peer.serve_forever, args=(0.02,), daemon=True)
        thread.start()
        transcript = bytearray()

        def wait(needle):
            deadline = time.monotonic() + 5
            while needle not in transcript:
                assert time.monotonic() < deadline, "terminal response timed out"
                if select.select([master], [], [], 0.1)[0]:
                    transcript.extend(os.read(master, 4096))
                    assert len(transcript) < 65536 and SENTINEL.encode() not in transcript

        try:
            wait(b"input hidden")
            deadline = time.monotonic() + 5
            while termios.tcgetattr(master)[3] & termios.ECHO:
                assert time.monotonic() < deadline, "credential echo still enabled"
                time.sleep(0.005)
            os.write(master, (SENTINEL + "\n").encode())
            wait(b"Message ")
            os.write(master, b"echo test\n")
            wait(b"Anything else stops.")
            os.write(master, b"send\n")
            wait(b"[redacted]")
            assert child.wait(timeout=5) == 0
            assert received == ["/v1/test"]
            info = json.loads(cli("sessions", state, "list"))[0]
            sid = info["binding"]["sessionId"]
            for data in [cli("sessions", state, "export", sid), cli("sessions", state, "traces", sid, "0")]:
                assert SENTINEL.encode() not in data and b"[redacted]" in data
            assert all(SENTINEL.encode() not in p.read_bytes() for p in state.iterdir() if p.is_file())
            cli("sessions", state, "purge-traces", sid)
            assert not json.loads(cli("sessions", state, "traces", sid, "0"))
            print("Hidden prompt, split echo, private store, export and purge passed")
        finally:
            if child.poll() is None:
                child.kill()
                child.wait()
            os.close(master)
            peer.shutdown()
            thread.join()


if __name__ == "__main__":
    run()
