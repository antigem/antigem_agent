"""Trusted TTY and private disk tests with only a local, synthetic HTTP peer."""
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
BASE = json.loads(Path("examples/blank.json").read_text())
QUESTION = "side-question-41825"
ANSWER = "discarded-answer-32301"
CANARIES = [QUESTION.encode(), ANSWER.encode()]


class Terminal:
    def __init__(self, home, *args):
        self.buf = bytearray()
        self.fd, slave = pty.openpty()
        self.child = subprocess.Popen([BINARY, *args], cwd=home, env={"HOME": home},
                                      stdin=slave, stdout=slave, stderr=slave)
        os.close(slave)

    def see(self, token, reply=None):
        deadline = time.monotonic() + 7
        key = token.encode()
        while key not in self.buf:
            assert time.monotonic() < deadline, "terminal timeout at " + token
            if select.select([self.fd], [], [], 0.08)[0]:
                self.buf.extend(os.read(self.fd, 65536))
                assert len(self.buf) <= 256 << 10
        end = self.buf.index(key) + len(key)
        del self.buf[:end]
        if reply is not None:
            self.send(reply)

    def send(self, message):
        os.write(self.fd, (message + "\n").encode())

    def done(self, code=0):
        assert self.child.wait(timeout=7) == code
        os.close(self.fd)


def run():
    calls, failures = [], []
    main_active = threading.Event()
    allow_main = threading.Event()
    stall = threading.Event()

    class Peer(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            try:
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                steps = body.get("input", body.get("messages"))
                side = body.get("model") == "other"
                answer = "ordinary answer"
                is_tool = False
                if side:
                    assert body["store"] is False and "tools" not in body
                    assert QUESTION in str(steps)
                    assert "partial-main-text" not in str(steps)
                    calls.append("side")
                    if "stall" in str(steps):
                        stall.wait(10)
                        return
                    answer = ANSWER
                elif body.get("model") == "summarizer":
                    calls.append("summary")
                    assert body["store"] is False and "tools" not in body
                    assert "first turn" in str(steps)
                    answer = "first turn verified"
                elif body.get("model") == "extractor":
                    calls.append("extraction")
                    assert "tools" not in body and body["store"] is False
                    records = json.loads(steps[-2]["content"])
                    assert [r["excerpt"] for r in records] == ["Prefer local builds"]
                    answer = json.dumps([{"title":"offline", "category":"preference", "text":"local builds",
                                         "scope":"session","evidence":[records[0]["position"]]}])
                else:
                    calls.append("main")
                    assert not any(m.decode() in str(body) for m in CANARIES)
                    if "hold for side" in str(steps):
                        main_active.set()
                        assert allow_main.wait(10)
                    if "obtain approval" in str(steps) and steps[-1]["role"] == "user":
                        is_tool = True
                msg = {"role": "assistant", "content": answer}
                if is_tool:
                    msg = {"role": "assistant", "tool_calls": [{"id": "ask", "type": "function",
                           "function": {"name": "ask_user", "arguments": '{"question":"which?"}'}}]}
                if steps[-1].get("content") == "Remember my editor" and not side:
                    assert "memory_propose" in [t["function"]["name"] for t in body["tools"]]
                    is_tool = True
                    msg = {"role":"assistant","tool_calls":[{"id":"note","type":"function",
                            "function":{"name":"memory_propose","arguments":json.dumps({
                            "title":"editor","text":"use a plain editor","scope":"session",
                            "category":"preference","evidence":[0]})}}]}
                payload = json.dumps({"choices": [{"index": 0, "message": msg,
                                      "finish_reason": "tool_calls" if is_tool else "stop"}]}).encode()
                if "input" in body:
                    payload = json.dumps({"id": "side-branch", "status": "completed", "output": [
                        {"type": "message", "role": "assistant",
                         "content": [{"type": "output_text", "text": answer}]}]}).encode()
                self.send_response(200)
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)
            except Exception as exc:
                failures.append(type(exc).__name__)

    with tempfile.TemporaryDirectory() as home, http.server.ThreadingHTTPServer(("127.0.0.1", 0), Peer) as server:
        threading.Thread(target=server.serve_forever, args=(.02,), daemon=True).start()
        state = Path(home, "state")
        root = Path(home, "work")
        state.mkdir(mode=0o700)
        root.mkdir()
        main = dict(BASE, credential=None, preset="coding", endpoint=f"http://127.0.0.1:{server.server_port}/chat")
        side = dict(main, model="other")
        alt = dict(side, route={"dialect": "responses"})
        summary = dict(main, model="summarizer", route={"price": {"currency": "USD", "version": 1,
                              "input": 100, "output": 100}, "cap_micros": 10000})
        for name, config in [("main", main), ("side", side), ("alt", alt), ("sum", summary)]:
            Path(home, name).write_text(json.dumps(config))

        def cli(*args, data=None):
            return subprocess.check_output([BINARY, *args], cwd=home, input=data,
                                           env={"HOME": home}, timeout=6)

        def private():
            assert not failures
            for file in state.rglob("*"):
                if file.is_file():
                    assert not any(m in file.read_bytes() for m in CANARIES)

        cli("resources", state, "set", "/resources/disk/trace_mib", "1")
        app = Terminal(home, "code", "main", root, state, "--side", "side")
        app.see("Message ", "  /btw " + QUESTION)
        app.see("Enter /btw-send", "/btw-send")
        app.see("[Side] complete", "/btw-close")
        app.see("[Side] cleared", "first turn hold for side")
        app.see("Anything else stops.", "send")
        assert main_active.wait(5)
        app.send("/btw " + QUESTION)
        app.see("Enter /btw-send", "/btw-send")
        app.see("[Side] complete", "/btw-send")
        app.see("StaleReply", "/btw-close")
        app.see("[Side] cleared")
        private()
        allow_main.set()
        app.done()
        assert calls == ["side", "main", "side"]
        session = json.loads(cli("sessions", state, "list"))[0]["binding"]["sessionId"]

        def memory(*args, data=None):
            return cli("memory", state, session, *args, data=data)

        config = json.loads(memory("settings"))["policy"]
        config["side_ttl_s"] = 1
        config["memory"]["mode"] = "suggest"
        assert json.loads(memory("configure", "0", data=json.dumps(config).encode()))["revision"] == 1
        fact = {"title": "build", "text": "use cargo", "category": "convention"}
        saved = json.loads(memory("add", "owner-add", data=json.dumps(fact).encode()))["saved"]
        assert json.loads(memory("show", saved["id"]))["entry"]["fact"] == {
            **fact, "scope": "session", "evidence": [], "tags": [], "expires_ms": None, "sensitive": False}
        assert b"use cargo" in memory("export", "confirm")
        app = Terminal(home, "memory", state, session, "summarize", "2", "sum")
        app.see("Type send", "send")
        app.see("Enter save", "save")
        app.done()
        assert b"first turn verified" in memory("summary")

        app = Terminal(home, "resume", state, session, "main", root, "--side", "alt")
        app.see("Enter include", "fresh")
        app.see("Message ", "obtain approval")
        app.see("Anything else stops.", "send")
        app.see("Enter an answer", "/btw " + QUESTION)
        app.see("Enter /btw-send", "/btw-send")
        app.see("[Side] complete")
        app.see("[Side] expired", "/btw " + QUESTION + " stall")
        app.see("Enter /btw-send", "/btw-send")
        deadline = time.monotonic() + 4
        while calls.count("side") < 4:
            assert time.monotonic() < deadline
            time.sleep(.01)
        app.send("/btw-stop")
        app.see("[Side] cleared", "approved answer only")
        stall.set()
        app.see("Anything else stops.", "send")
        app.done()
        private()
        for data in [memory("snapshot"), memory("list"), cli("sessions", state, "traces", session, "0"),
                     cli("sessions", state, "export", session)]:
            assert not any(m in data for m in CANARIES)

        app = Terminal(home, "resume", state, session, "main", root, "--side", "side")
        app.see("Enter include", "fresh")
        app.see("Message ", "/btw " + QUESTION)
        app.see("Enter /btw-send", "/btw-send")
        app.see("[Side] complete")
        app.child.kill()
        app.done(-9)
        private()
        app = Terminal(home, "chat", "main", "--side", "side")
        app.see("Message ", "/btw " + QUESTION)
        app.see("Enter /btw-send", "/btw-send")
        app.see("[Side] complete", "/btw-close")
        app.see("[Side] cleared", "main only")
        app.see("Anything else stops.", "send")
        app.done()
        private()
        # Promotion is a separate operator action. Neither the unselected
        # answer suffix nor the private question can become normal input.
        for destination in ("main", "fork"):
            vault = Path(home, destination + "-promotion")
            vault.mkdir(mode=0o700)
            app = Terminal(home, "code", "main", root, vault, "--side", "side")
            app.see("Message ", "Share only the selected part.")
            app.see("Anything else stops.", "/btw " + QUESTION)
            app.see("Enter /btw-send", "/btw-send")
            app.see("[Side] complete", "/btw-main confirm")
            app.see("StaleReply", "/btw-select 0 9")
            app.see("discarded", "send")
            app.see("Main turn ended.")
            before = json.loads(cli("sessions", vault, "list"))
            assert len(before) == 1 and before[0]["queued"] == 0
            app.send("/btw-" + destination + " confirm")
            app.see("selection queued")
            app.done()
            after = json.loads(cli("sessions", vault, "list"))
            assert len(after) == (1 if destination == "main" else 2)
            target, = [s for s in after if s["queued"] == 1]
            target_id = target["binding"]["sessionId"]
            assert (target_id == before[0]["binding"]["sessionId"]) == (destination == "main")
            app = Terminal(home, "resume", vault, target_id, "main", root)
            app.see("Enter include", "fresh")
            app.see("Queued selection")
            app.see("discarded", "include")
            app.see("Type send to authorize", "stop")
            app.done(1)
            export = cli("sessions", vault, "export", target_id)
            assert b"discarded" in export and all(m not in export for m in CANARIES)
            for f in vault.rglob("*"):
                if f.is_file():
                    assert all(m not in f.read_bytes() for m in CANARIES)
        # Explicit, bounded extraction receives only the post-consent user message.
        config["memory"]["extract"] = True
        config["memory"]["min_age_ms"] = 0
        memory("configure", "1", data=json.dumps(config).encode())
        app = Terminal(home, "resume", state, session, "main", root)
        app.see("Enter include", "fresh")
        app.see("Message ", "Prefer local builds")
        app.see("Type send to authorize", "send")
        app.done()
        Path(home, "extract").write_text(json.dumps(dict(summary, model="extractor")))
        app = Terminal(home, "memory", state, session, "extract", "extract")
        app.see("Type send", "send")
        app.see("Enter save", "save")
        app.done()
        candidate, = json.loads(memory("review"))
        assert candidate["author"]["origin"] == "extraction"
        memory("approve", candidate["receipt"])
        assert b"local builds" in memory("export", "confirm")
        for choice in ("deny", "approve"):
            app = Terminal(home, "resume", state, session, "main", root)
            app.see("Enter include", "fresh")
            app.see("Message ", "Remember my editor")
            app.see("Type send to authorize", "send")
            app.see("Approval saves this version")
            app.see("Enter approve", choice)
            app.see("Type send to authorize", "send")
            app.done()
            assert (b"use a plain editor" in memory("export", "confirm")) == (choice == "approve")
        assert calls.count("extraction") == 1 and calls.count("summary") == 1
        private()
        server.shutdown()
        print("Volatile CLI, alternate route, cancellation, expiry, abrupt exit, summary, reviewed main/fork promotion and memory library passed")


if __name__ == "__main__":
    run()
