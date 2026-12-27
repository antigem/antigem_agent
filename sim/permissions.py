"""Read-only CLI policy dry runs. These make no process requests to the executor."""
from pathlib import Path
import subprocess
import tempfile
import json


def main():
    binary = Path("target/release/antigem").absolute()
    with tempfile.TemporaryDirectory() as temp:
        policy = Path(temp, "policy.json")
        policy.write_bytes(Path("examples/policy.json").read_bytes())
        policy.chmod(0o600)
        def check(tool, args, accepted):
            body = json.dumps({"name": tool, "id": "review", "arguments": args})
            out = subprocess.run([binary, "policy", "check", policy], input=body.encode(),
                                 cwd=temp, env={}, capture_output=True, timeout=5)
            assert out.returncode == int(not accepted)
            result = json.loads(out.stdout)
            assert result["dispatches"] == 0
            return result
        assert check("read_file", {"path": "src/main.rs"}, True)["audit"][0]["decision"] == "allow"
        assert check("read_file", {"path": "logs/build.txt"}, True)["audit"][0]["decision"] == "ask"
        result = check("search", {"text": "version", "limit": 30}, True)
        assert result["preview"]["original"]["arguments"]["limit"] == 30
        assert result["preview"]["effective"]["arguments"]["limit"] == 5
        assert check("apply_patch", {"path": "generated/a"}, False)["preview"] is None
        for path in ["scratch/restricted/path", "private/account.txt", ".env", "/root", "../outside"]:
            assert check("read_file", {"path": path}, False)["audit"][0]["decision"] == "deny"
        assert check("shell", {"command": "echo ignored"}, False)["preview"] is None
        policy.chmod(0o644)
        rejected = subprocess.run([binary, "policy", "check", policy], cwd=temp, env={}, input=b"{}",
                                  capture_output=True, timeout=5)
        assert rejected.returncode == 1 and not rejected.stdout
    print("10 policy previews, no dispatches and private-mode enforcement passed")


if __name__ == "__main__":
    main()
