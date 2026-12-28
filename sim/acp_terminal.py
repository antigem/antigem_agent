"""Exercise the real ACP executable and owner-only recovery with no API token."""
import http.server
import json
from pathlib import Path
import select
import subprocess
import tempfile
import threading

BINARY = Path("target/debug/antigem").resolve()


class LostReply(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        assert self.path == "/chat" and "authorization" not in self.headers
        size = int(self.headers["Content-Length"])
        assert 0 < size < 262144
        data = json.loads(self.rfile.read(size))
        assert data["messages"][-1]["content"] == "synthetic send"
        self.server.uploads += 1
        self.close_connection = True


def check(home, server):
    root, private, settings = (home / name for name in ("root", "private", "settings"))
    root.mkdir()
    private.mkdir(mode=0o700)
    config = json.loads(Path("examples/acp.json").read_text())
    config["models"]["local"]["profile"]["endpoint"] = f"http://127.0.0.1:{server.server_port}/chat"
    settings.write_text(json.dumps(config))
    settings.chmod(0o600)
    args = [private, root, settings]
    options = dict(cwd=home, env={"HOME": str(home)}, stdout=subprocess.PIPE, stderr=subprocess.PIPE)

    def owner(*command, ok=True):
        result = subprocess.run([BINARY, "acp-recover", *args, sid, *command],
                                stdin=subprocess.DEVNULL, timeout=15, **options)
        assert (result.returncode == 0) == ok
        return result.stdout

    with subprocess.Popen([BINARY, "--acp", *args], stdin=subprocess.PIPE, bufsize=0, **options) as proc:
        def send(packet):
            proc.stdin.write(json.dumps(dict(packet, jsonrpc="2.0")).encode() + b"\n")

        def rpc(key, method, **params):
            send(dict(id=key, method=method, params=params))
            for _ in range(32):
                assert select.select([proc.stdout], [], [], 15)[0]
                item = json.loads(proc.stdout.readline(2 << 20))
                assert item["jsonrpc"] == "2.0"
                if item.get("id") == key:
                    return item
                if item["method"] == "session/request_permission":
                    assert method == "session/prompt" and "synthetic send" in str(item)
                    option, = [x for x in item["params"]["options"] if x["kind"] == "allow_once"]
                    send(dict(id=item["id"], result={"outcome": {
                        "outcome": "selected", "optionId": option["optionId"]}}))
                else:
                    assert item["method"] == "session/update"
            raise AssertionError("missing response")

        try:
            init = rpc(1, "initialize", protocolVersion=2, clientCapabilities={
                "_meta": {"ai.antigem/inspector": 1, "ai.antigem/agents": 1}})
            assert init["result"]["protocolVersion"] == 1
            assert "_meta" not in init["result"]["agentCapabilities"]
            sid = rpc(2, "session/new", cwd=str(root), mcpServers=[])["result"]["sessionId"]
            assert rpc(3, "_antigem/trace/read", sessionId=sid)["error"]["code"] == -32601
            owner("inspect", ok=False)
            turn = rpc(4, "session/prompt", sessionId=sid, prompt=[{"type": "text", "text": "synthetic send"}])
            assert turn["error"]["code"] == -32013
        finally:
            proc.stdin.close()
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
                raise
        assert proc.returncode == 0 and not proc.stderr.read()
    info = json.loads(owner("inspect"))
    assert info["phase"] == "review"
    cursor = str(info["cursor"])
    assert b"synthetic send" in owner("export")
    owner("resolve", "0", "applied", ok=False)
    owner("resolve", cursor, "applied")
    owner("resolve", cursor, "applied", ok=False)
    assert json.loads(owner("inspect"))["phase"] == "idle"
    config["id"] = "other-editor"
    settings.write_text(json.dumps(config))
    owner("inspect", ok=False)
    assert server.uploads == 1


with tempfile.TemporaryDirectory() as tmp, http.server.HTTPServer(("127.0.0.1", 0), LostReply) as server:
    server.uploads = 0
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        check(Path(tmp), server)
    finally:
        server.shutdown()
        thread.join()
print("ACP version negotiation, scope, lost response and owner recovery passed")
