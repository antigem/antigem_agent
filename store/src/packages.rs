//! Immutable package objects and transactional, owner-scoped activation.
//! The importer supplies checked metadata. No SQL operation executes it.
use super::*;
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom, Write};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Scope {
    pub actor: ActorId,
    pub host: HostId,
    pub profile: ProfileId,
    pub workspace: Option<WorkspaceId>,
}
#[derive(Clone)]
pub struct Registry {
    db: Database,
    key: String,
    scope: Scope,
}
#[derive(Debug, Clone, Serialize)]
pub struct Head {
    pub alias: RequestId,
    pub digest: String,
    pub previous: Option<String>,
    pub pinned: bool,
}
pub struct PathEntry {
    pub path: String,
    pub hash: String,
    pub bytes: u64,
    pub offset: u64,
    pub executable: bool,
}
pub struct Component {
    pub key: String,
    pub kind: String,
    pub description: String,
    pub bytes: Vec<u8>,
}
#[derive(Debug, Serialize)]
pub struct Metadata {
    pub alias: RequestId,
    pub digest: String,
    pub key: String,
    pub kind: String,
    pub description: String,
    pub granted: bool,
}
#[derive(Debug, Clone, Copy)]
pub enum Control {
    Pin(bool),
    Remove,
    Quarantine,
}
pub enum Index {
    Owner,
    Models,
    Services,
}
pub struct Content {
    pub path: String,
    pub bytes: u64,
    pub hash: String,
    pub executable: bool,
}
const CHUNK: usize = 64 << 10;
fn valid(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
impl Database {
    pub fn packages(&self, scope: Scope) -> Result<Registry> {
        Ok(Registry {
            db: self.clone(),
            key: format!("{:x}", Sha256::digest(encode(&scope)?)),
            scope,
        })
    }
}
impl Registry {
    pub fn database(&self) -> &Database {
        &self.db
    }
    pub fn scope(&self) -> &Scope {
        &self.scope
    }
    pub fn epoch(&self) -> Result<u64> {
        Ok(self
            .db
            .conn()
            .query_row(
                "SELECT generation FROM pkg_epochs WHERE scope=?",
                [&self.key],
                |r| r.get(0),
            )
            .optional()
            .sql()?
            .unwrap_or(0))
    }
    pub fn check(&self, version: u64) -> Result<()> {
        if self.epoch()? != version {
            return Err(Error::RevisionConflict);
        }
        Ok(())
    }
    fn advance(&self, tx: &Connection, expected: u64) -> Result<u64> {
        tx.execute(
            "INSERT INTO pkg_epochs VALUES(?,0) ON CONFLICT DO NOTHING",
            [&self.key],
        )
        .sql()?;
        if tx
            .execute(
                "UPDATE pkg_epochs SET generation=generation+1 WHERE scope=? AND generation=?",
                params![self.key, expected],
            )
            .sql()?
            != 1
        {
            return Err(Error::RevisionConflict);
        }
        expected.checked_add(1).ok_or(Error::Budget)
    }
    pub fn head(&self, alias: &RequestId) -> Result<Option<Head>> {
        self.db
            .conn()
            .query_row(
                "SELECT current,prior,pinned FROM pkg_heads WHERE scope=? AND alias=?",
                [&self.key, alias.as_str()],
                |r| {
                    Ok(Head {
                        alias: alias.clone(),
                        digest: r.get(0)?,
                        previous: r.get(1)?,
                        pinned: r.get(2)?,
                    })
                },
            )
            .optional()
            .sql()
    }
    pub fn heads(&self, after: Option<&RequestId>) -> Result<Vec<Head>> {
        let mut q=self.db.conn().prepare_cached("SELECT alias,current,prior,pinned FROM pkg_heads WHERE scope=? AND alias>? ORDER BY alias LIMIT 50").sql()?;
        let mut rows = q
            .query([self.key.as_str(), after.map_or("", RequestId::as_str)])
            .sql()?;
        let mut out = vec![];
        while let Some(r) = rows.next().sql()? {
            out.push(Head {
                alias: RequestId::new(r.get::<_, String>(0).sql()?)?,
                digest: r.get(1).sql()?,
                previous: r.get(2).sql()?,
                pinned: r.get(3).sql()?,
            });
        }
        Ok(out)
    }
    pub fn header(&self, alias: &RequestId, digest: &str) -> Result<Vec<u8>> {
        self.db.conn().query_row("SELECT header FROM pkg_locks WHERE scope=? AND alias=? AND digest=? AND NOT quarantined",
            [&self.key,alias.as_str(),digest],|r|r.get(0)).sql()
    }
    pub fn cached(&self, alias: &RequestId, digest: &str) -> Result<bool> {
        self.db.conn().query_row("SELECT EXISTS(SELECT 1 FROM pkg_locks WHERE scope=? AND alias=? AND digest=? AND NOT quarantined)",
            [&self.key,alias.as_str(),digest],|r|r.get(0)).sql()
    }
    /// All objects in a revision are cached in one transaction. The caller
    /// may close or fail anywhere before commit without changing activation.
    pub fn cache(
        &self,
        alias: &RequestId,
        digest: &str,
        header: &[u8],
        items: &[Component],
        paths: &[PathEntry],
        source: &mut (impl Read + Seek),
    ) -> Result<()> {
        if !valid(digest)
            || header.len() > CHUNK
            || items.len() > 512
            || paths.is_empty()
            || paths.len() > 512
        {
            return Err(Error::TooLarge);
        }
        let _lease = self
            .db
            .budget()
            .reserve(Kind::Stream, None, 4 * CHUNK as u64)?;
        let total = paths
            .iter()
            .try_fold(0u64, |n, p| n.checked_add(p.bytes).ok_or(Error::Budget))?;
        if total > 32 * MIB {
            return Err(Error::TooLarge);
        }
        self.db.require_space(total * 2 + MIB)?;
        let tx = self.db.conn().unchecked_transaction().sql()?;
        if self.cached(alias, digest)? {
            return if self.header(alias, digest)? == header {
                Ok(())
            } else {
                Err(Error::RevisionConflict)
            };
        }
        let name = alias.as_str();
        tx.execute(
            "INSERT INTO pkg_locks VALUES(?,?,?,?,0)",
            params![self.key, name, digest, header],
        )
        .sql()?;
        let mut buffer = vec![0u8; CHUNK];
        for path in paths {
            if !valid(&path.hash) || path.path.len() > 512 || path.bytes > 2 * MIB {
                return Err(Error::InvalidMessage);
            }
            source
                .seek(SeekFrom::Start(path.offset))
                .map_err(|_| Error::Storage)?;
            let mut hash = Sha256::new();
            let mut left = path.bytes;
            let mut n = 0;
            while left != 0 {
                let size = left.min(CHUNK as u64) as usize;
                source
                    .read_exact(&mut buffer[..size])
                    .map_err(|_| Error::Storage)?;
                hash.update(&buffer[..size]);
                let inserted = tx
                    .execute(
                        "INSERT INTO pkg_chunks VALUES(?,?,?) ON CONFLICT DO NOTHING",
                        params![path.hash, n, &buffer[..size]],
                    )
                    .sql()?;
                if inserted == 0 {
                    let same: bool = tx
                        .query_row(
                            "SELECT data=? FROM pkg_chunks WHERE hash=? AND part=?",
                            params![&buffer[..size], path.hash, n],
                            |r| r.get(0),
                        )
                        .sql()?;
                    if !same {
                        return Err(Error::Storage);
                    }
                }
                left -= size as u64;
                n += 1;
            }
            if format!("{:x}", hash.finalize()) != path.hash {
                return Err(Error::RevisionConflict);
            }
            tx.execute(
                "INSERT INTO pkg_paths VALUES(?,?,?,?,?,?,?)",
                params![
                    self.key,
                    name,
                    digest,
                    path.path,
                    path.hash,
                    path.bytes,
                    path.executable
                ],
            )
            .sql()?;
        }
        for item in items {
            if item.key.len() > 512
                || item.description.len() > 4096
                || item.bytes.len() > CHUNK
                || item.kind.len() > 64
            {
                return Err(Error::TooLarge);
            }
            tx.execute(
                "INSERT INTO pkg_items VALUES(?,?,?,?,?,?,?)",
                params![
                    self.key,
                    name,
                    digest,
                    item.key,
                    item.kind,
                    item.description,
                    item.bytes
                ],
            )
            .sql()?;
        }
        tx.commit().sql()
    }
    pub fn contents(&self, alias: &RequestId, digest: &str) -> Result<Vec<Content>> {
        self.header(alias, digest)?;
        let mut q=self.db.conn().prepare("SELECT path,hash,bytes,executable FROM pkg_paths WHERE scope=? AND alias=? AND digest=? ORDER BY path LIMIT 513").sql()?;
        let files = q
            .query_map([&self.key, alias.as_str(), digest], |r| {
                Ok(Content {
                    path: r.get(0)?,
                    hash: r.get(1)?,
                    bytes: r.get(2)?,
                    executable: r.get(3)?,
                })
            })
            .sql()?
            .collect::<rusqlite::Result<Vec<_>>>()
            .sql()?;
        if files.is_empty() || files.len() > 512 {
            return Err(Error::Storage);
        }
        Ok(files)
    }
    pub fn copy(
        &self,
        alias: &RequestId,
        digest: &str,
        path: &str,
        limit: u64,
        out: &mut impl Write,
    ) -> Result<()> {
        let _lease = self
            .db
            .budget()
            .reserve(Kind::Stream, None, CHUNK as u64 * 2)?;
        let (expected,size):(String,u64)=self.db.conn().query_row(
            "SELECT p.hash,p.bytes FROM pkg_paths p JOIN pkg_locks l USING(scope,alias,digest) WHERE p.scope=? AND p.alias=? AND p.digest=? AND p.path=? AND NOT l.quarantined",
            [&self.key,alias.as_str(),digest,path],|r|Ok((r.get(0)?,r.get(1)?))).sql()?;
        if size > limit.min(2 * MIB) {
            return Err(Error::TooLarge);
        }
        let mut seen = 0u64;
        let mut h = Sha256::new();
        let mut q = self
            .db
            .conn()
            .prepare_cached("SELECT data FROM pkg_chunks WHERE hash=? ORDER BY part LIMIT 33")
            .sql()?;
        let mut rows = q.query([&expected]).sql()?;
        while let Some(r) = rows.next().sql()? {
            let bytes: Vec<u8> = r.get(0).sql()?;
            if bytes.len() > CHUNK || seen + bytes.len() as u64 > size {
                return Err(Error::Storage);
            }
            h.update(&bytes);
            seen += bytes.len() as u64;
            out.write_all(&bytes).map_err(|_| Error::Storage)?;
        }
        if seen != size || format!("{:x}", h.finalize()) != expected {
            return Err(Error::Storage);
        }
        Ok(())
    }
    pub fn metadata(&self, alias: &RequestId, digest: &str, key: &str) -> Result<Vec<u8>> {
        self.db.conn().query_row("SELECT metadata FROM pkg_items JOIN pkg_locks USING(scope,alias,digest) WHERE scope=? AND alias=? AND digest=? AND key=? AND NOT quarantined",[&self.key,alias.as_str(),digest,key],|r|r.get(0)).sql()
    }
    pub fn keys(&self, alias: &RequestId, digest: &str) -> Result<Vec<String>> {
        self.header(alias, digest)?;
        let mut q=self.db.conn().prepare("SELECT key FROM pkg_items WHERE scope=? AND alias=? AND digest=? ORDER BY key LIMIT 512").sql()?;
        q.query_map([&self.key, alias.as_str(), digest], |r| r.get(0))
            .sql()?
            .collect::<rusqlite::Result<Vec<String>>>()
            .sql()
    }
    pub fn selection(&self, alias: &RequestId, digest: &str) -> Result<Vec<String>> {
        let mut q=self.db.conn().prepare("SELECT key FROM pkg_selected WHERE scope=? AND alias=? AND digest=? ORDER BY key LIMIT 512").sql()?;
        q.query_map([&self.key, alias.as_str(), digest], |r| r.get(0))
            .sql()?
            .collect::<rusqlite::Result<Vec<String>>>()
            .sql()
    }

    /// Publish a new pointer and explicit component selection. A change of
    /// revision or a rollback always starts with an empty grant set.
    pub fn publish(
        &self,
        alias: &RequestId,
        digest: &str,
        expected: u64,
        selection: &[String],
        rollback: bool,
    ) -> Result<u64> {
        if selection.len() > 512 {
            return Err(Error::TooLarge);
        }
        let tx = self.db.conn().unchecked_transaction().sql()?;
        let epoch = self.advance(&tx, expected)?;
        let old = self.head(alias)?;
        if old.as_ref().is_some_and(|o| o.pinned && o.digest != digest) {
            return Err(Error::Denied);
        }
        if rollback && old.as_ref().and_then(|o| o.previous.as_deref()) != Some(digest) {
            return Err(Error::RevisionConflict);
        }
        self.header(alias, digest)?;
        let name = alias.as_str();
        let replace = old.as_ref().is_none_or(|v| v.digest != digest);
        if replace {
            tx.execute(
                "DELETE FROM pkg_grants WHERE scope=? AND alias=?",
                [&self.key, name],
            )
            .sql()?;
            tx.execute("INSERT INTO pkg_heads VALUES(?,?,?,?,0) ON CONFLICT(scope,alias) DO UPDATE SET prior=current,current=excluded.current",
                params![self.key,name,digest,old.as_ref().map(|h|&h.digest)]).sql()?;
        }
        if !rollback {
            let selected = selection.iter().collect::<std::collections::BTreeSet<_>>();
            if selected.len() != selection.len() {
                return Err(Error::RequestConflict);
            }
            for key in self.selection(alias, digest)? {
                if !selected.contains(&key) {
                    tx.execute(
                        "DELETE FROM pkg_selected WHERE scope=? AND alias=? AND digest=? AND key=?",
                        [&self.key, name, digest, &key],
                    )
                    .sql()?;
                }
            }
            for key in selection {
                tx.execute(
                    "INSERT INTO pkg_selected VALUES(?,?,?,?) ON CONFLICT DO NOTHING",
                    [&self.key, name, digest, key],
                )
                .sql()?;
            }
        }
        tx.commit().sql()?;
        Ok(epoch)
    }
    pub fn change(
        &self,
        alias: &RequestId,
        digest: &str,
        expected: u64,
        action: Control,
    ) -> Result<u64> {
        let tx = self.db.conn().unchecked_transaction().sql()?;
        let epoch = self.advance(&tx, expected)?;
        let name = alias.as_str();
        let current = self.head(alias)?;
        if !matches!(action, Control::Quarantine)
            && current.as_ref().is_none_or(|c| c.digest != digest)
        {
            return Err(Error::RevisionConflict);
        }
        match action {
            Control::Pin(pin) => {
                tx.execute(
                    "UPDATE pkg_heads SET pinned=? WHERE scope=? AND alias=?",
                    params![pin, self.key, name],
                )
                .sql()?;
            }
            Control::Remove => {
                tx.execute(
                    "DELETE FROM pkg_heads WHERE scope=? AND alias=?",
                    [&self.key, name],
                )
                .sql()?;
                tx.execute(
                    "DELETE FROM pkg_locks WHERE scope=? AND alias=?",
                    [&self.key, name],
                )
                .sql()?;
                tx.execute("DELETE FROM pkg_chunks WHERE NOT EXISTS(SELECT 1 FROM pkg_paths WHERE hash=pkg_chunks.hash)",[]).sql()?;
            }
            Control::Quarantine => {
                if tx
                    .execute(
                        "UPDATE pkg_locks SET quarantined=1 WHERE scope=? AND alias=? AND digest=?",
                        [&self.key, name, digest],
                    )
                    .sql()?
                    != 1
                {
                    return Err(Error::Unavailable);
                }
                tx.execute(
                    "DELETE FROM pkg_selected WHERE scope=? AND alias=? AND digest=?",
                    [&self.key, name, digest],
                )
                .sql()?;
                if let Some(head) = current.filter(|c| c.digest == digest) {
                    tx.execute(
                        "DELETE FROM pkg_heads WHERE scope=? AND alias=?",
                        [&self.key, name],
                    )
                    .sql()?;
                    if let Some(prior) = head
                        .previous
                        .filter(|d| self.cached(alias, d).unwrap_or(false))
                    {
                        tx.execute(
                            "INSERT INTO pkg_heads VALUES(?,?,?,NULL,0)",
                            [&self.key, name, &prior],
                        )
                        .sql()?;
                    }
                }
            }
        }
        tx.commit().sql()?;
        Ok(epoch)
    }
    pub fn set_grant(
        &self,
        alias: &RequestId,
        digest: &str,
        key: &str,
        expected: u64,
        grant: Option<&[u8]>,
    ) -> Result<u64> {
        let tx = self.db.conn().unchecked_transaction().sql()?;
        let epoch = self.advance(&tx, expected)?;
        if self.head(alias)?.is_none_or(|h| h.digest != digest) || !self.cached(alias, digest)? {
            return Err(Error::RevisionConflict);
        }
        let name = alias.as_str();
        if let Some(body) = grant {
            if body.len() > CHUNK {
                return Err(Error::TooLarge);
            }
            let value = decode::<serde_json::Value>(body)?;
            let visibility = match value["permission"].as_str() {
                Some("text") if value["discover"] == true => 1,
                Some("hook" | "service") => 2,
                _ => 0,
            };
            tx.execute("INSERT INTO pkg_grants VALUES(?,?,?,?,?,?) ON CONFLICT(scope,alias,key) DO UPDATE SET body=excluded.body,visibility=excluded.visibility",
                params![self.key,name,digest,key,body,visibility]).sql()?;
        } else {
            tx.execute(
                "DELETE FROM pkg_grants WHERE scope=? AND alias=? AND key=?",
                [&self.key, name, key],
            )
            .sql()?;
        }
        tx.commit().sql()?;
        Ok(epoch)
    }
    pub fn grant(&self, alias: &RequestId, digest: &str, key: &str) -> Result<Vec<u8>> {
        self.db.conn().query_row("SELECT body FROM pkg_grants g JOIN pkg_heads h ON g.scope=h.scope AND g.alias=h.alias AND g.digest=h.current
            JOIN pkg_locks l ON g.scope=l.scope AND g.alias=l.alias AND g.digest=l.digest
            WHERE g.scope=? AND g.alias=? AND g.digest=? AND g.key=? AND NOT l.quarantined",
            [&self.key,alias.as_str(),digest,key],|r|r.get(0)).optional().sql()?.ok_or(Error::Denied)
    }
    /// Seek the enabled metadata index. No package bodies or runtime discovery
    /// are loaded by this query.
    pub fn page(
        &self,
        index: Index,
        after: Option<(&RequestId, &str)>,
        limit: u16,
    ) -> Result<Vec<Metadata>> {
        if limit == 0 || limit > MAX_PAGE {
            return Err(Error::InvalidMessage);
        }
        let (prev, key) = after.map_or(("", ""), |(a, k)| (a.as_str(), k));
        let filter = match index {
            Index::Owner => "",
            Index::Models => "AND g.visibility=1",
            Index::Services => "AND g.visibility=2",
        };
        let mut q = self
            .db
            .conn()
            .prepare_cached(&format!(
                "SELECT i.alias,i.digest,i.key,i.kind,i.description
            FROM pkg_grants g JOIN pkg_items i USING(scope,alias,digest,key)
            JOIN pkg_heads h ON g.scope=h.scope AND g.alias=h.alias AND g.digest=h.current
            WHERE g.scope=? {filter} AND (g.alias,g.key)>(?,?) ORDER BY g.alias,g.key LIMIT ?"
            ))
            .sql()?;
        let mut rows = q.query(params![self.key, prev, key, limit]).sql()?;
        let mut output = vec![];
        while let Some(row) = rows.next().sql()? {
            output.push(Metadata {
                alias: RequestId::new(row.get::<_, String>(0).sql()?)?,
                digest: row.get(1).sql()?,
                key: row.get(2).sql()?,
                kind: row.get(3).sql()?,
                description: row.get(4).sql()?,
                granted: true,
            })
        }
        Ok(output)
    }
    pub fn user_data(&self, alias: &RequestId, key: &RequestId) -> Result<Option<Vec<u8>>> {
        self.db
            .conn()
            .query_row(
                "SELECT body FROM pkg_user WHERE scope=? AND alias=? AND key=?",
                [&self.key, alias.as_str(), key.as_str()],
                |r| r.get(0),
            )
            .optional()
            .sql()
    }
    pub fn put_user_data(&self, alias: &RequestId, key: &RequestId, body: &[u8]) -> Result<()> {
        if body.len() > CHUNK {
            return Err(Error::TooLarge);
        }
        self.db
            .conn()
            .execute(
                "INSERT OR REPLACE INTO pkg_user VALUES(?,?,?,?)",
                params![self.key, alias.as_str(), key.as_str(), body],
            )
            .sql()?;
        Ok(())
    }
    pub fn delete_user_data(&self, alias: &RequestId) -> Result<usize> {
        self.db
            .conn()
            .execute(
                "DELETE FROM pkg_user WHERE scope=? AND alias=?",
                [&self.key, alias.as_str()],
            )
            .sql()
    }
}

/// A small independent reader for transport tasks. It can check one scope's
/// generation only, with no access to package bodies or write methods.
#[derive(Clone)]
pub struct Fence(std::sync::Arc<FenceInner>);
struct FenceInner {
    conn: std::sync::Mutex<Connection>,
    scope: String,
    generation: u64,
    _lease: Lease,
}
impl Fence {
    pub fn check(&self) -> Result<()> {
        let r = self.0.conn.lock().map_err(|_| Error::Unavailable)?;
        let generation: u64 = r
            .query_row(
                "SELECT generation FROM pkg_epochs WHERE scope=?",
                [&self.0.scope],
                |r| r.get(0),
            )
            .sql()?;
        if generation != self.0.generation {
            return Err(Error::RevisionConflict);
        }
        Ok(())
    }
}
impl Registry {
    pub fn fence(&self, generation: u64) -> Result<Fence> {
        let _lease = self.db.budget().reserve(Kind::Sqlite, None, 256 << 10)?;
        let file = self.db.0.root.join("agent.sqlite");
        let conn = Connection::open_with_flags(
            file,
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_NOFOLLOW
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .sql()?;
        conn.busy_timeout(Duration::from_millis(100)).sql()?;
        conn.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; PRAGMA mmap_size=0; PRAGMA cache_size=-256;").sql()?;
        let fence = Fence(std::sync::Arc::new(FenceInner {
            conn: std::sync::Mutex::new(conn),
            scope: self.key.clone(),
            generation,
            _lease,
        }));
        fence.check()?;
        Ok(fence)
    }
}
