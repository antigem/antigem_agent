use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mail {
    pub from: ActorId,
    pub parent: Option<SessionId>,
    pub text: String,
    pub sent_ms: u64,
}
#[derive(Debug, Clone, Serialize)]
pub struct Approval {
    pub id: DecisionId,
    pub child: SessionId,
    pub ancestors: Vec<Ancestor>,
    pub actor: ActorId,
    pub tool: String,
    pub destination: Destination,
    pub preview: String,
    pub choices: Vec<Id>,
    pub expires_ms: u64,
}
pub(super) enum Reply {
    Decision(bool),
    Choice(Id),
}
pub(super) struct Pending {
    pub approval: Approval,
    pub channel: oneshot::Sender<Reply>,
    pub _lease: Lease,
}

impl Caller {
    /// Check redelivery before asking the owner to review a new message.
    pub fn message_receipt(
        &self,
        id: &SessionId,
        nonce: &RequestId,
        text: &str,
        now: u64,
    ) -> Result<Option<u16>> {
        self.check(now)?;
        self.engine.0.book.read(|e| {
            self.owned(e, id)?;
            e.replay(&self.key, nonce, &digest(("mail", id, text))?)
        })
    }
    /// Messages stay attributed to their authenticated sender and are
    /// consumed only at a supported request boundary. Never spoof user input.
    pub fn send(&self, id: &SessionId, nonce: &RequestId, text: &str, now: u64) -> Result<u16> {
        self.check(now)?;
        if text.trim().is_empty() || text.len() > 8192 {
            return Err(Error::InvalidMessage);
        }
        self.engine.0.privacy.require_clean(text)?;
        let hash = digest(("mail", id, text))?;
        self.engine.update(|e, t| {
            if let Some(old) = e.replay(&self.key, nonce, &hash)? {
                return Ok(old);
            }
            self.engine.current(t, now)?;
            let mut n = self.owned(e, id)?;
            if n.state.terminal() || n.state == State::Cancelling || now >= n.receipt.expires_ms {
                return Err(Error::StaleReply);
            }
            if n.meter.usage.requests
                >= u32::from(self.engine.config().roles[&n.receipt.role].max_requests)
            {
                return Err(Error::Unsupported);
            }
            if n.followups >= 64 {
                return Err(Error::Budget);
            }
            e.append(
                id,
                &Mail {
                    from: self.actor.clone(),
                    parent: self.parent.clone(),
                    text: text.to_owned(),
                    sent_ms: now,
                },
                self.engine.pool().policy().queues.commands,
            )?;
            n.mail += 1;
            n.followups += 1;
            n.record(e, Change::Mail, now)?;
            e.remember(&self.key, nonce, &hash, &n.mail)?;
            Ok(n.mail)
        })
    }
    pub fn cancel(&self, id: &SessionId, nonce: &RequestId, now: u64) -> Result<u16> {
        self.check(now)?;
        let hash = digest(("cancel", id))?;
        let _guard = self.engine.pool().reserve(Kind::Control, None, 65536)?;
        let stopped = self.engine.update(|e, t| {
            if let Some(old) = e.replay(&self.key, nonce, &hash)? {
                return Ok(old);
            }
            self.owned(e, id)?;
            let mut count = 0_u16;
            for key in e.ids(None)? {
                let mut n: Node = e.node(&key)?;
                if !n.is_under(id) || n.state.terminal() || n.state == State::Cancelling {
                    continue;
                }
                count += 1;
                if n.state == State::Queued {
                    finalize(
                        e,
                        t,
                        &mut n,
                        Outcome::Cancelled,
                        Findings::default(),
                        Some(Error::Cancelled),
                        now,
                    )?;
                } else {
                    n.state = State::Cancelling;
                    n.record(e, Change::Stopping, now)?
                }
            }
            e.remember(&self.key, nonce, &hash, &count)?;
            Ok(count)
        })?;
        self.engine.prune();
        Ok(stopped)
    }
}

pub(super) fn finalize(
    e: &Entry<'_>,
    t: &mut Tree,
    n: &mut Node,
    outcome: Outcome,
    findings: Findings,
    error: Option<Error>,
    now: u64,
) -> Result<()> {
    if n.effect.is_some() || n.meter.pending {
        return Err(Error::DeliveryUnknown);
    }
    n.meter.release(&mut t.totals)?;
    n.state = State::Finished;
    n.error = error;
    let result = Report {
        child: n.id().clone(),
        outcome,
        findings,
        error,
        usage: n.meter.usage.clone(),
        undelivered: n.mail,
        ended_ms: now,
    };
    e.finish(n.id(), &result)?;
    n.record(e, Change::Finished, now)
}

impl Coordinator {
    pub(super) fn automatic_blocked(&self) -> Result<bool> {
        self.database()
            .automatic_models_blocked(&self.owner().actor)
    }
    pub fn set_spawning(&self, enabled: bool) -> Result<()> {
        self.update(|_, t| {
            if enabled && (!self.config().limits.spawning || t.config != self.0.config_hash) {
                return Err(Error::Denied);
            }
            t.enabled = enabled;
            t.epoch = t.epoch.checked_add(1).ok_or(Error::Budget)?;
            Ok(())
        })
    }
    pub fn block_automatic(&self, blocked: bool) -> Result<()> {
        self.database()
            .block_automatic_models(&self.owner().actor, blocked)?;
        self.update(|_, t| {
            t.epoch = t.epoch.checked_add(1).ok_or(Error::Budget)?;
            Ok(())
        })
    }
    pub fn pending(&self) -> Vec<Approval> {
        self.0
            .pending
            .borrow()
            .values()
            .map(|v| v.approval.clone())
            .collect()
    }
    pub(super) fn prune(&self) {
        self.0.pending.borrow_mut().retain(|_, p| {
            self.0
                .book
                .read(|e| Ok(e.node::<Node>(&p.approval.child)?.state == State::Approval))
                .unwrap_or(false)
        });
    }
    pub fn decide(
        &self,
        actor: &ActorId,
        id: &DecisionId,
        child: &SessionId,
        allowed: bool,
        now: u64,
    ) -> Result<()> {
        self.resolve(actor, id, child, Reply::Decision(allowed), now)
    }
    pub fn choose(
        &self,
        actor: &ActorId,
        id: &DecisionId,
        child: &SessionId,
        choice: Id,
        now: u64,
    ) -> Result<()> {
        self.resolve(actor, id, child, Reply::Choice(choice), now)
    }
    fn resolve(
        &self,
        actor: &ActorId,
        id: &DecisionId,
        child: &SessionId,
        reply: Reply,
        now: u64,
    ) -> Result<()> {
        if actor != &self.owner().actor {
            return Err(Error::Denied);
        }
        let p = self
            .0
            .pending
            .borrow()
            .get(id)
            .ok_or(Error::StaleReply)?
            .approval
            .clone();
        if &p.child != child {
            return Err(Error::WrongBinding);
        }
        if p.expires_ms <= now {
            return Err(Error::Expired);
        }
        let allowed = match &reply {
            Reply::Choice(id) if p.choices.contains(id) => true,
            Reply::Decision(false) => false,
            Reply::Decision(true) if p.choices.is_empty() => true,
            _ => return Err(Error::Denied),
        };
        if allowed {
            (self.0.guard)()?
        }
        self.update(|e, t| {
            let mut n: Node = e.node(child)?;
            if n.state != State::Approval {
                return Err(Error::StaleReply);
            }
            if allowed {
                self.current(t, now)?;
                if n.automatic && self.automatic_blocked()? {
                    return Err(Error::Denied);
                }
            }
            n.state = State::Running;
            n.record(e, Change::Decision { allowed }, now)
        })?;
        self.0
            .pending
            .borrow_mut()
            .remove(id)
            .ok_or(Error::StaleReply)?
            .channel
            .send(reply)
            .map_err(|_| Error::StaleReply)
    }
    pub(super) fn screen(&self, out: &mut Findings) -> Result<()> {
        let guard = &self.0.privacy;
        if out.evidence.len() > 64
            || out.changed_files.len() > 128
            || out.artifacts.len() > 32
            || out.risks.len() > 32
        {
            return Err(Error::TooLarge);
        }
        let max = self.pool().policy().children.report_kib as usize * 1024;
        for s in std::iter::once(&mut out.summary)
            .chain(&mut out.evidence)
            .chain(&mut out.risks)
            .chain(&mut out.changed_files)
        {
            if s.len() > max {
                return Err(Error::TooLarge);
            }
            *s = guard.clean(s);
        }
        for id in &out.artifacts {
            guard.require_clean(id.as_str())?
        }
        bounded_json(out, max)?;
        Ok(())
    }
    /// Resolve only after checking the child transcript and effect receipts.
    /// Does not dispatch a request or reset any spent allowance.
    pub fn reconcile(
        &self,
        actor: &ActorId,
        id: &SessionId,
        charge: Option<Charge>,
        mut findings: Findings,
        now: u64,
    ) -> Result<()> {
        if actor != &self.owner().actor {
            return Err(Error::Denied);
        }
        self.screen(&mut findings)?;
        self.update(|e, t| {
            let mut n: Node = e.node(id)?;
            if n.state != State::Review {
                return Err(Error::StaleReply);
            }
            if n.meter.pending {
                n.meter
                    .settle(&mut t.totals, charge.ok_or(Error::DeliveryUnknown)?, 0, 0)?;
            } else if charge.is_some() {
                return Err(Error::RequestConflict);
            }
            if let Some(key) = n.effect.take() {
                t.locks.remove(&key);
            }
            e.retire(self.database(), id, now)?;
            let error = n.error;
            finalize(e, t, &mut n, Outcome::Partial, findings, error, now)
        })
    }
    pub fn forget(self) -> Result<()> {
        if Rc::strong_count(&self.0) != 1 {
            return Err(Error::Busy);
        }
        self.0.book.change(|e| {
            if !Tree::load(e)?.extra.is_empty() {
                return Err(Error::Busy);
            }
            for id in e.ids(None)? {
                if e.node::<Node>(&id)?.state != State::Finished {
                    return Err(Error::Busy);
                }
            }
            e.delete()
        })
    }
}

/// Host-side accounting for the main turn, volatile questions and helper
/// jobs. Persist identifiers and amounts only. A crash never frees a charge.
impl Coordinator {
    pub fn reserve(
        &self,
        id: &Id,
        category: Category,
        quote: Option<u64>,
        automatic: bool,
        now: u64,
    ) -> Result<()> {
        if category == Category::Child {
            return Err(Error::InvalidMessage);
        }
        (self.0.guard)()?;
        self.update(|e, t| {
            self.current(t, now)?;
            if automatic && (!t.automatic || self.automatic_blocked()?) {
                return Err(Error::Denied);
            }
            if t.extra.len() >= 64 {
                return Err(Error::Busy);
            }
            let hash = digest((&category, quote, automatic))?;
            if t.extra.contains_key(id) || e.replay::<bool>("billing", id, &hash)?.is_some() {
                return Err(Error::RequestConflict);
            }
            let meter = Meter::hold(&mut t.totals, &self.config().limits, category, None, quote)?;
            t.extra.insert(id.clone(), (meter, automatic));
            e.remember("billing", id, &hash, &true)
        })
    }
    pub fn reservations(&self) -> Result<BTreeMap<Id, (Category, Usage, bool)>> {
        self.0.book.read(|e| {
            Ok(Tree::load(e)?
                .extra
                .into_iter()
                .map(|(id, (m, _))| (id, (m.category, m.usage, m.pending)))
                .collect())
        })
    }
    pub fn attempted(&self, id: &Id, retry: bool, now: u64) -> Result<()> {
        (self.0.guard)()?;
        self.update(|_, t| {
            self.current(t, now)?;
            let (m, automatic) = t.extra.get_mut(id).ok_or(Error::StaleReply)?;
            if *automatic && (!t.automatic || self.automatic_blocked()?) {
                return Err(Error::Denied);
            }
            if retry != (m.usage.attempts > 0) {
                return Err(Error::RequestConflict);
            }
            m.attempt(&mut t.totals, &self.config().limits, retry)
        })
    }
    pub fn uploaded(&self, id: &Id, now: u64) -> Result<()> {
        (self.0.guard)()?;
        self.update(|_, t| {
            self.current(t, now)?;
            let (m, automatic) = t.extra.get_mut(id).ok_or(Error::StaleReply)?;
            if *automatic && (!t.automatic || self.automatic_blocked()?) {
                return Err(Error::Denied);
            }
            let amount = (m.usage.unpriced_reserved == 0).then_some(m.usage.reserved);
            m.upload(&mut t.totals, amount)
        })
    }
    pub fn settle(&self, id: &Id, charge: Option<Charge>, input: u64, output: u64) -> Result<()> {
        self.update(|_, t| {
            let (mut m, _) = t.extra.remove(id).ok_or(Error::StaleReply)?;
            if m.pending {
                m.settle(
                    &mut t.totals,
                    charge.unwrap_or(Charge::Unknown(None)),
                    input,
                    output,
                )?;
            } else if charge.is_some() {
                return Err(Error::RequestConflict);
            }
            m.release(&mut t.totals)
        })
    }
}
