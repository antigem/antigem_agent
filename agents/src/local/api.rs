use super::*;
pub(super) struct Worker<'a> {
    pub store: SqlStore,
    pub workspace: Workspace,
    pub client: &'a Client,
    pub privacy: &'a Privacy,
    pub role: &'a Role,
    pub profile: Profile,
    pub services: Option<Box<dyn Surface>>,
}
type Engine = Session<SqlStore>;
enum Pending {
    Native,
    Delegation(Box<ServiceReview>, Box<tools::Review>),
    Service(Box<dyn Prepared>),
}
fn clock(run: &Run, client: &Client) -> Clock {
    Clock {
        unix_ms: run.now(),
        monotonic_ms: client.now(),
    }
}
fn submit(session: &mut Engine, action: Action, now: Clock) -> Result<antigem_contract::Receipt> {
    let b = session.binding();
    let command = Command {
        schema_version: VERSION,
        client_request_id: RequestId::new(random_id("cmd")?)?,
        expected_owner_generation: b.owner_generation,
        thread_id: b.thread_id.clone(),
        session_id: b.session_id.clone(),
        action,
    };
    session.submit(&session.store().actor().clone(), &command, now)
}
impl Worker<'_> {
    fn registry(&mut self) -> Result<Schemas> {
        let mut schema = self.workspace.registry();
        if !self.role.children.is_empty() {
            schema.extend(tools::schemas())
        }
        schema.retain(|k, _| self.role.tools.contains(k));
        if let Some(s) = &mut self.services {
            s.project(&mut schema)?
        }
        if !self.role.has_workflow() && !self.role.tools.iter().all(|k| schema.contains_key(k)) {
            return Err(Error::Unsupported);
        }
        Ok(schema)
    }
    pub async fn drive(
        &mut self,
        run: &mut Run,
        task: &str,
        findings: &mut Findings,
    ) -> Result<()> {
        let names = self.registry()?.into_keys().collect();
        let mut session = self.store.engine(names, self.role.max_requests)?;
        if session.state() == Phase::Idle {
            submit(
                &mut session,
                Action::Send {
                    profile_revision: self.profile.revision,
                    text: task.to_owned(),
                },
                clock(run, self.client),
            )?;
        } else if session
            .request()
            .is_none_or(|q| q.text != task || !q.pairs.is_empty())
        {
            return Err(Error::WrongBinding);
        }
        let result = self.turn(&mut session, run, findings).await;
        if let Err(e) = result {
            if !matches!(session.state(), Phase::Finished | Phase::Idle) {
                session.fail(e, clock(run, self.client))?;
            }
            let _ = self.workspace.filter(
                if e == Error::Cancelled {
                    Trigger::Cancel
                } else {
                    Trigger::Finish
                },
                "",
            );
            return Err(e);
        }
        findings.summary = self.workspace.filter(Trigger::Finish, &findings.summary)?;
        if self.role.output == Output::Structured {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Sections {
                summary: String,
                evidence: Vec<String>,
                risks: Vec<String>,
            }
            let parsed: Sections = serde_json::from_value(antigem_providers::json::parse(
                findings.summary.as_bytes(),
            )?)
            .map_err(|_| Error::Protocol)?;
            findings.summary = parsed.summary;
            findings.evidence.extend(parsed.evidence);
            findings.risks.extend(parsed.risks);
        }
        Ok(())
    }
    async fn turn(&mut self, s: &mut Engine, run: &mut Run, findings: &mut Findings) -> Result<()> {
        let mut continuation = Continuation::default();
        let mut pending = None;
        loop {
            run.check(run.now())?;
            match s.state() {
                Phase::Ready => {
                    self.request(s, run, &mut continuation, findings).await?;
                }
                Phase::Proposed => {
                    let call = s.proposed().ok_or(Error::Protocol)?.clone();
                    let time = clock(run, self.client);
                    let path = if call.name == "apply_patch" {
                        Some(
                            call.arguments["path"]
                                .as_str()
                                .ok_or(Error::InvalidMessage)?,
                        )
                    } else {
                        None
                    };
                    let op = run.tool(&call.name, path, time.unix_ms);
                    if let Err(e) = op {
                        if e == Error::RevisionConflict {
                            findings.risks.push("Another writer holds the selected path. Review the current revision.".into())
                        }
                        s.review(&mut DenyAll, time)?;
                        continue;
                    }
                    let prepared = self.prepare(run, &call, time).await;
                    let mut next = match prepared {
                        Ok(n) => n,
                        Err(_) => {
                            s.review(&mut DenyAll, time)?;
                            if path.is_some() {
                                run.close_effect(run.now())?
                            }
                            continue;
                        }
                    };
                    match &mut next {
                        Pending::Delegation(review, _) => s.review(review.as_mut(), time)?,
                        Pending::Service(action) => s.review(action.review(), time)?,
                        Pending::Native => s.review(&mut self.workspace, time)?,
                    }
                    if path.is_some()
                        && self
                            .workspace
                            .pending_write_path()
                            .is_some_and(|p| Some(p) != path)
                    {
                        run.close_effect(run.now())?;
                        return Err(Error::RevisionConflict);
                    }
                    if matches!(s.state(), Phase::Waiting(_) | Phase::Authorized) {
                        pending = Some((call, next))
                    } else if path.is_some() {
                        run.close_effect(run.now())?;
                        findings.risks.push(
                            "The proposed patch did not pass the permission and revision checks."
                                .into(),
                        );
                    }
                }
                Phase::Waiting(decision_id) => {
                    let event = self.store.event(s.cursor())?;
                    let Data::ApprovalPending {
                        preview,
                        expires_ms,
                        ..
                    } = event.data
                    else {
                        return Err(Error::Unsupported);
                    };
                    let call = &pending.as_ref().ok_or(Error::Protocol)?.0;
                    let allow = match run.ask(&call.name, preview, expires_ms).await {
                        Ok(allow) => allow,
                        Err(e) => {
                            if call.name == "apply_patch" {
                                run.close_effect(run.now())?
                            }
                            return Err(e);
                        }
                    };
                    self.workspace.filter(Trigger::Approval, &call.name)?;
                    submit(
                        s,
                        Action::Decide {
                            decision_id,
                            run_id: event.run_id,
                            allow,
                        },
                        clock(run, self.client),
                    )?;
                    if !allow {
                        if call.name == "apply_patch" {
                            run.close_effect(run.now())?
                        }
                        pending = None
                    }
                }
                Phase::Authorized => {
                    run.assignment(run.now())?;
                    let (call, action) = pending.take().ok_or(Error::Protocol)?;
                    self.execute(s, run, call, action, findings).await?
                }
                Phase::Finished => return Ok(()),
                _ => return Err(Error::Protocol),
            }
        }
    }
    async fn prepare(&mut self, run: &Run, call: &Call, now: Clock) -> Result<Pending> {
        if tools::NAMES.contains(&call.name.as_str()) {
            let mut review = self.workspace.review_service_from(call, "agents", now)?;
            let c = review.call();
            let mut op = run
                .caller(now.unix_ms)?
                .prepare(tools::Operation::parse(&c.name, &c.arguments)?, now.unix_ms)?;
            if let Some(p) = op.assignment() {
                if p.resolution.reason == Reason::Ask {
                    let choices = p
                        .resolution
                        .eligible
                        .iter()
                        .map(|c| c.target.clone())
                        .collect();
                    let target = run
                        .choose(
                            op.preview()?,
                            choices,
                            p.expires_ms.min(now.unix_ms.saturating_add(60000)),
                        )
                        .await?;
                    op.pick(
                        run.coordinator(),
                        Choice {
                            target: Some(target),
                            override_pin: false,
                        },
                        run.now(),
                    )?;
                }
                if op
                    .assignment()
                    .is_none_or(|p| p.resolution.selected.is_none())
                {
                    return Err(Error::Unavailable);
                }
            }
            review.describe(op.preview()?)?;
            Ok(Pending::Delegation(Box::new(review), Box::new(op)))
        } else if let Some(action) = self
            .services
            .as_ref()
            .map(|s| s.prepare(call, &mut self.workspace, &self.store, now))
            .transpose()?
            .flatten()
        {
            Ok(Pending::Service(action))
        } else {
            Ok(Pending::Native)
        }
    }
    async fn execute(
        &mut self,
        s: &mut Engine,
        run: &mut Run,
        call: Call,
        action: Pending,
        out: &mut Findings,
    ) -> Result<()> {
        let now = clock(run, self.client);
        let (permit, result) = match action {
            Pending::Native if call.name == "apply_patch" => {
                let report = self.workspace.perform(s, || clock(run, self.client))?;
                if report.status == Status::Uncertain {
                    return Err(Error::DeliveryUnknown);
                }
                run.close_effect(run.now())?;
                if let Some(checkpoint) = report.checkpoint {
                    let (intent, receipt) = self.workspace.checkpoint(&checkpoint)?;
                    out.changed_files.push(intent.path);
                    out.evidence.push(format!(
                        "Checkpoint {} from {} to {}",
                        checkpoint.as_str(),
                        receipt.before_revision,
                        receipt.after_revision
                    ));
                } else if report.status != Status::Success {
                    out.risks.push(
                        "Patch failed. Recheck edits against the latest workspace revision.".into(),
                    )
                }
                return Ok(());
            }
            Pending::Native => {
                let permit = s.begin(now)?;
                let prepared = self
                    .workspace
                    .prepare_read(&permit, now, &self.store.budget())?;
                let mut reader = tokio::task::spawn_blocking(move || prepared.run());
                let result = tokio::select! {
                    result=&mut reader=>result.map_err(|_|Error::Interrupted)?,
                    error=run.stopped()=>{
                        self.workspace.cancel_handle().store(true,std::sync::atomic::Ordering::Release);
                        let _=reader.await;
                        s.finish(permit,Status::Cancelled,"cancelled".into(),None,clock(run,self.client))?;
                        return Err(error)
                    }
                };
                let report = self.workspace.accept_read(result)?;
                (permit, Ok((report.status, report.content)))
            }
            Pending::Delegation(review, operation) => {
                let permit = s.begin(now)?;
                let reviewed = self.workspace.authorize_service(*review, &permit, now)?;
                let c = run.coordinator().clone();
                let result = operation
                    .execute(&c, Some(run), now.unix_ms)
                    .await
                    .and_then(|text| {
                        self.workspace
                            .filter_service("agents", &reviewed, &text, true)
                            .map(|v| (Status::Success, v))
                    });
                (permit, result)
            }
            Pending::Service(operation) => {
                let permit = s.begin(now)?;
                let result = operation
                    .execute(&mut self.workspace, &self.store, &permit, run, out, now)
                    .await;
                (permit, result)
            }
        };
        let (status, content) = match result {
            Ok(pair) => pair,
            Err(Error::DeliveryUnknown) => (Status::Uncertain, "delivery unknown".into()),
            Err(e) => (Status::Blocked, e.to_string()),
        };
        s.finish(permit, status, content, None, clock(run, self.client))?;
        if status == Status::Uncertain {
            return Err(Error::DeliveryUnknown);
        }
        Ok(())
    }
    async fn request(
        &mut self,
        s: &mut Engine,
        run: &Run,
        continuation: &mut Continuation,
        out: &mut Findings,
    ) -> Result<()> {
        let schemas = self.registry()?;
        let deferred = self
            .services
            .as_ref()
            .map_or_else(Vec::new, |s| s.deferred());
        s.expose(schemas.keys().cloned().collect(), deferred)?;
        let request = s.request().ok_or(Error::Protocol)?;
        self.workspace.validate_disclosure(request)?;
        let msg = run.message(run.now())?;
        if let Some((seq, m)) = &msg {
            if self.profile.preset == antigem_providers::plan::Preset::Blank {
                return Err(Error::Unsupported);
            }
            self.profile.sources.push(Source {
                id: format!("steer-{seq}"),
                kind: SourceKind::Project,
                enabled: true,
                required: true,
                revision: m.sent_ms.max(1),
                text: Some(format!(
                    "Queued instruction from {}\n{}",
                    m.from.as_str(),
                    m.text
                )),
            });
        }
        let version = run.status()?.destination.credential_revision;
        let generation = self.store.binding().owner_generation;
        let prep = Preparation {
            privacy: self.privacy,
            schemas: &schemas,
            grant_generation: generation,
            now: self.client.now(),
            credential_version: version,
        };
        let pool = self.store.budget();
        let plan = prep.with_options(
            &self.profile,
            request,
            &pool,
            Some(run.id()),
            None,
            Some(continuation),
        )?;
        let displayed = plan.approval_text(128 << 10)?;
        let reviewed = self.workspace.filter(Trigger::Prepare, &displayed)?;
        if reviewed != displayed {
            return Err(Error::Denied);
        }
        if !run
            .ask(
                "provider_request",
                reviewed,
                run.now()
                    .saturating_add(plan.manifest().expires_at.saturating_sub(self.client.now())),
            )
            .await?
        {
            return Err(Error::Denied);
        }
        self.workspace.validate_disclosure(request)?;
        if let Some(services) = &self.services {
            services.check()?
        }
        let limit = plan.manifest().max_attempts;
        let auth = plan.authorize(generation, self.client.now())?;
        let operation = Id::new(random_id("request")?)?;
        let (tx, mut rx) = mpsc::channel(4);
        let (retry, mut questions) = mpsc::channel::<u64>(1);
        let mut observer = TurnObserver::default();
        let mut upload = false;
        let mut posted = false;
        let max = pool.policy().children.report_kib as usize * 512;
        let mut truncated = false;
        let mut last = 0;
        out.summary.clear();
        let outcome = {
            let request = self.client.run_with(
                auth,
                &operation,
                generation,
                limit,
                &mut rx,
                Traffic {
                    child: Some(run.id()),
                    pool,
                    cooldown: || run.cooldown(run.now()),
                },
                |notice| {
                    let now = clock(run, self.client);
                    match &notice {
                        Notice::Started { number, .. } => {
                            run.attempt(*number, now.unix_ms)?;
                            upload = false;
                        }
                        Notice::Progress(Stage::Upload) if !upload => {
                            if let Some(services) = &self.services {
                                services.check()?
                            }
                            self.workspace.check_grants()?;
                            run.upload(now.unix_ms)?;
                            upload = true;
                            if let Some((seq, _)) = &msg {
                                if !posted {
                                    run.acknowledge_message(*seq, now.unix_ms)?;
                                    posted = true;
                                }
                            }
                        }
                        Notice::Frame(Frame::Text(t)) => {
                            let mut take = (max - out.summary.len()).min(t.len());
                            while !t.is_char_boundary(take) {
                                take -= 1
                            }
                            if !truncated {
                                out.summary.push_str(&t[..take]);
                            }
                            truncated |= take != t.len();
                            if last == 0 || out.summary.len() >= last + 8192 {
                                last = out.summary.len();
                                run.progress(last as u64, now.unix_ms)?;
                            }
                        }
                        Notice::Retry {
                            delay_ms,
                            ask: true,
                        } => retry.try_send(*delay_ms).map_err(|_| Error::Busy)?,
                        Notice::Response { status: 429, hint } => {
                            let wait = match hint {
                                Hint::Delay(n) => *n,
                                _ => self.profile.recovery.initial_delay_ms,
                            };
                            if wait > 0 {
                                run.rate_limited(now.unix_ms, wait)?
                            }
                        }
                        _ => {}
                    }
                    observer.apply(s, &notice, now)
                },
            );
            tokio::pin!(request);
            loop {
                tokio::select! {
                    result=&mut request=>break result?,
                    Some(delay)=questions.recv()=>{
                        let approved=run.ask("retry",format!("Retry the same request after at least {delay} ms"),run.now().saturating_add(60000)).await?;
                        tx.send(if approved{Control::ApproveRetry}else{Control::DisableRetries}).await.map_err(|_|Error::Interrupted)?;
                    }
                    error=run.stopped()=>{
                        let _=tx.try_send(Control::Cancel);
                        let _=request.await;
                        return Err(error)
                    }
                }
            }
        };
        if let Some(error) = outcome.error {
            if upload && matches!(outcome.delivery, Delivery::Unknown | Delivery::Accepted) {
                return Err(Error::DeliveryUnknown);
            }
            if upload {
                run.settle(Charge::Estimated(0), 0, 0, run.now())?
            }
            return Err(error);
        }
        let usage = outcome.usage.unwrap_or_default();
        run.settle(
            outcome
                .cost_micros
                .map_or(Charge::Unknown(None), Charge::Estimated),
            usage.input,
            usage.output,
            run.now(),
        )?;
        continuation.extend(outcome.continuation)?;
        if truncated {
            out.risks.push(
                "Report preview was truncated. Inspect the child session for the full text.".into(),
            );
        }
        if run.coordinator().totals()?.exceeded {
            return Err(Error::Budget);
        }
        Ok(())
    }
}
