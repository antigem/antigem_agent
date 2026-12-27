use crate::budget::{Budget, Kind, Lease};
use antigem_contract::*;
use std::collections::HashMap;

/// Retain the page reservation for as long as the viewer retains these events.
/// On the wire only the v1 Page fields are serialized.
#[derive(Debug, serde::Serialize)]
pub struct EventPage {
    pub events: Vec<Event>,
    pub cursor: u64,
    pub more: bool,
    #[serde(skip)]
    _lease: Lease,
}
impl EventPage {
    pub fn empty(pool: &Budget, chat: Option<&SessionId>, cursor: u64, limit: u16) -> Result<Self> {
        let bytes = pool.policy().history.page_kib * 1024;
        let lease = pool.reserve(Kind::Window, chat, bytes * 2 + u64::from(limit) * 2048)?;
        Ok(Self {
            events: Vec::with_capacity(usize::from(limit)),
            cursor,
            more: false,
            _lease: lease,
        })
    }
}
impl PartialEq for EventPage {
    fn eq(&self, other: &Self) -> bool {
        self.cursor == other.cursor && self.more == other.more && self.events == other.events
    }
}

/// The receipt and its causing events must be committed together or not at all.
pub trait SessionStore {
    fn checkpoint(&self, _run: &RunId, _step: u16, _snapshot: &[u8]) -> Result<()> {
        Ok(())
    }
    /// A short host-specific ownership fence held through an irreversible step.
    fn fence(&self) -> Result<Option<Box<dyn std::any::Any>>> {
        Ok(None)
    }
    fn cursor(&self) -> Result<u64> {
        Ok(0)
    }
    fn budget(&self) -> crate::budget::Budget {
        crate::budget::Budget::process()
    }

    fn durable(&self) -> bool;
    fn lookup(&self, actor: &ActorId, id: &RequestId) -> Result<Option<(Command, Receipt)>>;
    fn commit(
        &mut self,
        generation: u64,
        expected_seq: u64,
        events: &[Event],
        submission: Option<(&ActorId, &Command, &Receipt)>,
        ready: Option<(&crate::Request, u16)>,
    ) -> Result<()>;
    fn page(&self, request: PageRequest) -> Result<EventPage>;
}

pub struct Memory {
    generation: u64,
    events: Vec<Event>,
    commands: HashMap<(ActorId, RequestId), (Command, Receipt)>,
    remaining: usize,
    leases: Vec<crate::budget::Lease>,
    free: usize,
}
impl Memory {
    pub fn new(generation: u64, bytes: usize) -> Self {
        Self {
            generation,
            events: vec![],
            commands: HashMap::new(),
            remaining: bytes,
            leases: Vec::new(),
            free: 0,
        }
    }
    pub fn events(&self) -> &[Event] {
        &self.events
    }
}
impl SessionStore for Memory {
    fn durable(&self) -> bool {
        false
    }
    fn lookup(&self, actor: &ActorId, id: &RequestId) -> Result<Option<(Command, Receipt)>> {
        Ok(self.commands.get(&(actor.clone(), id.clone())).cloned())
    }
    fn commit(
        &mut self,
        generation: u64,
        expected_seq: u64,
        events: &[Event],
        submission: Option<(&ActorId, &Command, &Receipt)>,
        _ready: Option<(&crate::Request, u16)>,
    ) -> Result<()> {
        if generation != self.generation {
            return Err(Error::StaleOwner);
        }
        if expected_seq != self.events.len() as u64 {
            return Err(Error::CursorGap);
        }
        let mut remaining = self.remaining;
        for (i, event) in events.iter().enumerate() {
            if event.seq != expected_seq + 1 + i as u64 || event.owner_generation != generation {
                return Err(Error::CursorGap);
            }
            remaining = remaining
                .checked_sub(encode(event)?.len())
                .ok_or(Error::Storage)?;
        }
        let cost = (self.remaining - remaining) * 2
            + events.len() * (std::mem::size_of::<Event>() * 2 + 64)
            + submission.map_or(0, |(_, cmd, _)| {
                encode(cmd).map_or(MAX_MESSAGE, |b| b.len() + 1024)
            });
        if cost > self.free {
            let n = cost.max(64 << 10);
            let control = events.iter().any(|e| e.data.terminal());
            let lease = self.budget().reserve(
                if control {
                    crate::budget::Kind::Control
                } else {
                    crate::budget::Kind::Stream
                },
                events.first().map(|e| &e.session_id),
                n as u64,
            )?;
            self.leases.push(lease);
            self.free += n;
        }
        self.free -= cost;
        if let Some((actor, command, receipt)) = submission {
            let key = (actor.clone(), command.client_request_id.clone());
            if self.commands.contains_key(&key) {
                return Err(Error::RequestConflict);
            }
            remaining = remaining
                .checked_sub(encode(&(actor, command, receipt))?.len())
                .ok_or(Error::Storage)?;
            self.commands
                .insert(key, (command.clone(), receipt.clone()));
        }
        self.events.extend_from_slice(events);
        self.remaining = remaining;
        Ok(())
    }
    fn page(&self, request: PageRequest) -> Result<EventPage> {
        if request.owner_generation != self.generation {
            return Err(Error::StaleOwner);
        }
        if !(1..=MAX_PAGE).contains(&request.limit) {
            return Err(Error::InvalidMessage);
        }
        let start = usize::try_from(request.after).map_err(|_| Error::CursorGap)?;
        let available = self.events.get(start..).ok_or(Error::CursorGap)?;
        let mut page = EventPage::empty(
            &self.budget(),
            available.first().map(|e| &e.session_id),
            request.after,
            request.limit,
        )?;
        let mut left = MAX_MESSAGE - 128;
        for event in available.iter().take(request.limit as usize) {
            let Some(rest) = left.checked_sub(encode(event)?.len() + 1) else {
                if page.events.is_empty() {
                    return Err(Error::TooLarge);
                }
                break;
            };
            left = rest;
            page.events.push(event.clone());
            page.cursor = event.seq;
        }
        page.more = page.events.len() < available.len();
        Ok(page)
    }
}
