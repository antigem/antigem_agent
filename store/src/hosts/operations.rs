use super::*;
use antigem_engine::{Clock, Session, SessionStore};

/// One prepared or executing operation per registered authority. Control and
/// observation do not occupy this slot.
pub(super) struct Slot {
    pub guard: Guard,
    nonce: RequestId,
    token: RequestId,
    pub stop: Arc<AtomicBool>,
    _fence: fs::File,
}
#[derive(Debug)]
pub struct Ticket {
    review: Review,
    token: RequestId,
}
#[derive(Debug)]
pub enum Start {
    Recorded(HostReceipt),
    Ready(Box<Ticket>),
}
/// An issued effect stays uncertain across process loss until its owner
/// can confirm it. Only enter() discloses the operation to the local adapter.
#[derive(Debug)]
pub struct Invocation {
    ticket: Ticket,
    entered: Cell<bool>,
}
#[derive(Debug, Clone)]
pub struct Signal(Arc<AtomicBool>);
impl Signal {
    pub fn cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
pub struct Permit<'a> {
    pub target: &'a Endpoint,
    pub actor: &'a Peer,
    pub action: &'a Operation,
    pub request: &'a RequestId,
    pub expires_ms: u64,
    pub stop: Signal,
}
#[derive(Debug, Serialize)]
pub struct Reply {
    pub receipt: HostReceipt,
    pub text: Option<String>,
    #[serde(skip)]
    _lease: Lease,
}
impl Channel {
    pub(super) fn digest(&self, frame: &Frame) -> Result<String> {
        // A reconnect changes the channel and deadline, never the meaning of
        // a submission. An owner change requires explicit receipt inspection.
        hash(&(&self.endpoint, &self.origin, &frame.nonce, &frame.operation))
    }
}
impl Authority {
    fn receipt(&self, origin: &str, request: &RequestId) -> Result<Option<HostReceipt>> {
        let mut q=self.store.db().conn().prepare_cached("SELECT capability,owner,stage,digest FROM host_calls WHERE session=? AND origin=? AND nonce=?").sql()?;
        let mut rows = q.query([self.store.id(), origin, request.as_str()]).sql()?;
        let Some(row) = rows.next().sql()? else {
            return Ok(None);
        };
        Ok(Some(HostReceipt {
            request: request.clone(),
            operation: row.get(0).sql()?,
            owner_generation: row.get(1).sql()?,
            stage: Stage::parse(&row.get::<_, String>(2).sql()?)?,
            digest: row.get(3).sql()?,
        }))
    }
    fn pin(&self, channel: &Channel, request: &RequestId) -> Result<()> {
        let pin = self
            .store
            .db()
            .conn()
            .query_row(
                "SELECT pin FROM host_calls WHERE session=? AND origin=? AND nonce=?",
                [self.store.id(), &channel.origin, request.as_str()],
                |r| r.get::<_, u64>(0),
            )
            .optional()
            .sql()?;
        if pin.is_some_and(|pin| pin != channel.peer.pin_revision) {
            return Err(Error::Denied);
        }
        Ok(())
    }
    pub fn outstanding(&self) -> Result<Option<(String, HostReceipt)>> {
        self.store.summary()?;
        let unresolved=self.store.db().conn().query_row(
            "SELECT origin,nonce FROM host_calls WHERE session=? AND stage IN ('prepared','dispatched','review') LIMIT 1",
            [self.store.id()],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional().sql()?;
        let Some((origin, nonce)) = unresolved else {
            return Ok(None);
        };
        let receipt = self
            .receipt(&origin, &RequestId::new(nonce)?)?
            .ok_or(Error::Storage)?;
        Ok(Some((origin, receipt)))
    }
    fn set(&self, origin: &str, key: &RequestId, from: Stage, to: Stage) -> Result<()> {
        if self.store.db().conn().execute("UPDATE host_calls SET stage=? WHERE session=? AND origin=? AND nonce=? AND stage=?",
            params![to.label(),self.store.id(),origin,key.as_str(),from.label()]).sql()?!=1{return Err(Error::StaleReply)}
        Ok(())
    }
    /// Local owner only. Reconcile a known interrupted operation without a
    /// bridge call, payload or second attempt.
    pub fn reconcile(
        &self,
        origin: &str,
        expected: &HostReceipt,
        observed: Completion,
    ) -> Result<()> {
        self.store.summary()?;
        if self.active.is_some() {
            return Err(Error::Busy);
        }
        if expected.stage != Stage::Review
            || observed == Completion::Unknown
            || self.receipt(origin, &expected.request)?.as_ref() != Some(expected)
        {
            return Err(Error::StaleReply);
        }
        self.set(origin, &expected.request, Stage::Review, observed.stage())
    }
    /// Only inspect or cancel the same authenticated origin. Revocation is
    /// always available locally, even if the data path is full or unavailable.
    pub fn control(&mut self, grant: Grant, now: u64) -> Result<HostReceipt> {
        let r = grant.0;
        self.verify(&r.guard, now)?;
        let key = match &r.frame.operation {
            Operation::Inspect { request } | Operation::Cancel { request } => request,
            _ => return Err(Error::Denied),
        };
        let origin = &r.guard.channel.origin;
        self.pin(&r.guard.channel, key)?;
        if r.guard.service == Service::Cancel
            && self
                .active
                .as_ref()
                .is_some_and(|a| a.guard.channel.origin == *origin && a.nonce == *key)
        {
            self.interrupt()?;
        }
        self.receipt(origin, key)?.ok_or(Error::Unavailable)
    }
    /// Stop only a turn accepted from this exact peer and actor. The normal
    /// engine decides whether an interrupted effect still needs reconciliation.
    pub fn stop_turn(
        &self,
        grant: Grant,
        engine: &mut Session<SqlStore>,
        clock: Clock,
    ) -> Result<antigem_contract::Receipt> {
        let review = grant.0;
        self.verify(&review.guard, clock.unix_ms)?;
        let Operation::Cancel { request } = &review.frame.operation else {
            return Err(Error::Denied);
        };
        if engine.binding() != &self.endpoint.owner
            || !Rc::ptr_eq(&engine.store().db().0, &self.store.db().0)
        {
            return Err(Error::WrongBinding);
        }
        let origin = &review.guard.channel.origin;
        self.pin(&review.guard.channel, request)?;
        let receipt = self.receipt(origin, request)?.ok_or(Error::Unavailable)?;
        if receipt.operation != Service::Send.name() || receipt.stage != Stage::Committed {
            return Err(Error::StaleReply);
        }
        let key = RequestId::new(hash(&(origin, request))?)?;
        let (_, accepted) = self
            .store
            .lookup(self.store.actor(), &key)?
            .ok_or(Error::Unavailable)?;
        let command = Command {
            schema_version: VERSION,
            client_request_id: RequestId::new(hash(&("stop", origin, &review.frame.nonce))?)?,
            expected_owner_generation: self.endpoint.owner.owner_generation,
            thread_id: self.endpoint.owner.thread_id.clone(),
            session_id: self.endpoint.owner.session_id.clone(),
            action: Action::Stop {
                run_id: accepted.run_id,
            },
        };
        engine.submit(self.store.actor(), &command, clock)
    }
    pub fn interrupt(&mut self) -> Result<()> {
        let Some(ref slot) = self.active else {
            return Ok(());
        };
        slot.stop.store(true, Ordering::Release);
        let origin = &slot.guard.channel.origin;
        let receipt = self.receipt(origin, &slot.nonce)?.ok_or(Error::Storage)?;
        if receipt.stage == Stage::Prepared {
            self.set(origin, &slot.nonce, Stage::Prepared, Stage::Cancelled)?;
            self.active = None;
        }
        // An issued call remains held. A stop request is not proof of cleanup.
        Ok(())
    }
    pub fn expire(&mut self, now: u64) -> Result<()> {
        self.time(now)?;
        if self
            .active
            .as_ref()
            .is_some_and(|a| self.verify(&a.guard, now).is_err())
        {
            self.interrupt()?
        }
        Ok(())
    }
    pub(super) fn approval(
        &self,
        channel: &Channel,
        request: &RequestId,
        decision: &DecisionId,
        digest: &str,
        now: u64,
    ) -> Result<String> {
        self.pin(channel, request)?;
        let key = RequestId::new(hash(&(&channel.origin, request))?)?;
        let (cmd, receipt) = self
            .store
            .lookup(self.store.actor(), &key)?
            .ok_or(Error::Unavailable)?;
        let summary = self.store.summary()?;
        if !matches!(cmd.action, Action::Send { .. })
            || summary.phase != Phase::Approval
            || summary.active_run.as_ref() != Some(&receipt.run_id)
        {
            return Err(Error::StaleReply);
        }
        let current = self.store.event(summary.cursor)?;
        if hash(&current)? != digest {
            return Err(Error::StaleReply);
        }
        let Data::ApprovalPending {
            decision_id,
            actor,
            host,
            preview,
            expires_ms,
        } = current.data
        else {
            return Err(Error::StaleReply);
        };
        if decision_id != *decision
            || actor != *self.store.actor()
            || host != self.endpoint.owner.host
            || now >= expires_ms
        {
            return Err(Error::StaleReply);
        }
        if preview.len() > 8192 {
            return Err(Error::TooLarge);
        }
        self.privacy.require_clean(&preview)?;
        Ok(preview)
    }
    fn check_local(&self, review: &Review, now: u64) -> Result<()> {
        if let Operation::Decide {
            request,
            decision,
            approval_digest,
            ..
        } = &review.frame.operation
        {
            self.approval(
                &review.guard.channel,
                request,
                decision,
                approval_digest,
                now,
            )?;
        } else {
            let summary = self.store.summary()?;
            if summary.phase != Phase::Idle || summary.queued != 0 {
                return Err(Error::Busy);
            }
        }
        Ok(())
    }
    fn record(&self, r: &Review, digest: &str, stage: Stage) -> Result<()> {
        let channel = &r.guard.channel;
        self.store
            .db()
            .conn()
            .execute(
                "INSERT INTO host_calls VALUES(?,?,?,?,?,?,?,?,?,?)",
                params![
                    self.store.id(),
                    channel.origin,
                    r.frame.nonce.as_str(),
                    digest,
                    r.guard.service.name(),
                    self.endpoint.owner.owner_generation,
                    channel.scope,
                    stage.label(),
                    r.stamp,
                    channel.peer.pin_revision
                ],
            )
            .sql()?;
        Ok(())
    }
    /// A reviewed denial is a terminal receipt, never an application of
    /// the action. Later approval of the same ID cannot undo it.
    pub fn decline(&self, review: Review, now: u64) -> Result<HostReceipt> {
        self.verify(&review.guard, now)?;
        if matches!(
            review.guard.service,
            Service::History | Service::Cancel | Service::Inspect
        ) {
            return Err(Error::Denied);
        }
        let channel = &review.guard.channel;
        let key = &review.frame.nonce;
        let digest = channel.digest(&review.frame)?;
        self.pin(channel, key)?;
        if let Some(previous) = self.receipt(&channel.origin, key)? {
            return if previous.digest == digest && previous.stage == Stage::Declined {
                Ok(previous)
            } else {
                Err(Error::RequestConflict)
            };
        }
        self.record(&review, &digest, Stage::Declined)?;
        self.receipt(&channel.origin, key)?.ok_or(Error::Storage)
    }
    pub fn begin(&mut self, grant: Grant, now: u64) -> Result<Start> {
        let r = grant.0;
        self.verify(&r.guard, now)?;
        if matches!(
            r.guard.service,
            Service::History | Service::Cancel | Service::Inspect
        ) {
            return Err(Error::Denied);
        }
        let channel = &r.guard.channel;
        let digest = channel.digest(&r.frame)?;
        let key = &r.frame.nonce;
        self.pin(channel, key)?;
        if let Some(receipt) = self.receipt(&channel.origin, key)? {
            return if receipt.digest == digest {
                Ok(Start::Recorded(receipt))
            } else {
                Err(Error::RequestConflict)
            };
        }
        if self.active.is_some() {
            return Err(Error::Busy);
        }
        if self.outstanding()?.is_some() {
            return Err(Error::DeliveryUnknown);
        }
        let fence = self.store.effect_lock()?;
        self.check_local(&r, now)?;
        self.store.db().require_space(4096)?;
        let token = fresh()?;
        self.record(&r, &digest, Stage::Prepared)?;
        self.active = Some(Slot {
            _fence: fence,
            guard: r.guard.clone(),
            nonce: key.clone(),
            token: token.clone(),
            stop: Arc::new(AtomicBool::new(false)),
        });
        Ok(Start::Ready(Box::new(Ticket { review: r, token })))
    }
    fn valid(&self, ticket: &Ticket, now: u64) -> Result<&Slot> {
        let slot = self
            .active
            .as_ref()
            .filter(|s| s.token == ticket.token)
            .ok_or(Error::StaleReply)?;
        if slot.stop.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        self.verify(&slot.guard, now)?;
        Ok(slot)
    }
    fn release(&mut self, ticket: Box<Ticket>, now: u64) -> Result<Invocation> {
        if let Err(e) = self.valid(&ticket, now) {
            if self
                .active
                .as_ref()
                .is_some_and(|s| s.token == ticket.token)
            {
                self.interrupt()?
            }
            return Err(e);
        }
        let review = &ticket.review;
        self.set(
            &review.guard.channel.origin,
            &review.frame.nonce,
            Stage::Prepared,
            Stage::Dispatched,
        )?;
        Ok(Invocation {
            ticket: *ticket,
            entered: Cell::new(false),
        })
    }
    pub fn dispatch(&mut self, ticket: Box<Ticket>, now: u64) -> Result<Invocation> {
        if matches!(ticket.review.guard.service, Service::Send | Service::Decide) {
            return Err(Error::Denied);
        }
        self.release(ticket, now)
    }
    /// One-time handoff to the local typed service. The adapter must also
    /// validate its own target, OS permission and version under its commit lock.
    pub fn enter<'a>(&self, work: &'a Invocation, now: u64) -> Result<Permit<'a>> {
        let slot = self.valid(&work.ticket, now)?;
        if work.entered.get() {
            return Err(Error::RequestConflict);
        }
        let r = &work.ticket.review;
        self.check_local(r, now)?;
        work.entered.set(true);
        Ok(Permit {
            target: &r.endpoint,
            actor: &r.peer,
            action: &r.frame.operation,
            request: &r.frame.nonce,
            expires_ms: r.guard.expires,
            stop: Signal(slot.stop.clone()),
        })
    }
    pub fn checkpoint(&self, work: &Invocation, now: u64) -> Result<()> {
        if !work.entered.get() {
            return Err(Error::Denied);
        }
        self.valid(&work.ticket, now).map(|_| ())
    }
    /// The Rust engine durably accepts this prompt or decision on its own store. Provider
    /// dispatch and all further effects retain their usual separate approvals.
    pub fn accept(
        &mut self,
        ticket: Box<Ticket>,
        engine: &mut Session<SqlStore>,
        clock: Clock,
    ) -> Result<Reply> {
        if !matches!(ticket.review.guard.service, Service::Send | Service::Decide)
            || engine.binding() != &self.endpoint.owner
            || !Rc::ptr_eq(&engine.store().db().0, &self.store.db().0)
        {
            return Err(Error::WrongBinding);
        }
        let call = self.release(ticket, clock.unix_ms)?;
        let op_id = RequestId::new(hash(&(
            &call.ticket.review.guard.channel.origin,
            &call.ticket.review.frame.nonce,
        ))?)?;
        let permit = self.enter(&call, clock.unix_ms)?;
        let action = match permit.action {
            Operation::Send { text } => Action::Send {
                profile_revision: permit.target.profile_revision,
                text: text.clone(),
            },
            Operation::Decide {
                decision, allow, ..
            } => Action::Decide {
                run_id: self.store.summary()?.active_run.ok_or(Error::StaleReply)?,
                decision_id: decision.clone(),
                allow: *allow,
            },
            _ => return Err(Error::Denied),
        };
        let cmd = Command {
            schema_version: VERSION,
            client_request_id: op_id,
            expected_owner_generation: permit.target.owner.owner_generation,
            thread_id: permit.target.owner.thread_id.clone(),
            session_id: permit.target.owner.session_id.clone(),
            action,
        };
        let outcome = match engine.submit(self.store.actor(), &cmd, clock) {
            Ok(v) if v.durable => Completion::Applied,
            Ok(_) | Err(Error::Storage | Error::Interrupted | Error::DeliveryUnknown) => {
                Completion::Unknown
            }
            Err(_) => Completion::Rejected,
        };
        self.finish(call, outcome, None, clock.unix_ms)
    }
    /// Persist the owner's observation even if the viewer went away. Only a
    /// still valid, uncancelled grant can receive the result.
    pub fn finish(
        &mut self,
        work: Invocation,
        result: Completion,
        read: Option<String>,
        now: u64,
    ) -> Result<Reply> {
        let ticket = work.ticket;
        let r = &ticket.review;
        if !self
            .active
            .as_ref()
            .is_some_and(|s| s.token == ticket.token)
        {
            return Err(Error::StaleReply);
        }
        let guard = self.valid(&ticket, now).map(|_| ());
        let stage = if !work.entered.get() && result == Completion::Applied {
            Stage::Review
        } else {
            result.stage()
        };
        self.set(
            &r.guard.channel.origin,
            &r.frame.nonce,
            Stage::Dispatched,
            stage,
        )?;
        self.active = None;
        guard?;
        let receipt = self
            .receipt(&r.guard.channel.origin, &r.frame.nonce)?
            .ok_or(Error::Storage)?;
        if let Some(text) = read.as_deref() {
            if !matches!(r.frame.operation,Operation::Read{bytes,..} if text.len()<=usize::from(bytes) && stage==Stage::Committed)
            {
                return Err(Error::Denied);
            }
            self.privacy.require_clean(text)?;
        }
        let reply = Reply {
            receipt,
            text: read,
            _lease: ticket.review._lease,
        };
        bounded_json(&reply, CHUNK)?;
        Ok(reply)
    }
}
