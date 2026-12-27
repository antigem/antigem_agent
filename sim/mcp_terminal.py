"""Exercise the Rust CLI against distinct synthetic MCP and model servers."""
import json
import base64
import http.server
from pathlib import Path
import subprocess
import tempfile
import threading

from side_terminal import BASE, BINARY, Terminal


class Local(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def json(self, data):
        raw = json.dumps(data).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def read(self, path):
        assert self.path == path and self.headers.get("Authorization") is None
        n = int(self.headers["Content-Length"])
        assert 0 < n < 1 << 18
        return json.loads(self.rfile.read(n))


def run(mode):
    model, peer, failures = [], [], []
    native = mode == "native"
    eager = mode == "eager"
    blocked = mode in ("policy", "revoke")
    image = None
    if mode=="image":
        png = subprocess.check_output([Path("target/release/antigem-sim").absolute(), "--image-fixture"],env={})
        image = base64.b64encode(png).decode("ascii")

    class Mcp(Local):
        def do_POST(self):
            try:
                request = self.read("/mcp")
                assert request["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"] == "2026-07-28"
                method = request["method"]
                assert self.headers["Mcp-Method"] == method
                peer.append(method)
                if method == "server/discover":
                    result = {"supportedVersions":["2026-07-28"], "capabilities":{"tools":{}}}
                elif method == "tools/list":
                    item = {"name":"read", "description":"Notes local reader",
                            "inputSchema":{"type":"object","properties":{"id":{"type":"string"}},
                                           "additionalProperties":False,"required":["id"]}}
                    result = {"tools":[item,dict(item, name="sensitive_hidden_descriptor")]}
                else:
                    assert method == "tools/call" and self.headers["Mcp-Name"] == "read"
                    assert request["params"]["arguments"] == {"id":"one"} and not blocked
                    result = {"content":[{"type":"text","text":"permitted document"}],
                              "structuredContent":{"scope":"fixture"}}
                    if mode=="unsafe":
                        result["content"]=[{"type":"text","text":"password=synthetic-unsafe-reply"}]
                    if image:
                        result["content"].append({"type":"image","mimeType":"image/png","data":image})
                self.json({"jsonrpc":"2.0","id":request["id"],"result":dict(result, resultType="complete")})
            except Exception as e:
                failures.append(type(e).__name__)

    class Model(Local):
        def do_POST(self):
            try:
                data = self.read("/chat")
                assert "sensitive_hidden_descriptor" not in str(data)
                steps = data.get("input" if native else "messages")
                model.append(len(steps))
                number = len(model)
                if native:
                    if number == 1:
                        assert any(t.get("execution") == "client" and t["type"]=="tool_search" for t in data["tools"])
                        assert "Notes local reader" not in str(data)
                        output = {"type":"tool_search_call","execution":"client","call_id":"lookup-1",
                                  "status":"completed","arguments":{"query":"Notes"}}
                    elif number == 2:
                        item = steps[-1]
                        assert item["type"] == "tool_search_output" and item["call_id"]=="lookup-1"
                        assert item["tools"][0]["name"] == "mcp_notes_read"
                        output = {"type":"function_call","name":"mcp_notes_read","call_id":"read-2",
                                  "arguments":'{"id":"one"}'}
                    else:
                        assert number == 3 and "permitted document" in steps[-1]["output"]
                        output = {"type":"message","role":"assistant","content":[{"type":"output_text","text":"accepted"}]}
                    self.json({"id":f"resp-{number}","status":"completed","output":[output]})
                    return
                name = None
                tools = [t["function"]["name"] for t in data["tools"]]
                if number == 1:
                    if eager:
                        assert "mcp_notes_read" in tools
                        name, args = "mcp_notes_read", {"id":"one"}
                    else:
                        assert "search_tools" in tools and "Notes local reader" not in str(data)
                        assert (not peer) == (mode == "lazy")
                        name, args = "search_tools", {"query":"Notes"}
                elif number == 2 and not eager:
                    search = json.loads(steps[-1]["content"])
                    assert len(search["hits"]) == 1
                    name = "call_tool"
                    args = {"handle":search["hits"][0]["handle"],"arguments":{"id":"one"}}
                else:
                    assert number == (2 if eager else 3)
                    assert ("permitted document" in steps[-1]["content"]) != blocked
                    if image:
                        result=json.loads(steps[-1]["content"])
                        assert image not in json.dumps(data)
                        assert result["content"][1]["privateArtifact"]["mime"]=="image/png"
                msg = {"role":"assistant","content":"accepted"}
                if name:
                    msg = {"role":"assistant","tool_calls":[{"type":"function","id":f"step-{number}",
                            "function":{"name":name,"arguments":json.dumps(args)}}]}
                self.json({"choices":[{"message":msg,"finish_reason":"tool_calls" if name else "stop"}]})
            except Exception as e:
                failures.append(type(e).__name__)

    with tempfile.TemporaryDirectory() as home, http.server.ThreadingHTTPServer(("127.0.0.1",0),Mcp) as mcp, \
            http.server.ThreadingHTTPServer(("127.0.0.1",0),Model) as chat:
        root, state = Path(home,"work"), Path(home,"state")
        root.mkdir()
        state.mkdir(mode=0o700)
        threads = []
        for server in [mcp,chat]:
            thread=threading.Thread(target=server.serve_forever,args=(.02,),daemon=True)
            thread.start()
            threads.append(thread)
        server = {"id":"notes","label":"Notes","endpoint":{"kind":"http","url":f"http://127.0.0.1:{mcp.server_port}/mcp"},
                  "connect":"lazy" if mode=="lazy" else "eager","exposure":mode if eager or native else "portable",
                  "grants":{"tools":{"read":{"alias":"mcp_notes_read","effect":"write" if mode=="unsafe" else "read"}}}}
        config=Path(home,"mcp.json")
        config.write_text(json.dumps({"servers":[server]}))
        config.chmod(0o600)
        profile=dict(BASE,preset="coding",credential=None,endpoint=f"http://127.0.0.1:{chat.server_port}/chat")
        if native:
            profile["route"]={"dialect":"responses","client_search":True}
        Path(home,"model.json").write_text(json.dumps(profile))
        options = []
        if mode=="policy":
            deny=Path(home,"policy.json")
            deny.write_text(json.dumps({"revision":1,"rules":[{"id":"blocked","when":{"tool":"mcp_notes_read","origin":"mcp"},"decision":"deny"}]}))
            deny.chmod(0o600)
            options=[deny]
        app=Terminal(home,"code","model.json",root,state,*options,"--mcp",config)
        try:
            app.see("Type trust", "trust")
            app.see("Message ", "Retrieve a note")
            app.see("Type send to authorize","send")
            if not eager:
                app.see("Enter approve","approve")
                if mode=="restart":
                    app.see("Type send to authorize")
                    app.child.kill()
                    app.done(-9)
                    def summary():
                        return json.loads(subprocess.check_output([BINARY,"sessions",state,"list"],env={"HOME":home}))[0]
                    current=summary()
                    assert current["phase"]=="ready"
                    app=Terminal(home,"resume",state,current["binding"]["sessionId"],"model.json",root)
                    app.see("authorization was volatile")
                    app.done(1)
                    assert len(model)==1 and summary()["phase"]=="idle" and "tools/call" not in peer
                    print("Restart retired stale search without replay")
                    return
                app.see("Type send to authorize","send")
            if mode=="revoke":
                app.see("Enter approve","/mcp-disable notes")
                app.see("MCP notes revoked","approve")
            elif mode!="policy":
                app.see("Enter approve","approve")
            if mode=="unsafe":
                app.see("MCP delivery uncertain")
                app.done(1)
                info,=json.loads(subprocess.check_output([BINARY,"sessions",state,"list"],env={"HOME":home}))
                assert info["phase"]=="review" and len(model)==2 and peer.count("tools/call")==1
                assert not failures
                for file in state.rglob("*"):
                    if file.is_file():
                        assert b"synthetic-unsafe-reply" not in file.read_bytes()
                print("Filtered write reply held for review, no retry or leak")
                return
            app.see("Type send to authorize","send")
            app.done()
            assert not failures and len(model)==(2 if eager else 3)
            assert peer.count("tools/call")==int(not blocked)
            assert peer.count("server/discover")==1
            info,=json.loads(subprocess.check_output([BINARY,"sessions",state,"list"],env={"HOME":home}))
            assert info["phase"]=="idle"
            print(mode, len(model),"model requests,",peer.count("tools/call"),"MCP calls passed")
        finally:
            if app.child.poll() is None:
                app.child.kill()
                app.child.wait()
            mcp.shutdown()
            chat.shutdown()


if __name__ == "__main__":
    for kind in ("portable","eager","lazy","policy","revoke","native","restart","unsafe","image"):
        run(kind)
