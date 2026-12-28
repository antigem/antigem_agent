//! Safe side of the batched host boundary. The caller owns the connection.
//! Platform shims can copy these bytes without sharing runtime pointers.
use crate::{Clock, Session, SessionStore};
use antigem_contract::*;

pub struct View {
    owner: u64,
    session: SessionId,
    version: u16,
    max_bytes: usize,
    after: u64,
    offered: Option<u64>,
}
impl View {
    pub fn attach(
        binding: &Binding,
        cap: &HostCapabilities,
        min: u16,
        max: u16,
        after: u64,
    ) -> Result<Self> {
        let version = negotiate(min, max)?;
        if cap.host != binding.host || cap.generation != binding.owner_generation {
            return Err(Error::WrongBinding);
        }
        if !cap.available.contains(&Capability::History) || cap.max_batch_bytes < 4096 {
            return Err(Error::Unsupported);
        }
        Ok(Self {
            owner: cap.generation,
            session: binding.session_id.clone(),
            version,
            max_bytes: MAX_MESSAGE.min(cap.max_batch_bytes as usize),
            after,
            offered: None,
        })
    }
    pub fn cursor(&self) -> u64 {
        self.after
    }
    pub fn version(&self) -> u16 {
        self.version
    }
    pub fn submit<S: SessionStore>(
        &self,
        s: &mut Session<S>,
        actor: &ActorId,
        bytes: &[u8],
        clock: Clock,
    ) -> Result<Vec<u8>> {
        if s.binding().session_id != self.session || s.binding().owner_generation != self.owner {
            return Err(Error::StaleOwner);
        }
        encode(&s.submit(actor, &decode(bytes)?, clock)?)
    }
    pub fn batch<S: SessionStore>(&mut self, s: &Session<S>) -> Result<Vec<u8>> {
        if s.binding().session_id != self.session {
            return Err(Error::WrongBinding);
        }
        let mut page = s.store().page(PageRequest {
            owner_generation: self.owner,
            after: self.after,
            limit: MAX_PAGE,
        })?;
        let limit = self.offered.unwrap_or(page.cursor);
        let mut bytes = 128;
        let mut keep = 0;
        for event in &mut page.events {
            if event.seq > limit {
                break;
            }
            let n = encode(event)?.len() + 1;
            if bytes + n > self.max_bytes {
                if keep == 0 {
                    event.data = Data::DetailAvailable {
                        bytes: (n - 1) as u64,
                    };
                    keep = 1;
                }
                break;
            }
            bytes += n;
            keep += 1;
        }
        page.more |= keep < page.events.len();
        page.events.truncate(keep);
        page.cursor = page.events.last().map_or(self.after, |e| e.seq);
        if !page.events.is_empty() {
            self.offered = Some(page.cursor);
        }
        bounded_json(&page, self.max_bytes)
    }
    pub fn acknowledge(&mut self, cursor: u64) -> Result<()> {
        if self.offered != Some(cursor) {
            return Err(Error::CursorGap);
        }
        self.after = cursor;
        self.offered = None;
        Ok(())
    }
}
