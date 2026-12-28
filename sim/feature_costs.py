"""Build the Linux feature ladder into an isolated, local measurement directory."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
from package_review import OUT, ROOT, SCOPE, digest, require, source_hash, version
from release_costs import finish, launch, observe

TRIALS = ROOT / "target/feature-trials"
FLOW = ROOT / "target/p10-variants"
STEPS = ["network", "jobs", "media", "mcp", "workflow", "packages", "agents", "rhai",
         "acp-client", "acp-agent", "agent-mcp"]


def save(src, dest):
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        trial = Path(tmp) / "antigem"
        shutil.copyfile(src, trial)
        trial.chmod(0o700)
        os.replace(trial, dest)


def build(features, env, name):
    path = TRIALS / name / "antigem"
    print("Measuring", name, features, flush=True)
    subprocess.run(["cargo", "build", "--release", "--locked", "--offline", "-p", "antigem-cli",
                    "--no-default-features", "--features", ",".join(features)], check=True,
                   env=dict(os.environ, CARGO_TARGET_DIR=str(TRIALS), **env), cwd=ROOT)
    save(TRIALS / "release/antigem", path)
    version(path, sorted(features))
    return path


def main():
    packages = json.loads((OUT / "packages.json").read_bytes())
    source = source_hash()
    require(source == packages["sourceSha256"], "inspect the same source first")
    targets = {}
    for n in range(len(STEPS) + 1):
        options = STEPS[:n]
        candidate = next((key for key, value in SCOPE["variants"].items() if value == sorted(options)), None)
        key = "lean" if not n else STEPS[n - 1]
        if candidate:
            path = OUT / candidate / "antigem"
            require(packages["variants"][candidate]["sha256"] == digest(path), "missing reference")
        else:
            path = build(options, {}, key)
        targets[key] = path
    # Keep a separate interpreter build without packages or coordinator to
    # match the B06 workload. The normal profile uses opt-level 3, thin LTO.
    targets["workflow-rhai"] = build(STEPS[:5] + ["rhai"], {}, "workflow-rhai")
    for option, dest in [("mcp", "native"), ("workflow", "structured"), ("workflow-rhai", "rhai")]:
        save(targets[option], FLOW / dest)
    for name, profile in [("network-size", dict(CARGO_PROFILE_RELEASE_OPT_LEVEL="s")),
                          ("network-no-lto", dict(CARGO_PROFILE_RELEASE_LTO="off"))]:
        targets[name] = build(["network"], profile, name)
    results = {}
    for name, path in targets.items():
        results[name] = dict(bytes=path.stat().st_size, sha256=digest(path),
                             features=json.loads(subprocess.check_output([path, "-V"], env={}))["features"],
                             launch=[])
    # Vary the first binary while keeping the synthetic replay identical.
    with tempfile.TemporaryDirectory() as home:
        order = list(targets)
        for i in range(5):
            for key in order[i:] + order[:i]:
                proc, ready = launch(targets[key], home)
                with proc:
                    stats = observe(proc)
                    finish(proc)
                results[key]["launch"].append(dict(readyUs=ready, **stats))
    require(source_hash() == source, "measurement inputs changed")
    (OUT / "features.json").write_text(json.dumps(dict(sourceSha256=source, variants=results), indent=2) + "\n")
    for key, row in results.items():
        print(key, row["bytes"], sorted(r["readyUs"] for r in row["launch"]))


if __name__ == "__main__":
    main()
