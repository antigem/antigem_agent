"""P10 terminal and crash recovery with a scripted model and private files."""
from pathlib import Path
import http.server
import json
import subprocess
import sys
import tempfile
import threading
from side_terminal import Terminal, BASE, BINARY

KEY = "owned-operation"
READ = [{"tool": "read_file", "args": {"path": name}} for name in ["first.txt", "second.txt"]]


def proposal(language, mode):
    if language == "rhai":
        source = '''let files=parallel([#{tool:"read_file",args:#{path:"first.txt"}},
              #{tool:"read_file",args:#{path:"second.txt"}}]);
              let first=tool("apply_patch",#{path:"first.txt", revision:get(files,"/0/revision"),old:"initial","new":"approved"});
              return tool("apply_patch",#{path:"second.txt", revision:get(files,"/1/revision"),old:"initial","new":"declined"});'''
        if mode == "syntax":
            source = "let x = ;"
        if mode == "budget":
            source = "loop {}"
        return {"workflow_id": KEY, "language": language, "source": source}
    steps = [{"op":"parallel","calls":READ,"as":"files"}]
    for idx, new in enumerate(["approved", "declined"]):
        steps.append({"op":"call","tool":"apply_patch","args":{"path":READ[idx]["args"]["path"],
                     "revision":{"$":"files","path":f"/{idx}/revision"},"old":"initial","new":new},"as":"edit"+str(idx)})
    return {"workflow_id": KEY, "language": "structured", "steps": steps, "output": {"$": "edit1"}}


def run(language, mode):
    failures, calls = [], []
    bad = mode in ("budget", "syntax")
    class Peer(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            try:
                size = int(self.headers["Content-Length"])
                assert 0 < size < (1 << 17)
                data = json.loads(self.rfile.read(size))
                tools = [t["function"]["name"] for t in data["tools"]]
                assert "execute_workflow" in tools and "ask_user" in tools
                assert ("read_file" in tools) == (mode == "hybrid")
                assert "apply_patch" not in tools
                calls.append(len(data["messages"]))
                if len(calls) == 1:
                    call = True
                elif len(calls) == 2:
                    output = json.loads(data["messages"][-1]["content"])
                    assert output["workflow_id"] == KEY
                    if bad:
                        assert output["result"]["error"] and not output["steps"]
                    else:
                        assert output["steps"] == [[1,"success"],[2,"success"],[3,"success"],[4,"blocked"]]
                    call = not bad
                else:
                    assert len(calls) == 3
                    assert data["messages"][-1]["content"]=="blocked"
                    call = False
                msg = {"role":"assistant","content":"Acknowledged"}
                if call:
                    msg = {"role":"assistant","tool_calls":[{"id":f"outer-{len(calls)}","type":"function",
                           "function":{"name":"execute_workflow","arguments":json.dumps(proposal(language,mode))}}]}
                result = json.dumps({"choices":[{"message":msg,"finish_reason":"tool_calls" if call else "stop"}]}).encode()
                self.send_response(200)
                self.send_header("Content-Length",str(len(result)))
                self.end_headers()
                self.wfile.write(result)
            except Exception as exc:
                failures.append(type(exc).__name__)
    with tempfile.TemporaryDirectory() as home, http.server.HTTPServer(("127.0.0.1",0),Peer) as peer:
        root, private = Path(home,"project"), Path(home,"state")
        root.mkdir()
        private.mkdir(mode=0o700)
        one,two = root/"first.txt",root/"second.txt"
        one.write_text("initial\n")
        two.write_text("initial\n")
        config=Path(home,"flow.json")
        policy={"mode":"hybrid" if mode=="hybrid" else "code", "languages":[language],
                "tools":["read_file","apply_patch"],"writes":True,"direct":["read_file"],"limits":{"operations":1000}}
        config.write_text(json.dumps({"models":{"fixture":policy}}))
        config.chmod(0o600)
        path=Path(home,"profile.json")
        path.write_text(json.dumps(dict(BASE,endpoint=f"http://127.0.0.1:{peer.server_port}/chat",preset="coding",credential=None)))
        options=[]
        if mode in ("policy","native-policy"):
            rules=Path(home,"policy.json")
            rules.write_text(json.dumps({"revision":1,"rules":[{"id":"deny-second","decision":"deny","when":{"path_prefix":"second.txt","tool":"apply_patch","origin":"workflow" if mode=="policy" else "native"}}]}))
            rules.chmod(0o600)
            options=[rules]
        def cli(*args):
            return json.loads(subprocess.check_output([BINARY,"sessions",private,*args],env={"HOME":home},timeout=5))
        threading.Thread(target=peer.serve_forever,args=(.02,),daemon=True).start()
        app=Terminal(home,"code",path,root,private,*options,"--workflows",config)
        try:
            app.see("Message ", "Try the two edits")
            app.see("Type send to authorize","send")
            app.see("Enter approve to authorize", "approve")
            if not bad:
                app.see("Workflow step 3 apply_patch")
                assert one.read_text()==two.read_text()=="initial\n"
                app.see("Enter approve for this step","approve")
                if mode not in ("policy","native-policy"):
                    app.see("Workflow step 4 apply_patch")
                    assert one.read_text()=="approved\n" and two.read_text()=="initial\n"
                    if mode=="crash":
                        app.child.kill()
                        app.done(-9)
                        info,=cli("list")
                        session=info["binding"]["sessionId"]
                        app=Terminal(home,"resume",private,session,path,root)
                        app.done(1)
                        assert cli("list")[0]["phase"]=="review"
                        receipt=cli("workflow",session,KEY)
                        assert receipt["state"]=="review" and len(receipt["steps"])==3
                        assert receipt["steps"][2]["outcome"]["checkpoint"]
                        assert calls==[1] and len(list(private.glob("*.result")))==1
                        subprocess.check_call([BINARY,"sessions",private,"resolve",session,"applied"],env={"HOME":home})
                        assert cli("workflow",session,KEY)["state"]=="resolved"
                        print(language,"owner exit preserved three steps and one write")
                        return
                    app.see("Enter approve for this step","deny")
            app.see("Type send to authorize","send")
            if not bad:
                app.see("Workflow key already recorded")
                app.see("Type send to authorize","send")
            app.done()
            assert not failures
            info,=cli("list")
            receipt=cli("workflow",info["binding"]["sessionId"],KEY)
            assert receipt["state"]=="stopped" and info["phase"]=="idle"
            assert two.read_text()=="initial\n"
            assert len(list(private.glob("*.result"))) == int(not bad)
            if bad:
                assert not receipt["steps"] and one.read_text()=="initial\n"
            else:
                assert len(receipt["steps"])==4 and len(calls)==3
                assert receipt["steps"][2]["outcome"]["checkpoint"]
                assert receipt["steps"][2]["intent"]["approved_payload_hash"]
                assert not receipt["steps"][3]["intent"]["approved"]
                assert one.read_text()=="approved\n"
            print(language,mode,"passed",len(calls),"provider requests,",int(not bad),"writes")
        finally:
            if app.child.poll() is None:
                app.child.kill()
                app.child.wait()
            peer.shutdown()


if __name__=="__main__":
    for case in ("code","hybrid","policy","native-policy","crash"):
        run("structured",case)
    if "--rhai" in sys.argv:
        for case in ("code","hybrid","policy","native-policy","crash","syntax","budget"):
            run("rhai",case)
