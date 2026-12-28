"""Cross-check frozen inputs, normal and traced runs and actual Linux binaries.
Only synthetic, content-free measurements enter the review record.
"""
from collections import defaultdict
import hashlib
import json
from pathlib import Path
from statistics import median

from package_review import OUT, ROOT, SCOPE, digest, require, source_hash
from summary import rows

REPORTS = ROOT / "target/sim"


def read(path):
    return json.loads(path.read_bytes())


def catalog():
    cases, tags = [], defaultdict(list)
    files = sorted((ROOT / "sim/cases").glob("p[0-9][0-9].json"))
    require([p.stem.upper() for p in files] == sorted(SCOPE["phases"]), "missing phase")
    for path in files:
        fixtures = read(path)
        phase = path.stem.upper()
        raw = json.dumps(fixtures, sort_keys=True, ensure_ascii=False, separators=(",", ":")).encode()
        require(SCOPE["phases"][phase] == dict(sha256=hashlib.sha256(raw).hexdigest(),
                count=len(fixtures), stress=sum("stress" in c["tags"] for c in fixtures)), "changed inventory")
        for case in fixtures:
            require(case["phase"] == phase and case["revision"] >= 1, "misplaced case")
            for tag in case["tags"]:
                if tag.startswith(("A", "B")):
                    tags[tag].append(case["id"])
        cases.extend(fixtures)
    required = {f"{prefix}{n:02}" for prefix, limit in (("A", 23), ("B", 11)) for n in range(1, limit + 1)}
    require(set(tags) == required and len(cases) == len({c["id"] for c in cases}), "incomplete registry")
    return cases, dict(sorted(tags.items()))


def checked(report, expected, mode, source, seed):
    require(report["sourceSha256"] == source and report["target"] == SCOPE["target"]
            and report["profile"] == "release" and report["mode"] == mode
            and report["baseRevision"] != "unversioned", "review identity mismatch")
    require(report["failed"] == 0 and report["gateError"] is None and report["status"] == "passed offline",
            "failed review")
    results = report["reports"]
    require([r["case"] for r in results] == expected, "case or order mismatch")
    for r in results:
        name = r["case"]["id"]
        obs = r["observed"]
        require(r["status"] == "passed offline" and r["firstMismatch"] is None and r["cleanup"] is True
                and r["seed"] == seed and r["replay"] == f"cargo sim case {name} --seed {seed}"
                and obs["assertions"] and obs["external_attempts"] == 0 and obs["real_spend_micros"] == 0,
                f"invalid evidence for {name}")
    return results


def validate_history(report):
    groups = rows(report)
    result = {}
    for size, group in groups.items():
        peak = max(r["peak"] for r in group)
        tracked = max(r["tracked"] for r in group)
        settled = median(r["settled"] for r in group)
        require(0 < peak < 128 * 1024 and 0 < tracked <= 64 << 20 and 0 < settled <= 64 * 1024,
                "memory bounds")
        result[size] = dict(peakKiB=peak, trackedBytes=tracked, medianSettledKiB=settled,
                            maximumCycleGrowthKiB=max(r["growth"] for r in group),
                            settledKiB=[r["settled"] for r in group])
    first = result[1000]["medianSettledKiB"]
    require(all(r["medianSettledKiB"] - first <= 8192 for r in result.values()), "retention limit")
    return result


def check_packages(packages, costs, rollback):
    require(packages["target"] == SCOPE["target"] and packages["publicationAuthorized"] is False,
            "package target")
    require(packages["packageLock"] == digest(ROOT / "Cargo.lock") and
            packages["sdkLock"] == digest(ROOT / "sim/acp-compat/Cargo.lock") and
            packages["projectLicense"] == digest(ROOT / "LICENSE") and
            packages["catalogNotice"] == digest(ROOT / "research/models-dev-LICENSE.txt"), "notice or lock drift")
    require(set(packages["variants"]) == set(costs) == set(SCOPE["variants"]), "missing build")
    for name, result in packages["variants"].items():
        sample = costs[name]
        version = result["version"]
        require(result["sha256"] == sample["sha256"] == digest(OUT / name / "antigem")
                and version["features"] == SCOPE["variants"][name] and version["schema"] == SCOPE["schema"],
                "package changed")
        require(len(sample["launch"]) == 11 and sample["completedAfterIdle"] is True
                and len(sample["idle"]) == 4 and all(r["threads"] == 1 for r in sample["idle"])
                and all(row["atSeconds"] >= minimum for row, minimum in
                        zip(sample["idle"], (0, 300, 900, 1800))), "incomplete launch or idle measurements")
        startup = [row["readyUs"] for row in sample["launch"]]
        result["measurement"] = dict(readyUs=startup, medianReadyUs=median(startup),
                                     idle=sample["idle"], replayAfterIdle=True)
    require(rollback["candidateBinary"] == packages["variants"]["default"]["sha256"]
            and rollback["currentSchema"] == SCOPE["schema"] and rollback["previousSchema"] == 9
            and all(rollback[k] is True for k in ("oldWriterRefused", "unchangedOnRefusal", "backupRestoredSeparately")),
            "incomplete rollback")


def notices(packages):
    lines = ["# Linux dependency inventory", "",
             "Local inspection of registry packages compiled for the three CLI builds, including build dependencies and procedural macros. Versions and registry checksums are pinned in [Cargo.lock](../../Cargo.lock). See the [release review](../release.md) for target and notice limits.",
             "", "This software is based in part on the work of the Independent JPEG Group.", "",
             "| Crate | Version | Cargo license expression | Builds | Notice sources in the cached crate |",
             "| --- | --- | --- | --- | --- |"]
    for item in packages["dependencies"]:
        sources = ", ".join(f"`{path}`" for path in item["noticeFiles"]) or "Metadata only, review required"
        lines.append(f"| {item['name']} | {item['version']} | {item['license']} | "
                     f"{', '.join(item['builds'])} | {sources} |")
    return "\n".join(lines) + "\n"


def main():
    source = source_hash()
    registered, coverage = catalog()
    summary = read(REPORTS / "release-summary.json")
    require(summary["status"] == "passed offline" and summary["scope"] == SCOPE
            and summary["sourceSha256"] == source and summary["publicationAuthorized"] is False
            and summary["coverage"] == coverage and summary["allCleaned"] is True
            and summary["externalAttempts"] == summary["realSpendMicros"] == 0, "summary mismatch")
    seed = summary["seed"]
    normal = [c for c in registered if "stress" not in c["tags"]]
    stress = [c for c in registered if "stress" in c["tags"]]
    require(summary["stress"] == [c["id"] for c in stress] and summary["cumulative"] == len(normal)
            and summary["executed"] == len(registered), "profile count mismatch")
    release = read(REPORTS / "release.json")
    reviewed = checked(release, normal + stress, "release", source, seed)
    phase = {c["id"] for c in normal if c["phase"] == "P20"}
    for case in reversed(registered):
        if case["id"] in phase:
            phase.update(case["requires"])
    for name, cases in [("phase", [c for c in registered if c["id"] in phase]), ("all", normal)]:
        report = read(REPORTS / f"{name}.json")
        checked(report, cases, name, source, seed)
        require(report["baseRevision"] == summary["baseRevision"] == release["baseRevision"], "mixed revisions")
    network = read(REPORTS / "network-audit.json")
    require(network["status"] == "passed offline" and network["sourceSha256"] == source
            and network["binarySha256"] == digest(ROOT / "target/release/antigem-sim")
            and network["executed"] == len(registered) and network["seed"] == seed
            and network["interfaces"] == ["lo"] and network["outsideDestinations"] == 0
            and network["loopbackConnects"] > 0, "missing network witness")
    packages = read(OUT / "packages.json")
    require(packages["sourceSha256"] == source, "stale package inspection")
    rollback = read(REPORTS / "rollback.json")
    check_packages(packages, read(OUT / "costs.json"), rollback)
    (REPORTS / "third-party.md").write_text(notices(packages))
    packages["registryVersions"] = len(packages.pop("dependencies"))
    ladder = read(OUT / "features.json")
    require(ladder["sourceSha256"] == source and len(ladder["variants"]) == 15, "feature measurement scope")
    for key, row in ladder["variants"].items():
        require(len(row["launch"]) == 5 and all(r["threads"] == 1 for r in row["launch"]), "feature measurements")
        row["readyUs"] = [r["readyUs"] for r in row.pop("launch")]
    summary["features"] = ladder["variants"]
    summary.update(history=validate_history(release), network=network, packages=packages,
                   rollback=rollback, phaseCases=len(phase), releaseReportSha256=digest(REPORTS / "release.json"),
                   disposition="Offline standalone review only. External release withheld.")
    # Only non-content counters. No source paths, prompts, errors or environment.
    summary["cases"] = {r["case"]["id"]: [r["case"]["revision"], r["elapsedUs"],
                        len(r["observed"]["assertions"])] for r in reviewed}
    require(sum(r[2] for r in summary["cases"].values()) == summary["assertions"], "assertion count")
    (REPORTS / "review.json").write_text(json.dumps(summary, indent=2, ensure_ascii=False) + "\n")
    print(f"Verified {len(phase)} phase cases, {len(normal)} normal and {len(stress)} stress cases, 34 workloads")


if __name__ == "__main__":
    main()
