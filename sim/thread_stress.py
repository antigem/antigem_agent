"""Concurrent one-use dispatch and independent gap oracle for four synthetic identities."""
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
from random import Random
import subprocess
import tempfile
from threading import Barrier

BINARY = Path("target/debug/antigem").absolute()


def exercise(home, seed):
    def call(*args, data=None, race=False):
        p = subprocess.run([BINARY, "thread", home, *args], env={}, cwd=home,
                           input=json.dumps(data).encode(), capture_output=True, timeout=15)
        if race and p.returncode:
            assert b"DeliveryUnknown" in p.stderr or b"Busy" in p.stderr
            assert p.stdout == b""
            return None
        assert p.returncode == 0, (args, p.stderr)
        return json.loads(p.stdout)

    def mirror(n):
        key = f"agent-{n}"
        binding = dict(threadId=key, sessionId=key, host="local", workspace="project",
                       profile=key, provider=key, account=key, ownerGeneration=1)
        call("session", data=binding)
        return dict(local=binding, runtime="rust", instance=key, native_id=key, generation=1, model="one")

    rng = Random(seed)
    peers = [mirror(i) for i in range(4)]
    status = call("create", "visible", data=peers[0])
    cursor, seen, floor = {0: 0}, [set() for _ in peers], [0] * len(peers)
    serial = [0] * len(peers)
    visible, private = set(), set()
    limit = dict(window=100000, history=64000, instructions=100, tools=20, attachments=0,
                 overhead=10, response=100, margin=10)
    barrier = Barrier(2)
    delivered = rejected = declined = 0
    with ThreadPoolExecutor(max_workers=2) as clients:
        for step in range(64):
            target = step if step < 4 else rng.randrange(4)
            native = peers[target]
            key = f"request-{step}"
            evidence = "empty" if target not in cursor else {"resumed": {"through": cursor[target]}}
            eligible = {n for n in visible.difference(seen[target]) if n > floor[target]}
            mode = rng.randrange(3)
            selection = sorted(eligible)
            policy = "full"
            if target == 3 and target not in cursor:
                policy, selection = "fresh", []
            elif mode == 1 and eligible:
                selection = sorted(rng.sample(selection, rng.randint(1, len(selection))))
                policy = {"selected": {"turns": selection}}
            elif mode == 2:
                policy, selection = {"summary": {"note": "reviewed synopsis"}}, []
            offer = dict(target=native, authorized=True, quiescent=True, evidence=evidence, limits=limit,
                         allow_model_change=False, profile_revision=1, tools_revision=1)
            plan = dict(nonce=key, revision=status["revision"], offer=offer,
                        policy=policy, after=0, request=f"turn {step}")
            review = call("visible", "preview", data=plan)
            assert review["manifest"]["included"] == selection
            packet = json.loads(review["text"])
            assert packet["request"] == plan["request"]
            assert [item["turn"] for item in packet["history"]] == selection
            assert not set(selection).intersection(private)
            if step >= 4 and step % 13 == 0:
                status = call("visible", "decline", key)
                declined += 1
                continue

            def dispatch():
                barrier.wait(timeout=20)
                return call("visible", "dispatch", review["stamp"], data=plan, race=True)

            a, b = clients.submit(dispatch), clients.submit(dispatch)
            winners = [value for value in (a.result(), b.result()) if value is not None]
            assert winners == [dict(preview=review)]
            before = call("visible", "status")
            assert before["current"] == status["current"] and before["tip"] == status["tip"]
            serial[target] += 1
            partial = step % 11 == 0
            share = step % 7 != 0
            if step >= 4 and step % 5 == 0:
                outcome = "quota_rejected"
                rejected += 1
            else:
                outcome = dict(delivered=dict(reply=f"answer {step}", share=share, partial=partial))
                delivered += 1
                if policy == "fresh":
                    floor[target] = delivered - 1
                cursor[target] = delivered
                seen[target].update(selection + [delivered])
                (visible if share and not partial else private).add(delivered)
            result = dict(nonce=key, stamp=review["stamp"], target=native,
                          proof=f"receipt-{serial[target]}", outcome=outcome)
            status = call("visible", "observe", data=result)
            assert status["tip"] == delivered and status["pending"] is None
            assert status["current"]["native"] == (native if isinstance(outcome, dict)
                                                    else before["current"]["native"])
    routes = call("visible", "routes")
    for route in routes:
        index = peers.index(route["native"])
        assert (route["cursor"], route["boundary"]) == (cursor[index], floor[index])
    assert len(routes) == 4
    print(f"seed {seed} — {delivered + rejected} races, {delivered} delivered, "
          f"{rejected} confirmed rejections, {declined} declines, no duplicates")


if __name__ == "__main__":
    for seed in (1, 37, 7919):
        with tempfile.TemporaryDirectory() as home:
            exercise(Path(home), seed)
