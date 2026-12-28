use super::*;
#[derive(Serialize)]
pub struct Preview {
    pub root: RunId,
    pub requester: ActorId,
    pub parent: Option<SessionId>,
    pub lineage: Vec<Ancestor>,
    pub task: Assignment,
    pub resolution: Resolution,
    pub snapshot: Snapshot,
    pub role: Role,
    pub intent: Intent,
    pub expires_ms: u64,
    pub approval: String,
    #[serde(skip)]
    seal: String,
    #[serde(skip)]
    scope: String,
    #[serde(skip)]
    epoch: u64,
    #[serde(skip)]
    _lease: Lease,
}
impl Preview {
    fn stamp(&self) -> Result<String> {
        digest((
            &self.root,
            &self.requester,
            &self.parent,
            &self.lineage,
            &self.task,
            &self.resolution,
            &self.snapshot,
            &self.role,
            &self.intent,
            self.expires_ms,
            &self.scope,
            self.epoch,
        ))
    }
}
impl Caller {
    pub fn proposal(&self, task: Assignment, now: u64) -> Result<Preview> {
        self.engine.preview(self, task, Intent::Model, now)
    }
}
impl Coordinator {
    fn client_check(&self, c: &Caller, now: u64) -> Result<()> {
        if !Rc::ptr_eq(&self.0, &c.engine.0) {
            return Err(Error::WrongBinding);
        }
        c.check(now)?;
        (self.0.guard)()
    }
    pub(crate) fn parent_store(&self, binding: Option<&Binding>) -> Result<Option<SqlStore>> {
        binding
            .map(|b| {
                let s = self.database().attach(&self.owner().actor, &b.session_id)?;
                if s.binding() != b {
                    return Err(Error::StaleOwner);
                }
                Ok(s)
            })
            .transpose()
    }
    pub(super) fn available(&self, t: &Tree) -> BTreeMap<Id, Support> {
        let mut support = self.0.support.clone();
        support.retain(|id, _| !t.withdrawn.contains(id));
        for (id, route) in &mut support {
            let spent = t.totals.routes.get(id).map_or(0, Usage::allocated);
            let global = t
                .totals
                .remaining()
                .map(|n| n.saturating_sub(self.config().limits.interactive_reserve));
            let local = route
                .remaining_micros
                .into_iter()
                .chain(self.config().targets[id].max_micros)
                .min()
                .map(|n| n.saturating_sub(spent));
            route.remaining_micros = global.into_iter().chain(local).min();
        }
        support
    }
    pub fn preview(
        &self,
        c: &Caller,
        task: Assignment,
        intent: Intent,
        now: u64,
    ) -> Result<Preview> {
        self.client_check(c, now)?;
        if !c.admin && matches!(intent, Intent::Owner(_)) {
            return Err(Error::Denied);
        }
        let lease = self.pool().reserve(Kind::Request, None, 524288)?;
        let (tree, source, mut lineage, origin) = self.0.book.read(|e| {
            let t = Tree::load(e)?;
            self.current(&t, now)?;
            if !t.enabled
                || matches!(intent, Intent::Automatic(_))
                    && (!t.automatic || self.automatic_blocked()?)
            {
                return Err(Error::Denied);
            }
            if let Some(id) = &c.parent {
                let n: Node = e.node(id)?;
                if !matches!(n.state, State::Running | State::Parked)
                    || !n.can_recurse
                    || !self.config().roles[&n.receipt.role]
                        .children
                        .contains(&task.role)
                {
                    return Err(Error::Denied);
                }
                let mut lineage = n.ancestors;
                lineage.push(Ancestor {
                    id: id.clone(),
                    role: n.receipt.role,
                    target: n.receipt.target.clone(),
                });
                let b = match self.database().attach(&self.owner().actor, id) {
                    Ok(s) => Some(s.binding().clone()),
                    Err(Error::Unavailable) => None,
                    Err(e) => return Err(e),
                };
                Ok((
                    t,
                    Some((n.receipt.target, n.selected.destination)),
                    lineage,
                    b,
                ))
            } else {
                Ok((
                    t,
                    self.owner().source.clone(),
                    vec![],
                    self.owner().session.clone(),
                ))
            }
        })?;
        if !c.lineage && !lineage.is_empty() {
            return Err(Error::Denied);
        }
        let cfg = self.config();
        if lineage.len() >= cfg.limits.depth as usize || lineage.iter().any(|a| a.role == task.role)
        {
            return Err(Error::RequestConflict);
        }
        let support = self.available(&tree);
        let routing = Routing {
            support: &support,
            parent: source.as_ref().map(|(id, d)| (id, d)),
            local: &self.owner().host,
            workspace: &self.owner().workspace,
            allowed: &c.roles,
            guard: &self.0.privacy,
        };
        let mut resolution = cfg.resolve(&task, &intent, &routing)?;
        let r = &cfg.roles[&task.role];
        let mut snapshot = Snapshot::default();
        if let Some(pick) = &resolution.selected {
            let to = &pick.destination;
            if matches!(cfg.targets[&pick.target].backend, Backend::Peer { .. })
                && (lineage.iter().any(|a| a.target == pick.target)
                    || self
                        .owner()
                        .source
                        .as_ref()
                        .is_some_and(|(id, _)| *id == pick.target))
            {
                return Err(Error::RequestConflict);
            }
            if !c.lineage && !r.children.is_empty() {
                return Err(Error::Denied);
            }
            if !task.context.is_empty() || r.package.is_some() {
                let store = self.parent_store(origin.as_ref())?;
                snapshot = Snapshot::read(store.as_ref(), &task, r, to, &self.0.privacy, now)?;
                resolution.confirmation = true;
            }
            if !pick.guarded
                && (!task.context.is_empty()
                    || !r.children.is_empty()
                    || cfg.limits.limit_micros.is_some())
            {
                return Err(Error::Denied);
            }
        }
        let mut preview = Preview {
            root: self.owner().root.clone(),
            requester: c.actor.clone(),
            parent: c.parent.clone(),
            lineage: std::mem::take(&mut lineage),
            task,
            resolution,
            snapshot,
            role: r.clone(),
            intent,
            expires_ms: now
                .saturating_add(300000)
                .min(tree.deadline)
                .min(c.expires_ms),
            approval: String::new(),
            seal: String::new(),
            scope: c.key.clone(),
            epoch: tree.epoch,
            _lease: lease,
        };
        preview.approval = preview.stamp()?;
        preview.seal.clone_from(&preview.approval);
        Ok(preview)
    }
    /// Issue one durable admission. A missing consent stamp is permitted
    /// only for an owner-configured matching rule on the same recipient.
    pub fn admit(
        &self,
        c: &Caller,
        p: &Preview,
        approval: Option<&str>,
        now: u64,
    ) -> Result<Receipt> {
        self.client_check(c, now)?;
        if p.scope != c.key
            || p.root != self.owner().root
            || p.approval != p.seal
            || p.approval != p.stamp()?
            || p.expires_ms <= now
            || !c.roles.contains(&p.task.role)
            || p.resolution.confirmation && approval != Some(p.approval.as_str())
            || approval.is_some_and(|s| s != p.approval)
        {
            return Err(Error::Denied);
        }
        let selected = p.resolution.selected.as_ref().ok_or_else(|| {
            let blocked = match &p.intent {
                Intent::Owner(c) | Intent::Picked(c) if c.target.is_some() => c.target.as_ref(),
                _ => match &p.role.select {
                    Selection::Pinned { target } => Some(target),
                    _ => None,
                },
            };
            blocked
                .and_then(|id| p.resolution.exclusions.get(id).copied())
                .unwrap_or(Error::Unavailable)
        })?;
        let cfg = self.config();
        let hash = digest(("spawn", &p.task))?;
        let context_hash = digest(&p.snapshot)?;
        if p.snapshot.session.is_some() {
            let store = self.parent_store(p.snapshot.session.as_ref())?;
            let fresh = Snapshot::read(
                store.as_ref(),
                &p.task,
                &p.role,
                &selected.destination,
                &self.0.privacy,
                now,
            )?;
            if digest(&fresh)? != context_hash {
                return Err(Error::RevisionConflict);
            }
        }
        let automatic = matches!(p.intent, Intent::Automatic(_));
        let capacity = self.pool().policy().children;
        let _guard = self.pool().reserve(Kind::Control, None, 32768)?;
        self.update(|e, t| {
            if let Some(prior) = e.replay(&c.key, &p.task.nonce, &hash)? {
                return Ok(prior);
            }
            self.current(t, now)?;
            if t.withdrawn.contains(&selected.target) {
                return Err(Error::Unavailable);
            }
            if t.epoch != p.epoch
                || !t.enabled
                || automatic && (!t.automatic || self.automatic_blocked()?)
                || t.totals.exceeded
            {
                return Err(Error::Denied);
            }
            let mut deadline = t
                .deadline
                .min(now.saturating_add(p.role.timeout_ms))
                .min(c.expires_ms);
            if let Some(id) = &p.parent {
                let parent: Node = e.node(id)?;
                if !matches!(parent.state, State::Running | State::Parked) {
                    return Err(Error::Cancelled);
                }
                deadline = deadline.min(parent.receipt.expires_ms);
            }
            if deadline <= now {
                return Err(Error::Expired);
            }
            let ids = e.ids(None)?;
            if let Some((count, limit)) = c.limits {
                if limit.is_some() && !selected.guarded {
                    return Err(Error::Denied);
                }
                let mut children = 0;
                let mut total = 0u64;
                for prior in &ids {
                    let node: Node = e.node(prior)?;
                    if node.scope != c.key {
                        continue;
                    }
                    children += 1;
                    let used = &node.meter.usage;
                    if limit.is_some() && (used.unpriced > 0 || used.unpriced_reserved > 0) {
                        return Err(Error::Budget);
                    }
                    total = total.checked_add(used.allocated()).ok_or(Error::Budget)?;
                }
                if children >= count
                    || limit.is_some_and(|max| {
                        selected
                            .maximum_micros
                            .is_none_or(|n| total.checked_add(n).is_none_or(|sum| sum > max))
                    })
                {
                    return Err(Error::Budget);
                }
            }
            if ids.len() >= cfg.limits.descendants as usize {
                return Err(Error::Budget);
            }
            if e.ids(Some("queued"))?.len() >= capacity.wait_queue as usize
                || capacity.max_active == 0
            {
                return Err(Error::Busy);
            }
            let siblings = e.siblings(p.parent.as_ref())?;
            if siblings >= cfg.limits.fanout {
                return Err(Error::Budget);
            }
            let target = &cfg.targets[&selected.target];
            let category = Category::Child;
            #[cfg(feature = "media")]
            let category = if matches!(target.backend, Backend::Image { .. }) {
                Category::Image
            } else {
                category
            };
            let meter = Meter::hold(
                &mut t.totals,
                &cfg.limits,
                category,
                Some((&selected.target, target)),
                selected.maximum_micros,
            )?;
            if self.0.support[&selected.target]
                .remaining_micros
                .is_some_and(|n| t.totals.routes[&selected.target].allocated() > n)
            {
                return Err(Error::Budget);
            }
            let id = SessionId::new(random_id("child")?)?;
            let receipt = Receipt {
                child: id.clone(),
                root: self.owner().root.clone(),
                parent: p.parent.clone(),
                role: p.task.role.clone(),
                target: selected.target.clone(),
                admitted_ms: now,
                expires_ms: deadline,
            };
            let node = Node {
                receipt: receipt.clone(),
                scope: c.key.clone(),
                ancestors: p.lineage.clone(),
                caller: c.actor.clone(),
                can_recurse: c.lineage && self.0.support[&selected.target].lineage,
                generation: 1,
                state: State::Queued,
                reason: p.resolution.reason,
                selected: selected.clone(),
                source: p.snapshot.session.clone(),
                context_hash,
                automatic,
                meter,
                attempt: 0,
                effect: None,
                error: None,
                mail: 0,
                followups: 0,
                progress: 0,
                native: None,
            };
            e.create(
                &id,
                p.parent.as_ref(),
                deadline,
                node.state.name(),
                &node,
                &p.task,
            )?;
            node.record(e, Change::Accepted, now)?;
            e.remember(&c.key, &p.task.nonce, &hash, &receipt)?;
            Ok(receipt)
        })
    }
}
