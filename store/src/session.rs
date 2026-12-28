use super::*;
use antigem_engine::EventPage;
use antigem_engine::{Request, Session, SessionStore};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Idle,
    Ready,
    Dispatch,
    Partial,
    Approval,
    Effect,
    Result,
    Backoff,
    Review,
}
impl Phase {
    fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Ready => "ready",
            Self::Dispatch => "dispatch",
            Self::Partial => "partial",
            Self::Approval => "approval",
            Self::Effect => "effect",
            Self::Result => "result",
            Self::Backoff => "backoff",
            Self::Review => "review",
        }
    }
    fn parse(s: &str) -> Result<Self> {
        [
            Self::Idle,
            Self::Ready,
            Self::Dispatch,
            Self::Partial,
            Self::Approval,
            Self::Effect,
            Self::Result,
            Self::Backoff,
            Self::Review,
        ]
        .into_iter()
        .find(|p| p.name() == s)
        .ok_or(Error::Storage)
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct Summary {
    pub binding: Binding,
    pub cursor: u64,
    pub phase: Phase,
    pub active_run: Option<RunId>,
    pub active_turn: Option<TurnId>,
    pub effect: Option<EffectId>,
    pub source: Option<SessionId>,
    pub queued: u64,
}
#[derive(Clone)]
pub struct SqlStore {
    pub(crate) db: Database,
    pub(crate) binding: Binding,
    pub(crate) actor: ActorId,
}
fn read_summary(c: &Connection, actor: &ActorId, id: &SessionId) -> Result<Summary> {
    let mut stmt=c.prepare_cached("SELECT binding,seq,phase,run,turn,active_effect,source,
        (SELECT count(*) FROM queue WHERE session=sessions.id) FROM sessions WHERE actor=? AND id=?").sql()?;
    let mut rows = stmt.query([actor.as_str(), id.as_str()]).sql()?;
    let row = rows.next().sql()?.ok_or(Error::Unavailable)?;
    let binding: Binding = decode(&row.get::<_, Vec<u8>>(0).sql()?)?;
    if &binding.session_id != id {
        return Err(Error::Storage);
    }
    Ok(Summary {
        binding,
        cursor: row.get(1).sql()?,
        phase: Phase::parse(&row.get::<_, String>(2).sql()?)?,
        active_run: row
            .get::<_, Option<String>>(3)
            .sql()?
            .map(RunId::new)
            .transpose()?,
        active_turn: row
            .get::<_, Option<String>>(4)
            .sql()?
            .map(TurnId::new)
            .transpose()?,
        effect: row
            .get::<_, Option<String>>(5)
            .sql()?
            .map(EffectId::new)
            .transpose()?,
        source: row
            .get::<_, Option<String>>(6)
            .sql()?
            .map(SessionId::new)
            .transpose()?,
        queued: row.get(7).sql()?,
    })
}
impl Database {
    pub fn create(&self, actor: &ActorId, binding: Binding) -> Result<SqlStore> {
        if binding.owner_generation != 1 {
            return Err(Error::InvalidMessage);
        }
        self.require_space(4096)?;
        self.conn()
            .execute(
                "INSERT INTO sessions(id,actor,binding,generation) VALUES(?,?,?,1)",
                params![
                    binding.session_id.as_str(),
                    actor.as_str(),
                    encode(&binding)?
                ],
            )
            .sql()?;
        Ok(SqlStore {
            db: self.clone(),
            binding,
            actor: actor.clone(),
        })
    }
    pub fn list(
        &self,
        actor: &ActorId,
        after: Option<&SessionId>,
        limit: u16,
    ) -> Result<Vec<Summary>> {
        if !(1..=MAX_PAGE).contains(&limit) {
            return Err(Error::InvalidMessage);
        }
        let mut query = self
            .conn()
            .prepare_cached("SELECT id FROM sessions WHERE actor=? AND id>? ORDER BY id LIMIT ?")
            .sql()?;
        let mut rows = query
            .query(params![
                actor.as_str(),
                after.map_or("", SessionId::as_str),
                limit
            ])
            .sql()?;
        let mut result = vec![];
        while let Some(row) = rows.next().sql()? {
            let id = SessionId::new(row.get::<_, String>(0).sql()?)?;
            result.push(read_summary(self.conn(), actor, &id)?)
        }
        Ok(result)
    }
    pub fn attach(&self, actor: &ActorId, id: &SessionId) -> Result<SqlStore> {
        let summary = read_summary(self.conn(), actor, id)?;
        Ok(SqlStore {
            db: self.clone(),
            binding: summary.binding,
            actor: actor.clone(),
        })
    }
}
impl SqlStore {
    pub fn actor(&self) -> &ActorId {
        &self.actor
    }
    pub fn binding(&self) -> &Binding {
        &self.binding
    }
    pub fn id(&self) -> &str {
        self.binding.session_id.as_str()
    }
    pub fn db(&self) -> &Database {
        &self.db
    }
    pub fn summary(&self) -> Result<Summary> {
        let summary = read_summary(self.db.conn(), &self.actor, &self.binding.session_id)?;
        if summary.binding != self.binding {
            return Err(Error::StaleOwner);
        }
        Ok(summary)
    }
    /// The exact prior projection is needed to reopen an unsent request.
    /// The host must re-establish any volatile service authority before use.
    pub fn unsent_tools(&self) -> Result<Option<Vec<String>>> {
        if self.summary()?.phase != Phase::Ready {
            return Ok(None);
        }
        let _lease = self.budget().reserve(
            Kind::Request,
            Some(&self.binding.session_id),
            MAX_MESSAGE as u64 * 4,
        )?;
        let bytes: Vec<u8> = self
            .db
            .conn()
            .query_row(
                "SELECT ready FROM sessions WHERE id=? AND generation=? AND phase='ready'",
                params![self.id(), self.binding.owner_generation],
                |r| r.get(0),
            )
            .sql()?;
        Ok(Some(decode::<Request>(&bytes)?.tools))
    }
    pub fn engine(&self, tools: Vec<String>, max_requests: u16) -> Result<Session<Self>> {
        let info = self.summary()?;
        if !matches!(info.phase, Phase::Idle | Phase::Ready) {
            return Err(Error::Busy);
        }
        let mut session = Session::new(
            self.clone(),
            self.binding.clone(),
            self.actor.clone(),
            tools,
            max_requests,
        )?;
        if info.phase == Phase::Ready {
            let (raw, number): (Vec<u8>, u16) = self
                .db
                .conn()
                .query_row(
                    "SELECT ready,completed FROM sessions WHERE id=? AND generation=?",
                    params![self.id(), self.binding.owner_generation],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .sql()?;
            session.restore_ready(
                decode(&raw)?,
                info.active_run.ok_or(Error::Storage)?,
                info.active_turn.ok_or(Error::Storage)?,
                number,
            )?;
        }
        Ok(session)
    }
    pub fn queue(&self, cmd: &Command) -> Result<Option<Receipt>> {
        if cmd.schema_version != VERSION
            || cmd.expected_owner_generation != self.binding.owner_generation
            || cmd.thread_id != self.binding.thread_id
            || cmd.session_id != self.binding.session_id
            || !matches!(&cmd.action,Action::Send{text,..} if !text.trim().is_empty() && text.len()<=65536)
        {
            return Err(Error::WrongBinding);
        }
        let raw = encode(cmd)?;
        let tx = self.db.conn().unchecked_transaction().sql()?;
        let summary = self.summary()?;
        if let Some((mut prior, receipt)) = self.lookup(&self.actor, &cmd.client_request_id)? {
            // Rebinding changes the writer fence, never the original delivery.
            prior.expected_owner_generation = cmd.expected_owner_generation;
            return if prior == *cmd {
                Ok(Some(receipt))
            } else {
                Err(Error::RequestConflict)
            };
        }
        let existing: Option<Vec<u8>> = tx
            .query_row(
                "SELECT command FROM queue WHERE session=? AND actor=? AND id=?",
                [
                    self.id(),
                    self.actor.as_str(),
                    cmd.client_request_id.as_str(),
                ],
                |r| r.get(0),
            )
            .optional()
            .sql()?;
        if let Some(existing) = existing {
            if existing != raw {
                return Err(Error::RequestConflict);
            }
        } else {
            if summary.queued >= self.budget().policy().queues.commands {
                return Err(Error::Budget);
            }
            tx.execute(
                "INSERT INTO queue(session,actor,id,command) VALUES(?,?,?,?)",
                params![
                    self.id(),
                    self.actor.as_str(),
                    cmd.client_request_id.as_str(),
                    raw
                ],
            )
            .sql()?;
        }
        tx.commit().sql()?;
        Ok(None)
    }
    pub fn next_queued(&self) -> Result<Option<Command>> {
        self.summary()?;
        self.db
            .conn()
            .query_row(
                "SELECT command FROM queue WHERE session=? ORDER BY position LIMIT 1",
                [self.id()],
                |r| r.get::<_, Vec<u8>>(0),
            )
            .optional()
            .sql()?
            .map(|raw| decode(&raw))
            .transpose()
    }
    pub fn event(&self, seq: u64) -> Result<Event> {
        self.summary()?;
        let bytes: Vec<u8> = self
            .db
            .conn()
            .query_row(
                "SELECT body FROM events WHERE session=? AND seq=?",
                params![self.id(), seq],
                |r| r.get(0),
            )
            .sql()?;
        self.project(&bytes)
    }
    fn project(&self, bytes: &[u8]) -> Result<Event> {
        let mut event: Event = decode(bytes)?;
        // Forked records retain their original attribution in ConfigPinned.
        event.thread_id = self.binding.thread_id.clone();
        event.session_id = self.binding.session_id.clone();
        Ok(event)
    }
    pub fn fork(&self, new_id: SessionId, new_thread: ThreadId) -> Result<Self> {
        self.db.require_space(4096)?;
        let tx = self.db.conn().unchecked_transaction().sql()?;
        let child = self.fork_in(&tx, new_id, new_thread)?;
        tx.commit().sql()?;
        Ok(child)
    }
    pub(crate) fn fork_in(
        &self,
        tx: &Connection,
        new_id: SessionId,
        new_thread: ThreadId,
    ) -> Result<Self> {
        let info = self.summary()?;
        if info.phase != Phase::Idle {
            return Err(Error::Busy);
        }
        let id = new_id.as_str();
        let binding = Binding {
            session_id: new_id.clone(),
            thread_id: new_thread,
            owner_generation: 1,
            ..self.binding.clone()
        };
        tx.execute(
            "INSERT INTO sessions(id,actor,binding,generation,seq,source) VALUES(?,?,?,1,?,?)",
            params![
                id,
                self.actor.as_str(),
                encode(&binding)?,
                info.cursor,
                self.id()
            ],
        )
        .sql()?;
        for sql in [
            "INSERT INTO events SELECT ?,seq,body FROM events WHERE session=?",
            "INSERT INTO messages SELECT ?,position,role,preview,bytes,artifact,first_seq,last_seq FROM messages WHERE session=?",
            "INSERT INTO refs SELECT ?,artifact FROM refs WHERE session=?",
            "INSERT INTO pins SELECT ?,fingerprint FROM pins WHERE session=?",
            "INSERT INTO context_turns SELECT ?,run,first_seq,last_seq,completed_ms FROM context_turns WHERE session=?",
            "INSERT INTO context_calls SELECT ?,run,call_id,name,proposal,result,status,decision,target,rewritten FROM context_calls WHERE session=?",
            "INSERT INTO context_state(session,cut) SELECT ?,CASE WHEN EXISTS (SELECT 1 FROM memory_seen WHERE session=c.session) THEN coalesce((SELECT max(position) FROM messages WHERE session=c.session),0) ELSE cut END FROM context_state c WHERE session=?",
        ] {
            tx.execute(sql, [id, self.id()]).sql()?;
        }
        Ok(Self {
            db: self.db.clone(),
            binding,
            actor: self.actor.clone(),
        })
    }
    pub fn delete(self) -> Result<()> {
        let removed=self.db.conn().execute("DELETE FROM sessions WHERE id=? AND actor=? AND generation=? AND phase='idle' AND NOT EXISTS(SELECT 1 FROM queue WHERE session=sessions.id) AND NOT EXISTS(SELECT 1 FROM agent_nodes WHERE id=sessions.id AND state!='finished')",
            params![self.id(),self.actor.as_str(),self.binding.owner_generation]).sql()?;
        if removed != 1 {
            return Err(Error::Busy);
        }
        Ok(())
    }
}
impl SessionStore for SqlStore {
    fn checkpoint(&self, run: &RunId, step: u16, raw: &[u8]) -> Result<()> {
        self.save_attempt(run, step, &decode(raw)?)
    }
    fn fence(&self) -> Result<Option<Box<dyn std::any::Any>>> {
        let lock = self.effect_lock()?;
        self.summary()?;
        Ok(Some(Box::new(lock)))
    }
    fn cursor(&self) -> Result<u64> {
        Ok(self.summary()?.cursor)
    }
    fn durable(&self) -> bool {
        true
    }
    fn budget(&self) -> Budget {
        self.db.budget()
    }
    fn lookup(&self, actor: &ActorId, id: &RequestId) -> Result<Option<(Command, Receipt)>> {
        if actor != &self.actor {
            return Err(Error::Denied);
        }
        self.summary()?;
        let pair = self
            .db
            .conn()
            .query_row(
                "SELECT command,receipt FROM commands WHERE session=? AND actor=? AND id=?",
                [self.id(), actor.as_str(), id.as_str()],
                |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?)),
            )
            .optional()
            .sql()?;
        pair.map(|(c, r)| Ok((decode(&c)?, decode(&r)?)))
            .transpose()
    }
    fn commit(
        &mut self,
        generation: u64,
        expected_seq: u64,
        events: &[Event],
        submission: Option<(&ActorId, &Command, &Receipt)>,
        ready: Option<(&Request, u16)>,
    ) -> Result<()> {
        if generation != self.binding.owner_generation {
            return Err(Error::StaleOwner);
        }
        if events.iter().any(|e| {
            matches!(
                e.data,
                Data::AttemptStarted {} | Data::UploadStarted {} | Data::EffectStarted { .. }
            )
        }) {
            self.db.require_space(1 << 20)?;
        }
        let tx = self.db.conn().unchecked_transaction().sql()?;
        let summary = self.summary()?;
        if summary.cursor != expected_seq {
            return Err(Error::CursorGap);
        }
        let mut phase = summary.phase;
        let mut seq = expected_seq;
        let mut run = summary.active_run;
        let mut turn = summary.active_turn;
        let mut effect = summary.effect;
        if let Some((actor, command, receipt)) = submission {
            if actor != &self.actor {
                return Err(Error::Denied);
            }
            if matches!(command.action, Action::Send { .. }) {
                if phase != Phase::Idle {
                    return Err(Error::Busy);
                }
                if let Some(queued) = self.next_queued()? {
                    if queued != *command {
                        return Err(Error::RequestConflict);
                    }
                    tx.execute(
                        "DELETE FROM queue WHERE session=? AND id=?",
                        [self.id(), command.client_request_id.as_str()],
                    )
                    .sql()?;
                }
            }
            tx.execute(
                "INSERT INTO commands VALUES(?,?,?,?,?)",
                params![
                    self.id(),
                    actor.as_str(),
                    command.client_request_id.as_str(),
                    encode(command)?,
                    encode(receipt)?
                ],
            )
            .sql()?;
        }
        for event in events {
            seq = seq.checked_add(1).ok_or(Error::Storage)?;
            if event.seq != seq
                || event.owner_generation != generation
                || event.session_id != self.binding.session_id
                || event.thread_id != self.binding.thread_id
            {
                return Err(Error::WrongBinding);
            }
            if matches!(event.data, Data::TurnAccepted { .. }) {
                if phase != Phase::Idle || submission.is_none() {
                    return Err(Error::Busy);
                }
                run = Some(event.run_id.clone());
                turn = Some(event.turn_id.clone());
            }
            if run.as_ref() != Some(&event.run_id) || turn.as_ref() != Some(&event.turn_id) {
                return Err(Error::StaleReply);
            }
            tx.execute(
                "INSERT INTO events VALUES(?,?,?)",
                params![self.id(), seq, encode(event)?],
            )
            .sql()?;
            self.record_message(&tx, event)?;
            context::index_event(&tx, self.id(), event)?;
            phase = match &event.data {
                Data::TurnAccepted { .. } => Phase::Ready,
                Data::AttemptStarted {} | Data::UploadStarted {} => Phase::Dispatch,
                Data::ResponseStarted {} | Data::ToolDraft { .. } | Data::TextDelta { .. } => {
                    Phase::Partial
                }
                Data::ApprovalPending { .. }
                | Data::QuestionPending { .. }
                | Data::CallProposed { .. } => Phase::Approval,
                Data::EffectStarted { effect_id } => {
                    effect = Some(effect_id.clone());
                    Phase::Effect
                }
                Data::EffectFinished { status, .. } => {
                    if *status != Status::Uncertain {
                        effect = None;
                    }
                    Phase::Result
                }
                Data::ToolResultReady { .. } => Phase::Result,
                Data::RetryScheduled { .. } => Phase::Backoff,
                Data::NeedsReview { .. } => Phase::Review,
                data if data.terminal() => {
                    run = None;
                    turn = None;
                    Phase::Idle
                }
                _ => phase,
            };
        }
        if ready.is_some() {
            if let (Some((request, _)), Some(run)) = (ready, run.as_ref()) {
                self.record_targets(&tx, run, request)?;
            }
            phase = Phase::Ready
        }
        let snapshot = ready.map(|(r, _)| encode(r)).transpose()?;
        let completed = ready.map(|(_, n)| n).unwrap_or(0);
        let updated=tx.execute("UPDATE sessions SET seq=?,phase=?,run=?,turn=?,active_effect=?,ready=?,completed=? WHERE id=? AND generation=? AND seq=?",
            params![seq,phase.name(),run.as_ref().map(RunId::as_str),turn.as_ref().map(TurnId::as_str),effect.as_ref().map(EffectId::as_str),snapshot,completed,self.id(),generation,expected_seq]).sql()?;
        if updated != 1 {
            return Err(Error::StaleOwner);
        }
        tx.commit().sql()
    }
    fn page(&self, r: PageRequest) -> Result<EventPage> {
        if r.owner_generation != self.binding.owner_generation {
            return Err(Error::StaleOwner);
        }
        if r.limit == 0 || r.limit > MAX_PAGE {
            return Err(Error::InvalidMessage);
        }
        let summary = self.summary()?;
        if r.after > summary.cursor {
            return Err(Error::CursorGap);
        }
        let p = self.budget().policy().history;
        let limit = (r.limit as u64).min(p.page_events);
        let mut left = (p.page_kib as usize * 1024).min(MAX_MESSAGE) - 128;
        let mut page = EventPage::empty(
            &self.budget(),
            Some(&self.binding.session_id),
            r.after,
            limit as u16,
        )?;
        let mut body = self
            .db
            .conn()
            .prepare_cached("SELECT body FROM events WHERE session=? AND seq=?")
            .sql()?;
        let mut stmt=self.db.conn().prepare_cached("SELECT seq,length(body) FROM events WHERE session=? AND seq>? ORDER BY seq LIMIT ?").sql()?;
        let mut rows = stmt.query(params![self.id(), r.after, limit]).sql()?;
        while let Some(row) = rows.next().sql()? {
            let seq: u64 = row.get(0).sql()?;
            if seq != page.cursor + 1 {
                return Err(Error::CursorGap);
            }
            let bytes: usize = row.get(1).sql()?;
            if bytes >= left && !page.events.is_empty() {
                break;
            }
            let _scratch = self.budget().reserve(
                Kind::Stream,
                Some(&self.binding.session_id),
                bytes as u64 * 2 + 2048,
            )?;
            let raw = body
                .query_row(params![self.id(), seq], |r| r.get::<_, Vec<u8>>(0))
                .sql()?;
            let mut event = self.project(&raw)?;
            if bytes >= left {
                event.data = Data::DetailAvailable {
                    bytes: bytes as u64,
                };
            }
            let size = encode(&event)?.len() + 1;
            if size > left {
                if page.events.is_empty() {
                    return Err(Error::TooLarge);
                }
                break;
            }
            left -= size;
            page.events.push(event);
            page.cursor = seq;
        }
        page.more = page.cursor < summary.cursor;
        if page.more && page.events.is_empty() {
            return Err(Error::CursorGap);
        }
        Ok(page)
    }
}

impl SqlStore {
    /// Scope a conversation to the exact user-authored route and revision
    /// without persisting configuration bodies, credentials or account tokens.
    pub fn pin_profile(&self, profile: &antigem_providers::plan::Profile) -> Result<()> {
        use sha2::{Digest, Sha256};
        if self.binding.profile != profile.id
            || self.binding.account != profile.account
            || self.binding.provider != profile.provider
        {
            return Err(Error::WrongBinding);
        }
        profile.validate()?;
        let fingerprint = format!("{:x}", Sha256::digest(encode(profile)?));
        let tx = self.db.conn().unchecked_transaction().sql()?;
        self.summary()?;
        tx.execute(
            "INSERT OR IGNORE INTO pins VALUES(?,?)",
            [self.id(), &fingerprint],
        )
        .sql()?;
        let pinned: String = tx
            .query_row(
                "SELECT fingerprint FROM pins WHERE session=?",
                [self.id()],
                |r| r.get(0),
            )
            .sql()?;
        if pinned != fingerprint {
            return Err(Error::RevisionConflict);
        }
        tx.commit().sql()
    }
}
