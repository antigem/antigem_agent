"""P12 terminal routing, recovery and the ordinary provider tool loop."""
import http.server
import json
import os
from pathlib import Path
import re
import select
import subprocess
import tempfile
import threading
import time

from side_terminal import BASE, BINARY, Terminal


class Console(Terminal):
    def match(self, pattern):
        start = time.monotonic()
        while True:
            found = re.search(pattern.encode(), self.buf)
            if found:
                data = found[1].decode()
                del self.buf[:found.end()]
                return data
            if time.monotonic() - start > 8:
                raise AssertionError("timeout " + pattern)
            if select.select([self.fd], [], [], 0.05)[0]:
                self.buf.extend(os.read(self.fd, 65536))
                assert len(self.buf) <= 1 << 20

    def approval(self):
        return json.loads(self.match(r"\[Child approval\] ([^\r\n]+)\r?\n"))

    def status(self):
        return json.loads(self.match(r"\[Child status\] ([^\r\n]+)\r?\n"))

    def answer(self, approval, allow=True):
        op = "approve" if allow else "deny"
        self.send(f"/agent-{op} {approval['child']} {approval['id']}")

    def start(self):
        stamp = self.match(r"Use /agent-start ([a-f0-9]{64})")
        self.send("/agent-start " + stamp)
        return self.match('"child": "(child-[0-9a-f]+)"')

    def tree(self):
        return self.match("Agent tree (tree-[0-9a-f]+)")


def call(name, args):
    return dict(role="assistant", tool_calls=[dict(id="instruction-" + name, type="function",
                    function=dict(name=name, arguments=json.dumps(args)))])


def run():
    failures, calls = [], []
    main_child = []

    class Peer(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            try:
                assert "authorization" not in self.headers
                body = json.loads(self.rfile.read(int(self.headers["content-length"])))
                messages = body["messages"]
                last = messages[-1]
                model = body["model"]
                calls.append(model)
                if model == "coding-model":
                    assert "parent data" not in str(messages)
                    assert "delegated instruction" in str(messages)
                    assert {v["function"]["name"] for v in body["tools"]} == {
                        "list_files", "search", "read_file", "apply_patch"}
                    if last["role"] == "user":
                        message = call("read_file", {"path": "one.txt"})
                    else:
                        assert "selected text" in last["content"]
                        message = dict(role="assistant", content="child report")
                elif model == "reader-model":
                    assert "parent data" not in str(messages)
                    assert "delegated review" in str(messages)
                    message = dict(role="assistant", content="review result")
                else:
                    assert model == "parent"
                    names = {v["function"]["name"] for v in body["tools"]}
                    assert {"agent_spawn", "agent_result", "agent_wait"} <= names
                    assert "agent_approve" not in names
                    if last["role"] == "user":
                        message = call("agent_spawn", dict(nonce="first", role="reviewer",
                                                          text="delegated review"))
                    elif last["tool_call_id"] == "instruction-agent_spawn":
                        receipt = json.loads(last["content"])
                        main_child.append(receipt["child"])
                        message = call("agent_result", {"child": main_child[0]})
                    else:
                        assert "review result" in last["content"]
                        message = dict(role="assistant", content="parent finished")
                done = "tool_calls" if "tool_calls" in message else "stop"
                reply = json.dumps({"choices": [{"message": message, "finish_reason": done}],
                                    "usage": {"prompt_tokens": 14, "completion_tokens": 5}}).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(reply)))
                self.end_headers()
                self.wfile.write(reply)
            except Exception as error:
                failures.append(type(error).__name__)

    with tempfile.TemporaryDirectory() as home, http.server.ThreadingHTTPServer(("127.0.0.1", 0), Peer) as peer:
        threading.Thread(target=peer.serve_forever, daemon=True).start()
        root, private, conf = [Path(home, name) for name in ("root", "private", "agents.json")]
        private.mkdir(mode=0o700)
        root.mkdir()
        (root / "one.txt").write_text("selected text")
        example = json.loads(Path("examples/agents.json").read_bytes())
        url = f"http://127.0.0.1:{peer.server_port}/fixture"
        for target in example["config"]["targets"].values():
            profile = target["backend"]["profile"]
            profile["endpoint"] = url
            profile.setdefault("recovery", {})["max_retries"] = 0
        main = Path(home, "main.json")
        main.write_text(json.dumps(dict(BASE, preset="coding", credential=None, endpoint=url,
                                        model="parent")))
        conf.write_text(json.dumps(example))
        conf.chmod(0o600)
        config = ["agents", private, root, conf]
        for action, value in [("block", True), ("status", True), ("unblock", False)]:
            response = subprocess.check_output([BINARY, "automatic", private, action],
                                               cwd=home, env={"HOME": home}, timeout=5)
            assert json.loads(response)["automatic_models_blocked"] is value
        p = Console(home, *config)
        tree = p.tree()
        p.send("@implementer delegated instruction")
        p.see("No automatic selection", "/agent-target writer")
        child = p.start()
        first = p.approval()
        assert first["child"] == child and first["destination"]["model"] == "coding-model"
        assert first["tool"] == "provider_request"
        assert not calls
        p.child.kill()
        p.done(-9)
        p = Console(home, *config, tree)
        assert tree == p.tree()
        p.send("/agent-status " + child)
        p.see('"state": "review"', "/agent-resume " + child + " 1 confirm")
        fresh = p.approval()
        assert fresh["id"] != first["id"] and fresh["child"] == child
        p.answer(first)
        p.see("Child control StaleReply")
        assert not calls
        p.answer(fresh)
        read = p.approval()
        assert "selected text" in read["preview"]
        p.answer(read)
        assert p.status()["state"] == "finished"
        p.send("/agent-result " + child)
        p.see("child report", "exit")
        p.done()
        assert calls == ["coding-model", "coding-model"] and not failures

        # A model asks for a child in a durable coding session. No second
        # provider call is allowed until the first spawn permit is granted.
        p = Console(home, "code", main, root, private, "--agents", conf)
        p.tree()
        p.see("Message ", "parent data")
        p.see("Type send", "send")
        p.see("Enter approve", "approve")
        booking = p.approval()
        assert booking["destination"]["model"] == "reader-model"
        p.answer(booking)
        assert p.status()["state"] == "finished"
        p.send("send")
        p.see("Enter approve", "approve")
        p.see("Type send", "send")
        p.see("parent finished")
        p.done()
        assert main_child == [booking["child"]]
        assert calls[2:] == ["parent", "reader-model", "parent", "parent"]
        assert not failures
        peer.shutdown()
    print("Automatic controls, picker, owner crash, stale approval, isolated read and in-process delegation passed")


if __name__ == "__main__":
    run()
