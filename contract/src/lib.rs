//! Portable, length-delimited messages. Identity and authority are supplied by the host.
use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub const VERSION: u16 = 1;
pub const MAX_MESSAGE: usize = 256 * 1024;
pub const MAX_PAGE: u16 = 50;
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Error {
    IncompatibleVersion,
    InvalidMessage,
    InvalidId,
    TooLarge,
    RequestConflict,
    WrongBinding,
    StaleOwner,
    StaleReply,
    Busy,
    Denied,
    Expired,
    Unsupported,
    Unavailable,
    Budget,
    Cancelled,
    Timeout,
    Interrupted,
    DeliveryUnknown,
    Authentication,
    RateLimited,
    Protocol,
    Storage,
    RevisionConflict,
    CursorGap,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Error {}

pub fn negotiate(min: u16, max: u16) -> Result<u16> {
    (min..=max)
        .contains(&VERSION)
        .then_some(VERSION)
        .ok_or(Error::IncompatibleVersion)
}
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    if bytes.len() > MAX_MESSAGE {
        return Err(Error::TooLarge);
    }
    serde_json::from_slice(bytes).map_err(|_| Error::InvalidMessage)
}
/// Fail during serialization, before a hostile length can grow an unbounded buffer.
pub fn bounded_json<T: Serialize>(value: &T, max: usize) -> Result<Vec<u8>> {
    struct Writer {
        out: Vec<u8>,
        max: usize,
        overflow: bool,
    }
    impl std::io::Write for Writer {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if buf.len() > self.max - self.out.len() {
                self.overflow = true;
                return Err(std::io::ErrorKind::WriteZero.into());
            }
            if self.out.capacity() - self.out.len() < buf.len() {
                let next = self.max.min(
                    (self.out.len() + buf.len())
                        .max(self.out.capacity().saturating_mul(2))
                        .max(256),
                );
                self.out
                    .try_reserve_exact(next - self.out.len())
                    .map_err(|_| std::io::ErrorKind::OutOfMemory)?;
            }
            self.out.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut writer = Writer {
        out: Vec::new(),
        max,
        overflow: false,
    };
    serde_json::to_writer(&mut writer, value).map_err(|_| {
        if writer.overflow {
            Error::TooLarge
        } else {
            Error::InvalidMessage
        }
    })?;
    Ok(writer.out)
}
pub fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    bounded_json(value, MAX_MESSAGE)
}

macro_rules! ids {
    ($($id:ident),+) => {$(
        #[derive(Clone,Debug,PartialEq,Eq,PartialOrd,Ord,Hash,Serialize,Deserialize)]
        #[serde(try_from="String")]
        pub struct $id(String);
        impl $id {
            pub fn new(s:impl Into<String>)->Result<Self> { Self::try_from(s.into()) }
            pub fn as_str(&self)->&str { &self.0 }
        }
        impl TryFrom<String> for $id {
            type Error=Error;
            fn try_from(s:String)->Result<Self>{
                if !(1..=128).contains(&s.len()) || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_:.".contains(&b)) {
                    return Err(Error::InvalidId)
                }
                Ok(Self(s))
            }
        }
    )+};
}
ids!(
    ThreadId,
    SessionId,
    RunId,
    TurnId,
    CallId,
    AttemptId,
    RequestId,
    ActorId,
    HostId,
    WorkspaceId,
    AccountId,
    ProfileId,
    ArtifactId,
    DecisionId,
    EffectId,
    CredentialId,
    ProviderId
);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Binding {
    pub thread_id: ThreadId,
    pub session_id: SessionId,
    pub host: HostId,
    pub workspace: WorkspaceId,
    pub provider: ProviderId,
    pub account: AccountId,
    pub profile: ProfileId,
    pub owner_generation: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Read,
    AtomicEdit,
    Consent,
    Streaming,
    ArtifactRead,
    Child,
    Cancel,
    Resume,
    History,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HostCapabilities {
    pub host: HostId,
    pub generation: u64,
    pub available: Vec<Capability>,
    pub max_batch_bytes: u32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Child {
    pub binding: Binding,
    pub parent_run_id: RunId,
    pub run_id: RunId,
    pub requester: ActorId,
    pub owned: bool,
    pub controls: Vec<Capability>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArtifactRef {
    pub session_id: SessionId,
    pub id: ArtifactId,
    pub bytes: u64,
    pub mime: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArtifactRange {
    pub artifact: ArtifactRef,
    pub offset: u64,
    pub length: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub schema_version: u16,
    pub client_request_id: RequestId,
    pub expected_owner_generation: u64,
    pub thread_id: ThreadId,
    pub session_id: SessionId,
    #[serde(flatten)]
    pub action: Action,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "payload",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Action {
    Send {
        profile_revision: u64,
        text: String,
    },
    Stop {
        run_id: RunId,
    },
    Decide {
        run_id: RunId,
        decision_id: DecisionId,
        allow: bool,
    },
    Answer {
        run_id: RunId,
        decision_id: DecisionId,
        text: String,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Receipt {
    pub client_request_id: RequestId,
    pub run_id: RunId,
    pub turn_id: TurnId,
    pub owner_generation: u64,
    pub cursor: u64,
    pub durable: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PageRequest {
    pub owner_generation: u64,
    pub after: u64,
    pub limit: u16,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub events: Vec<Event>,
    pub cursor: u64,
    pub more: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub schema_version: u16,
    pub owner_generation: u64,
    pub thread_id: ThreadId,
    pub session_id: SessionId,
    pub run_id: RunId,
    pub turn_id: TurnId,
    pub seq: u64,
    /// UTC milliseconds since Unix epoch. Ordering comes only from seq.
    pub time: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_run_id: Option<RunId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_attempt_id: Option<AttemptId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call_id: Option<CallId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cause_id: Option<RequestId>,
    #[serde(flatten)]
    pub data: Data,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "payload", rename_all_fields = "camelCase")]
pub enum Data {
    TurnAccepted {
        text: String,
    },
    ConfigPinned {
        binding: Binding,
        profile_revision: u64,
        max_requests: u16,
    },
    RequestPrepared {
        number: u16,
    },
    AttemptStarted {},
    UploadStarted {},
    ResponseSlow {
        stage: String,
        elapsed_ms: u64,
    },
    AttemptTimedOut {
        stage: String,
    },
    RetryScheduled {
        delay_ms: u64,
        ask: bool,
    },
    RetryStopped {
        cause: Error,
        uncertain: bool,
    },
    ResponseStarted {},
    TextDelta {
        text: String,
    },
    ToolDraft {
        bytes: u32,
    },
    UsageObserved {
        input: u64,
        output: u64,
    },
    PolicyChecked {
        revision: u64,
        decision: String,
        rules: Vec<RequestId>,
        hooks: Vec<RequestId>,
        changed: bool,
        reason: String,
    },
    CallProposed {
        name: String,
    },
    QuestionPending {
        decision_id: DecisionId,
        question: String,
        expires_ms: u64,
    },
    Answered {
        text: String,
    },
    ApprovalPending {
        decision_id: DecisionId,
        actor: ActorId,
        host: HostId,
        preview: String,
        expires_ms: u64,
    },
    DecisionRecorded {
        allow: bool,
        actor: ActorId,
    },
    EffectStarted {
        effect_id: EffectId,
    },
    EffectFinished {
        effect_id: EffectId,
        status: Status,
        checkpoint: Option<ArtifactId>,
    },
    ToolResultReady {
        status: Status,
        content: String,
    },
    DetailAvailable {
        bytes: u64,
    },
    Completed {},
    Cancelled {},
    Interrupted {},
    Failed {
        error: Error,
    },
    NeedsReview {
        error: Error,
    },
}
impl Data {
    pub fn terminal(&self) -> bool {
        matches!(
            self,
            Self::Completed {}
                | Self::Cancelled {}
                | Self::Interrupted {}
                | Self::Failed { .. }
                | Self::NeedsReview { .. }
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Success,
    Blocked,
    Invalid,
    Unavailable,
    Failed,
    Cancelled,
    Uncertain,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_input() {
        let raw=br#"{"schemaVersion":1,"clientRequestId":"submit-1","expectedOwnerGeneration":4,"threadId":"thread-1","sessionId":"session-1","kind":"send","payload":{"profileRevision":7,"text":"hello"}}"#;
        let c = decode::<Command>(raw).unwrap();
        assert_eq!(encode(&c).unwrap(), raw);
        for (from, to) in [
            ("send", "execute"),
            ("hello\"", "hello\",\"grant\":true"),
            ("thread-1", "/tmp"),
            ("submit-1", ""),
            ("\"kind\"", "\"admin\":true,\"kind\""),
            ("\"kind\"", "\"kind\":\"stop\",\"kind\""),
        ] {
            assert!(
                decode::<Command>(
                    std::str::from_utf8(raw)
                        .unwrap()
                        .replace(from, to)
                        .as_bytes()
                )
                .is_err(),
                "{to}"
            );
        }
        assert_eq!(negotiate(0, 2), Ok(1));
        assert_eq!(negotiate(2, 3), Err(Error::IncompatibleVersion));
        assert_eq!(decode::<Command>(&[255]), Err(Error::InvalidMessage));
        assert_eq!(
            decode::<Command>(&vec![0; MAX_MESSAGE + 1]),
            Err(Error::TooLarge)
        );
    }
}
