use super::*;
use antigem_engine::SessionStore;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Update {
    Accepted,
    Activity,
    AwaitingDecision,
    Completed,
    Cancelled,
    Interrupted,
    Failed,
    Review,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub seq: u64,
    pub generation: u64,
    pub update: Update,
    /// Only displayable, completed message text. Never raw deltas, tool data,
    /// decision bodies, attachment handles or provider state.
    pub prompt: Option<String>,
    pub reply: Option<String>,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostPage {
    pub schema: u16,
    pub scope: String,
    pub subscription: RequestId,
    pub after: u64,
    pub through: u64,
    pub more: bool,
    pub entries: Vec<Entry>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ack {
    pub subscription: RequestId,
    pub through: u64,
    pub digest: String,
}
impl HostPage {
    pub(super) fn ack(&self, body: &[u8]) -> Ack {
        Ack {
            subscription: self.subscription.clone(),
            through: self.through,
            digest: format!("{:x}", Sha256::digest(body)),
        }
    }
}
struct Offered {
    bytes: Vec<u8>,
    ack: Ack,
}
pub struct Subscription {
    guard: Guard,
    id: RequestId,
    after: u64,
    epoch: u64,
    offered: Option<Offered>,
    previous: Option<Ack>,
    _slot: Rc<()>,
    _lease: Lease,
}
impl Subscription {
    pub fn cursor(&self) -> u64 {
        self.after
    }
    pub fn id(&self) -> &RequestId {
        &self.id
    }
}

impl Authority {
    /// Pull only. There is one unacknowledged packet per subscription and
    /// no background reader. Dropping the subscription releases its slot.
    pub fn subscribe(&mut self, grant: Grant, now: u64) -> Result<Subscription> {
        let r = grant.0;
        self.verify(&r.guard, now)?;
        let Operation::History { after } = r.frame.operation else {
            return Err(Error::Denied);
        };
        if after > self.store.summary()?.cursor {
            return Err(Error::CursorGap);
        }
        self.feeds.retain(|slot| slot.strong_count() != 0);
        if self.feeds.len() >= MAX_CHANNELS {
            return Err(Error::Busy);
        }
        let slot = Rc::new(());
        self.feeds.push(Rc::downgrade(&slot));
        Ok(Subscription {
            guard: r.guard,
            id: fresh()?,
            after,
            epoch: self.store.memory_epoch()?,
            offered: None,
            previous: None,
            _slot: slot,
            _lease: r._lease,
        })
    }
    fn subscription(&self, sub: &Subscription, now: u64) -> Result<()> {
        self.verify(&sub.guard, now)?;
        if sub.epoch != self.store.memory_epoch()? {
            return Err(Error::RevisionConflict);
        }
        Ok(())
    }
    fn message(&self, e: &Event, role: &str) -> Result<Option<String>> {
        let pos:Option<u64>=self.store.db().conn().query_row(
            "SELECT m.position FROM context_turns t JOIN messages m ON m.session=t.session
            WHERE t.session=? AND t.run=? AND m.role=? AND m.first_seq BETWEEN t.first_seq AND t.last_seq
            ORDER BY m.first_seq DESC LIMIT 1",params![self.store.id(),e.run_id.as_str(),role],|r|r.get(0)).optional().sql()?;
        let Some(pos) = pos else { return Ok(None) };
        match self.store.read_message(pos, &self.privacy) {
            Ok(record)
                if !record.truncated && record.excerpt.len() <= 4096 && record.role == role =>
            {
                Ok(Some(record.excerpt))
            }
            Ok(_) | Err(Error::Denied | Error::Unavailable) => Ok(None),
            Err(e) => Err(e),
        }
    }
    fn entry(&self, event: Event) -> Result<Entry> {
        let update = match event.data {
            Data::TurnAccepted { .. } => Update::Accepted,
            Data::Completed {} => Update::Completed,
            Data::QuestionPending { .. } | Data::ApprovalPending { .. } => Update::AwaitingDecision,
            Data::Cancelled {} => Update::Cancelled,
            Data::Interrupted {} => Update::Interrupted,
            Data::Failed { .. } => Update::Failed,
            Data::NeedsReview { .. } => Update::Review,
            _ => Update::Activity,
        };
        let (prompt, reply) = if update == Update::Completed {
            (
                self.message(&event, "user")?,
                self.message(&event, "assistant")?,
            )
        } else {
            (None, None)
        };
        let mut entry = Entry {
            seq: event.seq,
            generation: event.owner_generation,
            update,
            prompt,
            reply,
        };
        if bounded_json(&entry, CHUNK - 1024).is_err() {
            entry.prompt = None;
            entry.reply = None
        }
        Ok(entry)
    }
    pub fn pull<'a>(&self, sub: &'a mut Subscription, now: u64) -> Result<Option<&'a [u8]>> {
        self.subscription(sub, now)?;
        if sub.offered.is_none() {
            let store = &self.store;
            let events = store.page(PageRequest {
                owner_generation: store.binding().owner_generation,
                after: sub.after,
                limit: 16,
            })?;
            if events.events.is_empty() {
                return Ok(None);
            }
            let mut page = HostPage {
                schema: VERSION,
                scope: sub.guard.channel.scope.clone(),
                subscription: sub.id.clone(),
                after: sub.after,
                through: sub.after,
                more: events.more,
                entries: vec![],
            };
            let mut left = CHUNK - 512;
            for event in events.events {
                if event.seq != page.through + 1 {
                    return Err(Error::CursorGap);
                }
                let entry = self.entry(event)?;
                let bytes = encode(&entry)?.len() + 1;
                if bytes > left {
                    page.more = true;
                    break;
                }
                left -= bytes;
                page.through = entry.seq;
                page.entries.push(entry);
            }
            if page.entries.is_empty() {
                return Err(Error::Budget);
            }
            let bytes = bounded_json(&page, CHUNK)?;
            let ack = page.ack(&bytes);
            sub.offered = Some(Offered { bytes, ack });
        }
        self.subscription(sub, now)?;
        Ok(sub.offered.as_ref().map(|v| v.bytes.as_slice()))
    }
    pub fn ack(&self, sub: &mut Subscription, ack: &Ack, now: u64) -> Result<()> {
        self.subscription(sub, now)?;
        if sub.previous.as_ref() == Some(ack) {
            return Ok(());
        }
        if sub.offered.as_ref().map(|e| &e.ack) != Some(ack) {
            return Err(Error::CursorGap);
        }
        sub.offered = None;
        sub.after = ack.through;
        sub.previous = Some(ack.clone());
        Ok(())
    }
}
