"""Cross-version recovery check using only a disposable schema-9 store."""
import hashlib
import json
from pathlib import Path
import shutil
import sqlite3
import subprocess
from tempfile import TemporaryDirectory

if not __debug__:
    raise RuntimeError("Run the rollback check with Python assertions enabled")

PREVIOUS = Path("target/rollback/build/debug/antigem").resolve()
CURRENT = Path("target/release/antigem").resolve()


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def invoke(binary, root, *args, rejected=False):
    proc = subprocess.run([binary, "sessions", root, *args], cwd=root.parent, env={},
                          capture_output=True, timeout=20)
    if rejected:
        assert proc.returncode and b"IncompatibleVersion" in proc.stderr and not proc.stdout
    else:
        assert not proc.returncode, proc.stderr
    return proc.stdout


def schema(path):
    db = sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)
    try:
        assert db.execute("PRAGMA quick_check").fetchone() == ("ok",)
        return db.execute("PRAGMA user_version").fetchone()[0]
    finally:
        db.close()


def run(work):
    active, backup, restored = (work / name for name in ("isolated", "backup", "restored"))
    active.mkdir(mode=0o700)
    assert json.loads(invoke(PREVIOUS, active, "list")) == []
    path = active / "agent.sqlite"
    assert schema(path) == 9
    key = "example"
    binding = dict(threadId="chat", sessionId=key, host="desktop", account="fixture",
                   workspace="private", provider="example", profile="one", ownerGeneration=1)
    question = "Can this history be read?"
    db = sqlite3.connect(path)
    with db:
        db.execute("INSERT INTO sessions(id,actor,binding,generation) VALUES(?,?,?,1)",
                   (key, "operator", json.dumps(binding).encode()))
        for pos, (role, text) in enumerate([("user", question), ("assistant", "Yes 🌱"),
                                             ("tool", "exclude-this-activity")], 1):
            db.execute("INSERT INTO messages(session,position,role,preview,bytes) VALUES(?,?,?,?,?)",
                       (key, pos, role, text, len(text.encode())))
    db.close()
    original = invoke(PREVIOUS, active, "history", key)
    assert json.loads(original)["messages"][0]["preview"] == question
    # The implementation and every SQLite writer have exited here.
    shutil.copytree(active, backup)
    assert schema(backup / "agent.sqlite") == 9
    assert invoke(CURRENT, active, "history", key) == original
    assert schema(path) == 12
    prior = sha(path)
    invoke(PREVIOUS, active, "inspect", key, rejected=True)
    assert sha(path) == prior and schema(path) == 12
    text = invoke(CURRENT, active, "transcript", key).decode()
    assert question in text and "Yes 🌱" in text and "exclude-this-activity" not in text
    assert text.endswith("End of history | 3 entries\n")
    journal = list(map(json.loads, invoke(CURRENT, active, "export", key).splitlines()))
    assert len(journal) == 4 and journal[0]["binding"] == binding
    shutil.copytree(backup, restored)
    assert invoke(PREVIOUS, restored, "history", key) == original
    assert schema(restored / "agent.sqlite") == 9 and schema(path) == 12
    return dict(previousRevision="d6d2e34", previousBinary=sha(PREVIOUS), candidateBinary=sha(CURRENT),
                previousSchema=9, currentSchema=12, oldWriterRefused=True, unchangedOnRefusal=True,
                readableEntries=3, backupRestoredSeparately=True)


if __name__ == "__main__":
    with TemporaryDirectory() as home:
        result = run(Path(home))
    dest = Path("target/sim/rollback.json")
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_text(json.dumps(result, indent=2) + "\n")
    print("Isolated v9 backup, upgrade, incompatible writer refusal, transcript and restore passed offline")
