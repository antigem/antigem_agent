use super::*;
use antigem_contract::*;
use antigem_engine::{budget::*, *};
use antigem_store::*;
use std::{io::Read, os::unix::fs::PermissionsExt, path::Path};
mod crash;
mod host;
mod long;
mod resources;
fn open(root: &Path) -> SqlStore {
    let dir = root.join("vault");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let db = Database::open(&dir, Budget::process()).unwrap();
    db.create(&actor(), binding("main")).unwrap()
}

pub(super) fn child(args: &[String]) -> Check {
    if args[0] == "--artifact-helper" {
        if !Path::new("synthetic-artifact").is_file() {
            return Err("missing fixture root".into());
        }
        let mut obs = Observed::default();
        resources::huge(Path::new("."), &mut obs)?;
        let hwm = fs::read_to_string("/proc/self/status")
            .unwrap()
            .lines()
            .find_map(|l| {
                l.strip_prefix("VmHWM:")?
                    .split_whitespace()
                    .next()?
                    .parse::<u64>()
                    .ok()
            })
            .unwrap();
        obs.metrics["peakKiB"] = json!(hwm);
        obs.check(hwm < 128 * 1024, "large artifacts bounded process memory")?;
        println!("{}", json!(obs));
        Ok(())
    } else if args[0] == "--crash-helper" {
        crash::child(args.get(1).ok_or("missing exit boundary")?)
    } else {
        long::child(args)
    }
}
fn actor() -> ActorId {
    ActorId::new("operator").unwrap()
}
fn binding(s: &str) -> Binding {
    Binding {
        thread_id: ThreadId::new(s).unwrap(),
        session_id: SessionId::new(s).unwrap(),
        host: HostId::new("test").unwrap(),
        workspace: WorkspaceId::new("sample").unwrap(),
        provider: ProviderId::new("sim").unwrap(),
        account: AccountId::new("test").unwrap(),
        profile: ProfileId::new("coding").unwrap(),
        owner_generation: 1,
    }
}
fn command(store: &SqlStore, key: &str) -> Command {
    let b = store.binding();
    Command {
        schema_version: 1,
        expected_owner_generation: b.owner_generation,
        client_request_id: RequestId::new(key).unwrap(),
        thread_id: b.thread_id.clone(),
        session_id: b.session_id.clone(),
        action: Action::Send {
            profile_revision: 7,
            text: "synthetic".into(),
        },
    }
}
pub(super) fn run(case: &Case, root: &Path, o: &mut Observed) -> Check {
    match case.id.as_str() {
        "host-batch" => host::run(root, o),
        "crash-after-write" => crash::run(root, o),
        "api-recovery-restart" => crash::cooldown(root, o),
        "long-chat" => long::run(root, o),
        "capacity-race" => resources::capacity(o),
        "budget-reload" => resources::reload(o),
        "storage-failure" => resources::disk(root, o),
        "pressure-control" => resources::pressure(root, o),
        "slow-viewer" => resources::slow(root, o),
        "history-window" => resources::history(root, o),
        "spool-full" => resources::spool(root, o),
        "retry-copy" => resources::copy(root, o),
        "huge-entry" => {
            fs::write(root.join("synthetic-artifact"), b"").unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .env_clear()
                .env("HOME", root)
                .current_dir(root)
                .arg("--artifact-helper")
                .output()
                .map_err(|_| "artifact helper launch")?;
            if !output.status.success() {
                return Err("isolated artifact measurement".into());
            }
            *o = serde_json::from_slice(&output.stdout).map_err(|_| "measurement output")?;
            Ok(())
        }
        _ => Err("missing mapping".into()),
    }
}
