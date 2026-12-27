//! Immutable application bytes shared by preview, hashing and every attempt.
//! The host supplies a private, read-only spool only for disk-eligible requests.
use antigem_contract::*;
use antigem_engine::budget::*;
use serde::{Serialize, Serializer};
use std::{io::Write, sync::Arc};

pub trait Spool: Send + Sync {
    fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> Result<()>;
}
enum Backing {
    Resident(String, Lease),
    Binary(Vec<u8>, Lease),
    Private(Arc<dyn Spool>),
}
#[derive(Clone)]
pub struct Payload {
    inner: Arc<Backing>,
    masked: Option<Arc<(String, Lease)>>,
    len: usize,
    chunk: usize,
}
impl Serialize for Payload {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        if let Some(value) = &self.masked {
            s.serialize_str(&value.0)
        } else if let Some(text) = self.resident() {
            s.serialize_str(text)
        } else {
            serde_json::json!({"private_spool_bytes":self.len}).serialize(s)
        }
    }
}
impl Payload {
    pub(crate) fn new(bytes: Vec<u8>, pool: &Budget, chat: Option<&SessionId>) -> Result<Self> {
        let len = bytes.len();
        let lease = pool.reserve(Kind::Request, chat, bytes.capacity() as u64 + 128)?;
        Ok(Self {
            masked: None,
            inner: Arc::new(Backing::Resident(
                String::from_utf8(bytes).map_err(|_| Error::InvalidMessage)?,
                lease,
            )),
            len,
            chunk: pool.policy().provider.chunk_kib as usize * 1024,
        })
    }
    pub(crate) fn mask(
        &mut self,
        preview: Vec<u8>,
        pool: &Budget,
        chat: Option<&SessionId>,
    ) -> Result<()> {
        let lease = pool.reserve(Kind::Request, chat, preview.capacity() as u64 + 128)?;
        self.masked = Some(Arc::new((
            String::from_utf8(preview).map_err(|_| Error::InvalidMessage)?,
            lease,
        )));
        Ok(())
    }
    pub fn protected(&self) -> bool {
        self.masked.is_some()
    }
    pub fn preview(&self) -> Option<&str> {
        self.masked
            .as_ref()
            .map(|p| p.0.as_str())
            .or_else(|| self.resident())
    }
    pub fn resident(&self) -> Option<&str> {
        match self.inner.as_ref() {
            Backing::Resident(s, _lease) => Some(s),
            Backing::Private(_) | Backing::Binary(..) => None,
        }
    }
    pub(crate) fn binary(
        bytes: Vec<u8>,
        preview: Vec<u8>,
        pool: &Budget,
        id: &SessionId,
    ) -> Result<Self> {
        let len = bytes.len();
        let lease = pool.reserve(Kind::Request, Some(id), bytes.capacity() as u64 + 128)?;
        let mut data = Self {
            inner: Arc::new(Backing::Binary(bytes, lease)),
            masked: None,
            len,
            chunk: pool.policy().provider.chunk_kib as usize * 1024,
        };
        data.mask(preview, pool, Some(id))?;
        Ok(data)
    }
    pub fn resident_bytes(&self) -> Option<&[u8]> {
        match self.inner.as_ref() {
            Backing::Resident(text, _) => Some(text.as_bytes()),
            Backing::Binary(data, _lease) => Some(data),
            Backing::Private(_) => None,
        }
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn chunk(&self) -> usize {
        self.chunk
    }
    pub fn read(&self, offset: usize, buf: &mut [u8]) -> Result<()> {
        if offset
            .checked_add(buf.len())
            .is_none_or(|end| end > self.len)
            || buf.len() > self.chunk
        {
            return Err(Error::InvalidMessage);
        }
        match self.inner.as_ref() {
            Backing::Resident(s, _) => {
                buf.copy_from_slice(&s.as_bytes()[offset..offset + buf.len()]);
                Ok(())
            }
            Backing::Binary(data, _) => {
                buf.copy_from_slice(&data[offset..offset + buf.len()]);
                Ok(())
            }
            Backing::Private(spool) => spool.read_exact_at(offset as u64, buf),
        }
    }
    pub fn copy(&self, mut output: impl Write) -> Result<()> {
        let mut chunk = vec![0; self.chunk];
        for offset in (0..self.len).step_by(self.chunk) {
            let n = (self.len - offset).min(self.chunk);
            self.read(offset, &mut chunk[..n])?;
            output.write_all(&chunk[..n]).map_err(|_| Error::Storage)?;
        }
        Ok(())
    }
    pub(crate) fn spill(&mut self, spool: Arc<dyn Spool>) -> Result<()> {
        let text = self.resident().ok_or(Error::InvalidMessage)?;
        let mut buf = vec![0; self.chunk];
        for (i, slice) in text.as_bytes().chunks(self.chunk).enumerate() {
            spool.read_exact_at((i * self.chunk) as u64, &mut buf[..slice.len()])?;
            if slice != &buf[..slice.len()] {
                return Err(Error::RevisionConflict);
            }
        }
        self.inner = Arc::new(Backing::Private(spool));
        Ok(())
    }
}
