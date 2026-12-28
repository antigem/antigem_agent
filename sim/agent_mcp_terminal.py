"""Local operator console, independent MCP connector and synthetic child API."""
import http.server
import json
from pathlib import Path
import select
import subprocess
import tempfile
import threading

from agents_terminal import Console
from side_terminal import BASE, BINARY


class Child(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        size = int(self.headers["Content-Length"])
        assert self.path == "/task" and 0 < size < 262144
        assert not self.headers.get("Authorization")
        raw = self.rfile.read(size)
        assert b"focused task" in raw and b"agm1-" not in raw
        self.server.requests += 1
        result = {"choices": [{"message": {"role": "assistant", "content": "scoped reply"},
                               "finish_reason": "stop"}]}
        payload = json.dumps(result).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


def run(home, local):
    root, private, config, policy = (home / name for name in ("project", "db", "agents", "policy"))
    root.mkdir()
    private.mkdir(mode=0o700)
    profile = dict(BASE, credential=None, endpoint=f"http://127.0.0.1:{local.server_port}/task",
                   preset="coding", model="selected")
    role = dict(invocation="ask", name="Review", targets=["one"], select=dict(mode="pinned", target="one"))
    target = dict(host="desktop", backend=dict(kind="api", profile=profile))
    config.write_text(json.dumps({"config": dict(revision=1, roles={"review": role}, targets={"one": target})}))
    policy.write_text(json.dumps(dict(principal="caller", profile="other", roles=["review"],
                                      methods=["agents_list", "agent_spawn", "agent_wait", "agent_result"],
                                      max_children=1, limit_micros=None, ttl_ms=180000, cancel_on_disconnect=False)))
    config.chmod(0o600)
    policy.chmod(0o600)
    owner = Console(home, "agent-mcp", "serve", private, root, config, policy)
    tree = owner.tree()
    owner.see("Type serve", "serve")
    path = Path(json.loads(owner.match(r'Agent MCP connection file ("[^"]+")')))
    assert path.parent == private and path.stat().st_mode & 0o777 == 0o600
    command = [BINARY, "agent-mcp", "connect", path]
    proc = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            cwd=home, env={}, bufsize=0)

    def send(i, method, params):
        proc.stdin.write(json.dumps(dict(jsonrpc="2.0", id=i, method=method, params=params)).encode() + b"\n")

    def receive(i):
        assert select.select([proc.stdout], [], [], 15)[0]
        raw = proc.stdout.readline(262144)
        assert b"agm1-" not in raw and b"agent.sqlite" not in raw
        message = json.loads(raw)
        assert message["id"] == i
        return message["result"]

    try:
        send(1, "initialize", dict(protocolVersion="2025-11-25", capabilities={},
                                   clientInfo=dict(name="fixture", version="1")))
        assert receive(1)["protocolVersion"] == "2025-11-25"
        proc.stdin.write(b'{"jsonrpc":"2.0","method":"notifications/initialized","params":{}}\n')
        send(2, "tools/list", {})
        assert len(receive(2)["tools"]) == 4
        task = dict(name="agent_spawn", arguments=dict(role="review", text="focused task", nonce="once"))
        send(3, "tools/call", task)
        key = owner.match(r"Use /mcp-approve (permit-[a-f0-9]+)")
        assert not local.requests
        owner.send("/mcp-approve " + key)
        receipt = receive(3)["structuredContent"]["value"]
        send(4, "tools/call", task)
        assert receive(4)["structuredContent"]["value"] == receipt
        approval = owner.approval()
        assert approval["child"] == receipt["child"] and approval["tool"] == "provider_request"
        owner.answer(approval)
        send(5, "tools/call", dict(name="agent_wait", arguments=dict(children=[receipt["child"]],
                                                                     mode="all", timeout_ms=10000)))
        assert receive(5)["structuredContent"]["value"][0]["state"] == "finished"
        send(6, "tools/call", dict(name="agent_result", arguments=receipt))
        report = receive(6)["structuredContent"]["value"]
        assert report["summary"] == "scoped reply" and report["untrusted"]
        assert "artifacts" not in report and local.requests == 1
        owner.send("/mcp-revoke")
        owner.see("Agent MCP revoked.")
        assert not path.exists() and not path.with_suffix(".sock").exists()
        assert proc.wait(timeout=8) == 0
        assert not proc.stderr.read()
        owner.send("/agent-status " + receipt["child"])
        owner.see('"state": "finished"', "exit")
        owner.done()
        # A fresh server process issues a different transport credential.
        # The same authenticated caller and tree still own the durable receipt.
        owner = Console(home, "agent-mcp", "serve", private, root, config, policy, tree)
        assert owner.tree() == tree
        owner.see("Type serve", "serve")
        fresh = Path(json.loads(owner.match(r'Agent MCP connection file ("[^"]+")')))
        assert fresh != path
        proc = subprocess.Popen([BINARY, "agent-mcp", "connect", fresh], stdin=subprocess.PIPE,
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, cwd=home, env={}, bufsize=0)
        meta = {"io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientCapabilities": {},
                "io.modelcontextprotocol/clientInfo": {"name": "fixture", "version": "1"}}
        send(7, "server/discover", {"_meta": meta})
        assert receive(7)["resultType"] == "complete"
        send(8, "tools/call", dict(task, _meta=meta))
        assert receive(8)["structuredContent"]["value"] == receipt
        send(9, "tools/call", dict(name="agent_result", arguments=receipt, _meta=meta))
        assert receive(9)["structuredContent"]["value"] == report
        assert local.requests == 1
        owner.send("exit")
        owner.done()
        assert proc.wait(timeout=8) == 0
        assert not fresh.exists()
    finally:
        for p in (proc, owner.child):
            if p.poll() is None:
                p.kill()
                p.wait(timeout=5)


with tempfile.TemporaryDirectory() as tmp, http.server.HTTPServer(("127.0.0.1", 0), Child) as peer:
    peer.requests = 0
    threading.Thread(target=peer.serve_forever, daemon=True).start()
    try:
        run(Path(tmp), peer)
    finally:
        peer.shutdown()
print("MCP connector, operator approvals, one child, scoped report, revocation and new-process receipt recovery passed")
