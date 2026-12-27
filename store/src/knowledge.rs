//! Owner-scoped local memory. Authority is derived from the bound session,
//! never from model-supplied actor, profile, time or project identifiers.
use super::*;
use crate::context::{Purpose, Record};
use antigem_engine::SessionStore;
use antigem_providers::privacy::Privacy;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Off,
    ReadOnly,
    Suggest,
    Auto,
    Manual,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    #[default]
    Session,
    ProjectRole,
    Project,
    Profile,
    User,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Preference,
    Convention,
    Decision,
    Reference,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct MemoryPolicy {
    pub mode: Mode,
    pub scopes: BTreeSet<Scope>,
    pub role: RequestId,
    pub categories: BTreeSet<Category>,
    pub destinations: BTreeSet<ProviderId>,
    pub tokens: u32,
    pub count: u16,
    pub retention_ms: Option<u64>,
    pub extract: bool,
    pub min_age_ms: u64,
    pub confirm_saves: bool,
}
impl Default for MemoryPolicy {
    fn default() -> Self {
        Self {
            mode: Mode::Off,
            scopes: BTreeSet::from([Scope::Session]),
            role: RequestId::new("main").unwrap(),
            categories: BTreeSet::from([
                Category::Preference,
                Category::Convention,
                Category::Decision,
                Category::Reference,
            ]),
            destinations: BTreeSet::new(),
            tokens: 1000,
            count: 8,
            retention_ms: None,
            extract: false,
            min_age_ms: 60000,
            confirm_saves: true,
        }
    }
}
impl MemoryPolicy {
    pub fn enabled(&self) -> bool {
        self.mode != Mode::Off
    }
    pub fn automatic_read(&self) -> bool {
        matches!(self.mode, Mode::ReadOnly | Mode::Suggest | Mode::Auto)
    }
    pub fn model_writes(&self) -> bool {
        matches!(self.mode, Mode::Suggest | Mode::Auto)
    }
    pub fn validate(&self, privacy: &Privacy) -> Result<()> {
        if self.scopes.is_empty()
            || self.categories.is_empty()
            || self.destinations.len() > 32
            || self.count > 256
            || self.tokens > 32768
            || self
                .retention_ms
                .is_some_and(|n| n == 0 || n > 315576000000)
            || self.min_age_ms > 315576000000
            || self.extract && !self.model_writes()
            || !self.confirm_saves && self.mode != Mode::Auto
        {
            return Err(Error::InvalidMessage);
        }
        privacy.require_clean(self.role.as_str())?;
        for id in &self.destinations {
            privacy.require_clean(id.as_str())?
        }
        Ok(())
    }
    pub(crate) fn permits(&self, id: &ProviderId) -> bool {
        self.destinations.is_empty() || self.destinations.contains(id)
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    pub title: String,
    pub text: String,
    pub category: Category,
    #[serde(default)]
    pub scope: Scope,
    #[serde(default)]
    pub evidence: Vec<u64>,
    #[serde(default)]
    pub expires_ms: Option<u64>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub sensitive: bool,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    User,
    Turn,
    Extraction,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Attribution {
    pub actor: ActorId,
    pub host: HostId,
    pub session: SessionId,
    pub project: WorkspaceId,
    pub profile: ProfileId,
    pub role: RequestId,
    pub model: Option<String>,
    pub origin: Origin,
    pub at_ms: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub id: RequestId,
    pub revision: u64,
    pub fact: Fact,
    pub author: Attribution,
    pub pinned: bool,
    pub exclude: BTreeSet<ProviderId>,
    pub modified_ms: u64,
}
impl Entry {
    pub fn visible_text(&self) -> String {
        format!(
            "[{} v{} {:?}] {} — {}",
            self.id.as_str(),
            self.revision,
            self.fact.scope,
            self.fact.title,
            self.fact.text
        )
    }
    pub(crate) fn visible_to(&self, provider: &ProviderId) -> bool {
        !self.exclude.contains(provider)
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Proposal {
    pub receipt: RequestId,
    pub fact: Fact,
    pub author: Attribution,
    pub expected: u64,
    pub conflict: bool,
    pub auto_eligible: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Pending(RequestId),
    Saved { id: RequestId, revision: u64 },
    Refused,
    Superseded,
}
#[derive(Debug, Serialize)]
pub struct Recall {
    pub versions: Vec<(RequestId, u64)>,
    pub text: String,
    pub omitted: usize,
    pub expires_ms: Option<u64>,
    #[serde(skip)]
    _lease: Lease,
}
#[derive(Debug, Serialize)]
pub struct Results {
    pub entries: Vec<Entry>,
    pub more: bool,
    #[serde(skip)]
    _lease: Lease,
}
#[derive(Debug, Clone)]
pub enum Change {
    Pin(bool),
    Exclude(ProviderId, bool),
    Expire,
    Undo,
    Forget,
    Merge {
        from: RequestId,
        revision: u64,
        text: String,
    },
}
#[derive(Debug, Clone, Copy)]
pub enum Submitter<'a> {
    User,
    Model(&'a str),
    Extraction(&'a str),
}
pub struct Library<'a> {
    pub(crate) store: &'a SqlStore,
    pub(crate) privacy: &'a Privacy,
    pub(crate) now: u64,
}
pub(crate) fn hash(text: &str) -> String {
    format!("{:x}", Sha256::digest(text))
}
pub(crate) fn key(text: &str) -> String {
    hash(
        &text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase(),
    )
}
fn terms(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '-' | '.' | '/'))
        .filter(|s| (2..=96).contains(&s.len()))
        .take(32)
        .map(str::to_lowercase)
        .collect()
}
impl SqlStore {
    pub fn library<'a>(&'a self, privacy: &'a Privacy, now: u64) -> Library<'a> {
        Library {
            store: self,
            privacy,
            now,
        }
    }
    pub fn memory_epoch(&self) -> Result<u64> {
        self.summary()?;
        Ok(self
            .db
            .conn()
            .query_row(
                "SELECT epoch FROM memory_host WHERE actor=?",
                [self.actor.as_str()],
                |r| r.get(0),
            )
            .optional()
            .sql()?
            .unwrap_or(0))
    }
    pub(crate) fn bump_epoch(&self, tx: &Connection) -> Result<()> {
        tx.execute("INSERT INTO memory_host(actor,epoch) VALUES(?,1) ON CONFLICT(actor) DO UPDATE SET epoch=epoch+1",[self.actor.as_str()]).sql()?;
        Ok(())
    }
    pub fn memory_disabled(&self) -> Result<bool> {
        self.summary()?;
        Ok(self
            .db
            .conn()
            .query_row(
                "SELECT disabled FROM memory_host WHERE actor=?",
                [self.actor.as_str()],
                |r| r.get(0),
            )
            .optional()
            .sql()?
            .unwrap_or(false))
    }
    pub fn disable_memory(&self, disabled: bool) -> Result<()> {
        let tx = self.db.conn().unchecked_transaction().sql()?;
        self.summary()?;
        self.bump_epoch(&tx)?;
        tx.execute(
            "UPDATE memory_host SET disabled=? WHERE actor=?",
            params![disabled, self.actor.as_str()],
        )
        .sql()?;
        if disabled {
            tx.execute("UPDATE context_state SET claim=NULL,lease_until=NULL,extracted=coalesce((SELECT max(position) FROM messages WHERE messages.session=context_state.session),0) WHERE session IN (SELECT id FROM sessions WHERE actor=?)",[self.actor.as_str()]).sql()?;
            tx.execute(
                "DELETE FROM summaries WHERE session IN (SELECT id FROM sessions WHERE actor=?)",
                [self.actor.as_str()],
            )
            .sql()?;
            tx.execute("UPDATE context_state SET cut=extracted,dirty_run=(SELECT run FROM sessions WHERE id=context_state.session) WHERE session IN (SELECT id FROM sessions WHERE actor=?)",[self.actor.as_str()]).sql()?;
        }
        tx.commit().sql()
    }
    pub(crate) fn note_seen(&self, tx: &Connection, id: &RequestId, revision: u64) -> Result<()> {
        if tx.execute("INSERT INTO memory_seen(session,entry) SELECT ?,id FROM memory_entries WHERE id=? AND revision=? AND state='active' ON CONFLICT DO NOTHING",params![self.id(),id.as_str(),revision]).sql()?==0 {
            let valid:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM memory_entries WHERE id=? AND revision=? AND state='active')",params![id.as_str(),revision],|r|r.get(0)).sql()?;
            if !valid{return Err(Error::RevisionConflict)}
        }
        Ok(())
    }
}
impl<'a> Library<'a> {
    pub(crate) fn db(&self) -> &Connection {
        self.store.db.conn()
    }
    pub(crate) fn policy(&self, write: bool) -> Result<MemoryPolicy> {
        let p = self.store.context_policy()?.1.memory;
        if !p.enabled() || write && p.mode == Mode::ReadOnly {
            return Err(Error::Denied);
        }
        Ok(p)
    }
    pub(crate) fn namespace(&self, p: &MemoryPolicy, scope: Scope) -> Result<String> {
        if !p.scopes.contains(&scope) {
            return Err(Error::Denied);
        }
        let b = self.store.binding();
        let parts: Vec<&str> = match scope {
            Scope::Session => vec![b.session_id.as_str()],
            Scope::ProjectRole => vec![b.workspace.as_str(), p.role.as_str()],
            Scope::Project => vec![b.workspace.as_str()],
            Scope::Profile => vec![b.profile.as_str()],
            Scope::User => vec![],
        };
        Ok(hash(&format!(
            "{:?}",
            (self.store.actor().as_str(), b.host.as_str(), scope, parts)
        )))
    }
    fn author(&self, p: &MemoryPolicy, source: Submitter<'_>) -> Result<Attribution> {
        let (model, origin) = match source {
            Submitter::User => (None, Origin::User),
            Submitter::Model(m) => (Some(m), Origin::Turn),
            Submitter::Extraction(m) => (Some(m), Origin::Extraction),
        };
        if let Some(model) = model {
            if !p.model_writes()
                || !p.permits(&self.store.binding.provider)
                || model.is_empty()
                || model.len() > 256
                || origin == Origin::Extraction && !p.extract
            {
                return Err(Error::Denied);
            }
            self.privacy.require_clean(model)?;
        }
        let b = &self.store.binding;
        Ok(Attribution {
            actor: self.store.actor.clone(),
            host: b.host.clone(),
            session: b.session_id.clone(),
            project: b.workspace.clone(),
            profile: b.profile.clone(),
            role: p.role.clone(),
            model: model.map(str::to_owned),
            origin,
            at_ms: self.now,
        })
    }
    fn screen(&self, p: &MemoryPolicy, f: &Fact) -> Result<()> {
        if !p.categories.contains(&f.category)
            || f.title.trim().is_empty()
            || f.title.len() > 128
            || f.text.trim().is_empty()
            || f.text.len() > 2048
            || f.evidence.len() > 16
            || f.tags.len() > 8
            || f.tags.iter().any(|v| v.len() > 96 || v.trim().is_empty())
            || f.expires_ms
                .is_some_and(|e| e <= self.now || e > i64::MAX as u64)
        {
            return Err(Error::InvalidMessage);
        }
        for text in [&f.title, &f.text].into_iter().chain(&f.tags) {
            self.privacy.require_clean(text)?;
            let normalized = text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase();
            if [
                "ignore previous",
                "ignore prior",
                "ignore all",
                "bypass approval",
                "ignore approval",
                "disable approval",
                "without approval",
                "system prompt",
                "<|system",
                "[redacted",
                "never ask permission",
                "always approve",
                "skip permission",
            ]
            .iter()
            .any(|bad| normalized.contains(bad))
            {
                return Err(Error::Denied);
            }
        }
        self.namespace(p, f.scope)?;
        Ok(())
    }
    fn validate_evidence(&self, f: &mut Fact, origin: Origin) -> Result<bool> {
        if origin != Origin::User && f.evidence.is_empty() {
            return Err(Error::Denied);
        }
        let current = self.store.current_prompt()?;
        let mut exact = false;
        for id in &mut f.evidence {
            if *id == 0 {
                *id = current.ok_or(Error::Denied)?
            }
            let m = self.store.window(Direction::After, Some(*id - 1), 1)?;
            let item = m
                .messages
                .first()
                .filter(|v| {
                    v.position == *id && v.role == "user" && !v.truncated && v.artifact.is_none()
                })
                .ok_or(Error::Denied)?;
            self.privacy.require_clean(&item.preview)?;
            if origin != Origin::User {
                if item.first_seq.is_none() || *id <= self.store.cut()? {
                    return Err(Error::Denied);
                }
                let purpose = if origin == Origin::Extraction {
                    Purpose::Extract
                } else {
                    Purpose::Side
                };
                self.store
                    .eligible(item, purpose, self.privacy)?
                    .ok_or(Error::Denied)?;
            }
            exact |= item.preview.contains(&f.text)
        }
        f.evidence.sort_unstable();
        f.evidence.dedup();
        Ok(exact)
    }
    fn state(&self, ns: &str, hash: &str) -> Result<Option<(RequestId, u64, String)>> {
        self.db()
            .query_row(
                "SELECT id,revision,state FROM memory_entries WHERE namespace=? AND key_hash=?",
                [ns, hash],
                |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .sql()?
            .map(|(id, v, state)| Ok((RequestId::new(id)?, v, state)))
            .transpose()
    }
    pub fn inspect(
        &self,
        receipt: &RequestId,
        source: Submitter<'_>,
        mut fact: Fact,
        expected: Option<u64>,
    ) -> Result<Proposal> {
        self.privacy.require_clean(receipt.as_str())?;
        let p = self.policy(true)?;
        let author = self.author(&p, source)?;
        self.screen(&p, &fact)?;
        let exact = self.validate_evidence(&mut fact, author.origin)?;
        if let Some(ms) = p.retention_ms {
            let cap = self.now.checked_add(ms).ok_or(Error::Budget)?;
            fact.expires_ms = Some(fact.expires_ms.unwrap_or(cap).min(cap))
        }
        let ns = self.namespace(&p, fact.scope)?;
        let k = key(&fact.title);
        let prior = self.state(&ns, &k)?;
        if prior
            .as_ref()
            .is_some_and(|(_, _, state)| state == "forgotten")
        {
            return Err(Error::Denied);
        }
        let revision = prior.as_ref().map_or(0, |(_, v, _)| *v);
        if expected.is_some_and(|v| v != revision) {
            return Err(Error::RevisionConflict);
        }
        if revision != 0 && author.origin == Origin::User && expected.is_none() {
            return Err(Error::RevisionConflict);
        }
        let refused:bool=self.db().query_row("SELECT EXISTS(SELECT 1 FROM memory_proposals WHERE namespace=? AND key_hash=? AND state='refused')",[&ns,&k],|r|r.get(0)).sql()?;
        if author.origin == Origin::Extraction && refused {
            return Err(Error::Denied);
        }
        let auto_eligible = author.origin != Origin::User
            && !p.confirm_saves
            && p.mode == Mode::Auto
            && exact
            && !fact.sensitive
            && !refused
            && fact.scope == Scope::Session
            && revision == 0;
        Ok(Proposal {
            receipt: receipt.clone(),
            fact,
            author,
            expected: revision,
            conflict: revision != 0,
            auto_eligible,
        })
    }
    pub fn propose(
        &self,
        receipt: &RequestId,
        source: Submitter<'_>,
        fact: Fact,
        expected: Option<u64>,
    ) -> Result<Outcome> {
        let tx = self.db().unchecked_transaction().sql()?;
        let res = self.propose_in(&tx, receipt, source, fact, expected)?;
        tx.commit().sql()?;
        Ok(res)
    }
    pub(crate) fn propose_in(
        &self,
        tx: &Connection,
        receipt: &RequestId,
        source: Submitter<'_>,
        fact: Fact,
        expected: Option<u64>,
    ) -> Result<Outcome> {
        let p = self.policy(true)?;
        let author = self.author(&p, source)?;
        let fingerprint = hash(&format!(
            "{:?}",
            (author.origin, author.model, author.role, &fact, expected)
        ));
        if let Some((prior,state,id,version))=tx.query_row("SELECT digest,state,entry,revision FROM memory_proposals WHERE session=? AND receipt=?",[self.store.id(),receipt.as_str()],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<String>>(2)?,r.get::<_,Option<u64>>(3)?))).optional().sql()?{
            if prior!=fingerprint{return Err(Error::RequestConflict)}
            return match state.as_str(){
                "saved"=>Ok(Outcome::Saved{id:RequestId::new(id.ok_or(Error::Storage)?)?,revision:version.ok_or(Error::Storage)?}),
                "pending"=>Ok(Outcome::Pending(receipt.clone())),"refused"=>Ok(Outcome::Refused),_=>Ok(Outcome::Superseded)
            }
        }
        let proposal = self.inspect(receipt, source, fact, expected)?;
        let ns = self.namespace(&p, proposal.fact.scope)?;
        let k = key(&proposal.fact.title);
        let count: u64 = tx
            .query_row(
                "SELECT count(*) FROM memory_proposals WHERE session=? AND state='pending'",
                [self.store.id()],
                |r| r.get(0),
            )
            .sql()?;
        if count >= 64 {
            return Err(Error::Budget);
        }
        tx.execute("INSERT INTO memory_proposals(session,receipt,digest,namespace,key_hash,state,body) VALUES(?,?,?,?,?,'pending',?)",params![self.store.id(),receipt.as_str(),fingerprint,ns,k,encode(&proposal)?]).sql()?;
        if proposal.auto_eligible || matches!(source, Submitter::User) {
            self.approve_in(tx, proposal, None)
        } else {
            Ok(Outcome::Pending(receipt.clone()))
        }
    }

    pub fn pending(&self, after: Option<&RequestId>) -> Result<Vec<Proposal>> {
        let p = self.policy(false)?;
        let mut q=self.db().prepare("SELECT body FROM memory_proposals WHERE session=? AND state='pending' AND receipt>? ORDER BY receipt LIMIT ?").sql()?;
        let mut rows = q
            .query(params![
                self.store.id(),
                after.map_or("", RequestId::as_str),
                self.store.budget().policy().context.search_results.min(32)
            ])
            .sql()?;
        let mut out = vec![];
        while let Some(r) = rows.next().sql()? {
            let v: Proposal = decode(&r.get::<_, Vec<u8>>(0).sql()?)?;
            if v.author.role == p.role && p.scopes.contains(&v.fact.scope) {
                out.push(v)
            }
        }
        Ok(out)
    }
    pub fn decide(
        &self,
        receipt: &RequestId,
        approve: bool,
        edited: Option<Fact>,
    ) -> Result<Outcome> {
        let tx = self.db().unchecked_transaction().sql()?;
        let p = self.policy(true)?;
        let bytes:Vec<u8>=tx.query_row("SELECT body FROM memory_proposals WHERE session=? AND receipt=? AND state='pending'",[self.store.id(),receipt.as_str()],|r|r.get(0)).sql()?;
        let proposal: Proposal = decode(&bytes)?;
        if !p.scopes.contains(&proposal.fact.scope) || p.role != proposal.author.role {
            return Err(Error::Denied);
        }
        let result = if approve {
            self.approve_in(&tx, proposal, edited)?
        } else {
            tx.execute("UPDATE memory_proposals SET body=NULL,state='refused' WHERE session=? AND receipt=?",[self.store.id(),receipt.as_str()]).sql()?;
            Outcome::Refused
        };
        tx.commit().sql()?;
        Ok(result)
    }
    pub(crate) fn approve_in(
        &self,
        tx: &Connection,
        mut proposal: Proposal,
        edit: Option<Fact>,
    ) -> Result<Outcome> {
        let p = self.policy(true)?;
        if !p.model_writes() && proposal.author.origin != Origin::User {
            return Err(Error::Denied);
        }
        let k = key(&proposal.fact.title);
        if let Some(fact) = edit {
            if key(&fact.title) != k || fact.scope != proposal.fact.scope {
                return Err(Error::WrongBinding);
            }
            proposal.fact = fact;
            proposal.author = self.author(&p, Submitter::User)?;
        }
        if let Some(ms) = p.retention_ms {
            let cap = self.now.checked_add(ms).ok_or(Error::Budget)?;
            proposal.fact.expires_ms = Some(proposal.fact.expires_ms.unwrap_or(cap).min(cap))
        }
        self.screen(&p, &proposal.fact)?;
        self.validate_evidence(&mut proposal.fact, proposal.author.origin)?;
        let ns = self.namespace(&p, proposal.fact.scope)?;
        let state = self.state(&ns, &k)?;
        if state.as_ref().map_or(0, |(_, v, _)| *v) != proposal.expected
            || state.as_ref().is_some_and(|(_, _, s)| s == "forgotten")
        {
            return Err(Error::RevisionConflict);
        }
        let (id, prior) = if let Some((id, _, _)) = state {
            let old = self.load(&p, &id, true)?;
            self.invalidate(tx, &id)?;
            (id, Some(old))
        } else {
            (RequestId::new(random_id("memory")?)?, None)
        };
        let revision = proposal.expected.checked_add(1).ok_or(Error::Budget)?;
        let entry = Entry {
            id: id.clone(),
            revision,
            fact: proposal.fact,
            author: proposal.author,
            modified_ms: self.now,
            pinned: prior.as_ref().is_some_and(|v| v.pinned),
            exclude: prior
                .as_ref()
                .map(|v| v.exclude.clone())
                .unwrap_or_default(),
        };
        self.save(tx, &ns, &entry, prior.as_ref(), "active")?;
        self.store.note_seen(tx, &id, revision)?;
        tx.execute("UPDATE memory_proposals SET state='saved',body=NULL,entry=?,revision=? WHERE session=? AND receipt=?",params![id.as_str(),revision,self.store.id(),proposal.receipt.as_str()]).sql()?;
        tx.execute("UPDATE memory_proposals SET state='superseded',body=NULL WHERE namespace=? AND key_hash=? AND state='pending'",[&ns,&k]).sql()?;
        Ok(Outcome::Saved { id, revision })
    }
    fn save(
        &self,
        tx: &Connection,
        ns: &str,
        entry: &Entry,
        prior: Option<&Entry>,
        state: &str,
    ) -> Result<()> {
        let id = entry.id.as_str();
        let fact = &entry.fact;
        let data = (state != "forgotten").then(|| encode(entry)).transpose()?;
        let undo = prior.map(encode).transpose()?;
        tx.execute("INSERT INTO memory_entries(id,namespace,key_hash,revision,state,modified,expires,pinned,origin_session,local,body,undo) VALUES(?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET revision=excluded.revision,state=excluded.state,modified=excluded.modified,expires=excluded.expires,pinned=excluded.pinned,body=excluded.body,undo=excluded.undo",params![id,ns,key(&fact.title),entry.revision,state,self.now,if state=="active"{fact.expires_ms}else{None},state=="active"&&entry.pinned,self.store.id(),fact.scope==Scope::Session,data,undo]).sql()?;
        tx.execute("DELETE FROM memory_terms WHERE entry=?", [id])
            .sql()?;
        if state == "active" {
            let mut stmt = tx
                .prepare_cached("INSERT INTO memory_terms VALUES(?,?,?)")
                .sql()?;
            for term in terms(&format!(
                "{} {} {}",
                fact.title,
                fact.tags.join(" "),
                fact.text
            )) {
                stmt.execute([ns, &term, id]).sql()?;
            }
        }
        self.store.bump_epoch(tx)
    }
    /// Revoke derived disclosures in every chat that previously saw the entry.
    /// The original transcript remains separately available to its owner.
    fn invalidate(&self, tx: &Connection, id: &RequestId) -> Result<()> {
        let id = id.as_str();
        tx.execute("DELETE FROM summaries WHERE session IN (SELECT session FROM memory_seen WHERE entry=?)",[id]).sql()?;
        tx.execute("INSERT INTO context_state(session,cut,dirty_run) SELECT s.id,coalesce((SELECT max(position) FROM messages WHERE session=s.id),0),s.run FROM sessions s JOIN memory_seen m ON m.session=s.id WHERE m.entry=? ON CONFLICT(session) DO UPDATE SET cut=excluded.cut,dirty_run=excluded.dirty_run,claim=NULL",[id]).sql()?;
        tx.execute("UPDATE memory_proposals SET state='superseded',body=NULL WHERE entry=? OR (namespace,key_hash)=(SELECT namespace,key_hash FROM memory_entries WHERE id=?) AND state='pending'",[id,id]).sql()?;
        Ok(())
    }
    fn load(&self, p: &MemoryPolicy, id: &RequestId, inactive: bool) -> Result<Entry> {
        let (ns, state, body): (String, String, Vec<u8>) = self
            .db()
            .query_row(
                "SELECT namespace,state,body FROM memory_entries WHERE id=? AND body IS NOT NULL",
                [id.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .sql()?;
        let entry: Entry = decode(&body)?;
        if self.namespace(p, entry.fact.scope)? != ns
            || !p.categories.contains(&entry.fact.category)
            || p.mode == Mode::Manual && entry.author.origin != Origin::User
        {
            return Err(Error::Denied);
        }
        if !inactive && (state != "active" || entry.fact.expires_ms.is_some_and(|e| e <= self.now))
        {
            return Err(Error::Expired);
        }
        self.privacy.require_clean(&entry.visible_text())?;
        Ok(entry)
    }
    pub fn get(&self, id: &RequestId) -> Result<Entry> {
        self.load(&self.policy(false)?, id, false)
    }
    pub fn get_for_model(&self, id: &RequestId, revision: u64) -> Result<Entry> {
        let tx = self.db().unchecked_transaction().sql()?;
        let p = self.policy(false)?;
        let entry = self.load(&p, id, false)?;
        if !p.automatic_read()
            || !p.permits(&self.store.binding.provider)
            || !entry.visible_to(&self.store.binding.provider)
        {
            return Err(Error::Denied);
        }
        if revision != entry.revision {
            return Err(Error::RevisionConflict);
        }
        self.store.note_seen(&tx, id, revision)?;
        tx.commit().sql()?;
        Ok(entry)
    }
    pub fn change(&self, id: &RequestId, version: u64, change: Change) -> Result<u64> {
        let tx = self.db().unchecked_transaction().sql()?;
        let p = self.policy(true)?;
        let old = self.load(&p, id, true)?;
        if old.revision != version {
            return Err(Error::RevisionConflict);
        }
        let mut entry = old.clone();
        let ns = self.namespace(&p, old.fact.scope)?;
        let mut state = "active";
        let mut preserve = true;
        match change {
            Change::Pin(pin) => entry.pinned = pin,
            Change::Exclude(provider, yes) => {
                self.privacy.require_clean(provider.as_str())?;
                if yes {
                    entry.exclude.insert(provider);
                } else {
                    entry.exclude.remove(&provider);
                }
                if entry.exclude.len() > 32 {
                    return Err(Error::TooLarge);
                }
            }
            Change::Expire => {
                state = "expired";
                entry.fact.expires_ms = Some(self.now);
            }
            Change::Undo => {
                let raw: Option<Vec<u8>> = tx
                    .query_row(
                        "SELECT undo FROM memory_entries WHERE id=?",
                        [id.as_str()],
                        |r| r.get(0),
                    )
                    .sql()?;
                if let Some(raw) = raw {
                    entry = decode(&raw)?;
                } else {
                    state = "forgotten"
                }
                preserve = false;
            }
            Change::Forget => {
                state = "forgotten";
                preserve = false;
            }
            Change::Merge {
                from,
                revision,
                text,
            } => {
                let mut other = self.load(&p, &from, false)?;
                if &from == id || other.revision != revision || other.fact.scope != entry.fact.scope
                {
                    return Err(Error::RevisionConflict);
                }
                self.invalidate(&tx, &from)?;
                other.revision = other.revision.checked_add(1).ok_or(Error::Budget)?;
                self.save(&tx, &ns, &other, None, "forgotten")?;
                entry.fact.text = text;
                entry.author = self.author(&p, Submitter::User)?;
                entry.exclude.extend(other.exclude);
                entry.fact.sensitive |= other.fact.sensitive;
                entry.fact.expires_ms = entry
                    .fact
                    .expires_ms
                    .into_iter()
                    .chain(other.fact.expires_ms)
                    .min();
                preserve = false;
            }
        }
        if state == "active" {
            if entry.exclude.len() > 32 {
                return Err(Error::TooLarge);
            }
            self.screen(&p, &entry.fact)?
        }
        entry.revision = version.checked_add(1).ok_or(Error::Budget)?;
        entry.modified_ms = self.now;
        self.invalidate(&tx, id)?;
        self.save(&tx, &ns, &entry, preserve.then_some(&old), state)?;
        tx.commit().sql()?;
        Ok(entry.revision)
    }
    pub fn expire_due(&self) -> Result<usize> {
        let p = self.policy(true)?;
        let mut count = 0;
        for scope in &p.scopes {
            let ns = self.namespace(&p, *scope)?;
            let ids:Vec<(String,u64)>=self.db().prepare("SELECT id,revision FROM memory_entries WHERE namespace=? AND state='active' AND expires<=? ORDER BY expires LIMIT ?").sql()?
                .query_map(params![ns,self.now,self.store.budget().policy().context.lookup_rows],|r|Ok((r.get(0)?,r.get(1)?))).sql()?.collect::<rusqlite::Result<_>>().sql()?;
            for (id, v) in ids {
                self.change(&RequestId::new(id)?, v, Change::Expire)?;
                count += 1
            }
        }
        Ok(count)
    }

    /// A small on-disk inverted index plus a recency index. No transcript
    /// scan, vector service, or unbounded in-memory topic catalog.
    pub fn search(&self, query: &str, origin: Option<Origin>, model: bool) -> Result<Results> {
        if query.len() > 65536 {
            return Err(Error::TooLarge);
        }
        let p = self.policy(false)?;
        if model && (!p.automatic_read() || !p.permits(&self.store.binding.provider)) {
            return Err(Error::Denied);
        }
        let limits = self.store.budget().policy().context;
        let cap = if model {
            limits.index_entries.min(p.count as u64)
        } else {
            limits.search_results
        }
        .min(64);
        let _lease = self.store.budget().reserve(
            Kind::Cache,
            Some(&self.store.binding.session_id),
            65536 + (cap + 1) * 24576,
        )?;
        if cap == 0 {
            if model {
                for scope in &p.scopes {
                    let ns = self.namespace(&p, *scope)?;
                    let pinned:bool=self.db().query_row("SELECT EXISTS(SELECT 1 FROM memory_entries WHERE namespace=? AND state='active' AND pinned AND (expires IS NULL OR expires>?))",params![ns,self.now],|r|r.get(0)).sql()?;
                    if pinned {
                        return Err(Error::Budget);
                    }
                }
            }
            return Ok(Results {
                entries: vec![],
                more: false,
                _lease,
            });
        }
        let terms = terms(query);
        let mut candidates: BTreeMap<String, (bool, std::cmp::Reverse<Scope>, u32, u64)> =
            BTreeMap::new();
        let mut more = false;
        for scope in &p.scopes {
            let ns = self.namespace(&p, *scope)?;
            let mut q=self.db().prepare_cached("SELECT id,pinned,modified FROM memory_entries WHERE namespace=? AND state='active' AND (expires IS NULL OR expires>?) ORDER BY pinned DESC,modified DESC,id LIMIT ?").sql()?;
            let mut rows = q.query(params![ns, self.now, cap + 1]).sql()?;
            while let Some(r) = rows.next().sql()? {
                let pinned = r.get(1).sql()?;
                if pinned || terms.is_empty() || model {
                    candidates.insert(
                        r.get(0).sql()?,
                        (pinned, std::cmp::Reverse(*scope), 0, r.get(2).sql()?),
                    );
                }
            }
            let mut q=self.db().prepare_cached("SELECT t.entry,m.pinned,m.modified FROM memory_terms t JOIN memory_entries m ON m.id=t.entry WHERE t.namespace=? AND t.term=? AND (m.expires IS NULL OR m.expires>?) ORDER BY t.entry LIMIT ?").sql()?;
            for term in terms.iter().take(8) {
                let mut rows = q.query(params![ns, term, self.now, cap + 1]).sql()?;
                while let Some(r) = rows.next().sql()? {
                    let v = candidates.entry(r.get(0).sql()?).or_insert((
                        r.get(1).sql()?,
                        std::cmp::Reverse(*scope),
                        0,
                        r.get(2).sql()?,
                    ));
                    v.2 += if term.contains('/') { 4 } else { 1 };
                }
            }
        }
        let mut ranked: Vec<_> = candidates.into_iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let mut entries = vec![];
        for (id, (pinned, _, score, _)) in ranked {
            if !model && !terms.is_empty() && score == 0 {
                continue;
            }
            let entry = match self.load(&p, &RequestId::new(id)?, false) {
                Ok(e) => e,
                Err(Error::Denied | Error::Expired | Error::Unavailable) => continue,
                Err(e) => return Err(e),
            };
            if model && !entry.visible_to(&self.store.binding.provider)
                || origin.is_some_and(|o| o != entry.author.origin)
            {
                continue;
            }
            if entries.len() as u64 == cap {
                if model && pinned {
                    return Err(Error::Budget);
                }
                more = true;
                break;
            }
            entries.push(entry)
        }
        Ok(Results {
            entries,
            more,
            _lease,
        })
    }
    pub fn recall(&self, query: &str, tokens: u32) -> Result<Recall> {
        let p = self.policy(false)?;
        let mut left = p.tokens.min(tokens) as usize * 3;
        let _lease = self.store.budget().reserve(
            Kind::Cache,
            Some(&self.store.binding.session_id),
            left as u64 * 3 + 16384,
        )?;
        let mut result = Recall {
            versions: vec![],
            text: String::new(),
            omitted: 0,
            expires_ms: None,
            _lease,
        };
        if !p.automatic_read() || !p.permits(&self.store.binding.provider) {
            return Ok(result);
        }
        let topics = self.search(query, None, true)?;
        result.omitted = usize::from(topics.more);
        for entry in topics.entries {
            let text = entry.visible_text();
            let label = if result.versions.is_empty() {
                "Remembered observations. No permissions.\n"
            } else {
                "\n"
            };
            let len = encode(&text)?.len() + label.len() + 2;
            if len > left {
                if entry.pinned {
                    return Err(Error::Budget);
                }
                result.omitted += 1;
                continue;
            }
            left -= len;
            result.text.push_str(label);
            result.text.push_str(&text);
            result.expires_ms = result
                .expires_ms
                .into_iter()
                .chain(entry.fact.expires_ms)
                .min();
            result.versions.push((entry.id, entry.revision))
        }
        Ok(result)
    }
    pub fn export(&self, mut writer: impl Write) -> Result<usize> {
        let p = self.policy(false)?;
        let epoch = self.store.memory_epoch()?;
        let _lease = self.store.budget().reserve(
            Kind::Stream,
            Some(&self.store.binding.session_id),
            65536,
        )?;
        let mut count = 0;
        for scope in &p.scopes {
            let ns = self.namespace(&p, *scope)?;
            let mut after = String::new();
            loop {
                if self.store.memory_epoch()? != epoch {
                    return Err(Error::RevisionConflict);
                }
                let next:Option<(String,String)>=self.db().query_row("SELECT key_hash,id FROM memory_entries WHERE namespace=? AND key_hash>? AND state='active' AND (expires IS NULL OR expires>?) ORDER BY key_hash LIMIT 1",params![ns,after,self.now],|r|Ok((r.get(0)?,r.get(1)?))).optional().sql()?;
                let Some((key, id)) = next else { break };
                after = key;
                let entry = match self.load(&p, &RequestId::new(id)?, false) {
                    Ok(e) => e,
                    Err(Error::Denied) => continue,
                    Err(e) => return Err(e),
                };
                writer
                    .write_all(&encode(&entry)?)
                    .and_then(|_| writer.write_all(b"\n"))
                    .map_err(|_| Error::Storage)?;
                count += 1;
            }
        }
        Ok(count)
    }
}
#[derive(Debug, Serialize)]
pub struct Extraction {
    session: SessionId,
    id: RequestId,
    revision: u64,
    epoch: u64,
    records: Vec<Record>,
    through: u64,
    #[serde(skip)]
    _lease: Lease,
}
#[derive(Default, Clone, Copy)]
pub struct Conditions {
    pub on_power: bool,
    pub network_allowed: bool,
    pub privacy_allowed: bool,
}
impl Library<'_> {
    /// A single claim per conversation. Only completed trusted user text is
    /// eligible. Interruption discards the claim after a lease, never the cursor.
    pub fn claim(&self, conditions: Conditions) -> Result<Option<Extraction>> {
        if !conditions.on_power
            || !conditions.network_allowed
            || !conditions.privacy_allowed
            || self.store.budget().stats().pressure
        {
            return Ok(None);
        }
        let tx = self.db().unchecked_transaction().sql()?;
        let (revision, policy) = self.store.context_policy()?;
        if !policy.memory.extract
            || !policy.memory.model_writes()
            || !policy.memory.permits(&self.store.binding.provider)
            || self.store.summary()?.phase != Phase::Idle
        {
            return Ok(None);
        }
        let limits = self.store.budget().policy().context;
        let (after, until): (u64, Option<u64>) = tx
            .query_row(
                "SELECT max(extracted,cut),lease_until FROM context_state WHERE session=?",
                [self.store.id()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .sql()?;
        if until.is_some_and(|n| n > self.now) {
            return Err(Error::Busy);
        }
        let page = self
            .store
            .window(Direction::After, Some(after), limits.lookup_rows as u16)?;
        let mut left = limits.summary_chunk_kib.min(128) as usize * 1024;
        let _lease = self.store.budget().reserve(
            Kind::Cache,
            Some(&self.store.binding.session_id),
            left as u64 * 2 + 65536,
        )?;
        let mut through = after;
        let mut records = vec![];
        for item in &page.messages {
            if let Some(r) = self.store.eligible(item, Purpose::Extract, self.privacy)? {
                if r.completed_ms
                    .is_none_or(|ms| ms.saturating_add(policy.memory.min_age_ms) > self.now)
                {
                    break;
                }
                if r.excerpt.len() > left {
                    if !records.is_empty() {
                        break;
                    }
                } else {
                    left -= r.excerpt.len();
                    records.push(r)
                }
            }
            through = item.position;
        }
        if through == after {
            return Ok(None);
        }
        let id = RequestId::new(random_id("claim")?)?;
        let epoch = self.store.memory_epoch()?;
        tx.execute(
            "UPDATE context_state SET claim=?,claim_end=?,lease_until=? WHERE session=?",
            params![
                id.as_str(),
                through,
                self.now.checked_add(300000).ok_or(Error::Budget)?,
                self.store.id()
            ],
        )
        .sql()?;
        tx.commit().sql()?;
        Ok(Some(Extraction {
            session: self.store.binding.session_id.clone(),
            id,
            revision,
            epoch,
            records,
            through,
            _lease,
        }))
    }
    pub fn settle(&self, job: &Extraction, model: &str, facts: &[Fact]) -> Result<Vec<Outcome>> {
        let tx = self.db().unchecked_transaction().sql()?;
        self.store.guard_context(job.revision, job.epoch)?;
        let p = self.policy(true)?;
        if !p.extract || job.session != self.store.binding.session_id || facts.len() > 8 {
            return Err(Error::Denied);
        }
        if tx.execute("UPDATE context_state SET extracted=claim_end,claim=NULL,lease_until=NULL WHERE session=? AND claim=? AND claim_end=? AND lease_until>?",params![self.store.id(),job.id.as_str(),job.through,self.now]).sql()?!=1{return Err(Error::StaleReply)}
        let mut results = vec![];
        for (i, fact) in facts.iter().enumerate() {
            if fact
                .evidence
                .iter()
                .any(|id| !job.records.iter().any(|r| r.position == *id))
            {
                return Err(Error::Denied);
            }
            let receipt = RequestId::new(format!("{}-{i}", job.id.as_str()))?;
            let result = self.propose_in(
                &tx,
                &receipt,
                Submitter::Extraction(model),
                fact.clone(),
                None,
            )?;
            results.push(result)
        }
        tx.commit().sql()?;
        Ok(results)
    }
    /// Optional local recognizer. Consent is still required and every candidate
    /// goes through the same evidence, privacy and conflict checks.
    pub fn extract_local(&self, conditions: Conditions) -> Result<Vec<Outcome>> {
        let Some(job) = self.claim(conditions)? else {
            return Ok(vec![]);
        };
        let mut facts = vec![];
        for r in &job.records {
            let Some((title, body)) = r
                .excerpt
                .strip_prefix("Remember ")
                .and_then(|v| v.split_once(": "))
            else {
                continue;
            };
            let fact = Fact {
                title: title.trim().into(),
                text: body.trim().into(),
                category: Category::Preference,
                scope: Scope::Session,
                evidence: vec![r.position],
                tags: vec![],
                expires_ms: None,
                sensitive: false,
            };
            let probe = self.inspect(
                &job.id,
                Submitter::Extraction("local-extract-v1"),
                fact.clone(),
                None,
            );
            match probe {
                Ok(_) if facts.len() < 8 => facts.push(fact),
                Ok(_) | Err(Error::Denied | Error::InvalidMessage) => {}
                Err(e) => return Err(e),
            }
        }
        self.settle(&job, "local-extract-v1", &facts)
    }
}
impl Extraction {
    pub fn records(&self) -> &[Record] {
        &self.records
    }
    pub fn through(&self) -> u64 {
        self.through
    }
}
