"""Linux CLI smoke test. Temporary data, ephemeral loopback and no account."""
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
PROFILE = json.loads(Path("examples/blank.json").read_text())


def exercise(mode, dialect="chat_completions"):
    requests = []
    failures = []

    class Peer(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            try:
                assert self.path == "/chat"
                assert self.headers.get("Authorization") is None
                n = int(self.headers["Content-Length"])
                assert 0 < n <= 65536
                body = json.loads(self.rfile.read(n))
                assert "SYNTHETIC_PRIVATE" not in json.dumps(body)
                steps = body.get("messages") or body.get("input") or body.get("contents")
                if len(steps)>1 and dialect!="chat_completions":
                    index = len(requests)
                    if dialect=="responses":
                        result = steps[-1]
                        assert result["type"]=="function_call_output"
                        assert result["call_id"]==f"call-{index}"
                        content = result["output"]
                    elif dialect=="messages":
                        result = steps[-1]["content"][0]
                        assert result["type"]=="tool_result" and result["tool_use_id"]==f"call-{index}"
                        content = result["content"]
                    elif dialect=="gemini":
                        assert steps[-2]["parts"][0]["thoughtSignature"]==f"opaque-{index}"
                        result = steps[-1]["parts"][0]["functionResponse"]
                        assert "id" not in result
                        content = result["response"]["result"]
                    else:
                        result=steps[-1]["content"][0]["toolResult"]
                        assert result["toolUseId"]==f"call-{index}"
                        content=result["content"][0]["text"]
                    steps[-1]={"content":content,"tool_call_id":f"call-{index}"}
                requests.append(len(steps))
                if mode == "lost":
                    self.close_connection = True
                    return
                args = {"path": "config/retry.txt"}
                if len(requests) == 1:
                    assert args["path"] not in json.dumps(steps)
                    name = "read_file"
                elif len(requests) == 2:
                    assert steps[-1]["tool_call_id"] == "call-1"
                    read = json.loads(steps[-1]["content"])
                    assert read["text"] == "max_attempts=2\n"
                    name = "apply_patch"
                    args.update(revision=read["revision"], old="max_attempts=2", new="max_attempts=3")
                else:
                    assert len(requests) == 3 and steps[-1]["tool_call_id"] == "call-2"
                    assert ("applied" in steps[-1]["content"]) == (mode == "approve")
                    name = None
                message = {"role": "assistant"}
                if name:
                    message["tool_calls"] = [{"id": f"call-{len(requests)}", "type": "function",
                                               "function": {"name": name, "arguments": json.dumps(args)}}]
                else:
                    message["content"] = "Result acknowledged."
                payload = json.dumps({"choices": [{"index": 0, "message": message,
                                                  "finish_reason": "tool_calls" if name else "stop"}]}).encode()
                call_id=f"call-{len(requests)}"
                if dialect=="responses":
                    item=({"type":"function_call","call_id":call_id,"name":name,"arguments":json.dumps(args)}
                          if name else {"type":"message","role":"assistant","content":[{"type":"output_text","text":"ack"}]})
                    payload=json.dumps({"id":"resp","status":"completed","output":[item]}).encode()
                elif dialect=="messages":
                    item=({"type":"tool_use","id":call_id,"name":name,"input":args} if name else {"type":"text","text":"ack"})
                    payload=json.dumps({"type":"message","role":"assistant","content":[item],"stop_reason":"tool_use" if name else "end_turn"}).encode()
                elif dialect=="gemini":
                    item=({"functionCall":{"name":name,"args":args},"thoughtSignature":f"opaque-{len(requests)}"} if name else {"text":"ack"})
                    payload=json.dumps({"candidates":[{"finishReason":"STOP","content":{"role":"model","parts":[item]}}]}).encode()
                elif dialect=="converse":
                    item=({"toolUse":{"toolUseId":call_id,"name":name,"input":args}} if name else {"text":"ack"})
                    payload=json.dumps({"stopReason":"tool_use" if name else "end_turn","output":{"message":{"role":"assistant","content":[item]}}}).encode()
                self.send_response(200)
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)
            except Exception:
                failures.append("unexpected HTTP exchange")

    with tempfile.TemporaryDirectory() as home, http.server.HTTPServer(("127.0.0.1", 0), Peer) as httpd:
        root = Path(home, "project")
        file = root / "config/retry.txt"
        state = Path(home, "journal")
        state.mkdir(mode=0o700)
        file.parent.mkdir(parents=True)
        file.write_text("max_attempts=2\n")
        (root / ".env").write_text("SYNTHETIC_PRIVATE")
        profile = dict(PROFILE, preset="coding", credential=None,
                       endpoint=f"http://127.0.0.1:{httpd.server_port}/chat")
        profile["model"]="chat"
        profile["route"]={"dialect":dialect}
        Path(home, "profile.json").write_text(json.dumps(profile))
        server = threading.Thread(target=httpd.serve_forever, args=(0.02,), daemon=True)
        server.start()
        master, slave = pty.openpty()
        proc = subprocess.Popen([BINARY, "code", "profile.json", root, state], cwd=home,
                                env={"HOME": home}, stdin=slave, stdout=slave, stderr=slave)
        os.close(slave)
        buffer = bytearray()

        def wait(marker, reply):
            end = time.monotonic() + 5
            while marker not in buffer:
                assert time.monotonic() < end, "timed out waiting for " + marker.decode()
                if select.select([master], [], [], 0.25)[0]:
                    buffer.extend(os.read(master, 4096))
                    assert len(buffer) < 65536
            assert b"SYNTHETIC_PRIVATE" not in buffer and b"opaque-" not in buffer
            if reply == mode and mode in ("approve", "deny"):
                assert b"-max_attempts=2" in buffer and b"+max_attempts=3" in buffer
                assert file.read_text() == "max_attempts=2\n"
            buffer.clear()
            os.write(master, (reply + "\n").encode())

        try:
            wait(b"Message ", "Change the retry limit to 3.")
            wait(b"Anything else stops.", "send")
            if mode=="lost":
                assert proc.wait(timeout=5) != 0
                assert requests == [1] and not failures
                def saved(*args):
                    return subprocess.check_output([BINARY,"sessions",state,*args],env={"HOME":home},cwd=home,timeout=5)
                summary=json.loads(saved("list"))[0]
                assert summary["phase"]=="review"
                session=summary["binding"]["sessionId"]
                active=json.loads(saved("inspect",session))["active_requests"]
                assert len(active)==1 and active[0]["attempts"]==1 and active[0]["delivery"]=="Unknown"
                assert b"NeedsReview" in saved("export",session)
                saved("resolve",session,"abandon")
                assert json.loads(saved("list"))[0]["phase"]=="idle"
                assert requests==[1] and file.read_text()=="max_attempts=2\n"
                print("lost response held for review, one upload, no replay")
                return
            wait(b"Anything else stops.", "stop" if mode == "withhold" else "send")
            if mode != "withhold":
                wait(b"Enter approve", mode)
                wait(b"Anything else stops.", "send")
            status = proc.wait(timeout=5)
            assert status == int(mode == "withhold")
            assert not failures
            assert requests == ([1] if mode == "withhold" else [1, 3, 5])
            assert file.read_text() == ("max_attempts=3\n" if mode == "approve" else "max_attempts=2\n")
            assert len(list(state.glob("*.intent"))) == int(mode == "approve")
            assert len(list(state.glob("*.result"))) == int(mode == "approve")
            def inspect(*args):
                return subprocess.check_output([BINARY, "sessions", state, *args], cwd=home,
                                               env={"HOME": home}, timeout=5)

            sessions = json.loads(inspect("list"))
            assert len(sessions) == 1 and sessions[0]["phase"] == "idle"
            sid = sessions[0]["binding"]["sessionId"]
            transcript = inspect("export", sid)
            assert b"SYNTHETIC_PRIVATE" not in transcript and b"opaque-" not in transcript
            assert json.loads(inspect("inspect", sid))["session"]["cursor"] > 0
            history = json.loads(inspect("history", sid))
            assert history["messages"][0]["role"] == "user"
            fork = json.loads(inspect("fork", sid))["binding"]["sessionId"]
            assert json.loads(inspect("history", fork)) == history
            inspect("delete", fork, "confirm")
            assert len(json.loads(inspect("list"))) == 1
            if mode == "approve":
                assert b"checkpoint-" in transcript and b"max_attempts=3" in transcript
                os.close(master)
                master, slave = pty.openpty()
                proc = subprocess.Popen([BINARY, "resume", state, sid, "profile.json", root],
                                        cwd=home, env={"HOME": home}, stdin=slave,
                                        stdout=slave, stderr=slave)
                os.close(slave)
                buffer.clear()
                wait(b"Enter include", "include")
                wait(b"Message ", "No follow-up changes.")
                wait(b"Anything else stops.", "stop")
                assert proc.wait(timeout=5) == 1 and len(requests) == 3
                assert json.loads(inspect("inspect", sid))["session"]["binding"]["ownerGeneration"] == 2
                inspect("check")
            def resources(*args):
                return json.loads(subprocess.check_output([BINARY,"resources",state,*args],env={"HOME":home},timeout=5))
            assert resources("preset","compact")["resources"]["budget_mib"] == 48
            assert resources("set","/resources/history/visible_messages","80")["resources"]["history"]["visible_messages"] == 80
            assert resources("reset","/resources/history")["resources"]["history"]["visible_messages"] == 30
            assert resources("reset")["resources"]["budget_mib"] == 64
            print(dialect, mode, "passed", len(requests), "loopback requests")
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()
            os.close(master)
            httpd.shutdown()
            server.join()


if __name__ == "__main__":
    for decision in ("approve", "deny", "withhold", "lost"):
        exercise(decision)
    for dialect in ("responses", "messages", "converse", "gemini"):
        exercise("approve", dialect)
