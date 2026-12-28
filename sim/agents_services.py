"""Run selected child services using a separate MCP peer and a scripted model."""
import http.server
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading

from agents_terminal import Console, call
from mcp_terminal import Local
from side_terminal import BASE, BINARY


def run(mode):
    model, services, errors = [], [], []
    workflow = mode in ("code", "hybrid", "conflict", "rhai", "combo")
    remote = mode in ("connect-denied", "denied", "approved", "combo")
    changes = workflow and mode != "combo"
    language = "rhai" if mode == "rhai" else "structured"

    class Peer(Local):
        def do_POST(self):
            try:
                if self.path == "/mcp":
                    data = self.read("/mcp")
                    method = data["method"]
                    services.append(method)
                    if method == "server/discover":
                        result = {"supportedVersions": ["2026-07-28"], "capabilities": {"tools": {}}}
                    elif method == "tools/list":
                        result = {"tools": [{"name": "lookup", "inputSchema": {"type": "object"}}]}
                    else:
                        assert method == "tools/call" and data["params"]["name"] == "lookup"
                        assert data["params"]["arguments"] == {}
                        result = {"content": [{"type": "text", "text": "one remote value"}]}
                    self.json({"jsonrpc": "2.0", "id": data["id"], "result": dict(result, resultType="complete")})
                    return
                req = self.read("/chat")
                model.append(1)
                assert "unshared" not in str(req)
                names = {t["function"]["name"] for t in req["tools"]}
                if workflow:
                    assert names == ({"execute_workflow", "read_file"} if mode == "hybrid" else {"execute_workflow"})
                else:
                    assert names == {"mcp_lookup"}
                if len(model) == 1:
                    if changes:
                        script = {"language": language, "workflow_id": "edit"}
                        if language == "structured":
                            script.update(steps=[
                                {"op": "call", "as": "input", "tool": "read_file", "args": {"path": "one.txt"}},
                                {"op": "call", "as": "edit", "tool": "apply_patch",
                                 "args": {"path": "one.txt", "old": "before", "new": "after",
                                          "revision": {"$": "input", "path": "/revision"}}}],
                                output={"$": "edit"})
                        else:
                            script.update(source='let f=tool("read_file",#{path:"one.txt"});'
                                          'return tool("apply_patch",#{path:"one.txt",old:"before",'
                                          '"new":"after",revision:get(f,"/revision")});')
                        msg = call("execute_workflow", script)
                    elif mode == "combo":
                        msg = call("execute_workflow", {
                            "language": "structured", "workflow_id": "remote",
                            "steps": [{"op": "call", "as": "answer", "tool": "mcp_lookup", "args": {}}],
                            "output": {"$": "answer", "path": "/content/0/text"}})
                    else:
                        msg = call("mcp_lookup", {})
                else:
                    body = req["messages"][-1]["content"]
                    if changes:
                        receipt = json.loads(body)
                        assert receipt["steps"][0] == [1, "success"]
                        assert (receipt["steps"][1][1] == "success") == (mode != "conflict")
                    elif mode == "denied":
                        assert "one remote value" not in body
                    else:
                        assert "one remote value" in body
                    msg = dict(role="assistant", content="child complete")
                self.json({"choices": [{"message": msg, "finish_reason": "tool_calls" if len(model) == 1 else "stop"}]})
            except Exception as error:
                errors.append(type(error).__name__)

    with tempfile.TemporaryDirectory() as home, http.server.ThreadingHTTPServer(("127.0.0.1", 0), Peer) as peer:
        project, isolated, private, path = (Path(home, n) for n in ("main", "isolated", "private", "agents"))
        for d in (project, isolated, private):
            d.mkdir(mode=0o700)
        (isolated / ".git").mkdir()
        original, task = project / "one.txt", isolated / "one.txt"
        original.write_text("unshared\n")
        task.write_text("before\n")
        url = f"http://127.0.0.1:{peer.server_port}"
        profile = dict(BASE, preset="coding", endpoint=url + "/chat", credential=None)
        target = {"host": "desktop", "backend": {"kind": "api", "profile": profile}}
        role = {"name": "role", "select": {"mode": "pinned", "target": "one"}, "targets": ["one"]}
        config = {"config": {"revision": 1, "targets": {"one": target}, "roles": {"work": role}}}
        if remote:
            config["servers"] = [{"id": "allowed", "label": "selected server", "connect": "eager", "exposure": "eager",
                                  "endpoint": {"kind": "http", "url": url + "/mcp"}, "grants": {"tools": {
                                      "lookup": {"alias": "mcp_lookup", "effect": "read"}}}}]
            role["servers"] = ["allowed"]
        if changes:
            config["worktrees"] = {"feature": str(isolated)}
            target["isolated_workspace"] = "feature"
            role.update(isolation="worktree", tools=["read_file", "apply_patch"])
        if workflow:
            role["workflow"] = dict(mode="hybrid" if mode == "hybrid" else "code",
                                    tools=role.get("tools", ["mcp_lookup"]), writes=changes,
                                    external=remote, languages=[language], direct=["read_file"])
        path.write_text(json.dumps(config))
        path.chmod(0o600)
        thread = threading.Thread(target=peer.serve_forever, args=(0.02,), daemon=True)
        thread.start()
        p = Console(home, "agents", private, project, path)
        try:
            p.tree()
            p.send("@work Perform the assigned task")
            child = p.start()

            def allow(name, yes=True):
                item = p.approval()
                assert item["tool"] == name and item["child"] == child, name
                if name == "mcp_connect":
                    assert not services and not model
                if name == "apply_patch":
                    assert task.read_text() == "before\n" and original.read_text() == "unshared\n"
                    if mode == "conflict":
                        task.write_text("user change\n")
                p.answer(item, yes)

            if remote:
                allow("mcp_connect", mode != "connect-denied")
            if mode != "connect-denied":
                allow("provider_request")
                if workflow:
                    allow("execute_workflow")
                allow("apply_patch" if changes else "mcp_lookup", mode != "denied")
                allow("provider_request")
            result = p.status()
            assert result["state"] == "finished"
            p.send("exit")
            p.done()
            assert not errors and len(model) == (0 if mode == "connect-denied" else 2)
            assert services.count("tools/call") == int(mode in ("approved", "combo"))
            assert original.read_text() == "unshared\n"
            if changes:
                report = json.loads(subprocess.check_output([BINARY, "sessions", private, "workflow", child, "edit"],
                                                            env={"HOME": home}, cwd=home, timeout=5))
                assert len(report["steps"]) == 2 and result["usage"]["tools"] == 3
                assert task.read_text() == ("user change\n" if mode == "conflict" else "after\n")
            print(mode, "child service passed", len(model), "provider requests", services.count("tools/call"), "MCP calls")
        finally:
            if p.child.poll() is None:
                p.child.kill()
                p.child.wait()
            peer.shutdown()
            thread.join()


if __name__ == "__main__":
    import sys
    for choice in ("connect-denied", "denied", "approved", "code", "hybrid", "conflict", "combo"):
        run(choice)
    if "--rhai" in sys.argv:
        run("rhai")
