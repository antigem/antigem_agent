use super::*;
impl Authority {
    /// Register an execution session. The same local store cannot have two
    /// simultaneous service owners. Stale snapshots never reclaim a writer.
    pub fn open(store: SqlStore, config: Registration, privacy: Privacy) -> Result<Self> {
        Self::register(store, config, privacy, true)
    }
    pub fn reopen(store: SqlStore, config: Registration, privacy: Privacy) -> Result<Self> {
        Self::register(store, config, privacy, false)
    }
    fn register(
        store: SqlStore,
        config: Registration,
        privacy: Privacy,
        allow_changes: bool,
    ) -> Result<Self> {
        let binding = store.binding();
        config.validate(binding)?;
        clean(&privacy, &(&config, binding))?;
        let db = store.db();
        let _lease = db
            .budget()
            .reserve(Kind::Stream, Some(&binding.session_id), 128 << 10)?;
        let mut options = fs::OpenOptions::new();
        options.write(true).truncate(false).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options
                .mode(0o600)
                .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
        }
        let _owner = options
            .open(
                db.0.root
                    .join(format!(".host-{}", hash(&binding.session_id)?)),
            )
            .map_err(|_| Error::Storage)?;
        #[cfg(unix)]
        rustix::fs::flock(
            &_owner,
            rustix::fs::FlockOperation::NonBlockingLockExclusive,
        )
        .map_err(|_| Error::Busy)?;
        let tx = db.conn().unchecked_transaction().sql()?;
        store.summary()?;
        let owned:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM agent_nodes WHERE id=?1) OR EXISTS(SELECT 1 FROM editor_sessions WHERE session=?1)",[store.id()],|r|r.get(0)).sql()?;
        if owned {
            return Err(Error::Denied);
        }
        if tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM host_retired WHERE digest=?)",
                [hash(&binding.session_id)?],
                |r| r.get::<_, bool>(0),
            )
            .sql()?
        {
            return Err(Error::Denied);
        }
        let fingerprint = hash(&config)?;
        let identity = hash(&(config.platform, config.root, &config.resource))?;
        let prior = tx
            .query_row(
                "SELECT revision,fingerprint,disabled,identity,profile_revision FROM host_services WHERE session=?",
                [store.id()],
                |r| {
                    Ok((
                        r.get::<_, u64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Vec<u8>>(2)?,r.get::<_,String>(3)?,r.get::<_,u64>(4)?,
                    ))
                },
            )
            .optional()
            .sql()?;
        let disabled = if let Some((version, old, raw, prior_identity, profile)) = prior {
            if prior_identity != identity {
                return Err(Error::WrongBinding);
            }
            if profile > config.profile_revision {
                return Err(Error::RevisionConflict);
            }
            if version > config.revision
                || (!allow_changes && version != config.revision)
                || (version == config.revision && old != fingerprint)
            {
                return Err(Error::RevisionConflict);
            }
            tx.execute(
                "UPDATE host_services SET revision=?,fingerprint=?,profile_revision=? WHERE session=?",
                params![config.revision, fingerprint,config.profile_revision, store.id()],
            )
            .sql()?;
            // A prepared grant was never issued. An issued effect might have run.
            tx.execute(
                "UPDATE host_calls SET stage='cancelled' WHERE session=? AND stage='prepared'",
                [store.id()],
            )
            .sql()?;
            tx.execute(
                "UPDATE host_calls SET stage='review' WHERE session=? AND stage='dispatched'",
                [store.id()],
            )
            .sql()?;
            decode(&raw)?
        } else {
            if !allow_changes {
                return Err(Error::Unavailable);
            }
            let empty = BTreeSet::new();
            tx.execute(
                "INSERT INTO host_services VALUES(?,?,?,?,?,?)",
                params![
                    store.id(),
                    config.revision,
                    fingerprint,
                    encode(&empty)?,
                    identity,
                    config.profile_revision
                ],
            )
            .sql()?;
            empty
        };
        tx.commit().sql()?;
        let endpoint = Endpoint {
            owner: binding.clone(),
            platform: config.platform,
            root: config.root,
            resource: config.resource.clone(),
            configuration: config.revision,
            profile_revision: config.profile_revision,
        };
        Ok(Self {
            store,
            config,
            endpoint,
            privacy,
            clock: Cell::new(0),
            channels: BTreeMap::new(),
            disabled,
            epochs: BTreeMap::new(),
            approvals: BTreeMap::new(),
            feeds: vec![],
            control: RefCell::new(vec![]),
            live: false,
            vault: None,
            foreground: false,
            active: None,
            _owner,
            _lease,
        })
    }
    /// Explicit local retirement removes the routing journal only after all
    /// outstanding work is settled. Never reuse an old linked session ID.
    pub fn retire(self) -> Result<()> {
        let tx = self.store.db().conn().unchecked_transaction().sql()?;
        let s = self.store.summary()?;
        if self.active.is_some()
            || !self.channels.is_empty()
            || self.outstanding()?.is_some()
            || s.phase != Phase::Idle
            || s.queued != 0
        {
            return Err(Error::Busy);
        }
        tx.execute(
            "INSERT INTO host_retired VALUES(?)",
            [hash(&s.binding.session_id)?],
        )
        .sql()?;
        tx.execute(
            "DELETE FROM host_services WHERE session=?",
            [self.store.id()],
        )
        .sql()?;
        tx.commit().sql()
    }
    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }
    pub fn enabled(&self, service: Service) -> bool {
        self.config.enabled.contains(&service) && !self.disabled.contains(&service)
    }
    pub(super) fn time(&self, now: u64) -> Result<()> {
        if now < self.clock.get() {
            return Err(Error::Expired);
        }
        self.clock.set(now);
        Ok(())
    }
    fn invalidate(&mut self, s: Service) -> Result<()> {
        let epoch = self.epochs.entry(s).or_default();
        *epoch = epoch.checked_add(1).ok_or(Error::Budget)?;
        self.approvals.clear();
        if self.active.as_ref().is_some_and(|a| a.guard.service == s) {
            self.interrupt()?
        }
        Ok(())
    }
    pub fn disable(&mut self, service: Service, blocked: bool) -> Result<()> {
        self.store.summary()?;
        if !self.config.enabled.contains(&service) {
            return Err(Error::Unsupported);
        }
        // A failed durable disable still takes effect in this process.
        if blocked {
            self.disabled.insert(service);
        }
        self.invalidate(service)?;
        let mut next = self.disabled.clone();
        if !blocked {
            next.remove(&service);
        }
        self.store
            .db()
            .conn()
            .execute(
                "UPDATE host_services SET disabled=? WHERE session=?",
                params![encode(&next)?, self.store.id()],
            )
            .sql()?;
        self.disabled = next;
        Ok(())
    }
    /// Only a successful local identity and permission recheck can restore a resource.
    pub fn availability(&mut self, resource: &RequestId, live: bool) -> Result<()> {
        self.live = live && *resource == self.config.resource;
        if !self.live {
            self.approvals.clear();
            self.channels.clear();
            self.interrupt()?;
        }
        if *resource != self.config.resource {
            return Err(Error::WrongBinding);
        }
        Ok(())
    }
    pub fn foreground(&mut self, active: bool) -> Result<()> {
        self.foreground = active;
        if !active {
            self.invalidate(Service::Camera)?;
            self.invalidate(Service::Decide)?;
        }
        Ok(())
    }
    pub fn credential(&mut self, revision: u64, expires_ms: u64) -> Result<()> {
        if revision == 0 || self.vault.is_some_and(|v| revision <= v.0) {
            return Err(Error::RevisionConflict);
        }
        self.vault = Some((revision, expires_ms));
        self.invalidate(Service::Send)
    }
    pub fn connect(&mut self, peer: Peer) -> Result<Channel> {
        self.store.summary()?;
        if !self.live {
            return Err(Error::Unavailable);
        }
        clean(&self.privacy, &peer)?;
        if peer.installation == self.endpoint.owner.host
            || peer.pin_revision == 0
            || peer.connection_generation == 0
        {
            return Err(Error::WrongBinding);
        }
        let key = (peer.installation.clone(), peer.profile.clone());
        if self.channels.len() >= MAX_CHANNELS && !self.channels.contains_key(&key) {
            return Err(Error::Busy);
        }
        let channel = Channel::viewer(peer, self.endpoint.clone())?;
        let peer = channel.peer();
        let changed=self.store.db().conn().execute("INSERT INTO host_channels VALUES(?,?,?,?,?)
            ON CONFLICT(session,installation,profile) DO UPDATE SET pin=excluded.pin,generation=excluded.generation
            WHERE excluded.pin>pin OR (excluded.pin=pin AND excluded.generation>generation)",
            params![self.store.id(),peer.installation.as_str(),peer.profile.as_str(),peer.pin_revision,peer.connection_generation]).sql()?;
        if changed != 1 {
            return Err(Error::StaleOwner);
        }
        if let Some(old) = self.channels.insert(key, channel.token.clone()) {
            self.approvals.clear();
            if self
                .active
                .as_ref()
                .is_some_and(|v| v.guard.channel.token == old)
            {
                self.interrupt()?
            }
        }
        Ok(channel)
    }
    pub fn disconnect(&mut self, channel: &Channel) -> Result<()> {
        let key = (
            channel.peer.installation.clone(),
            channel.peer.profile.clone(),
        );
        if self.channels.get(&key) != Some(&channel.token) {
            return Err(Error::StaleOwner);
        }
        self.channels.remove(&key);
        self.approvals.clear();
        if self
            .active
            .as_ref()
            .is_some_and(|v| v.guard.channel == *channel)
        {
            self.interrupt()?
        }
        Ok(())
    }
    pub(super) fn verify(&self, g: &Guard, now: u64) -> Result<()> {
        self.time(now)?;
        self.store.summary()?;
        let c = &g.channel;
        if now >= g.expires {
            return Err(Error::Expired);
        }
        if !self.live {
            return Err(Error::Unavailable);
        }
        if c.endpoint != self.endpoint
            || self
                .channels
                .get(&(c.peer.installation.clone(), c.peer.profile.clone()))
                != Some(&c.token)
        {
            return Err(Error::StaleOwner);
        }
        if !self.enabled(g.service) || g.epoch != *self.epochs.get(&g.service).unwrap_or(&0) {
            return Err(Error::Denied);
        }
        if g.service == Service::Send && !self.vault.is_some_and(|(_, exp)| exp > now) {
            return Err(Error::Authentication);
        }
        if g.service == Service::Camera
            && (!self.foreground || c.peer.principal != Principal::Human)
        {
            return Err(Error::Denied);
        }
        if g.service == Service::Decide
            && (c.peer.principal != Principal::Human
                || (!self.foreground && self.config.platform != Platform::HeadlessLinux))
        {
            return Err(Error::Denied);
        }
        Ok(())
    }
    /// The frame can only select one of the host's declared, enabled operations.
    pub fn review(&self, channel: &Channel, raw: &[u8], now: u64) -> Result<Review> {
        if raw.is_empty() || raw.len() > CHUNK {
            return Err(Error::TooLarge);
        }
        let budget = self.store.db().budget();
        // Decode small control frames even when data traffic fills its
        // allowance. Ordinary frames cannot retain any control capacity.
        let scratch = if raw.len() <= 2048 {
            budget.reserve(Kind::Control, None, 16 << 10)?
        } else {
            budget.reserve(
                Kind::Stream,
                Some(&self.endpoint.owner.session_id),
                128 << 10,
            )?
        };
        let frame: Frame = decode(raw)?;
        if frame.schema != VERSION {
            return Err(Error::IncompatibleVersion);
        }
        if frame.scope != channel.scope || frame.generation != channel.peer.connection_generation {
            return Err(Error::WrongBinding);
        }
        if frame.deadline_ms.saturating_sub(now) > MAX_MS {
            return Err(Error::Expired);
        }
        let service = frame.operation.service();
        let (_lease, _control) = match service {
            Service::Cancel | Service::Inspect | Service::Decide => {
                if raw.len() > 2048 {
                    return Err(Error::TooLarge);
                }
                let mut slots = self.control.borrow_mut();
                slots.retain(|(_, slot)| slot.strong_count() != 0);
                if slots.iter().filter(|(kind, _)| *kind == service).count() >= 2 {
                    return Err(Error::Busy);
                }
                let lease = budget.reserve(Kind::Control, None, 128 << 10)?;
                let slot = Rc::new(());
                slots.push((service, Rc::downgrade(&slot)));
                (lease, Some(slot))
            }
            _ => (
                budget.reserve(
                    Kind::Stream,
                    Some(&self.endpoint.owner.session_id),
                    256 << 10,
                )?,
                None,
            ),
        };
        drop(scratch);
        let guard = Guard {
            channel: channel.clone(),
            service,
            epoch: *self.epochs.get(&service).unwrap_or(&0),
            expires: frame.deadline_ms,
        };
        self.verify(&guard, now)?;
        frame.operation.validate()?;
        clean(&self.privacy, &frame)?;
        let stamp = hash(&(&frame, &channel.token, guard.epoch, &self.vault))?;
        let operator_key = hash(&(
            &channel.peer,
            &channel.endpoint,
            &frame,
            guard.epoch,
            &self.vault,
        ))?;
        let decision_preview = if let Operation::Decide {
            request,
            decision,
            approval_digest,
            ..
        } = &frame.operation
        {
            Some(self.approval(channel, request, decision, approval_digest, now)?)
        } else {
            None
        };
        Ok(Review {
            _control,
            decision_preview,
            guard,
            peer: channel.peer.clone(),
            endpoint: channel.endpoint.clone(),
            frame,
            stamp,
            operator_key,
            _lease,
        })
    }
    pub fn approve(&self, review: Review, stamp: &str, now: u64) -> Result<Grant> {
        self.verify(&review.guard, now)?;
        if self.config.platform == Platform::HeadlessLinux || review.stamp != stamp {
            return Err(Error::Denied);
        }
        Ok(Grant(review))
    }
    /// Local operator provisioning only. No wildcards, stored peer grants or
    /// implicit fallback to a phone callback on a headless target.
    pub fn provision_once(&mut self, operator_key: &str, expires: u64, now: u64) -> Result<()> {
        self.time(now)?;
        if self.config.platform != Platform::HeadlessLinux
            || operator_key.len() != 64
            || !operator_key.bytes().all(|b| b.is_ascii_hexdigit())
            || expires <= now
            || expires - now > MAX_MS
        {
            return Err(Error::Denied);
        }
        self.approvals.retain(|_, exp| *exp > now);
        if self.approvals.len() >= 16 {
            return Err(Error::Busy);
        }
        self.approvals.insert(operator_key.into(), expires);
        Ok(())
    }
    pub fn from_policy(&mut self, mut review: Review, now: u64) -> Result<Grant> {
        self.verify(&review.guard, now)?;
        let expires = self
            .approvals
            .remove(&review.operator_key)
            .ok_or(Error::Denied)?;
        review.guard.expires = review.guard.expires.min(expires);
        self.verify(&review.guard, now)?;
        Ok(Grant(review))
    }
}
