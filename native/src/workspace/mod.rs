//! Linux workspace capability. Paths here are untrusted relative tool inputs.
//! Only an authenticated host supplies the root and the separate private store.
#[cfg(feature = "jobs")]
mod command;
use crate::policy::{Decision, Gate, Policy, Principal, Proposal, Trigger};
#[cfg(feature = "jobs")]
pub use command::job_receipt;
mod edit;
mod root;
use antigem_contract::*;
use antigem_engine::{Call, Clock, Permit, Review, Session, SessionStore, Tools};
use antigem_providers::privacy::Privacy;
pub use edit::{Applied, Boundary, Intent, private_dir};
use edit::{Edit, Journal};
use root::Root;
pub(crate) use root::check_path;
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
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RestoreArgs {
    checkpoint: ArtifactId,
    revision: String,
}
enum Task {
    #[cfg(feature = "jobs")]
    Launch(Box<crate::jobs::Launch>),
    #[cfg(feature = "jobs")]
    Job(crate::jobs::JobArgs),

    Read(ReadArgs),
    Search(SearchArgs),
    List(ListArgs),
    Patch(Edit),
}
pub struct Workspace {
    root: Root,
    binding: Binding,
    actor: ActorId,
    journal: Option<Arc<Journal>>,
    pending: Option<(Proposal, Task)>,
    gate: Gate,
    #[cfg(feature = "jobs")]
    jobs: crate::jobs::Supervisor,
    #[cfg(feature = "jobs")]
    exclusive: bool,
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
        let gate = Gate::new(Policy::default(), privacy.clone(), Default::default())?;
        let root = Root::bind(path, privacy, protected)?;
        binding.workspace = WorkspaceId::new(root.identity.clone())?;
        let journal = private
            .map(|p| Journal::open(p, &root).map(Arc::new))
            .transpose()?;
        Ok(Self {
            root,
            binding,
            actor,
            journal,
            pending: None,
            gate,
            #[cfg(feature = "jobs")]
            jobs: Default::default(),
            #[cfg(feature = "jobs")]
            exclusive: false,
            read: BTreeMap::new(),
            proposals: BTreeSet::new(),
            cancel: Arc::default(),
            write_revoked: false,
        })
    }
    pub fn configure(&mut self, policy: Policy) -> Result<()> {
        #[cfg(feature = "jobs")]
        let caps = if !policy.programs.is_empty() || policy.git.is_some() {
            command::available()
        } else {
            Default::default()
        };
        #[cfg(not(feature = "jobs"))]
        let caps = Default::default();
        let next = Gate::new(policy.clone(), self.root.privacy.clone(), caps)?;
        self.root.protect(&policy.private_paths)?;
        if policy.mode == crate::policy::Mode::ReadOnly {
            self.revoke_writes()
        }
        self.gate = next;
        self.pending = None;
        Ok(())
    }
    pub fn principal(&self) -> Principal {
        Principal::local(self.actor.clone(), self.binding.clone())
    }
    pub fn registry(&self) -> BTreeMap<String, Value> {
        let mut map = schemas(self.can_edit());
        if self.can_edit() {
            map.insert("restore_checkpoint".into(),json!({"name":"restore_checkpoint","description":"Propose restoring one journaled change against a fresh read revision.","parameters":{"type":"object","required":["checkpoint","revision"],"additionalProperties":false,"properties":{"checkpoint":{"type":"string"},"revision":{"type":"string"}}}}));
            #[cfg(feature = "jobs")]
            command::add_tools(&mut map, self.gate.policy());
        }
        map
    }
    pub fn filter(&self, event: Trigger, text: &str) -> Result<String> {
        let call = Call {
            id: CallId::new("lifecycle")?,
            name: "session".into(),
            arguments: json!({}),
        };
        self.gate.filter(event, &self.principal(), &call, text)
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
        let mut current = self.binding.clone();
        current.owner_generation = intent.binding.owner_generation;
        if intent.binding.owner_generation > self.binding.owner_generation
            || intent.root != self.root.identity
            || intent.actor != self.actor
            || intent.binding != current
        {
            return Err(Error::Denied);
        }
        let receipt = journal.receipt(id)?;
        if receipt.effect != intent.effect {
            return Err(Error::Storage);
        }
        Ok((intent, receipt))
    }
    fn prepare(&mut self, original: &Call, now: Clock) -> Result<Review> {
        let start = std::time::Instant::now();
        let proposal = self
            .gate
            .review_until(&self.principal(), original, now.unix_ms, || {
                now.unix_ms
                    .saturating_add(start.elapsed().as_millis() as u64)
            })?;
        let call = proposal.call();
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
            #[cfg(feature = "jobs")]
            "run_process" | "git" => Task::Launch(Box::new(self.propose_job(call)?)),
            #[cfg(feature = "jobs")]
            "job_status" | "read_output" | "stop_job" => {
                let job: crate::jobs::JobArgs =
                    serde_json::from_value(args).map_err(|_| Error::InvalidMessage)?;
                if call.name != "read_output" && (job.offset.is_some() || job.limit.is_some()) {
                    return Err(Error::InvalidMessage);
                }
                self.jobs.status(&self.principal(), &job.id)?;
                Task::Job(job)
            }
            "restore_checkpoint" if self.can_edit() => {
                let a: RestoreArgs =
                    serde_json::from_value(args).map_err(|_| Error::InvalidMessage)?;
                let (intent, _) = self.checkpoint(&a.checkpoint)?;
                if self.read.get(&intent.path) != Some(&a.revision) {
                    return Err(Error::RevisionConflict);
                }
                Task::Patch(Edit::restore(&self.root, &intent, &a.revision)?)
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
        #[cfg(feature = "jobs")]
        if matches!(task, Task::Patch(_)) && self.jobs.active() > 0 {
            return Err(Error::Busy);
        }
        let decision = match &task {
            Task::Patch(e) if proposal.audit().changed => {
                Review::Confirm(format!("{}\n{}", proposal.preview(), e.diff))
            }
            Task::Patch(e) => Review::Confirm(e.diff.clone()),
            #[cfg(feature = "jobs")]
            Task::Launch(plan) => {
                Review::Confirm(format!("{}\n{}", proposal.preview(), plan.preview()))
            }
            _ if proposal.decision() == Decision::Ask => {
                Review::Confirm(proposal.preview().to_string())
            }
            _ => Review::Read,
        };
        self.pending = Some((proposal, task));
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
        let (proposal, task) = self.pending.take().ok_or(Error::Denied)?;
        if permit.actor() != &self.actor
            || proposal.original() != permit.call()
            || permit.binding() != &self.binding
        {
            return Err(Error::Denied);
        }
        let now = clock();
        let call = self.gate.authorize(
            proposal,
            &self.principal(),
            permit.call(),
            permit.approved(now),
            now.unix_ms,
        )?;
        self.root.recheck()?;
        #[cfg(not(feature = "jobs"))]
        let _ = &call;
        let result = match task {
            #[cfg(feature = "jobs")]
            Task::Launch(plan) => self.execute_job(*plan, &call, permit, clock)?,
            #[cfg(feature = "jobs")]
            Task::Job(a) => match call.name.as_str() {
                "job_status" => json!(self.jobs.status(&self.principal(), &a.id)?),
                "stop_job" => {
                    self.jobs.cancel(&self.principal(), &a.id)?;
                    json!({"requested":true})
                }
                "read_output" => self.jobs.output(
                    &self.principal(),
                    &a.id,
                    a.offset.unwrap_or(0),
                    a.limit.unwrap_or(8192),
                )?,
                _ => return Err(Error::Denied),
            },
            Task::Read(a) => self.read(a)?,
            Task::Search(a) => self.search(a)?,
            Task::List(a) => self.list(a)?,
            Task::Patch(edit) => {
                #[cfg(feature = "jobs")]
                if self.jobs.active() > 0 {
                    return Err(Error::Busy);
                }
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
        let mut filtered = self.gate.filter(
            if status == Status::Success {
                Trigger::PostTool
            } else {
                Trigger::ToolFailure
            },
            &self.principal(),
            permit.call(),
            &content,
        );
        if checkpoint.is_some() {
            filtered = filtered.and_then(|s| {
                self.gate
                    .filter(Trigger::AfterPatch, &self.principal(), permit.call(), &s)
            });
        }
        let content = filtered
            .ok()
            .filter(|s| s.len() <= preview())
            .unwrap_or_else(|| "Result withheld by post-action policy".into());
        session.finish(permit, status, content.clone(), checkpoint.clone(), clock())?;
        Ok(Report {
            status,
            content,
            checkpoint,
        })
    }
}
impl Tools for Workspace {
    fn review(&mut self, c: &Call) -> Review {
        self.review_at(c, Clock::default())
    }
    fn review_at(&mut self, c: &Call, now: Clock) -> Review {
        self.pending = None;
        match self.prepare(c, now) {
            Ok(review) => review,
            Err(_) => {
                self.gate.failed_preflight();
                Review::Deny
            }
        }
    }
    fn approval_ms(&self) -> u64 {
        self.gate.policy().approval_ms
    }
    fn audit(&self) -> Option<Data> {
        let a = self.gate.log().back()?;
        Some(Data::PolicyChecked {
            revision: a.revision,
            decision: format!("{:?}", a.decision),
            rules: a.rules.clone(),
            hooks: a.hooks.clone(),
            changed: a.changed,
            reason: a.reason.into(),
        })
    }
}

/// A trusted service can prepare a separate operation only after the ordinary
/// tool policy has inspected the model arguments. Confirmation remains owned
/// by the session. The reviewer is consumed at the effect boundary.
pub struct ServiceReview {
    origin: String,
    resolved: Option<Proposal>,
    proposal: Proposal,
    preview: Option<String>,
    approval_ms: u64,
}
impl ServiceReview {
    pub fn call(&self) -> &Call {
        self.proposal.call()
    }
    pub fn describe(&mut self, preview: String) -> Result<()> {
        if preview.is_empty() || preview.len() > 65536 {
            return Err(Error::TooLarge);
        }
        self.preview = Some(preview);
        Ok(())
    }
}
impl Tools for ServiceReview {
    fn review(&mut self, call: &Call) -> Review {
        if self.proposal.original() != call {
            return Review::Deny;
        }
        if let Some(preview) = &self.preview {
            Review::Confirm(if self.proposal.audit().changed {
                format!("{}\n{preview}", self.proposal.preview())
            } else {
                preview.clone()
            })
        } else {
            Review::Deny
        }
    }
    fn approval_ms(&self) -> u64 {
        self.approval_ms
    }
    fn audit(&self) -> Option<Data> {
        let a = self.proposal.audit();
        Some(Data::PolicyChecked {
            revision: a.revision,
            decision: if self.preview.is_some() {
                "Ask"
            } else {
                "Deny"
            }
            .into(),
            rules: a
                .rules
                .iter()
                .chain(self.resolved.iter().flat_map(|p| p.audit().rules.iter()))
                .cloned()
                .collect(),
            hooks: a
                .hooks
                .iter()
                .chain(self.resolved.iter().flat_map(|p| p.audit().hooks.iter()))
                .cloned()
                .collect(),
            changed: a.changed,
            reason: a.reason.into(),
        })
    }
}
impl Workspace {
    pub fn review_service(&mut self, call: &Call, now: Clock) -> Result<ServiceReview> {
        self.review_service_from(call, "native", now)
    }
    pub fn review_service_from(
        &mut self,
        call: &Call,
        origin: &str,
        now: Clock,
    ) -> Result<ServiceReview> {
        let mut principal = self.principal();
        principal.origin = origin.to_owned();
        let proposal = self.gate.review(&principal, call, now.unix_ms)?;
        if proposal.decision() != Decision::Ask || self.cancel.load(Ordering::Acquire) {
            return Err(Error::Denied);
        }
        Ok(ServiceReview {
            origin: origin.into(),
            resolved: None,
            proposal,
            preview: None,
            approval_ms: self.approval_ms(),
        })
    }
    /// A generic caller must pass policy twice, once as the visible function
    /// and once with the final alias and flat, validated remote arguments.
    pub fn resolve_service(
        &mut self,
        review: &mut ServiceReview,
        call: &Call,
        now: Clock,
    ) -> Result<()> {
        if review.proposal.call().id != call.id || review.resolved.is_some() {
            return Err(Error::WrongBinding);
        }
        if review.proposal.call() == call {
            return Ok(());
        }
        let mut principal = self.principal();
        principal.origin = review.origin.clone();
        let proposal = self.gate.review(&principal, call, now.unix_ms)?;
        if proposal.decision() != Decision::Ask || proposal.call() != call {
            return Err(Error::Denied);
        }
        review.resolved = Some(proposal);
        Ok(())
    }
    pub fn filter_service(
        &self,
        origin: &str,
        call: &Call,
        text: &str,
        success: bool,
    ) -> Result<String> {
        let mut who = self.principal();
        who.origin = origin.into();
        self.gate.filter(
            if success {
                Trigger::PostTool
            } else {
                Trigger::ToolFailure
            },
            &who,
            call,
            text,
        )
    }
    pub fn authorize_service(
        &mut self,
        review: ServiceReview,
        permit: &Permit,
        now: Clock,
    ) -> Result<Call> {
        if review.preview.is_none()
            || permit.actor() != &self.actor
            || permit.binding() != &self.binding
            || self.cancel.load(Ordering::Acquire)
        {
            return Err(Error::Denied);
        }
        self.root.recheck()?;
        let mut who = self.principal();
        who.origin = review.origin;
        if let Some(resolved) = review.resolved {
            let original = resolved.original().clone();
            self.gate
                .authorize(resolved, &who, &original, permit.approved(now), now.unix_ms)?;
        }
        self.gate.authorize(
            review.proposal,
            &who,
            permit.call(),
            permit.approved(now),
            now.unix_ms,
        )
    }
}
