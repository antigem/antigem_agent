//! Every lookup starts at a pinned directory descriptor. Granting a display
//! path does not allow later mounts or links to change its meaning.
use antigem_contract::{Error, Result};
use antigem_providers::privacy::Privacy;
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use rustix::fs::{self, AtFlags, Mode, OFlags as O, ResolveFlags as R};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, Metadata},
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub const FILE_MAX: usize = 512 * 1024;
const RESOLVE: R = R::NO_SYMLINKS
    .union(R::BENEATH)
    .union(R::NO_XDEV)
    .union(R::NO_MAGICLINKS);
pub fn directory(path: &Path) -> Result<File> {
    fs::openat2(
        fs::CWD,
        path,
        O::CLOEXEC | O::DIRECTORY | O::RDONLY,
        Mode::empty(),
        R::NO_SYMLINKS | R::NO_MAGICLINKS,
    )
    .map(File::from)
    .map_err(|_| Error::Unavailable)
}
pub fn open(dir: &File, path: &str, flags: O) -> Result<File> {
    fs::openat2(
        dir,
        path,
        flags | O::CLOEXEC | O::NONBLOCK | O::NOCTTY,
        Mode::empty(),
        RESOLVE,
    )
    .map(File::from)
    .map_err(|_| Error::Denied)
}
pub fn root_id(file: &File) -> Result<String> {
    let meta = file.metadata().map_err(|_| Error::Storage)?;
    Ok(format!("root-{}-{}", meta.dev(), meta.ino()))
}
pub struct Snapshot {
    pub text: String,
    pub revision: String,
    pub meta: Metadata,
    pub file: File,
}
pub fn bytes_hash(text: &str) -> String {
    format!("{:x}", Sha256::digest(text))
}
pub fn snapshot(file: File) -> Result<Snapshot> {
    let meta = file.metadata().map_err(|_| Error::Unavailable)?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(Error::Denied);
    }
    if meta.len() > FILE_MAX as u64 {
        return Err(Error::TooLarge);
    }
    let mut text = String::new();
    text.try_reserve_exact(meta.len() as usize + 1)
        .map_err(|_| Error::Budget)?;
    (&file)
        .take(FILE_MAX as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|_| Error::InvalidMessage)?;
    if text.len() > FILE_MAX || text.contains('\0') {
        return Err(Error::InvalidMessage);
    }
    let after = file.metadata().map_err(|_| Error::Unavailable)?;
    if meta.len() != text.len() as u64
        || (meta.ctime(), meta.ctime_nsec()) != (after.ctime(), after.ctime_nsec())
    {
        return Err(Error::RevisionConflict);
    }
    let revision = bytes_hash(&format!(
        "{}:{}:{}:{}:{}:{}",
        meta.dev(),
        meta.ino(),
        meta.mode(),
        meta.ctime(),
        meta.ctime_nsec(),
        text
    ));
    Ok(Snapshot {
        text,
        revision,
        meta,
        file,
    })
}
fn excluded(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("checkpoint-")
        || name.starts_with('.')
        || name.ends_with(['.', ' '])
        || name.starts_with(' ')
        || matches!(
            name.as_str(),
            "private"
                | "secrets"
                | "credentials"
                | "node_modules"
                | "target"
                | "build"
                | "dist"
                | "vendor"
                | "__pycache__"
                | "id_rsa"
                | "id_ed25519"
                | "auth.json"
                | "kubeconfig"
                | "passwords"
                | "proc"
                | "sys"
                | "dev"
        )
        || ["token", "secret", "credential", "password", "private_key"]
            .iter()
            .any(|p| name.contains(p))
        || [
            ".key",
            ".p12",
            ".pfx",
            ".pem",
            ".jks",
            ".keystore",
            ".env",
            ".sqlite",
            ".db",
            ".kdbx",
        ]
        .iter()
        .any(|e| name.ends_with(e))
}
pub fn check_path(path: &str) -> Result<()> {
    if path.is_empty()
        || path.len() > 2048
        || path.contains(['\\', ':'])
        || path.chars().any(char::is_control)
        || path.split('/').count() > 32
        || path
            .split('/')
            .any(|n| n.is_empty() || n.len() > 255 || excluded(n))
    {
        return Err(Error::Denied);
    }
    Ok(())
}
fn ignores(dir: &File) -> Result<GlobSet> {
    let mut rules = GlobSetBuilder::new();
    match fs::statat(dir, ".gitignore", AtFlags::SYMLINK_NOFOLLOW) {
        Err(rustix::io::Errno::NOENT) => {}
        Err(_) => return Err(Error::Denied),
        Ok(_) => {
            let raw = snapshot(open(dir, ".gitignore", O::RDONLY)?)?;
            if raw.text.len() > 32768 {
                return Err(Error::TooLarge);
            }
            for rule in raw
                .text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with(['#', '!']))
            {
                let pattern = rule.trim_matches('/');
                if pattern.is_empty() {
                    return Err(Error::Denied);
                }
                let pattern = if !rule.starts_with('/') && !pattern.contains('/') {
                    format!("**/{pattern}")
                } else {
                    pattern.to_string()
                };
                rules.add(
                    GlobBuilder::new(&pattern)
                        .literal_separator(true)
                        .build()
                        .map_err(|_| Error::Denied)?,
                );
            }
        }
    }
    rules.build().map_err(|_| Error::Denied)
}

pub struct Root {
    pub dir: File,
    pub path: PathBuf,
    pub identity: String,
    pub privacy: Privacy,
    private: Vec<String>,
}
impl Root {
    pub fn bind(path: &Path, privacy: Privacy, private: Vec<String>) -> Result<Self> {
        let dir = directory(path)?;
        let path = path.canonicalize().map_err(|_| Error::Unavailable)?;
        if path.parent().is_none()
            || path.starts_with("/proc")
            || path.starts_with("/sys")
            || path.starts_with("/dev")
        {
            return Err(Error::Denied);
        }
        let identity = root_id(&dir)?;
        if root_id(&directory(&path)?)? != identity {
            return Err(Error::RevisionConflict);
        }
        if private.len() > 128
            || private
                .iter()
                .any(|p| p.is_empty() || p.split('/').any(|v| matches!(v, "" | "." | "..")))
        {
            return Err(Error::InvalidMessage);
        }
        Ok(Self {
            dir,
            path,
            identity,
            privacy,
            private,
        })
    }
    pub fn try_clone(&self) -> Result<Self> {
        Ok(Self {
            dir: self.dir.try_clone().map_err(|_| Error::Storage)?,
            path: self.path.clone(),
            identity: self.identity.clone(),
            privacy: self.privacy.clone(),
            private: self.private.clone(),
        })
    }
    pub fn protect(&mut self, names: &[String]) -> Result<()> {
        if self.private.len() + names.len() > 128
            || names
                .iter()
                .any(|p| p.is_empty() || p.split('/').any(|v| matches!(v, "" | "." | "..")))
        {
            return Err(Error::InvalidMessage);
        }
        self.private.extend_from_slice(names);
        Ok(())
    }
    pub fn lock(&self, exclusive: bool) -> Result<File> {
        let lock = open(&self.dir, ".", O::DIRECTORY | O::RDONLY)?;
        fs::flock(
            &lock,
            if exclusive {
                fs::FlockOperation::NonBlockingLockExclusive
            } else {
                fs::FlockOperation::NonBlockingLockShared
            },
        )
        .map_err(|_| Error::Busy)?;
        Ok(lock)
    }
    pub fn recheck(&self) -> Result<()> {
        if root_id(&directory(&self.path)?)? != self.identity {
            return Err(Error::RevisionConflict);
        }
        Ok(())
    }
    fn allowed(&self, path: &str) -> Result<()> {
        check_path(path)?;
        self.privacy.require_clean(path)?;
        if self.private.iter().any(|p| {
            path == p
                || path
                    .strip_prefix(p)
                    .is_some_and(|rest| rest.starts_with('/'))
        }) {
            return Err(Error::Denied);
        }
        Ok(())
    }
    pub fn parent(&self, path: &str) -> Result<File> {
        self.recheck()?;
        self.allowed(path)?;
        let mut dir = open(&self.dir, ".", O::DIRECTORY | O::RDONLY)?;
        let mut remaining = path;
        loop {
            let rules = ignores(&dir)?;
            let mut end = 0;
            for component in remaining.split('/') {
                end += component.len();
                if rules.is_match(&remaining[..end]) {
                    return Err(Error::Denied);
                }
                end += 1;
            }
            let Some((next, rest)) = remaining.split_once('/') else {
                return Ok(dir);
            };
            dir = open(&dir, next, O::DIRECTORY | O::RDONLY)?;
            if fs::statat(&dir, ".git", AtFlags::SYMLINK_NOFOLLOW).is_ok() {
                return Err(Error::Denied);
            }
            remaining = rest;
        }
    }
    pub fn read(&self, path: &str) -> Result<Snapshot> {
        self.parent(path)?;
        let handle = File::from(
            fs::openat2(
                &self.dir,
                path,
                O::PATH | O::CLOEXEC,
                Mode::empty(),
                RESOLVE,
            )
            .map_err(|_| Error::Denied)?,
        );
        let meta = handle.metadata().map_err(|_| Error::Unavailable)?;
        if !meta.is_file() || meta.nlink() != 1 {
            return Err(Error::Denied);
        }
        let file = open(&self.dir, path, O::RDONLY)?;
        if file.metadata().map_err(|_| Error::Unavailable)?.ino() != meta.ino() {
            return Err(Error::RevisionConflict);
        }
        let snap = snapshot(file)?;
        self.inspect(&snap.text)?;
        Ok(snap)
    }
    pub fn inspect(&self, text: &str) -> Result<()> {
        self.privacy.require_clean(&text.replace("\r\n", "\n"))
    }
    /// Traverse only granted names. A partial scan never claims no matches.
    pub fn files(&self, cancel: &AtomicBool) -> Result<(Vec<String>, bool)> {
        self.recheck()?;
        let mut files = Vec::new();
        let mut budget = (10000usize, 1024 * 1024usize);
        let mut stack = vec![];
        let complete = self.walk("", &self.dir, &mut stack, &mut files, &mut budget, cancel)?;
        files.sort_unstable();
        Ok((files, !complete))
    }
    fn walk(
        &self,
        prefix: &str,
        dir: &File,
        stack: &mut Vec<(usize, GlobSet)>,
        out: &mut Vec<String>,
        budget: &mut (usize, usize),
        cancel: &AtomicBool,
    ) -> Result<bool> {
        stack.push((prefix.len(), ignores(dir)?));
        let mut names = vec![];
        for entry in fs::Dir::read_from(dir).map_err(|_| Error::Unavailable)? {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            if budget.0 == 0 {
                return Ok(false);
            }
            budget.0 -= 1;
            let entry = entry.map_err(|_| Error::Unavailable)?;
            let Ok(name) = entry.file_name().to_str() else {
                continue;
            };
            let path = format!("{prefix}{name}");
            if self.allowed(&path).is_err() || stack.iter().any(|(i, r)| r.is_match(&path[*i..])) {
                continue;
            }
            let Some(left) = budget.1.checked_sub(path.capacity() + 64) else {
                return Ok(false);
            };
            budget.1 = left;
            names.push(path);
        }
        names.sort_unstable();
        for path in names {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            let Ok(handle) = fs::openat2(
                &self.dir,
                &path,
                O::PATH | O::CLOEXEC,
                Mode::empty(),
                RESOLVE,
            ) else {
                continue;
            };
            let file = File::from(handle);
            let meta = file.metadata().map_err(|_| Error::Unavailable)?;
            if meta.is_file() && meta.nlink() == 1 {
                out.push(path)
            } else if meta.is_dir() {
                let child = open(&self.dir, &path, O::DIRECTORY | O::RDONLY)?;
                if fs::statat(&child, ".git", AtFlags::SYMLINK_NOFOLLOW).is_ok() {
                    continue;
                }
                if !self.walk(&format!("{path}/"), &child, stack, out, budget, cancel)? {
                    return Ok(false);
                }
            }
        }
        stack.pop();
        Ok(true)
    }
}
