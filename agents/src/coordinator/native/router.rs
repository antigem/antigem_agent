use super::*;

struct Bound {
    adapter: Registration,
    service: Rc<dyn Service>,
    support: String,
    enabled: Cell<bool>,
}
#[derive(Default)]
pub struct Router {
    routes: BTreeMap<Id, Bound>,
    fallback: Option<Rc<dyn Executor>>,
}
impl Router {
    pub fn with_fallback(fallback: Rc<dyn Executor>) -> Self {
        Self {
            fallback: Some(fallback),
            ..Self::default()
        }
    }
    pub fn register(
        &mut self,
        id: Id,
        target: &Target,
        adapter: Registration,
        service: Rc<dyn Service>,
    ) -> Result<Support> {
        let Backend::Peer {
            protocol: PeerKind::Native,
            account,
            provider,
            model,
            profile,
            revision,
            ..
        } = &target.backend
        else {
            return Err(Error::WrongBinding);
        };
        if target.disabled
            || target.host != adapter.host
            || account != &adapter.account
            || provider != &adapter.provider
            || model != &adapter.model
            || profile != &adapter.profile
            || revision != &adapter.revision
            || adapter.generation == 0
            || target.isolated_workspace.is_some()
        {
            return Err(Error::WrongBinding);
        }
        if self.routes.contains_key(&id) {
            return Err(Error::RequestConflict);
        }
        if self.routes.len() >= 64 || adapter.capabilities.tools.len() > 64 {
            return Err(Error::Budget);
        }
        let mut support = Support::local(adapter.workspace.clone());
        support.generation = adapter.generation;
        support.guarded = adapter.capabilities.mediated;
        support.tools = adapter.capabilities.tools.clone();
        support.lineage = false;
        support.policy(&adapter)?;
        let hash = digest(&support)?;
        self.routes.insert(
            id,
            Bound {
                adapter,
                service,
                support: hash,
                enabled: Cell::new(true),
            },
        );
        Ok(support)
    }
    /// A trusted operator can reconnect to inspect a reviewed run. Persist
    /// the new attachment before calling out. Never send, resolve or approve.
    pub async fn inspect(
        &self,
        c: &Coordinator,
        actor: &ActorId,
        child: &SessionId,
        expected: u64,
        now: u64,
    ) -> Result<SnapshotStatus> {
        let mut record = c.native_record(actor, child)?;
        let target = record.link.key.target.clone();
        let route = self.routes.get(&target).ok_or(Error::Unavailable)?;
        if !route.adapter.capabilities.reattach {
            return Err(Error::Unsupported);
        }
        if !route.enabled.get()
            || record.link.key.adapter != route.adapter
            || record.link.attachment != expected
        {
            return Err(Error::StaleOwner);
        }
        (c.0.guard)()?;
        let _lease = c.pool().reserve(Kind::Control, None, 65536)?;
        c.update(|e, t| {
            if t.config != c.0.config_hash || t.withdrawn.contains(&target) {
                return Err(Error::Denied);
            }
            let mut node = e.node::<Node>(child)?;
            if node.state != State::Review {
                return Err(Error::StaleReply);
            }
            record.link.attachment = expected.checked_add(1).ok_or(Error::Budget)?;
            node.native = Some(record.clone());
            node.record(e, Change::Native(Position::from(&record)), now)
        })?;
        let link = record.link.clone();
        let read = async {
            let attached = route.service.attach(link.clone()).await?;
            if attached != link {
                return Err(Error::WrongBinding);
            }
            record.detached = false;
            let guard = Attached {
                service: &*route.service,
                record,
                decisions: BTreeSet::new(),
                write: None,
            };
            let status = route.service.snapshot(guard.link().clone()).await?;
            (c.0.guard)()?;
            if !route.enabled.get()
                || status.link != link
                || c.native_record(actor, child)?.link != link
                || c.operator()?.status(child, now)?.state != State::Review
            {
                return Err(Error::StaleReply);
            }
            Ok(status)
        };
        tokio::time::timeout(Duration::from_secs(15), read)
            .await
            .map_err(|_| Error::Timeout)?
    }
    pub fn disable(&self, c: &Coordinator, id: &Id, now: u64) -> Result<()> {
        let route = self.routes.get(id).ok_or(Error::Unavailable)?;
        if digest(c.0.support.get(id).ok_or(Error::Unavailable)?)? != route.support {
            return Err(Error::WrongBinding);
        }
        c.update(|_, tree| {
            tree.withdrawn.insert(id.clone());
            Ok(())
        })?;
        route.enabled.set(false);
        let operator = c.operator()?;
        for detail in c.statuses()? {
            if &detail.receipt.target == id
                && !detail.state.terminal()
                && detail.state != State::Cancelling
            {
                operator.cancel(
                    &detail.receipt.child,
                    &Id::new(random_id("withdraw")?)?,
                    now,
                )?;
            }
        }
        Ok(())
    }
}
impl Executor for Router {
    fn execute(&self, run: Run) -> LocalFuture<'_, ()> {
        Box::pin(async move {
            let detail = run.status()?;
            let id = &detail.receipt.target;
            if !matches!(
                run.coordinator().config().targets[id].backend,
                Backend::Peer {
                    protocol: PeerKind::Native,
                    ..
                }
            ) {
                if let Some(next) = &self.fallback {
                    return next.execute(run).await;
                }
                let now = run.now();
                return run.finish(
                    Outcome::Refused,
                    Findings::default(),
                    Some(Error::Unsupported),
                    now,
                );
            }
            let result = match self.routes.get(id) {
                Some(bound) if bound.enabled.get() => bound.execute(&run, &detail).await,
                _ => Err(Error::Unavailable),
            };
            let now = run.now();
            match result {
                Ok((outcome, findings)) => run.finish(outcome, findings, None, now),
                Err(error) => run.finish(
                    match error {
                        Error::Cancelled => Outcome::Cancelled,
                        Error::Denied | Error::Unavailable | Error::Unsupported => Outcome::Refused,
                        _ => Outcome::Failed,
                    },
                    Findings::default(),
                    Some(error),
                    now,
                ),
            }
        })
    }
}

/// Drop releases observation only. It never implies that execution stopped.
struct Attached<'a> {
    service: &'a dyn Service,
    record: Record,
    decisions: BTreeSet<RequestId>,
    write: Option<RequestId>,
}
impl Drop for Attached<'_> {
    fn drop(&mut self) {
        if !self.record.detached {
            self.service.release(&self.record.link)
        }
    }
}

impl Bound {
    async fn execute(&self, run: &Run, detail: &Detail) -> Result<(Outcome, Findings)> {
        let c = run.coordinator();
        let role = &c.config().roles[&detail.receipt.role];
        if c.0
            .book
            .read(|e| Ok(Tree::load(e)?.withdrawn.contains(&detail.receipt.target)))?
        {
            return Err(Error::Unavailable);
        }
        let to = &detail.destination;
        let a = &self.adapter;
        if a.host != c.owner().host
            || a.workspace != c.owner().workspace
            || a.host != to.host
            || a.workspace != to.workspace
            || a.account != to.account
            || a.provider != to.provider
            || a.profile != to.profile
            || a.revision != to.revision
            || a.model != to.model
            || a.generation != to.host_generation
            || digest(
                c.0.support
                    .get(&detail.receipt.target)
                    .ok_or(Error::Unavailable)?,
            )? != self.support
        {
            return Err(Error::WrongBinding);
        }
        if !role.children.is_empty()
            || !role.servers.is_empty()
            || !role.settings.is_empty()
            || !role.source_ids.is_empty()
            || role.package.is_some()
            || !a.capabilities.mediated && !role.allow_unmediated
        {
            return Err(Error::Denied);
        }
        let (task, snapshot) = run.assignment(run.now())?;
        if !snapshot.attachments.is_empty() {
            return Err(Error::Unsupported);
        }
        let focus = Focus {
            task: task.text,
            instructions: role.instructions.clone(),
            context: snapshot.sources,
        };
        let bytes = bounded_json(&focus, 65536)?;
        if role
            .context_tokens
            .is_some_and(|n| bytes.len().div_ceil(3) > n as usize)
        {
            return Err(Error::Budget);
        }
        let key = Key {
            owner: c.owner().root.clone(),
            child: run.id().clone(),
            generation: run.generation(),
            target: detail.receipt.target.clone(),
            adapter: a.clone(),
        };
        let review = serde_json::json!({"binding":key,"focus":focus,"approval":a.family.approval_style(),"personaInMessage":a.family.persona_in_message()});
        c.0.privacy.validate_json(&review)?;
        if !run
            .ask(
                "native_start",
                review.to_string(),
                run.now().saturating_add(60000),
            )
            .await?
        {
            return Err(Error::Denied);
        }
        run.check(run.now())?;
        run.attempt(1, run.now())?;
        let link = tokio::select! {
            biased;
            e=run.stopped()=>return Err(e),
            result=self.service.start(key.clone())=>result?,
        };
        if link.key != key || link.cursor != 0 || link.attachment != 1 {
            return Err(Error::WrongBinding);
        }
        let record = Record {
            link,
            prior_ids: vec![],
            managed: vec![],
            detached: false,
            last: None,
        };
        let mut attached = Attached {
            service: &*self.service,
            record,
            decisions: BTreeSet::new(),
            write: None,
        };
        run.save_native(&attached.record)?;
        run.upload(run.now())?;
        let stopped = tokio::select! {
            biased;
            e=run.stopped()=>e,
            result=attached.drive(run,focus)=>return result,
        };
        if attached.record.detached || !a.capabilities.interrupt {
            return Err(Error::DeliveryUnknown);
        }
        let current = attached.record.link.clone();
        let confirmed = tokio::time::timeout(
            Duration::from_secs(2),
            self.service.interrupt(current.clone()),
        )
        .await;
        if !matches!(confirmed,Ok(Ok(ref reply)) if reply==&current) {
            return Err(Error::DeliveryUnknown);
        }
        // Stopping a session does not confirm an in-flight file effect.
        run.settle(Charge::Unknown(None), 0, 0, run.now())?;
        Err(stopped)
    }
}

impl Attached<'_> {
    fn link(&self) -> &Link {
        &self.record.link
    }
    async fn drive(&mut self, run: &Run, focus: Focus) -> Result<(Outcome, Findings)> {
        let sent = self.service.send(self.link().clone(), focus).await?;
        if sent != *self.link() {
            return Err(Error::WrongBinding);
        }
        for _ in 0..2048 {
            run.check(run.now())?;
            let update = self.service.next(self.link().clone()).await?;
            let hash = digest(&update)?;
            if self.record.last.as_ref() == Some(&hash) {
                continue;
            }
            if update.at != *self.link() {
                return Err(Error::WrongBinding);
            }
            if update.next != self.link().cursor.checked_add(1).ok_or(Error::Budget)? {
                return Err(Error::CursorGap);
            }
            self.record.link.cursor = update.next;
            self.record.last = Some(hash);
            match update.data {
                Signal::Rekey { next_id } => {
                    if !self.link().key.adapter.capabilities.rekey
                        || self.record.prior_ids.len() >= 32
                        || next_id == self.link().native_id
                        || self.record.prior_ids.contains(&next_id)
                    {
                        return Err(Error::RequestConflict);
                    }
                    valid_id(&next_id, &run.coordinator().0.privacy)?;
                    self.record
                        .prior_ids
                        .push(std::mem::replace(&mut self.record.link.native_id, next_id));
                }
                Signal::Progress { bytes } => run.progress(bytes, run.now())?,
                Signal::Managed(activity) => {
                    if self.record.managed.len() >= 32
                        || activity.label.len() > 256
                        || activity.state.len() > 64
                    {
                        return Err(Error::Budget);
                    }
                    run.coordinator()
                        .0
                        .privacy
                        .validate_json(&serde_json::json!(&activity))?;
                    self.record.managed.push(activity)
                }
                Signal::Approval {
                    request,
                    tool,
                    preview,
                    write_path,
                } => {
                    if self.decisions.len() >= 128
                        || !self.decisions.insert(request.clone())
                        || self.write.is_some()
                    {
                        return Err(Error::RequestConflict);
                    }
                    let c = run.coordinator();
                    c.0.privacy.require_clean(request.as_str())?;
                    if preview.len() > 32768 || tool.len() > 128 {
                        return Err(Error::TooLarge);
                    }
                    let mut allowed = false;
                    let mut lock = false;
                    if self.link().key.adapter.capabilities.tools.contains(&tool)
                        && c.0.privacy.require_clean(&preview).is_ok()
                        && run.tool(&tool, write_path.as_deref(), run.now()).is_ok()
                    {
                        lock = write_path.is_some();
                        let prompt = serde_json::json!({"origin":"native","nativeId":self.link().native_id,"request":request,"tool":tool,"display":preview,"path":write_path});
                        allowed = run
                            .ask(
                                "native_permission",
                                prompt.to_string(),
                                run.now().saturating_add(60000),
                            )
                            .await?;
                    }
                    run.check(run.now())?;
                    let ack = self
                        .service
                        .decide(self.link().clone(), request.clone(), allowed)
                        .await?;
                    if ack != *self.link() {
                        return Err(Error::WrongBinding);
                    }
                    if lock {
                        if allowed {
                            self.write = Some(request)
                        } else {
                            run.close_effect(run.now())?
                        }
                    }
                }
                Signal::EffectClosed { request } => {
                    if self.write.take() != Some(request) {
                        return Err(Error::StaleReply);
                    }
                    run.close_effect(run.now())?
                }
                Signal::Detached => {
                    self.record.detached = true;
                    self.service.release(self.link());
                    run.save_native(&self.record)?;
                    if !self.link().key.adapter.capabilities.reattach {
                        return Err(Error::Unsupported);
                    }
                    let mut expected = self.link().clone();
                    expected.attachment += 1;
                    let recovered = self.service.attach(expected.clone()).await?;
                    if recovered != expected {
                        return Err(Error::WrongBinding);
                    }
                    self.record.link = recovered;
                    self.record.detached = false;
                }
                Signal::Report {
                    summary,
                    evidence,
                    risks,
                    changed_files,
                    outcome,
                    charged_micros,
                } => {
                    if self.write.is_some() {
                        return Err(Error::DeliveryUnknown);
                    }
                    let mut findings = Findings {
                        summary,
                        evidence,
                        risks,
                        changed_files,
                        artifacts: vec![],
                    };
                    run.coordinator().screen(&mut findings)?;
                    run.save_native(&self.record)?;
                    run.settle(
                        charged_micros.map_or(Charge::Unknown(None), Charge::Reported),
                        0,
                        0,
                        run.now(),
                    )?;
                    return Ok((outcome, findings));
                }
            }
            run.save_native(&self.record)?;
        }
        Err(Error::Budget)
    }
}
