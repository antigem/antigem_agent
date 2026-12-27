"""Bounded, reproducible malformed-input probes against the release CLI."""
import json
from pathlib import Path
import random
import subprocess
import tempfile

BINARY = Path("target/release/antigem").absolute()
PROFILES = json.loads(Path("sim/cases/dialects.json").read_bytes())
BASE = json.loads(Path("examples/blank.json").read_bytes())


def encoding(fixture, streaming):
    if not streaming:
        return json.dumps(fixture["reply"], ensure_ascii=False).encode()
    data = ""
    for event in fixture["events"]:
        text = event if isinstance(event, str) else json.dumps(event, ensure_ascii=False)
        data += "data: " + text + "\n\n"
    return data.encode()


def main():
    total = 0
    rng = random.Random(37)
    with tempfile.TemporaryDirectory() as home:
        path = Path(home, "profile.json")
        for f in PROFILES:
            for stream in (False, True):
                if stream and "events" not in f:
                    continue
                route = {"dialect": f["dialect"]}
                if route["dialect"] == "custom":
                    route["custom"] = {"model_key": "engine", "messages_key": "turns",
                                       "done_pointer": "/result/done", "text_pointer": "/result/answer",
                                       "input_pointer": "/in", "output_pointer": "/out"}
                if route["dialect"] == "embeddings":
                    route["operation"] = "embed"
                profile = dict(BASE, model="manual", route=route, stream=stream,
                               endpoint="https://sample.invalid/{model}")
                path.write_text(json.dumps(profile))

                def decode(data):
                    return subprocess.run([BINARY, "decode", path], cwd=home, env={"HOME": home},
                                          input=data, capture_output=True, timeout=5)
                raw = encoding(f, stream)
                good = decode(raw)
                assert good.returncode == 0 and b'"done"' in good.stdout
                probes = [raw[:n] for n in sorted({0, 1, len(raw) // 2, len(raw) - 1})]
                probes.extend([b"\xff" + raw, b"[" * 200 + b"]" * 200,
                               b'{"error":{"code":"invalid_api_key","message":"synthetic-hidden"}}',
                               b'{"a":1,"a":2}'])
                for data in probes:
                    r = decode(data)
                    assert r.returncode == 1 and b'"done"' not in r.stdout, (f["dialect"], stream, len(data))
                    assert b"synthetic-hidden" not in r.stderr + r.stdout
                    total += 1
                for _ in range(20):
                    data = bytearray(raw)
                    data[rng.randrange(len(raw))] = rng.choice([0, 34, 92, 255, 123, 91])
                    r = decode(data)
                    assert r.returncode in (0, 1) and b"panicked" not in r.stderr
                    if r.returncode:
                        assert b'"done"' not in r.stdout
                    total += 1
    print(total, "malformed and mutated fixture probes completed, seed 37")


if __name__ == "__main__":
    main()
