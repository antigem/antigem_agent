//! The simulator owns all peers. There is no option to contact public services.
mod gate;
mod p01;
mod p02;
#[cfg(target_os = "linux")]
mod p03;
#[cfg(target_os = "linux")]
mod p04;
mod p05;
#[cfg(target_os = "linux")]
mod p06;
mod p07;
#[cfg(target_os = "linux")]
mod p08;
#[cfg(target_os = "linux")]
mod p09;
#[cfg(target_os = "linux")]
mod p10;
#[cfg(target_os = "linux")]
mod p11;
#[cfg(target_os = "linux")]
mod p12;
#[cfg(target_os = "linux")]
mod p13;
#[cfg(target_os = "linux")]
mod p14;
#[cfg(target_os = "linux")]
mod p15;
#[cfg(target_os = "linux")]
mod p16;
#[cfg(target_os = "linux")]
mod p17;
#[cfg(target_os = "linux")]
mod p18;
#[cfg(target_os = "linux")]
mod p19;
#[cfg(target_os = "linux")]
mod p20;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, path::PathBuf, time::Instant};
type Check<T = ()> = Result<T, String>;
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    phase: String,
    revision: u16,
    tags: Vec<String>,
    requires: Vec<String>,
    expect: Value,
}
impl Case {
    fn tagged(&self, name: &str) -> bool {
        self.tags.iter().any(|t| t == name)
    }
}
#[derive(Default, Debug, Serialize, Deserialize, PartialEq)]
struct Observed {
    schedule: Vec<String>,
    assertions: Vec<String>,
    requests: usize,
    reads: usize,
    writes: usize,
    simulated_charges: u64,
    external_attempts: u32,
    real_spend_micros: u64,
    metrics: Value,
}
impl Observed {
    fn check(&mut self, ok: bool, label: &str) -> Check {
        if !ok {
            return Err(label.into());
        }
        self.assertions.push(label.into());
        Ok(())
    }
}
fn catalog() -> Check<Vec<Case>> {
    let mut cases: Vec<Case> =
        serde_json::from_str(include_str!("../cases/p01.json")).map_err(|e| e.to_string())?;
    cases.extend(
        serde_json::from_str::<Vec<Case>>(include_str!("../cases/p02.json"))
            .map_err(|e| e.to_string())?,
    );
    cases.extend(
        serde_json::from_str::<Vec<Case>>(include_str!("../cases/p03.json"))
            .map_err(|e| e.to_string())?,
    );
    cases.extend(
        serde_json::from_str::<Vec<Case>>(include_str!("../cases/p04.json"))
            .map_err(|e| e.to_string())?,
    );
    cases.extend(
        serde_json::from_str::<Vec<Case>>(include_str!("../cases/p05.json"))
            .map_err(|e| e.to_string())?,
    );
    cases.extend(
        serde_json::from_str::<Vec<Case>>(include_str!("../cases/p06.json"))
            .map_err(|e| e.to_string())?,
    );
    cases.extend(
        serde_json::from_str::<Vec<Case>>(include_str!("../cases/p07.json"))
            .map_err(|e| e.to_string())?,
    );
    cases.extend(
        serde_json::from_str::<Vec<Case>>(include_str!("../cases/p08.json"))
            .map_err(|e| e.to_string())?,
    );
    cases.extend(
        serde_json::from_str::<Vec<Case>>(include_str!("../cases/p09.json"))
            .map_err(|e| e.to_string())?,
    );
    cases.extend(
        serde_json::from_str::<Vec<Case>>(include_str!("../cases/p10.json"))
            .map_err(|e| e.to_string())?,
    );
    cases.extend(
        serde_json::from_str::<Vec<Case>>(include_str!("../cases/p11.json"))
            .map_err(|e| e.to_string())?,
    );
    cases.extend(
        serde_json::from_str::<Vec<Case>>(include_str!("../cases/p12.json"))
            .map_err(|e| e.to_string())?,
    );
    cases.extend(
        serde_json::from_str::<Vec<Case>>(include_str!("../cases/p13.json"))
            .map_err(|e| e.to_string())?,
    );
    cases.extend(
        serde_json::from_str::<Vec<Case>>(include_str!("../cases/p14.json"))
            .map_err(|e| e.to_string())?,
    );
    cases.extend(
        serde_json::from_str::<Vec<Case>>(include_str!("../cases/p15.json"))
            .map_err(|e| e.to_string())?,
    );
    cases.extend(
        serde_json::from_str::<Vec<Case>>(include_str!("../cases/p16.json"))
            .map_err(|e| e.to_string())?,
    );
    cases.extend(
        serde_json::from_str::<Vec<Case>>(include_str!("../cases/p17.json"))
            .map_err(|e| e.to_string())?,
    );
    cases.extend(
        serde_json::from_str::<Vec<Case>>(include_str!("../cases/p18.json"))
            .map_err(|e| e.to_string())?,
    );
    cases.extend(
        serde_json::from_str::<Vec<Case>>(include_str!("../cases/p19.json"))
            .map_err(|e| e.to_string())?,
    );
    cases.extend(
        serde_json::from_str::<Vec<Case>>(include_str!("../cases/p20.json"))
            .map_err(|e| e.to_string())?,
    );
    let mut seen = BTreeSet::new();
    for c in &cases {
        if c.id.is_empty()
            || c.tags.is_empty()
            || c.expect.is_null()
            || c.revision == 0
            || c.requires.iter().any(|p| !seen.contains(p))
            || !seen.insert(c.id.clone())
        {
            return Err(format!(
                "Invalid or unordered dependency / duplicate case {}",
                c.id
            ));
        }
    }
    Ok(cases)
}
fn run_case(case: &Case, seed: u64, obs: &mut Observed, root: &std::path::Path) -> Check {
    for dir in ["home", "config", "cache", "workspace", "vault", "output"] {
        fs::create_dir(root.join(dir)).map_err(|_| "create isolated root")?;
    }
    match case.phase.as_str() {
        "P01" => p01::run(case, seed, obs),
        "P02" => p02::run(case, seed, obs),
        #[cfg(target_os = "linux")]
        "P03" => p03::run(case, root, obs),
        #[cfg(target_os = "linux")]
        "P04" => p04::run(case, root, obs),
        "P05" => p05::run(case, root, obs),
        #[cfg(target_os = "linux")]
        "P06" => p06::run(case, root, obs),
        "P07" => p07::run(case, root, obs),
        #[cfg(target_os = "linux")]
        "P08" => p08::run(case, root, obs),
        #[cfg(target_os = "linux")]
        "P09" => p09::run(case, root, obs),
        #[cfg(target_os = "linux")]
        "P10" => p10::run(case, root, obs),
        #[cfg(target_os = "linux")]
        "P11" => p11::run(case, root, obs),
        #[cfg(target_os = "linux")]
        "P12" => p12::run(case, seed, root, obs),
        #[cfg(target_os = "linux")]
        "P13" => p13::run(case, seed, root, obs),
        #[cfg(target_os = "linux")]
        "P14" => p14::run(case, seed, root, obs),
        #[cfg(target_os = "linux")]
        "P15" => p15::run(case, seed, root, obs),
        #[cfg(target_os = "linux")]
        "P16" => p16::run(case, seed, root, obs),
        #[cfg(target_os = "linux")]
        "P17" => p17::run(case, seed, root, obs),
        #[cfg(target_os = "linux")]
        "P18" => p18::run(case, seed, root, obs),
        #[cfg(target_os = "linux")]
        "P19" => p19::run(case, seed, root, obs),
        #[cfg(target_os = "linux")]
        "P20" => p20::run(case, seed, root, obs),
        _ => Err("no case mapping".into()),
    }
}
/// Isolate scenarios that must start with a cold process pool. A pressure
/// notification from another scenario deliberately survives for five seconds.
fn isolated_case(case: &Case, seed: u64, obs: &mut Observed, root: &std::path::Path) -> Check {
    fs::write(root.join("synthetic-owner"), b"").map_err(|_| "isolation marker")?;
    let output = std::process::Command::new(std::env::current_exe().map_err(|_| "runner")?)
        .current_dir(root)
        .env_clear()
        .env("HOME", root)
        .args(["--budget-case", &case.id, &seed.to_string()])
        .output()
        .map_err(|_| "isolated worker")?;
    if !output.status.success() {
        return Err("isolated case failed".into());
    }
    *obs = serde_json::from_slice(&output.stdout).map_err(|_| "worker evidence")?;
    Ok(())
}
fn suite(mut args: Vec<String>) -> Check {
    #[cfg(target_os = "linux")]
    if args.first().is_some_and(|a| a == "--acp-fixture") {
        return p15::peer(&args);
    }
    #[cfg(target_os = "linux")]
    if args == ["--host-exit"] {
        return p19::exit_host();
    }
    #[cfg(target_os = "linux")]
    if args == ["--embedded-exit"] {
        return p14::exit_after_send();
    }
    #[cfg(target_os = "linux")]
    if args.first().is_some_and(|s| s == "--mcp-helper") {
        return p09::helper(&args);
    }

    if args.first().is_some_and(|s| s == "--budget-case") {
        if args.len() != 3 || !std::path::Path::new("synthetic-owner").is_file() {
            return Err("isolated fixture required".into());
        }
        let case = catalog()?
            .into_iter()
            .find(|c| c.id == args[1] && c.tagged("cold-budget"))
            .ok_or("case")?;
        let mut obs = Observed::default();
        run_case(
            &case,
            args[2].parse().map_err(|_| "seed")?,
            &mut obs,
            &std::env::current_dir().map_err(|_| "path")?,
        )?;
        println!("{}", json!(obs));
        return Ok(());
    }
    if args == ["--image-fixture"] {
        std::io::Write::write_all(&mut std::io::stdout().lock(), &p07::image(8, 4, 255))
            .map_err(|_| "fixture write")?;
        return Ok(());
    }
    if args == ["--image-pressure"] {
        return p07::helper();
    }

    #[cfg(target_os = "linux")]
    if args.first().is_some_and(|s| s == "--job-helper") {
        return p06::helper(&args);
    }
    #[cfg(target_os = "linux")]
    if args.first().is_some_and(|v| {
        v == "--history-helper" || v == "--crash-helper" || v == "--artifact-helper"
    }) {
        return p04::child(&args);
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/sim");
    if args.first().is_some_and(|a| a == "release") {
        let incomplete = json!({"status":"incomplete","sourceSha256":env!("SOURCE_SHA256"),"publicationAuthorized":false});
        gate::save(&path, "release-summary.json", &incomplete)?;
        gate::save(&path, "release.json", &incomplete)?;
    }
    let cases = catalog()?;
    let mut seed = 37;
    if args.len() >= 2 && args[args.len() - 2] == "--seed" {
        seed = args.pop().unwrap().parse().map_err(|_| "bad seed")?;
        args.pop();
    }
    if args.is_empty() {
        args.push("quick".into())
    }
    let mode = &args[0];
    let selector = args.get(1).map(String::as_str).unwrap_or("");
    if args.len()
        != if matches!(mode.as_str(), "phase" | "case") {
            2
        } else {
            1
        }
    {
        return Err("unexpected arguments".into());
    }
    let mut selected = BTreeSet::new();
    let mut phases = BTreeSet::new();
    for c in &cases {
        phases.insert(&c.phase);
        let chosen = match mode.as_str() {
            "list" => {
                println!("{}", serde_json::to_string(c).unwrap());
                false
            }
            "quick" => c.tagged("quick"),
            "stress" => c.tagged("stress"),
            "phase" => c.phase == selector && !c.tagged("stress"),
            "case" => c.id == selector,
            "all" => !c.tagged("stress"),
            "release" => true,
            _ => return Err("use list, quick, case ID, phase Pxx, all, stress or release".into()),
        };
        if chosen {
            selected.insert(c.id.clone());
        }
    }
    let gaps = "Offline only. Live providers, third-party agents, app and device evidence unconfirmed. Unlisted phases excluded.";
    if mode == "list" {
        println!("{gaps}");
        return Ok(());
    }
    if selected.is_empty() {
        return Err("no matching scenario".into());
    }
    if mode != "case" {
        for c in cases.iter().rev() {
            if selected.contains(&c.id) {
                selected.extend(c.requires.iter().cloned());
            }
        }
    }
    let mut failed = 0;
    let mut reports = vec![];
    let mut scheduled = cases
        .iter()
        .filter(|c| selected.contains(&c.id))
        .collect::<Vec<_>>();
    if mode == "release" {
        gate::registry(&cases, &gate::scope()?)?;
        scheduled.sort_by_key(|c| c.tagged("stress"));
        println!("Release cumulative profile");
    }
    let mut stress = false;
    for case in scheduled {
        if mode == "release" && !stress && case.tagged("stress") {
            stress = true;
            println!("Release stress profile");
        }
        let root = tempfile::tempdir().map_err(|_| "temporary host")?;
        let start = Instant::now();
        let mut obs = Observed::default();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if case.tagged("cold-budget") {
                isolated_case(case, seed, &mut obs, root.path())
            } else {
                run_case(case, seed, &mut obs, root.path())
            }
        }))
        .unwrap_or_else(|_| Err("case panic".into()));
        let cleanup = root.close().is_ok();
        let elapsed_us = start.elapsed().as_micros() as u64;
        let pass = result.is_ok()
            && cleanup
            && obs.external_attempts == 0
            && obs.real_spend_micros == 0
            && !obs.assertions.is_empty();
        let status = if pass {
            "passed offline"
        } else {
            failed += 1;
            "failed"
        };
        let mismatch = result
            .err()
            .or_else(|| (!pass).then(|| "missing evidence, cleanup or isolation".to_string()));
        println!(
            "{} {} {} {} ({} us)",
            case.phase,
            case.id,
            status,
            mismatch.as_deref().unwrap_or(""),
            elapsed_us
        );
        reports.push(
            json!({"case":case,"seed":seed,"status":status,"firstMismatch":mismatch,
            "observed":obs,"cleanup":cleanup,"elapsedUs":elapsed_us,
            "replay":format!("cargo sim case {} --seed {seed}",case.id)}),
        );
    }
    let gate = if mode == "release" {
        Some(gate::review(&cases, &reports, seed))
    } else {
        None
    };
    let rejected = gate.as_ref().and_then(|v| v.as_ref().err());
    let report = json!({"baseRevision":env!("BASE_REVISION"),"build":"working tree","mode":mode,"phases":phases,
        "sourceSha256":env!("SOURCE_SHA256"),"target":env!("BUILD_TARGET"),"profile":env!("BUILD_PROFILE"),
        "status":if failed==0 && rejected.is_none(){"passed offline"}else{"failed"},
        "gaps":gaps,"isolation":"injected peers and private temporary roots, OS isolation verified separately",
        "gateError":rejected,"reports":reports,"failed":failed});
    gate::save(&path, &format!("{mode}.json"), &report)?;
    if let Some(result) = gate {
        match result {
            Ok(summary) => gate::save(&path, "release-summary.json", &summary)?,
            Err(problem) => {
                gate::save(
                    &path,
                    "release-summary.json",
                    &json!({"status":"failed","error":problem,"publicationAuthorized":false}),
                )?;
                return Err(problem);
            }
        }
    }
    println!(
        "{} selected, {failed} failed. target/sim/{mode}.json\n{gaps}",
        reports.len()
    );
    if failed != 0 {
        return Err("offline verification failed".into());
    }
    Ok(())
}
fn main() -> std::process::ExitCode {
    std::panic::set_hook(Box::new(|info| {
        if let Some(loc) = info.location() {
            eprintln!(
                "simulation aborted at {}:{}, details withheld",
                loc.file().rsplit('/').next().unwrap_or("case"),
                loc.line()
            )
        }
    }));
    match suite(std::env::args().skip(1).collect()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            std::process::ExitCode::FAILURE
        }
    }
}
