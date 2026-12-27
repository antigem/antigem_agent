"""Offline CLI checks for catalog trust, rollback and pinning."""
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile

BINARY = Path("target/release/antigem").absolute()
SHARD = json.loads(Path("providers/catalog/anthropic.json").read_bytes())


def main():
    with tempfile.TemporaryDirectory() as tmp:
        state = Path(tmp, "private")
        state.mkdir(mode=0o700)
        source = Path(tmp, "catalog.json")
        profile = Path(tmp, "pinned.json")
        env = {"HOME": tmp}

        def cli(*args, ok=True, data=b""):
            result = subprocess.run([BINARY, *args], input=data, env=env, cwd=tmp,
                                    capture_output=True, timeout=5)
            assert result.returncode == int(not ok)
            return json.loads(result.stdout) if result.stdout else None

        def package(n, **updates):
            raw = json.dumps(dict(schema=1, revision=n, source="fixture", license="fixture",
                                  shards=[dict(SHARD, **updates)])).encode()
            source.write_bytes(raw)
            return hashlib.sha256(raw).hexdigest()

        first = package(1)
        review = cli("catalog", "inspect", state, source)
        assert review["from"] == 0 and review["digest"] == first
        cli("catalog", "install", state, source, "untrusted", "0", ok=False)
        cli("catalog", "install", state, source, first, "0")
        pinned = cli("catalog", "profile", state, "fixture", "anthropic", SHARD["models"][0]["id"], "messages")
        profile.write_text(json.dumps(pinned))
        before = cli("preview", profile, data=b"synthetic")
        assert before["headers"]["x-api-key"] == "[host credential]"
        second = package(2, endpoint="https://new.example.invalid/messages")
        assert cli("catalog", "inspect", state, source)["changed_routes"] == ["anthropic"]
        cli("catalog", "install", state, source, second, "0", ok=False)
        cli("catalog", "install", state, source, second, "1")
        assert cli("preview", profile, data=b"synthetic") == before
        bad = package(3, endpoint="http://untrusted.invalid/messages")
        cli("catalog", "install", state, source, bad, "2", ok=False)
        assert cli("catalog", "rollback", state, "fixture", "2") == 1
        assert cli("catalog", "models", state, "fixture", "anthropic") == SHARD
        assert cli("profile-export", profile)["route"]["preview_only"]
        assert cli("profile-export", profile)["credential"] is None
        for name in ["openai-chatgpt", "openai-codex"]:
            entry = cli("catalog", "info", name)
            assert entry["opt_in"] and not entry["live_verified"]
        print("Catalog trust, endpoint diff, rollback, pinning and disabled export passed")


if __name__ == "__main__":
    main()
