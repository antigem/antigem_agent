"""Separate operator processes exercise an interrupted handoff. No peer I/O."""
import json
from pathlib import Path
import subprocess
import tempfile

BINARY = Path("target/debug/antigem").absolute()


def run(home):
    def invoke(*args, data=None, error=None):
        p = subprocess.run([BINARY, "thread", home, *args], env={}, cwd=home,
                           input=json.dumps(data).encode(), capture_output=True, timeout=15)
        assert b"fixture-secret-777" not in p.stdout + p.stderr
        if error:
            assert p.returncode and error in p.stderr.decode(), (args, p.stderr)
            return None
        assert p.returncode == 0, (args, p.stderr)
        return json.loads(p.stdout) if p.stdout else None

    def session(name):
        binding = dict(threadId="source-" + name, sessionId=name, host="local", workspace="here",
                       profile="stable", provider=name, account=name, ownerGeneration=1)
        assert invoke("session", data=binding) == binding
        return dict(local=binding, runtime="rust", instance=name, native_id=name, generation=1, model="basic")

    def send(number, target, evidence):
        limits = dict(window=8192, history=4096, instructions=50, tools=35, attachments=0, overhead=12,
                      response=1024, margin=100)
        offer = dict(target=target, authorized=True, quiescent=True, evidence=evidence, limits=limits,
                     allow_model_change=False, profile_revision=1, tools_revision=1)
        key = "move-" + str(number)
        plan = dict(nonce=key, revision=number, offer=offer, policy="full", after=0,
                    request="question " + str(number))
        invoke("chat", "preview", data=dict(plan, request="password: fixture-secret-777"), error="Denied")
        review = invoke("chat", "preview", data=plan)
        stamp = review["stamp"]
        assert invoke("chat", "preview", data=plan) == review
        invoke("chat", "dispatch", "stale", data=plan, error="Denied")
        packet = invoke("chat", "dispatch", stamp, data=plan)
        assert packet["preview"] == review
        assert invoke("chat", "status")["pending"] == key
        invoke("chat", "dispatch", stamp, data=plan, error="DeliveryUnknown")
        invoke("chat", "unlink", str(number), "confirm", error="Busy")
        proof = dict(nonce=key, stamp=stamp, target=target, proof=key,
                     outcome=dict(delivered=dict(reply="approved reply", share=True, partial=False)))
        receipt = invoke("chat", "observe", data=proof)
        assert invoke("chat", "observe", data=proof) == receipt
        assert receipt["current"]["native"] == target and receipt["tip"] == number
        return json.loads(invoke("chat", "audit", key)["text"])

    a, b = session("one"), session("two")
    assert invoke("create", "chat", data=a)["revision"] == 1
    assert not send(1, a, dict(live=dict(through=0)))["history"]
    assert send(2, b, "empty")["history"][0]["parts"][1]["text"] == "approved reply"
    assert [item["turn"] for item in send(3, a, dict(resumed=dict(through=1)))["history"]] == [2]
    for i in range(4, 10):
        assert not send(i, a, dict(live=dict(through=i - 1)))["history"]
    assert len(invoke("chat", "turns", "0")) == len(invoke("chat", "moves", "0")) == 9
    assert invoke("chat", "audit", "move-1")["text"] is None
    assert invoke("chat", "purge", "confirm") == 8
    assert invoke("chat", "audit", "move-9")["text"] is None
    invoke("chat", "unlink", "10", "confirm")
    assert not invoke("list")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as home:
        run(Path(home))
    print("Private thread CLI, receipt recovery, retention and unlink passed offline")
