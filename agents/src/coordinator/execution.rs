use super::*;
use std::sync::OnceLock;
use tokio::time::Instant;
static CAPACITY: OnceLock<watch::Sender<()>> = OnceLock::new();
fn capacity() -> &'static watch::Sender<()> {
    CAPACITY.get_or_init(|| watch::channel(()).0)
}

/// The worker claim is single-owner. Dropping it mid-run leaves a visible
/// review record, with the reservation and all effect receipts intact.
pub struct Run {
    engine: Coordinator,
    id: SessionId,
    generation: u64,
    slot: Option<ChildSlot>,
    _lease: Lease,
    start: Instant,
    base_ms: u64,
    closed: bool,
}
pub struct Schedule {
    pub run: Option<Run>,
    pub wake_ms: Option<u64>,
    pub queued: bool,
}
fn active(e: &Entry<'_>, target: &Id) -> Result<(usize, usize)> {
    let (mut count, mut route) = (0, 0);
    for state in ["running", "approval", "cancelling"] {
        for id in e.ids(Some(state))? {
            count += 1;
            if e.node::<Node>(&id)?.receipt.target == *target {
                route += 1
            }
        }
    }
    Ok((count, route))
}
impl Coordinator {
    pub fn capacity_changes(&self) -> watch::Receiver<()> {
        capacity().subscribe()
    }
    pub fn outstanding(&self) -> Result<u16> {
        self.0.book.read(|e| e.outstanding())
    }
    pub fn schedule(&self, now: u64) -> Result<Schedule> {
        (self.0.guard)()?;
        let pool = self.pool();
        let (next, active_count) = self.0.book.read(|e| Ok((e.queued_until()?, e.active()?)))?;
        if next.is_none()
            || next.is_some_and(|end| end > now)
                && (active_count >= self.config().limits.active
                    || pool.stats().active_children >= pool.policy().children.max_active)
        {
            return Ok(Schedule {
                run: None,
                wake_ms: next,
                queued: next.is_some(),
            });
        }
        let mut wake = None;
        let mut waiting = false;
        let admitted = self.update(|e, t| {
            let mut chosen = None;
            let mut priority = u8::MAX;
            for id in e.ids(Some("queued"))? {
                let mut n: Node = e.node(&id)?;
                let deadline = n.receipt.expires_ms;
                if now >= deadline
                    || now < t.created_ms
                    || n.automatic && self.automatic_blocked()?
                {
                    let reason = if now >= deadline {
                        Error::Expired
                    } else {
                        Error::Denied
                    };
                    finalize(
                        e,
                        t,
                        &mut n,
                        Outcome::Refused,
                        Findings::default(),
                        Some(reason),
                        now,
                    )?;
                    continue;
                }
                if n.state != State::Queued {
                    return Err(Error::Storage);
                }
                waiting = true;
                wake = Some(wake.unwrap_or(u64::MAX).min(deadline));
                let rank =
                    u8::from(n.automatic && now.saturating_sub(n.receipt.admitted_ms) < 30000);
                if rank >= priority {
                    continue;
                }
                let until = e.blocked_until(&n.selected.bucket)?;
                if until > now {
                    wake = Some(until.min(wake.unwrap_or(u64::MAX)));
                    continue;
                }
                let target = &self.config().targets[&n.receipt.target];
                let (count, route) = active(e, &n.receipt.target)?;
                if count >= self.config().limits.active as usize
                    || target.max_active.is_some_and(|m| route >= m as usize)
                {
                    continue;
                }
                priority = rank;
                chosen = Some(n);
                if priority == 0 {
                    break;
                }
            }
            let Some(mut n) = chosen else { return Ok(None) };
            self.current(t, now)?;
            let slot = match pool.begin_child(n.id()) {
                Err(Error::Busy) => return Ok(None),
                x => x?,
            };
            let size = 196608 + self.pool().policy().children.report_kib * 1024;
            let lease = pool.reserve(Kind::Child, Some(n.id()), size)?;
            n.state = State::Running;
            n.record(e, Change::Started, now)?;
            Ok(Some((n.receipt.child, n.generation, slot, lease)))
        })?;
        let run = admitted.map(|(id, generation, slot, lease)| Run {
            engine: self.clone(),
            id,
            generation,
            slot: Some(slot),
            _lease: lease,
            start: Instant::now(),
            base_ms: now,
            closed: false,
        });
        Ok(Schedule {
            run,
            wake_ms: wake,
            queued: waiting,
        })
    }
    /// Only an unsent assignment or a proven Ready session with no earlier
    /// provider attempt is restartable. Anything else needs reconciliation.
    pub fn resume(&self, actor: &ActorId, id: &SessionId, expected: u64, now: u64) -> Result<()> {
        if actor != &self.owner().actor {
            return Err(Error::Denied);
        }
        (self.0.guard)()?;
        let (n, task) = self
            .0
            .book
            .read(|e| Ok((e.node::<Node>(id)?, e.task::<Assignment>(id)?)))?;
        if n.state != State::Review || n.generation != expected {
            return Err(Error::StaleReply);
        }
        if n.effect.is_some()
            || n.meter.pending
            || n.meter.usage.attempts > 0
            || n.meter.usage.tools > 0
        {
            return Err(Error::DeliveryUnknown);
        }
        if n.receipt.expires_ms <= now || n.receipt.parent.is_some() {
            return Err(Error::Expired);
        }
        let r = self
            .config()
            .roles
            .get(&n.receipt.role)
            .ok_or(Error::Unavailable)?;
        let allowed = BTreeSet::from([n.receipt.role.clone()]);
        let routing = Routing {
            support: &self.0.support,
            parent: self.owner().source.as_ref().map(|(id, d)| (id, d)),
            local: &self.owner().host,
            workspace: &self.owner().workspace,
            allowed: &allowed,
            guard: &self.0.privacy,
        };
        let check = self
            .config()
            .resolve(
                &task,
                &Intent::Owner(Choice {
                    target: Some(n.receipt.target.clone()),
                    override_pin: true,
                }),
                &routing,
            )?
            .selected
            .ok_or(Error::Unavailable)?;
        if digest(&check)? != digest(&n.selected)? {
            return Err(Error::WrongBinding);
        }
        let source = self.parent_store(n.source.as_ref())?;
        if digest(Snapshot::read(
            source.as_ref(),
            &task,
            r,
            &check.destination,
            &self.0.privacy,
            now,
        )?)? != n.context_hash
        {
            return Err(Error::RevisionConflict);
        }
        match self.database().attach(actor, id) {
            Ok(s) => {
                let status = s.summary()?;
                if status.phase != antigem_store::Phase::Ready
                    || s.binding().host != check.destination.host
                    || s.binding().workspace != check.destination.workspace
                    || s.binding().profile != check.destination.profile
                    || s.binding().provider != check.destination.provider
                    || s.binding().account != check.destination.account
                {
                    return Err(Error::WrongBinding);
                }
            }
            Err(Error::Unavailable) => {}
            Err(e) => return Err(e),
        }
        self.update(|e, t| {
            self.current(t, now)?;
            if !t.enabled
                || t.withdrawn.contains(&n.receipt.target)
                || n.automatic && self.automatic_blocked()?
            {
                return Err(Error::Denied);
            }
            let mut node: Node = e.node(id)?;
            if node.state != State::Review || node.generation != expected {
                return Err(Error::StaleReply);
            }
            if e.ids(Some("queued"))?.len() >= self.pool().policy().children.wait_queue as usize {
                return Err(Error::Busy);
            }
            node.generation = node.generation.checked_add(1).ok_or(Error::Budget)?;
            node.state = State::Queued;
            node.error = None;
            node.record(e, Change::Resumed, now)
        })
    }
}
impl Run {
    pub fn now(&self) -> u64 {
        self.base_ms
            .saturating_add(self.start.elapsed().as_millis() as u64)
    }
    pub fn id(&self) -> &SessionId {
        &self.id
    }
    pub fn coordinator(&self) -> &Coordinator {
        &self.engine
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    fn identity(&self, e: &Entry<'_>) -> Result<Node> {
        let n: Node = e.node(&self.id)?;
        if n.generation != self.generation || n.state.terminal() {
            return Err(Error::StaleOwner);
        }
        Ok(n)
    }
    fn verify(&self, n: &Node, now: u64) -> Result<()> {
        if n.state == State::Cancelling {
            return Err(Error::Cancelled);
        }
        if now >= n.receipt.expires_ms || now < n.receipt.admitted_ms {
            return Err(Error::Expired);
        }
        if n.automatic && self.engine.automatic_blocked()? {
            return Err(Error::Denied);
        }
        Ok(())
    }
    pub fn status(&self) -> Result<Detail> {
        self.engine.0.book.read(|e| Ok(self.identity(e)?.detail()))
    }
    pub fn check(&self, now: u64) -> Result<()> {
        (self.engine.0.guard)()?;
        self.engine.0.book.read(|e| {
            self.engine.current(&Tree::load(e)?, now)?;
            self.verify(&self.identity(e)?, now)
        })
    }
    pub(super) fn change<T>(
        &self,
        now: u64,
        f: impl FnOnce(&Entry<'_>, &mut Tree, &mut Node) -> Result<T>,
    ) -> Result<T> {
        (self.engine.0.guard)()?;
        self.engine.update(|e, t| {
            self.engine.current(t, now)?;
            let mut n = self.identity(e)?;
            self.verify(&n, now)?;
            if n.state != State::Running {
                return Err(Error::Busy);
            }
            f(e, t, &mut n)
        })
    }
    pub fn assignment(&self, now: u64) -> Result<(Assignment, Snapshot)> {
        self.check(now)?;
        let (n, task) = self
            .engine
            .0
            .book
            .read(|e| Ok((self.identity(e)?, e.task::<Assignment>(&self.id)?)))?;
        let origin = self.engine.parent_store(n.source.as_ref())?;
        let r = &self.engine.config().roles[&task.role];
        let view = Snapshot::read(
            origin.as_ref(),
            &task,
            r,
            &n.selected.destination,
            &self.engine.0.privacy,
            now,
        )?;
        if digest(&view)? != n.context_hash {
            return Err(Error::RevisionConflict);
        }
        Ok((task, view))
    }
    pub fn caller(&self, now: u64) -> Result<Caller> {
        self.check(now)?;
        let n = self.engine.0.book.read(|e| self.identity(e))?;
        if !n.can_recurse {
            return Err(Error::Denied);
        }
        let roles = self.engine.config().roles[&n.receipt.role].children.clone();
        self.engine.caller(
            ActorId::new(self.id.as_str())?,
            Some(self.id.clone()),
            roles,
            n.receipt.expires_ms,
            true,
            false,
        )
    }
    pub fn cooldown(&self, now: u64) -> Result<u64> {
        self.check(now)?;
        self.engine.0.book.read(|e| {
            let n = self.identity(e)?;
            Ok(e.blocked_until(&n.selected.bucket)?.saturating_sub(now))
        })
    }
    pub fn rate_limited(&self, now: u64, delay_ms: u64) -> Result<()> {
        self.change(now, |e, _, n| {
            let until_ms = now
                .checked_add(delay_ms)
                .filter(|m| *m <= i64::MAX as u64)
                .ok_or(Error::InvalidMessage)?;
            e.suspend(&n.selected.bucket, until_ms, now)?;
            n.record(e, Change::RateLimited { until_ms }, now)
        })
    }
    pub fn attempt(&self, number: u16, now: u64) -> Result<()> {
        self.change(now, |e, t, n| {
            let role = &self.engine.config().roles[&n.receipt.role];
            if number == 0
                || number > n.selected.max_attempts
                || number > 1 && number != n.attempt + 1
                || number == 1 && n.meter.usage.requests >= role.max_requests.into()
            {
                return Err(Error::Budget);
            }
            if e.blocked_until(&n.selected.bucket)? > now {
                return Err(Error::RateLimited);
            }
            n.meter
                .attempt(&mut t.totals, &self.engine.config().limits, number > 1)?;
            n.attempt = number;
            n.record(e, Change::Attempt { number }, now)
        })
    }
    pub fn upload(&self, now: u64) -> Result<()> {
        // Recheck the parent snapshot and all package grants at the transfer
        // boundary. Never retain resolved memory inside the queue.
        self.assignment(now)?;
        self.change(now, |e, t, n| {
            if n.attempt == 0 {
                return Err(Error::Protocol);
            }
            if e.blocked_until(&n.selected.bucket)? > now {
                return Err(Error::RateLimited);
            }
            let count = match &self.engine.config().targets[&n.receipt.target].backend {
                Backend::Api { .. } => {
                    u64::from(self.engine.config().roles[&n.receipt.role].max_requests)
                }
                _ => 1,
            };
            n.meter
                .upload(&mut t.totals, n.selected.maximum_micros.map(|v| v / count))?;
            n.record(e, Change::Upload, now)
        })
    }
    pub fn settle(&self, charge: Charge, input: u64, output: u64, now: u64) -> Result<()> {
        self.engine.update(|e, t| {
            let mut n = self.identity(e)?;
            n.meter.settle(&mut t.totals, charge, input, output)?;
            n.attempt = 0;
            n.record(e, Change::Settled, now)
        })
    }
    pub fn message(&self, now: u64) -> Result<Option<(i64, Mail)>> {
        self.check(now)?;
        self.engine.0.book.read(|e| e.first(&self.id))
    }
    pub fn acknowledge_message(&self, seq: i64, now: u64) -> Result<()> {
        self.change(now, |e, _, n| {
            if e.first::<Mail>(&self.id)?.is_none_or(|(id, _)| id != seq) {
                return Err(Error::StaleReply);
            }
            e.consume(&self.id, seq)?;
            n.mail = n.mail.checked_sub(1).ok_or(Error::Storage)?;
            n.record(e, Change::Consumed, now)
        })
    }
    pub fn progress(&self, bytes: u64, now: u64) -> Result<()> {
        self.change(now, |e, _, n| {
            if n.progress >= 1024 {
                return Err(Error::Budget);
            }
            n.progress += 1;
            n.record(e, Change::Progress { bytes }, now)
        })
    }
    /// Take a path lock before presenting a write. The actual write still
    /// needs an engine permit and the host's descriptor and revision checks.
    pub fn tool(&self, name: &str, write_path: Option<&str>, now: u64) -> Result<()> {
        self.change(now, |e, t, n| {
            let r = &self.engine.config().roles[&n.receipt.role];
            if !r.permits_tool(name) || name == "apply_patch" && write_path.is_none() {
                return Err(Error::Denied);
            }
            if n.effect.is_some() {
                return Err(Error::Busy);
            }
            if n.meter.usage.tools >= r.max_tools.into()
                || t.totals.all.tools >= self.engine.config().limits.max_tools
            {
                return Err(Error::Budget);
            }
            if let Some(path) = write_path {
                if r.isolation == Isolation::ReadOnly
                    || path.is_empty()
                    || path.len() > 4096
                    || path.split('/').any(|c| matches!(c, "" | "." | ".."))
                    || path.contains(['\\', '\0'])
                {
                    return Err(Error::Denied);
                }
                let d = &n.selected.destination;
                let key = digest((&d.host, &d.workspace, path))?;
                if t.locks.insert(key.clone(), self.id.clone()).is_some() {
                    return Err(Error::RevisionConflict);
                }
                n.effect = Some(key);
            }
            n.meter.each(&mut t.totals, |u| u.tools += 1);
            n.record(e, Change::Tool, now)
        })
    }
    pub fn close_effect(&self, now: u64) -> Result<()> {
        self.engine.update(|e, t| {
            let mut n = self.identity(e)?;
            let lock = n.effect.take().ok_or(Error::StaleReply)?;
            if t.locks.remove(&lock).as_ref() != Some(&self.id) {
                return Err(Error::WrongBinding);
            }
            n.record(e, Change::EffectClosed, now)
        })
    }
    /// Wake on cancellation or deadline without polling an upstream model.
    pub async fn stopped(&self) -> Error {
        let mut rx = self.engine.wakeups();
        loop {
            rx.borrow_and_update();
            let now = self.now();
            if let Err(err) = self.check(now) {
                return err;
            }
            let end = match self.status() {
                Ok(s) => s.receipt.expires_ms,
                Err(e) => return e,
            };
            match tokio::time::timeout(Duration::from_millis(end.saturating_sub(now)), rx.changed())
                .await
            {
                Ok(Ok(())) => {}
                Ok(Err(_)) => return Error::Interrupted,
                Err(_) => return Error::Expired,
            }
        }
    }
    pub async fn ask(&self, tool: &str, preview: String, expires_ms: u64) -> Result<bool> {
        match self.question(tool, preview, expires_ms, vec![]).await? {
            Reply::Decision(v) => Ok(v),
            _ => Err(Error::Denied),
        }
    }
    pub async fn choose(&self, preview: String, choices: Vec<Id>, expires_ms: u64) -> Result<Id> {
        if choices.is_empty() || choices.len() > 32 {
            return Err(Error::Unavailable);
        }
        match self
            .question("select_target", preview, expires_ms, choices)
            .await?
        {
            Reply::Choice(id) => Ok(id),
            _ => Err(Error::Denied),
        }
    }
    async fn question(
        &self,
        tool: &str,
        preview: String,
        expires_ms: u64,
        choices: Vec<Id>,
    ) -> Result<Reply> {
        let id = DecisionId::new(random_id("permit")?)?;
        let now = self.now();
        if expires_ms <= now {
            return Err(Error::Expired);
        }
        if preview.len() > 131072 || tool.len() > 128 {
            return Err(Error::TooLarge);
        }
        self.engine.0.privacy.require_clean(&preview)?;
        self.engine.0.privacy.require_clean(tool)?;
        let lease =
            self.engine
                .pool()
                .reserve(Kind::Child, Some(&self.id), preview.len() as u64 + 8192)?;
        let decision = self.change(now, |e, _, n| {
            n.state = State::Approval;
            n.record(
                e,
                Change::Awaiting {
                    decision: id.clone(),
                },
                now,
            )?;
            Ok(Approval {
                id: id.clone(),
                child: self.id.clone(),
                ancestors: n.ancestors.clone(),
                actor: n.caller.clone(),
                tool: tool.to_owned(),
                choices,
                destination: n.selected.destination.clone(),
                preview,
                expires_ms: expires_ms.min(n.receipt.expires_ms),
            })
        })?;
        let (channel, rx) = oneshot::channel();
        let duration = Duration::from_millis(decision.expires_ms - now);
        self.engine.0.pending.borrow_mut().insert(
            id.clone(),
            Pending {
                approval: decision,
                channel,
                _lease: lease,
            },
        );
        let answer = tokio::select! {
            result=rx=>result.map_err(|_|Error::Cancelled),
            err=self.stopped()=>Err(err),
            _=tokio::time::sleep(duration)=>Err(Error::Timeout),
        };
        self.engine.0.pending.borrow_mut().remove(&id);
        if answer.is_err() {
            self.engine.update(|e, _| {
                let mut n = self.identity(e)?;
                if n.state == State::Approval {
                    n.state = State::Running;
                    n.record(e, Change::Decision { allowed: false }, self.now())?
                }
                Ok(())
            })?;
        }
        self.check(self.now())?;
        answer
    }
    fn release_slot(&mut self) {
        if let Some(slot) = self.slot.take() {
            drop(slot);
            capacity().send_replace(());
        }
    }
    pub async fn wait_children(
        &mut self,
        ids: &[SessionId],
        mode: WaitFor,
        timeout_ms: u64,
    ) -> Result<Vec<Detail>> {
        let now = self.now();
        let c = self.caller(now)?;
        for id in ids {
            c.status(id, now)?;
        }
        self.change(now, |e, _, n| {
            if n.effect.is_some() || n.meter.pending {
                return Err(Error::Busy);
            }
            n.state = State::Parked;
            n.record(e, Change::Parked, now)
        })?;
        self.release_slot();
        let result = tokio::select! {
            r=c.wait(ids,mode,timeout_ms,now)=>r,
            err=self.stopped()=>return Err(err),
        };
        let mut rx = capacity().subscribe();
        loop {
            rx.borrow_and_update();
            let now = self.now();
            self.check(now)?;
            let slot = self.engine.update(|e, _| {
                let mut n = self.identity(e)?;
                if n.state != State::Parked {
                    return Err(Error::StaleOwner);
                }
                let (count, route) = active(e, &n.receipt.target)?;
                let cfg = self.engine.config();
                if count >= cfg.limits.active as usize
                    || cfg.targets[&n.receipt.target]
                        .max_active
                        .is_some_and(|m| route >= m as usize)
                {
                    return Ok(None);
                }
                let slot = match self.engine.pool().begin_child(&self.id) {
                    Err(Error::Busy) => return Ok(None),
                    x => x?,
                };
                n.state = State::Running;
                n.record(e, Change::Resumed, now)?;
                Ok(Some(slot))
            })?;
            if let Some(slot) = slot {
                self.slot = Some(slot);
                return result;
            }
            tokio::select! {
                _=rx.changed()=>{},
                err=self.stopped()=>return Err(err),
            }
        }
    }
    pub fn finish(
        mut self,
        outcome: Outcome,
        mut findings: Findings,
        error: Option<Error>,
        now: u64,
    ) -> Result<()> {
        self.engine.screen(&mut findings)?;
        let result = self.engine.update(|e, t| {
            let mut n = self.identity(e)?;
            if n.state == State::Approval {
                return Err(Error::Busy);
            }
            if n.meter.pending || n.effect.is_some() || error == Some(Error::DeliveryUnknown) {
                n.state = State::Review;
                n.error = Some(Error::DeliveryUnknown);
                n.record(e, Change::Review, now)?;
                return Ok(());
            }
            let (outcome, error) = if n.state == State::Cancelling {
                (Outcome::Cancelled, Some(Error::Cancelled))
            } else if now >= n.receipt.expires_ms {
                (Outcome::Partial, Some(Error::Expired))
            } else {
                (outcome, error)
            };
            finalize(e, t, &mut n, outcome, findings, error, now)
        });
        if result.is_ok() {
            self.closed = true
        }
        result
    }
}
impl Drop for Run {
    fn drop(&mut self) {
        if !self.closed {
            let _ = self.engine.update(|e, _| {
                let mut n = self.identity(e)?;
                n.state = State::Review;
                n.error = Some(if n.effect.is_some() || n.meter.pending {
                    Error::DeliveryUnknown
                } else {
                    Error::Interrupted
                });
                n.record(e, Change::Review, self.now())
            });
            self.engine.prune();
        }
        self.release_slot()
    }
}
