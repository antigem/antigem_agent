use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Runtime {
    Rust,
    Codex,
    ClaudeCode,
    OpenCode,
    Antigravity,
    DeepSeek,
    Acp,
}
/// Non-secret, stable identifiers. A native handle is never a continuation token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Native {
    pub local: Binding,
    pub runtime: Runtime,
    pub instance: RequestId,
    pub native_id: SessionId,
    pub generation: u64,
    pub model: String,
}
impl Native {
    pub(super) fn identity(&self) -> Result<String> {
        hash(&(
            &self.local.host,
            &self.local.provider,
            &self.local.account,
            self.runtime,
            &self.instance,
            &self.native_id,
        ))
    }
    pub(super) fn session(&self) -> &str {
        self.local.session_id.as_str()
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Route {
    pub native: Native,
    pub cursor: u64,
    pub boundary: u64,
    pub valid: bool,
    pub provisional: bool,
}
#[derive(Debug, Serialize)]
pub struct ThreadStatus {
    pub thread: ThreadId,
    pub current: Route,
    pub revision: u64,
    pub tip: u64,
    pub pending: Option<RequestId>,
    pub frozen: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    Start,
    Constraint,
    Decision,
    FileOutcome,
    Summary,
    Text,
    Attachment,
    Private,
    Continuation,
    ToolLog,
    Partial,
}
impl Class {
    pub(super) fn priority(self) -> u8 {
        match self {
            Self::Start | Self::Constraint | Self::Decision => 0,
            Self::FileOutcome => 1,
            Self::Summary => 2,
            Self::Text => 3,
            _ => 4,
        }
    }
}
/// References the originating private store. Protected material can be marked
/// without a position, so it need never enter the database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub class: Class,
    pub position: Option<u64>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turn {
    pub source: Native,
    pub receipt: RequestId,
    pub parts: Vec<Part>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub window: u32,
    pub history: u32,
    pub instructions: u32,
    pub tools: u32,
    pub attachments: u32,
    pub overhead: u32,
    pub response: u32,
    pub margin: u32,
    pub input_micros_per_million: Option<u64>,
    pub output_micros_per_million: Option<u64>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Evidence {
    Empty,
    Live { through: u64 },
    Resumed { through: u64 },
    Lost,
}
/// A trusted host must recheck this evidence at the point of dispatch.
/// Connectivity and a matching local transcript are insufficient.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub target: Native,
    pub evidence: Evidence,
    pub authorized: bool,
    pub quiescent: bool,
    pub allow_model_change: bool,
    pub profile_revision: u64,
    pub tools_revision: u64,
    pub limits: Limits,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transition {
    Reuse,
    ChangeModel,
    RestartResume,
    Return,
    NewSession,
}
/// Pure selection policy. Never silently reinterpret a failed resume as a
/// fresh session, including when a provider has reset the reported cursor.
pub fn choose(current: &Route, known: Option<&Route>, offer: &Offer) -> Result<Transition> {
    if !offer.authorized {
        return Err(Error::Denied);
    }
    if !offer.quiescent {
        return Err(Error::Busy);
    }
    let target = &offer.target;
    let old = &current.native.local;
    if old.host != target.local.host || old.workspace != target.local.workspace {
        return Err(Error::WrongBinding);
    }
    if offer.profile_revision == 0 || offer.tools_revision == 0 {
        return Err(Error::RevisionConflict);
    }
    let through = match offer.evidence {
        Evidence::Lost => return Err(Error::Unavailable),
        Evidence::Empty if known.is_none() && target.session() != current.native.session() => {
            return Ok(Transition::NewSession);
        }
        Evidence::Empty => return Err(Error::WrongBinding),
        Evidence::Live { through } | Evidence::Resumed { through } => through,
    };
    let saved = known.ok_or(Error::Unavailable)?;
    if !saved.valid || saved.provisional {
        return Err(Error::Unavailable);
    }
    if through != saved.cursor {
        return Err(Error::CursorGap);
    }
    let mut expected = saved.native.clone();
    expected.model.clone_from(&target.model);
    if &expected != target {
        return Err(Error::WrongBinding);
    }
    let same = old.session_id == target.local.session_id;
    if target.model != saved.native.model {
        if !same || !offer.allow_model_change || !matches!(offer.evidence, Evidence::Live { .. }) {
            return Err(Error::Unsupported);
        }
        return Ok(Transition::ChangeModel);
    }
    if matches!(offer.evidence, Evidence::Resumed { .. }) {
        Ok(Transition::RestartResume)
    } else if same {
        Ok(Transition::Reuse)
    } else {
        Ok(Transition::Return)
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Policy {
    Fresh,
    Summary { note: String },
    Selected { turns: Vec<u64> },
    Full,
    Smart,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub turn: u64,
    pub part: u8,
    pub text: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub nonce: RequestId,
    pub revision: u64,
    pub offer: Offer,
    /// User-approved permanent lower boundary (exclusive).
    pub after: u64,
    pub policy: Policy,
    #[serde(default)]
    pub edits: Vec<Edit>,
    pub request: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Omission {
    Boundary,
    Present,
    Unselected,
    SummaryOnly,
    Budget,
    Revoked,
    Protected(Class),
}
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Range {
    pub first: u64,
    pub last: u64,
    pub why: Omission,
}
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Withheld {
    pub turn: u64,
    pub part: u8,
    pub why: Omission,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub thread: ThreadId,
    pub nonce: RequestId,
    pub revision: u64,
    pub source: Native,
    pub target: Native,
    pub transition: Transition,
    pub policy: String,
    pub included: Vec<u64>,
    pub edited: Vec<(u64, u8)>,
    pub omitted: Vec<Range>,
    pub withheld: Vec<Withheld>,
    pub boundary: u64,
    pub through: u64,
    pub estimated_input: u64,
    pub reserved_output: u32,
    pub estimated_micros: Option<u64>,
    pub payload_sha256: String,
    pub profile_revision: u64,
    pub tools_revision: u64,
}
#[derive(Debug, Serialize)]
pub struct Preview {
    pub manifest: Manifest,
    /// Exact bytes of the text block. No credentials or native continuation data.
    pub text: String,
    pub stamp: String,
    #[serde(skip)]
    pub(super) _lease: Lease,
}
/// Issued once per accepted preview. A dispatch is never reissued after a
/// crash. The adapter reports a matching observation or leaves review open.
#[derive(Debug, Serialize)]
pub struct Delivery {
    pub(super) preview: Preview,
}
impl Delivery {
    pub fn text(&self) -> &str {
        &self.preview.text
    }
    pub fn manifest(&self) -> &Manifest {
        &self.preview.manifest
    }
    pub fn stamp(&self) -> &str {
        &self.preview.stamp
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Outcome {
    QuotaRejected,
    Rejected,
    /// The peer accepted the request and reached a terminal state. Partial
    /// replies never enter eligible history.
    Delivered {
        reply: Option<String>,
        share: bool,
        partial: bool,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub nonce: RequestId,
    pub target: Native,
    pub stamp: String,
    pub proof: RequestId,
    pub outcome: Outcome,
}
#[derive(Debug, Serialize)]
pub struct Audit {
    pub manifest: Manifest,
    pub stamp: String,
    pub stage: String,
    pub proof: Option<RequestId>,
    pub text: Option<String>,
    #[serde(skip)]
    pub(super) _lease: Lease,
}
