//! Linux workspace capability. Paths here are untrusted relative tool inputs.
//! Only an authenticated host supplies the root and the separate private store.
mod edit;
mod root;
use antigem_contract::*;
use antigem_engine::{Call, Clock, Permit, Review, Session, SessionStore, Tools};
use antigem_providers::privacy::Privacy;
pub use edit::{Applied, Boundary, Intent, private_dir};
use edit::{Edit, Journal};
use root::Root;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

fn preview() -> usize {
    antigem_engine::budget::Budget::process()
        .policy()
        .tools
        .preview_kib as usize
        * 1024
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadArgs {
    path: String,
    start: Option<usize>,
    end: Option<usize>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchArgs {
    text: String,
    limit: Option<usize>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListArgs {
    offset: Option<usize>,
    limit: Option<usize>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchArgs {
    path: String,
    revision: String,
    old: String,
    new: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AskArgs {
    question: String,
}

pub fn schemas(write: bool) -> BTreeMap<String, Value> {
    let mut map = BTreeMap::new();
    let mut add = |name: &str, description: &str, properties: Value, required: &[&str]| {
        map.insert(name.into(),json!({"name":name,"description":description,"parameters":{
            "type":"object","properties":properties,"additionalProperties":false,"required":required}}));
    };
    let string = json!({"type":"string"});
    let number = json!({"type":"integer","minimum":1});
    add(
        "list_files",
        "List visible relative files with a zero-based offset.",
        json!({"offset":{"type":"integer","minimum":0},"limit":number}),
        &[],
    );
    add(
        "search",
        "Literal case-sensitive text search. Results can be partial.",
        json!({"text":string,"limit":number}),
        &["text"],
    );
    add(
        "read_file",
        "Read UTF-8 text and revision. Optional line bounds are 1-based, inclusive.",
        json!({"path":string,"start":number,"end":number}),
        &["path"],
    );
    add(
        "ask_user",
        "Ask a question. A reply grants no permissions.",
        json!({"question":string}),
        &["question"],
    );
    if write {
        add(
            "apply_patch",
            "Propose one exact, unique substitution against a read revision. Only a user can approve it.",
            json!({"path":string,"revision":string,"old":string,"new":string}),
            &["path", "revision", "old", "new"],
        );
    }
    map
}
enum Task {
    Read(ReadArgs),
    Search(SearchArgs),
    List(ListArgs),
    Patch(Edit),
}
pub struct Workspace {
    root: Root,
    binding: Binding,
    actor: ActorId,
    journal: Option<Journal>,
    pending: Option<(Call, Task)>,
    read: BTreeMap<String, String>,
    proposals: BTreeSet<(String, String, String)>,
    cancel: Arc<AtomicBool>,
    write_revoked: bool,
}
pub struct Report {
    pub status: Status,
    pub content: String,
    pub checkpoint: Option<ArtifactId>,
}
impl Workspace {
    pub fn open(
        path: &Path,
        private: Option<&Path>,
        mut binding: Binding,
        actor: ActorId,
        privacy: Privacy,
        protected: Vec<String>,
    ) -> Result<Self> {
        let root = Root::bind(path, privacy, protected)?;
        binding.workspace = WorkspaceId::new(root.identity.clone())?;
        let journal = private.map(|p| Journal::open(p, &root)).transpose()?;
        Ok(Self {
            root,
            binding,
            actor,
            journal,
            pending: None,
            read: BTreeMap::new(),
            proposals: BTreeSet::new(),
            cancel: Arc::default(),
            write_revoked: false,
        })
    }
    pub fn binding(&self) -> &Binding {
        &self.binding
    }
    pub fn validate_disclosure(&self, request: &antigem_engine::Request) -> Result<()> {
        self.root.recheck()?;
        for pair in &request.pairs {
            if let Some(path) = pair.call.arguments.get("path").and_then(|v| v.as_str()) {
                self.root.parent(path)?;
            }
            self.root.privacy.require_clean(&pair.content)?;
        }
        Ok(())
    }
    pub fn can_edit(&self) -> bool {
        self.journal.is_some() && !self.write_revoked
    }
    pub fn cancel_handle(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }
    pub fn revoke_writes(&mut self) {
        self.write_revoked = true;
    }
    pub fn checkpoint(&self, id: &ArtifactId) -> Result<(Intent, Applied)> {
        let journal = self.journal.as_ref().ok_or(Error::Unavailable)?;
        let intent = journal.intent(id)?;
        if intent.root != self.root.identity
            || intent.actor != self.actor
            || intent.binding != self.binding
        {
            return Err(Error::Denied);
        }
        let receipt = journal.receipt(id)?;
        if receipt.effect != intent.effect {
            return Err(Error::Storage);
        }
        Ok((intent, receipt))
    }
    fn prepare(&mut self, call: &Call) -> Result<Review> {
        self.pending = None;
        if self.cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        self.root.privacy.validate_json(&call.arguments)?;
        if !call.arguments.is_object()
            || call
                .arguments
                .as_object()
                .unwrap()
                .values()
                .any(Value::is_null)
        {
            return Err(Error::InvalidMessage);
        }
        let args = call.arguments.clone();
        let task = match call.name.as_str() {
            "ask_user" => {
                let a: AskArgs = serde_json::from_value(args).map_err(|_| Error::InvalidMessage)?;
                if a.question.trim().is_empty() || a.question.len() > 4096 {
                    return Err(Error::InvalidMessage);
                }
                return Ok(Review::Ask(a.question));
            }
            "read_file" => {
                let a: ReadArgs =
                    serde_json::from_value(args).map_err(|_| Error::InvalidMessage)?;
                self.root.parent(&a.path)?;
                Task::Read(a)
            }
            "search" => {
                Task::Search(serde_json::from_value(args).map_err(|_| Error::InvalidMessage)?)
            }
            "list_files" => {
                Task::List(serde_json::from_value(args).map_err(|_| Error::InvalidMessage)?)
            }
            "apply_patch" if self.can_edit() => {
                let a: PatchArgs =
                    serde_json::from_value(args).map_err(|_| Error::InvalidMessage)?;
                if self.read.get(&a.path) != Some(&a.revision) {
                    return Err(Error::RevisionConflict);
                }
                let edit = Edit::prepare(&self.root, &a.path, &a.revision, &a.old, &a.new)?;
                if !self
                    .proposals
                    .insert((a.path, a.revision, root::bytes_hash(&edit.after)))
                {
                    return Err(Error::Denied);
                }
                Task::Patch(edit)
            }
            _ => return Err(Error::Denied),
        };
        let decision = match &task {
            Task::Patch(e) => Review::Confirm(e.diff.clone()),
            _ => Review::Read,
        };
        self.pending = Some((call.clone(), task));
        Ok(decision)
    }
    fn read(&mut self, a: ReadArgs) -> Result<Value> {
        let file = self.root.read(&a.path)?;
        let start = a.start.unwrap_or(1);
        let end = a.end.unwrap_or(usize::MAX);
        if start == 0 || end < start {
            return Err(Error::InvalidMessage);
        }
        let mut text = String::new();
        let mut count = 0;
        let mut truncated = false;
        for (i, line) in file.text.split_inclusive('\n').enumerate() {
            let n = i + 1;
            if n < start {
                continue;
            }
            if n > end {
                break;
            }
            if text.len() + line.len() > preview() / 2 {
                truncated = true;
                break;
            }
            text.push_str(line);
            count += 1;
        }
        if count == 0 && (start > 1 || !file.text.is_empty()) {
            return Err(if truncated {
                Error::TooLarge
            } else {
                Error::InvalidMessage
            });
        }
        self.read.insert(a.path, file.revision.clone());
        Ok(
            json!({"text":text,"revision":file.revision,"start":start,"lines":count,"truncated":truncated}),
        )
    }
    fn search(&self, a: SearchArgs) -> Result<Value> {
        let limit = a.limit.unwrap_or(30);
        if !(1..=100).contains(&limit)
            || a.text.is_empty()
            || a.text.len() > 1024
            || a.text.contains('\n')
        {
            return Err(Error::InvalidMessage);
        }
        let (files, mut partial) = self.root.files(&self.cancel)?;
        let mut result = vec![];
        let mut left = preview() - 256;
        let mut scanned = 0;
        'files: for (index, path) in files.into_iter().enumerate() {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            if scanned >= 8 << 20 || index >= 1024 {
                partial = true;
                break;
            }
            let Ok(file) = self.root.read(&path) else {
                partial = true;
                continue;
            };
            scanned += file.text.len();
            for (i, line) in file.text.lines().enumerate() {
                if line.contains(&a.text) {
                    if line.len() > 8192 {
                        partial = true;
                        continue;
                    }
                    let item = json!({"path":path,"line":i+1,"text":line});
                    let Some(rem) = left.checked_sub(item.to_string().len() + 1) else {
                        partial = true;
                        break 'files;
                    };
                    if result.len() >= limit {
                        partial = true;
                        break 'files;
                    }
                    result.push(item);
                    left = rem;
                }
            }
        }
        Ok(json!({"matches":result,"partial":partial}))
    }
    fn list(&self, a: ListArgs) -> Result<Value> {
        let limit = a.limit.unwrap_or(100);
        let offset = a.offset.unwrap_or(0);
        if !(1..=256).contains(&limit) {
            return Err(Error::InvalidMessage);
        }
        let (files, partial) = self.root.files(&self.cancel)?;
        if offset > files.len() {
            return Err(Error::InvalidMessage);
        }
        let mut page = vec![];
        let mut left = preview() - 256;
        for file in files.iter().skip(offset).take(limit) {
            let Some(rem) = left.checked_sub(json!(file).to_string().len() + 1) else {
                break;
            };
            page.push(file);
            left = rem;
        }
        let next = offset + page.len();
        Ok(json!({"files":page,"next":(next<files.len()).then_some(next),"partial":partial}))
    }
    fn execute(
        &mut self,
        permit: &Permit,
        clock: &impl Fn() -> Clock,
        observer: &mut impl FnMut(Boundary, &ArtifactId) -> Result<()>,
    ) -> Result<(Value, Option<ArtifactId>)> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let (call, task) = self.pending.take().ok_or(Error::Denied)?;
        if permit.actor() != &self.actor
            || &call != permit.call()
            || permit.binding() != &self.binding
        {
            return Err(Error::Denied);
        }
        let result = match task {
            Task::Read(a) => self.read(a)?,
            Task::Search(a) => self.search(a)?,
            Task::List(a) => self.list(a)?,
            Task::Patch(edit) => {
                if !self.can_edit() {
                    return Err(Error::Denied);
                }
                let record = self.journal.as_ref().ok_or(Error::Denied)?.apply(
                    &self.root,
                    &edit,
                    permit,
                    observer,
                    clock,
                    &self.cancel,
                )?;
                self.read.remove(&edit.path);
                return Ok((
                    json!({"status":"applied","revision":record.after_revision}),
                    Some(record.checkpoint),
                ));
            }
        };
        Ok((result, None))
    }
    pub fn perform<S: SessionStore>(
        &mut self,
        session: &mut Session<S>,
        clock: impl Fn() -> Clock,
    ) -> Result<Report> {
        self.perform_observed(session, clock, |_, _| Ok(()))
    }
    pub fn perform_observed<S: SessionStore>(
        &mut self,
        session: &mut Session<S>,
        clock: impl Fn() -> Clock,
        mut observer: impl FnMut(Boundary, &ArtifactId) -> Result<()>,
    ) -> Result<Report> {
        let _lease = session.store().budget().reserve(
            antigem_engine::budget::Kind::Tool,
            Some(&self.binding.session_id),
            5 << 20,
        )?;
        let permit = session.begin(clock())?;
        let (status, content, checkpoint) = match self.execute(&permit, &clock, &mut observer) {
            Ok((v, checkpoint)) => {
                let body = v.to_string();
                if body.len() > preview() {
                    (
                        Status::Invalid,
                        "result too large, narrow the range".into(),
                        None,
                    )
                } else {
                    (Status::Success, body, checkpoint)
                }
            }
            Err(e) => {
                let status = match e {
                    Error::DeliveryUnknown => Status::Uncertain,
                    Error::Cancelled => Status::Cancelled,
                    Error::Denied | Error::RevisionConflict | Error::Expired => Status::Blocked,
                    Error::TooLarge | Error::InvalidMessage => Status::Invalid,
                    _ => Status::Failed,
                };
                (status, e.to_string(), None)
            }
        };
        session.finish(permit, status, content.clone(), checkpoint.clone(), clock())?;
        Ok(Report {
            status,
            content,
            checkpoint,
        })
    }
}
impl Tools for Workspace {
    fn review(&mut self, call: &Call) -> Review {
        self.prepare(call).unwrap_or(Review::Deny)
    }
}
