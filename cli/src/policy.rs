use crate::profile::{print_json, read};
use antigem_contract::*;
use antigem_engine::Call;
use antigem_native::{
    jobs::{Availability, program_digest},
    policy::*,
};
use antigem_providers::privacy::Privacy;
use std::{fs::File, io, path::Path};

pub fn load(path: &Path, project: Option<&Path>) -> Result<Policy> {
    use std::os::unix::fs::MetadataExt;
    let resolved = path.canonicalize().map_err(|_| Error::Unavailable)?;
    if let Some(project) = project {
        if resolved.starts_with(project.canonicalize().map_err(|_| Error::Unavailable)?) {
            return Err(Error::Denied);
        }
    }
    if path
        .symlink_metadata()
        .map_err(|_| Error::Storage)?
        .is_symlink()
    {
        return Err(Error::Denied);
    }
    let file = File::open(resolved).map_err(|_| Error::Storage)?;
    let m = file.metadata().map_err(|_| Error::Storage)?;
    if !m.is_file()
        || m.mode() & 0o077 != 0
        || m.nlink() != 1
        || m.uid() != rustix::process::geteuid().as_raw()
    {
        return Err(Error::Denied);
    }
    let policy = decode::<Policy>(&read(file)?)?;
    policy.validate(&Privacy::default())?;
    Ok(policy)
}
pub fn run(args: &[String]) -> Result<()> {
    match args {
        [action] if action == "capabilities" => print_json(&Availability::detect()),
        [action, exe] if action == "digest" => print_json(&program_digest(exe)?),
        [action, name] if action == "preset" => {
            let mode = serde_json::from_value(serde_json::json!(name))
                .map_err(|_| Error::InvalidMessage)?;
            print_json(&Policy {
                mode,
                ..Default::default()
            })
        }
        [action, path] if action == "check" => {
            let policy = load(Path::new(path), None)?;
            let mut gate = Gate::new(
                policy,
                Privacy::default(),
                Availability::detect().capabilities(),
            )?;
            let call = decode::<Call>(&read(io::stdin())?)?;
            let who = Principal::local(
                ActorId::new("operator")?,
                Binding {
                    thread_id: ThreadId::new("dry")?,
                    session_id: SessionId::new("dry")?,
                    host: HostId::new("desktop")?,
                    workspace: WorkspaceId::new("dry")?,
                    provider: ProviderId::new("dry")?,
                    account: AccountId::new("dry")?,
                    profile: ProfileId::new("dry")?,
                    owner_generation: 1,
                },
            );
            let time = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            let result = gate.review(&who, &call, time);
            print_json(
                &serde_json::json!({"preview":result.as_ref().ok().map(Proposal::preview),"audit":gate.log(),"dispatches":0}),
            )?;
            result.map(|_| ())
        }
        _ => Err(Error::InvalidMessage),
    }
}
