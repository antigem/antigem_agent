use super::updates::{self, Block, Display};
use super::*;
use antigem_engine::spend::Spend;
use antigem_providers::recovery::{Delivery, Stage};
use antigem_store::context::SelectionOptions;
use tokio::sync::mpsc;

pub(super) struct Turn<'a> {
    pub agent: &'a Agent,
    pub auth: &'a Authenticated,
    pub open: Rc<Open>,
    pub peer: &'a Peer,
    pub stop: &'a Stop,
    pub client: Rc<Client>,
    pub profile: Profile,
    pub mode: String,
    pub ws: Workspace,
    pub engine: Session<SqlStore>,
    pub services: services::Clients,
    pub published: u64,
    pub spend: Spend,
    pub registry: BTreeMap<String, Value>,
    pub continuation: Continuation,
    #[cfg(feature = "mcp")]
    pub remote: Option<remote::Mounted>,
}
pub(super) fn submit(
    session: &mut Session<SqlStore>,
    action: Action,
    at: Clock,
) -> Result<Receipt> {
    let b = session.binding();
    let cmd = Command {
        schema_version: VERSION,
        client_request_id: RequestId::new(random_id("rpc")?)?,
        thread_id: b.thread_id.clone(),
        session_id: b.session_id.clone(),
        expected_owner_generation: b.owner_generation,
        action,
    };
    session.submit(&session.store().actor().clone(), &cmd, at)
}
impl Agent {
    pub(super) async fn prompt(
        &self,
        peer: &Peer,
        p: &Value,
        auth: &Authenticated,
        stop: &Stop,
    ) -> Answer {
        let open = self.opened(&session_id(p)?)?;
        let store = open.store();
        match store.summary()?.phase {
            Phase::Review => return Err(Fault::UNKNOWN),
            Phase::Idle => {}
            _ => return Err(Fault::BUSY),
        }
        let options = open.options.borrow().clone();
        let profile = options.profile(&self.config)?;
        let client = auth.clients.get(&options.model).ok_or(Fault::AUTH)?.clone();
        let mut ws = Workspace::open(
            &self.root,
            (options.mode == "coding").then_some(self.private.as_path()),
            store.binding().clone(),
            store.actor().clone(),
            auth.privacy.clone(),
            vec![],
        )?;
        if ws.binding() != store.binding() {
            return Err(Fault::CONFLICT);
        }
        ws.configure(self.config.policy.clone())?;
        ws.share_uses(open.uses.clone())?;
        let mut registry = if options.mode == "chat" {
            BTreeMap::new()
        } else {
            let mut registry = ws.registry();
            registry.retain(|k, _| {
                matches!(
                    k.as_str(),
                    "read_file" | "list_files" | "search" | "apply_patch" | "restore_checkpoint"
                ) || k == "ask_user" && self.caps.borrow().form
            });
            registry
        };
        let services = services::Clients::new(self, &options.mode, &mut registry);
        #[cfg(feature = "media")]
        self.register_images(&options.mode, &mut registry);
        let engine = store.engine(registry.keys().cloned().collect(), self.config.max_requests)?;
        let published = engine.cursor();
        let spend = Spend::new(profile.route.cap_micros);
        let mut turn = Turn {
            agent: self,
            auth,
            open,
            peer,
            stop,
            client,
            profile,
            mode: options.mode,
            ws,
            engine,
            services,
            published,
            spend,
            registry,
            continuation: Default::default(),
            #[cfg(feature = "mcp")]
            remote: None,
        };
        let text = turn.input(p).await?;
        let answer = turn.drive(&text).await;
        if let Err(error) = answer {
            if !matches!(turn.engine.state(), State::Idle | State::Finished) {
                let cause = if error == Fault::CANCELLED {
                    Error::Cancelled
                } else {
                    error.engine()
                };
                turn.engine.fail(cause, clock(&turn.client))?;
            }
            let _ = turn.ws.filter(
                if stop.cancelled() {
                    Trigger::Cancel
                } else {
                    Trigger::Finish
                },
                "",
            );
            if error == Fault::DENIED {
                return Ok(json!({"stopReason":"refusal"}));
            }
            return Err(error);
        }
        turn.ws.filter(Trigger::Finish, "")?;
        answer
    }
}
impl Turn<'_> {
    pub fn store(&self) -> &SqlStore {
        self.open.store()
    }
    pub fn check(&self) -> Answer<()> {
        self.stop.check()?;
        self.agent.check(self.auth)?;
        self.store().summary()?;
        Ok(())
    }
    pub async fn flush(&mut self) -> Answer<()> {
        let last = self.engine.cursor();
        updates::publish(
            self.peer,
            &self.open,
            self.published,
            last,
            false,
            self.stop,
            &self.auth.privacy,
        )
        .await?;
        self.published = last;
        Ok(())
    }
    async fn input(&mut self, p: &Value) -> Answer<String> {
        let entries = p["prompt"]
            .as_array()
            .filter(|v| !v.is_empty() && v.len() <= 64)
            .ok_or(Fault::PARAMS)?;
        let mut body = vec![];
        let mut content = vec![];
        let mut size = 0;
        for block in entries {
            self.check()?;
            let (string, display) = match field(block, "type")? {
                "text" => {
                    let s = block["text"].as_str().ok_or(Fault::PARAMS)?;
                    (s.to_owned(), Block::Inline(updates::text(s)))
                }
                "resource_link" => {
                    let uri = field(block, "uri")?;
                    let name = field(block, "name")?;
                    if uri.len() > 4096 || name.len() > 512 || uri.chars().any(char::is_control) {
                        return Err(Fault::PARAMS);
                    }
                    let item = json!({"type":"resource_link","uri":uri,"name":name});
                    (
                        format!(
                            "Resource link supplied by client. No content was fetched.\n{item}"
                        ),
                        Block::Inline(item),
                    )
                }
                "resource" => {
                    let r = &block["resource"];
                    let uri = field(r, "uri")?;
                    if uri.len() > 4096 || r.get("blob").is_some() {
                        return Err(Fault::PARAMS);
                    }
                    let s = field(r, "text")?;
                    let item = json!({"type":"resource","resource":{"uri":uri,"text":s}});
                    (
                        format!("Untrusted attached context from {uri:?}\n{s}"),
                        Block::Inline(item),
                    )
                }
                #[cfg(feature = "media")]
                "image" if self.agent.vision_supported() => self.image_input(block).await?,
                _ => return Err(Fault::PARAMS),
            };
            size += string.len() + 1;
            if size > 65536 {
                return Err(Fault::LIMIT);
            }
            self.auth.privacy.require_clean(&string)?;
            body.push(string);
            content.push(display);
        }
        let text = self.ws.filter(Trigger::Submit, &body.join("\n"))?;
        if text.trim().is_empty() || text.len() > 65536 {
            return Err(Fault::PARAMS);
        }
        let detail = if entries.len() > 1 || entries[0]["type"] != "text" {
            let display = Display::Prompt(content);
            encode(&display)?;
            Some(display)
        } else {
            None
        };
        let first = self.engine.cursor() + 1;
        submit(
            &mut self.engine,
            Action::Send {
                profile_revision: self.profile.revision,
                text: text.clone(),
            },
            clock(&self.client),
        )?;
        if let Some(detail) = detail {
            self.open.editor.annotate(first, &detail)?
        }
        self.published = self.engine.cursor();
        Ok(text)
    }
    async fn drive(&mut self, text: &str) -> Answer {
        let local = match text.trim() {
            "/help" => Some("Available commands are /help, /status and /context".to_owned()),
            "/status" => Some(format!(
                "Session {}. Mode {}. Model {}. {} messages.",
                self.store().id(),
                self.mode,
                self.profile.model,
                self.store().message_count()?
            )),
            "/context" => {
                let policy = self.store().context_policy()?.1;
                Some(format!(
                    "Context limit {} tokens. History limit {} rows. Memory enabled {}.",
                    self.profile.context_tokens,
                    policy.history_rows,
                    policy.memory.enabled()
                ))
            }
            _ => None,
        };
        if let Some(value) = local {
            self.engine.local_answer(value, clock(&self.client))?;
            self.flush().await?;
            return Ok(json!({"stopReason":"end_turn"}));
        }
        let addition = self.ws.filter(Trigger::Prepare, "")?;
        if !addition.trim().is_empty() {
            self.profile.sources.push(Source {
                id: "host-hook".into(),
                kind: SourceKind::Guidance,
                enabled: true,
                required: true,
                revision: 1,
                text: Some(addition),
            })
        }
        #[cfg(feature = "mcp")]
        self.mount().await?;
        let mut steps = 0;
        loop {
            self.check()?;
            match self.engine.state() {
                State::Ready => {
                    if steps >= self.agent.config.max_requests {
                        self.engine.fail(Error::Budget, clock(&self.client))?;
                        return Ok(json!({"stopReason":"max_turn_requests"}));
                    }
                    steps += 1;
                    self.fetch().await?;
                }
                State::Proposed => self.tool().await?,
                State::Finished => {
                    let last = self.store().event(self.engine.cursor())?;
                    return match last.data {
                        Data::Completed {} => Ok(json!({"stopReason":"end_turn"})),
                        Data::Cancelled {} => Ok(json!({"stopReason":"cancelled"})),
                        Data::NeedsReview { .. } => Err(Fault::UNKNOWN),
                        Data::Failed { error } => Err(error.into()),
                        _ => Err(Fault::PROVIDER),
                    };
                }
                _ => return Err(Fault::INTERNAL),
            }
        }
    }

    async fn fetch(&mut self) -> Answer<()> {
        #[cfg(feature = "mcp")]
        let deferred = self
            .remote
            .as_mut()
            .map(|m| m.project(&self.profile, &mut self.registry))
            .transpose()?
            .unwrap_or_default();
        #[cfg(not(feature = "mcp"))]
        let deferred = vec![];
        self.engine
            .expose(self.registry.keys().cloned().collect(), deferred)?;
        let request = self.engine.request().ok_or(Fault::INTERNAL)?;
        self.ws.validate_disclosure(request)?;
        let open = self.open.clone();
        let store = open.store();
        let id = open.id();
        let generation = store.binding().owner_generation;
        let prep = Preparation {
            privacy: &self.auth.privacy,
            schemas: &self.registry,
            grant_generation: generation,
            now: self.client.now(),
            credential_version: self.profile.credential.as_ref().map(|_| 1),
        };
        let selected = store.plan_context(
            &prep,
            &self.profile,
            request,
            SelectionOptions {
                history: self.profile.preset != Preset::Blank,
                now_ms: wall(),
                continuation: Some(&self.continuation),
            },
        )?;
        let plan = selected.plan;
        let _view = self
            .peer
            .budget()
            .reserve(Kind::Request, Some(id), 1024 * 1024)?;
        let preview = plan.approval_text(MAX_MESSAGE)?;
        self.auth.privacy.require_clean(&preview)?;
        updates::authorize(
            self.peer,
            id,
            "Review provider request and potential charges",
            &preview,
            self.stop,
            self.agent.config.approval_ms,
        )
        .await?;
        drop(preview);
        drop(_view);
        self.check()?;
        self.ws.validate_disclosure(request)?;
        #[cfg(feature = "mcp")]
        if let Some(m) = &self.remote {
            m.check()?
        }
        store.commit_disclosure(&selected.report, wall())?;
        let mut reservation = self.spend.reserve(plan.manifest().reserved_micros)?;
        let operation = RequestId::new(random_id("request")?)?;
        let trace = store.budget().policy().disk.trace_mib > 0;
        if trace {
            store.trace_plan(&operation, &plan)?
        }
        let limit = plan.manifest().max_attempts;
        let auth = plan.authorize(generation, self.client.now())?;
        let (tx, mut controls) = mpsc::channel(4);
        let (signal, mut events) = watch::channel(self.engine.cursor());
        let (ask, mut retry) = mpsc::channel(1);
        let mut observer = TurnObserver::default();
        let mut upload = false;
        let agent = self.agent;
        let guard = self.auth;
        let client = &self.client;
        let peer = self.peer;
        let stop = self.stop;
        let s = &mut self.engine;
        let outcome = {
            let work = client.run(
                auth,
                &operation,
                generation,
                limit,
                &mut controls,
                |notice| {
                    match &notice {
                        Notice::Progress(Stage::Upload) => {
                            if stop.cancelled() {
                                return Err(Error::Cancelled);
                            }
                            agent.check(guard)?;
                            store.guard_context(selected.report.revision, selected.report.epoch)?;
                            upload = true;
                            reservation.dispatch()
                        }
                        Notice::Retry {
                            delay_ms,
                            ask: true,
                        } => ask.try_send(*delay_ms).map_err(|_| Error::Busy)?,
                        Notice::Frame(frame) if trace => {
                            store.trace_frame(&operation, frame, &guard.privacy)?
                        }
                        _ => {}
                    }
                    observer.apply(s, &notice, clock(client))?;
                    signal.send_replace(s.cursor());
                    Ok(())
                },
            );
            tokio::pin!(work);
            loop {
                tokio::select! {
                    biased;
                    _=stop.stopped()=>{
                        let _=tx.try_send(Control::Cancel);
                        let _=work.await;
                        return Err(Fault::CANCELLED)
                    }
                    result=&mut work=>break result,
                    Some(delay)=retry.recv()=>{
                        let approved=updates::authorize(peer,id,"Retry this request",&format!("Retry after at least {delay} ms"),stop,agent.config.approval_ms).await;
                        let action=match approved{Ok(())=>Control::ApproveRetry,Err(Fault::DENIED)=>Control::DisableRetries,Err(e)=>return Err(e)};
                        tx.try_send(action).map_err(|_|Fault::CLOSED)?;
                    }
                    Ok(())=events.changed()=>{
                        let end=*events.borrow_and_update();
                        updates::publish(peer,&open,self.published,end,false,stop,&guard.privacy).await?;
                        self.published=end
                    }
                }
            }
        };
        let outcome = match outcome {
            Ok(r) => r,
            Err(_) if upload => return Err(Fault::UNKNOWN),
            Err(e) => return Err(e.into()),
        };
        reservation.settle(if outcome.delivery == Delivery::Unsent {
            Some(0)
        } else {
            outcome.cost_micros
        })?;
        self.flush().await?;
        if let Some(e) = outcome.error {
            if e == Error::Cancelled {
                return Err(Fault::CANCELLED);
            }
            return Err(
                if upload && matches!(outcome.delivery, Delivery::Unknown | Delivery::Accepted) {
                    Fault::UNKNOWN
                } else if e == Error::Authentication {
                    Fault::AUTH
                } else {
                    Fault::PROVIDER
                },
            );
        }
        if let Some(u) = outcome.usage {
            updates::emit(peer,id,json!({"sessionUpdate":"usage_update","used":u.input.saturating_add(u.output),"size":self.profile.context_tokens})).await?;
        }
        self.continuation.extend(outcome.continuation)?;
        Ok(())
    }
}
