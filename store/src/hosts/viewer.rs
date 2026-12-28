//! The viewing installation stores routing references and acknowledgements.
//! The model, transcript, queued work and credentials stay on their authority.
use super::*;
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Location {
    Standalone(Binding),
    Linked {
        endpoint: Endpoint,
        profile: ProfileId,
        pin_revision: u64,
        principal: Principal,
    },
}
pub enum Target<'a> {
    Standalone(&'a SqlStore),
    Linked(&'a Channel),
}
#[derive(Debug, Serialize)]
pub struct Selection {
    pub version: u64,
    pub location: Location,
    pub after: u64,
    pub generation: u64,
    pub connected: bool,
    pub pending: Option<RequestId>,
}
#[derive(Debug, Serialize)]
pub struct Migration {
    previous: Option<Location>,
    destination: Location,
    expected: u64,
    stamp: String,
}
impl Migration {
    pub fn stamp(&self) -> &str {
        &self.stamp
    }
}
#[derive(Serialize, Deserialize)]
struct Pending {
    nonce: RequestId,
    digest: String,
}
#[derive(Clone)]
pub struct Directory {
    db: Database,
    actor: ActorId,
    viewer: HostId,
    chat: ThreadId,
}
impl Database {
    pub fn directory(&self, actor: ActorId, viewer: HostId, chat: ThreadId) -> Directory {
        Directory {
            db: self.clone(),
            actor,
            viewer,
            chat,
        }
    }
}
impl Directory {
    fn location(&self, target: &Target<'_>) -> Result<Location> {
        match target {
            Target::Standalone(store) => {
                if store.actor() != &self.actor
                    || store.binding().host != self.viewer
                    || !Rc::ptr_eq(&self.db.0, &store.db().0)
                {
                    return Err(Error::WrongBinding);
                }
                Ok(Location::Standalone(store.summary()?.binding))
            }
            Target::Linked(c) => {
                if c.peer.installation != self.viewer
                    || c.peer.actor != self.actor
                    || c.endpoint.owner.host == self.viewer
                {
                    return Err(Error::WrongBinding);
                }
                Ok(Location::Linked {
                    endpoint: c.endpoint.clone(),
                    profile: c.peer.profile.clone(),
                    pin_revision: c.peer.pin_revision,
                    principal: c.peer.principal,
                })
            }
        }
    }
    fn keys(&self) -> [&str; 3] {
        [
            self.actor.as_str(),
            self.viewer.as_str(),
            self.chat.as_str(),
        ]
    }
    fn selection(
        &self,
        version: Option<u64>,
    ) -> Result<(Selection, Option<Pending>, Option<String>)> {
        let [actor, viewer, chat] = self.keys();
        let mut q=self.db.conn().prepare_cached(
            "SELECT v.version,v.endpoint,v.cursor,v.generation,v.connected,h.pending,v.last_page,h.current
             FROM host_views h JOIN host_versions v USING(actor,viewer,chat)
             WHERE h.actor=? AND h.viewer=? AND h.chat=? AND v.version=coalesce(?,h.current)").sql()?;
        let mut rows = q.query(params![actor, viewer, chat, version]).sql()?;
        let r = rows.next().sql()?.ok_or(Error::Unavailable)?;
        let version = r.get(0).sql()?;
        let current = version == r.get::<_, u64>(7).sql()?;
        let pending: Option<Pending> = if current {
            r.get::<_, Option<String>>(5)
                .sql()?
                .map(|s| decode(s.as_bytes()))
                .transpose()?
        } else {
            None
        };
        let selection = Selection {
            version,
            location: decode(&r.get::<_, Vec<u8>>(1).sql()?)?,
            after: r.get(2).sql()?,
            generation: r.get(3).sql()?,
            connected: current && r.get(4).sql()?,
            pending: pending.as_ref().map(|p| p.nonce.clone()),
        };
        Ok((selection, pending, r.get(6).sql()?))
    }
    pub fn current(&self) -> Result<Selection> {
        Ok(self.selection(None)?.0)
    }
    pub fn previous(&self, version: u64) -> Result<Selection> {
        Ok(self.selection(Some(version))?.0)
    }
    fn review(&self, expected: u64, target: &Target<'_>) -> Result<Migration> {
        let destination = self.location(target)?;
        let previous = match self.current() {
            Ok(s) if s.version == expected => {
                if s.pending.is_some() {
                    return Err(Error::DeliveryUnknown);
                }
                if s.location == destination {
                    return Err(Error::RequestConflict);
                }
                if matches!(s.location, Location::Linked { .. }) && s.connected {
                    return Err(Error::Busy);
                }
                if let Location::Standalone(ref b) = s.location {
                    let old = self.db.attach(&self.actor, &b.session_id)?.summary()?;
                    if old.binding != *b || old.phase != Phase::Idle || old.queued != 0 {
                        return Err(Error::Busy);
                    }
                }
                Some(s.location)
            }
            Err(Error::Unavailable) if expected == 0 => None,
            Err(e) => return Err(e),
            _ => return Err(Error::RevisionConflict),
        };
        let stamp = hash(&(self.keys(), expected, &previous, &destination))?;
        Ok(Migration {
            previous,
            destination,
            expected,
            stamp,
        })
    }
    pub fn stage(&self, expected: u64, target: Target<'_>) -> Result<Migration> {
        self.review(expected, &target)
    }
    /// A reviewed change creates a new reference with its own cursor.
    /// Restore a prior endpoint by reviewing it again. Never copy its grants.
    pub fn select(&self, target: Target<'_>, review: &Migration, approved: &str) -> Result<u64> {
        let tx = self.db.conn().unchecked_transaction().sql()?;
        let next = review.expected.checked_add(1).ok_or(Error::Budget)?;
        if approved != review.stamp || self.review(review.expected, &target)?.stamp != approved {
            return Err(Error::Denied);
        }
        let [actor, viewer, chat] = self.keys();
        if next==1{
            tx.execute("INSERT INTO host_views VALUES(?,?,?,1,NULL)",[actor,viewer,chat]).sql()?;
        }else if tx.execute("UPDATE host_views SET current=? WHERE actor=? AND viewer=? AND chat=? AND current=? AND pending IS NULL",
            params![next,actor,viewer,chat,review.expected]).sql()?!=1{return Err(Error::RevisionConflict)}
        let generation = match target {
            Target::Standalone(_) => 0,
            Target::Linked(c) => c.peer.connection_generation,
        };
        tx.execute("INSERT INTO host_versions(actor,viewer,chat,version,endpoint,generation,connected) VALUES(?,?,?,?,?,?,1)",
            params![actor,viewer,chat,next,encode(&review.destination)?,generation]).sql()?;
        tx.commit().sql()?;
        Ok(next)
    }
    fn bound(&self, s: &Selection, c: &Channel) -> Result<()> {
        if s.location != self.location(&Target::Linked(c))? {
            return Err(Error::WrongBinding);
        }
        if !s.connected {
            return Err(Error::Unavailable);
        }
        if s.generation != c.peer.connection_generation {
            return Err(Error::StaleOwner);
        }
        Ok(())
    }
    /// Losing connectivity cannot change the selected host.
    pub fn connectivity(&self, c: &Channel, online: bool) -> Result<()> {
        let tx = self.db.conn().unchecked_transaction().sql()?;
        let s = self.current()?;
        if s.location != self.location(&Target::Linked(c))? {
            return Err(Error::WrongBinding);
        }
        let generation = c.peer.connection_generation;
        if (online && generation <= s.generation) || (!online && generation != s.generation) {
            return Err(Error::StaleOwner);
        }
        let [actor, viewer, chat] = self.keys();
        tx.execute("UPDATE host_versions SET generation=?,connected=? WHERE actor=? AND viewer=? AND chat=? AND version=?",
            params![generation,online,actor,viewer,chat,s.version]).sql()?;
        tx.commit().sql()
    }
    /// Persist intent before the bridge attempts delivery. Reopening a view
    /// with an outstanding operation permits status checks, never automatic send.
    pub fn sending(&self, c: &Channel, frame: &Frame) -> Result<()> {
        let tx = self.db.conn().unchecked_transaction().sql()?;
        let s = self.current()?;
        self.bound(&s, c)?;
        if s.pending.is_some() {
            return Err(Error::DeliveryUnknown);
        }
        if frame.scope != c.scope
            || frame.generation != s.generation
            || frame.schema != VERSION
            || matches!(
                frame.operation,
                Operation::History { .. } | Operation::Inspect { .. } | Operation::Cancel { .. }
            )
        {
            return Err(Error::WrongBinding);
        }
        frame.bytes()?;
        frame.operation.validate()?;
        self.set_pending(Some(Pending {
            nonce: frame.nonce.clone(),
            digest: c.digest(frame)?,
        }))?;
        tx.commit().sql()
    }
    fn set_pending(&self, p: Option<Pending>) -> Result<()> {
        let [actor, viewer, chat] = self.keys();
        let value = p
            .map(|v| serde_json::to_string(&v).map_err(|_| Error::InvalidMessage))
            .transpose()?;
        self.db
            .conn()
            .execute(
                "UPDATE host_views SET pending=? WHERE actor=? AND viewer=? AND chat=?",
                params![value, actor, viewer, chat],
            )
            .sql()?;
        Ok(())
    }
    pub fn received(&self, c: &Channel, receipt: &HostReceipt) -> Result<()> {
        let tx = self.db.conn().unchecked_transaction().sql()?;
        let (s, p, _) = self.selection(None)?;
        self.bound(&s, c)?;
        let pending = p.ok_or(Error::StaleReply)?;
        if pending.nonce != receipt.request
            || pending.digest != receipt.digest
            || receipt.owner_generation != c.endpoint.owner.owner_generation
        {
            return Err(Error::WrongBinding);
        }
        if !receipt.stage.final_state() {
            return Err(Error::DeliveryUnknown);
        }
        self.set_pending(None)?;
        tx.commit().sql()
    }
    /// A replacement writer may report a terminal result for its predecessor.
    /// It cannot activate itself, change the account or replay that request.
    pub fn recover_receipt(&self, c: &Channel, receipt: &HostReceipt) -> Result<()> {
        let tx = self.db.conn().unchecked_transaction().sql()?;
        let (s, p, _) = self.selection(None)?;
        let pending = p.ok_or(Error::StaleReply)?;
        let Location::Linked {
            mut endpoint,
            profile,
            pin_revision,
            principal,
        } = s.location
        else {
            return Err(Error::WrongBinding);
        };
        if s.connected
            || c.peer.connection_generation <= s.generation
            || c.peer.installation != self.viewer
            || c.peer.actor != self.actor
            || c.peer.principal != principal
            || c.peer.profile != profile
            || c.peer.pin_revision != pin_revision
            || pending.nonce != receipt.request
            || pending.digest != receipt.digest
            || endpoint.owner.owner_generation != receipt.owner_generation
            || c.endpoint.owner.owner_generation <= receipt.owner_generation
        {
            return Err(Error::WrongBinding);
        }
        endpoint.owner.owner_generation = c.endpoint.owner.owner_generation;
        if endpoint != c.endpoint {
            return Err(Error::WrongBinding);
        }
        if !receipt.stage.final_state() {
            return Err(Error::DeliveryUnknown);
        }
        self.set_pending(None)?;
        tx.commit().sql()
    }
    /// The renderer is idempotent by (view version, sequence). It must
    /// durably accept the range before returning success. Lost acknowledgements
    /// for a committed range need no second render.
    pub fn consume(
        &self,
        c: &Channel,
        subscription: &RequestId,
        body: &[u8],
        privacy: &Privacy,
        render: impl FnOnce(&[Entry]) -> Result<()>,
    ) -> Result<Ack> {
        if body.len() > CHUNK {
            return Err(Error::TooLarge);
        }
        let _lease = self.db.budget().reserve(Kind::Stream, None, 256 << 10)?;
        let (s, _, last) = self.selection(None)?;
        self.bound(&s, c)?;
        let p: HostPage = decode(body)?;
        if p.schema != VERSION || p.scope != c.scope || &p.subscription != subscription {
            return Err(Error::WrongBinding);
        }
        clean(privacy, &p)?;
        let ack = p.ack(body);
        if p.through == s.after && last.as_ref() == Some(&ack.digest) {
            return Ok(ack);
        }
        if p.entries.is_empty()
            || p.entries.len() > 16
            || p.after != s.after
            || p.after.checked_add(p.entries.len() as u64) != Some(p.through)
            || p.entries.iter().enumerate().any(|(i, e)| {
                e.seq != p.after + i as u64 + 1
                    || e.generation == 0
                    || e.generation > c.endpoint.owner.owner_generation
                    || (e.update != Update::Completed && (e.prompt.is_some() || e.reply.is_some()))
            })
        {
            return Err(Error::CursorGap);
        }
        render(&p.entries)?;
        let [actor, viewer, chat] = self.keys();
        if self.db.conn().execute("UPDATE host_versions SET cursor=?1,last_page=?2 WHERE actor=?3 AND viewer=?4 AND chat=?5 AND version=?6
            AND cursor=?7 AND generation=?8 AND connected=1 AND version=(SELECT current FROM host_views WHERE actor=?3 AND viewer=?4 AND chat=?5)",
            params![p.through,ack.digest,actor,viewer,chat,s.version,s.after,s.generation]).sql()?!=1 {return Err(Error::RevisionConflict)}
        Ok(ack)
    }
}
