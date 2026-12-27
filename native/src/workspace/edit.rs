use super::root::*;
use antigem_contract::*;
use antigem_engine::{Clock, Permit};
use rustix::fs::{self, AtFlags, Mode, OFlags as O, RenameFlags};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{Read, Write},
    os::unix::fs::MetadataExt,
    path::Path,
};

#[derive(Debug)]
pub struct Edit {
    pub path: String,
    pub revision: String,
    pub after: String,
    pub diff: String,
}
impl Edit {
    pub fn prepare(root: &Root, path: &str, revision: &str, old: &str, new: &str) -> Result<Self> {
        if old.is_empty() || new == old || old.len() + new.len() > 65536 {
            return Err(Error::InvalidMessage);
        }
        let snap = root.read(path)?;
        if snap.revision != revision {
            return Err(Error::RevisionConflict);
        }
        let normalize = |s: &str| s.replace("\r\n", "\n");
        let crlf = snap.text.contains("\r\n") && !snap.text.replace("\r\n", "").contains('\n');
        let convert = |s: &str| {
            if crlf {
                normalize(s).replace('\n', "\r\n")
            } else {
                s.to_owned()
            }
        };
        let old = convert(old);
        let new = convert(new);
        let start = snap.text.find(&old).ok_or(Error::RevisionConflict)?;
        let next = start + old.chars().next().ok_or(Error::InvalidMessage)?.len_utf8();
        if snap.text[next..].contains(&old) {
            return Err(Error::RevisionConflict);
        }
        let mut after = snap.text.clone();
        after.replace_range(start..start + old.len(), &new);
        if after.len() > FILE_MAX {
            return Err(Error::TooLarge);
        }
        if after == snap.text || after.starts_with('\u{feff}') != snap.text.starts_with('\u{feff}')
        {
            return Err(Error::InvalidMessage);
        }
        root.inspect(&after)?;
        let diff = diff(path, &snap.text, &after)?;
        Ok(Self {
            path: path.into(),
            revision: revision.into(),
            after,
            diff,
        })
    }
}
fn diff(path: &str, before: &str, after: &str) -> Result<String> {
    // Count common lines without retaining a vector of offsets for each file.
    let lines = |s: &str| s.split_inclusive('\n').count();
    let start = before
        .split_inclusive('\n')
        .zip(after.split_inclusive('\n'))
        .take_while(|(a, b)| a == b)
        .count();
    let a = lines(before) - start;
    let b = lines(after) - start;
    let end = before
        .split_inclusive('\n')
        .rev()
        .zip(after.split_inclusive('\n').rev())
        .take(a.min(b))
        .take_while(|(x, y)| x == y)
        .count();
    let range = |n| match n {
        0 => format!("{start},0"),
        1 => format!("{}", start + 1),
        _ => format!("{},{n}", start + 1),
    };
    let mut result = format!(
        "--- a/{path}\n+++ b/{path}\n@@ -{} +{} @@\n",
        range(a - end),
        range(b - end)
    );
    for (sign, text, count) in [('-', before, a), ('+', after, b)] {
        for line in text.split_inclusive('\n').skip(start).take(count - end) {
            if line.len() + result.len() + 1 > 64000 {
                return Err(Error::TooLarge);
            }
            result.push(sign);
            result.push_str(line);
            if !line.ends_with('\n') {
                result.push_str("\n\\ No newline at end of file\n")
            }
            if result.len() > 64000 {
                return Err(Error::TooLarge);
            }
        }
    }
    Ok(result)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Intent {
    pub schema: u16,
    pub checkpoint: ArtifactId,
    pub binding: Binding,
    pub effect: EffectId,
    pub call: CallId,
    pub actor: ActorId,
    pub time_ms: u64,
    pub root: String,
    pub path: String,
    pub revision: String,
    pub before: String,
    #[serde(default)]
    pub after: Option<String>,
    pub after_hash: String,
    pub mode: u32,
    pub diff: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Applied {
    pub checkpoint: ArtifactId,
    pub before_revision: String,
    pub after_revision: String,
    pub effect: EffectId,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Boundary {
    BeforeIntent,
    IntentSaved,
    Staged,
    Exchanged,
    BeforeReceipt,
    ReceiptSaved,
}
pub struct Journal {
    path: std::path::PathBuf,
    dir: File,
}
fn sync(dir: &File) -> Result<()> {
    dir.sync_all().map_err(|_| Error::Storage)
}
fn create(dir: &File, name: &str) -> Result<File> {
    fs::openat(
        dir,
        name,
        O::CLOEXEC | O::CREATE | O::EXCL | O::WRONLY | O::NOFOLLOW,
        Mode::from_raw_mode(0o600),
    )
    .map(File::from)
    .map_err(|_| Error::Storage)
}
pub fn uid() -> u32 {
    rustix::process::geteuid().as_raw()
}
pub fn private_dir(path: &Path) -> Result<File> {
    let dir = directory(path)?;
    let m = dir.metadata().map_err(|_| Error::Storage)?;
    if m.uid() != uid() || m.mode() & 0o077 != 0 {
        return Err(Error::Denied);
    }
    Ok(dir)
}
impl Journal {
    pub fn open(path: &Path, root: &Root) -> Result<Self> {
        let dir = private_dir(path)?;
        let resolved = path.canonicalize().map_err(|_| Error::Storage)?;
        if resolved.starts_with(&root.path)
            || root.path.starts_with(&resolved)
            || root_id(&directory(&resolved)?)? != root_id(&dir)?
            || dir.metadata().map_err(|_| Error::Storage)?.dev()
                != root.dir.metadata().map_err(|_| Error::Storage)?.dev()
        {
            return Err(Error::Denied);
        }
        sync(&dir)?;
        Ok(Self {
            dir,
            path: resolved,
        })
    }
    fn verify(&self) -> Result<()> {
        if root_id(&private_dir(&self.path)?)? != root_id(&self.dir)? {
            return Err(Error::Denied);
        }
        Ok(())
    }
    pub(super) fn save(&self, name: &str, value: &impl Serialize) -> Result<()> {
        self.verify()?;
        let temp = format!("{name}.tmp");
        let mut file = create(&self.dir, &temp)?;
        serde_json::to_writer(&file, value).map_err(|_| Error::Storage)?;
        file.flush().map_err(|_| Error::Storage)?;
        sync(&file)?;
        fs::renameat_with(&self.dir, &temp, &self.dir, name, RenameFlags::NOREPLACE)
            .map_err(|_| Error::Storage)?;
        sync(&self.dir)
    }
    pub fn intent(&self, id: &ArtifactId) -> Result<Intent> {
        let f = open(&self.dir, &format!("{}.intent", id.as_str()), O::RDONLY)?;
        let intent: Intent =
            serde_json::from_reader(f.take(4 << 20)).map_err(|_| Error::Storage)?;
        if intent.schema != 1 || intent.checkpoint != *id {
            return Err(Error::Storage);
        }
        Ok(intent)
    }
    pub fn receipt(&self, id: &ArtifactId) -> Result<Applied> {
        let f = open(&self.dir, &format!("{}.result", id.as_str()), O::RDONLY)?;
        let result: Applied = serde_json::from_reader(f.take(4096)).map_err(|_| Error::Storage)?;
        if result.checkpoint != *id {
            return Err(Error::Storage);
        }
        Ok(result)
    }
    pub fn apply(
        &self,
        root: &Root,
        edit: &Edit,
        permit: &Permit,
        observer: &mut impl FnMut(Boundary, &ArtifactId) -> Result<()>,
        clock: impl Fn() -> Clock,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Result<Applied> {
        if !permit.approved(clock()) {
            return Err(Error::Expired);
        }
        let _lock = root.lock(true)?;
        let snap = root.read(&edit.path)?;
        if snap.revision != edit.revision {
            return Err(Error::RevisionConflict);
        }
        let dir = root.parent(&edit.path)?;
        let dm = dir.metadata().map_err(|_| Error::Storage)?;
        let mode = snap.meta.mode() & 0o7777;
        if dm.uid() != uid()
            || dm.mode() & 0o022 != 0
            || snap.meta.uid() != uid()
            || mode & 0o7000 != 0
            || mode & 0o200 == 0
            || fs::flistxattr(&snap.file, &mut [0u8; 1][..]).ok() != Some(0)
        {
            return Err(Error::Denied);
        }
        fs::flock(&snap.file, fs::FlockOperation::NonBlockingLockExclusive)
            .map_err(|_| Error::Busy)?;
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).map_err(|_| Error::Unavailable)?;
        let id = format!("checkpoint-{:032x}", u128::from_be_bytes(random));
        let stage = format!("{id}.stage");
        let checkpoint = ArtifactId::new(id.clone())?;
        let intent = Intent {
            schema: 1,
            checkpoint: checkpoint.clone(),
            binding: permit.binding().clone(),
            effect: permit.effect().clone(),
            call: permit.call().id.clone(),
            actor: permit.actor().clone(),
            time_ms: clock().unix_ms,
            root: root.identity.clone(),
            path: edit.path.clone(),
            revision: edit.revision.clone(),
            before: snap.text,
            after: Some(edit.after.clone()),
            after_hash: bytes_hash(&edit.after),
            mode,
            diff: edit.diff.clone(),
        };
        observer(Boundary::BeforeIntent, &checkpoint)?;
        self.save(&format!("{id}.intent"), &intent)?;
        observer(Boundary::IntentSaved, &checkpoint)?;
        let mut staged = create(&self.dir, &stage)?;
        let mut exchanged = false;
        let result = (|| {
            staged
                .write_all(edit.after.as_bytes())
                .map_err(|_| Error::Storage)?;
            fs::fchmod(&staged, Mode::from_raw_mode(mode)).map_err(|_| Error::Storage)?;
            sync(&staged)?;
            sync(&self.dir)?;
            let sm = staged.metadata().map_err(|_| Error::Storage)?;
            if sm.gid() != snap.meta.gid()
                || sm.mode() & 0o7777 != mode
                || fs::flistxattr(&staged, &mut [0u8; 1][..]).ok() != Some(0)
            {
                return Err(Error::Denied);
            }
            observer(Boundary::Staged, &checkpoint)?;
            self.verify()?;
            let leaf = edit.path.rsplit('/').next().ok_or(Error::Denied)?;
            if root.read(&edit.path)?.revision != edit.revision
                || root_id(&root.parent(&edit.path)?)? != root_id(&dir)?
            {
                return Err(Error::RevisionConflict);
            }
            if !permit.approved(clock()) {
                return Err(Error::Expired);
            }
            if cancelled.load(std::sync::atomic::Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            // Exchange keeps the displaced inode available even if a third-party
            // editor raced the last revision check. Never truncate the target.
            fs::renameat_with(&self.dir, &stage, &dir, leaf, RenameFlags::EXCHANGE)
                .map_err(|_| Error::RevisionConflict)?;
            exchanged = true;
            observer(Boundary::Exchanged, &checkpoint)?;
            sync(&dir)?;
            sync(&self.dir)?;
            let displaced = fs::statat(&self.dir, &stage, AtFlags::SYMLINK_NOFOLLOW)
                .map_err(|_| Error::DeliveryUnknown)?;
            let installed = root.read(&edit.path)?;
            if installed.meta.ino() != sm.ino() || installed.text != edit.after {
                return Err(Error::DeliveryUnknown);
            }
            if displaced.st_ino != snap.meta.ino()
                || snapshot(open(&self.dir, &stage, O::RDONLY)?)?.text != intent.before
            {
                // Keep both files. The old name may have been a symlink, so
                // restore by descriptor-relative exchange without following it.
                fs::renameat_with(&self.dir, &stage, &dir, leaf, RenameFlags::EXCHANGE)
                    .map_err(|_| Error::DeliveryUnknown)?;
                sync(&dir)?;
                sync(&self.dir)?;
                exchanged = false;
                return Err(Error::RevisionConflict);
            }
            let result = Applied {
                checkpoint,
                before_revision: edit.revision.clone(),
                after_revision: installed.revision,
                effect: permit.effect().clone(),
            };
            observer(Boundary::BeforeReceipt, &result.checkpoint)?;
            self.save(&format!("{id}.result"), &result)?;
            observer(Boundary::ReceiptSaved, &result.checkpoint)?;
            Ok(result)
        })();
        if exchanged && result.is_err() {
            return Err(Error::DeliveryUnknown);
        }
        // Only remove a staging entry after confirmation. A cleanup failure
        // leaves a recoverable private copy and cannot authorize another edit.
        let _ = fs::unlinkat(&self.dir, &stage, AtFlags::empty());
        let _ = sync(&self.dir);
        result
    }
}

impl Edit {
    /// Reverse only the originally changed range. If later edits moved it,
    /// require a single exact post-image match including its line boundaries.
    pub fn restore(root: &Root, intent: &Intent, revision: &str) -> Result<Self> {
        let current = root.read(&intent.path)?;
        if revision != current.revision {
            return Err(Error::RevisionConflict);
        }
        let after = if bytes_hash(&current.text) == intent.after_hash {
            intent.before.clone()
        } else {
            let applied = intent.after.as_ref().ok_or(Error::RevisionConflict)?;
            if bytes_hash(applied) != intent.after_hash {
                return Err(Error::RevisionConflict);
            }
            let start = intent
                .before
                .split_inclusive('\n')
                .zip(applied.split_inclusive('\n'))
                .take_while(|(a, b)| a == b)
                .map(|(line, _)| line.len())
                .sum::<usize>();
            let before = &intent.before[start..];
            let applied = &applied[start..];
            let tail = before
                .split_inclusive('\n')
                .rev()
                .zip(applied.split_inclusive('\n').rev())
                .take_while(|(a, b)| a == b)
                .map(|(s, _)| s.len())
                .sum::<usize>();
            let new = &applied[..applied.len() - tail];
            let old = &before[..before.len() - tail];
            if new.is_empty() {
                return Err(Error::RevisionConflict);
            }
            let location = current.text.find(new).ok_or(Error::RevisionConflict)?;
            if (location > 0 && !current.text[..location].ends_with('\n'))
                || (!new.ends_with('\n') && location + new.len() != current.text.len())
            {
                return Err(Error::RevisionConflict);
            }
            return Self::prepare(root, &intent.path, revision, new, old);
        };
        root.inspect(&after)?;
        let preview = diff(&intent.path, &current.text, &after)?;
        Ok(Self {
            path: intent.path.clone(),
            revision: revision.into(),
            after,
            diff: preview,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use antigem_providers::privacy::Privacy;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    #[test]
    fn preserve_bytes_and_match_only_once() {
        let temp = tempfile::tempdir().unwrap();
        let root = Root::bind(temp.path(), Privacy::default(), vec![]).unwrap();
        for (input, old, new, expected) in [
            (
                "\u{feff}first\r\nsecond\r\n",
                "second",
                "2\n3",
                "\u{feff}first\r\n2\r\n3\r\n",
            ),
            ("one\r\ntwo\nthree", "two", "z", "one\r\nz\nthree"),
            ("🌱 xyz", "xyz", "x", "🌱 x"),
            ("a\nb\n", "b\n", "", "a\n"),
        ] {
            fs::write(temp.path().join("text"), input).unwrap();
            let revision = root.read("text").unwrap().revision;
            let proposal = Edit::prepare(&root, "text", &revision, old, new).unwrap();
            assert_eq!(proposal.after, expected);
            if input == "🌱 xyz" {
                assert!(proposal.diff.contains("No newline at end"));
            }
        }
        fs::write(temp.path().join("text"), "aaa").unwrap();
        let revision = root.read("text").unwrap().revision;
        for old in ["aa", "a", "missing"] {
            assert_eq!(
                Edit::prepare(&root, "text", &revision, old, "x").unwrap_err(),
                Error::RevisionConflict
            );
        }
    }
    #[test]
    fn reject_untrusted_journal_or_replaced_root() {
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().join("project");
        let replacement = temp.path().join("previous");
        let journal = temp.path().join("state");
        fs::create_dir(&project).unwrap();
        fs::create_dir(&journal).unwrap();
        fs::set_permissions(&journal, fs::Permissions::from_mode(0o755)).unwrap();
        let root = Root::bind(&project, Privacy::default(), vec![]).unwrap();
        assert!(Journal::open(&journal, &root).is_err());
        assert!(Journal::open(&project, &root).is_err());
        fs::set_permissions(&journal, fs::Permissions::from_mode(0o700)).unwrap();
        let store = Journal::open(&journal, &root).unwrap();
        fs::set_permissions(&journal, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(store.verify(), Err(Error::Denied));
        fs::rename(&project, &replacement).unwrap();
        fs::create_dir(&project).unwrap();
        assert_eq!(root.recheck(), Err(Error::RevisionConflict));
        let link = temp.path().join("link");
        symlink(project, &link).unwrap();
        assert!(Root::bind(&link, Privacy::default(), vec![]).is_err());
    }
}
