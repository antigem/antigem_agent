use super::*;
use antigem_engine::SessionStore;
use std::{collections::VecDeque, io::Write, time::Instant};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Direction {
    Before,
    After,
}
#[derive(Debug, Serialize)]
pub struct Message {
    pub position: u64,
    pub role: String,
    pub preview: String,
    pub bytes: u64,
    pub artifact: Option<ArtifactId>,
    pub first_seq: Option<u64>,
    pub last_seq: Option<u64>,
    pub truncated: bool,
}
#[derive(Debug, Serialize)]
pub struct Window {
    pub messages: Vec<Message>,
    pub more: bool,
    pub encoded_bytes: u64,
    #[serde(skip)]
    _lease: Lease,
}
impl Window {
    pub fn cursor(&self, direction: Direction) -> Option<u64> {
        match direction {
            Direction::Before => self.messages.first(),
            Direction::After => self.messages.last(),
        }
        .map(|v| v.position)
    }
}
fn prefix(text: &str, n: usize) -> &str {
    let mut end = n.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1
    }
    &text[..end]
}
impl SqlStore {
    pub(crate) fn record_message(&self, tx: &Connection, e: &Event) -> Result<()> {
        let (role, body) = match &e.data {
            Data::TurnAccepted { text } => ("user", text),
            Data::TextDelta { text } => ("assistant", text),
            Data::ToolResultReady { content, .. } => ("tool", content),
            Data::ApprovalPending { preview, .. } => ("diff", preview),
            Data::QuestionPending { question, .. } => ("question", question),
            Data::Answered { text } => ("answer", text),
            _ => return Ok(()),
        };
        let max = self.budget().policy().history.preview_kib as usize * 1024;
        if role == "assistant" {
            let last=tx.query_row("SELECT position,role,preview,bytes FROM messages WHERE session=? ORDER BY position DESC LIMIT 1",[self.id()],|r|Ok((r.get::<_,u64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,u64>(3)?))).optional().sql()?;
            if let Some((id, prev, mut text, bytes)) = last {
                if prev == "assistant" {
                    if bytes == text.len() as u64 {
                        text.push_str(prefix(body, max.saturating_sub(text.len())))
                    }
                    tx.execute("UPDATE messages SET preview=?,bytes=bytes+?,last_seq=? WHERE session=? AND position=?",params![text,body.len(),e.seq,self.id(),id]).sql()?;
                    return Ok(());
                }
            }
        }
        self.insert_message(
            tx,
            role,
            prefix(body, max),
            body.len() as u64,
            None,
            Some(e.seq),
        )
    }
    pub(crate) fn insert_message(
        &self,
        c: &Connection,
        role: &str,
        text: &str,
        bytes: u64,
        artifact: Option<&ArtifactId>,
        seq: Option<u64>,
    ) -> Result<()> {
        c.prepare_cached("INSERT INTO messages VALUES(?1,coalesce((SELECT max(position) FROM messages WHERE session=?1),0)+1,?2,?3,?4,?5,?6,?6)").sql()?.execute(params![self.id(),role,text,bytes,artifact.map(ArtifactId::as_str),seq]).sql()?;
        Ok(())
    }
    /// Ingest already authorized, screened historical records. These remain
    /// history and never enqueue a user action or execute a captured tool.
    pub fn import(&self, items: &[(&str, &str)]) -> Result<()> {
        if items.is_empty() || items.len() > 256 {
            return Err(Error::TooLarge);
        }
        let budget = self.budget();
        let max = budget.policy().history.preview_kib as usize * 1024;
        let _lease = budget.reserve(Kind::Stream, Some(&self.binding.session_id), 512 << 10)?;
        let tx = self.db.conn().unchecked_transaction().sql()?;
        if self.summary()?.phase != Phase::Idle {
            return Err(Error::Busy);
        }
        let mut position: u64 = tx
            .query_row(
                "SELECT coalesce(max(position),0) FROM messages WHERE session=?",
                [self.id()],
                |r| r.get(0),
            )
            .sql()?;
        let mut bytes = 0;
        let mut stmt = tx
            .prepare_cached(
                "INSERT INTO messages(session,position,role,preview,bytes) VALUES(?,?,?,?,?)",
            )
            .sql()?;
        for &(role, text) in items {
            if !matches!(role, "user" | "assistant" | "tool" | "note") {
                return Err(Error::InvalidMessage);
            }
            if text.len() > max {
                return Err(Error::TooLarge);
            }
            bytes += text.len();
            if bytes > MAX_MESSAGE {
                return Err(Error::TooLarge);
            }
            position += 1;
            stmt.execute(params![self.id(), position, role, text, text.len()])
                .sql()?;
        }
        drop(stmt);
        tx.commit().sql()
    }
    pub fn message_count(&self) -> Result<u64> {
        self.summary()?;
        self.db
            .conn()
            .query_row(
                "SELECT coalesce(max(position),0) FROM messages WHERE session=?",
                [self.id()],
                |r| r.get(0),
            )
            .sql()
    }
    pub fn window(
        &self,
        direction: Direction,
        cursor: Option<u64>,
        desired: u16,
    ) -> Result<Window> {
        self.summary()?;
        let pool = self.budget();
        pool.sample();
        let policy = pool.policy().history;
        let limit = (desired as u64)
            .min(policy.visible_messages)
            .min(policy.page_events);
        if limit == 0 {
            return Err(Error::InvalidMessage);
        }
        let bytes = policy.page_kib * 1024;
        let _lease = pool.reserve(
            Kind::Window,
            Some(&self.binding.session_id),
            bytes * 2 + limit * 256,
        )?;
        let sql = match direction {
            Direction::Before => {
                "SELECT position,role,length(CAST(preview AS BLOB)),bytes,artifact,first_seq,last_seq FROM messages WHERE session=? AND position<? ORDER BY position DESC LIMIT ?"
            }
            Direction::After => {
                "SELECT position,role,length(CAST(preview AS BLOB)),bytes,artifact,first_seq,last_seq FROM messages WHERE session=? AND position>? ORDER BY position LIMIT ?"
            }
        };
        let pos = cursor.unwrap_or(if direction == Direction::Before {
            i64::MAX as u64
        } else {
            0
        });
        let mut q = self.db.conn().prepare_cached(sql).sql()?;
        let mut rows = q.query(params![self.id(), pos, limit + 1]).sql()?;
        let mut window = Window {
            messages: Vec::new(),
            more: false,
            encoded_bytes: 128,
            _lease,
        };
        let mut body = self
            .db
            .conn()
            .prepare_cached("SELECT preview FROM messages WHERE session=? AND position=?")
            .sql()?;
        while let Some(row) = rows.next().sql()? {
            let size: u64 = row.get(2).sql()?;
            if window.messages.len() >= limit as usize
                || (window.encoded_bytes + size + 256 > bytes && !window.messages.is_empty())
            {
                window.more = true;
                break;
            }
            let position = row.get(0).sql()?;
            let text: String = if size + 512 > bytes {
                String::new()
            } else {
                body.query_row(params![self.id(), position], |r| r.get(0))
                    .sql()?
            };
            let original = row.get(3).sql()?;
            let mut item = Message {
                position,
                role: row.get(1).sql()?,
                preview: prefix(&text, policy.preview_kib as usize * 1024).into(),
                bytes: original,
                artifact: row
                    .get::<_, Option<String>>(4)
                    .sql()?
                    .map(ArtifactId::new)
                    .transpose()?,
                first_seq: row.get(5).sql()?,
                last_seq: row.get(6).sql()?,
                truncated: false,
            };
            item.truncated = (item.preview.len() as u64) < original;
            let mut n = bounded_json(&item, bytes as usize)
                .ok()
                .map_or(bytes, |v| v.len() as u64 + 1);
            if window.encoded_bytes + n > bytes {
                if !window.messages.is_empty() {
                    window.more = true;
                    break;
                }
                item.preview = String::new();
                item.truncated = true;
                n = encode(&item)?.len() as u64 + 1;
            }
            window.encoded_bytes += n;
            window.messages.push(item);
        }
        if direction == Direction::Before {
            window.messages.reverse()
        }
        Ok(window)
    }
    pub fn export(&self, mut writer: impl Write) -> Result<()> {
        let summary = self.summary()?;
        let _lease = self.budget().reserve(
            Kind::Stream,
            Some(&self.binding.session_id),
            MAX_MESSAGE as u64 * 3,
        )?;
        serde_json::to_writer(&mut writer, &summary).map_err(|_| Error::Storage)?;
        writeln!(writer).map_err(|_| Error::Storage)?;
        let mut cursor = 0;
        while cursor < summary.cursor {
            let page = self.page(PageRequest {
                owner_generation: self.binding.owner_generation,
                after: cursor,
                limit: MAX_PAGE,
            })?;
            for e in page.events {
                if e.seq > summary.cursor {
                    break;
                }
                let event = if matches!(e.data, Data::DetailAvailable { .. }) {
                    self.event(e.seq)?
                } else {
                    e
                };
                serde_json::to_writer(&mut writer, &event).map_err(|_| Error::Storage)?;
                writeln!(writer).map_err(|_| Error::Storage)?;
            }
            cursor = page.cursor;
        }
        let mut stmt=self.db.conn().prepare("SELECT position,role,preview,bytes,artifact FROM messages WHERE session=? AND first_seq IS NULL ORDER BY position").sql()?;
        let mut rows = stmt.query([self.id()]).sql()?;
        while let Some(row) = rows.next().sql()? {
            let item = Message {
                position: row.get(0).sql()?,
                role: row.get(1).sql()?,
                preview: row.get(2).sql()?,
                bytes: row.get(3).sql()?,
                artifact: row
                    .get::<_, Option<String>>(4)
                    .sql()?
                    .map(ArtifactId::new)
                    .transpose()?,
                first_seq: None,
                last_seq: None,
                truncated: row.get::<_, Option<String>>(4).sql()?.is_some(),
            };
            serde_json::to_writer(&mut writer, &item).map_err(|_| Error::Storage)?;
            writeln!(writer).map_err(|_| Error::Storage)?;
        }
        Ok(())
    }
}

/// One visible window plus revocable history caches. Leases stay with retained pages.
#[derive(Default)]
pub struct Viewer {
    active: Option<(SessionId, Window)>,
    warm: VecDeque<(SessionId, Window, Instant, Lease)>,
    prefetched: Vec<Window>,
}
impl Viewer {
    pub fn open(&mut self, store: &SqlStore) -> Result<&Window> {
        let pool = store.budget();
        let p = pool.policy();
        self.trim(&pool);
        self.prefetched.clear();
        if let Some((id, old)) = self.active.take() {
            if id != store.binding.session_id
                && !pool.stats().pressure
                && p.history.inactive_chats > 0
            {
                if let Ok(lease) = pool.reserve(Kind::Inactive, None, old.encoded_bytes + 4096) {
                    self.warm.retain(|(i, ..)| *i != id);
                    self.warm.push_front((id, old, Instant::now(), lease));
                    self.warm.truncate(p.history.inactive_chats as usize);
                }
            }
        }
        let direction = Direction::Before;
        let page = store.window(direction, None, p.history.visible_messages as u16)?;
        let mut next = page.cursor(direction);
        self.active = Some((store.binding.session_id.clone(), page));
        for _ in 0..p.history.prefetch_pages {
            if next.is_none() || pool.stats().pressure {
                break;
            }
            let Ok(next_page) = store.window(direction, next, p.history.page_events as u16) else {
                break;
            };
            next = next_page.cursor(direction);
            if next.is_some() {
                self.prefetched.push(next_page);
            }
        }
        self.trim(&pool);
        Ok(&self.active.as_ref().unwrap().1)
    }
    pub fn trim(&mut self, pool: &Budget) {
        let p = pool.policy();
        let pressure = pool.stats().pressure;
        if pressure {
            self.prefetched.clear();
        }
        self.warm.retain(|(_, _, when, _)| {
            let keep = !pressure && when.elapsed() < Duration::from_secs(p.inactive_timeout_s);
            if !keep {
                pool.evicted()
            }
            keep
        });
    }
    pub fn windows(&self) -> usize {
        self.warm.len() + self.prefetched.len() + usize::from(self.active.is_some())
    }
}
