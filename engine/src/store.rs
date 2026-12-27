use antigem_contract::*;
use std::collections::HashMap;

/// The receipt and its causing events must be committed together or not at all.
pub trait SessionStore {
    fn durable(&self) -> bool;
    fn lookup(&self, actor: &ActorId, id: &RequestId) -> Result<Option<(Command, Receipt)>>;
    fn commit(
        &mut self,
        generation: u64,
        expected_seq: u64,
        events: &[Event],
        submission: Option<(&ActorId, &Command, &Receipt)>,
    ) -> Result<()>;
    fn page(&self, request: PageRequest) -> Result<Page>;
}

pub struct Memory {
    generation: u64,
    events: Vec<Event>,
    commands: HashMap<(ActorId, RequestId), (Command, Receipt)>,
    remaining: usize,
}
impl Memory {
    pub fn new(generation: u64, bytes: usize) -> Self {
        Self {
            generation,
            events: vec![],
            commands: HashMap::new(),
            remaining: bytes,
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
    fn page(&self, request: PageRequest) -> Result<Page> {
        if request.owner_generation != self.generation {
            return Err(Error::StaleOwner);
        }
        if !(1..=MAX_PAGE).contains(&request.limit) {
            return Err(Error::InvalidMessage);
        }
        let start = usize::try_from(request.after).map_err(|_| Error::CursorGap)?;
        let available = self.events.get(start..).ok_or(Error::CursorGap)?;
        let mut page = Page {
            cursor: request.after,
            more: false,
            events: vec![],
        };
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
