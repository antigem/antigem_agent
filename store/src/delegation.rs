//! One local coordinator owns a root at a time. Keep task bodies, parked
//! messages and result previews out of scheduling queries. Every durable
//! change, including a decision's nonce and the event cursor, commits together.
use super::*;
use rusqlite::Transaction;
use serde::de::DeserializeOwned;

pub struct Book {
    db: Database,
    root: RunId,
    actor: ActorId,
    _exclusive: fs::File,
}

pub struct Entry<'a> {
    tx: Transaction<'a>,
    root: &'a str,
    actor: &'a str,
}

impl Database {
    /// A deny switch across all task trees and profiles in this private host.
    /// Clearing it cannot enable any operation that the profile disallows.
    pub fn block_automatic_models(&self, actor: &ActorId, blocked: bool) -> Result<()> {
        self.conn().execute("INSERT INTO agent_controls VALUES(?,?) ON CONFLICT(actor) DO UPDATE SET blocked=excluded.blocked",params![actor.as_str(),blocked]).sql()?;
        Ok(())
    }
    pub fn automatic_models_blocked(&self, actor: &ActorId) -> Result<bool> {
        Ok(self
            .conn()
            .query_row(
                "SELECT blocked FROM agent_controls WHERE actor=?",
                [actor.as_str()],
                |r| r.get(0),
            )
            .optional()
            .sql()?
            .unwrap_or(false))
    }
    pub fn delegation(&self, actor: &ActorId, root: &RunId) -> Result<Book> {
        let mut options = fs::OpenOptions::new();
        options.create(true).truncate(false).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options
                .mode(0o600)
                .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
        }
        let file = options
            .open(self.0.root.join(format!(".agents-{}", root.as_str())))
            .map_err(|_| Error::Storage)?;
        #[cfg(unix)]
        rustix::fs::flock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive)
            .map_err(|_| Error::Busy)?;
        let book = Book {
            db: self.clone(),
            root: root.clone(),
            actor: actor.clone(),
            _exclusive: file,
        };
        book.read(|_| Ok(()))?;
        Ok(book)
    }
}
impl Book {
    pub fn database(&self) -> &Database {
        &self.db
    }
    pub fn id(&self) -> &RunId {
        &self.root
    }
    pub fn read<T>(&self, f: impl FnOnce(&Entry<'_>) -> Result<T>) -> Result<T> {
        self.access(false, f)
    }
    pub fn change<T>(&self, f: impl FnOnce(&Entry<'_>) -> Result<T>) -> Result<T> {
        self.access(true, f)
    }
    fn access<T>(&self, commit: bool, f: impl FnOnce(&Entry<'_>) -> Result<T>) -> Result<T> {
        let conn = self.db.conn();
        if !conn.is_autocommit() {
            return Err(Error::Busy);
        }
        let behavior = if commit {
            rusqlite::TransactionBehavior::Immediate
        } else {
            rusqlite::TransactionBehavior::Deferred
        };
        let tx = Transaction::new_unchecked(conn, behavior).sql()?;
        let root = self.root.as_str();
        let actor = self.actor.as_str();
        if tx
            .query_row(
                "SELECT actor<>? FROM agent_roots WHERE id=?",
                params![actor, root],
                |r| r.get::<_, bool>(0),
            )
            .optional()
            .sql()?
            .unwrap_or(false)
        {
            return Err(Error::Denied);
        }
        let e = Entry { tx, root, actor };
        let value = f(&e)?;
        if commit {
            e.tx.commit().sql()?
        } else {
            e.tx.rollback().sql()?
        }
        Ok(value)
    }
}
impl Entry<'_> {
    /// Reserve an identity in the same transaction as its first binding.
    /// A second tree cannot claim it, even through another caller scope.
    pub fn claim_native(&self, identity: &str, owner: &str) -> Result<()> {
        if [identity, owner]
            .iter()
            .any(|s| s.len() != 64 || !s.bytes().all(|c| c.is_ascii_hexdigit()))
        {
            return Err(Error::InvalidId);
        }
        self.tx
            .execute(
                "INSERT OR IGNORE INTO native_claims VALUES(?,?,?)",
                params![identity, self.root, owner],
            )
            .sql()?;
        let matches: bool = self
            .tx
            .query_row(
                "SELECT root=? AND owner=? FROM native_claims WHERE identity=?",
                params![self.root, owner, identity],
                |r| r.get(0),
            )
            .sql()?;
        if !matches {
            return Err(Error::RequestConflict);
        }
        Ok(())
    }
    pub fn root<T: DeserializeOwned>(&self) -> Result<Option<T>> {
        self.tx
            .query_row(
                "SELECT body FROM agent_roots WHERE id=?",
                [self.root],
                |r| r.get::<_, Vec<u8>>(0),
            )
            .optional()
            .sql()?
            .map(|b| decode(&b))
            .transpose()
    }
    pub fn save_root(&self, value: &impl Serialize) -> Result<()> {
        self.tx.execute("INSERT INTO agent_roots(id,actor,body) VALUES(?,?,?) ON CONFLICT(id) DO UPDATE SET body=excluded.body",params![self.root,self.actor,encode(value)?]).sql()?;
        Ok(())
    }
    pub fn cursor(&self) -> Result<u64> {
        self.tx
            .query_row(
                "SELECT cursor FROM agent_roots WHERE id=?",
                [self.root],
                |r| r.get(0),
            )
            .sql()
    }
    pub fn emit(&self, value: &impl Serialize) -> Result<u64> {
        let seq = self
            .tx
            .query_row(
                "UPDATE agent_roots SET cursor=cursor+1 WHERE id=? RETURNING cursor",
                [self.root],
                |r| r.get::<_, u64>(0),
            )
            .sql()?;
        self.tx
            .execute(
                "INSERT INTO agent_events(root,seq,body) VALUES(?,?,?)",
                params![self.root, seq, bounded_json(value, 4096)?],
            )
            .sql()?;
        Ok(seq)
    }
    pub fn events<T: DeserializeOwned>(&self, after: u64, limit: u16) -> Result<Vec<(u64, T)>> {
        if after > self.cursor()? {
            return Err(Error::CursorGap);
        }
        if !(1..=MAX_PAGE).contains(&limit) {
            return Err(Error::TooLarge);
        }
        let mut q = self
            .tx
            .prepare_cached(
                "SELECT seq,body FROM agent_events WHERE root=? AND seq>? ORDER BY seq LIMIT ?",
            )
            .sql()?;
        let mut result = vec![];
        let mut rows = q.query(params![self.root, after, limit]).sql()?;
        while let Some(row) = rows.next().sql()? {
            result.push((row.get(0).sql()?, decode(&row.get::<_, Vec<u8>>(1).sql()?)?))
        }
        Ok(result)
    }
    pub fn replay<T: DeserializeOwned>(
        &self,
        scope: &str,
        nonce: &RequestId,
        digest: &str,
    ) -> Result<Option<T>> {
        let stored = self
            .tx
            .query_row(
                "SELECT digest,receipt FROM agent_ops WHERE root=? AND scope=? AND nonce=?",
                params![self.root, scope, nonce.as_str()],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?)),
            )
            .optional()
            .sql()?;
        match stored {
            None => Ok(None),
            Some((d, raw)) if d == digest => decode(&raw).map(Some),
            _ => Err(Error::RequestConflict),
        }
    }
    pub fn remember(
        &self,
        scope: &str,
        nonce: &RequestId,
        digest: &str,
        receipt: &impl Serialize,
    ) -> Result<()> {
        if scope.len() > 256 || digest.len() != 64 {
            return Err(Error::InvalidMessage);
        }
        self.tx
            .execute(
                "INSERT INTO agent_ops VALUES(?,?,?,?,?)",
                params![
                    self.root,
                    scope,
                    nonce.as_str(),
                    digest,
                    bounded_json(receipt, 8192)?
                ],
            )
            .sql()?;
        Ok(())
    }
    pub fn create(
        &self,
        id: &SessionId,
        parent: Option<&SessionId>,
        deadline: u64,
        state: &str,
        body: &impl Serialize,
        task: &impl Serialize,
    ) -> Result<()> {
        self.tx
            .execute(
                "INSERT INTO agent_nodes(root,id,parent,deadline,state,body,task) VALUES(?,?,?,?,?,?,?)",
                params![
                    self.root,
                    id.as_str(),
                    parent.map(SessionId::as_str),
                    deadline,
                    state,
                    bounded_json(body, 16384)?,
                    encode(task)?
                ],
            )
            .sql()?;
        Ok(())
    }
    pub fn save(&self, id: &SessionId, state: &str, body: &impl Serialize) -> Result<()> {
        if self
            .tx
            .execute(
                "UPDATE agent_nodes SET state=?,body=? WHERE root=? AND id=?",
                params![state, bounded_json(body, 16384)?, self.root, id.as_str()],
            )
            .sql()?
            != 1
        {
            return Err(Error::Unavailable);
        }
        Ok(())
    }
    pub fn node<T: DeserializeOwned>(&self, id: &SessionId) -> Result<T> {
        decode(
            &self
                .tx
                .query_row(
                    "SELECT body FROM agent_nodes WHERE root=? AND id=?",
                    params![self.root, id.as_str()],
                    |r| r.get::<_, Vec<u8>>(0),
                )
                .sql()?,
        )
    }
    pub fn task<T: DeserializeOwned>(&self, id: &SessionId) -> Result<T> {
        decode(
            &self
                .tx
                .query_row(
                    "SELECT task FROM agent_nodes WHERE root=? AND id=? AND task IS NOT NULL",
                    params![self.root, id.as_str()],
                    |r| r.get::<_, Vec<u8>>(0),
                )
                .sql()?,
        )
    }
    pub fn siblings(&self, parent: Option<&SessionId>) -> Result<u16> {
        self.tx
            .query_row(
                "SELECT count(*) FROM agent_nodes WHERE root=? AND parent IS ?",
                params![self.root, parent.map(SessionId::as_str)],
                |r| r.get(0),
            )
            .sql()
    }
    pub fn queued_until(&self) -> Result<Option<u64>> {
        self.tx
            .query_row(
                "SELECT min(deadline) FROM agent_nodes WHERE root=? AND state='queued'",
                [self.root],
                |r| r.get(0),
            )
            .sql()
    }
    pub fn outstanding(&self) -> Result<u16> {
        self.tx.query_row("SELECT count(*) FROM agent_nodes WHERE root=? AND state NOT IN ('finished','review')",[self.root],|r|r.get(0)).sql()
    }
    pub fn active(&self) -> Result<u16> {
        self.tx.query_row("SELECT count(*) FROM agent_nodes WHERE root=? AND state IN ('running','approval','cancelling')",[self.root],|r|r.get(0)).sql()
    }
    pub fn ids(&self, state: Option<&str>) -> Result<Vec<SessionId>> {
        let mut q=self.tx.prepare_cached("SELECT id FROM agent_nodes WHERE root=? AND (? IS NULL OR state=?) ORDER BY rowid LIMIT 257").sql()?;
        let mut rows = q.query(params![self.root, state, state]).sql()?;
        let mut ids = vec![];
        while let Some(row) = rows.next().sql()? {
            ids.push(SessionId::new(row.get::<_, String>(0).sql()?)?);
            if ids.len() > 256 {
                return Err(Error::TooLarge);
            }
        }
        Ok(ids)
    }
    /// End a reviewed local transcript atomically with the coordinator's
    /// partial result. A peer or an unstarted assignment may have no session.
    pub fn retire(&self, db: &Database, id: &SessionId, now: u64) -> Result<()> {
        if !std::ptr::eq(db.conn(),&*self.tx) || !self.tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM agent_nodes WHERE root=? AND id=? AND state='review')",
            params![self.root,id.as_str()],|r|r.get::<_,bool>(0)).sql()?{return Err(Error::WrongBinding)}
        let actor = ActorId::new(self.actor)?;
        let store = match db.attach(&actor, id) {
            Ok(s) => s,
            Err(Error::Unavailable) => return Ok(()),
            Err(e) => return Err(e),
        };
        let _fence = store.effect_lock()?;
        if store.summary()?.phase == Phase::Idle {
            return Ok(());
        }
        let closed = store.recover_in(&self.tx, now, true)?;
        if closed.summary()?.phase == Phase::Review {
            closed.acknowledge_in(&self.tx, Resolution::AbandonWithoutReplay)?;
        }
        Ok(())
    }
    pub fn finish(&self, id: &SessionId, report: &impl Serialize) -> Result<()> {
        if self.tx.execute("UPDATE agent_nodes SET task=NULL,result=? WHERE root=? AND id=? AND result IS NULL",params![encode(report)?,self.root,id.as_str()]).sql()?!=1{return Err(Error::StaleReply)}
        self.tx
            .execute(
                "DELETE FROM agent_mail WHERE root=? AND child=?",
                params![self.root, id.as_str()],
            )
            .sql()?;
        Ok(())
    }
    pub fn result<T: DeserializeOwned>(&self, id: &SessionId) -> Result<T> {
        decode(
            &self
                .tx
                .query_row(
                    "SELECT result FROM agent_nodes WHERE root=? AND id=? AND result IS NOT NULL",
                    params![self.root, id.as_str()],
                    |r| r.get::<_, Vec<u8>>(0),
                )
                .sql()?,
        )
    }
    pub fn append(&self, id: &SessionId, message: &impl Serialize, limit: u64) -> Result<()> {
        let count = self
            .tx
            .query_row(
                "SELECT COUNT(*) FROM agent_mail WHERE root=? AND child=?",
                params![self.root, id.as_str()],
                |r| r.get::<_, u64>(0),
            )
            .sql()?;
        if count >= limit.min(256) {
            return Err(Error::Busy);
        }
        self.tx
            .execute(
                "INSERT INTO agent_mail VALUES(?,?,?)",
                params![self.root, id.as_str(), bounded_json(message, 16384)?],
            )
            .sql()?;
        Ok(())
    }
    pub fn first<T: DeserializeOwned>(&self, id: &SessionId) -> Result<Option<(i64, T)>> {
        self.tx
            .query_row(
                "SELECT rowid,body FROM agent_mail WHERE root=? AND child=? ORDER BY rowid LIMIT 1",
                params![self.root, id.as_str()],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)),
            )
            .optional()
            .sql()?
            .map(|(i, b)| Ok((i, decode(&b)?)))
            .transpose()
    }
    pub fn consume(&self, id: &SessionId, seq: i64) -> Result<()> {
        if self
            .tx
            .execute(
                "DELETE FROM agent_mail WHERE root=? AND child=? AND rowid=?",
                params![self.root, id.as_str(), seq],
            )
            .sql()?
            != 1
        {
            return Err(Error::StaleReply);
        }
        Ok(())
    }
    pub fn blocked_until(&self, bucket: &str) -> Result<u64> {
        Ok(self
            .tx
            .query_row(
                "SELECT until_ms FROM agent_rates WHERE bucket=?",
                [bucket],
                |r| r.get(0),
            )
            .optional()
            .sql()?
            .unwrap_or(0))
    }
    pub fn suspend(&self, bucket: &str, until_ms: u64, now: u64) -> Result<()> {
        if bucket.len() != 64 || until_ms <= now {
            return Err(Error::InvalidMessage);
        }
        self.tx
            .execute("DELETE FROM agent_rates WHERE until_ms<=?", [now])
            .sql()?;
        self.tx.execute("INSERT INTO agent_rates VALUES(?,?) ON CONFLICT(bucket) DO UPDATE SET until_ms=max(until_ms,excluded.until_ms)",params![bucket,until_ms]).sql()?;
        Ok(())
    }
    pub fn delete(&self) -> Result<()> {
        self.tx
            .execute("DELETE FROM agent_roots WHERE id=?", [self.root])
            .sql()?;
        Ok(())
    }
}
