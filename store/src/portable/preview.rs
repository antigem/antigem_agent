use super::*;
use std::collections::{BTreeMap, BTreeSet};

const WIRE: usize = 65536;
const ITEMS: usize = 128;
const RANGES: usize = 256;

#[derive(Serialize)]
struct Excerpt {
    part: u8,
    class: Class,
    role: String,
    user_edited: bool,
    text: String,
}
#[derive(Serialize)]
struct Item {
    turn: u64,
    from: Runtime,
    parts: Vec<Excerpt>,
}
#[derive(Serialize)]
struct Packet<'a> {
    history: Vec<Item>,
    summary: Option<&'a str>,
    request: &'a str,
}
impl Limits {
    fn fixed(&self) -> Result<u64> {
        if self.window == 0 || self.response == 0 || self.margin == 0 {
            return Err(Error::Budget);
        }
        Ok([
            self.instructions,
            self.tools,
            self.attachments,
            self.overhead,
        ]
        .into_iter()
        .map(u64::from)
        .sum())
    }
    fn capacity(&self, base: u64) -> Result<usize> {
        let used = self.fixed()? + u64::from(self.response) + u64::from(self.margin) + base;
        let remaining = u64::from(self.window)
            .checked_sub(used)
            .ok_or(Error::Budget)?;
        Ok(remaining
            .min(u64::from(self.history))
            .min(WIRE as u64 - base) as usize)
    }
    fn cost(&self, bytes: usize) -> Result<Option<u64>> {
        let (Some(input), Some(output)) = (
            self.input_micros_per_million,
            self.output_micros_per_million,
        ) else {
            return Ok(None);
        };
        let total = (u128::from(input) * u128::from(self.fixed()? + bytes as u64)
            + u128::from(output) * u128::from(self.response))
        .div_ceil(1_000_000);
        Ok(Some(u64::try_from(total).map_err(|_| Error::Budget)?))
    }
}
fn omit(list: &mut Vec<Range>, first: u64, last: u64, why: Omission) -> Result<()> {
    if first > last {
        return Ok(());
    }
    if let Some(r) = list.last_mut() {
        if r.why == why && r.last + 1 == first {
            r.last = last;
            return Ok(());
        }
    }
    if list.len() >= RANGES {
        return Err(Error::Budget);
    }
    list.push(Range { first, last, why });
    Ok(())
}
struct Selection {
    remaining: usize,
    chosen: BTreeMap<u64, Item>,
    edits: BTreeMap<(u64, u8), String>,
    withheld: Vec<Withheld>,
    omissions: Vec<Range>,
}
impl Selection {
    fn add(&mut self, item: Item, priority: u8, smart: bool) -> Result<Option<Omission>> {
        let n = bounded_json(&item, WIRE).map_or(WIRE + 1, |v| v.len())
            + usize::from(!self.chosen.is_empty());
        if self.chosen.len() >= ITEMS || n > self.remaining {
            if smart && priority != 0 {
                return Ok(Some(Omission::Budget));
            }
            return Err(Error::Budget);
        }
        self.remaining -= n;
        self.chosen.insert(item.turn, item);
        Ok(None)
    }
}

impl Thread {
    fn extract(
        &self,
        seq: u64,
        turn: Turn,
        sel: &mut Selection,
        smart: bool,
        priority: u8,
    ) -> Result<Option<Omission>> {
        let store = || self.db.attach(&self.actor, &turn.source.local.session_id);
        let mut item = Item {
            turn: seq,
            from: turn.source.runtime,
            parts: vec![],
        };
        let mut hidden = vec![];
        let mut bytes = 0;
        for (i, part) in turn.parts.iter().enumerate() {
            let why = if part.class.priority() == 4 {
                Omission::Protected(part.class)
            } else {
                let position = part.position.ok_or(Error::Storage)?;
                match store()?.read_message(position, &self.privacy) {
                    Ok(m) if m.call.is_none() && !m.truncated => {
                        let edit = sel.edits.remove(&(seq, i as u8));
                        bytes += edit.as_ref().unwrap_or(&m.excerpt).len();
                        if bytes > WIRE {
                            return if smart && priority != 0 {
                                Ok(Some(Omission::Budget))
                            } else {
                                Err(Error::Budget)
                            };
                        }
                        item.parts.push(Excerpt {
                            part: i as u8,
                            class: part.class,
                            role: m.role,
                            user_edited: edit.is_some(),
                            text: edit.unwrap_or(m.excerpt),
                        });
                        continue;
                    }
                    Ok(_) | Err(Error::Denied | Error::Unavailable) => Omission::Revoked,
                    Err(e) => return Err(e),
                }
            };
            hidden.push(Withheld {
                turn: seq,
                part: i as u8,
                why,
            })
        }
        if item.parts.is_empty() {
            let reason = hidden.first().ok_or(Error::Storage)?.why;
            if hidden.iter().all(|h| h.why == reason) {
                return Ok(Some(reason));
            }
        }
        if sel.withheld.len() + hidden.len() > RANGES {
            return Err(Error::Budget);
        }
        sel.withheld.extend(hidden);
        if item.parts.is_empty() {
            return Ok(Some(Omission::Revoked));
        }
        sel.add(item, priority, smart)
    }

    /// One row at a time, in a fixed order. A bounded priority pass chooses
    /// Smart history. The second pass records omissions in chronological order.
    fn select(&self, plan: &Plan, after: u64, sel: &mut Selection) -> Result<()> {
        let target = plan.offer.target.session();
        let smart = matches!(plan.policy, Policy::Smart);
        let mut requested = match &plan.policy {
            Policy::Selected { turns } => {
                if turns.len() > ITEMS {
                    return Err(Error::TooLarge);
                }
                let ids = turns.iter().copied().collect::<BTreeSet<_>>();
                if ids.is_empty() || ids.len() != turns.len() {
                    return Err(Error::InvalidMessage);
                }
                Some(ids)
            }
            _ => None,
        };
        omit(&mut sel.omissions, 1, after, Omission::Boundary)?;
        let mut revoked = BTreeSet::new();
        if smart {
            let mut q = self
                .db
                .conn()
                .prepare_cached(
                    "SELECT seq,priority,body FROM portable_turns t
                WHERE thread=?1 AND seq>?2 AND session!=?3 AND priority<4
                AND NOT EXISTS(SELECT 1 FROM portable_seen s WHERE s.session=?3 AND s.seq=t.seq)
                AND NOT EXISTS(SELECT 1 FROM context_state c WHERE c.session=t.session AND c.cut>=t.eligible_through)
                ORDER BY priority,seq DESC",
                )
                .sql()?;
            let mut rows = q.query(params![self.key(), after, target]).sql()?;
            while let Some(row) = rows.next().sql()? {
                let priority = row.get(1).sql()?;
                if priority > 0 && (sel.remaining < 32 || sel.chosen.len() >= ITEMS) {
                    break;
                }
                let n = row.get(0).sql()?;
                let turn = decode(&row.get::<_, Vec<u8>>(2).sql()?)?;
                // Stop at the first non-mandatory overflow. Do not walk a
                // million bodies looking for a smaller, less useful excerpt.
                match self.extract(n, turn, sel, true, priority)? {
                    Some(Omission::Budget) => break,
                    Some(Omission::Revoked) => {
                        if revoked.len() >= RANGES {
                            return Err(Error::Budget);
                        }
                        revoked.insert(n);
                    }
                    _ => {}
                }
            }
            sel.withheld.retain(|h| sel.chosen.contains_key(&h.turn));
        }
        let mut q = self
            .db
            .conn()
            .prepare_cached(
                "SELECT t.seq,priority,t.session=?3 OR EXISTS(
             SELECT 1 FROM portable_seen s WHERE s.session=?3 AND s.seq=t.seq),
             t.eligible_through<=coalesce(c.cut,0)
             FROM portable_turns t LEFT JOIN context_state c ON c.session=t.session
             WHERE t.thread=?1 AND t.seq>?2 ORDER BY t.seq",
            )
            .sql()?;
        let mut body = self
            .db
            .conn()
            .prepare_cached("SELECT body FROM portable_turns WHERE thread=? AND seq=?")
            .sql()?;
        let mut rows = q.query(params![self.key(), after, target]).sql()?;
        while let Some(row) = rows.next().sql()? {
            let seq: u64 = row.get(0).sql()?;
            let priority: u8 = row.get(1).sql()?;
            let present: bool = row.get(2).sql()?;
            let reason = if present {
                Some(Omission::Present)
            } else if sel.chosen.contains_key(&seq) {
                None
            } else if matches!(plan.policy, Policy::Summary { .. }) {
                Some(Omission::SummaryOnly)
            } else if requested.as_mut().is_some_and(|ids| !ids.remove(&seq)) {
                Some(Omission::Unselected)
            } else if smart && priority < 4 {
                // Unchosen, eligible turns are the lower-priority tail.
                // A revoked range still needs its own explanation.
                Some(if revoked.contains(&seq) || row.get(3).sql()? {
                    Omission::Revoked
                } else {
                    Omission::Budget
                })
            } else {
                let raw: Vec<u8> = body
                    .query_row(params![self.key(), seq], |r| r.get(0))
                    .sql()?;
                self.extract(seq, decode(&raw)?, sel, smart, priority)?
            };
            if let Some(reason) = reason {
                omit(&mut sel.omissions, seq, seq, reason)?
            }
        }
        if requested.is_some_and(|ids| !ids.is_empty()) {
            return Err(Error::CursorGap);
        }
        Ok(())
    }

    pub(super) fn build(&self, s: &ThreadStatus, plan: &Plan) -> Result<Preview> {
        if s.frozen {
            return Err(Error::Denied);
        }
        if s.revision != plan.revision {
            return Err(Error::RevisionConflict);
        }
        let offer = &plan.offer;
        let target = &offer.target;
        let _lease =
            self.db
                .budget()
                .reserve(Kind::Request, Some(&target.local.session_id), 2 * MIB)?;
        if plan.request.trim().is_empty() || plan.request.len() > WIRE || plan.after > s.tip {
            return Err(Error::InvalidMessage);
        }
        if plan.edits.len() > ITEMS
            || (!plan.edits.is_empty() && !matches!(plan.policy, Policy::Selected { .. }))
        {
            return Err(Error::Denied);
        }
        bounded_json(plan, 128 << 10)?;
        validate(&self.privacy, plan)?;
        let source = self.session(&s.current.native)?;
        let dest = self.session(target)?;
        let saved = match self.route(&target.local.session_id) {
            Ok(v) if !v.provisional => Some(v),
            Ok(v) if v.native == *target && s.pending.as_ref() == Some(&plan.nonce) => None,
            Ok(_) => return Err(Error::WrongBinding),
            Err(Error::Unavailable) => None,
            Err(e) => return Err(e),
        };
        let transition = choose(&s.current, saved.as_ref(), offer)?;
        let here = source.summary()?;
        let there = dest.summary()?;
        if transition == Transition::NewSession
            && (there.cursor != 0 || there.queued != 0 || dest.message_count()? != 0)
        {
            return Err(Error::WrongBinding);
        }
        if transition == Transition::ChangeModel && there.queued != 0 {
            return Err(Error::Busy);
        }
        let mut after = plan.after.max(saved.map_or(0, |v| v.boundary));
        let mut packet = Packet {
            history: vec![],
            summary: None,
            request: &plan.request,
        };
        let base = bounded_json(&packet, WIRE)?.len();
        let mut remaining = offer.limits.capacity(base as u64)?;
        let mode = match &plan.policy {
            Policy::Fresh => {
                if transition != Transition::NewSession {
                    return Err(Error::Unsupported);
                }
                after = s.tip;
                "fresh"
            }
            Policy::Summary { note } => {
                if note.trim().is_empty() || note.len() > 16384 {
                    return Err(Error::InvalidMessage);
                }
                packet.summary = Some(note);
                remaining = remaining
                    .checked_sub(bounded_json(&packet, WIRE)?.len().saturating_sub(base))
                    .ok_or(Error::Budget)?;
                "summary"
            }
            Policy::Selected { .. } => "selected",
            Policy::Full => "full",
            Policy::Smart => "smart",
        };
        let mut selected = Selection {
            remaining,
            chosen: BTreeMap::new(),
            edits: BTreeMap::new(),
            withheld: vec![],
            omissions: vec![],
        };
        for edit in &plan.edits {
            if edit.text.trim().is_empty()
                || selected
                    .edits
                    .insert((edit.turn, edit.part), edit.text.clone())
                    .is_some()
            {
                return Err(Error::InvalidMessage);
            }
        }
        self.select(plan, after, &mut selected)?;
        if !selected.edits.is_empty() {
            return Err(Error::Denied);
        }
        let included = selected.chosen.keys().copied().collect();
        packet.history = selected.chosen.into_values().collect();
        let bytes = bounded_json(&packet, WIRE)?;
        let manifest = Manifest {
            thread: self.id.clone(),
            nonce: plan.nonce.clone(),
            revision: s.revision,
            source: s.current.native.clone(),
            target: target.clone(),
            transition,
            policy: mode.into(),
            included,
            edited: plan.edits.iter().map(|e| (e.turn, e.part)).collect(),
            omitted: selected.omissions,
            withheld: selected.withheld,
            boundary: after,
            through: s.tip,
            estimated_input: offer.limits.fixed()? + bytes.len() as u64,
            reserved_output: offer.limits.response,
            estimated_micros: offer.limits.cost(bytes.len())?,
            payload_sha256: format!("{:x}", Sha256::digest(&bytes)),
            profile_revision: offer.profile_revision,
            tools_revision: offer.tools_revision,
        };
        // Pin the exact plan and both owner snapshots. Any intervening
        // turn, access change or disclosure edit requires another preview.
        let stamp = hash(&(
            hash(plan)?,
            &manifest,
            here,
            there,
            source.message_count()?,
            dest.message_count()?,
            source.memory_epoch()?,
            source.context_policy()?.0,
            dest.context_policy()?.0,
        ))?;
        let text = String::from_utf8(bytes).map_err(|_| Error::Storage)?;
        self.privacy.require_clean(&text)?;
        Ok(Preview {
            manifest,
            text,
            stamp,
            _lease,
        })
    }
}
