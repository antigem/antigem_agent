"""Run the published offline example, including rollback, pinning and removal."""
import json
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory

BINARY = Path("target/release/antigem").resolve()
SKILL = "demo/project-review/skill:review"
KEYS = ["skill:review", "hook:confirm-edits"]
REFERENCE = "references/checklist.md"


def run():
    with TemporaryDirectory() as home:
        source = Path(home, "package")
        state = Path(home, "private")
        state.mkdir(mode=0o700)
        shutil.copytree("examples/demo-package", source)

        def cli(*args, data=None, deny=False, profile="coding"):
            reply = subprocess.run(
                [BINARY, "packages", state, profile, *args], cwd=home,
                env={"HOME": home}, timeout=10, capture_output=True,
                input=b"" if data is None else json.dumps(data).encode(),
            )
            if deny:
                assert reply.returncode != 0 and not reply.stdout, args
                return
            assert reply.returncode == 0, (args, reply.stderr)
            return json.loads(reply.stdout)

        first = cli("inspect", "demo", "./package")["review"]["digest"]
        cli("install", "demo", first, "0", data=KEYS)
        cli("enable", "demo", first, KEYS[0], "1",
            data={"permission": "text", "references": [REFERENCE]})
        assert "under review" in cli("load", SKILL)
        assert "recovery" in cli("load", SKILL, REFERENCE)
        cli("load", SKILL, profile="different", deny=True)
        cli("load", SKILL, "references/../SKILL.md", deny=True)
        cli("enable", "demo", first, KEYS[1], "2", data={"permission": "hook"})
        assert set(cli("show", "demo")["selected"]) == set(KEYS)
        cli("pin", "demo", first, "3")
        path = source / "skills/review/SKILL.md"
        path.write_text(path.read_text() + "Example update.\n")
        second = cli("inspect", "demo", "./package")["review"]["digest"]
        assert second != first
        assert cli("diff", "demo", second)["diff"]["modified"][0]["id"] == KEYS[0]
        cli("update", "demo", second, "4", data=KEYS, deny=True)
        cli("unpin", "demo", first, "4")
        cli("update", "demo", second, "5", data=KEYS)
        cli("load", SKILL, deny=True)
        shutil.rmtree(source)
        cli("rollback", "demo", "6")
        cli("load", SKILL, deny=True)
        cli("enable", "demo", first, KEYS[0], "7", data={"permission": "text"})
        assert "Example update." not in cli("load", SKILL)
        cli("load", SKILL, REFERENCE, deny=True)
        cli("quarantine", "demo", second, "8")
        cli("update", "demo", second, "9", data=KEYS, deny=True)
        cli("remove", "demo", first, "9", deny=True)
        cli("remove", "demo", first, "9", "confirm")
        assert not cli("list")["packages"]
        cli("delete-user-data", "demo", "confirm")
    print("Published package example, pin, rollback without source, quarantine and deletion passed")


if __name__ == "__main__":
    run()
