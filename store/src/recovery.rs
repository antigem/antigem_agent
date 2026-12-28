use super::*;
use antigem_engine::Clock;
pub use antigem_providers::recovery::{AttemptSnapshot, Restart};
impl SqlStore {
    pub fn save_attempt(&self, run: &RunId, step: u16, snapshot: &AttemptSnapshot) -> Result<()> {
        snapshot.policy.validate()?;
        if snapshot.attempts > snapshot.policy.max_attempts() || snapshot.remaining_ms > 86_400_000
        {
            return Err(Error::Budget);
        }
        let tx = self.db.conn().unchecked_transaction().sql()?;
        if self.summary()?.active_run.as_ref() != Some(run) {
            return Err(Error::StaleReply);
        }
        if let Some(old) = self.attempt(run, step)? {
            if snapshot.attempts < old.attempts
                || snapshot.policy != old.policy
                || old.retries_disabled && !snapshot.retries_disabled
                || old.receipt.is_some() && old.receipt != snapshot.receipt
                || snapshot.remaining_ms > old.remaining_ms && (old.extended || !snapshot.extended)
            {
                return Err(Error::RequestConflict);
            }
        }
        tx.execute(
            "INSERT OR REPLACE INTO requests VALUES(?,?,?,?)",
            params![self.id(), run.as_str(), step, encode(snapshot)?],
        )
        .sql()?;
        tx.commit().sql()
    }
    pub fn attempt(&self, run: &RunId, step: u16) -> Result<Option<AttemptSnapshot>> {
        self.summary()?;
        self.db
            .conn()
            .query_row(
                "SELECT snapshot FROM requests WHERE session=? AND run=? AND step=?",
                params![self.id(), run.as_str(), step],
                |r| r.get::<_, Vec<u8>>(0),
            )
            .optional()
            .sql()?
            .map(|b| decode(&b))
            .transpose()
    }
    /// Transfer ownership with compare-and-swap. A pending approval is never
    /// inherited. An uncertain attempt cannot become Ready by reopening.
    pub fn claim(&self, now: Clock) -> Result<Self> {
        let _guard = self.effect_lock()?;
        let tx = self.db.conn().unchecked_transaction().sql()?;
        if tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM agent_nodes WHERE id=? AND state!='finished')",
                [self.id()],
                |r| r.get::<_, bool>(0),
            )
            .sql()?
        {
            return Err(Error::Busy);
        }
        let next = self.recover_in(&tx, now.unix_ms, false)?;
        tx.commit().sql()?;
        Ok(next)
    }
    /// Called inside the tree's transaction when a trusted owner closes a
    /// reviewed branch. In that case even a Ready payload must be retired.
    pub(crate) fn recover_in(&self, tx: &Connection, now_ms: u64, retire: bool) -> Result<Self> {
        let summary = self.summary()?;
        if retire && summary.queued != 0 {
            return Err(Error::Busy);
        }
        let mut binding = self.binding.clone();
        binding.owner_generation = binding
            .owner_generation
            .checked_add(1)
            .ok_or(Error::Budget)?;
        let mut phase = summary.phase;
        let mut seq = summary.cursor;
        if !matches!(phase, Phase::Idle | Phase::Review) && (retire || phase != Phase::Ready) {
            let uncertain = matches!(
                phase,
                Phase::Dispatch | Phase::Partial | Phase::Effect | Phase::Backoff
            );
            let terminal = if uncertain {
                Data::NeedsReview {
                    error: Error::DeliveryUnknown,
                }
            } else {
                Data::Interrupted {}
            };
            let mut event = self.event(seq)?;
            seq += 1;
            event.owner_generation = binding.owner_generation;
            event.seq = seq;
            event.time = now_ms;
            event.data = terminal;
            event.cause_id = None;
            tx.execute(
                "INSERT INTO events VALUES(?,?,?)",
                params![self.id(), seq, encode(&event)?],
            )
            .sql()?;
            context::index_event(tx, self.id(), &event)?;
            self.interrupt_workflows(tx, now_ms)?;
            phase = if uncertain {
                Phase::Review
            } else {
                Phase::Idle
            };
        }
        let name = match phase {
            Phase::Idle => "idle",
            Phase::Ready => "ready",
            Phase::Review => "review",
            _ => return Err(Error::Storage),
        };
        let changed=tx.execute("UPDATE sessions SET binding=?,generation=?,seq=?,phase=?4,ready=CASE WHEN ?4='idle' THEN NULL ELSE ready END,run=CASE WHEN ?4='idle' THEN NULL ELSE run END,turn=CASE WHEN ?4='idle' THEN NULL ELSE turn END WHERE id=? AND generation=?",
            params![encode(&binding)?,binding.owner_generation,seq,name,self.id(),self.binding.owner_generation]).sql()?;
        if changed != 1 {
            return Err(Error::StaleOwner);
        }
        // A queued send retains its original identity and destination. Only
        // its owner fence changes. Approval commands are never queued.
        let mut queue = tx
            .prepare("SELECT position,command FROM queue WHERE session=? ORDER BY position")
            .sql()?;
        let mut rows = queue.query([self.id()]).sql()?;
        while let Some(row) = rows.next().sql()? {
            let mut cmd: Command = decode(&row.get::<_, Vec<u8>>(1).sql()?)?;
            cmd.expected_owner_generation = binding.owner_generation;
            tx.execute(
                "UPDATE queue SET command=? WHERE position=?",
                params![encode(&cmd)?, row.get::<_, u64>(0).sql()?],
            )
            .sql()?;
        }
        drop(rows);
        drop(queue);
        Ok(Self {
            db: self.db.clone(),
            binding,
            actor: self.actor.clone(),
        })
    }
    pub fn acknowledge(&self, decision: Resolution) -> Result<()> {
        let tx = self.db.conn().unchecked_transaction().sql()?;
        self.acknowledge_in(&tx, decision)?;
        tx.commit().sql()
    }
    pub(crate) fn acknowledge_in(&self, tx: &Connection, decision: Resolution) -> Result<()> {
        let summary = self.summary()?;
        if summary.phase != Phase::Review {
            return Err(Error::StaleReply);
        }
        tx.execute(
            "INSERT INTO resolutions VALUES(?,?,?,?)",
            params![
                self.id(),
                summary.cursor,
                self.actor.as_str(),
                format!("{decision:?}")
            ],
        )
        .sql()?;
        tx.execute(
            "UPDATE flow_runs SET state='resolved' WHERE session=? AND state='review'",
            [self.id()],
        )
        .sql()?;
        tx.execute("UPDATE sessions SET phase='idle' ,run=NULL,turn=NULL,active_effect=NULL,ready=NULL WHERE id=?",[self.id()]).sql()?;
        Ok(())
    }
    pub(crate) fn effect_lock(&self) -> Result<fs::File> {
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.db.0.root.join(format!(".effects-{}", self.id())))
            .map_err(|_| Error::Storage)?;
        #[cfg(unix)]
        rustix::fs::flock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive)
            .map_err(|_| Error::Busy)?;
        Ok(file)
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Resolution {
    ObservedApplied,
    ObservedNotApplied,
    AbandonWithoutReplay,
}
