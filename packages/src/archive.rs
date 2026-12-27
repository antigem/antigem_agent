//! Never unpack a peer's path on the host. File bodies share an unnamed
//! bounded spool. A separate sorted index provides deterministic pinning.
use super::*;
use crate::source::{Origin, Source, valid_path};
use antigem_store::Database;
use std::fs::File;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub path: String,
    pub bytes: u64,
    pub executable: bool,
    pub digest: String,
    #[serde(skip)]
    pub(crate) offset: u64,
}
pub struct Stage {
    pub(crate) source: Source,
    pub(crate) revision: String,
    pub(crate) digest: String,
    pub(crate) files: BTreeMap<String, Entry>,
    pub(crate) spool: File,
    names: BTreeMap<String, (String, bool, bool)>,
    count: usize,
    total: u64,
    ceiling: u64,
    _lease: Lease,
}
impl Stage {
    pub fn digest(&self) -> &str {
        &self.digest
    }
    pub fn revision(&self) -> &str {
        &self.revision
    }
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.files.values()
    }
    pub fn source(&self) -> &Source {
        &self.source
    }
    pub fn total(&self) -> u64 {
        self.total
    }
    pub(crate) fn empty(db: &Database, source: Source) -> Result<Self> {
        source.validate()?;
        let pool = db.budget();
        let disk = pool.policy().disk;
        let ceiling = MAX_EXPANDED.min(disk.job_spool_mib.min(disk.total_spool_mib) * MIB);
        if ceiling == 0 {
            return Err(Error::Budget);
        }
        let _lease = pool.reserve(Kind::Cache, None, 4 * MIB)?;
        Ok(Self {
            source,
            revision: String::new(),
            digest: String::new(),
            files: BTreeMap::new(),
            spool: db.private_scratch(ceiling)?,
            names: BTreeMap::new(),
            count: 0,
            total: 0,
            ceiling,
            _lease,
        })
    }
    fn name(&mut self, path: &str, dir: bool) -> Result<()> {
        self.count += 1;
        if self.count > MAX_ENTRIES || self.names.len() >= 2048 {
            return Err(Error::TooLarge);
        }
        if !valid_path(path) {
            return Err(Error::Denied);
        }
        let mut prefix = String::new();
        for part in path.split('/') {
            if !prefix.is_empty() {
                prefix.push('/')
            }
            prefix.push_str(part);
            let last = prefix.len() == path.len();
            let folder = dir || !last;
            let key = normalized(&prefix);
            if key.len() > 512 {
                return Err(Error::TooLarge);
            }
            if let Some((prior, old_dir, explicit)) = self.names.get_mut(&key) {
                if prior != &prefix || *old_dir != folder || last && *explicit {
                    return Err(Error::RequestConflict);
                }
                *explicit |= last;
            } else {
                self.names.insert(key, (prefix.clone(), folder, last));
            }
        }
        Ok(())
    }
    pub(crate) fn add(
        &mut self,
        path: String,
        bytes: u64,
        executable: bool,
        r: impl Read,
    ) -> Result<()> {
        self.name(&path, false)?;
        if bytes > MAX_FILE || self.total + bytes > self.ceiling {
            return Err(Error::TooLarge);
        }
        let mut body = r.take(bytes + 1);
        let mut buffer = [0; 32768];
        let mut seen = 0u64;
        let mut digest = Sha256::new();
        loop {
            let n = body.read(&mut buffer).map_err(|_| Error::Protocol)?;
            if n == 0 {
                break;
            }
            seen += n as u64;
            if seen > bytes {
                return Err(Error::TooLarge);
            }
            digest.update(&buffer[..n]);
            self.spool
                .write_all(&buffer[..n])
                .map_err(|_| Error::Storage)?;
        }
        if seen != bytes {
            return Err(Error::Interrupted);
        }
        self.files.insert(
            path.clone(),
            Entry {
                path,
                bytes,
                executable,
                digest: format!("{:x}", digest.finalize()),
                offset: self.total,
            },
        );
        self.total += bytes;
        Ok(())
    }
    pub fn read(&mut self, path: &str, limit: usize) -> Result<Vec<u8>> {
        let file = self.files.get(path).ok_or(Error::Unavailable)?;
        if file.bytes > limit as u64 {
            return Err(Error::TooLarge);
        }
        self.spool
            .seek(SeekFrom::Start(file.offset))
            .map_err(|_| Error::Storage)?;
        let mut data = vec![0; file.bytes as usize];
        self.spool
            .read_exact(&mut data)
            .map_err(|_| Error::Storage)?;
        if hash(&data) != file.digest {
            return Err(Error::RevisionConflict);
        }
        Ok(data)
    }
    pub fn document(&mut self, path: &str, guard: &Privacy) -> Result<String> {
        let text = String::from_utf8(self.read(path, MAX_DOCUMENT)?)
            .map_err(|_| Error::InvalidMessage)?
            .replace("\r\n", "\n");
        guard.require_clean(&text)?;
        Ok(text)
    }
    pub(crate) fn finish(mut self, revision: Option<String>, strip: bool) -> Result<Self> {
        let subpath = match &self.source.origin {
            Origin::GitHub { subpath, .. } => subpath.clone(),
            _ => String::new(),
        };
        let root = if strip {
            let first = self.files.keys().next().ok_or(Error::Unavailable)?;
            format!("{}/", first.split_once('/').ok_or(Error::Protocol)?.0)
        } else {
            String::new()
        };
        let relative = if subpath.is_empty() {
            String::new()
        } else {
            format!("{subpath}/")
        };
        let mut digest = Sha256::new();
        let mut total = 0;
        let mut filtered = BTreeMap::new();
        for (path, mut entry) in self.files {
            let path = path.strip_prefix(&root).ok_or(Error::Protocol)?;
            let Some(path) = path.strip_prefix(&relative) else {
                continue;
            };
            entry.path = path.into();
            digest.update(encode(&entry)?);
            total += entry.bytes;
            filtered.insert(path.to_owned(), entry);
        }
        if filtered.is_empty() {
            return Err(Error::Unavailable);
        }
        self.files = filtered;
        self.total = total;
        self.names.clear();
        self.digest = format!("{:x}", digest.finalize());
        self.revision = revision.unwrap_or_else(|| self.digest.clone());
        Ok(self)
    }
    pub fn local(db: &Database, mut source: Source) -> Result<Self> {
        let Origin::Local { path } = &mut source.origin else {
            return Err(Error::InvalidMessage);
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let meta = std::fs::symlink_metadata(&*path).map_err(|_| Error::Unavailable)?;
            if meta.is_symlink() || !meta.is_file() && !meta.is_dir() {
                return Err(Error::Denied);
            }
            let mut opened = open_local(path)?;
            let actual = opened.metadata().map_err(|_| Error::Storage)?;
            if (actual.dev(), actual.ino()) != (meta.dev(), meta.ino()) {
                return Err(Error::RevisionConflict);
            }
            *path = path.canonicalize().map_err(|_| Error::Unavailable)?;
            if meta.is_dir() {
                let mut stage = Self::empty(db, source)?;
                stage.walk(&opened, "", meta.dev())?;
                stage.finish(None, false)
            } else {
                if meta.nlink() != 1 {
                    return Err(Error::Denied);
                }
                if path.file_name().is_some_and(|name| name == "SKILL.md") {
                    let mut stage = Self::empty(db, source)?;
                    stage.add(
                        "SKILL.md".into(),
                        meta.len(),
                        meta.mode() & 0o111 != 0,
                        &mut opened,
                    )?;
                    return stage.finish(None, false);
                }
                Self::compressed(db, source, &mut opened, None, false)
            }
        }
        #[cfg(not(unix))]
        {
            let _ = (db, path);
            Err(Error::Unsupported)
        }
    }
    #[cfg(unix)]
    fn walk(&mut self, dir: &File, prefix: &str, device: u64) -> Result<()> {
        use rustix::fs::{self, AtFlags, FileType, Mode, OFlags as O};
        use std::os::unix::fs::MetadataExt;
        for entry in fs::Dir::read_from(dir).map_err(|_| Error::Storage)? {
            let entry = entry.map_err(|_| Error::Storage)?;
            let name = entry.file_name().to_str().map_err(|_| Error::Denied)?;
            if matches!(name, "." | ".." | ".git") {
                continue;
            }
            let path = format!("{prefix}{name}");
            if !valid_path(&path) {
                return Err(Error::Denied);
            }
            let stat =
                fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).map_err(|_| Error::Unavailable)?;
            let kind = FileType::from_raw_mode(stat.st_mode);
            if !matches!(kind, FileType::Directory | FileType::RegularFile) {
                return Err(Error::Denied);
            }
            let file = File::from(
                fs::openat(
                    dir,
                    name,
                    O::NOFOLLOW | O::CLOEXEC | O::NONBLOCK | O::RDONLY,
                    Mode::empty(),
                )
                .map_err(|_| Error::Denied)?,
            );
            let m = file.metadata().map_err(|_| Error::Storage)?;
            if m.dev() != device || m.ino() != stat.st_ino as u64 {
                return Err(Error::RevisionConflict);
            }
            if m.is_dir() {
                self.name(&path, true)?;
                self.walk(&file, &format!("{path}/"), device)?
            } else {
                if !m.is_file() || m.nlink() != 1 || m.mode() & 0o6000 != 0 {
                    return Err(Error::Denied);
                }
                self.add(path, m.len(), m.mode() & 0o111 != 0, &file)?;
                let after = file.metadata().map_err(|_| Error::Storage)?;
                if after.len() != m.len()
                    || after.ctime() != m.ctime()
                    || after.ctime_nsec() != m.ctime_nsec()
                {
                    return Err(Error::RevisionConflict);
                }
            }
        }
        Ok(())
    }
    pub(crate) fn compressed(
        db: &Database,
        source: Source,
        r: &mut (impl Read + Seek),
        revision: Option<String>,
        strip: bool,
    ) -> Result<Self> {
        let n = r.seek(SeekFrom::End(0)).map_err(|_| Error::Storage)?;
        if !(4..=MAX_FETCH).contains(&n) {
            return Err(Error::TooLarge);
        }
        let mut magic = [0; 4];
        r.rewind().map_err(|_| Error::Storage)?;
        r.read_exact(&mut magic).map_err(|_| Error::Protocol)?;
        r.rewind().map_err(|_| Error::Storage)?;
        let mut stage = Self::empty(db, source)?;
        // A ratio bound also applies when the advertised uncompressed sizes
        // are deliberately false. The per-entry reader checks the actual end.
        stage.ceiling = stage.ceiling.min((n * 128).max(MIB));
        if magic == *b"PK\x03\x04" {
            stage.zip(r, n)?
        } else if magic.starts_with(&[0x1f, 0x8b]) {
            stage.tar(flate2::read::MultiGzDecoder::new(r))?
        } else {
            stage.tar(r)?
        }
        stage.finish(revision, strip)
    }
}
#[cfg(unix)]
fn open_local(path: &Path) -> Result<File> {
    use rustix::fs::{self, Mode, OFlags as O};
    let mut dir = fs::open(
        if path.is_absolute() { "/" } else { "." },
        O::CLOEXEC | O::RDONLY | O::DIRECTORY,
        Mode::empty(),
    )
    .map_err(|_| Error::Storage)?;
    for component in path.components() {
        match component {
            std::path::Component::Normal(name) => {
                dir = fs::openat(
                    &dir,
                    name,
                    O::NOFOLLOW | O::RDONLY | O::CLOEXEC | O::NONBLOCK,
                    Mode::empty(),
                )
                .map_err(|_| Error::Denied)?
            }
            std::path::Component::RootDir | std::path::Component::CurDir => {}
            _ => return Err(Error::Denied),
        }
    }
    Ok(File::from(dir))
}

fn pax(bytes: &[u8]) -> Result<Option<String>> {
    let mut input = bytes;
    let mut path = None;
    while !input.is_empty() {
        let space = input
            .iter()
            .position(|&c| c == b' ')
            .ok_or(Error::Protocol)?;
        let length = std::str::from_utf8(&input[..space])
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .ok_or(Error::Protocol)?;
        if length > input.len() || length <= space + 2 || input[length - 1] != b'\n' {
            return Err(Error::Protocol);
        }
        let text =
            std::str::from_utf8(&input[space + 1..length - 1]).map_err(|_| Error::Protocol)?;
        let (k, v) = text.split_once('=').ok_or(Error::Protocol)?;
        match k {
            "path" if path.is_none() => path = Some(v.into()),
            "comment" | "mtime" | "atime" | "ctime" | "uid" | "gid" | "uname" | "gname" => {}
            _ => return Err(Error::Denied),
        }
        input = &input[length..];
    }
    Ok(path)
}
impl Stage {
    fn tar(&mut self, r: impl Read) -> Result<()> {
        let mut archive = tar::Archive::new(r.take(self.ceiling + 2 * MIB + 1));
        let mut pending: Option<String> = None;
        for (index, entry) in archive
            .entries()
            .map_err(|_| Error::Protocol)?
            .raw(true)
            .enumerate()
        {
            if index > MAX_ENTRIES * 2 {
                return Err(Error::TooLarge);
            }
            let mut entry = entry.map_err(|_| Error::Protocol)?;
            let kind = entry.header().entry_type();
            let size = entry.size();
            if kind.is_gnu_longname()
                || kind.is_pax_global_extensions()
                || kind.is_pax_local_extensions()
            {
                if pending.is_some() || size > MAX_FRONTMATTER as u64 {
                    return Err(Error::Denied);
                }
                let mut text = vec![];
                entry.read_to_end(&mut text).map_err(|_| Error::Protocol)?;
                if kind.is_gnu_longname() {
                    if text.last() == Some(&0) {
                        text.pop();
                    }
                    pending = Some(String::from_utf8(text).map_err(|_| Error::Denied)?);
                } else {
                    pending = pax(&text)?;
                    if kind.is_pax_global_extensions() && pending.is_some() {
                        return Err(Error::Denied);
                    }
                }
                continue;
            }
            let raw = String::from_utf8(entry.path_bytes().to_vec()).map_err(|_| Error::Denied)?;
            let name = pending.take().unwrap_or(raw);
            let mode = entry.header().mode().map_err(|_| Error::Protocol)?;
            if mode & 0o6000 != 0 {
                return Err(Error::Denied);
            }
            if kind.is_dir() && (name == "./" || name == ".") {
                continue;
            }
            let path = crate::source::relative(&name)?;
            if kind.is_dir() && size == 0 {
                self.name(&path, true)?
            } else if kind.is_file() && !name.ends_with('/') {
                self.add(path, size, mode & 0o111 != 0, &mut entry)?
            } else {
                return Err(Error::Denied);
            }
        }
        let mut remaining = archive.into_inner();
        let mut block = [0; 8192];
        let mut padding = 0;
        loop {
            let n = remaining.read(&mut block).map_err(|_| Error::Protocol)?;
            if n == 0 {
                break;
            }
            if block[..n].iter().any(|b| *b != 0) {
                return Err(Error::Protocol);
            }
            padding += n;
        }
        if pending.is_some() || remaining.limit() == 0 || padding < 512 {
            return Err(Error::Protocol);
        }
        Ok(())
    }
    fn zip(&mut self, r: &mut (impl Read + Seek), n: u64) -> Result<()> {
        let length = (n as usize).min(65535 + 22);
        r.seek(SeekFrom::End(-(length as i64)))
            .map_err(|_| Error::Storage)?;
        let mut tail = vec![0; length];
        r.read_exact(&mut tail).map_err(|_| Error::Protocol)?;
        let index = tail
            .windows(4)
            .rposition(|w| w == b"PK\x05\x06")
            .ok_or(Error::Protocol)?;
        let end = &tail[index..];
        if end.len() < 22 {
            return Err(Error::Protocol);
        }
        let small = |i: usize| u16::from_le_bytes([end[i], end[i + 1]]) as usize;
        let large =
            |i: usize| u32::from_le_bytes([end[i], end[i + 1], end[i + 2], end[i + 3]]) as u64;
        let files = small(10);
        let directory = large(16);
        if files > MAX_ENTRIES
            || small(4) != 0
            || small(6) != 0
            || small(8) != files
            || end.len() != 22 + small(20)
            || large(12) > MIB
            || directory + large(12) != n - end.len() as u64
        {
            return Err(Error::Denied);
        }
        r.rewind().map_err(|_| Error::Storage)?;
        let mut archive = zip::ZipArchive::new(r).map_err(|_| Error::Protocol)?;
        // Reject repeated central-directory keys even if the reader would
        // otherwise collapse the duplicate into one map entry.
        if archive.len() != files
            || archive.offset() != 0
            || archive
                .has_overlapping_files()
                .map_err(|_| Error::Protocol)?
        {
            return Err(Error::RequestConflict);
        }
        for i in 0..files {
            let mut item = archive.by_index(i).map_err(|_| Error::Protocol)?;
            let mode = item.unix_mode().unwrap_or(0);
            if item.encrypted()
                || item.is_symlink()
                || mode & 0o6000 != 0
                || !matches!(mode & 0o170000, 0 | 0o040000 | 0o100000)
                || item
                    .data_start()
                    .and_then(|n| n.checked_add(item.compressed_size()))
                    .is_none_or(|p| p > directory)
            {
                return Err(Error::Denied);
            }
            let raw = std::str::from_utf8(item.name_raw()).map_err(|_| Error::Denied)?;
            if item.name() != raw {
                return Err(Error::Denied);
            }
            let path = crate::source::relative(raw)?;
            if item.is_dir() && item.size() == 0 {
                self.name(&path, true)?
            } else if item.is_file() && mode & 0o170000 != 0o040000 {
                self.add(path, item.size(), mode & 0o111 != 0, &mut item)?
            } else {
                return Err(Error::Denied);
            }
        }
        Ok(())
    }
}
