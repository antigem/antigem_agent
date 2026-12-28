use super::*;

#[derive(Clone)]
pub struct Caller {
    pub(super) engine: Coordinator,
    pub(super) actor: ActorId,
    pub(super) parent: Option<SessionId>,
    pub(super) roles: BTreeSet<Id>,
    pub(super) expires_ms: u64,
    pub(super) lineage: bool,
    pub(super) admin: bool,
    pub(super) key: String,
    pub(super) limits: Option<(u16, Option<u64>)>,
}
#[derive(Clone, Debug, Serialize)]
pub struct RoleInfo {
    pub id: Id,
    pub name: String,
    pub purpose: String,
    pub selection: Selection,
    pub tools: BTreeSet<String>,
    pub servers: BTreeSet<Id>,
    pub history: bool,
    pub memory: bool,
    pub images: bool,
    pub invocation: Invocation,
    pub timeout_ms: u64,
    pub max_micros: Option<u64>,
}
#[derive(Debug, Serialize)]
pub struct Description {
    pub role: RoleInfo,
    pub currency: String,
    pub candidates: Vec<OptionInfo>,
    pub unavailable: BTreeMap<Id, Error>,
}
#[derive(Debug, Serialize)]
pub struct OptionInfo {
    pub target: Id,
    pub host: HostId,
    pub provider: ProviderId,
    pub model: String,
    pub revision: u64,
    pub max_micros: Option<u64>,
    pub guarded: bool,
    pub isolated: bool,
}
#[derive(Debug, Serialize)]
pub struct Page {
    pub events: Vec<(u64, Event)>,
    pub cursor: u64,
    pub more: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitFor {
    All,
    Any,
}
pub struct Subscription {
    caller: Caller,
    rx: watch::Receiver<u64>,
    cursor: u64,
    _guard: Waiter,
}
struct Waiter(Coordinator, Lease);
impl Drop for Waiter {
    fn drop(&mut self) {
        let w = &self.0.0.waiters;
        w.set(w.get() - 1);
        let _ = &self.1;
    }
}
impl Coordinator {
    /// Host-issued capability. Identity and recursion rights come from the
    /// authenticated connection, never from a requested role or message.
    pub fn client(
        &self,
        actor: ActorId,
        roles: BTreeSet<Id>,
        expires_ms: u64,
        lineage: bool,
    ) -> Result<Caller> {
        self.caller(actor, None, roles, expires_ms, lineage, false)
    }
    pub fn operator(&self) -> Result<Caller> {
        self.caller(
            self.owner().actor.clone(),
            None,
            self.config().roles.keys().cloned().collect(),
            u64::MAX,
            true,
            true,
        )
    }
    pub(super) fn caller(
        &self,
        actor: ActorId,
        parent: Option<SessionId>,
        roles: BTreeSet<Id>,
        expires_ms: u64,
        lineage: bool,
        admin: bool,
    ) -> Result<Caller> {
        if roles.len() > 64 {
            return Err(Error::TooLarge);
        }
        let key = digest((&self.owner().root, &actor, &parent, admin))?;
        Ok(Caller {
            engine: self.clone(),
            actor,
            parent,
            roles,
            expires_ms,
            lineage,
            admin,
            key,
            limits: None,
        })
    }
    pub fn wakeups(&self) -> watch::Receiver<u64> {
        self.0.signal.subscribe()
    }
    pub fn statuses(&self) -> Result<Vec<Detail>> {
        self.0.book.read(|e| {
            e.ids(None)?
                .iter()
                .map(|id| e.node::<Node>(id).map(|n| n.detail()))
                .collect()
        })
    }
}
impl Caller {
    /// Apply a caller ceiling inside the same transaction as the root hold.
    /// The stable actor scope retains previous children across reconnects.
    pub fn constrained(mut self, children: u16, micros: Option<u64>) -> Result<Self> {
        if self.admin || children == 0 || children > 256 || self.limits.is_some() {
            return Err(Error::Denied);
        }
        self.limits = Some((children, micros));
        Ok(self)
    }
    pub fn actor(&self) -> &ActorId {
        &self.actor
    }
    pub fn root(&self) -> &RunId {
        &self.engine.owner().root
    }
    pub(super) fn check(&self, now: u64) -> Result<()> {
        if now >= self.expires_ms {
            return Err(Error::Expired);
        }
        if !self.admin {
            (self.engine.0.guard)()?
        }
        Ok(())
    }
    pub(super) fn owned(&self, e: &Entry<'_>, id: &SessionId) -> Result<Node> {
        let n: Node = e.node(id)?;
        if !self.admin && (n.scope != self.key || !self.roles.contains(&n.receipt.role)) {
            return Err(Error::Denied);
        }
        Ok(n)
    }
    pub fn list(&self, now: u64) -> Result<Vec<RoleInfo>> {
        self.check(now)?;
        let cfg = self.engine.config();
        self.engine.0.book.read(|e| {
            let tree = Tree::load(e)?;
            if !tree.enabled || self.engine.current(&tree, now).is_err() {
                return Ok(vec![]);
            }
            Ok(cfg
                .visible(&self.roles)
                .into_iter()
                .filter_map(|id| {
                    let r = &cfg.roles[id];
                    if !self.admin && r.invocation == Invocation::Manual {
                        return None;
                    }
                    Some(RoleInfo {
                        id: id.clone(),
                        name: r.name.clone(),
                        purpose: r.purpose.clone(),
                        selection: r.select.clone(),
                        tools: r.tools.clone(),
                        servers: r.servers.clone(),
                        history: r.history,
                        memory: r.memory,
                        images: r.images,
                        invocation: r.invocation,
                        timeout_ms: r.timeout_ms,
                        max_micros: r.max_micros,
                    })
                })
                .collect())
        })
    }
    pub fn describe(&self, id: &Id, now: u64) -> Result<Description> {
        let role = self
            .list(now)?
            .into_iter()
            .find(|r| r.id == *id)
            .ok_or(Error::Unavailable)?;
        let config = self.engine.config();
        let owner = self.engine.owner();
        let r = &config.roles[id];
        self.engine.0.book.read(|e| {
            let tree = Tree::load(e)?;
            let support = self.engine.available(&tree);
            let routing = Routing {
                support: &support,
                parent: None,
                local: &owner.host,
                workspace: &owner.workspace,
                allowed: &self.roles,
                guard: &self.engine.0.privacy,
            };
            let mut out = Description {
                role,
                currency: config.limits.currency.clone(),
                candidates: vec![],
                unavailable: BTreeMap::new(),
            };
            for target in &r.targets {
                match config.candidate(target, r, &Context::default(), &routing) {
                    Ok(c) => out.candidates.push(OptionInfo {
                        target: target.clone(),
                        host: c.destination.host,
                        provider: c.destination.provider,
                        model: c.destination.model,
                        revision: c.destination.revision,
                        max_micros: c.maximum_micros,
                        guarded: c.guarded,
                        isolated: c.isolated.is_some(),
                    }),
                    Err(e) => {
                        out.unavailable.insert(target.clone(), e);
                    }
                }
            }
            Ok(out)
        })
    }
    pub fn lookup(&self, task: &Assignment, now: u64) -> Result<Option<Receipt>> {
        self.check(now)?;
        if !self.roles.contains(&task.role) {
            return Err(Error::Denied);
        }
        self.engine
            .0
            .book
            .read(|e| e.replay(&self.key, &task.nonce, &digest(("spawn", task))?))
    }
    pub fn status(&self, id: &SessionId, now: u64) -> Result<Detail> {
        self.check(now)?;
        self.engine.0.book.read(|e| Ok(self.owned(e, id)?.detail()))
    }
    pub fn result(&self, id: &SessionId, now: u64) -> Result<Report> {
        self.check(now)?;
        self.engine.0.book.read(|e| {
            if self.owned(e, id)?.state != State::Finished {
                return Err(Error::Busy);
            }
            let mut report: Report = e.result(id)?;
            if !self.admin {
                // Artifacts remain child-bound references. No body or local
                // path is returned through this interface.
                self.engine.screen(&mut report.findings)?;
            }
            Ok(report)
        })
    }
    pub fn events(&self, cursor: u64, limit: u16, now: u64) -> Result<Page> {
        self.check(now)?;
        self.engine.0.book.read(|e| {
            let mut rows = e.events::<Event>(cursor, limit)?;
            let next = rows.last().map_or(cursor, |r| r.0);
            if !self.admin {
                let mut filtered = Vec::new();
                for (n, event) in rows {
                    if event.scope == self.key && self.owned(e, &event.child).is_ok() {
                        filtered.push((n, event))
                    }
                }
                rows = filtered
            }
            Ok(Page {
                events: rows,
                cursor: next,
                more: next < e.cursor()?,
            })
        })
    }
    fn waiter(&self) -> Result<Waiter> {
        let w = &self.engine.0.waiters;
        if w.get() >= self.engine.config().limits.waiters {
            return Err(Error::Busy);
        }
        let lease = self.engine.pool().reserve(Kind::Queue, None, 2048)?;
        w.set(w.get() + 1);
        Ok(Waiter(self.engine.clone(), lease))
    }
    pub fn subscribe(&self, cursor: u64, now: u64) -> Result<Subscription> {
        self.check(now)?;
        let rx = self.engine.wakeups();
        if cursor > *rx.borrow() {
            return Err(Error::CursorGap);
        }
        Ok(Subscription {
            caller: self.clone(),
            rx,
            cursor,
            _guard: self.waiter()?,
        })
    }
    pub async fn wait(
        &self,
        children: &[SessionId],
        mode: WaitFor,
        timeout_ms: u64,
        now: u64,
    ) -> Result<Vec<Detail>> {
        self.check(now)?;
        if children.is_empty()
            || children.len() > 256
            || children.iter().collect::<BTreeSet<_>>().len() != children.len()
            || timeout_ms > 86400000
        {
            return Err(Error::InvalidMessage);
        }
        let _guard = self.waiter()?;
        let mut rx = self.engine.wakeups();
        let start = tokio::time::Instant::now();
        let until = start + Duration::from_millis(timeout_ms.min(self.expires_ms - now));
        loop {
            rx.borrow_and_update();
            self.check(now.saturating_add(start.elapsed().as_millis() as u64))?;
            let done = self.engine.0.book.read(|e| {
                let mut done = vec![];
                for id in children {
                    let node = self.owned(e, id)?;
                    if node.state.terminal() {
                        done.push(node.detail())
                    }
                }
                Ok(done)
            })?;
            if done.len() == children.len() || mode == WaitFor::Any && !done.is_empty() {
                return Ok(done);
            }
            tokio::time::timeout_at(until, rx.changed())
                .await
                .map_err(|_| Error::Timeout)?
                .map_err(|_| Error::Interrupted)?;
        }
    }
}
impl Subscription {
    pub async fn next(&mut self, limit: u16, timeout_ms: u64, now: u64) -> Result<Page> {
        self.caller.check(now)?;
        let start = tokio::time::Instant::now();
        let until = start
            + Duration::from_millis(timeout_ms.min(self.caller.expires_ms - now).min(86400000));
        loop {
            self.rx.borrow_and_update();
            let page = self.caller.events(
                self.cursor,
                limit,
                now.saturating_add(start.elapsed().as_millis() as u64),
            )?;
            self.cursor = page.cursor;
            if !page.events.is_empty() {
                return Ok(page);
            }
            if page.more {
                continue;
            }
            tokio::time::timeout_at(until, self.rx.changed())
                .await
                .map_err(|_| Error::Timeout)?
                .map_err(|_| Error::Interrupted)?;
        }
    }
}
