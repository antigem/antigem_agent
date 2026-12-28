"""Local operator recovery with a synthetic registration. No peer or listener."""
import json
from pathlib import Path
import subprocess
import tempfile

BINARY = Path("target/debug/antigem").absolute()


def run(home):
    def invoke(*args, data=None, error=None):
        p = subprocess.run([BINARY, *args], env={}, cwd=home, input=json.dumps(data).encode(),
                           capture_output=True, timeout=15)
        if error:
            assert p.returncode and error.encode() in p.stderr, (args, p.stderr)
            return
        assert p.returncode == 0, (args, p.stderr)
        return json.loads(p.stdout) if p.stdout else None

    rules = invoke("hosts", "matrix")
    assert len(rules) == 18
    for row in rules:
        assert ("camera" in row["possible"]) == (row["root"] == "document")
    host = "server"
    binding = dict(threadId="one", sessionId="session", host=host, workspace="registered",
                   profile="fixed", provider="fixture", account="account", ownerGeneration=1)
    invoke("thread", home, "session", data=binding)
    spec = dict(platform="headless_linux", root="server", execution=host, storage=host,
                credentials=host, consent=host, resource="resource-id", revision=1,
                profile_revision=1, enabled=["send", "history", "save", "cancel", "inspect"])

    def control(*args, data=spec, error=None):
        return invoke("hosts", home, "session", *args, data=data, error=error)

    assert control("check") == {"valid": True, "connected": False}
    control("status", error="Unavailable")
    control("register", data=dict(spec, credentials="phone"), error="WrongBinding")
    control("register", data=dict(spec, enabled=["camera"]), error="Unsupported")
    assert control("register")["target"]["owner"] == binding
    assert "save" not in control("disable", "save")["enabled"]
    assert "save" not in control("status")["enabled"]
    control("enable", "camera", error="Unsupported")
    changed = dict(spec, profile_revision=2)
    control("register", data=changed, error="RevisionConflict")
    changed["revision"] = 2
    control("status", data=changed, error="RevisionConflict")
    assert "save" not in control("register", data=changed)["enabled"]
    control("register", error="RevisionConflict")
    assert "save" in control("enable", "save", data=changed)["enabled"]
    assert not control("status", data=changed)["connected"]
    control("resolve", "unknown", "applied", data=changed, error="Unavailable")
    control("retire", "confirm", data=changed)
    control("register", data=changed, error="Denied")
    assert invoke("sessions", home, "inspect", "session")["session"]["binding"] == binding


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as home:
        run(Path(home))
    print("Host bounds, explicit registration, persistent disable and retirement passed offline")
