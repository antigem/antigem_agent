"""Inspect locally built Linux CLI candidates. Never publish, install or upload."""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]
SCOPE = json.loads((ROOT / "sim/release-scope.json").read_bytes())
OUT = ROOT / "target/inspection"
LOCK = ROOT / "Cargo.lock"


def require(test, detail):
    if not test:
        raise ValueError(detail)


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def source_hash():
    # This list intentionally mirrors sim/build.rs through an independent reader.
    roots = [".cargo/config.toml", "Cargo.toml", "Cargo.lock", "LICENSE",
             "research/models-dev-LICENSE.txt", "research/providers.md",
             "acp", "agent-mcp", "agents", "cli", "contract", "embedded", "engine",
             "flow", "mcp", "media", "native", "packages", "providers", "store", "sim", "examples"]
    suffixes = {".rs", ".sql", ".toml", ".lock", ".json", ".tsv", ".sse", ".py", ".sh",
                ".txt", ".md", ".yaml", ".yml", ".rhai"}
    paths = []
    for name in roots:
        item = ROOT / name
        if item.is_file():
            paths.append(name)
        else:
            for p in item.rglob("*"):
                relative = p.relative_to(ROOT)
                if not {"target", "__pycache__", ".git"}.intersection(relative.parts):
                    if p.is_file() and p.suffix in suffixes:
                        paths.append(relative.as_posix())
    sha = hashlib.sha256()
    for name in sorted(paths):
        sha.update(name.encode() + b"\0" + bytes.fromhex(digest(ROOT / name)))
    return sha.hexdigest()


def output(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True)


def cargo(*args):
    return output("cargo", *args, "--offline", "--locked")


def notices(pkg):
    root = Path(pkg["manifest_path"]).parent
    paths = [p for p in root.iterdir() if p.is_file() and
             re.search(r"license|licence|notice|copying|copyright", p.name, re.IGNORECASE)]
    # The JPEG encoder's IJG acknowledgement and SIMD notice are inline.
    if pkg["name"] == "jpeg-encoder":
        paths += [root / "src/fdct.rs", root / "src/avx2/fdct.rs"]
    if pkg["name"] == "libsqlite3-sys":
        paths += [root / "sqlite3/sqlite3.c"]
    return {p.relative_to(root).as_posix(): digest(p) for p in sorted(paths)}


def version(binary, features):
    result = json.loads(subprocess.check_output([binary, "--version"], cwd=OUT, env={}))
    require(result["features"] == features and result["os"] == "linux" and result["arch"] == "x86_64",
            "unexpected compiled features or platform")
    require(result["schema"] == SCOPE["schema"] and result["contract"] == SCOPE["contract"]
            and result["catalog"] == SCOPE["catalog"] and result["license"] == "GPL-3.0-or-later"
            and SCOPE["review"] == "standalone-cli-" + result["version"], "unreviewed version")
    for field, feature in [("linuxWorkspace", "network"), ("acpAgent", "acp-agent"),
                           ("acpClient", "acp-client"), ("agentMcp", "agent-mcp")]:
        require(result[field] == (feature in features), "effective feature mismatch")
    return result


def inspect(name, flags, packages):
    print("Building", name, flush=True)
    data = cargo("build", "--release", "-p", "antigem-cli", *flags,
                 "--message-format=json-render-diagnostics")
    rows = [json.loads(line) for line in data.splitlines()]
    artifacts = [r for r in rows if r["reason"] == "compiler-artifact"]
    used = {r["package_id"] for r in artifacts}
    project = sorted({packages[key]["name"] for key in used if not packages[key]["source"]})
    foreign = sorted(key for key in used if packages[key]["source"])
    require("antigem-sim" not in project and "antigem-embedded" not in project, "ineligible CLI crate")
    require(not any(packages[key]["name"].startswith("agent-client-protocol") for key in foreign),
            "independent SDK leaked into CLI")
    binary, = [Path(row["executable"]) for row in artifacts if row["executable"] and
               row["target"]["name"] == "antigem" and row["target"]["kind"] == ["bin"]]
    require(binary == ROOT / "target/release/antigem", "unexpected output path")
    raw = binary.read_bytes()
    require(raw.startswith(b"\x7fELF") and not any(marker in raw for marker in
            (b"--budget-case", b"--host-exit", b"--acp-fixture", b"--embedded-exit", b"synthetic-owner")),
            "unexpected simulator marker or format")
    shared = sorted(re.findall(r"\(NEEDED\).*?\[(.+?)\]", output("readelf", "-d", binary)))
    versions = re.findall(r"Name: GLIBC_([0-9.]+)", output("readelf", "--version-info", binary))
    require(shared and versions, "missing linkage metadata")
    highest = max(versions, key=lambda v: tuple(map(int, v.split("."))))
    destination = OUT / name
    destination.mkdir(exist_ok=True)
    # Replace only the generated inspection copy, never a running installation.
    with tempfile.TemporaryDirectory(dir=destination) as temp:
        staged = Path(temp) / "antigem"
        shutil.copyfile(binary, staged)
        staged.chmod(0o700)
        info = version(staged, SCOPE["variants"][name])
        recorded = digest(staged)
        require(recorded == digest(binary), "candidate changed while inspecting")
        os.replace(staged, destination / "antigem")
    return dict(binaryBytes=len(raw), sha256=recorded, version=info, localCrates=project,
                registryPackages=len(foreign), needed=shared, highestGlibc=highest), foreign


def review():
    source = source_hash()
    require(output("rustc", "-vV").split("host: ")[1].splitlines()[0] == SCOPE["target"],
            "use the reviewed Linux target")
    OUT.mkdir(mode=0o700, parents=True, exist_ok=True)
    packages = {p["id"]: p for p in json.loads(cargo("metadata", "--format-version=1",
                                                       "--all-features"))["packages"]}
    locked = {(p["name"], p["version"]): p["checksum"] for p in tomllib.loads(LOCK.read_text())["package"]
              if "checksum" in p}
    variants, used = {}, {}
    for name, flags in (("lean", ["--no-default-features"]), ("full", ["--all-features"]), ("default", [])):
        variants[name], keys = inspect(name, flags, packages)
        for key in keys:
            used.setdefault(key, []).append(name)
    inventory = []
    for key, builds in used.items():
        p = packages[key]
        require(p.get("license"), "dependency without SPDX metadata")
        inventory.append(dict(name=p["name"], version=p["version"], license=p["license"],
                              checksum=locked[p["name"], p["version"]], noticeFiles=notices(p),
                              builds=sorted(builds)))
    inventory.sort(key=lambda r: (r["name"], r["version"]))
    licenses = Path(output("rustc", "--print", "sysroot").strip()) / "share/doc/rust"
    require(source == source_hash(), "source changed during candidate build")
    report = dict(sourceSha256=source, scope=SCOPE["review"], rustc=output("rustc", "-V").strip(), target=SCOPE["target"],
                  packageLock=digest(LOCK), sdkLock=digest(ROOT / "sim/acp-compat/Cargo.lock"),
                  projectLicense=digest(ROOT / "LICENSE"), catalogNotice=digest(ROOT / "research/models-dev-LICENSE.txt"),
                  standardLibraryNotice=(digest(licenses / "COPYRIGHT-library.html")
                                         if (licenses / "COPYRIGHT-library.html").is_file() else None),
                  variants=variants, dependencies=inventory,
                  status="local inspection only", publicationAuthorized=False)
    (OUT / "packages.json").write_text(json.dumps(report, indent=2) + "\n")
    print("Checked", len(inventory), "registry package versions across three local builds")


if __name__ == "__main__":
    review()
