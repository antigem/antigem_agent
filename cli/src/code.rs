//! Interactive host. Local effects and provider disclosures have separate gates.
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
    db: Option<antigem_store::Database>,
    rx: mpsc::Receiver<String>,
    cancel: Arc<AtomicBool>,
}
impl Input {
    fn new(cancel: Arc<AtomicBool>, db: Option<antigem_store::Database>) -> Self {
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
        Self { rx, cancel, db }
    }
    fn control(&self, value: &str, workspace: &Workspace) -> Result<bool> {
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
        let run = client.run(
            auth,
            &id,
            session.binding().owner_generation,
            limit,
            &mut rx,
            |notice| {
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
                result=&mut run=>{
                    let outcome=result?;
                    eprintln!("\nDelivery {:?}, {} attempts in {} ms",outcome.delivery,outcome.attempts,outcome.elapsed_ms);
                    return outcome.error.map_or(Ok(outcome),Err)
                }
                text=self.rx.recv(),if !stopping=>{
                    if let Some(value)=text.as_deref(){
                        match self.control(value,workspace){Ok(true)=>continue,Err(e)=>{eprintln!("Settings unavailable {e}");continue},_=>{}}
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
    }
}
pub fn open(
    path: &str,
    root: &str,
    private: Option<&str>,
    policy: Option<&str>,
    images: Option<&str>,
) -> Result<()> {
    launch(path, root, private, None, policy, images)
}
pub fn resume(
    private: &str,
    id: &str,
    path: &str,
    root: &str,
    policy: Option<&str>,
    images: Option<&str>,
) -> Result<()> {
    let store =
        crate::database::open(private)?.attach(&ActorId::new("operator")?, &SessionId::new(id)?)?;
    launch(path, root, Some(private), Some(store), policy, images)
}
fn launch(
    path: &str,
    root: &str,
    private: Option<&str>,
    existing: Option<SqlStore>,
    policy: Option<&str>,
    images: Option<&str>,
) -> Result<()> {
    if images.is_some() && (private.is_none() || !cfg!(feature = "media")) {
        return Err(Error::Unsupported);
    }
    let mut profile = load(path)?;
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
    #[cfg(feature = "jobs")]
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
        let session = store.engine(registry.into_keys().collect(), 16)?;
        if session.cursor() > 0 && session.state() != State::Ready {
            let window = store.window(antigem_store::Direction::Before, None, 12)?;
            eprintln!("Recent history on this host");
            print_json(&window)?;
            let mut tail = Vec::new();
            let mut total = 0;
            for message in window.messages.iter().rev() {
                if !matches!(message.role.as_str(), "user" | "assistant") || message.truncated {
                    continue;
                }
                total += message.preview.len();
                if total > 32768 {
                    break;
                }
                tail.push(format!("{}: {}", message.role, message.preview));
            }
            if !tail.is_empty()
                && line(
                    "Enter include to add recent user and assistant text to your preview. Enter fresh to omit it.",
                )? == "include"
            {
                tail.reverse();
                profile.sources.push(Source {
                    id: "prior-transcript".into(),
                    kind: SourceKind::History,
                    enabled: true,
                    required: true,
                    revision: session.cursor(),
                    text: Some(tail.join("\n")),
                });
            }
        }
        let mut host = Host {
            db: Some(store.db().clone()),
            #[cfg(feature = "media")]
            images,
            session,
            ws,
            client,
            privacy,
            actor,
            profile,
        };
        let result = runtime()?.block_on(host.turn());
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
        db: None,
        #[cfg(feature = "media")]
        images: None,
        session,
        ws,
        client,
        privacy,
        actor,
        profile,
    };
    runtime()?.block_on(host.turn())
}
struct Host<S> {
    #[cfg(feature = "media")]
    images: Option<crate::media::coding::Tools>,
    db: Option<antigem_store::Database>,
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
        let result = self.active_turn().await;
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
        result
    }
    async fn active_turn(&mut self) -> Result<()> {
        if self.session.state() == State::Ready {
            if self.profile.route.dialect.caps().continuation
                && self.session.request().is_some_and(|r| !r.pairs.is_empty())
            {
                eprintln!(
                    "The prior provider state is volatile. Begin a new reviewed turn to avoid replaying unsigned tool history."
                );
                let run_id = self.last()?.run_id;
                self.submit(Action::Stop { run_id })?;
                return Err(Error::Interrupted);
            }
            let run = self.last()?.run_id;
            eprintln!("Unsent request restored. Review the payload before sending.");
            let mut input = Input::new(self.ws.cancel_handle(), self.db.clone());
            return self.drive(&mut input, &run).await;
        }
        let text = self.ws.filter(Trigger::Submit, &line("Message")?)?;
        let receipt = self.submit(Action::Send {
            profile_revision: self.profile.revision,
            text: self.privacy.clean(&text),
        })?;
        let mut input = Input::new(self.ws.cancel_handle(), self.db.clone());
        let result = self.drive(&mut input, &receipt.run_id).await;
        if let Err(e) = result {
            if self.session.state() != State::Finished {
                if e == Error::Cancelled {
                    self.submit(Action::Stop {
                        run_id: receipt.run_id,
                    })?;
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
        let mut continuation = antigem_providers::wire::Continuation::default();
        loop {
            if input.cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            match self.session.state() {
                State::Ready => {
                    let request = self.session.request().ok_or(Error::Protocol)?;
                    self.ws.validate_disclosure(request)?;
                    let mut plan = Preparation {
                        privacy: &self.privacy,
                        schemas: &registry,
                        grant_generation: self.session.binding().owner_generation,
                        now: self.client.now(),
                        credential_version: self.profile.credential.as_ref().map(|_| 1),
                    }
                    .with_options(
                        &self.profile,
                        request,
                        &self.session.store().budget(),
                        Some(&self.session.binding().session_id),
                        None,
                        Some(&continuation),
                    )?;
                    if let Some(db) = &self.db {
                        db.spool(&mut plan)?;
                    }
                    print_json(&plan)?;
                    if plan.body().is_none() {
                        plan.payload().copy(std::io::stdout().lock())?;
                        println!();
                    }
                    if input.prompt("Review the destination and entire payload. Type send to authorize this transfer and its unknown cost. Anything else stops.",&self.ws).await?!="send"{return Err(Error::Cancelled)}
                    self.ws.validate_disclosure(request)?;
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
                    self.submit(action)?;
                }
                State::Finished => return Ok(()),
                _ => return Err(Error::Protocol),
            }
        }
    }
}
