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

pub const FILE_TOOL_BYTES: u64 = 5 << 20;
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
    workflow: bool,
    child_role: Option<RequestId>,
    grants: Option<std::rc::Rc<dyn Fn() -> Result<()>>>,
}
pub struct Report {
    pub status: Status,
    pub content: String,
    pub checkpoint: Option<ArtifactId>,
}
impl Workspace {
    pub fn identity(path: &Path) -> Result<WorkspaceId> {
        Self::directory_identity(&root::directory(path)?)
    }
    pub fn directory_identity(file: &std::fs::File) -> Result<WorkspaceId> {
        WorkspaceId::new(root::root_id(file)?)
    }
    /// Obtain a protected snapshot for an explicitly allowlisted ACP read.
    /// The caller must separately review the exact bytes before disclosure.
    pub fn editor_text(
        root: &Path,
        expected: &WorkspaceId,
        relative: &str,
        guard: Privacy,
    ) -> Result<String> {
        let source = Root::bind(root, guard, vec![])?;
        if source.identity != expected.as_str() {
            return Err(Error::WrongBinding);
        }
        let snap = source.read(relative)?;
        source.recheck()?;
        Ok(snap.text)
    }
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
            workflow: false,
            child_role: None,
            grants: None,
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
    /// Attach the hosting scope's revocation check before the first action.
    /// All action paths, including workflow steps, re-enter this guard.
    pub fn attach_grants(
        &mut self,
        hooks: Vec<crate::policy::Hook>,
        check: impl Fn() -> Result<()> + 'static,
    ) -> Result<()> {
        if self.grants.is_some() {
            return Err(Error::RequestConflict);
        }
        check()?;
        self.gate.add_reviewed_hooks(hooks)?;
        self.grants = Some(std::rc::Rc::new(check));
        Ok(())
    }
    pub fn policy(&self) -> &Policy {
        self.gate.policy()
    }
    pub fn uses(&self) -> crate::policy::Uses {
        self.gate.uses()
    }
    pub fn share_uses(&mut self, uses: crate::policy::Uses) -> Result<()> {
        self.gate.share_uses(uses)
    }
    pub fn grant_check(&self) -> std::rc::Rc<dyn Fn() -> Result<()>> {
        self.grants
            .clone()
            .unwrap_or_else(|| std::rc::Rc::new(|| Ok(())))
    }
    pub fn check_grants(&self) -> Result<()> {
        if let Some(guard) = &self.grants {
            guard()?
        }
        Ok(())
    }
    pub fn for_child(mut self, role: RequestId) -> Result<Self> {
        if self.child_role.is_some()
            || self.workflow
            || self.pending.is_some()
            || !self.gate.log().is_empty()
        {
            return Err(Error::Busy);
        }
        self.child_role = Some(role);
        Ok(self)
    }
    pub fn principal(&self) -> Principal {
        let mut who = Principal::local(self.actor.clone(), self.binding.clone());
        if let Some(role) = &self.child_role {
            who.role = role.as_str().to_owned();
        }
        who.origin = self.service_origin("native");
        who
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
        self.check_grants()?;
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
    /// Apply the local project exclusions before consulting an editor. An
    /// unsaved document may have no leaf on disk. Existing aliases, links
    /// and special files are ineligible even when offered by the client.
    pub fn editor_path(&self, path: &str) -> Result<std::path::PathBuf> {
        use rustix::fs::{AtFlags, FileType, statat};
        self.check_grants()?;
        let dir = self.root.parent(path)?;
        let name = path.rsplit('/').next().ok_or(Error::Denied)?;
        match statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat)
                if stat.st_nlink == 1
                    && FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile => {}
            Err(rustix::io::Errno::NOENT) => {}
            _ => return Err(Error::Denied),
        }
        Ok(self.root.path.join(path))
    }
    pub fn validate_disclosure(&self, request: &antigem_engine::Request) -> Result<()> {
        self.check_grants()?;
        self.root.recheck()?;
        for pair in &request.pairs {
            if let Some(path) = pair.call.arguments.get("path").and_then(|v| v.as_str()) {
                self.root.parent(path)?;
            }
            self.root.privacy.require_clean(&pair.content)?;
        }
        Ok(())
    }
    /// A standard editor diff is only available while the exact reviewed
    /// base still exists. Larger files retain the ordinary bounded preview.
    pub fn pending_diff(&self, limit: usize) -> Result<Option<(String, String, String)>> {
        self.check_grants()?;
        let Some((_, Task::Patch(edit))) = &self.pending else {
            return Ok(None);
        };
        let before = self.root.read(&edit.path)?;
        if before.revision != edit.revision {
            return Err(Error::RevisionConflict);
        }
        if before.text.len() + edit.after.len() > limit.min(65536) {
            return Ok(None);
        }
        Ok(Some((edit.path.clone(), before.text, edit.after.clone())))
    }
    pub fn pending_write_path(&self) -> Option<&str> {
        match &self.pending {
            Some((_, Task::Patch(edit))) => Some(&edit.path),
            _ => None,
        }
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
        self.check_grants()?;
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
    fn read_at(root: &Root, a: ReadArgs) -> Result<Value> {
        let file = root.read(&a.path)?;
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
        Ok(
            json!({"text":text,"revision":file.revision,"start":start,"lines":count,"truncated":truncated}),
        )
    }
    fn search_at(root: &Root, cancel: &AtomicBool, a: SearchArgs) -> Result<Value> {
        let limit = a.limit.unwrap_or(30);
        if !(1..=100).contains(&limit)
            || a.text.is_empty()
            || a.text.len() > 1024
            || a.text.contains('\n')
        {
            return Err(Error::InvalidMessage);
        }
        let (files, mut partial) = root.files(cancel)?;
        let mut result = vec![];
        let mut left = preview() - 256;
        let mut scanned = 0;
        'files: for (index, path) in files.into_iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            if scanned >= 8 << 20 || index >= 1024 {
                partial = true;
                break;
            }
            let Ok(file) = root.read(&path) else {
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
    fn list_at(root: &Root, cancel: &AtomicBool, a: ListArgs) -> Result<Value> {
        let limit = a.limit.unwrap_or(100);
        let offset = a.offset.unwrap_or(0);
        if !(1..=256).contains(&limit) {
            return Err(Error::InvalidMessage);
        }
        let (files, partial) = root.files(cancel)?;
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
        self.check_grants()?;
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
            Task::Read(a) => {
                let path = a.path.clone();
                let value = Self::read_at(&self.root, a)?;
                self.remember_read(path, &value)?;
                value
            }
            Task::Search(a) => Self::search_at(&self.root, &self.cancel, a)?,
            Task::List(a) => Self::list_at(&self.root, &self.cancel, a)?,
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
            FILE_TOOL_BYTES,
        )?;
        let permit = session.begin(clock())?;
        let outcome = self.execute(&permit, &clock, &mut observer);
        let report = self.tool_report(permit.call(), outcome);
        session.finish(
            permit,
            report.status,
            report.content.clone(),
            report.checkpoint.clone(),
            clock(),
        )?;
        Ok(report)
    }
    pub fn perform_step(
        &mut self,
        step: &antigem_engine::steps::StepPermit<'_>,
        clock: impl Fn() -> Clock,
    ) -> Result<Report> {
        if !self.workflow {
            return Err(Error::Denied);
        }
        let permit = step.permit();
        if !matches!(
            permit.call().name.as_str(),
            "read_file" | "list_files" | "search" | "apply_patch" | "restore_checkpoint"
        ) {
            return Err(Error::Denied);
        }
        let _lease = antigem_engine::budget::Budget::process().reserve(
            antigem_engine::budget::Kind::Tool,
            Some(&self.binding.session_id),
            FILE_TOOL_BYTES,
        )?;
        let result = self.execute(permit, &clock, &mut |_, _| Ok(()));
        Ok(self.tool_report(permit.call(), result))
    }
    fn tool_report(&self, call: &Call, outcome: Result<(Value, Option<ArtifactId>)>) -> Report {
        let (status, content, checkpoint) = match outcome {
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
            call,
            &content,
        );
        if checkpoint.is_some() {
            filtered = filtered.and_then(|s| {
                self.gate
                    .filter(Trigger::AfterPatch, &self.principal(), call, &s)
            });
        }
        let content = filtered
            .ok()
            .filter(|s| s.len() <= preview())
            .unwrap_or_else(|| "Result withheld by post-action policy".into());
        Report {
            status,
            content,
            checkpoint,
        }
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
    fn service_origin(&self, origin: &str) -> String {
        let origin = if self.workflow && origin != "workflow" {
            format!("workflow:{origin}")
        } else {
            origin.to_owned()
        };
        if self.child_role.is_some() {
            format!("child:{origin}")
        } else {
            origin
        }
    }
    pub fn enter_workflow(&mut self, permit: &Permit, now: Clock) -> Result<WorkflowScope<'_>> {
        if self.workflow
            || permit.actor() != &self.actor
            || permit.binding() != &self.binding
            || !permit.approved(now)
            || permit.call().name != "execute_workflow"
        {
            return Err(Error::Denied);
        }
        self.workflow = true;
        Ok(WorkflowScope(self))
    }
    pub fn review_service(&mut self, call: &Call, now: Clock) -> Result<ServiceReview> {
        self.review_service_from(call, "native", now)
    }
    pub fn review_service_from(
        &mut self,
        call: &Call,
        origin: &str,
        now: Clock,
    ) -> Result<ServiceReview> {
        self.check_grants()?;
        let mut principal = self.principal();
        principal.origin = self.service_origin(origin);
        let proposal = self.gate.review(&principal, call, now.unix_ms)?;
        if proposal.decision() != Decision::Ask || self.cancel.load(Ordering::Acquire) {
            return Err(Error::Denied);
        }
        Ok(ServiceReview {
            origin: principal.origin,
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
        self.check_grants()?;
        if review.proposal.call().id != call.id || review.resolved.is_some() {
            return Err(Error::WrongBinding);
        }
        if review.proposal.call() == call {
            return Ok(());
        }
        let mut principal = self.principal();
        principal.origin = review.origin.clone();
        let proposal = self.gate.review(&principal, call, now.unix_ms)?;
        // The editor callback still requires its own approval. A normal
        // project read may already be allowed by the inner native policy.
        let outer = review.proposal.call();
        let editor_read = review.origin == "editor:native"
            && outer.name == "client_read_file"
            && call.name == "read_file"
            && call.arguments == outer.arguments
            && proposal.decision() == Decision::Allow;
        if (!editor_read && proposal.decision() != Decision::Ask) || proposal.call() != call {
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
        self.check_grants()?;
        let mut who = self.principal();
        who.origin = self.service_origin(origin);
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
        self.check_grants()?;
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

/// Work sent to a bounded read worker. No journal, mutation API, process
/// supervisor or ambient path handle is exposed to the workflow interpreter.
enum FileTask {
    Read(ReadArgs),
    Search(SearchArgs),
    List(ListArgs),
}
pub struct PreparedRead {
    root: Root,
    cancel: Arc<AtomicBool>,
    task: FileTask,
    binding: Binding,
    call: Call,
    _lease: antigem_engine::budget::Lease,
}
pub struct ReadResult {
    binding: Binding,
    call: Call,
    path: Option<String>,
    value: Result<Value>,
    _lease: antigem_engine::budget::Lease,
}
impl PreparedRead {
    pub fn run(self) -> ReadResult {
        let mut path = None;
        let value = self.root.recheck().and_then(|_| {
            if self.cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            match self.task {
                FileTask::Read(a) => {
                    path = Some(a.path.clone());
                    Workspace::read_at(&self.root, a)
                }
                FileTask::Search(a) => Workspace::search_at(&self.root, &self.cancel, a),
                FileTask::List(a) => Workspace::list_at(&self.root, &self.cancel, a),
            }
        });
        ReadResult {
            binding: self.binding,
            call: self.call,
            path,
            value,
            _lease: self._lease,
        }
    }
}
impl Workspace {
    fn remember_read(&mut self, path: String, data: &Value) -> Result<()> {
        let rev = data["revision"].as_str().ok_or(Error::Protocol)?;
        if self.read.len() >= 4096 && !self.read.contains_key(&path) {
            return Err(Error::Budget);
        }
        self.read.insert(path, rev.into());
        Ok(())
    }
    pub fn prepare_read_step(
        &mut self,
        step: &antigem_engine::steps::StepPermit<'_>,
        now: Clock,
    ) -> Result<PreparedRead> {
        self.check_grants()?;
        if !self.workflow {
            return Err(Error::Denied);
        }
        self.prepare_read(
            step.permit(),
            now,
            &antigem_engine::budget::Budget::process(),
        )
    }
    pub fn prepare_read(
        &mut self,
        permit: &Permit,
        now: Clock,
        pool: &antigem_engine::budget::Budget,
    ) -> Result<PreparedRead> {
        self.check_grants()?;
        let (proposal, task) = self.pending.take().ok_or(Error::Denied)?;
        let task = match task {
            Task::Read(a) => FileTask::Read(a),
            Task::Search(a) => FileTask::Search(a),
            Task::List(a) => FileTask::List(a),
            _ => return Err(Error::Denied),
        };
        if permit.actor() != &self.actor
            || permit.binding() != &self.binding
            || self.cancel.load(Ordering::Acquire)
        {
            return Err(Error::Denied);
        }
        let actual = self.gate.authorize(
            proposal,
            &self.principal(),
            permit.call(),
            permit.approved(now),
            now.unix_ms,
        )?;
        let lease = pool.reserve(
            antigem_engine::budget::Kind::Tool,
            Some(&self.binding.session_id),
            FILE_TOOL_BYTES,
        )?;
        Ok(PreparedRead {
            root: self.root.try_clone()?,
            task,
            cancel: self.cancel.clone(),
            binding: self.binding.clone(),
            call: actual,
            _lease: lease,
        })
    }
    pub fn accept_read(&mut self, result: ReadResult) -> Result<Report> {
        self.check_grants()?;
        if self.binding != result.binding {
            return Err(Error::WrongBinding);
        }
        self.root.recheck()?;
        if self.cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        if let (Some(path), Ok(value)) = (result.path, result.value.as_ref()) {
            self.remember_read(path, value)?
        }
        Ok(self.tool_report(&result.call, result.value.map(|v| (v, None))))
    }
}

/// Scope the policy view to this parent while retaining all native and service
/// restrictions. Dropping a cancelled task restores the original principal.
pub struct WorkflowScope<'a>(&'a mut Workspace);
impl std::ops::Deref for WorkflowScope<'_> {
    type Target = Workspace;
    fn deref(&self) -> &Workspace {
        self.0
    }
}
impl std::ops::DerefMut for WorkflowScope<'_> {
    fn deref_mut(&mut self) -> &mut Workspace {
        self.0
    }
}
impl Drop for WorkflowScope<'_> {
    fn drop(&mut self) {
        self.0.pending = None;
        self.0.workflow = false
    }
}
