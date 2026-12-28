//! Interactive host. Local effects and provider disclosures have separate gates.
#[cfg(feature = "agents")]
mod agents;
#[cfg(all(feature = "agents", any(feature = "workflow", feature = "mcp")))]
pub(crate) mod children;
#[cfg(feature = "workflow")]
mod workflow;
use crate::{
    live::*,
    profile::{load, print_json},
};
use antigem_contract::*;
use antigem_engine::*;
use antigem_native::{http::*, policy::Trigger, workspace::Workspace};
use antigem_providers::{plan::*, privacy::Privacy};
use antigem_store::{Phase, SqlStore, random_id};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::mpsc;

struct Input {
    #[cfg(feature = "agents")]
    agents: Option<crate::agents::Panel>,
    #[cfg(feature = "mcp")]
    mcp: Option<crate::mcp::Connections>,
    #[cfg(feature = "mcp")]
    store: Option<SqlStore>,
    panel: crate::side::Panel,
    db: Option<antigem_store::Database>,
    rx: mpsc::Receiver<String>,
    cancel: Arc<AtomicBool>,
}
impl Input {
    fn new(
        cancel: Arc<AtomicBool>,
        db: Option<antigem_store::Database>,
        panel: crate::side::Panel,
    ) -> Self {
        let (tx, rx) = mpsc::channel(1);
        let stopped = cancel.clone();
        std::thread::spawn(move || {
            loop {
                let text = line("").unwrap_or_else(|_| "stop".into());
                if text == "stop" {
                    stopped.store(true, Ordering::Release);
                    break;
                }
                if tx.blocking_send(text).is_err() {
                    break;
                }
            }
        });
        eprintln!("Use /resources to inspect memory and /reload to apply saved host limits.");
        Self {
            #[cfg(feature = "agents")]
            agents: None,
            #[cfg(feature = "mcp")]
            mcp: None,
            #[cfg(feature = "mcp")]
            store: None,
            rx,
            cancel,
            db,
            panel,
        }
    }
    fn control(&mut self, value: &str, workspace: &Workspace) -> Result<bool> {
        #[cfg(feature = "agents")]
        if let Some(agents) = &mut self.agents {
            if agents.control(value)? {
                return Ok(true);
            }
        }
        if self.panel.handle(value) {
            return Ok(true);
        }
        #[cfg(feature = "mcp")]
        if let Some(service) = &self.mcp {
            workspace.check_grants()?;
            if service.control(value, self.store.as_ref())? {
                return Ok(true);
            }
        }
        #[cfg(not(feature = "jobs"))]
        let _ = workspace;
        #[cfg(feature = "jobs")]
        {
            let who = workspace.principal();
            match value
                .split_ascii_whitespace()
                .collect::<Vec<_>>()
                .as_slice()
            {
                ["/jobs"] => {
                    print_json(&workspace.jobs().list(&who))?;
                    return Ok(true);
                }
                ["/stop-job", id] => {
                    workspace.jobs().cancel(&who, &RequestId::new(*id)?)?;
                    eprintln!("Stop requested");
                    return Ok(true);
                }
                ["/output", id, offset] => {
                    let offset = offset.parse().map_err(|_| Error::InvalidMessage)?;
                    print_json(&workspace.jobs().output(
                        &who,
                        &RequestId::new(*id)?,
                        offset,
                        8192,
                    )?)?;
                    return Ok(true);
                }
                _ => {}
            }
        }
        let pool = budget::Budget::process();
        match value {
            "/resources" => {}
            "/reload" => {
                if let Some(db) = &self.db {
                    pool.reload(db.settings()?.resolve()?)?;
                    db.trim()?;
                } else {
                    eprintln!("No durable settings attached.");
                }
            }
            _ => return Ok(false),
        }
        pool.sample();
        eprintln!(
            "{}",
            serde_json::json!({"usage":pool.stats(),"limits":pool.policy(),
            "diskBytes":self.db.as_ref().map(|db|db.disk_bytes()).transpose()?})
        );
        Ok(true)
    }
    async fn prompt(&mut self, prompt: &str, workspace: &Workspace) -> Result<String> {
        eprintln!("{prompt}");
        let value = loop {
            let text = self.rx.recv().await.ok_or(Error::Cancelled)?;
            match self.control(&text, workspace) {
                Ok(true) => continue,
                Ok(false) => break text,
                Err(e @ (Error::Cancelled | Error::RevisionConflict)) => return Err(e),
                Err(e) => {
                    eprintln!("Control unavailable {e}");
                    continue;
                }
            }
        };
        if self.cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        Ok(value)
    }
    async fn send<S: SessionStore>(
        &mut self,
        client: &Client,
        auth: Authorized,
        session: &mut Session<S>,
        privacy: &Privacy,
        workspace: &Workspace,
    ) -> Result<Outcome> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let mut budget = self
            .panel
            .spend
            .reserve(auth.plan().manifest().reserved_micros)?;
        #[cfg(feature = "agents")]
        let mut cost = self
            .agents
            .as_ref()
            .map(|p| crate::agents::Cost::start(&p.c, antigem_agents::Category::Main, auth.plan()))
            .transpose()?;
        let mut observer = TurnObserver::default();
        let (tx, mut rx) = mpsc::channel(8);
        let id = RequestId::new(format!("request-{}", session.cursor()))?;
        let limit = auth.plan().manifest().max_attempts;
        let inspector = if let Some(db) = self
            .db
            .as_ref()
            .filter(|db| db.budget().policy().disk.trace_mib > 0)
        {
            let store = db.attach(&ActorId::new("operator")?, &session.binding().session_id)?;
            store.trace_plan(&id, auth.plan())?;
            Some(store)
        } else {
            None
        };
        #[cfg(feature = "mcp")]
        let mut timing = antigem_mcp::prefix::Timing::default();
        let outcome = {
            let run = client.run(
                auth,
                &id,
                session.binding().owner_generation,
                limit,
                &mut rx,
                |notice| {
                    #[cfg(feature = "agents")]
                    if let Some(m) = &mut cost {
                        m.observe(&notice)?;
                    }
                    if matches!(
                        notice,
                        Notice::Progress(antigem_providers::recovery::Stage::Upload)
                    ) {
                        workspace.check_grants()?;
                        budget.dispatch()
                    }
                    #[cfg(feature = "mcp")]
                    if matches!(notice, Notice::Response { .. }) {
                        timing.received();
                    }
                    observer.apply(session, &notice, now(client))?;
                    if let (Some(store), Notice::Frame(frame)) = (&inspector, &notice) {
                        if let Err(e) = store.trace_frame(&id, frame, privacy) {
                            eprintln!("Trace entry unavailable {e}");
                        }
                    }
                    show(&notice);
                    Ok(())
                },
            );
            tokio::pin!(run);
            let mut stopping = false;
            loop {
                tokio::select! {
                    result=&mut run=>break result?,
                    text=self.rx.recv(),if !stopping=>{
                        if let Some(value)=text.as_deref(){
                            match self.control(value,workspace){Ok(true)=>continue,Err(Error::Cancelled|Error::RevisionConflict)=>{let _=tx.try_send(Control::Cancel);stopping=true;continue},Err(e)=>{eprintln!("Settings unavailable {e}");continue},_=>{}}
                        }
                        let command=match text.as_deref(){
                            None=>{stopping=true;Control::Cancel}
                            Some("wait")=>Control::WaitLonger(60000),
                            Some("retry")=>Control::ApproveRetry,
                            Some("off")=>Control::DisableRetries,
                            _=>{eprintln!("During upload or generation use stop, wait, off or retry.");continue}
                        };
                        if tx.try_send(command).is_err(){return Err(Error::Cancelled)}
                    }
                }
            }
        };
        #[cfg(feature = "mcp")]
        if self.mcp.is_some() {
            print_json(&timing.finish(outcome.usage, outcome.cost_micros, false))?;
        }
        #[cfg(feature = "agents")]
        if let Some(m) = cost {
            let usage = outcome.usage.unwrap_or_default();
            m.close(outcome.cost_micros, usage.input, usage.output)?;
        }
        budget.settle(
            if outcome.delivery == antigem_providers::recovery::Delivery::Unsent {
                Some(0)
            } else {
                outcome.cost_micros
            },
        )?;
        eprintln!(
            "\nDelivery {:?}, {} attempts in {} ms",
            outcome.delivery, outcome.attempts, outcome.elapsed_ms
        );
        outcome.error.map_or(Ok(outcome), Err)
    }
}
pub struct Extensions {
    pub agents: Option<String>,
    pub packages: Option<String>,
    pub workflows: Option<String>,
    pub images: Option<String>,
    pub side: Option<String>,
    pub mcp: Option<String>,
}
pub fn open(
    path: &str,
    root: &str,
    private: Option<&str>,
    policy: Option<&str>,
    extensions: Extensions,
) -> Result<()> {
    launch(path, root, private, None, policy, extensions)
}
pub fn resume(
    private: &str,
    id: &str,
    path: &str,
    root: &str,
    policy: Option<&str>,
    extensions: Extensions,
) -> Result<()> {
    let store =
        crate::database::open(private)?.attach(&ActorId::new("operator")?, &SessionId::new(id)?)?;
    launch(path, root, Some(private), Some(store), policy, extensions)
}
fn launch(
    path: &str,
    root: &str,
    private: Option<&str>,
    existing: Option<SqlStore>,
    policy: Option<&str>,
    extensions: Extensions,
) -> Result<()> {
    let Extensions {
        agents,
        images,
        side,
        mcp,
        workflows,
        packages,
    } = extensions;
    if agents.is_some() && (!cfg!(feature = "agents") || private.is_none()) {
        return Err(Error::Unsupported);
    }
    if packages.is_some() && (!cfg!(feature = "packages") || private.is_none()) {
        return Err(Error::Unsupported);
    }
    if workflows.is_some() && (!cfg!(feature = "workflow") || private.is_none()) {
        return Err(Error::Unsupported);
    }
    let images = images.as_deref();
    if mcp.is_some() && (!cfg!(feature = "mcp") || private.is_none()) {
        return Err(Error::Unsupported);
    }
    if images.is_some() && (private.is_none() || !cfg!(feature = "media")) {
        return Err(Error::Unsupported);
    }
    let profile = load(path)?;
    #[cfg(feature = "workflow")]
    let workflows = workflows
        .as_deref()
        .map(|s| workflow::load_settings(s, root, &profile))
        .transpose()?
        .flatten();
    if profile.preset == Preset::Blank || !profile.route.dialect.caps().tools {
        return Err(Error::Denied);
    }
    if let Some(private) = private {
        let state = Path::new(private)
            .canonicalize()
            .map_err(|_| Error::Unavailable)?;
        let project = Path::new(root)
            .canonicalize()
            .map_err(|_| Error::Unavailable)?;
        if state.starts_with(&project) || project.starts_with(&state) {
            return Err(Error::Denied);
        }
    }
    let (client, privacy) = connect(&profile)?;
    let actor = ActorId::new("operator")?;
    let prior = if let Some(store) = existing {
        store.pin_profile(&profile)?;
        if store.summary()?.phase == Phase::Review {
            return Err(Error::DeliveryUnknown);
        }
        Some(store)
    } else {
        None
    };
    let binding = if let Some(store) = &prior {
        let mut b = store.binding().clone();
        b.owner_generation = b.owner_generation.checked_add(1).ok_or(Error::Budget)?;
        b
    } else {
        Binding {
            thread_id: ThreadId::new(random_id("thread")?)?,
            session_id: SessionId::new(random_id("session")?)?,
            host: HostId::new("desktop")?,
            workspace: WorkspaceId::new("pending")?,
            provider: profile.provider.clone(),
            account: profile.account.clone(),
            profile: profile.id.clone(),
            owner_generation: 1,
        }
    };
    let write = private
        .filter(|_| profile.preset == Preset::Coding)
        .map(Path::new);
    let ws = Workspace::open(
        Path::new(root),
        write,
        binding,
        actor.clone(),
        privacy.clone(),
        vec![],
    )?;
    #[cfg(any(feature = "jobs", feature = "packages"))]
    let mut ws = ws;
    if let Some(policy) = policy {
        #[cfg(feature = "jobs")]
        ws.configure(crate::policy::load(
            Path::new(policy),
            Some(Path::new(root)),
        )?)?;
        #[cfg(not(feature = "jobs"))]
        {
            let _ = policy;
            return Err(Error::Unsupported);
        }
    }
    eprintln!(
        "Root {:?}, workspace {}. Writes {}. Each request requires approval.",
        root,
        ws.binding().workspace.as_str(),
        if ws.can_edit() { "ask" } else { "disabled" }
    );
    if let Some(path) = private {
        let store = if let Some(prior) = prior {
            if prior.binding().workspace != ws.binding().workspace {
                return Err(Error::WrongBinding);
            }
            let store = prior.claim(now(&client))?;
            if store.summary()?.phase == Phase::Review {
                return Err(Error::DeliveryUnknown);
            }
            store
        } else {
            let store = crate::database::open(path)?.create(&actor, ws.binding().clone())?;
            store.pin_profile(&profile)?;
            store
        };
        eprintln!("Session {}", store.id());
        #[cfg(feature = "packages")]
        let packages = if let Some(mode) = &packages {
            if profile.preset != Preset::Coding {
                return Err(Error::Denied);
            }
            Some(crate::packages::coding::Active::open(
                &store, &mut ws, mode, &privacy,
            )?)
        } else {
            None
        };
        #[cfg(feature = "media")]
        let images = images
            .map(|path| {
                if !ws.can_edit() {
                    return Err(Error::Denied);
                }
                crate::media::coding::Tools::open(path, &store)
            })
            .transpose()?;
        let registry = ws.registry();
        #[cfg(feature = "media")]
        let registry = {
            let mut map = registry;
            if let Some(m) = &images {
                m.register(&mut map);
            }
            map
        };
        let mut registry = registry;
        if profile.preset == Preset::Coding {
            store.context_tools(&mut registry)?
        }
        #[cfg(feature = "packages")]
        if let Some(active) = &packages {
            active.register(&mut registry)
        }
        let names = store
            .unsent_tools()?
            .unwrap_or_else(|| registry.into_keys().collect());
        let session = store.engine(names, 16)?;
        #[cfg(feature = "agents")]
        if agents.is_some() && profile.preset != Preset::Coding {
            return Err(Error::Denied);
        }
        let mut host = Host {
            #[cfg(feature = "agents")]
            agents: agents.map(|file| crate::agents::Launch {
                root: root.into(),
                private: path.into(),
                path: file.into(),
            }),
            store: Some(store.clone()),
            #[cfg(feature = "packages")]
            packages,
            #[cfg(feature = "workflow")]
            workflows,
            side,
            #[cfg(feature = "mcp")]
            mcp,
            #[cfg(feature = "mcp")]
            project: Path::new(root)
                .canonicalize()
                .map_err(|_| Error::Unavailable)?,

            history: false,
            #[cfg(feature = "media")]
            images,
            session,
            ws,
            client,
            privacy,
            actor,
            profile,
        };
        let result = tokio::task::LocalSet::new().block_on(&runtime()?, host.turn());
        let pool = store.db().budget();
        pool.sample();
        eprintln!(
            "Tracked peak {} bytes, session cursor {}",
            pool.stats().peak,
            store.cursor()?
        );
        return result;
    }
    let session = Session::new(
        Memory::new(1, 32 << 20),
        ws.binding().clone(),
        actor.clone(),
        ws.registry().into_keys().collect(),
        16,
    )?;
    let mut host = Host {
        #[cfg(feature = "agents")]
        agents: None,
        store: None,
        #[cfg(feature = "packages")]
        packages: None,
        #[cfg(feature = "workflow")]
        workflows: None,
        side,
        #[cfg(feature = "mcp")]
        mcp: None,
        #[cfg(feature = "mcp")]
        project: Path::new(root)
            .canonicalize()
            .map_err(|_| Error::Unavailable)?,

        history: false,
        #[cfg(feature = "media")]
        images: None,
        session,
        ws,
        client,
        privacy,
        actor,
        profile,
    };
    tokio::task::LocalSet::new().block_on(&runtime()?, host.turn())
}
struct Host<S> {
    #[cfg(feature = "agents")]
    agents: Option<crate::agents::Launch>,
    #[cfg(feature = "packages")]
    packages: Option<crate::packages::coding::Active>,
    #[cfg(feature = "workflow")]
    workflows: Option<antigem_flow::Policy>,
    #[cfg(feature = "mcp")]
    mcp: Option<String>,
    #[cfg(feature = "mcp")]
    project: std::path::PathBuf,
    #[cfg(feature = "media")]
    images: Option<crate::media::coding::Tools>,
    store: Option<SqlStore>,
    side: Option<String>,
    history: bool,
    session: Session<S>,
    ws: Workspace,
    client: Client,
    privacy: Privacy,
    actor: ActorId,
    profile: Profile,
}
impl<S: SessionStore> Host<S> {
    fn submit(&mut self, action: Action) -> Result<Receipt> {
        let b = self.session.binding();
        self.session.submit(
            &self.actor,
            &Command {
                schema_version: VERSION,
                client_request_id: RequestId::new(format!("action-{}", self.session.cursor()))?,
                expected_owner_generation: b.owner_generation,
                thread_id: b.thread_id.clone(),
                session_id: b.session_id.clone(),
                action,
            },
            now(&self.client),
        )
    }
    fn last(&self) -> Result<Event> {
        self.session
            .store()
            .page(PageRequest {
                owner_generation: self.session.binding().owner_generation,
                after: self.session.cursor().saturating_sub(1),
                limit: 1,
            })?
            .events
            .pop()
            .ok_or(Error::CursorGap)
    }
    async fn turn(&mut self) -> Result<()> {
        #[cfg(feature = "packages")]
        let imported = self
            .packages
            .as_mut()
            .map(|s| std::mem::take(&mut s.servers))
            .unwrap_or_default();
        #[cfg(all(feature = "mcp", not(feature = "packages")))]
        let imported = vec![];
        #[cfg(feature = "mcp")]
        let connections = if self.mcp.is_some() || !imported.is_empty() {
            if !self.ws.can_edit() {
                return Err(Error::Denied);
            }
            Some(
                crate::mcp::Connections::open(
                    self.mcp.as_deref(),
                    imported,
                    &self.project,
                    &self.profile,
                    &self.actor,
                    self.session.binding(),
                    &mut self.privacy,
                )
                .await?,
            )
        } else {
            None
        };
        #[cfg(feature = "agents")]
        let agents = if let Some(launch) = self.agents.take() {
            let s = self.store.as_ref().ok_or(Error::Unavailable)?;
            Some(launch.open(
                s.db(),
                Some((s, &self.profile, &self.ws)),
                None,
                &mut self.privacy,
            )?)
        } else {
            None
        };
        self.client = self.client.screened(&self.privacy)?;
        let panel = crate::side::Panel::new(
            &self.profile,
            &self.privacy,
            self.side.as_deref(),
            self.session.binding(),
            self.store.clone(),
        )?;
        let mut input = Input::new(
            self.ws.cancel_handle(),
            self.store.as_ref().map(|s| s.db().clone()),
            panel,
        );
        #[cfg(feature = "mcp")]
        {
            input.mcp = connections;
            input.store = self.store.clone();
        }
        #[cfg(feature = "agents")]
        {
            input.panel.tree = agents.as_ref().map(|p| p.c.clone());
            input.agents = agents;
        }
        let result = self.active_turn(&mut input).await;
        #[cfg(feature = "agents")]
        if let Some(panel) = &mut input.agents {
            panel
                .console(
                    &mut input.rx,
                    false,
                    result.is_err() || input.cancel.load(Ordering::Acquire),
                )
                .await?;
        }
        #[cfg(feature = "jobs")]
        for job in self.ws.shutdown_jobs() {
            eprintln!(
                "Job {} {:?}, exit {:?}",
                job.id.as_str(),
                job.state,
                job.code
            );
        }
        let event = if result == Err(Error::Cancelled) {
            Trigger::Cancel
        } else {
            Trigger::Finish
        };
        if let Err(e) = self.ws.filter(event, "") {
            eprintln!("Final hook failed {e}");
        }
        if result.is_ok() {
            input.panel.finish(&mut input.rx).await
        }
        result
    }
    async fn active_turn(&mut self, input: &mut Input) -> Result<()> {
        if self.session.state() == State::Ready {
            if self.session.request().is_some_and(|r| {
                !r.pairs.is_empty()
                    && (self.profile.route.dialect.caps().continuation
                        || r.pairs.iter().any(|pair| {
                            let name = &pair.call.name;
                            matches!(name.as_str(), "load_skill" | "search_skills")
                                || name.starts_with("mcp_")
                                || name.starts_with("agent_")
                                || name == "agents_list"
                                || matches!(
                                    name.as_str(),
                                    "antigem_tool_search"
                                        | "search_tools"
                                        | "describe_tools"
                                        | "call_tool"
                                )
                        }))
            }) {
                eprintln!(
                    "The provider or service authorization was volatile. Begin a fresh turn to avoid replaying stale tool history."
                );
                let run_id = self.last()?.run_id;
                self.submit(Action::Stop { run_id })?;
                return Err(Error::Interrupted);
            }
            let run = self.last()?.run_id;
            eprintln!("Unsent request restored. Review the payload before sending.");
            return self.drive_checked(input, run).await;
        }
        if let Some(store) = &self.store {
            let library = store.library(&self.privacy, now(&self.client).unix_ms);
            let (_, policy) = store.context_policy()?;
            if policy.memory.enabled()
                && policy.memory.mode != antigem_store::knowledge::Mode::ReadOnly
            {
                library.expire_due()?;
            }
            if policy.memory.extract {
                let conditions = antigem_store::knowledge::Conditions {
                    on_power: crate::memory::on_power(),
                    network_allowed: true,
                    privacy_allowed: true,
                };
                match library.extract_local(conditions) {
                    Ok(entries) if !entries.is_empty() => print_json(&entries)?,
                    Err(e) => eprintln!("Local extraction deferred {e}"),
                    _ => {}
                }
            }
            if self.session.cursor() > 0 {
                let window = store.window(antigem_store::Direction::Before, None, 12)?;
                eprintln!("Recent history on this host");
                print_json(&window)?;
                drop(window);
                self.history=input.prompt("Enter include to select eligible earlier history for review. Enter fresh to omit it.",&self.ws).await?=="include";
                if self.history {
                    store.compact_if_due(&self.privacy)?;
                }
            }
        }
        let queued = self
            .store
            .as_ref()
            .map(|s| s.next_queued())
            .transpose()?
            .flatten();
        let receipt = if let Some(mut command) = queued {
            let Action::Send {
                text,
                profile_revision,
            } = &mut command.action
            else {
                return Err(Error::InvalidMessage);
            };
            if *profile_revision != self.profile.revision {
                return Err(Error::RevisionConflict);
            }
            eprintln!("Queued selection {text:?}");
            if input.prompt("Enter include to submit this queued input for normal review. Anything else stops.",&self.ws).await?!="include"{return Err(Error::Cancelled)}
            let filtered = self.ws.filter(Trigger::Submit, text)?;
            if self.privacy.clean(&filtered) != *text {
                return Err(Error::RevisionConflict);
            }
            input.panel.committed(text, self.history);
            self.session
                .submit(&self.actor, &command, now(&self.client))?
        } else {
            let raw = input.prompt("Message ", &self.ws).await?;
            if raw.split_whitespace().next() == Some("/skill") {
                #[cfg(feature = "packages")]
                self.packages
                    .as_ref()
                    .ok_or(Error::Unavailable)?
                    .expand(&mut self.profile, &raw)?;
                #[cfg(not(feature = "packages"))]
                return Err(Error::Unsupported);
            }
            let text = self.privacy.clean(&self.ws.filter(Trigger::Submit, &raw)?);
            let receipt = self.submit(Action::Send {
                profile_revision: self.profile.revision,
                text: text.clone(),
            })?;
            input.panel.committed(&text, self.history);
            receipt
        };
        self.drive_checked(input, receipt.run_id).await
    }
    async fn drive_checked(&mut self, input: &mut Input, run_id: RunId) -> Result<()> {
        let result = self.drive(input, &run_id).await;
        if let Err(e) = result {
            if self.session.state() != State::Finished {
                if e == Error::Cancelled {
                    self.submit(Action::Stop { run_id })?;
                } else {
                    self.session.fail(e, now(&self.client))?;
                }
            }
        }
        result
    }
    async fn drive(&mut self, input: &mut Input, run: &RunId) -> Result<()> {
        let registry = self.ws.registry();
        #[cfg(feature = "media")]
        let registry = {
            let mut map = registry;
            if let Some(m) = &self.images {
                m.register(&mut map);
            }
            map
        };
        #[cfg(feature = "media")]
        let mut media_pending: Option<crate::media::coding::Pending> = None;
        let mut registry = registry;
        if let Some(store) = self
            .store
            .as_ref()
            .filter(|_| self.profile.preset == Preset::Coding)
        {
            store.context_tools(&mut registry)?;
        }
        #[cfg(feature = "packages")]
        if let Some(active) = &self.packages {
            active.register(&mut registry)
        }
        #[cfg(feature = "packages")]
        let mut package_pending: Option<crate::packages::coding::Pending> = None;
        #[cfg(feature = "agents")]
        let mut agent_pending = None;
        #[cfg(feature = "agents")]
        if let Some(p) = &input.agents {
            p.expose(&mut registry)?
        }
        let mut knowledge: Option<(
            antigem_native::workspace::ServiceReview,
            antigem_store::recall::Intent,
        )> = None;
        let addition = self.ws.filter(Trigger::Prepare, "")?;
        if !addition.trim().is_empty() {
            self.profile.sources.push(Source {
                id: "approved-hook".into(),
                kind: SourceKind::Guidance,
                enabled: true,
                required: true,
                revision: 1,
                text: Some(addition),
            });
        }
        #[cfg(feature = "mcp")]
        let mut remote: Option<crate::mcp::Pending> = None;
        #[cfg(feature = "mcp")]
        let mut surface = antigem_mcp::catalog::Surface::default();
        #[cfg(feature = "mcp")]
        let mut prefix: Option<antigem_mcp::prefix::Prefix> = None;
        #[cfg(feature = "workflow")]
        let mut resolved = None;
        #[cfg(feature = "workflow")]
        let mut flow_pending: Option<workflow::Pending> = None;
        let mut continuation = antigem_providers::wire::Continuation::default();
        loop {
            if input.cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            self.ws.check_grants()?;
            match self.session.state() {
                State::Ready => {
                    #[cfg(feature = "mcp")]
                    let mut deferred = vec![];
                    #[cfg(not(feature = "mcp"))]
                    let deferred = vec![];
                    #[cfg(feature = "mcp")]
                    if let Some(service) = &input.mcp {
                        for name in surface.schemas.keys() {
                            registry.remove(name);
                        }
                        surface = service.surface(&self.profile)?;
                        for (key, schema) in &surface.schemas {
                            if registry.insert(key.clone(), schema.clone()).is_some() {
                                return Err(Error::RequestConflict);
                            }
                        }
                        deferred = surface.deferred().cloned().collect();
                    }
                    #[cfg(feature = "workflow")]
                    let projected = if let Some(policy) = &self.workflows {
                        let (names, options) = workflow::project(policy, &registry)?;
                        resolved = Some(options);
                        Some(names)
                    } else {
                        None
                    };
                    #[cfg(feature = "workflow")]
                    let registry = projected.as_ref().unwrap_or(&registry);
                    #[cfg(not(feature = "workflow"))]
                    let registry = &registry;
                    #[cfg(feature = "workflow")]
                    let deferred = if let Some(policy) = &self.workflows {
                        deferred
                            .into_iter()
                            .filter(|key| {
                                policy.mode == antigem_flow::Mode::Hybrid
                                    && policy.direct.contains(key)
                            })
                            .collect()
                    } else {
                        deferred
                    };
                    self.session
                        .expose(registry.keys().cloned().collect(), deferred)?;
                    let request = self.session.request().ok_or(Error::Protocol)?;
                    self.ws.validate_disclosure(request)?;
                    let prep = Preparation {
                        privacy: &self.privacy,
                        schemas: registry,
                        grant_generation: self.session.binding().owner_generation,
                        now: self.client.now(),
                        credential_version: self.profile.credential.as_ref().map(|_| 1),
                    };
                    let (mut plan, report) = if let Some(store) = &self.store {
                        let selection = store.plan_context(
                            &prep,
                            &self.profile,
                            request,
                            antigem_store::context::SelectionOptions {
                                history: self.history,
                                now_ms: now(&self.client).unix_ms,
                                continuation: Some(&continuation),
                            },
                        )?;
                        print_json(&selection.report)?;
                        (selection.plan, Some(selection.report))
                    } else {
                        (
                            prep.with_options(
                                &self.profile,
                                request,
                                &self.session.store().budget(),
                                Some(&self.session.binding().session_id),
                                None,
                                Some(&continuation),
                            )?,
                            None,
                        )
                    };
                    if let Some(store) = &self.store {
                        store.db().spool(&mut plan)?;
                    }
                    #[cfg(feature = "mcp")]
                    if input.mcp.is_some() {
                        let projected = antigem_mcp::prefix::Prefix::capture(&plan)?;
                        if let Some(last) = prefix.as_ref() {
                            print_json(&last.compare(&projected)?)?
                        }
                        prefix = Some(projected);
                    }
                    print_json(&plan)?;
                    if plan.body().is_none() {
                        plan.payload().copy(std::io::stdout().lock())?;
                        println!();
                    }
                    if input.prompt("Review the destination and entire payload. Type send to authorize this transfer and its unknown cost. Anything else stops.",&self.ws).await?!="send"{return Err(Error::Cancelled)}
                    self.ws.validate_disclosure(request)?;
                    #[cfg(feature = "mcp")]
                    if let Some(service) = &input.mcp {
                        service.check(&surface)?
                    }
                    if let (Some(store), Some(report)) = (&self.store, &report) {
                        store.commit_disclosure(report, now(&self.client).unix_ms)?;
                    }
                    let auth =
                        plan.authorize(self.session.binding().owner_generation, self.client.now())?;
                    let outcome = input
                        .send(
                            &self.client,
                            auth,
                            &mut self.session,
                            &self.privacy,
                            &self.ws,
                        )
                        .await?;
                    if let Some(cost) = outcome.cost_micros {
                        eprintln!("Estimated charge in millionths of profile currency: {cost}");
                    }
                    continuation.extend(outcome.continuation)?;
                }
                State::Proposed => {
                    knowledge = None;
                    let call = self.session.proposed().ok_or(Error::Protocol)?;
                    #[cfg(feature = "agents")]
                    {
                        agent_pending = None;
                        if antigem_agents::tools::NAMES.contains(&call.name.as_str()) {
                            match input
                                .delegation(&mut self.ws, call, now(&self.client))
                                .await
                            {
                                Ok(mut p) => {
                                    self.session.review(&mut p.review, now(&self.client))?;
                                    agent_pending = Some(p);
                                }
                                Err(e) => {
                                    eprintln!("Delegation blocked {e}");
                                    self.session.review(&mut DenyAll, now(&self.client))?;
                                }
                            }
                            continue;
                        }
                    }
                    #[cfg(feature = "packages")]
                    {
                        package_pending = None;
                        if let Some(active) = self.packages.as_ref().filter(|_| {
                            matches!(call.name.as_str(), "load_skill" | "search_skills")
                        }) {
                            match active.prepare(call, &mut self.ws, now(&self.client)) {
                                Ok(mut op) => {
                                    self.session.review(&mut op.review, now(&self.client))?;
                                    package_pending = Some(op)
                                }
                                Err(e) => {
                                    eprintln!("Package unavailable {e}");
                                    self.session.review(&mut DenyAll, now(&self.client))?;
                                }
                            }
                            continue;
                        }
                    }
                    #[cfg(feature = "workflow")]
                    {
                        flow_pending = None;
                        if call.name == "execute_workflow" {
                            if let (Some(options), Some(store)) = (&resolved, &self.store) {
                                match workflow::Pending::prepare(
                                    &mut self.ws,
                                    store,
                                    options,
                                    call,
                                    &self.privacy,
                                    now(&self.client),
                                ) {
                                    Ok(mut pending) => {
                                        self.session
                                            .review(&mut pending.review, now(&self.client))?;
                                        flow_pending = Some(pending)
                                    }
                                    Err(e) => {
                                        eprintln!("Workflow unavailable {e}");
                                        self.session.review(&mut DenyAll, now(&self.client))?;
                                    }
                                }
                            } else {
                                self.session.review(&mut DenyAll, now(&self.client))?;
                            }
                            continue;
                        }
                    }
                    #[cfg(feature = "mcp")]
                    if let Some(service) =
                        input.mcp.as_ref().filter(|_| crate::mcp::name(&call.name))
                    {
                        remote = None;
                        match service.review(&surface, &mut self.ws, call, now(&self.client)) {
                            Ok(mut op) => {
                                self.session.review(&mut op.review, now(&self.client))?;
                                remote = Some(op)
                            }
                            Err(e) => {
                                eprintln!("MCP operation unavailable or revoked {e}");
                                self.session.review(&mut DenyAll, now(&self.client))?;
                            }
                        }
                        continue;
                    }
                    #[cfg(feature = "mcp")]
                    {
                        remote = None;
                    }
                    if let Some(store) = self
                        .store
                        .as_ref()
                        .filter(|_| antigem_store::recall::handles(&call.name))
                    {
                        let now = now(&self.client);
                        match self.ws.review_service(call, now).and_then(|mut review| {
                            let intent = store
                                .library(&self.privacy, now.unix_ms)
                                .review_tool(review.call(), &self.profile.model)?;
                            review.describe(intent.preview().into())?;
                            Ok((review, intent))
                        }) {
                            Ok((mut review, intent)) => {
                                self.session.review(&mut review, now)?;
                                knowledge = Some((review, intent));
                            }
                            Err(e) => {
                                eprintln!("Context operation blocked {e}");
                                self.session.review(&mut DenyAll, now)?;
                            }
                        }
                        continue;
                    }
                    #[cfg(feature = "media")]
                    if let Some(images) = &self.images {
                        media_pending = None;
                        let call = self.session.proposed().ok_or(Error::Protocol)?;
                        if images.handles(&call.name) {
                            match self
                                .ws
                                .review_service(call, now(&self.client))
                                .and_then(|r| images.propose(call, r))
                            {
                                Ok(mut pending) => {
                                    self.session
                                        .review(&mut pending.review, now(&self.client))?;
                                    media_pending = Some(pending);
                                }
                                Err(e) => {
                                    eprintln!("Image proposal blocked {e}");
                                    self.session.review(&mut DenyAll, now(&self.client))?;
                                }
                            }
                            continue;
                        }
                    }
                    self.session.review(&mut self.ws, now(&self.client))?;
                    if let Data::ToolResultReady { status, content } = self.last()?.data {
                        eprintln!("Tool {status:?} {content:?}");
                    }
                }
                State::Authorized => {
                    #[cfg(feature = "agents")]
                    if let Some(p) = agent_pending.take() {
                        let permit = self.session.begin(now(&self.client))?;
                        let (status, text) = match input
                            .execute_agent(p, &mut self.ws, &permit, now(&self.client))
                            .await
                        {
                            Ok(v) => (Status::Success, v),
                            Err(e) => (Status::Blocked, e.to_string()),
                        };
                        self.session
                            .finish(permit, status, text, None, now(&self.client))?;
                        continue;
                    }
                    #[cfg(feature = "packages")]
                    if let Some(pending) = package_pending.take() {
                        let permit = self.session.begin(now(&self.client))?;
                        let (status, content) = match self
                            .packages
                            .as_ref()
                            .ok_or(Error::Unavailable)?
                            .execute(pending, &mut self.ws, &permit, now(&self.client))
                        {
                            Ok(text) => (Status::Success, text),
                            Err(e) => (Status::Blocked, e.to_string()),
                        };
                        self.session
                            .finish(permit, status, content, None, now(&self.client))?;
                        continue;
                    }
                    #[cfg(feature = "workflow")]
                    if let Some(pending) = flow_pending.take() {
                        let permit = self.session.begin(now(&self.client))?;
                        let store = self.store.as_ref().ok_or(Error::Unavailable)?;
                        let mut scope = self.ws.enter_workflow(&permit, now(&self.client))?;
                        let mut runner = workflow::Runner {
                            store,
                            ws: &mut scope,
                            client: &self.client,
                            input: workflow::Controller::Terminal(input),
                            privacy: &self.privacy,
                            #[cfg(feature = "mcp")]
                            surface: &surface,
                        };
                        let (status, content) = match runner.execute(pending, &permit).await {
                            Ok(v) => v,
                            Err(Error::DeliveryUnknown) => (
                                Status::Uncertain,
                                "Workflow requires review. Inspect recorded steps.".to_string(),
                            ),
                            Err(e) => (Status::Blocked, e.to_string()),
                        };
                        eprintln!("Workflow {status:?} {content:?}");
                        self.session
                            .finish(permit, status, content, None, now(&self.client))?;
                        if status == Status::Uncertain {
                            return Err(Error::DeliveryUnknown);
                        }
                        continue;
                    }
                    #[cfg(feature = "mcp")]
                    if let Some(action) = remote.take() {
                        let permit = self.session.begin(now(&self.client))?;
                        let service = input.mcp.as_ref().ok_or(Error::Unavailable)?.clone();
                        let result = {
                            let run = service.execute(
                                action,
                                &mut self.ws,
                                &permit,
                                now(&self.client),
                                self.store.as_ref(),
                            );
                            tokio::pin!(run);
                            loop {
                                tokio::select! {
                                    outcome=&mut run=>break outcome,
                                    text=input.rx.recv()=>{
                                        let Some(text)=text else{break Err(Error::DeliveryUnknown)};
                                        if input.panel.handle(&text){continue}
                                        match service.control(&text,self.store.as_ref()){
                                            Ok(true)=>{}
                                            Ok(false)=>eprintln!("Use stop to cancel the MCP operation."),
                                            Err(Error::Cancelled)=>break Err(Error::DeliveryUnknown),
                                            Err(e)=>eprintln!("MCP control failed {e}"),
                                        }
                                    }
                                }
                            }
                        };
                        let (status, content) = match result {
                            Ok(v) => v,
                            Err(Error::DeliveryUnknown) => {
                                (Status::Uncertain, "MCP delivery uncertain".to_owned())
                            }
                            Err(e) => (Status::Blocked, e.to_string()),
                        };
                        eprintln!("MCP {status:?} {content:?}");
                        self.session
                            .finish(permit, status, content, None, now(&self.client))?;
                        if status == Status::Uncertain {
                            return Err(Error::DeliveryUnknown);
                        }
                        continue;
                    }
                    if let Some((review, intent)) = knowledge.take() {
                        let store = self.store.as_ref().ok_or(Error::Unavailable)?;
                        let permit = self.session.begin(now(&self.client))?;
                        let result = self
                            .ws
                            .authorize_service(review, &permit, now(&self.client))
                            .and_then(|call| {
                                store
                                    .library(&self.privacy, now(&self.client).unix_ms)
                                    .execute_tool(intent, &call)
                            });
                        let (status, content) = match result {
                            Ok(value) => (Status::Success, value),
                            Err(e) => (Status::Blocked, e.to_string()),
                        };
                        eprintln!("Context tool {status:?} {content:?}");
                        self.session
                            .finish(permit, status, content, None, now(&self.client))?;
                        if store.check_chain() == Err(Error::RevisionConflict) {
                            eprintln!(
                                "A disclosure was revoked. Start a fresh turn to select the current context."
                            );
                            self.submit(Action::Stop {
                                run_id: run.clone(),
                            })?;
                            return Ok(());
                        }
                        continue;
                    }
                    #[cfg(feature = "media")]
                    if let Some(pending) = media_pending.take() {
                        self.images
                            .as_ref()
                            .ok_or(Error::Unavailable)?
                            .execute(
                                pending,
                                &mut self.session,
                                &mut self.ws,
                                || now(&self.client),
                                &mut input.rx,
                                &mut input.panel,
                            )
                            .await?;
                        continue;
                    }
                    let result = self.ws.perform(&mut self.session, || now(&self.client))?;
                    eprintln!(
                        "Tool {:?} {}. Checkpoint {:?}",
                        result.status, result.content, result.checkpoint
                    );
                    if result.status == Status::Uncertain {
                        return Err(Error::DeliveryUnknown);
                    }
                }
                State::Waiting(decision_id) => {
                    let event = self.last()?;
                    let (prompt, edit) = match event.data {
                        Data::QuestionPending { question, .. } => {
                            eprintln!("Model question {question:?}");
                            ("Enter an answer or stop.", false)
                        }
                        Data::ApprovalPending {
                            host,
                            preview,
                            actor,
                            expires_ms,
                            ..
                        } => {
                            eprintln!(
                                "Action on {} for {}. Expires at Unix ms {expires_ms}.\n{}",
                                host.as_str(),
                                actor.as_str(),
                                preview.replace("\r\n", "\\r\n")
                            );
                            (
                                "Enter approve to authorize exactly this action, deny to reject, or stop.",
                                true,
                            )
                        }
                        _ => return Err(Error::Protocol),
                    };
                    let answer = tokio::time::timeout(
                        Duration::from_millis(self.ws.approval_ms()),
                        input.prompt(prompt, &self.ws),
                    )
                    .await
                    .map_err(|_| Error::Expired)??;
                    let action = if edit {
                        Action::Decide {
                            run_id: run.clone(),
                            decision_id,
                            allow: answer == "approve",
                        }
                    } else {
                        Action::Answer {
                            run_id: run.clone(),
                            decision_id,
                            text: self.privacy.clean(&answer),
                        }
                    };
                    let denied = matches!(&action, Action::Decide { allow: false, .. });
                    self.submit(action)?;
                    if denied {
                        if let Some((_, intent)) = knowledge.take() {
                            self.store
                                .as_ref()
                                .ok_or(Error::Unavailable)?
                                .library(&self.privacy, now(&self.client).unix_ms)
                                .refuse_tool(intent)?;
                        }
                    }
                }
                State::Finished => return Ok(()),
                _ => return Err(Error::Protocol),
            }
        }
    }
}
