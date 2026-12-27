//! Read and verify one descriptor-pinned executable for a trusted host service.
use antigem_contract::*;
use rustix::fs::{self, Mode, OFlags as O, ResolveFlags as R};
use sha2::{Digest, Sha256};
use std::{fs::File, os::unix::fs::MetadataExt, path::Path};
pub(crate) fn executable(path: &str) -> Result<File> {
    if !Path::new(path).is_absolute() {
        return Err(Error::Denied);
    }
    let file = File::from(
        fs::openat2(
            fs::CWD,
            path,
            O::RDONLY | O::NONBLOCK | O::CLOEXEC,
            Mode::empty(),
            R::NO_SYMLINKS | R::NO_MAGICLINKS,
        )
        .map_err(|_| Error::Unavailable)?,
    );
    let m = file.metadata().map_err(|_| Error::Storage)?;
    if !m.is_file()
        || m.mode() & 0o6022 != 0
        || m.mode() & 0o111 == 0
        || m.len() > 256 << 20
        || !(m.uid() == 0 || m.uid() == rustix::process::geteuid().as_raw())
    {
        return Err(Error::Denied);
    }
    Ok(file)
}
pub(crate) fn hash(file: &File) -> Result<String> {
    use std::os::unix::fs::FileExt;
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 32768];
    let mut offset = 0u64;
    loop {
        let n = file
            .read_at(&mut buffer, offset)
            .map_err(|_| Error::Storage)?;
        if offset == 0 && !buffer[..n].starts_with(b"\x7fELF") {
            return Err(Error::Denied);
        }
        if n == 0 {
            break;
        }
        digest.update(&buffer[..n]);
        offset += n as u64;
        if offset > 256 << 20 {
            return Err(Error::TooLarge);
        }
    }
    Ok(format!("{:x}", digest.finalize()))
}
pub fn program_digest(path: &str) -> Result<String> {
    hash(&executable(path)?)
}

/// Open without traversing symlinks. Keep this file open through execve.
pub fn pin(path: &str, sha256: &str) -> Result<File> {
    let file = executable(path)?;
    if hash(&file)? != sha256 {
        return Err(Error::RevisionConflict);
    }
    Ok(file)
}
