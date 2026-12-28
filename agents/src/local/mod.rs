//! Linux in-process executor. Each child owns its engine, tool history,
//! cancellation and workspace capability. Only host-registered routes run.
use super::*;
use antigem_engine::{Call, Clock, DenyAll, Frame, Permit, Session, SessionStore, State as Phase};
use antigem_native::{
    http::{Client, Control, Notice, Traffic, TurnObserver},
    policy::{Policy, Trigger},
    workspace::{self, ServiceReview, Workspace},
};
use antigem_providers::{
    plan::{Preparation, Profile, Source, SourceKind},
    recovery::{Delivery, Hint, Stage},
    wire::Continuation,
};
use serde_json::Value;
use std::path::{Path, PathBuf};
use tokio::sync::mpsc;
mod api;
#[cfg(feature = "media")]
mod image;

pub type Schemas = BTreeMap<String, Value>;
/// Host-mediated optional services. Every action retains its original
/// session permit, including any nested workflow or service approval.
pub trait Services {
    fn supported(&self, target: &Id, support: &mut Support) -> Result<()>;
    fn bind<'a>(
        &'a self,
        run: &'a Run,
        role: &'a Role,
        profile: &'a Profile,
        store: &'a SqlStore,
        client: Rc<Client>,
    ) -> LocalFuture<'a, Box<dyn Surface>>;
}
pub trait Surface {
    fn project(&mut self, registry: &mut Schemas) -> Result<()>;
    fn deferred(&self) -> Vec<String> {
        Vec::new()
    }
    fn check(&self) -> Result<()>;
    fn prepare(
        &self,
        call: &Call,
        ws: &mut Workspace,
        store: &SqlStore,
        now: Clock,
    ) -> Result<Option<Box<dyn Prepared>>>;
}
pub trait Prepared {
    fn review(&mut self) -> &mut ServiceReview;
    fn execute<'a>(
        self: Box<Self>,
        ws: &'a mut Workspace,
        store: &'a SqlStore,
        permit: &'a Permit,
        run: &'a Run,
        findings: &'a mut Findings,
        now: Clock,
    ) -> LocalFuture<'a, (Status, String)>;
}

struct Route {
    target: String,
    client: Rc<Client>,
    workspace: WorkspaceId,
    path: PathBuf,
    revision: Option<u64>,
}
pub struct Local {
    host: HostId,
    root: PathBuf,
    private: PathBuf,
    policy: Policy,
    uses: antigem_native::policy::Uses,
    privacy: Privacy,
    routes: BTreeMap<Id, Route>,
    #[cfg(feature = "media")]
    edits: BTreeMap<Id, Rc<Client>>,
    services: Option<Rc<dyn Services>>,
}
impl Local {
    pub fn new(
        host: HostId,
        project: &Path,
        private: &Path,
        policy: Policy,
        privacy: Privacy,
    ) -> Result<Self> {
        workspace::private_dir(private)?;
        Workspace::identity(project)?;
        let root = project.canonicalize().map_err(|_| Error::Unavailable)?;
        let private = private.canonicalize().map_err(|_| Error::Storage)?;
        if private.starts_with(&root) || root.starts_with(&private) {
            return Err(Error::Denied);
        }
        Ok(Self {
            host,
            root,
            private,
            policy,
            uses: Default::default(),
            privacy,
            routes: BTreeMap::new(),
            #[cfg(feature = "media")]
            edits: BTreeMap::new(),
            services: None,
        })
    }
    pub fn share_uses(&mut self, uses: antigem_native::policy::Uses) {
        self.uses = uses
    }
    #[cfg(feature = "media")]
    pub fn edit_client(&mut self, id: Id, client: Rc<Client>) -> Result<()> {
        if !self.routes.contains_key(&id) || self.edits.contains_key(&id) {
            return Err(Error::WrongBinding);
        }
        self.edits.insert(id, client);
        Ok(())
    }
    pub fn services(&mut self, s: Rc<dyn Services>) {
        self.services = Some(s)
    }
    /// The owner selects a pre-existing worktree. No repository command,
    /// implicit checkout, merge or deletion occurs on this path.
    pub fn bind(
        &mut self,
        id: &Id,
        target: &Target,
        worktree: Option<&Path>,
        client: Rc<Client>,
        credential_revision: Option<u64>,
    ) -> Result<()> {
        if self.routes.contains_key(id) {
            return Err(Error::RequestConflict);
        }
        if target.disabled
            || target.host != self.host
            || matches!(target.backend, Backend::Peer { .. })
            || worktree.is_some() != target.isolated_workspace.is_some()
        {
            return Err(Error::WrongBinding);
        }
        let path = if let Some(dir) = worktree {
            let expected = Workspace::identity(dir)?;
            let real = dir.canonicalize().map_err(|_| Error::Unavailable)?;
            if expected == Workspace::identity(&self.root)?
                || expected != Workspace::identity(&real)?
                || real.starts_with(&self.root)
                || self.root.starts_with(&real)
                || self.private.starts_with(&real)
                || real.starts_with(&self.private)
                || !real
                    .join(".git")
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_file() || m.is_dir())
            {
                return Err(Error::Denied);
            }
            real
        } else {
            self.root.clone()
        };
        let workspace = Workspace::identity(&path)?;
        for existing in self.routes.values() {
            if Rc::ptr_eq(&existing.client, &client)
                && (existing.target != digest(target)?
                    || existing.workspace != workspace
                    || existing.revision != credential_revision)
            {
                return Err(Error::WrongBinding);
            }
        }
        self.routes.insert(
            id.clone(),
            Route {
                target: digest(target)?,
                client,
                path,
                workspace,
                revision: credential_revision,
            },
        );
        Ok(())
    }
    pub fn support(&self, config: &Config) -> Result<BTreeMap<Id, Support>> {
        let mut map = BTreeMap::new();
        for (id, binding) in &self.routes {
            let t = config.targets.get(id).ok_or(Error::WrongBinding)?;
            if binding.target != digest(t)? {
                return Err(Error::RevisionConflict);
            }
            let mut s = Support::local(binding.workspace.clone());
            s.policy(&self.policy)?;
            s.isolation = t.isolated_workspace.clone();
            s.credential_revision = binding.revision;
            match &t.backend {
                Backend::Api { .. } => {
                    s.tools = workspace::schemas(true)
                        .into_keys()
                        .filter(|k| k != "ask_user")
                        .collect();
                    s.tools.extend(tools::NAMES.map(str::to_owned));
                    if let Some(services) = &self.services {
                        services.supported(id, &mut s)?
                    }
                }
                #[cfg(feature = "media")]
                Backend::Image { .. } => s.images = true,
                _ => return Err(Error::WrongBinding),
            }
            map.insert(id.clone(), s);
        }
        Ok(map)
    }
    fn open(&self, run: &Run, receipt: &Detail) -> Result<(&Route, SqlStore, Workspace)> {
        let c = run.coordinator();
        let target = &c.config().targets[&receipt.receipt.target];
        let role = &c.config().roles[&receipt.receipt.role];
        let route = self
            .routes
            .get(&receipt.receipt.target)
            .ok_or(Error::Unavailable)?;
        let d = &receipt.destination;
        if route.target != digest(target)?
            || route.workspace != d.workspace
            || route.revision != d.credential_revision
            || d.host != self.host
        {
            return Err(Error::WrongBinding);
        }
        let b = Binding {
            thread_id: ThreadId::new(run.id().as_str())?,
            session_id: run.id().clone(),
            host: d.host.clone(),
            workspace: d.workspace.clone(),
            provider: d.provider.clone(),
            account: d.account.clone(),
            profile: d.profile.clone(),
            owner_generation: 1,
        };
        let actor = &c.owner().actor;
        let mut ws = Workspace::open(
            &route.path,
            (role.isolation != Isolation::ReadOnly).then_some(self.private.as_path()),
            b.clone(),
            actor.clone(),
            self.privacy.clone(),
            vec![],
        )?
        .for_child(receipt.receipt.role.clone())?;
        if ws.binding() != &b {
            return Err(Error::RevisionConflict);
        }
        ws.configure(self.policy.clone())?;
        ws.share_uses(self.uses.clone())?;
        let store = match c.database().attach(actor, run.id()) {
            Ok(s)
                if run.generation() > 1
                    && s.binding() == &b
                    && s.summary()?.phase == antigem_store::Phase::Ready =>
            {
                s
            }
            Err(Error::Unavailable) => c.database().create(actor, b)?,
            Err(e) => return Err(e),
            _ => return Err(Error::RequestConflict),
        };
        Ok((route, store, ws))
    }
    async fn perform(&self, run: &mut Run, findings: &mut Findings) -> Result<()> {
        let detail = run.status()?;
        let (route, store, workspace) = self.open(run, &detail)?;
        let (task, snapshot) = run.assignment(run.now())?;
        let c = run.coordinator().clone();
        let role = &c.config().roles[&task.role];
        let target = &c.config().targets[&detail.receipt.target];
        let text = workspace.filter(Trigger::Submit, &task.text)?;
        if text != task.text {
            return Err(Error::RevisionConflict);
        }
        match &target.backend {
            Backend::Api { .. } => {
                let client = Rc::new(route.client.screened(&self.privacy)?);
                let mut profile = role.profile(target)?;
                profile.sources.extend(snapshot.sources);
                store.pin_profile(&profile)?;
                let services = if !role.servers.is_empty() || role.has_workflow() {
                    let host = self.services.as_ref().ok_or(Error::Unsupported)?;
                    Some(
                        host.bind(run, role, &profile, &store, client.clone())
                            .await?,
                    )
                } else {
                    None
                };
                let mut worker = api::Worker {
                    store,
                    workspace,
                    client: &client,
                    privacy: &self.privacy,
                    role,
                    profile,
                    services,
                };
                worker.drive(run, &text, findings).await
            }
            #[cfg(feature = "media")]
            Backend::Image { profile, model } => {
                let client = if task.context.image.is_some() && profile.credential.is_some() {
                    self.edits
                        .get(&detail.receipt.target)
                        .ok_or(Error::Authentication)?
                } else {
                    &route.client
                };
                let client = client.screened(&self.privacy)?;
                image::generate(
                    run,
                    &store,
                    &client,
                    &self.privacy,
                    role,
                    profile,
                    model,
                    &task,
                    &snapshot,
                    findings,
                )
                .await
            }
            _ => Err(Error::Unsupported),
        }
    }
}
impl Executor for Local {
    fn execute(&self, mut run: Run) -> LocalFuture<'_, ()> {
        Box::pin(async move {
            let mut findings = Findings::default();
            let result = self.perform(&mut run, &mut findings).await;
            let outcome = match result {
                Ok(()) => Outcome::Completed,
                Err(Error::Cancelled) => Outcome::Cancelled,
                Err(Error::Denied | Error::Authentication | Error::Unavailable) => Outcome::Refused,
                Err(_) if !findings.changed_files.is_empty() || !findings.summary.is_empty() => {
                    Outcome::Partial
                }
                Err(_) => Outcome::Failed,
            };
            let now = run.now();
            run.finish(outcome, findings, result.err(), now)
        })
    }
}
