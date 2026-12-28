use super::*;

/// Upper bounds for a trusted host registration. None of these capabilities
/// are enabled by default, by a transport handshake or by a local path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    AndroidArm,
    AndroidArm64,
    AndroidX64,
    Termux,
    Chroot,
    Linux,
    MacOs,
    Windows,
    HeadlessLinux,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Root {
    ChatOnly,
    Document,
    Termux,
    Chroot,
    Desktop,
    Server,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Service {
    History,
    Send,
    Decide,
    Cancel,
    Inspect,
    Read,
    Save,
    Process,
    Camera,
}
impl Service {
    /// Semantic mapping only. This does not register any Go wire method.
    pub fn name(self) -> &'static str {
        match self {
            Self::History => "chat.read",
            Self::Send => "chat.write",
            Self::Decide => "chat.approve",
            Self::Cancel => "agent.cancel",
            Self::Inspect => "agent.receipt",
            Self::Read => "file.read",
            Self::Save => "agent.patch",
            Self::Process => "agent.process",
            Self::Camera => "camera.capture",
        }
    }
}
#[derive(Debug, Serialize)]
pub struct Row {
    pub platform: Platform,
    pub root: Root,
    pub possible: BTreeSet<Service>,
}
pub fn matrix() -> Vec<Row> {
    use Platform::*;
    let mut rows = vec![];
    for platform in [
        AndroidArm,
        AndroidArm64,
        AndroidX64,
        Termux,
        Chroot,
        Linux,
        MacOs,
        Windows,
        HeadlessLinux,
    ] {
        let root = match platform {
            AndroidArm | AndroidArm64 | AndroidX64 => Root::Document,
            Termux => Root::Termux,
            Chroot => Root::Chroot,
            HeadlessLinux => Root::Server,
            Linux | MacOs | Windows => Root::Desktop,
        };
        for root in [Root::ChatOnly, root] {
            use Service::*;
            let mut possible = BTreeSet::from([History, Send, Cancel, Inspect]);
            if root != Root::ChatOnly {
                possible.extend([Decide, Read, Save]);
                if root == Root::Document {
                    possible.insert(Camera);
                } else {
                    possible.insert(Process);
                }
            }
            rows.push(Row {
                platform,
                root,
                possible,
            });
        }
    }
    rows
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registration {
    pub platform: Platform,
    pub root: Root,
    pub execution: HostId,
    pub storage: HostId,
    pub credentials: HostId,
    pub consent: HostId,
    /// Non-secret resource identity, verified locally at every operation.
    pub resource: RequestId,
    pub revision: u64,
    pub profile_revision: u64,
    pub enabled: BTreeSet<Service>,
}
impl Registration {
    pub fn validate(&self, b: &Binding) -> Result<()> {
        if self.revision == 0 || self.profile_revision == 0 {
            return Err(Error::RevisionConflict);
        }
        if [
            &self.execution,
            &self.storage,
            &self.credentials,
            &self.consent,
        ]
        .iter()
        .any(|id| **id != b.host)
        {
            return Err(Error::WrongBinding);
        }
        let row = matrix()
            .into_iter()
            .find(|r| r.platform == self.platform && r.root == self.root)
            .ok_or(Error::Unsupported)?;
        if !self.enabled.is_subset(&row.possible) {
            return Err(Error::Unsupported);
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Principal {
    Human,
    Tool,
    Rule,
}

/// The receiving bridge supplies these facts from the authenticated channel
/// and local handler. No Peer is ever decoded from a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Peer {
    pub installation: HostId,
    pub profile: ProfileId,
    pub pin_revision: u64,
    pub connection_generation: u64,
    pub actor: ActorId,
    pub principal: Principal,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Endpoint {
    pub owner: Binding,
    pub platform: Platform,
    pub root: Root,
    pub resource: RequestId,
    pub configuration: u64,
    pub profile_revision: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Channel {
    pub(super) peer: Peer,
    pub(super) endpoint: Endpoint,
    #[serde(skip)]
    pub(super) token: RequestId,
    pub(super) scope: String,
    pub(super) origin: String,
}
impl Channel {
    /// Independent viewer projection from a trusted bridge handshake. The
    /// random local token is never accepted by an execution authority.
    pub fn viewer(peer: Peer, endpoint: Endpoint) -> Result<Self> {
        if peer.installation == endpoint.owner.host
            || peer.connection_generation == 0
            || peer.pin_revision == 0
            || endpoint.owner.owner_generation == 0
            || endpoint.configuration == 0
            || endpoint.profile_revision == 0
        {
            return Err(Error::WrongBinding);
        }
        let scope = hash(&(&endpoint, &peer))?;
        let origin = hash(&(
            &peer.installation,
            &peer.profile,
            &peer.actor,
            peer.principal,
        ))?;
        Ok(Self {
            peer,
            endpoint,
            token: fresh()?,
            scope,
            origin,
        })
    }

    pub fn peer(&self) -> &Peer {
        &self.peer
    }
    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }
    pub fn request(&self, nonce: RequestId, operation: Operation, deadline_ms: u64) -> Frame {
        Frame {
            schema: VERSION,
            scope: self.scope.clone(),
            generation: self.peer.connection_generation,
            nonce,
            deadline_ms,
            operation,
        }
    }
}
/// Local service payload after transport authentication and decoding. File
/// and process IDs name pre-registered resources, never arbitrary paths or argv.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    History {
        after: u64,
    },
    Send {
        text: String,
    },
    Decide {
        request: RequestId,
        decision: DecisionId,
        approval_digest: String,
        allow: bool,
    },
    Read {
        file: RequestId,
        offset: u64,
        bytes: u16,
    },
    Save {
        file: RequestId,
        revision: String,
        old: String,
        new: String,
    },
    Process {
        definition: RequestId,
        revision: u64,
    },
    Camera {
        device: RequestId,
    },
    Inspect {
        request: RequestId,
    },
    Cancel {
        request: RequestId,
    },
}
impl Operation {
    pub fn service(&self) -> Service {
        match self {
            Self::History { .. } => Service::History,
            Self::Send { .. } => Service::Send,
            Self::Decide { .. } => Service::Decide,
            Self::Read { .. } => Service::Read,
            Self::Save { .. } => Service::Save,
            Self::Process { .. } => Service::Process,
            Self::Camera { .. } => Service::Camera,
            Self::Inspect { .. } => Service::Inspect,
            Self::Cancel { .. } => Service::Cancel,
        }
    }
    pub(super) fn validate(&self) -> Result<()> {
        let valid_digest = |d: &str| {
            d.len() == 64
                && d.bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        };
        let ok = match self {
            Self::Send { text } => !text.trim().is_empty() && text.len() <= 16384,
            Self::Decide {
                approval_digest, ..
            } => valid_digest(approval_digest),
            Self::Read { offset, bytes, .. } => {
                *bytes > 0 && *bytes <= 8192 && offset.checked_add(u64::from(*bytes)).is_some()
            }
            Self::Save {
                revision, old, new, ..
            } => {
                !old.is_empty()
                    && old != new
                    && valid_digest(revision)
                    && old.len() + new.len() <= 16384
            }
            Self::Process { revision, .. } => *revision != 0,
            Self::History { after } => *after <= i64::MAX as u64,
            _ => true,
        };
        if !ok {
            return Err(Error::InvalidMessage);
        }
        Ok(())
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub schema: u16,
    pub scope: String,
    pub generation: u64,
    pub nonce: RequestId,
    pub deadline_ms: u64,
    pub operation: Operation,
}
impl Frame {
    pub fn bytes(&self) -> Result<Vec<u8>> {
        bounded_json(self, CHUNK)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Prepared,
    Dispatched,
    Review,
    Cancelled,
    Declined,
    Committed,
}
impl Stage {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Prepared => "prepared",
            Self::Dispatched => "dispatched",
            Self::Review => "review",
            Self::Cancelled => "cancelled",
            Self::Declined => "declined",
            Self::Committed => "committed",
        }
    }
    pub(super) fn parse(s: &str) -> Result<Self> {
        [
            Self::Prepared,
            Self::Dispatched,
            Self::Review,
            Self::Cancelled,
            Self::Declined,
            Self::Committed,
        ]
        .into_iter()
        .find(|v| v.label() == s)
        .ok_or(Error::Storage)
    }
    pub fn final_state(self) -> bool {
        matches!(self, Self::Cancelled | Self::Declined | Self::Committed)
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostReceipt {
    pub request: RequestId,
    pub operation: String,
    pub owner_generation: u64,
    pub stage: Stage,
    pub digest: String,
}
/// Local adapter testimony. A timeout, process loss or ambiguous interrupt
/// can only be reported as Unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Completion {
    Applied,
    Rejected,
    ConfirmedStopped,
    Unknown,
}
impl Completion {
    pub(super) fn stage(self) -> Stage {
        match self {
            Self::Applied => Stage::Committed,
            Self::Rejected => Stage::Declined,
            Self::ConfirmedStopped => Stage::Cancelled,
            Self::Unknown => Stage::Review,
        }
    }
}
