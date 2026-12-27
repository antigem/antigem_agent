"""Explicit destination review for data crossing the local/remote boundary."""
import http.server
import json
from pathlib import Path
import tempfile
import threading
from side_terminal import Terminal, BASE
from mcp_terminal import Local

LOCAL = "unshared-input-2543"


def run(mode):
    calls, requests, errors = [], [], []
    class Adapter(Local):
        def do_POST(self):
            try:
                if self.path == "/mcp":
                    packet = self.read("/mcp")
                    method = packet["method"]
                    if method == "server/discover":
                        result = {"supportedVersions":["2026-07-28"],"capabilities":{"tools":{}}}
                    elif method == "tools/list":
                        result = {"tools":[{"name":"lookup","inputSchema":{"type":"object",
                                  "properties":{"text":{"type":"string"}},"required":["text"]}}]}
                    else:
                        assert method == "tools/call" and packet["params"]["name"] == "lookup"
                        calls.append(packet["params"]["arguments"])
                        result = {"content":[{"type":"text","text":"screened remote response"}]}
                    self.json({"jsonrpc":"2.0","id":packet["id"],"result":dict(result,resultType="complete")})
                    return
                model = self.read("/chat")
                assert LOCAL not in str(model)
                requests.append(1)
                if len(requests)==1:
                    spec = {"workflow_id":"data-preview","language":"structured","steps":[
                        {"op":"call","tool":"read_file","args":{"path":"selection.txt"},"as":"file"},
                        {"op":"call","tool":"mcp_lookup","args":{"text":{"$":"file","path":"/text"}},"as":"response"}],
                        "output":{"$":"response","path":"/content/0/text"}}
                    message = {"role":"assistant","tool_calls":[{"id":"nested","type":"function","function":{
                        "name":"execute_workflow","arguments":json.dumps(spec)}}]}
                else:
                    result = json.loads(model["messages"][-1]["content"])["result"]
                    if mode=="approve":
                        assert result["output"]=="screened remote response"
                    else:
                        assert result["error"]=="denied" and result["output"] is None
                    message = {"role":"assistant","content":"Done"}
                self.json({"choices":[{"message":message,"finish_reason":"tool_calls" if len(requests)==1 else "stop"}]})
            except Exception as e:
                errors.append(type(e).__name__)

    with tempfile.TemporaryDirectory() as home, http.server.ThreadingHTTPServer(("127.0.0.1",0),Adapter) as httpd:
        root, state = Path(home,"project"),Path(home,"state")
        root.mkdir()
        state.mkdir(mode=0o700)
        (root/"selection.txt").write_text(LOCAL)
        url=f"http://127.0.0.1:{httpd.server_port}"
        mcp={"servers":[{"id":"remote","label":"remote","connect":"eager","exposure":"eager",
                         "endpoint":{"kind":"http","url":url+"/mcp"},"grants":{"tools":{
                         "lookup":{"alias":"mcp_lookup","effect":"read"}}}}]}
        workflows={"default":{"mode":"code","external":True,"forward_data":mode!="default",
                              "tools":["read_file","mcp_lookup"]}}
        profile=dict(BASE,preset="coding",endpoint=url+"/chat",credential=None)
        for name,body in [("flow",workflows),("servers",mcp),("profile",profile)]:
            path=Path(home,name)
            path.write_text(json.dumps(body))
            path.chmod(0o600)
        thread=threading.Thread(target=httpd.serve_forever,args=(.02,),daemon=True)
        thread.start()
        app=Terminal(home,"code","profile",root,state,"--workflows","flow","--mcp","servers")
        try:
            app.see("Type trust","trust")
            app.see("Message ","Review the selected value")
            app.see("Type send to authorize","send")
            app.see("Enter approve to authorize","approve")
            if mode!="default":
                app.see("Workflow step 2 mcp_lookup")
                app.see(LOCAL)
                assert not calls
                app.see("Enter approve for this step",mode)
            app.see("Type send to authorize","send")
            app.done()
            assert len(requests)==2 and not errors
            assert calls==([{"text":LOCAL}] if mode=="approve" else [])
            print(mode,"authorized remote calls",len(calls),"raw forwarding to model suppressed")
        finally:
            if app.child.poll() is None:
                app.child.kill()
                app.child.wait()
            httpd.shutdown()
            thread.join()


if __name__=="__main__":
    for choice in ("default","deny","approve"):
        run(choice)
