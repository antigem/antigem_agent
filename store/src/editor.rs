//! Editor-owned metadata and sparse display supplements. The event journal
//! remains authoritative. There is no second copy of the model transcript.
use super::*;
use antigem_engine::Clock;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};

#[derive(Clone)]
pub struct Scope {
    db: Database,
    actor: ActorId,
    host: HostId,
    workspace: WorkspaceId,
    key: String,
}
pub struct Editor {
    store: SqlStore,
    scope: Scope,
    _lock: fs::File,
}
impl Database {
    pub fn editor(&self, actor: ActorId, host: HostId, workspace: WorkspaceId) -> Result<Scope> {
        let key = format!(
            "{:x}",
            Sha256::digest(encode(&(&actor, &host, &workspace))?)
        );
        Ok(Scope {
            db: self.clone(),
            actor,
            host,
            workspace,
            key,
        })
    }
}
impl Scope {
    fn lock(&self, id: &SessionId) -> Result<fs::File> {
        let mut settings = fs::OpenOptions::new();
        settings.write(true).truncate(false).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            settings
                .mode(0o600)
                .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
        }
        let file = settings
            .open(self.db.0.root.join(format!(".editor-{}", id.as_str())))
            .map_err(|_| Error::Storage)?;
        #[cfg(unix)]
        rustix::fs::flock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive)
            .map_err(|_| Error::Busy)?;
        Ok(file)
    }
    pub fn create(&self, binding: Binding, data: &impl Serialize) -> Result<Editor> {
        if binding.host != self.host || binding.workspace != self.workspace {
            return Err(Error::WrongBinding);
        }
        let lock = self.lock(&binding.session_id)?;
        let tx = self.db.conn().unchecked_transaction().sql()?;
        let store = self.db.create(&self.actor, binding)?;
        tx.execute(
            "INSERT INTO editor_sessions VALUES(?,?,1,?)",
            params![store.id(), self.key, bounded_json(data, 32768)?],
        )
        .sql()?;
        tx.commit().sql()?;
        Ok(Editor {
            store,
            scope: self.clone(),
            _lock: lock,
        })
    }
    pub fn metadata<T: DeserializeOwned>(&self, id: &SessionId) -> Result<(u64, T)> {
        let (version, bytes) = self
            .db
            .conn()
            .query_row(
                "SELECT revision,body FROM editor_sessions WHERE scope=? AND session=?",
                params![self.key, id.as_str()],
                |r| Ok((r.get::<_, u64>(0)?, r.get::<_, Vec<u8>>(1)?)),
            )
            .sql()?;
        Ok((version, decode(&bytes)?))
    }
    pub fn list(&self, after: Option<&SessionId>, limit: u16) -> Result<Vec<SessionId>> {
        if limit == 0 || limit > MAX_PAGE {
            return Err(Error::InvalidMessage);
        }
        let mut stmt=self.db.conn().prepare_cached("SELECT session FROM editor_sessions WHERE scope=? AND session>? ORDER BY session LIMIT ?").sql()?;
        let mut rows = stmt
            .query(params![
                self.key,
                after.map_or("", SessionId::as_str),
                limit
            ])
            .sql()?;
        let mut ids = vec![];
        while let Some(row) = rows.next().sql()? {
            ids.push(SessionId::new(row.get::<_, String>(0).sql()?)?)
        }
        Ok(ids)
    }
    pub fn open(&self, id: &SessionId, revision: u64, now: Clock) -> Result<Editor> {
        if self.metadata::<serde_json::Value>(id)?.0 != revision {
            return Err(Error::RevisionConflict);
        }
        let lock = self.lock(id)?;
        if self.metadata::<serde_json::Value>(id)?.0 != revision {
            return Err(Error::RevisionConflict);
        }
        let store = self.db.attach(&self.actor, id)?;
        if store.binding().host != self.host || store.binding().workspace != self.workspace {
            return Err(Error::WrongBinding);
        }
        let store = store.claim(now)?;
        Ok(Editor {
            store,
            scope: self.clone(),
            _lock: lock,
        })
    }
}
impl Editor {
    pub fn store(&self) -> &SqlStore {
        &self.store
    }
    pub fn update(&self, expected: u64, data: &impl Serialize) -> Result<u64> {
        let next = expected.checked_add(1).ok_or(Error::Budget)?;
        let tx = self.scope.db.conn().unchecked_transaction().sql()?;
        self.store.summary()?;
        if tx.execute("UPDATE editor_sessions SET revision=?,body=? WHERE session=? AND scope=? AND revision=?",
            params![next,bounded_json(data,32768)?,self.store.id(),self.scope.key,expected]).sql()?!=1{return Err(Error::RevisionConflict)}
        tx.commit().sql()?;
        Ok(next)
    }
    pub fn fork(&self, id: SessionId, thread: ThreadId, data: &impl Serialize) -> Result<Editor> {
        self.scope.db.require_space(4096)?;
        let lock = self.scope.lock(&id)?;
        let tx = self.scope.db.conn().unchecked_transaction().sql()?;
        let store = self.store.fork_in(&tx, id, thread)?;
        tx.execute(
            "INSERT INTO editor_sessions VALUES(?,?,1,?)",
            params![store.id(), self.scope.key, bounded_json(data, 32768)?],
        )
        .sql()?;
        tx.execute(
            "INSERT INTO editor_details SELECT ?,seq,body FROM editor_details WHERE session=?",
            params![store.id(), self.store.id()],
        )
        .sql()?;
        tx.commit().sql()?;
        Ok(Editor {
            store,
            scope: self.scope.clone(),
            _lock: lock,
        })
    }
    pub fn annotate(&self, seq: u64, value: &impl Serialize) -> Result<()> {
        let tx = self.scope.db.conn().unchecked_transaction().sql()?;
        if self.store.summary()?.cursor < seq || seq == 0 {
            return Err(Error::CursorGap);
        }
        self.scope.db.require_space(4096)?;
        tx.execute(
            "INSERT INTO editor_details VALUES(?,?,?)",
            params![self.store.id(), seq, encode(value)?],
        )
        .sql()?;
        tx.commit().sql()
    }
    pub fn detail<T: DeserializeOwned>(&self, seq: u64) -> Result<Option<T>> {
        self.store.summary()?;
        self.scope
            .db
            .conn()
            .query_row(
                "SELECT body FROM editor_details WHERE session=? AND seq=?",
                params![self.store.id(), seq],
                |r| r.get::<_, Vec<u8>>(0),
            )
            .optional()
            .sql()?
            .map(|v| decode(&v))
            .transpose()
    }
    pub fn delete(&self) -> Result<()> {
        self.store.clone().delete()
    }
}
