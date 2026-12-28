//! A read model for disclosure. It never reconstructs a turn from a draft,
//! assumes an approval, or feeds old tool messages into a provider chain.
use super::*;
use crate::knowledge::{MemoryPolicy, Recall};
use antigem_engine::{Request, SessionStore};
use antigem_providers::{plan::*, privacy::Privacy, wire::Continuation};

pub(crate) fn index_existing(tx: &Connection) -> Result<()> {
    // One legacy envelope at a time during the v4 upgrade. Imported records
    // have no event stream and need no indexing pass.
    let mut q = tx
        .prepare("SELECT session,body FROM events ORDER BY session,seq")
        .sql()?;
    let mut rows = q.query([]).sql()?;
    while let Some(row) = rows.next().sql()? {
        let session: String = row.get(0).sql()?;
        let event: Event = decode(&row.get::<_, Vec<u8>>(1).sql()?)?;
        index_event(tx, &session, &event)?;
    }
    Ok(())
}
pub(crate) fn index_event(tx: &Connection, id: &str, e: &Event) -> Result<()> {
    let run = e.run_id.as_str();
    let call = || e.call_id.as_ref().map(CallId::as_str).ok_or(Error::Storage);
    match &e.data {
        Data::TurnAccepted { .. } => {
            tx.execute(
                "INSERT INTO context_turns(session,run,first_seq) VALUES(?,?,?)",
                params![id, run, e.seq],
            )
            .sql()?;
        }
        Data::CallProposed { name } => {
            tx.execute(
                "INSERT INTO context_calls(session,run,call_id,name,proposal) VALUES(?,?,?,?,?)",
                params![id, run, call()?, name, e.seq],
            )
            .sql()?;
        }
        Data::PolicyChecked { changed: true, .. } => {
            tx.execute(
                "UPDATE context_calls SET rewritten=1 WHERE session=? AND run=? AND call_id=?",
                params![id, run, call()?],
            )
            .sql()?;
        }
        Data::DecisionRecorded { allow, .. } => {
            tx.execute(
                "UPDATE context_calls SET decision=? WHERE session=? AND run=? AND call_id=?",
                params![allow, id, run, call()?],
            )
            .sql()?;
        }
        Data::ToolResultReady { status, .. } => {
            tx.execute("UPDATE context_calls SET result=?,status=? WHERE session=? AND run=? AND call_id=?",params![e.seq,format!("{status:?}"),id,run,call()?]).sql()?;
        }
        data if data.terminal() => {
            let completed = matches!(data, Data::Completed {}).then_some(e.time);
            tx.execute(
                "UPDATE context_turns SET last_seq=?,completed_ms=? WHERE session=? AND run=?",
                params![e.seq, completed, id, run],
            )
            .sql()?;
            tx.execute("UPDATE context_state SET cut=coalesce((SELECT max(position) FROM messages WHERE session=?),0),dirty_run=NULL WHERE session=? AND dirty_run=?",params![id,id,run]).sql()?;
        }
        _ => {}
    }
    Ok(())
}

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SummaryMode {
    Off,
    #[default]
    Manual,
    Threshold,
    Rolling,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ContextPolicy {
    pub history_tokens: u32,
    pub history_rows: u16,
    pub margin_tokens: u32,
    pub summary: SummaryMode,
    pub summary_tokens: u32,
    pub threshold_rows: u16,
    pub roll_every: u16,
    pub history_tools: bool,
    pub memory: MemoryPolicy,
    pub side: bool,
    pub side_ttl_s: u32,
    pub side_max_bytes: u32,
    pub task: Option<String>,
}
impl Default for ContextPolicy {
    fn default() -> Self {
        Self {
            history_tokens: 8192,
            history_rows: 32,
            margin_tokens: 256,
            summary: SummaryMode::Manual,
            summary_tokens: 1024,
            threshold_rows: 128,
            roll_every: 32,
            history_tools: false,
            memory: MemoryPolicy::default(),
            side: true,
            side_ttl_s: 300,
            side_max_bytes: 32768,
            task: None,
        }
    }
}
impl ContextPolicy {
    pub fn validate(&self, privacy: &Privacy) -> Result<()> {
        if self.history_tokens > 262144
            || self.history_rows > 512
            || self.margin_tokens > 65536
            || self.summary_tokens > 16384
            || (self.summary_tokens == 0 && self.summary != SummaryMode::Off)
            || self.threshold_rows == 0
            || self.roll_every == 0
            || !(1..=3600).contains(&self.side_ttl_s)
            || !(256..=131072).contains(&self.side_max_bytes)
        {
            return Err(Error::InvalidMessage);
        }
        if let Some(task) = &self.task {
            if task.trim().is_empty() || task.len() > 8192 {
                return Err(Error::InvalidMessage);
            }
            privacy.require_clean(task)?;
        }
        self.memory.validate(privacy)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Digest {
    pub first: u64,
    pub through: u64,
    pub references: Vec<u64>,
    pub text: String,
    pub model: Option<String>,
    pub omitted: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Main,
    Side,
    Recall,
    Extract,
}
#[derive(Debug, Serialize)]
pub struct Record {
    pub position: u64,
    pub role: String,
    pub excerpt: String,
    pub truncated: bool,
    pub call: Option<CallRecord>,
    pub completed_ms: Option<u64>,
}
#[derive(Debug, Serialize)]
pub struct CallRecord {
    pub name: String,
    pub id: String,
    pub status: String,
    pub target: Option<String>,
    pub allowed: Option<bool>,
}
impl Record {
    fn line(&self, limit: usize) -> String {
        let label = match &self.call {
            Some(c) => format!("tool {} {} {:?} -> {}", c.name, c.id, c.target, c.status),
            None => self.role.clone(),
        };
        let portion = prefix(&self.excerpt, limit);
        let suffix = if self.truncated || portion.len() != self.excerpt.len() {
            format!(" … [message {}]", self.position)
        } else {
            String::new()
        };
        format!("{label}: {portion}{suffix}")
    }
}
pub(crate) fn prefix(s: &str, max: usize) -> &str {
    let mut n = max.min(s.len());
    while !s.is_char_boundary(n) {
        n -= 1
    }
    &s[..n]
}
#[derive(Debug, Serialize)]
pub struct Matches {
    pub items: Vec<Record>,
    pub before: Option<u64>,
    pub more: bool,
    #[serde(skip)]
    _lease: Lease,
}
#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub enum Lookup {
    Search,
    Decisions,
    ChangedFiles,
}
#[derive(Debug, Serialize)]
pub struct Snapshot {
    pub session: SessionId,
    pub cursor: u64,
    pub through: u64,
    pub policy_revision: u64,
    pub epoch: u64,
    pub selected: Vec<u64>,
    pub omitted: usize,
    pub earlier: bool,
    pub text: String,
    #[serde(skip)]
    _lease: Lease,
}
impl SqlStore {
    pub(crate) fn record_targets(
        &self,
        tx: &Connection,
        run: &RunId,
        request: &Request,
    ) -> Result<()> {
        for pair in &request.pairs {
            if pair.status != Status::Success
                || !matches!(pair.call.name.as_str(), "apply_patch" | "read_file")
            {
                continue;
            }
            if let Some(path) = pair
                .call
                .arguments
                .get("path")
                .and_then(|v| v.as_str())
                .filter(|v| v.len() <= 1024)
            {
                tx.execute("UPDATE context_calls SET target=? WHERE session=? AND run=? AND call_id=? AND target IS NULL AND rewritten=0",params![path,self.id(),run.as_str(),pair.call.id.as_str()]).sql()?;
            }
        }
        Ok(())
    }
    pub fn context_policy(&self) -> Result<(u64, ContextPolicy)> {
        self.summary()?;
        let saved: Option<(u64, Option<Vec<u8>>)> = self
            .db
            .conn()
            .query_row(
                "SELECT revision,policy FROM context_state WHERE session=?",
                [self.id()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .sql()?;
        let (version, raw) = saved.unwrap_or_default();
        let mut policy = raw
            .map(|raw| decode::<ContextPolicy>(&raw))
            .transpose()?
            .unwrap_or_default();
        policy.validate(&Privacy::default())?;
        if self.memory_disabled()? {
            policy.memory.mode = crate::knowledge::Mode::Off;
            policy.memory.extract = false;
        }
        Ok((version, policy))
    }
    pub fn configure_context(
        &self,
        expected: u64,
        policy: &ContextPolicy,
        privacy: &Privacy,
    ) -> Result<u64> {
        policy.validate(privacy)?;
        let tx = self.db.conn().unchecked_transaction().sql()?;
        let (current, old) = self.context_policy()?;
        if current != expected {
            return Err(Error::RevisionConflict);
        }
        if self.memory_disabled()? && policy.memory.enabled() {
            return Err(Error::Denied);
        }
        let next = current.checked_add(1).ok_or(Error::Budget)?;
        let cursor =
            if old.memory.extract && policy.memory.extract && old.memory.role == policy.memory.role
            {
                0
            } else {
                self.message_count()?
            };
        tx.execute("INSERT INTO context_state(session,revision,policy,extracted) VALUES(?,?,?,?) ON CONFLICT(session) DO UPDATE SET revision=excluded.revision,policy=excluded.policy,extracted=max(context_state.extracted,excluded.extracted),claim=NULL,lease_until=NULL",params![self.id(),next,encode(policy)?,cursor]).sql()?;
        tx.execute("DELETE FROM summaries WHERE session=?", [self.id()])
            .sql()?;
        if old.memory.enabled() && !policy.memory.enabled()
            || old.memory.automatic_read() && !policy.memory.automatic_read()
            || old.memory.categories != policy.memory.categories
            || old.memory.role != policy.memory.role
            || old.memory.scopes != policy.memory.scopes
            || old.memory.destinations != policy.memory.destinations
        {
            self.cut_history(&tx)?;
        }
        self.bump_epoch(&tx)?;
        tx.commit().sql()?;
        Ok(next)
    }
    pub fn revoke_history(&self) -> Result<()> {
        let tx = self.db.conn().unchecked_transaction().sql()?;
        self.summary()?;
        self.cut_history(&tx)?;
        self.bump_epoch(&tx)?;
        tx.commit().sql()
    }
    pub(crate) fn cut_history(&self, tx: &Connection) -> Result<()> {
        tx.execute("INSERT INTO context_state(session,cut,dirty_run) SELECT id,coalesce((SELECT max(position) FROM messages WHERE session=id),0),run FROM sessions WHERE id=? ON CONFLICT(session) DO UPDATE SET cut=excluded.cut,dirty_run=excluded.dirty_run,claim=NULL", [self.id()]).sql()?;
        tx.execute("DELETE FROM summaries WHERE session=?", [self.id()])
            .sql()?;
        Ok(())
    }
    pub(crate) fn cut(&self) -> Result<u64> {
        Ok(self
            .db
            .conn()
            .query_row(
                "SELECT cut FROM context_state WHERE session=?",
                [self.id()],
                |r| r.get(0),
            )
            .optional()
            .sql()?
            .unwrap_or(0))
    }
    pub fn guard_context(&self, revision: u64, epoch: u64) -> Result<()> {
        if revision != self.context_policy()?.0 || epoch != self.memory_epoch()? {
            return Err(Error::RevisionConflict);
        }
        Ok(())
    }
    pub fn check_chain(&self) -> Result<()> {
        self.summary()?;
        let dirty:bool=self.db.conn().query_row("SELECT EXISTS(SELECT 1 FROM context_state c JOIN sessions s ON s.id=c.session WHERE s.id=? AND s.run=c.dirty_run)",[self.id()],|r|r.get(0)).sql()?;
        if dirty {
            return Err(Error::RevisionConflict);
        }
        Ok(())
    }
    pub(crate) fn eligible(
        &self,
        m: &Message,
        purpose: Purpose,
        privacy: &Privacy,
    ) -> Result<Option<Record>> {
        if m.artifact.is_some()
            || m.preview.is_empty()
            || !matches!(m.role.as_str(), "user" | "assistant" | "tool" | "note")
            || privacy.require_clean(&m.preview).is_err()
        {
            return Ok(None);
        }
        let mut result = Record {
            position: m.position,
            role: m.role.clone(),
            excerpt: m.preview.clone(),
            truncated: m.truncated,
            call: None,
            completed_ms: None,
        };
        let Some(first) = m.first_seq else {
            return Ok((m.role != "tool" && purpose != Purpose::Extract).then_some(result));
        };
        let mut q=self.db.conn().prepare_cached("SELECT run,last_seq,completed_ms FROM context_turns WHERE session=? AND first_seq<=? ORDER BY first_seq DESC LIMIT 1").sql()?;
        let Some((run, end, completed)): Option<(String, Option<u64>, Option<u64>)> = q
            .query_row(params![self.id(), first], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()
            .sql()?
        else {
            return Ok(None);
        };
        if end.is_some_and(|v| v < first) {
            return Ok(None);
        }
        result.completed_ms = completed;
        if completed.is_none()
            && (purpose != Purpose::Side
                || m.role == "assistant"
                || self.summary()?.active_run.as_ref().map(RunId::as_str) != Some(&run))
        {
            return Ok(None);
        }
        if purpose == Purpose::Extract && (m.role != "user" || m.truncated) {
            return Ok(None);
        }
        if m.role == "tool" {
            let mut q=self.db.conn().prepare_cached("SELECT name,call_id,status,target,decision FROM context_calls WHERE session=? AND result=? AND run=? AND proposal<result").sql()?;
            let Some(c) = q
                .query_row(params![self.id(), first, run], |r| {
                    Ok(CallRecord {
                        name: r.get(0)?,
                        id: r.get(1)?,
                        status: r.get(2)?,
                        target: r.get(3)?,
                        allowed: r.get(4)?,
                    })
                })
                .optional()
                .sql()?
            else {
                return Ok(None);
            };
            // Tool content has separate authority. Recall tools, proposed patches,
            // jobs, external data and old model state never become implicit history.
            if !matches!(
                c.name.as_str(),
                "read_file" | "apply_patch" | "ask_user" | "search" | "list_files"
            ) || !(matches!(c.status.as_str(), "Success" | "Failed")
                || (purpose == Purpose::Recall
                    && c.status == "Blocked"
                    && c.allowed == Some(false)))
                || (purpose == Purpose::Side && c.status != "Success")
                || c.target
                    .as_ref()
                    .is_some_and(|v| privacy.require_clean(v).is_err())
            {
                return Ok(None);
            }
            result.call = Some(c);
        }
        Ok(Some(result))
    }
    pub fn read_message(&self, position: u64, privacy: &Privacy) -> Result<Record> {
        if position == 0 || position <= self.cut()? {
            return Err(Error::Denied);
        }
        let page = self.window(Direction::After, Some(position - 1), 1)?;
        let m = page
            .messages
            .first()
            .filter(|m| m.position == position)
            .ok_or(Error::Unavailable)?;
        self.eligible(m, Purpose::Recall, privacy)?
            .ok_or(Error::Denied)
    }
    pub fn search_history(
        &self,
        op: Lookup,
        query: &str,
        before: Option<u64>,
        privacy: &Privacy,
    ) -> Result<Matches> {
        if query.len() > 512 {
            return Err(Error::TooLarge);
        }
        let needle = query.to_lowercase();
        let limits = self.budget().policy().context;
        let page = self.window(Direction::Before, before, limits.lookup_rows as u16)?;
        let _lease = self.budget().reserve(
            Kind::Cache,
            Some(&self.binding.session_id),
            page.encoded_bytes * 2 + 16384,
        )?;
        let mut hits = Matches {
            items: vec![],
            before: None,
            more: page.more,
            _lease,
        };
        let cut = self.cut()?;
        for m in page.messages.iter().rev() {
            if m.position <= cut {
                hits.more = false;
                break;
            }
            if hits.items.len() as u64 >= limits.search_results {
                hits.more = true;
                break;
            }
            hits.before = Some(m.position);
            if let Some(r) = self.eligible(m, Purpose::Recall, privacy)? {
                let accept = match op {
                    Lookup::Search => true,
                    Lookup::Decisions => r
                        .call
                        .as_ref()
                        .is_some_and(|c| c.name == "ask_user" || c.allowed.is_some()),
                    Lookup::ChangedFiles => r
                        .call
                        .as_ref()
                        .is_some_and(|c| c.name == "apply_patch" && c.status == "Success"),
                };
                if accept && (needle.is_empty() || r.line(32768).to_lowercase().contains(&needle)) {
                    hits.items.push(r)
                }
            }
        }
        Ok(hits)
    }

    pub(crate) fn current_prompt(&self) -> Result<Option<u64>> {
        let Some(run) = self.summary()?.active_run else {
            return Ok(None);
        };
        self.db.conn().query_row("SELECT m.position FROM context_turns t JOIN messages m ON m.session=t.session AND t.first_seq=m.first_seq WHERE t.session=? AND t.run=?",params![self.id(),run.as_str()],|r|r.get(0)).optional().sql()
    }

    /// History is opt-in, independent of the number of visible UI rows.
    /// Main requests already carry the current user message and complete pairs.
    pub fn snapshot(
        &self,
        purpose: Purpose,
        history: bool,
        tokens: u32,
        privacy: &Privacy,
    ) -> Result<Snapshot> {
        let tx = self.db.conn().unchecked_transaction().sql()?;
        self.check_chain()?;
        let summary = self.summary()?;
        let (revision, p) = self.context_policy()?;
        if !matches!(purpose, Purpose::Main | Purpose::Side)
            || (purpose == Purpose::Side && !p.side)
        {
            return Err(Error::Denied);
        }
        let active = self.current_prompt()?;
        let top = self.message_count()?;
        let through = if purpose == Purpose::Main {
            active.map(|n| n - 1).unwrap_or(top)
        } else {
            top
        };
        let initial_cut = self.cut()?;
        let cut = if history {
            initial_cut
        } else {
            initial_cut.max(active.map_or(top, |v| v - 1))
        };
        let max = p.history_tokens.min(tokens) as usize * 3;
        let _lease = self.budget().reserve(
            Kind::Cache,
            Some(&self.binding.session_id),
            max as u64 * 4 + 196608,
        )?;
        let mut snap = Snapshot {
            session: self.binding.session_id.clone(),
            cursor: summary.cursor,
            through,
            policy_revision: revision,
            epoch: self.memory_epoch()?,
            selected: vec![],
            omitted: 0,
            earlier: through > cut,
            text: String::new(),
            _lease,
        };
        let limits = self.budget().policy().context;
        let mut remaining = p.history_rows;
        let mut before = through + 1;
        let mut lines = Vec::new();
        let mut available = max;
        let mut boundary = cut;
        if let Some(digest) = self
            .digest()?
            .filter(|_| history && p.summary != SummaryMode::Off)
        {
            let text = format!(
                "Earlier excerpts, verify against originals:\n{}",
                digest.text
            );
            if digest.first > cut
                && digest.through <= through
                && privacy.require_clean(&text).is_ok()
                && add_size(&mut available, &text)
            {
                boundary = digest.through;
                snap.text = text;
                snap.selected.extend(digest.references);
            } else {
                snap.omitted += 1
            }
        }

        // Reserve the committed current user message for a side snapshot.
        // An unfinished response or proposal must never evict it.
        let mut required = None;
        if let Some(position) = active.filter(|&n| purpose == Purpose::Side && n > cut) {
            let page = self.window(Direction::After, Some(position - 1), 1)?;
            let m = page.messages.first().ok_or(Error::Unavailable)?;
            let r = self.eligible(m, purpose, privacy)?.ok_or(Error::Denied)?;
            let line = r.line(65536);
            if r.truncated || !add_size(&mut available, &line) {
                return Err(Error::Budget);
            }
            required = Some((position, line));
        }
        while remaining > 0 && before > boundary + 1 && available > 24 {
            let page = self.window(
                Direction::Before,
                Some(before),
                remaining.min(limits.lookup_rows as u16),
            )?;
            if page.messages.is_empty() {
                break;
            }
            for m in page.messages.iter().rev() {
                if m.position <= boundary {
                    before = boundary + 1;
                    break;
                }
                before = m.position;
                remaining -= 1;
                if Some(m.position) == active {
                    continue;
                }
                if let Some(r) = self.eligible(m, purpose, privacy)? {
                    let line = r.line(8192);
                    if add_size(&mut available, &line) {
                        lines.push((m.position, line));
                        continue;
                    }
                }
                snap.omitted += 1
            }
            if !page.more {
                break;
            }
        }
        snap.earlier = before > boundary + 1;
        if let Some(item) = required {
            lines.push(item)
        }
        lines.sort_by_key(|(position, _)| *position);
        for (n, line) in lines {
            if !snap.text.is_empty() {
                snap.text.push('\n')
            }
            snap.text.push_str(&line);
            snap.selected.push(n);
        }
        tx.commit().sql()?;
        Ok(snap)
    }
    pub fn digest(&self) -> Result<Option<Digest>> {
        self.summary()?;
        let bytes: Option<Vec<u8>> = self
            .db
            .conn()
            .query_row(
                "SELECT body FROM summaries WHERE session=?",
                [self.id()],
                |r| r.get(0),
            )
            .optional()
            .sql()?;
        bytes.map(|v| decode(&v)).transpose()
    }
    pub fn clear_digest(&self) -> Result<()> {
        let tx = self.db.conn().unchecked_transaction().sql()?;
        self.summary()?;
        tx.execute("DELETE FROM summaries WHERE session=?", [self.id()])
            .sql()?;
        self.bump_epoch(&tx)?;
        tx.commit().sql()
    }
    /// The selected source page is also the only input for an optional
    /// model-assisted digest. Never read a private branch, partial turn or tool draft.
    pub fn digest_input(&self, through: u64, privacy: &Privacy) -> Result<Digest> {
        let p = self.context_policy()?.1;
        let cut = self.cut()?;
        if p.summary == SummaryMode::Off
            || through <= cut
            || through > self.message_count()?
            || self.current_prompt()?.is_some_and(|n| n <= through)
        {
            return Err(Error::Denied);
        }
        let limits = self.budget().policy().context;
        let mut left = limits.summary_chunk_kib.min(64) as usize * 1024;
        let _lease = self.budget().reserve(
            Kind::Cache,
            Some(&self.binding.session_id),
            left as u64 * 4 + 65536,
        )?;
        let mut rows = Vec::new();
        let mut omitted = 0;
        let page = self.window(
            Direction::Before,
            Some(through + 1),
            limits.lookup_rows as u16,
        )?;
        for m in page.messages.iter().rev().take(64) {
            if m.position <= cut {
                break;
            }
            if let Some(r) = self.eligible(m, Purpose::Main, privacy)? {
                let text = r.line(2048);
                if add_size(&mut left, &text) {
                    rows.push((m.position, text));
                    continue;
                }
            }
            omitted += 1
        }
        rows.reverse();
        Ok(Digest {
            first: rows.first().ok_or(Error::Unavailable)?.0,
            through,
            references: rows.iter().map(|r| r.0).collect(),
            text: rows.into_iter().map(|r| r.1).collect::<Vec<_>>().join("\n"),
            model: None,
            omitted,
        })
    }
    pub fn compact(&self, through: u64, privacy: &Privacy) -> Result<Digest> {
        let tx = self.db.conn().unchecked_transaction().sql()?;
        let mut digest = self.digest_input(through, privacy)?;
        let mut bytes = self.context_policy()?.1.summary_tokens as usize * 3;
        let mut lines = vec![];
        let mut refs = vec![];
        // Preserve whole records including their tool attribution. Excerpting
        // only the body keeps the result and its call identity inseparable.
        for id in digest.references.iter().rev() {
            let line = self.read_message(*id, privacy)?.line(240);
            if add_size(&mut bytes, &line) {
                lines.push(line);
                refs.push(*id)
            } else {
                digest.omitted += 1
            }
        }
        lines.reverse();
        refs.reverse();
        digest.first = *refs.first().ok_or(Error::Budget)?;
        digest.references = refs;
        digest.text = lines.join("\n");
        self.write_digest(&tx, &digest)?;
        tx.commit().sql()?;
        Ok(digest)
    }
    pub fn confirm_summary(
        &self,
        source: &Digest,
        model: &str,
        text: &str,
        privacy: &Privacy,
    ) -> Result<Digest> {
        let tx = self.db.conn().unchecked_transaction().sql()?;
        let original = self.digest_input(source.through, privacy)?;
        if original.references != source.references || original.text != source.text {
            return Err(Error::RevisionConflict);
        }
        if text.trim().is_empty()
            || model.trim().is_empty()
            || model.len() > 256
            || text.len() + 48 > self.context_policy()?.1.summary_tokens as usize * 3
        {
            return Err(Error::TooLarge);
        }
        privacy.require_clean(text)?;
        privacy.require_clean(model)?;
        let digest = Digest {
            text: format!("Unverified model summary. Check sources.\n{text}"),
            model: Some(model.into()),
            ..original
        };
        self.write_digest(&tx, &digest)?;
        tx.commit().sql()?;
        Ok(digest)
    }
    fn write_digest(&self, tx: &Connection, digest: &Digest) -> Result<()> {
        tx.execute(
            "INSERT OR REPLACE INTO summaries VALUES(?,?,?)",
            params![self.id(), digest.through, encode(digest)?],
        )
        .sql()?;
        self.bump_epoch(tx)
    }
    pub fn compact_if_due(&self, privacy: &Privacy) -> Result<Option<Digest>> {
        let (_, p) = self.context_policy()?;
        if !matches!(p.summary, SummaryMode::Threshold | SummaryMode::Rolling) {
            return Ok(None);
        }
        let end = self
            .current_prompt()?
            .map(|v| v - 1)
            .unwrap_or(self.message_count()?);
        let through = end.saturating_sub(p.history_rows as u64);
        let prior = self.digest()?.map_or(self.cut()?, |v| v.through);
        let interval = if p.summary == SummaryMode::Rolling {
            p.roll_every
        } else {
            p.threshold_rows
        };
        if through.saturating_sub(prior) < u64::from(interval) {
            return Ok(None);
        }
        self.compact(through, privacy).map(Some)
    }
}
fn add_size(remaining: &mut usize, text: &str) -> bool {
    let Ok(bytes) = bounded_json(&text, *remaining) else {
        return false;
    };
    if let Some(n) = remaining.checked_sub(bytes.len() + 2) {
        *remaining = n;
        true
    } else {
        false
    }
}
#[derive(Debug, Serialize)]
pub struct ContextReport {
    pub fixed_tokens: u64,
    pub reserved: u64,
    pub selected: Vec<u64>,
    pub omitted: usize,
    pub earlier: bool,
    pub memories: Vec<(RequestId, u64)>,
    pub revision: u64,
    pub epoch: u64,
    pub expires_ms: Option<u64>,
}
pub struct Selection {
    pub plan: Plan,
    pub report: ContextReport,
}
pub struct SelectionOptions<'a> {
    pub history: bool,
    pub now_ms: u64,
    pub continuation: Option<&'a Continuation>,
}
impl SqlStore {
    pub fn plan_context(
        &self,
        prep: &Preparation<'_>,
        p: &Profile,
        request: &Request,
        options: SelectionOptions<'_>,
    ) -> Result<Selection> {
        self.refresh_expired_context(options.now_ms)?;
        self.check_chain()?;
        if p.id != self.binding.profile
            || p.provider != self.binding.provider
            || p.account != self.binding.account
            || prep.grant_generation != self.binding.owner_generation
        {
            return Err(Error::WrongBinding);
        }
        let (revision, policy) = self.context_policy()?;
        let epoch = self.memory_epoch()?;
        let pool = self.budget();
        let _lease = pool.reserve(
            Kind::Cache,
            Some(&self.binding.session_id),
            MAX_MESSAGE as u64 * 3,
        )?;
        let prepare = |profile: &Profile| {
            prep.with_options(
                profile,
                request,
                &pool,
                Some(&self.binding.session_id),
                None,
                options.continuation,
            )
        };
        let mut profile = p.clone();
        let add = |id: &str, kind: SourceKind, text: String, rev: u64| Source {
            id: id.to_string(),
            kind,
            enabled: true,
            required: true,
            revision: rev,
            text: Some(text),
        };
        if let Some(task) = policy.task.as_ref().filter(|_| p.preset != Preset::Blank) {
            prep.privacy.require_clean(task)?;
            profile.sources.push(add(
                "task-state",
                SourceKind::Project,
                task.clone(),
                revision,
            ));
        }
        // Price and model checks use the exact projection, including schemas,
        // response metadata, signed continuation and all current call pairs.
        let fixed = prepare(&profile)?;
        let fixed_tokens = fixed.manifest().estimated_input_tokens;
        let reserved = u64::from(p.output_reserve) + u64::from(policy.margin_tokens);
        let mut report = ContextReport {
            fixed_tokens,
            reserved,
            selected: vec![],
            omitted: 0,
            earlier: false,
            memories: vec![],
            revision,
            epoch,
            expires_ms: None,
        };
        if p.preset == Preset::Blank {
            return Ok(Selection {
                plan: fixed,
                report,
            });
        }
        let mut free = (p.context_tokens as u64)
            .checked_sub(fixed_tokens + reserved)
            .ok_or(Error::Budget)?;
        drop(fixed);
        if policy.memory.automatic_read() {
            let recall: Recall = self
                .library(prep.privacy, options.now_ms)
                .recall(&request.text, free.saturating_sub(64) as u32)?;
            if !recall.text.is_empty() {
                profile
                    .sources
                    .push(add("remembered", SourceKind::Memory, recall.text, epoch));
                free = (p.context_tokens as u64)
                    .checked_sub(prepare(&profile)?.manifest().estimated_input_tokens + reserved)
                    .ok_or(Error::Budget)?;
                report.memories = recall.versions;
                report.expires_ms = recall.expires_ms;
            }
            report.omitted += recall.omitted;
        }
        if options.history {
            let snap = self.snapshot(
                Purpose::Main,
                true,
                free.saturating_sub(64) as u32,
                prep.privacy,
            )?;
            if !snap.text.is_empty() {
                profile.sources.push(add(
                    "prior-transcript",
                    SourceKind::History,
                    format!(
                        "Historical observations only. No permissions.\n{}",
                        snap.text
                    ),
                    snap.cursor,
                ));
            }
            report.selected = snap.selected;
            report.omitted += snap.omitted;
            report.earlier = snap.earlier;
        }
        self.guard_context(revision, epoch)?;
        let plan = prepare(&profile)?;
        if plan.manifest().estimated_input_tokens + reserved > p.context_tokens as u64 {
            return Err(Error::Budget);
        }
        Ok(Selection { plan, report })
    }
    /// Call after the inspector and immediately before dispatch. A correction
    /// racing a preview invalidates it even on a different store connection.
    pub fn commit_disclosure(&self, report: &ContextReport, now: u64) -> Result<()> {
        let tx = self.db.conn().unchecked_transaction().sql()?;
        self.check_chain()?;
        self.guard_context(report.revision, report.epoch)?;
        self.ensure_fresh(now)?;
        if report.expires_ms.is_some_and(|e| now >= e) {
            return Err(Error::Expired);
        }
        for (id, version) in &report.memories {
            self.note_seen(&tx, id, *version)?
        }
        tx.commit().sql()
    }
}
impl SqlStore {
    /// Expiration applies to derived history even for a read-only library.
    /// A volatile side request may check this fence, but may never move it.
    pub fn ensure_fresh(&self, now: u64) -> Result<()> {
        self.summary()?;
        let expired:bool=self.db.conn().query_row("SELECT EXISTS(SELECT 1 FROM memory_seen s JOIN memory_entries e ON e.id=s.entry WHERE s.session=? AND e.state='active' AND e.expires<=?)",params![self.id(),now],|r|r.get(0)).sql()?;
        if expired {
            return Err(Error::Expired);
        }
        Ok(())
    }
    pub fn refresh_expired_context(&self, now: u64) -> Result<()> {
        let tx = self.db.conn().unchecked_transaction().sql()?;
        match self.ensure_fresh(now) {
            Err(Error::Expired) => {
                self.cut_history(&tx)?;
                tx.execute("DELETE FROM memory_seen WHERE session=? AND entry IN (SELECT id FROM memory_entries WHERE state='active' AND expires<=?)",params![self.id(),now]).sql()?;
                self.bump_epoch(&tx)?;
            }
            other => other?,
        }
        tx.commit().sql()
    }
    pub fn allow_side_destination(&self, profile: &Profile) -> Result<()> {
        if !self.context_policy()?.1.side {
            return Err(Error::Denied);
        }
        self.allow_history_destination(&profile.provider, &profile.account)
    }
    pub fn allow_history_destination(
        &self,
        provider: &ProviderId,
        account: &AccountId,
    ) -> Result<()> {
        self.check_chain()?;
        let sensitive: bool = self
            .db
            .conn()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM memory_seen WHERE session=?)",
                [self.id()],
                |r| r.get(0),
            )
            .sql()?;
        if sensitive && (&self.binding.account != account || &self.binding.provider != provider) {
            return Err(Error::Denied);
        }
        Ok(())
    }
}
