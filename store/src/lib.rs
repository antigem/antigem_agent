//! Private SQLite authority. All clones refer to the same serialized connection.
//! No UI lifetime, global profile lookup or platform transport is required.
mod trace;
mod transcript;
pub use trace::Trace;
mod artifact;
mod media;
pub use media::{MediaReceipt, MediaState};
mod catalog;
pub use catalog::UpdateReview;
pub mod context;
pub mod delegation;
pub mod editor;
mod history;
pub mod hosts;
pub mod knowledge;
pub mod packages;
pub mod portable;
pub mod recall;
mod recovery;
mod session;
pub mod workflow;
use antigem_contract::*;
use antigem_engine::budget::{Budget, Kind, Lease, MIB, Settings};
pub use artifact::*;
pub use history::*;
pub use recovery::*;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::{Deserialize, Serialize};
pub use session::*;
use std::{
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

pub const SCHEMA: u32 = 12;
pub(crate) trait Sql<T> {
    fn sql(self) -> Result<T>;
}
impl<T> Sql<T> for rusqlite::Result<T> {
    fn sql(self) -> Result<T> {
        self.map_err(|e| match e {
            rusqlite::Error::SqliteFailure(err, _) => match err.code {
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked => {
                    Error::Busy
                }
                rusqlite::ErrorCode::ConstraintViolation => Error::RequestConflict,
                _ => Error::Storage,
            },
            rusqlite::Error::QueryReturnedNoRows => Error::Unavailable,
            _ => Error::Storage,
        })
    }
}
struct Inner {
    conn: Connection,
    root: PathBuf,
    pool: Budget,
    _cache: Lease,
}
#[derive(Clone)]
pub struct Database(Rc<Inner>);
pub fn random_id(prefix: &str) -> Result<String> {
    let mut rand = [0; 16];
    getrandom::fill(&mut rand).map_err(|_| Error::Unavailable)?;
    Ok(format!("{prefix}-{:032x}", u128::from_be_bytes(rand)))
}
fn private(root: &Path) -> Result<PathBuf> {
    let root = root.canonicalize().map_err(|_| Error::Storage)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::metadata(&root).map_err(|_| Error::Storage)?;
        if !meta.is_dir()
            || meta.uid() != rustix::process::geteuid().as_raw()
            || meta.mode() & 0o077 != 0
        {
            return Err(Error::Denied);
        }
        for name in [
            "agent.sqlite",
            "agent.sqlite-wal",
            "agent.sqlite-shm",
            "agent.sqlite-journal",
        ] {
            match fs::symlink_metadata(root.join(name)) {
                Ok(meta)
                    if meta.is_file()
                        && meta.nlink() == 1
                        && meta.uid() == rustix::process::geteuid().as_raw() => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                _ => return Err(Error::Denied),
            }
        }
    }
    #[cfg(not(unix))]
    return Err(Error::Unsupported);
    #[cfg(unix)]
    Ok(root)
}
fn migrate(conn: &mut Connection) -> Result<()> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .sql()?;
    let version: u32 = tx
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .sql()?;
    if version > SCHEMA {
        return Err(Error::IncompatibleVersion);
    }
    if version == 0 {
        let count: u32 = tx
            .query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))
            .sql()?;
        if count != 0 {
            return Err(Error::IncompatibleVersion);
        }
        tx.execute_batch(include_str!("schema.sql")).sql()?;
    }
    if version < 2 {
        tx.execute_batch(include_str!("migration.sql")).sql()?;
    }
    if version < 3 {
        tx.execute_batch(catalog::SCHEMA3).sql()?;
        tx.execute_batch(trace::TABLE).sql()?;
    }
    if version < 4 {
        tx.execute_batch(media::MIGRATE).sql()?;
    }
    if version < 5 {
        tx.execute_batch(include_str!("context.sql")).sql()?;
        context::index_existing(&tx)?;
    }
    if version < 6 {
        tx.execute_batch(workflow::MIGRATE).sql()?;
    }
    if version < 7 {
        tx.execute_batch(include_str!("packages.sql")).sql()?;
    }
    if version < 8 {
        tx.execute_batch(include_str!("delegation.sql")).sql()?;
    }
    if version < 9 {
        tx.execute_batch(include_str!("editor.sql")).sql()?;
    }
    if version < 10 {
        tx.execute_batch(include_str!("native.sql")).sql()?;
    }
    if version < 11 {
        tx.execute_batch(include_str!("portable.sql")).sql()?;
    }
    if version < 12 {
        tx.execute_batch(include_str!("hosts.sql")).sql()?;
    }
    tx.commit().sql()
}
impl Database {
    pub fn open(path: &Path, pool: Budget) -> Result<Self> {
        let root = private(path)?;
        let path = root.join("agent.sqlite");
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW;
        let mut conn = Connection::open_with_flags(path, flags).sql()?;
        conn.busy_timeout(Duration::from_millis(750)).sql()?;
        conn.set_limit(rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH, 1 << 20);
        conn.execute_batch("PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL; PRAGMA temp_store=FILE; PRAGMA mmap_size=0; PRAGMA cache_size=-512;").sql()?;
        migrate(&mut conn)?;
        if let Some(raw) = conn
            .query_row("SELECT body FROM settings WHERE id=1", [], |r| {
                r.get::<_, Vec<u8>>(0)
            })
            .optional()
            .sql()?
        {
            pool.reload(decode::<Settings>(&raw)?.resolve()?)?;
        }
        let policy = pool.policy();
        let limits = policy.sqlite;
        // A connection gets only its share, even when the read pool is cold.
        let bytes = limits.cache_total_mib * MIB / (limits.readers + 1);
        let mapped = limits.mapped_mib * MIB / (limits.readers + 1);
        let cache = pool.reserve(Kind::Sqlite, None, bytes + mapped)?;
        let mode: String = conn
            .query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))
            .sql()?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(Error::Storage);
        }
        conn.pragma_update(None, "cache_size", -(bytes as i64 / 1024))
            .sql()?;
        conn.pragma_update(None, "mmap_size", mapped).sql()?;
        let page_size: u64 = conn
            .pragma_query_value(None, "page_size", |r| r.get(0))
            .sql()?;
        conn.pragma_update(
            None,
            "wal_autocheckpoint",
            limits.checkpoint_mib * MIB / page_size,
        )
        .sql()?;
        conn.set_prepared_statement_cache_capacity(limits.statements_per_connection as usize);
        Ok(Self(Rc::new(Inner {
            conn,
            root,
            pool,
            _cache: cache,
        })))
    }
    pub fn budget(&self) -> Budget {
        self.0.pool.clone()
    }
    pub fn settings(&self) -> Result<Settings> {
        let data: Option<Vec<u8>> = self
            .conn()
            .query_row("SELECT body FROM settings WHERE id=1", [], |r| r.get(0))
            .optional()
            .sql()?;
        data.map(|bytes| decode(&bytes))
            .unwrap_or_else(|| Ok(Settings::default()))
    }
    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        let policy = settings.resolve()?;
        self.conn()
            .execute(
                "INSERT OR REPLACE INTO settings VALUES(1,?1)",
                [encode(settings)?],
            )
            .sql()?;
        self.0.pool.reload(policy)?;
        self.expire_traces()?;
        self.trim()
    }
    pub fn trim(&self) -> Result<()> {
        self.conn().flush_prepared_statement_cache();
        self.conn().execute_batch("PRAGMA shrink_memory;").sql()?;
        self.0.pool.evicted();
        Ok(())
    }
    /// Unnamed file on the owner's private volume. The caller must enforce
    /// the approved write ceiling as bytes arrive. Drop closes the last link.
    pub fn private_scratch(&self, max_bytes: u64) -> Result<fs::File> {
        let policy = self.budget().policy().disk;
        if max_bytes > policy.job_spool_mib.min(policy.total_spool_mib) * MIB {
            return Err(Error::Budget);
        }
        self.require_space(max_bytes)?;
        tempfile::tempfile_in(&self.0.root).map_err(|_| Error::Storage)
    }
    pub fn disk_bytes(&self) -> Result<u64> {
        let mut bytes = 0u64;
        for f in fs::read_dir(&self.0.root).map_err(|_| Error::Storage)? {
            let entry = f.map_err(|_| Error::Storage)?;
            if entry.file_type().map_err(|_| Error::Storage)?.is_file() {
                bytes = bytes.saturating_add(entry.metadata().map_err(|_| Error::Storage)?.len());
            }
        }
        Ok(bytes)
    }
    pub fn set_max_pages(&self, n: u32) -> Result<u32> {
        if n == 0 {
            return Err(Error::InvalidMessage);
        }
        self.conn()
            .query_row(&format!("PRAGMA max_page_count={n}"), [], |r| r.get(0))
            .sql()
    }
    pub fn integrity(&self) -> Result<()> {
        let check: String = self
            .conn()
            .query_row("PRAGMA quick_check", [], |r| r.get(0))
            .sql()?;
        if check != "ok" {
            return Err(Error::Storage);
        }
        Ok(())
    }
    pub(crate) fn conn(&self) -> &Connection {
        &self.0.conn
    }
    pub(crate) fn require_space(&self, n: u64) -> Result<()> {
        #[cfg(unix)]
        {
            let stat = rustix::fs::statvfs(&self.0.root).map_err(|_| Error::Storage)?;
            if stat.f_bavail.saturating_mul(stat.f_frsize)
                < n.saturating_add(self.budget().policy().disk.min_free_mib * MIB)
            {
                return Err(Error::Storage);
            }
        }
        Ok(())
    }
}

impl Database {
    /// Rebuild only derived access paths. Never clear authoritative records
    /// when verification fails. Callers can retain a copy and export instead.
    pub fn rebuild_indexes(&self) -> Result<()> {
        let tx = self.conn().unchecked_transaction().sql()?;
        tx.execute_batch(
            "DROP INDEX IF EXISTS sessions_actor;
            DROP INDEX IF EXISTS queue_order;
            DROP INDEX IF EXISTS ref_counts;
            CREATE INDEX sessions_actor ON sessions(actor,id);
            CREATE INDEX queue_order ON queue(session,position);
            CREATE INDEX ref_counts ON refs(artifact);",
        )
        .sql()?;
        tx.commit().sql()?;
        self.integrity()
    }
}
