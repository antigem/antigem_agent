//! Trusted console commands. Never parse provider data as terminal input.
use crate::{
    live,
    profile::{print_json, read},
};
use antigem_agents::{
    self as agents, Assignment, Backend, Caller, Category, Charge, Choice, Config, Coordinator,
    Destination, Id, Intent, Owner, Preview, Support, local::Local, tools,
};
use antigem_contract::*;
use antigem_native::{
    http::{Client, Notice},
    policy::Policy,
    workspace::Workspace,
};
use antigem_providers::{editor::OperationKind, plan::Profile, privacy::Privacy, recovery::Stage};
use antigem_store::{Database, SqlStore, random_id};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    sync::mpsc,
    task::{JoinHandle, spawn_local},
};
mod control;
mod cost;
pub use cost::Cost;
pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    config: Config,
    #[cfg(feature = "acp-client")]
    #[serde(default)]
    acp_profiles: BTreeMap<Id, antigem_acp::client::Profile>,
    #[cfg(feature = "mcp")]
    #[serde(default)]
    servers: Vec<antigem_mcp::Server>,
    #[serde(default)]
    worktrees: BTreeMap<Id, PathBuf>,
    #[serde(default)]
    policy: Option<Policy>,
}
pub struct Launch {
    pub private: PathBuf,
    pub root: PathBuf,
    pub path: PathBuf,
}
pub struct Panel {
    pub c: Coordinator,
    operator: Caller,
    pub model: Caller,
    pending: Option<Preview>,
    orphaned: BTreeSet<Id>,
    driver: JoinHandle<()>,
    monitor: JoinHandle<()>,
}
impl Drop for Panel {
    fn drop(&mut self) {
        self.driver.abort();
        self.monitor.abort()
    }
}
pub fn automatic(args: &[String]) -> Result<()> {
    let [private, action] = args else {
        return Err(Error::InvalidMessage);
    };
    let db = crate::database::open(private)?;
    let actor = ActorId::new("operator")?;
    match action.as_str() {
        "block" => db.block_automatic_models(&actor, true)?,
        "unblock" => db.block_automatic_models(&actor, false)?,
        "status" => {}
        _ => return Err(Error::InvalidMessage),
    }
    print_json(
        &serde_json::json!({"automatic_models_blocked":db.automatic_models_blocked(&actor)?}),
    )
}
fn settings(path: &Path, root: &Path) -> Result<Settings> {
    let real = path.canonicalize().map_err(|_| Error::Unavailable)?;
    if real.starts_with(root)
        || path
            .symlink_metadata()
            .map_err(|_| Error::Unavailable)?
            .is_symlink()
    {
        return Err(Error::Denied);
    }
    let f = std::fs::File::open(&real).map_err(|_| Error::Unavailable)?;
    let meta = f.metadata().map_err(|_| Error::Unavailable)?;
    if !meta.is_file()
        || meta.nlink() != 1
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o077 != 0
    {
        return Err(Error::Denied);
    }
    let value: Settings = decode(&read(f)?)?;
    for dir in value.worktrees.values() {
        if !dir.is_absolute()
            || real.starts_with(dir.canonicalize().map_err(|_| Error::Unavailable)?)
        {
            return Err(Error::Denied);
        }
    }
    Ok(value)
}

struct Registered {
    id: Id,
    client: Rc<Client>,
    revision: Option<u64>,
    #[cfg(feature = "media")]
    edit: Option<Rc<Client>>,
}
fn register(id: &Id, t: &agents::Target, privacy: &mut Privacy) -> Result<Registered> {
    let (client, guard, revision) = match &t.backend {
        Backend::Api { profile } => {
            let mut p = profile.as_ref().clone();
            p.route.operation = OperationKind::Child;
            let (c, g) = live::connect(&p)?;
            (c, g, p.credential.as_ref().map(|_| 1))
        }
        #[cfg(feature = "media")]
        Backend::Image { profile, model } => {
            let op = OperationKind::Generation;
            let (c, g) =
                live::connect_scoped(&profile.transport(model, op)?, profile.scope(model, op)?)?;
            (c, g, profile.credential.as_ref().map(|_| 1))
        }
        _ => return Err(Error::Unavailable),
    };
    privacy.absorb(&guard)?;
    let value = Registered {
        id: id.clone(),
        client: Rc::new(client),
        revision,
        #[cfg(feature = "media")]
        edit: None,
    };
    #[cfg(feature = "media")]
    let mut value = value;
    #[cfg(feature = "media")]
    if let Backend::Image { profile, model } = &t.backend {
        if revision.is_some()
            && profile.models.iter().any(|m| {
                m.id == *model && m.actions.contains(&antigem_media::request::Action::Edit)
            })
        {
            let action = OperationKind::Edit;
            let (c, guard) = live::connect_scoped(
                &profile.transport(model, action)?,
                profile.scope(model, action)?,
            )?;
            value.edit = Some(Rc::new(c));
            privacy.absorb(&guard)?;
        }
    }
    Ok(value)
}
impl Launch {
    pub fn open(
        self,
        db: &Database,
        parent: Option<(&SqlStore, &Profile, &Workspace)>,
        prior: Option<RunId>,
        privacy: &mut Privacy,
    ) -> Result<Panel> {
        let project = self.root.canonicalize().map_err(|_| Error::Unavailable)?;
        let Settings {
            mut config,
            #[cfg(feature = "acp-client")]
            acp_profiles,
            #[cfg(feature = "mcp")]
            servers,
            policy,
            worktrees,
        } = settings(&self.path, &project)?;
        let actor = ActorId::new("operator")?;
        let host = HostId::new("desktop")?;
        let workspace = Workspace::identity(&project)?;
        if policy.is_some() && parent.is_some() {
            return Err(Error::RequestConflict);
        }
        let policy = parent
            .map(|(_, _, w)| w.policy().clone())
            .or(policy)
            .unwrap_or_default();
        if let Some((_, main, _)) = parent {
            if let Some(cap) = main.route.cap_micros {
                config.limits.limit_micros =
                    Some(config.limits.limit_micros.unwrap_or(cap).min(cap))
            }
            if main
                .route
                .price
                .as_ref()
                .is_some_and(|p| p.currency != config.limits.currency)
            {
                return Err(Error::Budget);
            }
        }
        config.validate(privacy)?;
        let owner = if let Some(id) = prior {
            let owner = Coordinator::recover_owner(db, &actor, &id)?;
            if owner.host != host || owner.workspace != workspace {
                return Err(Error::WrongBinding);
            }
            owner
        } else {
            let source = parent
                .map(|(_, p, _)| {
                    let mut s = Support::local(workspace.clone());
                    s.credential_revision = p.credential.as_ref().map(|_| 1);
                    let d = Destination::api(p, host.clone(), &s)?;
                    let mut route = Id::new("main")?;
                    for (id, t) in &config.targets {
                        if let Backend::Api { profile } = &t.backend {
                            if t.host == host
                                && t.isolated_workspace.is_none()
                                && Destination::api(profile, host.clone(), &s)? == d
                            {
                                route = id.clone();
                                break;
                            }
                        }
                    }
                    Ok((route, d))
                })
                .transpose()?;
            Owner {
                root: RunId::new(random_id("tree")?)?,
                actor,
                host: host.clone(),
                workspace,
                session: parent.map(|(s, _, _)| s.binding().clone()),
                source,
            }
        };
        let mut clients = vec![];
        let used: BTreeSet<_> = config
            .roles
            .values()
            .filter(|r| r.enabled())
            .flat_map(|r| &r.targets)
            .collect();
        for (id, t) in &config.targets {
            if t.host != host || t.disabled || !used.contains(id) {
                continue;
            }
            #[cfg(feature = "acp-client")]
            if matches!(
                t.backend,
                Backend::Peer {
                    protocol: agents::PeerKind::Acp,
                    ..
                }
            ) {
                continue;
            }
            eprintln!("Child target {}", id.as_str());
            match register(id, t, privacy) {
                Ok(value) => clients.push(value),
                Err(Error::Unavailable | Error::Authentication) => {
                    eprintln!("Target unavailable {}", id.as_str())
                }
                Err(e) => return Err(e),
            }
        }
        #[cfg(feature = "mcp")]
        let services = crate::mcp::ChildServers::configure(servers, &config, privacy)?;
        let mut local = Local::new(host, &project, &self.private, policy, privacy.clone())?;
        let guard = if let Some((_, _, w)) = parent {
            local.share_uses(w.uses());
            w.grant_check()
        } else {
            Rc::new(|| Ok(()))
        };
        for value in clients {
            let target = &config.targets[&value.id];
            let path = target
                .isolated_workspace
                .as_ref()
                .map(|id| {
                    worktrees
                        .get(id)
                        .map(PathBuf::as_path)
                        .ok_or(Error::Unavailable)
                })
                .transpose()?;
            local.bind(&value.id, target, path, value.client, value.revision)?;
            #[cfg(feature = "media")]
            if let Some(client) = value.edit {
                local.edit_client(value.id, client)?;
            }
        }
        #[cfg(any(feature = "mcp", feature = "workflow"))]
        local.services(Rc::new(crate::code::children::Extensions {
            #[cfg(feature = "mcp")]
            servers: services,
            privacy: privacy.clone(),
        }));
        let support = local.support(&config)?;
        let executor: Rc<dyn agents::Executor> = Rc::new(local);
        #[cfg(feature = "acp-client")]
        let (support, executor) = {
            let mut support = support;
            let mut router =
                antigem_acp::client::delegation::Router::new(executor, &project, privacy.clone());
            for (key, profile) in acp_profiles {
                if !used.contains(&key) || profile.host != owner.host {
                    continue;
                }
                match router.register(&key, profile, &config) {
                    Ok(binding) => {
                        support.insert(key, binding);
                    }
                    Err(e) => eprintln!("ACP profile {} unavailable ({e})", key.as_str()),
                }
            }
            (support, Rc::new(router))
        };
        let c = Coordinator::guarded(
            db,
            owner,
            config,
            support,
            privacy.clone(),
            now(),
            move || guard(),
        )?;
        Panel::start(c, executor)
    }
}

pub fn console(args: &[String]) -> Result<()> {
    let [private, root, file, rest @ ..] = args else {
        return Err(Error::InvalidMessage);
    };
    if rest.len() > 1 || !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        return Err(Error::Denied);
    }
    let launch = Launch {
        private: private.into(),
        root: root.into(),
        path: file.into(),
    };
    let db = crate::database::open(private)?;
    let tree = rest.first().map(RunId::new).transpose()?;
    tokio::task::LocalSet::new().block_on(&live::runtime()?, async {
        let mut panel = launch.open(&db, None, tree, &mut Privacy::default())?;
        let (tx, mut rx) = mpsc::channel(1);
        std::thread::spawn(move || {
            while let Ok(line) = live::line("") {
                let exit = matches!(line.as_str(), "stop" | "exit");
                if tx.blocking_send(line).is_err() || exit {
                    break;
                }
            }
        });
        panel.console(&mut rx, true, false).await
    })
}
