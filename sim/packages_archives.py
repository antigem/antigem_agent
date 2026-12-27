"""Bounded release importer checks using locally generated archives."""
import gzip
import io
import json
from pathlib import Path
import random
import subprocess
import tarfile
import tempfile
import zipfile

BINARY = Path("target/release/antigem").resolve()
BODY = Path("examples/demo-package/skills/review/SKILL.md").read_bytes()


def archives():
    raw = io.BytesIO()
    with zipfile.ZipFile(raw, "w", zipfile.ZIP_DEFLATED) as out:
        out.writestr(zipfile.ZipInfo("SKILL.md", (2026, 1, 1, 0, 0, 0)), BODY,
                     compress_type=zipfile.ZIP_DEFLATED)
    yield raw.getvalue()
    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode="w") as out:
        info = tarfile.TarInfo("SKILL.md")
        info.size = len(BODY)
        out.addfile(info, io.BytesIO(BODY))
    yield raw.getvalue()
    yield gzip.compress(raw.getvalue(), mtime=0)


def run():
    rng = random.Random(37)
    count = 0
    with tempfile.TemporaryDirectory() as home:
        state = Path(home, "private")
        state.mkdir(mode=0o700)
        path = Path(home, "input")
        cmd = [BINARY, "packages", state, "coding"]

        def inspect(data):
            path.write_bytes(data)
            result = subprocess.run(
                [*cmd, "inspect", "demo", "./input"], cwd=home, env={"HOME": home},
                timeout=5, capture_output=True, stdin=subprocess.DEVNULL,
            )
            assert result.returncode in (0, 1) and b"panicked" not in result.stderr
            if result.returncode == 0:
                preview = json.loads(result.stdout)
                assert preview["review"]["expected_generation"] == 0
                return True
            assert not result.stdout
            return False

        for raw in archives():
            assert inspect(raw)
            for length in (0, 1, 2, 4, 8, 16, 32, 64):
                assert not inspect(raw[:length]), length
                count += 1
            for _ in range(60):
                data = bytearray(raw)
                for _ in range(rng.randint(1, 4)):
                    data[rng.randrange(min(1024, len(data)))] ^= 1 << rng.randrange(8)
                inspect(data)
                count += 1
        overview = json.loads(subprocess.check_output(
            [*cmd, "list"], cwd=home, env={"HOME": home}, timeout=5,
        ))
        assert overview["generation"] == 0 and not overview["packages"]
        assert set(Path(home).iterdir()) == {state, path}
    print(count, "mutated or truncated package archives, no activation, seed 37")


if __name__ == "__main__":
    run()
