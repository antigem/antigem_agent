"""Exercise local inspection, grant selection and chat use without installing vendor software."""
from pathlib import Path
import json
import subprocess
import http.server
import tempfile
import threading

from side_terminal import BASE, BINARY, Terminal
from mcp_terminal import Local

SENTENCE = "Use the local checklist."
REFERENCE = "Check release notes separately."


def run():
    requests, failures, service_calls = [], [], []
    class Peer(Local):
        def do_POST(self):
            try:
                if self.path=="/mcp":
                    packet=self.read("/mcp")
                    service_calls.append(packet["method"])
                    if packet["method"]=="server/discover":
                        result={"supportedVersions":["2026-07-28"],"capabilities":{"tools":{}}}
                    else:
                        assert packet["method"]=="tools/list"
                        result={"tools":[{"name":"lookup","inputSchema":{"type":"object"}}]}
                    self.json({"jsonrpc":"2.0","id":packet["id"],"result":dict(result,resultType="complete")})
                    return
                request = self.read("/chat")
                steps=request["messages"]
                requests.append(request)
                assert REFERENCE not in str(steps)
                if len(requests)==1:
                    assert all(t["function"]["name"]!="load_skill" for t in request["tools"])
                    assert steps[-1]["content"]=="/skill demo/tools/skill:review"
                    assert SENTENCE in steps[-2]["content"] and steps[-2]["role"]=="user"
                    name=None
                elif len(requests)==2:
                    assert SENTENCE not in str(steps)
                    name="search_skills"
                    args={"query":"review"}
                elif len(requests)==3:
                    assert SENTENCE not in str(steps)
                    hit,=json.loads(steps[-1]["content"])["hits"]
                    assert hit["id"]=="demo/tools/skill:review"
                    name="load_skill"
                    args={"id":hit["id"],"generation":hit["generation"]}
                elif len(requests)==4:
                    assert SENTENCE in steps[-1]["content"] and steps[-1]["role"]=="tool"
                    name=None
                elif len(requests)==5:
                    name="read_file"
                    args={"path":"simple.txt"}
                else:
                    assert len(requests)==6 and "simple input" in steps[-1]["content"]
                    name=None
                msg={"role":"assistant","content":"Accepted"}
                if name:
                    msg={"role":"assistant","tool_calls":[{"id":f"call-{len(requests)}","type":"function",
                        "function":{"name":name,"arguments":json.dumps(args)}}]}
                self.json({"choices":[{"message":msg,"finish_reason":"tool_calls" if name else "stop"}]})
            except Exception as e:
                failures.append(type(e).__name__)
    with tempfile.TemporaryDirectory() as home, http.server.HTTPServer(("127.0.0.1",0),Peer) as httpd:
        root=Path(home,"root")
        private=Path(home,"state")
        pkg=Path(home,"pack")
        root.mkdir()
        private.mkdir(mode=0o700)
        (root/"simple.txt").write_text("simple input")
        (pkg/"skills/review/references").mkdir(parents=True)
        (pkg/"skills/review/SKILL.md").write_text("---\nname: review\ndescription: Review helpers\n---\n"+SENTENCE)
        (pkg/"skills/review/references/guide.md").write_text(REFERENCE)
        (pkg/"antigem-plugin.json").write_text(json.dumps({"schema_version":2,"name":"tools","version":"1.0.0",
            "components":[{"path":"ask.json","kind":"hook"}]}))
        (pkg/"ask.json").write_text(json.dumps({"name":"needs-review","definition":{
            "id":"one","event":"pre_tool","priority":1,"when":{"tool":"read_file"},"action":{"kind":"ask"}}}))
        (pkg/"install.sh").write_text("exit 1\n")
        (pkg/".mcp.json").write_text(json.dumps({"mcpServers":{"notes":{"url":f"http://127.0.0.1:{httpd.server_port}/mcp"}}}))
        profile=Path(home,"profile.json")
        profile.write_text(json.dumps(dict(BASE,credential=None,preset="coding",endpoint=f"http://127.0.0.1:{httpd.server_port}/chat")))
        def cli(*args,data=None):
            return json.loads(subprocess.check_output([BINARY,"packages",private,"blank",*args],env={"HOME":home},
                                  cwd=home,timeout=6,input=None if data is None else json.dumps(data).encode()))
        preview=cli("parse","npx skills add sample/project --skill review")
        assert preview["source"]["skill"]=="review"
        report=cli("inspect","demo","agy plugin install ./pack")
        assert SENTENCE not in str(report) and REFERENCE not in str(report)
        assert report["review"]["expected_generation"]==0 and not requests
        revision=report["review"]["digest"]
        assert not cli("list")["packages"]
        keys=["skill:review","hook:needs-review","mcp:notes"]
        assert cli("install","demo",revision,"0",data=keys)["generation"]==1
        assert not cli("search")["hits"]
        first=cli("enable","demo",revision,"skill:review","1",data={"permission":"text","references":["references/guide.md"]})
        assert first["generation"]==2
        assert REFERENCE in cli("load","demo/tools/skill:review","references/guide.md")
        assert SENTENCE not in str(cli("search","review"))
        thread=threading.Thread(target=httpd.serve_forever,args=(.02,),daemon=True)
        thread.start()
        def launch(mode="profile"):
            return Terminal(home,"code",profile,root,private,"--packages",mode)
        try:
            app=launch()
            app.see("Message ","/skill demo/tools/skill:review")
            app.see("Type send to authorize","send")
            app.done()
            cli("enable","demo",revision,"skill:review","2",data={"permission":"text","discover":True})
            app=launch("profile-discover")
            app.see("Message ","Look up a skill")
            for _ in range(2):
                app.see("Type send to authorize","send")
                app.see("Enter approve","approve")
            app.see("Type send to authorize","send")
            app.done()
            cli("enable","demo",revision,"hook:needs-review","3",data={"permission":"hook"})
            app=launch()
            app.see("Message ","Read a file")
            app.see("Type send to authorize","send")
            app.see("Enter approve","approve")
            app.see("Type send to authorize","send")
            app.done()
            assert len(requests)==6 and not failures
            app=launch()
            app.see("Message ","/skill demo/tools/skill:review")
            app.see("Type send to authorize")
            cli("disable","demo",revision,"skill:review","4")
            app.send("send")
            app.done(1)
            assert len(requests)==6
            cli("disable","demo",revision,"hook:needs-review","5")
            assert not cli("search")["hits"]
            grant={"permission":"service","exposure":"portable","connect":"eager","grants":{"tools":{"lookup":{"effect":"read"}}}}
            cli("enable","demo",revision,"mcp:notes","6",data=grant)
            app=launch()
            app.see("Type trust")
            cli("disable","demo",revision,"mcp:notes","7")
            app.send("trust")
            app.see("RevisionConflict")
            app.see("Message ","stop")
            app.done(1)
            assert not service_calls
            cli("enable","demo",revision,"mcp:notes","8",data=grant)
            app=launch()
            app.see("Type trust","trust")
            app.see("Message ","stop")
            app.done(1)
            assert service_calls==["server/discover","tools/list"] and len(requests)==6 and not failures
            print("Pasted syntax, inactive staging, private reference, discovery, hook, MCP connection and concurrent revocation passed")
        finally:
            if app.child.poll() is None:
                app.child.kill()
                app.child.wait()
            httpd.shutdown()
            thread.join()


if __name__=="__main__":
    run()
