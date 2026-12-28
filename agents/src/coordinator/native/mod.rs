//! Typed native sessions supplied by a trusted host. No ACP client, vendor
//! executable, provider token or Rust model session is required here.
use super::*;
mod queue;
mod router;
pub use queue::{Consumer, Queue};
pub use router::Router;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    Codex,
    ClaudeCode,
    OpenCode,
    Antigravity,
    DeepSeekHarness,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum ApprovalStyle {
    Approvals,
    Permissions,
    Hub,
}
impl Family {
    pub fn agent_kind(self) -> &'static str {
        match self {
            Self::Codex => "CODEX",
            Self::ClaudeCode => "CLAUDE",
            Self::OpenCode => "OPENCODE",
            Self::Antigravity => "AGY",
            Self::DeepSeekHarness => "DSH",
        }
    }
    pub fn approval_style(self) -> ApprovalStyle {
        match self {
            Self::Codex | Self::DeepSeekHarness => ApprovalStyle::Approvals,
            Self::ClaudeCode | Self::OpenCode => ApprovalStyle::Permissions,
            Self::Antigravity => ApprovalStyle::Hub,
        }
    }
    pub fn persona_in_message(self) -> bool {
        matches!(self, Self::Antigravity | Self::DeepSeekHarness)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registration {
    pub family: Family,
    pub host: HostId,
    pub workspace: WorkspaceId,
    pub generation: u64,
    pub profile: ProfileId,
    pub revision: u64,
    pub provider: ProviderId,
    pub account: AccountId,
    pub model: String,
    pub capabilities: Capabilities,
}
/// The host explicitly asserts what its adapter implements and mediates.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Capabilities {
    pub interrupt: bool,
    pub reattach: bool,
    pub rekey: bool,
    pub mediated: bool,
    pub tools: BTreeSet<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Key {
    pub owner: RunId,
    pub child: SessionId,
    pub generation: u64,
    pub target: Id,
    pub adapter: Registration,
}
/// Attachments use a fresh generation after release. Native identifiers
/// need not fit our ID grammar and are never treated as paths.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Link {
    pub key: Key,
    pub native_id: String,
    pub attachment: u64,
    pub cursor: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Position {
    pub cursor: u64,
    pub attachment: u64,
    pub managed: u16,
}
impl From<&Record> for Position {
    fn from(r: &Record) -> Self {
        Self {
            cursor: r.link.cursor,
            attachment: r.link.attachment,
            managed: r.managed.len() as u16,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Record {
    pub link: Link,
    pub prior_ids: Vec<String>,
    pub managed: Vec<ManagedActivity>,
    pub detached: bool,
    last: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ManagedActivity {
    pub label: String,
    pub state: String,
}
#[derive(Debug, Serialize)]
pub struct Focus {
    pub task: String,
    pub instructions: Option<String>,
    pub context: Vec<antigem_providers::plan::Source>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Update {
    pub at: Link,
    pub next: u64,
    pub data: Signal,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Signal {
    Rekey {
        next_id: String,
    },
    Progress {
        bytes: u64,
    },
    Managed(ManagedActivity),
    Approval {
        request: RequestId,
        tool: String,
        preview: String,
        write_path: Option<String>,
    },
    EffectClosed {
        request: RequestId,
    },
    Detached,
    Report {
        summary: String,
        evidence: Vec<String>,
        risks: Vec<String>,
        changed_files: Vec<String>,
        outcome: Outcome,
        charged_micros: Option<u64>,
    },
}
#[derive(Debug, Serialize)]
pub struct SnapshotStatus {
    pub link: Link,
    pub running: bool,
    pub needs_approval: bool,
    pub messages: u64,
    pub last_error: Option<Error>,
}
/// Calls operate on the exact supplied binding. Opening and attaching never
/// submit work. The host must reject a changed account or missing grant.
pub trait Service {
    fn start(&self, key: Key) -> LocalFuture<'_, Link>;
    fn send(&self, link: Link, focus: Focus) -> LocalFuture<'_, Link>;
    fn next(&self, link: Link) -> LocalFuture<'_, Update>;
    fn decide(&self, link: Link, request: RequestId, allow: bool) -> LocalFuture<'_, Link>;
    fn release(&self, link: &Link);
    fn attach(&self, _: Link) -> LocalFuture<'_, Link> {
        Box::pin(async { Err(Error::Unsupported) })
    }
    fn snapshot(&self, _: Link) -> LocalFuture<'_, SnapshotStatus> {
        Box::pin(async { Err(Error::Unsupported) })
    }
    fn interrupt(&self, _: Link) -> LocalFuture<'_, Link> {
        Box::pin(async { Err(Error::Unsupported) })
    }
}

impl Coordinator {
    /// Native IDs are private to the owning host. A generic caller receives
    /// only its own stable child handle, never native control credentials.
    pub fn native_record(&self, actor: &ActorId, child: &SessionId) -> Result<Record> {
        if &self.owner().actor != actor {
            return Err(Error::Denied);
        }
        self.0.book.read(|e| {
            let node = e.node::<Node>(child)?;
            let mut record = node.native.ok_or(Error::Unavailable)?;
            record.detached |= node.state.terminal();
            Ok(record)
        })
    }
}

fn valid_id(id: &str, privacy: &Privacy) -> Result<()> {
    if id.trim().is_empty() || id.len() > 512 || id.chars().any(char::is_control) {
        return Err(Error::InvalidId);
    }
    privacy.require_clean(id)
}
impl Run {
    fn save_native(&self, record: &Record) -> Result<()> {
        let link = &record.link;
        let c = self.coordinator();
        valid_id(&link.native_id, &c.0.privacy)?;
        bounded_json(record, 65536)?;
        self.change(self.now(), |e, _, n| {
            if n.id() != &link.key.child
                || n.generation != link.key.generation
                || n.receipt.root != link.key.owner
                || n.receipt.target != link.key.target
            {
                return Err(Error::WrongBinding);
            }
            if n.native
                .as_ref()
                .is_none_or(|x| x.link.native_id != link.native_id)
            {
                let a = &link.key.adapter;
                let identity = digest((
                    "session",
                    a.family,
                    &a.host,
                    &a.account,
                    &a.provider,
                    &link.native_id,
                ))?;
                e.claim_native(&identity, &digest(n.id())?)?;
            }
            n.native = Some(record.clone());
            n.record(e, Change::Native(Position::from(record)), self.now())
        })
    }
}
