use super::*;
use antigem_engine::SessionStore;
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    time::SystemTime,
};

pub struct RangeBytes {
    data: Vec<u8>,
    _lease: Lease,
}
impl std::ops::Deref for RangeBytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.data
    }
}
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
fn private_file(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path).map_err(|_| Error::Storage)
}
impl SqlStore {
    /// Stream from an authorized input. The caller chooses the content grant,
    /// retention class and quota. No filesystem name comes from the model.
    pub fn publish(&self, mime: &str, mut source: impl Read, quota: u64) -> Result<ArtifactRef> {
        if mime.is_empty()
            || mime.len() > 128
            || !mime
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/.-+".contains(&b))
        {
            return Err(Error::InvalidMessage);
        }
        self.summary()?;
        let pool = self.budget();
        let policy = pool.policy();
        let limit = quota.min(policy.disk.total_spool_mib * MIB);
        let chunk = policy.sqlite.chunk_kib * 1024;
        let _lease = pool.reserve(Kind::Artifact, Some(&self.binding.session_id), chunk + 4096)?;
        let id = ArtifactId::new(random_id("blob")?)?;
        let path = self.db.0.root.join(id.as_str());
        let temp = Temp(path.with_extension("partial"));
        let mut file = private_file(&temp.0)?;
        let mut scratch = vec![0; chunk as usize];
        let mut bytes = 0u64;
        let mut hash = Sha256::new();
        loop {
            let n = source.read(&mut scratch).map_err(|_| Error::Unavailable)?;
            if n == 0 {
                break;
            }
            if bytes % (4 * MIB) < chunk {
                self.db.require_space(4 * MIB)?;
            }
            bytes = bytes.checked_add(n as u64).ok_or(Error::TooLarge)?;
            if bytes > limit {
                return Err(Error::Budget);
            }
            hash.update(&scratch[..n]);
            file.write_all(&scratch[..n]).map_err(|_| Error::Storage)?;
        }
        file.sync_all().map_err(|_| Error::Storage)?;
        let tx = self.db.conn().unchecked_transaction().sql()?;
        self.summary()?;
        let used: u64 = tx
            .query_row("SELECT coalesce(sum(bytes),0) FROM artifacts", [], |r| {
                r.get(0)
            })
            .sql()?;
        if used.saturating_add(bytes) > policy.disk.total_spool_mib * MIB {
            return Err(Error::Budget);
        }
        fs::hard_link(&temp.0, &path).map_err(|_| Error::Storage)?;
        drop(temp);
        File::open(&self.db.0.root)
            .and_then(|f| f.sync_all())
            .map_err(|_| Error::Storage)?;
        tx.execute(
            "INSERT INTO artifacts VALUES(?,?,?,?)",
            params![id.as_str(), bytes, mime, format!("{:x}", hash.finalize())],
        )
        .sql()?;
        tx.execute("INSERT INTO refs VALUES(?,?)", [self.id(), id.as_str()])
            .sql()?;
        tx.commit().sql()?;
        pool.spilled(bytes);
        Ok(ArtifactRef {
            session_id: self.binding.session_id.clone(),
            id,
            bytes,
            mime: mime.into(),
        })
    }
    pub fn artifact(&self, id: &ArtifactId) -> Result<ArtifactRef> {
        self.summary()?;
        let (bytes,mime)=self.db.conn().query_row("SELECT bytes,mime FROM artifacts JOIN refs ON artifact=id WHERE session=? AND id=?",
            [self.id(),id.as_str()],|r|Ok((r.get(0)?,r.get(1)?))).sql()?;
        Ok(ArtifactRef {
            session_id: self.binding.session_id.clone(),
            id: id.clone(),
            bytes,
            mime,
        })
    }
    pub fn read_range(&self, range: &ArtifactRange) -> Result<RangeBytes> {
        if self.artifact(&range.artifact.id)? != range.artifact {
            return Err(Error::Denied);
        }
        let pool = self.budget();
        let len = u64::from(range.length);
        if len == 0
            || len > pool.policy().queues.detail_kib * 1024
            || range
                .offset
                .checked_add(len)
                .is_none_or(|end| end > range.artifact.bytes)
        {
            return Err(Error::InvalidMessage);
        }
        let lease = pool.reserve(Kind::Artifact, Some(&self.binding.session_id), len + 1024)?;
        let path = self.db.0.root.join(range.artifact.id.as_str());
        let meta = fs::symlink_metadata(&path).map_err(|_| Error::Storage)?;
        if !meta.is_file() || meta.len() != range.artifact.bytes {
            return Err(Error::Storage);
        }
        let mut input = File::open(path).map_err(|_| Error::Storage)?;
        input
            .seek(SeekFrom::Start(range.offset))
            .map_err(|_| Error::Storage)?;
        let mut data = vec![0; len as usize];
        input.read_exact(&mut data).map_err(|_| Error::Storage)?;
        Ok(RangeBytes {
            data,
            _lease: lease,
        })
    }
    pub fn attach_artifact(&self, artifact: &ArtifactRef, role: &str) -> Result<()> {
        if !matches!(role, "user" | "assistant" | "tool") {
            return Err(Error::InvalidMessage);
        }
        let tx = self.db.conn().unchecked_transaction().sql()?;
        if self.artifact(&artifact.id)? != *artifact {
            return Err(Error::Denied);
        }
        self.insert_message(&tx, role, "", artifact.bytes, Some(&artifact.id), None)?;
        tx.commit().sql()
    }
    pub fn release(&self, id: &ArtifactId) -> Result<()> {
        self.artifact(id)?;
        let removed=self.db.conn().execute("DELETE FROM refs WHERE session=?1 AND artifact=?2 AND NOT EXISTS(SELECT 1 FROM messages WHERE session=?1 AND artifact=?2)",[self.id(),id.as_str()]).sql()?;
        if removed != 1 {
            return Err(Error::Busy);
        }
        Ok(())
    }
}
impl Database {
    pub fn collect(&self, now: SystemTime) -> Result<u64> {
        let grace = Duration::from_secs(self.budget().policy().disk.orphan_ttl_s);
        let mut freed = 0;
        for entry in fs::read_dir(&self.0.root).map_err(|_| Error::Storage)? {
            let entry = entry.map_err(|_| Error::Storage)?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let id = name.strip_suffix(".partial").unwrap_or(&name);
            let Some(tag) = id.strip_prefix("blob-") else {
                continue;
            };
            if tag.len() != 32
                || !tag.bytes().all(|b| b.is_ascii_hexdigit())
                || !entry.file_type().map_err(|_| Error::Storage)?.is_file()
            {
                continue;
            }
            let meta = entry.metadata().map_err(|_| Error::Storage)?;
            let modified = meta.modified().map_err(|_| Error::Storage)?;
            if now.duration_since(modified).unwrap_or_default() < grace {
                continue;
            }
            let tx = self.conn().unchecked_transaction().sql()?;
            if tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM refs WHERE artifact=?)",
                    [id],
                    |r| r.get::<_, bool>(0),
                )
                .sql()?
            {
                continue;
            }
            tx.execute("DELETE FROM artifacts WHERE id=?", [id]).sql()?;
            tx.commit().sql()?;
            fs::remove_file(entry.path()).map_err(|_| Error::Storage)?;
            freed += meta.len();
        }
        Ok(freed)
    }
}

#[cfg(unix)]
struct PrivateSpool(File);
#[cfg(unix)]
impl antigem_providers::payload::Spool for PrivateSpool {
    fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> Result<()> {
        std::os::unix::fs::FileExt::read_exact_at(&self.0, buf, offset).map_err(|_| Error::Storage)
    }
}
impl Database {
    /// Call only for content the owner permits on private disk. Side chats
    /// deliberately have no access to this service.
    pub fn spool(&self, plan: &mut antigem_providers::plan::Plan) -> Result<()> {
        if plan.manifest().operation == antigem_providers::editor::OperationKind::Side {
            return Err(Error::Denied);
        }
        let pool = self.budget();
        let p = pool.policy();
        let bytes = plan.payload().len() as u64;
        if plan.payload().protected() || bytes <= p.provider.spool_after_mib * MIB {
            return Ok(());
        }
        if bytes > p.disk.job_spool_mib * MIB {
            return Err(Error::Budget);
        }
        self.require_space(bytes)?;
        #[cfg(unix)]
        {
            let _lease = pool.reserve(Kind::Artifact, None, p.provider.chunk_kib * 2048)?;
            let mut file = tempfile::tempfile_in(&self.0.root).map_err(|_| Error::Storage)?;
            plan.payload().copy(&mut file)?;
            file.sync_all().map_err(|_| Error::Storage)?;
            plan.spill(std::sync::Arc::new(PrivateSpool(file)))?;
            pool.spilled(bytes);
            Ok(())
        }
        #[cfg(not(unix))]
        Err(Error::Unsupported)
    }
}
