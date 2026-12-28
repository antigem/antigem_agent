"""No real account or executable. Exercise both ACP roles and the coordinator CLI."""
import hashlib
import json
import os
from pathlib import Path
import re
import select
import subprocess
import tempfile
import time

from agents_terminal import Console
from side_terminal import BINARY


class Picker(Console):
    def match(self, pattern):
        deadline = time.monotonic() + 60
        while time.monotonic() < deadline:
            found = re.search(pattern.encode(), self.buf)
            if found:
                result = found[1].decode()
                del self.buf[:found.end()]
                return result
            if select.select([self.fd], [], [], 0.1)[0]:
                chunk = os.read(self.fd, 65536)
                assert chunk
                self.buf.extend(chunk)
                assert len(self.buf) < 262144
                assert b"sk-syntheticprivate777" not in self.buf
        raise AssertionError(pattern)

    def wait_for(self, message):
        return self.match("(" + re.escape(message) + ")")

    def launch(self):
        key = self.match(r"Enter launch ([a-f0-9]{64}) to run")
        self.send("launch " + key)
        return self.match(r"ACP history (picker-[a-f0-9]+)\r?\n")


def private_json(path, value):
    path.write_text(json.dumps(value))
    path.chmod(0o600)


def profile(binary, args, mode=None):
    with binary.open("rb") as f:
        sha = hashlib.file_digest(f, "sha256").hexdigest()
    return dict(id=mode or "own", host="desktop", revision=1, account="local",
                provider="fixture", executable=str(binary), sha256=sha,
                arguments=args, environment={"ACP_MODE": mode} if mode else {}, permissions=True)


def verify(home):
    project, private, other, path, remote = [home / s for s in ("project", "private", "other", "profile", "remote")]
    for d in (project, private, other):
        d.mkdir(mode=0o700)
    (project / "acp-fixture").touch()
    private_json(remote, json.loads(Path("examples/acp.json").read_text()))
    local = profile(BINARY, ["--acp", str(other), str(project), str(remote)])
    private_json(path, local)
    base = [private, project, path]
    session = Picker(home, "acp", "connect", *base, "new")
    key = session.launch()
    session.send("send /status")
    session.wait_for('"reason": "end_turn"')
    session.send("exit")
    session.done()
    session = Picker(home, "acp", "connect", *base, "load", key)
    assert session.launch() == key
    session.send("exit")
    session.done()
    raw = subprocess.check_output([BINARY, "acp", "history", *base, key], cwd=home, env={"HOME": str(home)})
    assert len(json.loads(raw)["messages"]) == 2
    print("Rust client to Rust agent, local command, reopen and one history copy passed")
    helper = Path("target/debug/antigem-sim").absolute()
    adapter = profile(helper, ["--acp-fixture", "adapter"], "adapter")
    adapter.update(model="review", authentication="host", servers={
        "chosen": {"type": "http", "url": "http://127.0.0.1:1/mcp"}})
    private_json(path, adapter)
    session = Picker(home, "acp", "connect", *base, "new", "chosen")
    session.launch()
    session.send("set verbose true")
    session.wait_for('"current": true')
    session.send("send explicit question")
    nonce = session.match(r"Use choose (choice-[a-f0-9]+) OPTION")
    session.send("choose " + nonce + " once")
    session.wait_for("[redacted]")
    session.send("logout")
    session.done()
    print("Dynamic control, approved MCP selection, permission and logout passed")

    child = profile(helper, ["--acp-fixture", "child"], "child")
    child["model"] = "review"
    config = {"revision": 1,
              "targets": {"peer": {"host": "desktop", "backend": {
                  "kind": "peer", "protocol": "acp", "profile": "child", "provider": "fixture",
                  "revision": 1, "account": "local", "model": "review"}}},
              "roles": {"review": {"name": "Review", "allow_unmediated": True,
                                  "tools": ["acp_permission"], "targets": ["peer"],
                                  "select": {"mode": "pinned", "target": "peer"}}}}
    private_json(path, {"config": config, "acp_profiles": {"peer": child}})
    session = Picker(home, "agents", *base)
    session.tree()
    session.send("@review focused review")
    ident = session.start()
    for step in ("acp_launch", "acp_prompt", "acp_permission"):
        choice = session.approval()
        assert choice["child"] == ident and choice["tool"] == step
        session.answer(choice, allow=step != "acp_permission")
    status = session.status()
    assert status["state"] == "finished" and status["usage"]["uploads"] == 1
    session.send("/agent-result " + ident)
    session.wait_for("[redacted]")
    session.send("exit")
    session.done()
    print("Independent coordinator launched one approved ACP child with tool refusal")


with tempfile.TemporaryDirectory() as root:
    verify(Path(root))
