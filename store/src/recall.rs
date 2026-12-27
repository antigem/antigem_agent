//! Optional tools. The session host routes them through the ordinary policy
//! and approval pipeline before consuming the reviewed operation.
use super::*;
use crate::{
    context::Lookup,
    knowledge::{Change, Fact, Library, Outcome, Submitter},
};
use antigem_engine::Call;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const MEMORY: &[&str] = &[
    "memory_propose",
    "memory_correct",
    "memory_get",
    "memory_search",
];
const HISTORY: &[&str] = &[
    "search_history",
    "read_message",
    "get_decisions",
    "get_changed_files",
];
pub fn handles(name: &str) -> bool {
    MEMORY.contains(&name) || HISTORY.contains(&name)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Version {
    id: RequestId,
    revision: u64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    id: RequestId,
    revision: u64,
    #[serde(default)]
    fact: Option<Fact>,
    #[serde(default)]
    forget: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Query {
    #[serde(default)]
    query: String,
    #[serde(default)]
    before: Option<u64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Position {
    position: u64,
}
fn schema(names: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":names,"required":required,"additionalProperties":false})
}
fn args<T: serde::de::DeserializeOwned>(call: &Call) -> Result<T> {
    serde_json::from_value(call.arguments.clone()).map_err(|_| Error::InvalidMessage)
}
pub struct Intent {
    binding: Binding,
    actor: ActorId,
    run: RunId,
    call: Call,
    receipt: RequestId,
    model: String,
    revision: u64,
    epoch: u64,
    preview: String,
    fact: Option<Fact>,
    expected: Option<u64>,
    forget: Option<(RequestId, u64)>,
}
impl Intent {
    pub fn preview(&self) -> &str {
        &self.preview
    }
    pub fn call(&self) -> &Call {
        &self.call
    }
}
impl SqlStore {
    pub fn context_tools(&self, map: &mut BTreeMap<String, Value>) -> Result<()> {
        let (_, p) = self.context_policy()?;
        let mut add = |name: &str, description: &str, parameters: Value| {
            map.insert(
                name.into(),
                json!({"name":name,"description":description,"parameters":parameters}),
            );
        };
        let int = json!({"type":"integer","minimum":1});
        let string = json!({"type":"string"});
        if p.history_tools {
            let page = schema(json!({"before":int,"query":string}), &[]);
            add(
                "search_history",
                "Search a bounded page of completed messages. Continue before the returned cursor.",
                page.clone(),
            );
            add(
                "get_decisions",
                "Look up completed approval and answer records.",
                page.clone(),
            );
            add(
                "get_changed_files",
                "Look up successful edits on this branch.",
                page,
            );
            add(
                "read_message",
                "Read an eligible historical excerpt by position.",
                schema(json!({"position":int}), &["position"]),
            );
        }
        if p.memory.automatic_read() && p.memory.permits(&self.binding.provider) {
            add(
                "memory_search",
                "Find permitted memory IDs and revisions by topic.",
                schema(json!({"query":string}), &["query"]),
            );
            add(
                "memory_get",
                "Recall one current version as observations only.",
                schema(json!({"id":string,"revision":int}), &["id", "revision"]),
            );
            if p.memory.model_writes() {
                let fact = schema(
                    json!({"title":string,"text":string,"category":{"type":"string","enum":p.memory.categories},
                    "scope":{"type":"string","enum":p.memory.scopes},"evidence":{"type":"array","items":{"type":"integer","minimum":0},"minItems":1,"maxItems":16},
                    "tags":{"type":"array","items":string},"expires_ms":int,"sensitive":{"type":"boolean"}}),
                    &["title", "text", "category", "scope", "evidence"],
                );
                add(
                    "memory_propose",
                    "Suggest a durable fact. Evidence uses user message positions, 0 for the current user message.",
                    fact.clone(),
                );
                add(
                    "memory_correct",
                    "Propose a revision with the same key and scope, or request explicit permanent deletion with forget true.",
                    schema(
                        json!({"id":string,"revision":int,"fact":fact,"forget":{"type":"boolean"}}),
                        &["id", "revision"],
                    ),
                );
            }
        }
        Ok(())
    }
}
impl Library<'_> {
    pub fn review_tool(&self, call: &Call, model: &str) -> Result<Intent> {
        let s = self.store;
        let mut map = BTreeMap::new();
        s.context_tools(&mut map)?;
        if !map.contains_key(&call.name) {
            return Err(Error::Denied);
        }
        self.privacy.validate_json(&call.arguments)?;
        let (revision, _) = s.context_policy()?;
        let epoch = s.memory_epoch()?;
        let run = s.summary()?.active_run.ok_or(Error::WrongBinding)?;
        let receipt = RequestId::new(format!(
            "topic-{}",
            crate::knowledge::hash(&format!("{:?}", (&run, &call.id)))
        ))?;
        let mut intent = Intent {
            binding: s.binding().clone(),
            actor: s.actor().clone(),
            run,
            call: call.clone(),
            receipt,
            model: model.into(),
            revision,
            epoch,
            preview: String::new(),
            expected: None,
            fact: None,
            forget: None,
        };
        let mut preview =
            json!({"operation":call.name,"arguments":call.arguments,"session":s.id()});
        match call.name.as_str() {
            "memory_propose" => intent.fact = Some(args(call)?),
            "memory_correct" => {
                let a: Update = args(call)?;
                let old = self.get(&a.id)?;
                if !old.visible_to(&s.binding.provider) || a.revision != old.revision {
                    return Err(Error::RevisionConflict);
                }
                if a.forget && a.fact.is_none() {
                    intent.forget = Some((a.id, a.revision));
                    preview["warning"] = json!(
                        "Permanently forget this memory. Existing transcripts and upstream copies remain."
                    );
                } else if let Some(f) = a.fact.filter(|f| {
                    !a.forget
                        && f.scope == old.fact.scope
                        && crate::knowledge::key(&f.title) == crate::knowledge::key(&old.fact.title)
                }) {
                    intent.fact = Some(f);
                    intent.expected = Some(a.revision);
                } else {
                    return Err(Error::InvalidMessage);
                }
                preview["existing"] = json!(old);
            }
            "memory_get" => {
                args::<Version>(call)?;
            }
            "memory_search" | "search_history" | "get_changed_files" | "get_decisions" => {
                args::<Query>(call)?;
            }
            "read_message" => {
                args::<Position>(call)?;
            }
            _ => return Err(Error::Unsupported),
        }
        if let Some(fact) = &intent.fact {
            let proposal = self.inspect(
                &intent.receipt,
                Submitter::Model(model),
                fact.clone(),
                intent.expected,
            )?;
            if proposal.conflict && intent.expected.is_none() {
                return Err(Error::RevisionConflict);
            }
            // Freeze the evidence mapping, expected revision and retention
            // bound that were actually reviewed.
            intent.expected = Some(proposal.expected);
            intent.fact = Some(proposal.fact.clone());
            preview["proposal"] = json!(proposal);
            preview["warning"] = json!("Approval saves this version in the displayed scope.");
        }
        intent.preview =
            String::from_utf8(bounded_json(&preview, 16384)?).map_err(|_| Error::Protocol)?;
        self.privacy.require_clean(&intent.preview)?;
        Ok(intent)
    }
    fn recheck_intent(&self, intent: &Intent) -> Result<()> {
        if self.store.binding() != &intent.binding
            || self.store.actor() != &intent.actor
            || self.store.summary()?.active_run.as_ref() != Some(&intent.run)
        {
            return Err(Error::WrongBinding);
        }
        self.store.guard_context(intent.revision, intent.epoch)?;
        self.store.ensure_fresh(self.now)
    }
    pub fn refuse_tool(&self, intent: Intent) -> Result<()> {
        self.recheck_intent(&intent)?;
        if let Some(fact) = intent.fact {
            let tx = self.db().unchecked_transaction().sql()?;
            self.store.guard_context(intent.revision, intent.epoch)?;
            let ns = self.namespace(&self.policy(true)?, fact.scope)?;
            tx.execute("INSERT OR IGNORE INTO memory_proposals(session,receipt,digest,namespace,key_hash,state) VALUES(?,?,'refusal',?,?,'refused')",params![self.store.id(),intent.receipt.as_str(),ns,crate::knowledge::key(&fact.title)]).sql()?;
            tx.commit().sql()?;
        }
        Ok(())
    }
    pub fn execute_tool(&self, intent: Intent, authorized: &Call) -> Result<String> {
        if authorized != &intent.call {
            return Err(Error::WrongBinding);
        }
        let s = self.store;
        self.recheck_intent(&intent)?;
        let summary = s.summary()?;
        if summary.phase != Phase::Effect
            || s.event(summary.cursor)?.call_id.as_ref() != Some(&authorized.id)
        {
            return Err(Error::Denied);
        }
        let approved:bool=self.db().query_row("SELECT EXISTS(SELECT 1 FROM context_calls WHERE session=? AND run=? AND call_id=? AND decision=1 AND result IS NULL)",params![s.id(),intent.run.as_str(),authorized.id.as_str()],|r|r.get(0)).sql()?;
        if !approved {
            return Err(Error::Denied);
        }
        let call = authorized;
        let value = match call.name.as_str() {
            "memory_correct" if intent.forget.is_some() => {
                let (id, v) = intent.forget.ok_or(Error::Denied)?;
                json!({"forgotten":id,"revision":self.change(&id,v,Change::Forget)?})
            }
            "memory_propose" | "memory_correct" => {
                let tx = self.db().unchecked_transaction().sql()?;
                self.recheck_intent(&intent)?;
                let mut result = self.propose_in(
                    &tx,
                    &intent.receipt,
                    Submitter::Model(&intent.model),
                    intent.fact.ok_or(Error::InvalidMessage)?,
                    intent.expected,
                )?;
                if let Outcome::Pending(id) = result {
                    let bytes:Vec<u8>=tx.query_row("SELECT body FROM memory_proposals WHERE session=? AND receipt=? AND state='pending'",[self.store.id(),id.as_str()],|r|r.get(0)).sql()?;
                    result = self.approve_in(&tx, decode(&bytes)?, None)?
                }
                tx.commit().sql()?;
                json!(result)
            }
            "memory_get" => {
                let a: Version = args(call)?;
                let e = self.get_for_model(&a.id, a.revision)?;
                json!({"observation":e.visible_text(),"evidence":if e.author.session==s.binding.session_id{e.fact.evidence}else{vec![]}})
            }
            "memory_search" => {
                let q: Query = args(call)?;
                if q.before.is_some() {
                    return Err(Error::InvalidMessage);
                }
                let hits = self.search(&q.query, None, true)?;
                let mut data = vec![];
                let tx = self.db().unchecked_transaction().sql()?;
                s.guard_context(intent.revision, intent.epoch)?;
                for e in hits.entries {
                    s.note_seen(&tx, &e.id, e.revision)?;
                    data.push(json!({"id":e.id,"revision":e.revision,"title":e.fact.title,"scope":e.fact.scope}))
                }
                tx.commit().sql()?;
                json!({"topics":data,"more":hits.more})
            }
            "read_message" => {
                let mut r = s.read_message(args::<Position>(call)?.position, self.privacy)?;
                trim(&mut r);
                json!(r)
            }
            "search_history" | "get_decisions" | "get_changed_files" => {
                let op = match call.name.as_str() {
                    "get_decisions" => Lookup::Decisions,
                    "get_changed_files" => Lookup::ChangedFiles,
                    _ => Lookup::Search,
                };
                let q: Query = args(call)?;
                let mut results = s.search_history(op, &q.query, q.before, self.privacy)?;
                let mut size = 0;
                for i in 0..results.items.len() {
                    trim(&mut results.items[i]);
                    size += encode(&results.items[i])?.len() + 1;
                    if size > 28000 {
                        results.before = Some(results.items[i].position + 1);
                        results.items.truncate(i);
                        results.more = true;
                        break;
                    }
                }
                json!(results)
            }
            _ => return Err(Error::Unsupported),
        };
        self.privacy.validate_json(&value)?;
        String::from_utf8(bounded_json(&value, 32768)?).map_err(|_| Error::Protocol)
    }
}
fn trim(r: &mut crate::context::Record) {
    if r.excerpt.len() > 2048 {
        r.excerpt
            .truncate(crate::context::prefix(&r.excerpt, 2048).len());
        r.truncated = true;
    }
}
