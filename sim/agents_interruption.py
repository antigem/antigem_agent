"""Interrupt a real child after the loopback peer receives the paid request."""
import http.server
import json
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import threading

from agents_terminal import Console
from side_terminal import BASE, BINARY


def run():
    received, dispose = threading.Event(), threading.Event()
    seen = []

    class Peer(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            assert self.path == "/chat"
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            assert body["model"] == "chosen" and "original task" in str(body)
            seen.append(1)
            received.set()
            dispose.wait(12)

    with tempfile.TemporaryDirectory() as home, http.server.ThreadingHTTPServer(("127.0.0.1", 0), Peer) as peer:
        root, private, path = (Path(home, name) for name in ("project", "state", "agents"))
        root.mkdir()
        private.mkdir(mode=0o700)
        profile = dict(BASE, preset="coding", credential=None, endpoint=f"http://127.0.0.1:{peer.server_port}/chat",
                       model="chosen", context_tokens=10000, route={"price": {"version": 1, "currency": "USD",
                                                                           "input": 4000, "output": 0}})
        config = {"revision": 1, "limits": {"limit_micros": 100},
                  "targets": {"local": {"host": "desktop", "backend": {"kind": "api", "profile": profile}}},
                  "roles": {"task": {"name": "worker", "targets": ["local"], "max_requests": 1,
                                     "select": {"mode": "pinned", "target": "local"}}}}
        path.write_text(json.dumps({"config": config}))
        path.chmod(0o600)
        args = ["agents", private, root, path]
        thread = threading.Thread(target=peer.serve_forever, args=(0.02,), daemon=True)
        thread.start()
        p = Console(home, *args)
        try:
            tree = p.tree()
            p.send("@task original task")
            child = p.start()
            p.answer(p.approval())
            assert received.wait(5)
            second = Console(home, *args, tree)
            second.see("Busy")
            second.done(1)
            p.child.kill()
            p.done(-9)
            dispose.set()
            p = Console(home, *args, tree)
            assert tree == p.tree()
            p.send("/agent-status " + child)
            p.see('"state": "review"')
            p.see('"pending_effect": true', "/agent-resume " + child + " 1 confirm")
            p.see("DeliveryUnknown")
            decision = "/agent-resolve " + child + " unknown confirm"
            # Fail the report after the old transcript has been retired.
            # Its cursor, phase, review state and meter must all roll back.
            with sqlite3.connect(private / "agent.sqlite") as conn:
                snap = conn.execute("SELECT seq,phase FROM sessions WHERE id=?", (child,)).fetchone()
                assert snap[1] == "dispatch"
                conn.execute("""CREATE TRIGGER interrupt BEFORE UPDATE OF result ON agent_nodes
                    BEGIN SELECT RAISE(ABORT,'fixture'); END""")
                conn.commit()
                p.send(decision)
                p.see("Child control RequestConflict")
                assert conn.execute("SELECT seq,phase FROM sessions WHERE id=?", (child,)).fetchone() == snap
                assert conn.execute("SELECT state FROM agent_nodes WHERE id=?", (child,)).fetchone() == ("review",)
                conn.execute("DROP TRIGGER interrupt")
            conn.close()
            p.send(decision)
            p.send("/agent-result " + child)
            p.see('"outcome": "partial"')
            p.see('"uncertain": 40', "exit")
            p.done()

            def session(*actions):
                return subprocess.check_output([BINARY, "sessions", private, *actions],
                                               env={"HOME": home}, cwd=home, timeout=5)

            summary, = json.loads(session("list"))
            assert seen == [1]
            assert summary["phase"] == "idle", summary["phase"]
            assert b"original task" in session("export", child)
            session("delete", child, "confirm")
            assert not json.loads(session("list"))
            print("Competing owner, interrupted upload, one charge hold, no replay, export and retirement passed")
        finally:
            if p.child.poll() is None:
                p.child.kill()
                p.child.wait()
            dispose.set()
            peer.shutdown()
            thread.join()


if __name__ == "__main__":
    run()
