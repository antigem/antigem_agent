//! Shared policy for host-owned effects. A model can propose arguments;
//! principal, program registry, generation and consent come from the host.
use antigem_contract::*;
use antigem_engine::Call;
use antigem_providers::privacy::Privacy;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    ReadOnly,
    #[default]
    Ask,
    Trusted,
    Custom,
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Isolation {
    #[default]
    Required,
    TrustedProcess,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Program {
    pub executable: String,
    pub sha256: String,
    pub arguments: Vec<Vec<String>>,
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
    #[serde(default)]
    pub isolation: Isolation,
    #[serde(default)]
    pub read_only: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Allow,
    Ask,
    Deny,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    Submit,
    Prepare,
    PreTool,
    BeforePatch,
    BeforeCommand,
    Approval,
    PostTool,
    ToolFailure,
    AfterPatch,
    JobFinished,
    Cancel,
    Finish,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Selector {
    pub actor: Option<ActorId>,
    pub host: Option<HostId>,
    pub workspace: Option<WorkspaceId>,
    pub account: Option<AccountId>,
    pub tool: Option<String>,
    pub program: Option<String>,
    pub path_prefix: Option<String>,
    pub arguments: Option<Vec<String>>,
    pub origin: Option<String>,
    pub role: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub id: RequestId,
    #[serde(default)]
    pub when: Selector,
    pub decision: Decision,
    pub expires_ms: Option<u64>,
    pub max_uses: Option<u32>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Observe,
    Ask,
    Deny,
    Replace { field: String, value: Value },
    Redact { literal: String },
    AppendInstruction { text: String },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hook {
    pub id: RequestId,
    pub event: Trigger,
    pub priority: i32,
    #[serde(default)]
    pub when: Selector,
    pub action: Action,
    #[serde(default)]
    pub optional: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    pub revision: u64,
    pub mode: Mode,
    pub approval_ms: u64,
    pub private_paths: Vec<String>,
    pub rules: Vec<Rule>,
    pub hooks: Vec<Hook>,
    pub programs: BTreeMap<String, Program>,
    pub git: Option<Program>,
    pub job_timeout_ms: u64,
    pub job_slots: usize,
    pub manual_stop: bool,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            revision: 1,
            mode: Mode::Ask,
            approval_ms: 60000,
            private_paths: vec![],
            rules: vec![],
            hooks: vec![],
            programs: BTreeMap::new(),
            git: None,
            job_timeout_ms: 120000,
            job_slots: 2,
            manual_stop: true,
        }
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProcessArgs {
    pub program: String,
    pub args: Vec<String>,
    #[serde(default)]
    pub environment: Vec<String>,
    pub timeout_ms: Option<u64>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GitArgs {
    pub operation: String,
    pub path: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Principal {
    pub actor: ActorId,
    pub binding: Binding,
    pub origin: String,
    pub role: String,
}
impl Principal {
    pub fn local(actor: ActorId, binding: Binding) -> Self {
        Self {
            actor,
            binding,
            origin: "native".into(),
            role: "coding".into(),
        }
    }
}
fn under(path: &str, base: &str) -> bool {
    path == base
        || path
            .strip_prefix(base)
            .is_some_and(|rest| rest.starts_with('/'))
}
impl Selector {
    fn matches(&self, who: &Principal, call: &Call) -> bool {
        let a = &call.arguments;
        self.actor.as_ref().is_none_or(|v| *v == who.actor)
            && self.host.as_ref().is_none_or(|v| *v == who.binding.host)
            && self
                .workspace
                .as_ref()
                .is_none_or(|v| *v == who.binding.workspace)
            && self
                .account
                .as_ref()
                .is_none_or(|v| *v == who.binding.account)
            && self.tool.as_ref().is_none_or(|v| *v == call.name)
            && self.program.as_ref().is_none_or(|v| a["program"] == **v)
            && self
                .path_prefix
                .as_ref()
                .is_none_or(|v| a["path"].as_str().is_some_and(|p| under(p, v)))
            && self
                .arguments
                .as_ref()
                .is_none_or(|v| a["args"] == json!(v))
            && self.origin.as_ref().is_none_or(|v| {
                let origin = who.origin.strip_prefix("child:").unwrap_or(&who.origin);
                *v == who.origin
                    || v == origin
                    || origin
                        .strip_prefix("editor:")
                        .is_some_and(|base| v == "editor" || v == base)
                    || v == "child" && who.origin.starts_with("child:")
                    || origin
                        .strip_prefix("workflow:")
                        .is_some_and(|base| v == "workflow" || v == base)
            })
            && self.role.as_ref().is_none_or(|v| *v == who.role)
    }
}
#[derive(Debug, Serialize, Clone)]
pub struct Audit {
    pub call: CallId,
    pub revision: u64,
    pub decision: Decision,
    pub reason: &'static str,
    pub rules: Vec<RequestId>,
    pub hooks: Vec<RequestId>,
    pub changed: bool,
}
pub struct Proposal {
    original: Call,
    actual: Call,
    principal: Principal,
    revision: u64,
    deadline: u64,
    uses: Vec<RequestId>,
    audit: Audit,
}
impl Proposal {
    pub fn call(&self) -> &Call {
        &self.actual
    }
    pub fn original(&self) -> &Call {
        &self.original
    }
    pub fn decision(&self) -> Decision {
        self.audit.decision
    }
    pub fn audit(&self) -> &Audit {
        &self.audit
    }
    pub fn preview(&self) -> Value {
        json!({"host":self.principal.binding.host,"workspace":self.principal.binding.workspace,"actor":self.principal.actor,
            "original":self.original,"effective":self.actual,"policy":self.audit,"expiresMonotonicMs":self.deadline})
    }
}
#[derive(Clone, Copy, Default)]
pub struct Capabilities {
    pub process: bool,
    pub sandbox: bool,
    pub git: bool,
}
/// All work under a policy revision shares the same bounded-use grants.
#[derive(Clone, Default)]
pub struct Uses(std::sync::Arc<std::sync::Mutex<BTreeMap<RequestId, u32>>>);
impl Uses {
    fn read(&self) -> std::sync::MutexGuard<'_, BTreeMap<RequestId, u32>> {
        self.0.lock().unwrap_or_else(|poison| poison.into_inner())
    }
}
pub struct Gate {
    policy: Policy,
    privacy: Privacy,
    capabilities: Capabilities,
    hooks: BTreeMap<Trigger, Vec<usize>>,
    counts: Uses,
    log: VecDeque<Audit>,
}
fn banned_program(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
    matches!(
        name.as_str(),
        "rm" | "unlink"
            | "shred"
            | "rmdir"
            | "mv"
            | "dd"
            | "mkfs"
            | "chmod"
            | "chown"
            | "sudo"
            | "su"
            | "doas"
            | "env"
            | "xargs"
            | "find"
            | "exec"
            | "curl"
            | "wget"
            | "ssh"
            | "scp"
            | "nc"
            | "netcat"
            | "bash"
            | "sh"
            | "zsh"
            | "dash"
            | "fish"
            | "cmd"
            | "powershell"
            | "pwsh"
            | "busybox"
            | "git"
            | "node"
            | "perl"
            | "ruby"
            | "lua"
            | "eval"
            | "npx"
            | "npm"
            | "pnpm"
            | "bwrap"
            | "unshare"
            | "setsid"
            | "nohup"
    ) || name.starts_with("python")
        || name.starts_with("mkfs.")
}
fn safe_arg(arg: &str) -> bool {
    !arg.trim().is_empty()
        && arg.len() <= 4096
        && !arg.chars().any(char::is_control)
        && !arg.contains([';', '|', '&', '>', '<', '$', '`', '*', '?', '\\'])
        && !arg.contains("://")
        && !arg.starts_with(['~', '/', '@'])
        && !arg.contains("=/")
        && !arg
            .split('/')
            .any(|v| v == ".." || v.starts_with('.') && v != ".")
        && !matches!(
            arg,
            "-c" | "--exec"
                | "--eval"
                | "--config"
                | "--force"
                | "--delete"
                | "--recursive"
                | "--upload"
                | "--output"
                | "--install"
                | "push"
                | "publish"
                | "install"
                | "clean"
                | "reset"
        )
}
fn env_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        && ![
            "LD_", "DYLD_", "RUSTC", "GIT_", "SSH_", "BASH", "PYTHON", "NODE_", "CARGO_",
        ]
        .iter()
        .any(|prefix| s.starts_with(prefix))
        && ![
            "KEY",
            "TOKEN",
            "SECRET",
            "PASSWORD",
            "CREDENTIAL",
            "AUTH",
            "PROXY",
            "PATH",
        ]
        .iter()
        .any(|v| s.contains(v))
        && !matches!(s, "ENV" | "HOME" | "IFS" | "SHELL" | "TMPDIR")
}
impl Policy {
    pub fn validate(&self, privacy: &Privacy) -> Result<()> {
        if self.revision == 0
            || !(1..=60000).contains(&self.approval_ms)
            || !(1..=3600000).contains(&self.job_timeout_ms)
            || !(1..=8).contains(&self.job_slots)
            || self.rules.len() > 256
            || self.hooks.len() > 128
            || self.programs.len() > 64
            || self.private_paths.len() > 128
        {
            return Err(Error::InvalidMessage);
        }
        if self.private_paths.iter().any(|s| {
            s.is_empty() || s.len() > 2048 || s.split('/').any(|c| matches!(c, "" | "." | ".."))
        }) {
            return Err(Error::InvalidMessage);
        }
        let mut ids = BTreeSet::new();
        for r in &self.rules {
            if !ids.insert(&r.id) || r.max_uses == Some(0) {
                return Err(Error::RequestConflict);
            }
        }
        for h in &self.hooks {
            if !ids.insert(&h.id) {
                return Err(Error::RequestConflict);
            }
            if matches!(
                h.event,
                Trigger::PreTool
                    | Trigger::BeforePatch
                    | Trigger::BeforeCommand
                    | Trigger::Approval
            ) && !matches!(
                h.action,
                Action::Replace { .. } | Action::Ask | Action::Observe | Action::Deny
            ) {
                return Err(Error::Unsupported);
            }
            if !matches!(
                h.event,
                Trigger::PreTool
                    | Trigger::BeforePatch
                    | Trigger::BeforeCommand
                    | Trigger::Approval
            ) && matches!(h.action, Action::Ask)
            {
                return Err(Error::Unsupported);
            }
            if h.optional && !matches!(h.action, Action::Observe) {
                return Err(Error::Denied);
            }
            match &h.action {
                Action::Replace { field, .. }
                    if !matches!(
                        h.event,
                        Trigger::PreTool | Trigger::BeforePatch | Trigger::BeforeCommand
                    ) || !matches!(
                        field.as_str(),
                        "args"
                            | "path"
                            | "start"
                            | "end"
                            | "limit"
                            | "old"
                            | "new"
                            | "text"
                            | "timeout_ms"
                    ) =>
                {
                    return Err(Error::Denied);
                }
                Action::AppendInstruction { text }
                    if !matches!(h.event, Trigger::Submit | Trigger::Prepare)
                        || text.len() > 4096 =>
                {
                    return Err(Error::Denied);
                }
                Action::Redact { literal } if literal.is_empty() || literal.len() > 4096 => {
                    return Err(Error::InvalidMessage);
                }
                _ => {}
            }
        }
        for (name, p) in &self.programs {
            RequestId::new(name)?;
            if p.arguments.is_empty() || p.arguments.len() > 128 || banned_program(&p.executable) {
                return Err(Error::Denied);
            }
        }
        for p in self.programs.values().chain(self.git.iter()) {
            if (p.isolation == Isolation::TrustedProcess
                && !matches!(self.mode, Mode::Trusted | Mode::Custom))
                || !p.executable.starts_with('/')
                || p.executable.contains("/../")
                || p.executable.len() > 2048
                || p.sha256.len() != 64
                || !p.sha256.bytes().all(|b| b.is_ascii_hexdigit())
                || p.environment.iter().any(|(name, value)| {
                    !env_name(name) || value.len() > 1024 || value.chars().any(char::is_control)
                })
            {
                return Err(Error::Denied);
            }
        }
        let raw = encode(self)?;
        privacy.validate_json(&serde_json::from_slice(&raw).map_err(|_| Error::InvalidMessage)?)
    }
}
impl Gate {
    pub fn new(policy: Policy, privacy: Privacy, capabilities: Capabilities) -> Result<Self> {
        policy.validate(&privacy)?;
        let mut hooks = BTreeMap::<Trigger, Vec<usize>>::new();
        for (index, h) in policy.hooks.iter().enumerate() {
            hooks.entry(h.event).or_default().push(index)
        }
        for items in hooks.values_mut() {
            items.sort_by_key(|i| policy.hooks[*i].priority)
        }
        Ok(Self {
            policy,
            privacy,
            capabilities,
            hooks,
            counts: Uses::default(),
            log: VecDeque::new(),
        })
    }
    pub fn add_reviewed_hooks(&mut self, hooks: Vec<Hook>) -> Result<()> {
        if hooks.is_empty() {
            return Ok(());
        }
        if !self.log.is_empty() || !self.counts.read().is_empty() {
            return Err(Error::Busy);
        }
        let mut policy = self.policy.clone();
        policy.hooks.extend(hooks);
        policy.revision = policy.revision.checked_add(1).ok_or(Error::Budget)?;
        *self = Self::new(policy, self.privacy.clone(), self.capabilities)?;
        Ok(())
    }
    pub fn uses(&self) -> Uses {
        self.counts.clone()
    }
    #[cfg(target_os = "linux")]
    pub(crate) fn share_uses(&mut self, uses: Uses) -> Result<()> {
        if !self.log.is_empty() || !self.counts.read().is_empty() {
            return Err(Error::Busy);
        }
        self.counts = uses;
        Ok(())
    }
    pub fn policy(&self) -> &Policy {
        &self.policy
    }
    pub fn revoke(&mut self) {
        self.policy.revision = self.policy.revision.saturating_add(1);
        self.policy.mode = Mode::ReadOnly;
        self.capabilities = Capabilities::default();
    }
    #[cfg(target_os = "linux")]
    pub(crate) fn failed_preflight(&mut self) {
        if let Some(last) = self.log.back_mut() {
            if last.decision != Decision::Deny {
                last.decision = Decision::Deny;
                last.reason = "preflight";
            }
        }
    }
    pub fn log(&self) -> &VecDeque<Audit> {
        &self.log
    }
    fn log_entry(&mut self, entry: Audit) {
        if self.log.len() >= 128 {
            self.log.pop_front();
        }
        self.log.push_back(entry)
    }
    fn hard(&self, c: &Call) -> Result<Decision> {
        self.privacy.validate_json(&c.arguments)?;
        if !c.arguments.is_object()
            || c.arguments
                .as_object()
                .unwrap()
                .values()
                .any(Value::is_null)
            || encode(c)?.len() > 128 << 10
        {
            return Err(Error::InvalidMessage);
        }
        if let Some(path) = c.arguments["path"].as_str() {
            if self.policy.private_paths.iter().any(|p| under(path, p)) {
                return Err(Error::Denied);
            }
            #[cfg(target_os = "linux")]
            crate::workspace::check_path(path)?;
            #[cfg(not(target_os = "linux"))]
            return Err(Error::Unsupported);
        }
        let access = match c.name.as_str() {
            "ask_user" | "list_files" | "read_file" | "search" | "job_status" | "read_output" => {
                Decision::Allow
            }
            "apply_patch" | "restore_checkpoint" => Decision::Ask,
            "stop_job" if self.policy.manual_stop => Decision::Ask,
            "run_process" if self.capabilities.process => {
                let a: ProcessArgs = serde_json::from_value(c.arguments.clone())
                    .map_err(|_| Error::InvalidMessage)?;
                let p = self.policy.programs.get(&a.program).ok_or(Error::Denied)?;
                if p.isolation == Isolation::Required && !self.capabilities.sandbox {
                    return Err(Error::Unsupported);
                }
                if a.args.len() > 128
                    || !a.args.iter().all(|s| safe_arg(s))
                    || !p.arguments.contains(&a.args)
                    || a.environment.iter().any(|e| !p.environment.contains_key(e))
                    || a.environment.len() > 32
                    || a.timeout_ms
                        .is_some_and(|ms| ms == 0 || ms > self.policy.job_timeout_ms)
                {
                    return Err(Error::Denied);
                }
                Decision::Ask
            }
            "git" if self.capabilities.git => {
                let git = self.policy.git.as_ref().ok_or(Error::Denied)?;
                if git.isolation == Isolation::Required && !self.capabilities.sandbox {
                    return Err(Error::Unsupported);
                }
                let a: GitArgs = serde_json::from_value(c.arguments.clone())
                    .map_err(|_| Error::InvalidMessage)?;
                if !matches!(
                    (a.operation.as_str(), a.path.is_some()),
                    ("status" | "log", false) | ("diff" | "blame" | "stage" | "unstage", true)
                ) {
                    return Err(Error::Denied);
                }
                Decision::Ask
            }
            "search_tools" | "describe_tools" | "call_tool" | "antigem_tool_search" => {
                Decision::Ask
            }
            name if name.starts_with("mcp_") => Decision::Ask,
            "client_read_file" | "client_apply_patch" | "client_terminal" | "update_plan" => {
                Decision::Ask
            }
            "generate_image" | "edit_image" | "view_image" => Decision::Ask,
            "agents_list" | "agent_spawn" | "agent_wait" | "agent_send" | "agent_cancel"
            | "agent_status" | "agent_result" => Decision::Ask,
            "execute_workflow" | "search_skills" | "load_skill" => Decision::Ask,
            "memory_propose" | "memory_correct" | "memory_search" | "memory_get"
            | "search_history" | "get_decisions" | "get_changed_files" | "read_message" => {
                Decision::Ask
            }
            _ => return Err(Error::Unsupported),
        };
        if self.policy.mode == Mode::ReadOnly && access != Decision::Allow {
            return Err(Error::Denied);
        }
        Ok(access)
    }
    fn rules(
        &self,
        who: &Principal,
        call: &Call,
        now: u64,
        check: &mut Audit,
    ) -> Result<Vec<RequestId>> {
        let mut uses = vec![];
        for r in &self.policy.rules {
            if r.when.matches(who, call) {
                if !check.rules.contains(&r.id) {
                    check.rules.push(r.id.clone());
                }
                if r.expires_ms.is_some_and(|until| now >= until)
                    || r.max_uses.is_some_and(|n| {
                        self.counts.read().get(&r.id).copied().unwrap_or_default() >= n
                    })
                {
                    return Err(Error::Expired);
                }
                check.decision = check.decision.max(r.decision);
                if check.decision == Decision::Deny {
                    return Err(Error::Denied);
                }
                uses.push(r.id.clone());
            }
        }
        if self.policy.mode == Mode::Custom && uses.is_empty() {
            return Err(Error::Denied);
        }
        Ok(uses)
    }
    pub fn review(&mut self, who: &Principal, call: &Call, now: u64) -> Result<Proposal> {
        self.review_until(who, call, now, || now)
    }
    pub fn review_until(
        &mut self,
        who: &Principal,
        call: &Call,
        now: u64,
        clock: impl Fn() -> u64,
    ) -> Result<Proposal> {
        let mut audit = Audit {
            call: call.id.clone(),
            revision: self.policy.revision,
            decision: Decision::Deny,
            reason: "ineligible",
            rules: vec![],
            hooks: vec![],
            changed: false,
        };
        let mut actual = call.clone();
        let result = (|| {
            audit.decision = self.hard(call)?;
            let mut uses = self.rules(who, call, now, &mut audit)?;
            let mut changed = BTreeSet::new();
            let mut events = vec![Trigger::PreTool];
            match call.name.as_str() {
                "apply_patch" | "restore_checkpoint" => events.push(Trigger::BeforePatch),
                "run_process" | "git" => events.push(Trigger::BeforeCommand),
                _ => {}
            }
            events.push(Trigger::Approval);
            for event in events {
                if event == Trigger::Approval && audit.decision != Decision::Ask {
                    continue;
                }
                for &index in self.hooks.get(&event).into_iter().flatten() {
                    if clock().saturating_sub(now) >= 1000 {
                        return Err(Error::Timeout);
                    }
                    let hook = &self.policy.hooks[index];
                    if !hook.when.matches(who, &actual) {
                        continue;
                    }
                    audit.hooks.push(hook.id.clone());
                    match &hook.action {
                        Action::Deny => return Err(Error::Denied),
                        Action::Ask => audit.decision = Decision::Ask,
                        Action::Replace { field, value } => {
                            if !changed.insert(field) || actual.arguments.get(field).is_none() {
                                return Err(Error::RequestConflict);
                            }
                            actual.arguments[field] = value.clone();
                            audit.changed = true;
                            audit.decision = Decision::Ask;
                            self.hard(&actual)?;
                            for id in self.rules(who, &actual, now, &mut audit)? {
                                if !uses.contains(&id) {
                                    uses.push(id)
                                }
                            }
                        }
                        Action::Observe => {}
                        _ => return Err(Error::Unsupported),
                    }
                }
            }
            if clock().saturating_sub(now) >= 1000 {
                return Err(Error::Timeout);
            }
            Ok(uses)
        })();
        audit.reason = match result {
            Err(Error::Expired) => "expired",
            Err(Error::Timeout) => "timeout",
            Err(Error::Unsupported) => "unavailable",
            Err(_) => "policy",
            Ok(_) => "eligible",
        };
        if result.is_err() {
            audit.decision = Decision::Deny
        }
        self.log_entry(audit.clone());
        Ok(Proposal {
            original: call.clone(),
            actual,
            principal: who.clone(),
            deadline: now.saturating_add(self.policy.approval_ms),
            revision: self.policy.revision,
            uses: result?,
            audit,
        })
    }
    /// Takes ownership of the proposal. A retry requires a new review.
    pub fn authorize(
        &mut self,
        proposal: Proposal,
        who: &Principal,
        original: &Call,
        consented: bool,
        now: u64,
    ) -> Result<Call> {
        if proposal.revision != self.policy.revision
            || proposal.principal != *who
            || proposal.original != *original
        {
            return Err(Error::StaleReply);
        }
        if now >= proposal.deadline {
            return Err(Error::Expired);
        }
        if proposal.decision() == Decision::Ask && !consented {
            return Err(Error::Denied);
        }
        let mut check = proposal.audit.clone();
        self.hard(&proposal.actual)?;
        self.rules(who, original, now, &mut check)?;
        self.rules(who, &proposal.actual, now, &mut check)?;
        if !proposal.uses.is_empty() {
            let mut counts = self.counts.read();
            for rule in &self.policy.rules {
                if proposal.uses.contains(&rule.id)
                    && rule
                        .max_uses
                        .is_some_and(|n| counts.get(&rule.id).copied().unwrap_or(0) >= n)
                {
                    return Err(Error::Expired);
                }
            }
            for id in proposal.uses {
                let count = counts.entry(id).or_default();
                *count = count.saturating_add(1)
            }
        }
        check.reason = "authorized";
        self.log_entry(check);
        Ok(proposal.actual)
    }
    /// Resolve output-only rules before capture so a range read cannot
    /// bypass a filter by splitting a protected literal at its boundaries.
    pub fn job_privacy(&self, who: &Principal, call: &Call) -> Result<Option<Privacy>> {
        let mut privacy = self.privacy.clone();
        for i in self.hooks.get(&Trigger::JobFinished).into_iter().flatten() {
            let h = &self.policy.hooks[*i];
            if !h.when.matches(who, call) {
                continue;
            }
            match &h.action {
                Action::Redact { literal } => privacy.register(literal.clone())?,
                Action::Deny => return Ok(None),
                Action::Observe => {}
                _ => return Err(Error::Unsupported),
            }
        }
        for name in &self.policy.private_paths {
            privacy.register(name.clone())?;
        }
        Ok(Some(privacy))
    }
    pub fn filter(&self, event: Trigger, who: &Principal, call: &Call, s: &str) -> Result<String> {
        let mut result = self.privacy.clean(s);
        for &index in self.hooks.get(&event).into_iter().flatten() {
            let h = &self.policy.hooks[index];
            if !h.when.matches(who, call) {
                continue;
            }
            match &h.action {
                Action::Deny => return Err(Error::Denied),
                Action::Redact { literal } => {
                    if result.contains(literal) {
                        result = if literal.len() < 10 {
                            "[redacted]".into()
                        } else {
                            result.replace(literal, "[redacted]")
                        };
                    }
                }
                Action::AppendInstruction { text } => {
                    result.push('\n');
                    result.push_str(text);
                }
                Action::Observe => {}
                _ => return Err(Error::Unsupported),
            }
            if result.len() > 128 << 10 {
                return Err(Error::TooLarge);
            }
        }
        self.privacy.require_clean(&result)?;
        Ok(result)
    }
}
