"""Local image action exercised from a text-model CLI. Assets are synthetic."""
import base64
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

CLI = Path("target/debug/antigem").absolute()
SIM = Path("target/debug/antigem-sim").absolute()
PROFILE = json.loads(Path("examples/blank.json").read_bytes())
PNG = subprocess.check_output([SIM, "--image-fixture"], env={})
CANARY = b"SYNTHETIC_MEDIA_METADATA"


def exercise(allowed, tree_limit=None):
    requests = []
    failures = []
    result = {}

    class Peer(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            try:
                n = int(self.headers["Content-Length"])
                assert 0 < n < 65536
                raw = self.rfile.read(n)
                assert CANARY not in raw and b"iVBOR" not in raw
                body = json.loads(raw)
                requests.append(self.path)
                if self.path == "/chat":
                    assert body["model"] == "text-only"
                    if len(requests) == 1:
                        assert "generate_image" in {tool["function"]["name"] for tool in body["tools"]}
                        call = {"name": "generate_image", "arguments": json.dumps({
                            "model": "artist", "prompt": "Synthetic sample"})}
                        message = {"role": "assistant", "tool_calls": [{"type": "function", "id": "image-1", "function": call}]}
                        reason = "tool_calls"
                    else:
                        last = body["messages"][-1]
                        assert last["role"] == "tool" and last["tool_call_id"] == "image-1"
                        if allowed:
                            result.update(json.loads(last["content"]))
                            assert result["state"] == "complete" and len(result["outputs"]) == 1
                        else:
                            assert last["content"] == "denied"
                        message = {"role": "assistant", "content": "Acknowledged"}
                        reason = "stop"
                    response = {"choices": [{"message": message, "finish_reason": reason}]}
                else:
                    assert self.path == "/images/generations" and allowed
                    assert body == dict(model="artist", n=1, prompt="Synthetic sample", output_format="png")
                    response = {"data": [{"b64_json": base64.b64encode(PNG).decode()}]}
                payload = json.dumps(response).encode()
                self.send_response(200)
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)
            except Exception:
                failures.append(self.path)

    with tempfile.TemporaryDirectory() as home, http.server.HTTPServer(("127.0.0.1", 0), Peer) as peer:
        env = {"HOME": home}
        root = Path(home, "root")
        private = Path(home, "private")
        private.mkdir(mode=0o700)
        root.mkdir()
        origin = f"http://127.0.0.1:{peer.server_port}"
        profile = dict(PROFILE, preset="coding", credential=None, endpoint=origin + "/chat", model="text-only")
        options = []
        if tree_limit is not None:
            profile["route"] = {"price": {"version": 1, "currency": "USD", "input": 1, "output": 1}}
            conf = Path(home, "agents.json")
            conf.write_text(json.dumps({"config": {"revision": 1, "roles": {}, "targets": {},
                                                  "limits": {"limit_micros": tree_limit}}}))
            conf.chmod(0o600)
            options = ["--agents", str(conf)]
        Path(home, "chat.json").write_text(json.dumps(profile))
        config = dict(id="images", revision=1, provider="visual", account="isolated", format="images",
                      endpoint=origin + "/images/{operation}", credential=None, currency="USD", max_micros=50,
                      models=[dict(id="artist", actions=["generate"], quote_micros=20)])
        Path(home, "image.json").write_text(json.dumps(config))
        thread = threading.Thread(target=peer.serve_forever, args=(0.02,), daemon=True)
        thread.start()
        master, slave = pty.openpty()
        child = subprocess.Popen([CLI, "code", "chat.json", root, private,"--images","image.json",*options],
                                 env=env,cwd=home,stdin=slave,stdout=slave,stderr=slave)
        os.close(slave)

        def wait(needle):
            buf = bytearray()
            deadline = time.monotonic()+8
            while needle not in buf:
                assert time.monotonic() < deadline
                if select.select([master], [], [], 0.2)[0]:
                    buf.extend(os.read(master,4096))
                    assert len(buf)<65536 and CANARY not in buf and b"iVBOR" not in buf
            return buf

        def cmd(*args, ok=True):
            proc = subprocess.run([CLI,*args],env=env,cwd=home,capture_output=True,timeout=5)
            assert proc.returncode == int(not ok)
            assert CANARY not in proc.stdout and b"iVBOR" not in proc.stdout
            return proc.stdout

        try:
            wait(b"Message ")
            os.write(master,b"Prepare a sample\n")
            wait(b"Anything else stops.")
            os.write(master,b"send\n")
            view=wait(b"Enter approve")
            assert b"artist" in view and b"amount_micros" in view and requests==["/chat"]
            os.write(master,b"approve\n" if allowed else b"deny\n")
            if tree_limit == 20:
                wait(b"Budget")
                assert child.wait(timeout=8) == 1 and requests == ["/chat"] and not failures
                print("Combined parent and image limit refused before image upload")
                return
            wait(b"Anything else stops.")
            if tree_limit is not None:
                os.write(master, b"/agent-spend\n")
                response = wait(b"\r\n}\r\n")
                totals = json.loads(response[response.index(b"{"):])["totals"]
                assert totals["categories"]["image"]["estimated"] == 20
                assert totals["categories"]["main"]["uncertain"] == 1
            os.write(master,b"send\n")
            assert child.wait(timeout=8)==0 and not failures
            assert requests==(["/chat","/images/generations","/chat"] if allowed else ["/chat","/chat"])
            sid=json.loads(cmd("sessions",private,"list"))[0]["binding"]["sessionId"]
            cmd("sessions",private,"export",sid)
            assert not list(root.iterdir())
            if allowed:
                image_id=result["outputs"][0]
                receipt=json.loads(cmd("media","receipt",private,sid,result["media_job"]))
                assert receipt["state"]=="complete" and receipt["charged_micros"] is None
                assert json.loads(cmd("media","thumbnail",private,sid,image_id,"4"))["width"]==4
                cmd("media","preview",private,sid,image_id)
                cmd("media","save",private,sid,image_id,"out.png","confirm")
                saved=Path(home,"out.png").read_bytes()
                assert saved.startswith(b"\x89PNG") and CANARY not in saved
                cmd("media","save",private,sid,image_id,"out.png","confirm",ok=False)
                assert Path(home,"out.png").read_bytes()==saved
                imported=json.loads(cmd("media","import",private,sid,"out.png",'{"max_side":2}'))
                assert imported["height"]==1 and imported["width"]==2
            print("Media tool", "approved" if allowed else "denied", "passed", len(requests), "loopback requests")
        finally:
            if child.poll() is None:
                child.kill()
                child.wait()
            os.close(master)
            peer.shutdown()
            thread.join()


if __name__ == "__main__":
    exercise(False)
    exercise(True)
    exercise(True, 20)
    exercise(True, 50)


def standalone():
    """Exercise a lost synchronous reply, explicit status check and duplicate."""
    requests = []

    class MediaPeer(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            n = int(self.headers["Content-Length"])
            payload = json.loads(self.rfile.read(n))
            requests.append(self.path)
            if self.path == "/generate":
                assert requests == ["/generate"] and payload["client_request_id"] == "job"
                data = {"job_id":"receipt","state":"pending","charged_micros":15}
            else:
                assert self.path == "/status" and payload == {"job_id":"receipt"}
                data = {"job_id":"receipt","state":"completed","charged_micros":15,
                        "data":[{"b64_json":base64.b64encode(PNG).decode()}]}
            response = json.dumps(data).encode()
            self.send_response(200)
            # Announce more data than will arrive on the first request.
            self.send_header("Content-Length",str(len(response)+(16 if self.path == "/generate" else 0)))
            self.end_headers()
            self.wfile.write(response)

    with tempfile.TemporaryDirectory() as tmp, http.server.HTTPServer(("127.0.0.1",0),MediaPeer) as peer:
        env={"HOME":tmp}
        thread=threading.Thread(target=peer.serve_forever,args=(0.02,),daemon=True)
        thread.start()
        origin=f"http://127.0.0.1:{peer.server_port}"
        directory=Path(tmp,"state")
        directory.mkdir(mode=0o700)
        sid=json.loads(subprocess.check_output([CLI,"media","new",directory],env=env))["sessionId"]
        base=dict(id="images",revision=2,provider="test",account="fixture",models=[
            dict(id="artist",actions=["generate"],quote_micros=15)],credential=None,
            currency="USD",max_micros=15,format="async",endpoint=origin+"/generate",status_endpoint=origin+"/status")
        data=dict(id="job",action="generate",model="artist",count=1,prompt="test image")
        Path(tmp,"profile.json").write_text(json.dumps(base))
        Path(tmp,"request.json").write_text(json.dumps(data))

        def transfer(op, reply):
            master,slave=pty.openpty()
            args=[CLI,"media",op,directory,sid,"profile.json","job" if op=="poll" else "request.json"]
            proc=subprocess.Popen(args,cwd=tmp,env=env,stdin=slave,stdout=slave,stderr=slave)
            os.close(slave)
            try:
                text=bytearray()
                deadline=time.monotonic()+8
                while b"Type transfer" not in text:
                    assert time.monotonic()<deadline
                    if select.select([master],[],[],0.2)[0]:
                        text.extend(os.read(master,8192))
                assert b"artist" in text and b"amount_micros" in text
                os.write(master,reply+b"\n")
                return proc.wait(timeout=8)
            finally:
                if proc.poll() is None:
                    proc.kill()
                    proc.wait()
                os.close(master)

        def receipt():
            return json.loads(subprocess.check_output([CLI,"media","receipt",directory,sid,"job"],env=env))

        try:
            assert transfer("run",b"deny")==1 and requests==[]
            assert transfer("run",b"transfer")==1 and requests==["/generate"]
            first=receipt()
            assert first["billed"] and first["state"]=="pending"
            assert transfer("poll",b"transfer")==0 and requests==["/generate","/status"]
            end=receipt()
            assert end["attempts"]==end["polls"]==1 and len(end["outputs"])==1 and end["charged_micros"]==15
            duplicate=subprocess.run([CLI,"media","run",directory,sid,"profile.json","request.json"],
                                     cwd=tmp,env=env,capture_output=True,timeout=5)
            assert duplicate.returncode==1 and requests==["/generate","/status"]
            print("Standalone denial, lost reply, status-only recovery and duplicate refusal passed")
        finally:
            peer.shutdown()
            thread.join()


if __name__ == "__main__":
    standalone()
