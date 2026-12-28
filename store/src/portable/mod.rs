//! One visible thread across separately owned native histories. This module
//! never calls a model. Host commands and peer observations are distinct.
use super::*;
use antigem_providers::privacy::Privacy;
use rusqlite::{Transaction, TransactionBehavior};
use sha2::{Digest, Sha256};
mod types;
pub use types::*;
mod delivery;
mod preview;

fn hash(value: &impl Serialize) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(encode(value)?)))
}
fn validate(p: &Privacy, value: &impl Serialize) -> Result<()> {
    p.validate_json(&decode(&encode(value)?)?)
}
#[derive(Clone)]
pub struct Thread {
    db: Database,
    actor: ActorId,
    id: ThreadId,
    privacy: Privacy,
}
impl Database {
    pub fn create_thread(
        &self,
        actor: ActorId,
        id: ThreadId,
        initial: Native,
        privacy: Privacy,
    ) -> Result<Thread> {
        let thread = Thread {
            db: self.clone(),
            actor,
            id,
            privacy,
        };
        let tx = thread.write()?;
        validate(&thread.privacy, &thread.id)?;
        thread.session(&initial)?;
        if tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM portable_retired WHERE digest=?)",
                [hash(&thread.id)?],
                |r| r.get::<_, bool>(0),
            )
            .sql()?
        {
            return Err(Error::RequestConflict);
        }
        tx.execute(
            "INSERT INTO portable_threads(id,actor,active) VALUES(?,?,?)",
            params![thread.key(), thread.actor.as_str(), initial.session()],
        )
        .sql()?;
        thread.insert_route(&initial, false)?;
        tx.commit().sql()?;
        Ok(thread)
    }
    pub fn thread(&self, actor: ActorId, id: ThreadId, privacy: Privacy) -> Result<Thread> {
        let thread = Thread {
            db: self.clone(),
            actor,
            id,
            privacy,
        };
        thread.status()?;
        Ok(thread)
    }
    pub fn threads(&self, actor: &ActorId, after: Option<&ThreadId>) -> Result<Vec<ThreadId>> {
        let mut q = self
            .conn()
            .prepare_cached(
                "SELECT id FROM portable_threads WHERE actor=? AND id>? ORDER BY id LIMIT ?",
            )
            .sql()?;
        let mut rows = q
            .query(params![
                actor.as_str(),
                after.map_or("", ThreadId::as_str),
                MAX_PAGE
            ])
            .sql()?;
        let mut ids = vec![];
        while let Some(row) = rows.next().sql()? {
            ids.push(ThreadId::new(row.get::<_, String>(0).sql()?)?)
        }
        Ok(ids)
    }
}
impl Thread {
    fn key(&self) -> &str {
        self.id.as_str()
    }
    fn write(&self) -> Result<Transaction<'_>> {
        Transaction::new_unchecked(self.db.conn(), TransactionBehavior::Immediate).sql()
    }
    fn check(&self, revision: u64) -> Result<ThreadStatus> {
        let s = self.status()?;
        if s.revision != revision {
            return Err(Error::RevisionConflict);
        }
        if s.pending.is_some() {
            return Err(Error::Busy);
        }
        Ok(s)
    }
    fn session(&self, n: &Native) -> Result<SqlStore> {
        if n.generation == 0
            || n.model.trim().is_empty()
            || n.model.len() > 256
            || n.model.chars().any(char::is_control)
        {
            return Err(Error::InvalidMessage);
        }
        validate(&self.privacy, n)?;
        let store = self.db.attach(&self.actor, &n.local.session_id)?;
        let s = store.summary()?;
        if s.binding != n.local {
            return Err(Error::WrongBinding);
        }
        let managed:bool=self.db.conn().query_row("SELECT EXISTS(SELECT 1 FROM agent_nodes WHERE id=?1) OR EXISTS(SELECT 1 FROM editor_sessions WHERE session=?1)
          OR EXISTS(SELECT 1 FROM host_calls WHERE session=?1 AND stage IN ('prepared','dispatched','review'))",[n.session()],|r|r.get(0)).sql()?;
        if managed || s.phase != Phase::Idle || s.active_run.is_some() || s.effect.is_some() {
            return Err(Error::Busy);
        }
        Ok(store)
    }
    fn insert_route(&self, n: &Native, provisional: bool) -> Result<()> {
        self.db.conn().execute("INSERT INTO portable_routes(session,thread,identity,native,provisional) VALUES(?,?,?,?,?)",
        params![n.session(),self.key(),n.identity()?,encode(n)?,provisional]).sql()?;
        Ok(())
    }
    pub fn status(&self) -> Result<ThreadStatus> {
        let mut q = self
            .db
            .conn()
            .prepare_cached(
                "SELECT native,cursor,boundary,valid,provisional,revision,tip,pending,frozen
             FROM portable_threads t JOIN portable_routes r ON t.id=r.thread AND t.active=r.session
             WHERE t.id=? AND t.actor=?",
            )
            .sql()?;
        let mut rows = q.query([self.key(), self.actor.as_str()]).sql()?;
        let row = rows.next().sql()?.ok_or(Error::Unavailable)?;
        Ok(ThreadStatus {
            thread: self.id.clone(),
            current: Self::read_route(row)?,
            revision: row.get(5).sql()?,
            tip: row.get(6).sql()?,
            pending: row
                .get::<_, Option<String>>(7)
                .sql()?
                .map(RequestId::new)
                .transpose()?,
            frozen: row.get(8).sql()?,
        })
    }
    pub fn route(&self, id: &SessionId) -> Result<Route> {
        let mut q = self
            .db
            .conn()
            .prepare_cached(
                "SELECT native,cursor,boundary,valid,provisional
             FROM portable_routes r JOIN portable_threads t ON t.id=r.thread
             WHERE r.thread=? AND t.actor=? AND r.session=?",
            )
            .sql()?;
        let mut rows = q
            .query([self.key(), self.actor.as_str(), id.as_str()])
            .sql()?;
        Self::read_route(rows.next().sql()?.ok_or(Error::Unavailable)?)
    }
    fn read_route(row: &rusqlite::Row<'_>) -> Result<Route> {
        Ok(Route {
            native: decode(&row.get::<_, Vec<u8>>(0).sql()?)?,
            cursor: row.get(1).sql()?,
            boundary: row.get(2).sql()?,
            valid: row.get(3).sql()?,
            provisional: row.get(4).sql()?,
        })
    }
    pub fn routes(&self, after: Option<&SessionId>) -> Result<Vec<Route>> {
        self.status()?;
        let mut q=self.db.conn().prepare_cached("SELECT session FROM portable_routes WHERE thread=? AND session>? ORDER BY session LIMIT ?").sql()?;
        let mut rows = q
            .query(params![
                self.key(),
                after.map_or("", SessionId::as_str),
                MAX_PAGE
            ])
            .sql()?;
        let mut out = vec![];
        while let Some(r) = rows.next().sql()? {
            out.push(self.route(&SessionId::new(r.get::<_, String>(0).sql()?)?)?)
        }
        Ok(out)
    }
    pub fn turns(&self, after: u64) -> Result<Vec<(u64, Turn)>> {
        self.status()?;
        let mut q = self
            .db
            .conn()
            .prepare_cached(
                "SELECT seq,body FROM portable_turns WHERE thread=? AND seq>? ORDER BY seq LIMIT ?",
            )
            .sql()?;
        let mut rows = q.query(params![self.key(), after, MAX_PAGE]).sql()?;
        let mut out = vec![];
        while let Some(row) = rows.next().sql()? {
            out.push((row.get(0).sql()?, decode(&row.get::<_, Vec<u8>>(1).sql()?)?))
        }
        Ok(out)
    }
    /// Link a completed native turn to its local, screened source positions.
    /// This is an adapter receipt, never inferred by scanning local history.
    pub fn confirm(&self, revision: u64, turn: &Turn) -> Result<u64> {
        let tx = self.write()?;
        let s = self.status()?;
        if let Some((seq, raw)) = tx
            .query_row(
                "SELECT seq,body FROM portable_turns WHERE thread=? AND session=? AND nonce=?",
                [self.key(), turn.source.session(), turn.receipt.as_str()],
                |r| Ok((r.get::<_, u64>(0)?, r.get::<_, Vec<u8>>(1)?)),
            )
            .optional()
            .sql()?
        {
            return if raw == encode(turn)? {
                Ok(seq)
            } else {
                Err(Error::RequestConflict)
            };
        }
        self.check(revision)?;
        if s.current.native != turn.source || !s.current.valid {
            return Err(Error::WrongBinding);
        }
        let store = self.session(&turn.source)?;
        self.append(&store, s.tip + 1, turn)?;
        tx.execute(
            "UPDATE portable_threads SET tip=tip+1,revision=revision+1 WHERE id=?",
            [self.key()],
        )
        .sql()?;
        tx.commit().sql()?;
        Ok(s.tip + 1)
    }
    fn append(&self, store: &SqlStore, seq: u64, turn: &Turn) -> Result<()> {
        if turn.parts.is_empty() || turn.parts.len() > 16 {
            return Err(Error::InvalidMessage);
        }
        validate(&self.privacy, &turn.receipt)?;
        let db = self.db.conn();
        let mut last: u64 = db
            .query_row(
                "SELECT last_source FROM portable_routes WHERE thread=? AND session=?",
                [self.key(), store.id()],
                |r| r.get(0),
            )
            .sql()?;
        let max = store.message_count()?;
        let mut priority = 4;
        let mut eligible_through = 0;
        for part in &turn.parts {
            priority = priority.min(part.class.priority());
            if let Some(pos) = part.position {
                if pos <= last || pos > max {
                    return Err(Error::CursorGap);
                }
                last = pos;
            }
            if part.class.priority() < 4 {
                eligible_through = last;
                let msg = store
                    .read_message(part.position.ok_or(Error::InvalidMessage)?, &self.privacy)?;
                if msg.call.is_some() || msg.truncated {
                    return Err(Error::Denied);
                }
            }
        }
        db.execute(
            "INSERT INTO portable_turns VALUES(?,?,?,?,?,?,?)",
            params![
                self.key(),
                seq,
                store.id(),
                turn.receipt.as_str(),
                priority,
                eligible_through,
                bounded_json(turn, 8192)?
            ],
        )
        .sql()?;
        db.execute(
            "UPDATE portable_routes SET cursor=?,last_source=? WHERE thread=? AND session=?",
            params![seq, last, self.key(), store.id()],
        )
        .sql()?;
        Ok(())
    }
    /// After a local writer claim, require explicit refresh. An owner fence
    /// change never updates the model, profile, account or native generation.
    pub fn refresh(&self, revision: u64, id: &SessionId) -> Result<()> {
        let tx = self.write()?;
        self.check(revision)?;
        let mut n = self.route(id)?.native;
        n.local.owner_generation = self.db.attach(&self.actor, id)?.binding().owner_generation;
        self.session(&n)?;
        tx.execute(
            "UPDATE portable_routes SET native=? WHERE thread=? AND session=?",
            params![encode(&n)?, self.key(), id.as_str()],
        )
        .sql()?;
        self.bump()?;
        tx.commit().sql()
    }
    pub fn lost(&self, revision: u64, id: &SessionId) -> Result<()> {
        let tx = self.write()?;
        self.check(revision)?;
        self.route(id)?;
        tx.execute(
            "UPDATE portable_routes SET valid=0 WHERE thread=? AND session=?",
            [self.key(), id.as_str()],
        )
        .sql()?;
        self.bump()?;
        tx.commit().sql()
    }
    fn bump(&self) -> Result<()> {
        self.db
            .conn()
            .execute(
                "UPDATE portable_threads SET revision=revision+1 WHERE id=?",
                [self.key()],
            )
            .sql()?;
        Ok(())
    }
    pub fn freeze(&self, revision: u64, blocked: bool) -> Result<()> {
        let tx = self.write()?;
        let status = self.status()?;
        if status.revision != revision {
            return Err(Error::RevisionConflict);
        }
        tx.execute(
            "UPDATE portable_threads SET frozen=?,revision=revision+1 WHERE id=?",
            params![blocked, self.key()],
        )
        .sql()?;
        tx.commit().sql()
    }
    /// Removing the overlay never removes an original transcript or queue.
    pub fn unlink(&self, revision: u64) -> Result<()> {
        let tx = self.write()?;
        self.check(revision)?;
        tx.execute("INSERT INTO portable_retired VALUES(?)", [hash(&self.id)?])
            .sql()?;
        tx.execute(
            "DELETE FROM portable_threads WHERE id=? AND actor=?",
            [self.key(), self.actor.as_str()],
        )
        .sql()?;
        tx.commit().sql()
    }
}
