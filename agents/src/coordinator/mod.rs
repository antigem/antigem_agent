//! A single coordinator owns the scheduling journal and all decisions.
//! Give untrusted adapters a Caller, never the coordinator or a database.
use super::*;
use crate::snapshot::Snapshot;
use antigem_engine::budget::ChildSlot;
use antigem_store::delegation::{Book, Entry};
use std::{
    cell::{Cell, RefCell},
    time::Duration,
};
use tokio::sync::{oneshot, watch};
mod admission;
mod control;
mod execution;
pub mod native;
mod view;
pub use admission::*;
pub use control::*;
pub use execution::*;
pub use view::*;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Owner {
    pub root: RunId,
    pub actor: ActorId,
    pub host: HostId,
    pub workspace: WorkspaceId,
    pub session: Option<Binding>,
    pub source: Option<(Id, Destination)>,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Queued,
    Running,
    Approval,
    Parked,
    Cancelling,
    Review,
    Finished,
}
impl State {
    pub fn terminal(self) -> bool {
        matches!(self, Self::Review | Self::Finished)
    }
    fn name(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Approval => "approval",
            Self::Parked => "parked",
            Self::Cancelling => "cancelling",
            Self::Review => "review",
            Self::Finished => "finished",
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Receipt {
    pub child: SessionId,
    pub root: RunId,
    pub parent: Option<SessionId>,
    pub role: Id,
    pub target: Id,
    pub admitted_ms: u64,
    pub expires_ms: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ancestor {
    pub id: SessionId,
    pub role: Id,
    pub target: Id,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Detail {
    pub receipt: Receipt,
    pub state: State,
    pub generation: u64,
    pub category: Category,
    pub usage: Usage,
    pub destination: Destination,
    pub reason: Reason,
    pub error: Option<Error>,
    pub pending_effect: bool,
    pub queued_messages: u16,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Completed,
    Refused,
    Failed,
    Cancelled,
    Partial,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Findings {
    pub summary: String,
    pub evidence: Vec<String>,
    pub changed_files: Vec<String>,
    pub risks: Vec<String>,
    pub artifacts: Vec<ArtifactId>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub child: SessionId,
    pub outcome: Outcome,
    pub findings: Findings,
    pub error: Option<Error>,
    pub usage: Usage,
    pub undelivered: u16,
    pub ended_ms: u64,
}
#[derive(Debug, Serialize, Deserialize)]
struct Node {
    receipt: Receipt,
    scope: String,
    ancestors: Vec<Ancestor>,
    caller: ActorId,
    can_recurse: bool,
    generation: u64,
    state: State,
    reason: Reason,
    selected: Candidate,
    source: Option<Binding>,
    context_hash: String,
    automatic: bool,
    meter: Meter,
    attempt: u16,
    effect: Option<String>,
    error: Option<Error>,
    mail: u16,
    followups: u16,
    progress: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    native: Option<native::Record>,
}
impl Node {
    fn id(&self) -> &SessionId {
        &self.receipt.child
    }
    fn detail(&self) -> Detail {
        Detail {
            receipt: self.receipt.clone(),
            state: self.state,
            generation: self.generation,
            category: self.meter.category,
            usage: self.meter.usage.clone(),
            destination: self.selected.destination.clone(),
            reason: self.reason,
            error: self.error,
            pending_effect: self.effect.is_some() || self.meter.pending,
            queued_messages: self.mail,
        }
    }
    fn is_under(&self, ancestor: &SessionId) -> bool {
        self.id() == ancestor || self.ancestors.iter().any(|a| &a.id == ancestor)
    }
    fn record(&self, e: &Entry<'_>, kind: Change, now: u64) -> Result<()> {
        e.save(self.id(), self.state.name(), self)?;
        e.emit(&Event {
            child: self.id().clone(),
            at_ms: now,
            state: self.state,
            kind,
            scope: self.scope.clone(),
            generation: self.generation,
        })?;
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Accepted,
    Started,
    Mail,
    Consumed,
    Decision { allowed: bool },
    Awaiting { decision: DecisionId },
    Parked,
    Resumed,
    Attempt { number: u16 },
    Upload,
    Settled,
    Tool,
    EffectClosed,
    Stopping,
    Review,
    Finished,
    Progress { bytes: u64 },
    RateLimited { until_ms: u64 },
    Native(native::Position),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub child: SessionId,
    pub state: State,
    pub at_ms: u64,
    pub kind: Change,
    pub generation: u64,
    scope: String,
}
#[derive(Serialize, Deserialize)]
struct Tree {
    owner: Owner,
    config: String,
    epoch: u64,
    created_ms: u64,
    deadline: u64,
    enabled: bool,
    automatic: bool,
    totals: Totals,
    extra: BTreeMap<Id, (Meter, bool)>,
    locks: BTreeMap<String, SessionId>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    withdrawn: BTreeSet<Id>,
}
impl Tree {
    fn load(e: &Entry<'_>) -> Result<Self> {
        e.root()?.ok_or(Error::Unavailable)
    }
}
type Guard = Box<dyn Fn() -> Result<()>>;
struct Inner {
    owner: Owner,
    book: Book,
    config: Config,
    config_hash: String,
    support: BTreeMap<Id, Support>,
    privacy: Privacy,
    signal: watch::Sender<u64>,
    pending: RefCell<BTreeMap<DecisionId, Pending>>,
    waiters: Cell<u16>,
    queues: RefCell<BTreeSet<Id>>,
    guard: Guard,
    _lease: Lease,
}
#[derive(Clone)]
pub struct Coordinator(Rc<Inner>);
impl Coordinator {
    pub fn recover_owner(db: &Database, actor: &ActorId, id: &RunId) -> Result<Owner> {
        let book = db.delegation(actor, id)?;
        let current = book.read(|e| Ok(Tree::load(e)?.owner))?;
        if &current.actor != actor || &current.root != id {
            return Err(Error::WrongBinding);
        }
        Ok(current)
    }
    pub fn open(
        db: &Database,
        owner: Owner,
        config: Config,
        support: BTreeMap<Id, Support>,
        privacy: Privacy,
        now: u64,
    ) -> Result<Self> {
        Self::guarded(db, owner, config, support, privacy, now, || Ok(()))
    }
    pub fn guarded(
        db: &Database,
        owner: Owner,
        config: Config,
        support: BTreeMap<Id, Support>,
        privacy: Privacy,
        now: u64,
        guard: impl Fn() -> Result<()> + 'static,
    ) -> Result<Self> {
        config.validate(&privacy)?;
        if owner
            .session
            .as_ref()
            .is_some_and(|s| s.host != owner.host || s.workspace != owner.workspace)
            || owner
                .source
                .as_ref()
                .is_some_and(|(_, d)| d.host != owner.host || d.workspace != owner.workspace)
        {
            return Err(Error::WrongBinding);
        }
        privacy.validate_json(&serde_json::to_value(&owner).map_err(|_| Error::InvalidMessage)?)?;
        if support.keys().any(|id| !config.targets.contains_key(id)) {
            return Err(Error::WrongBinding);
        }
        let config_hash = digest(&config)?;
        let size = encode(&config)?.len() + encode(&support)?.len();
        let lease = db
            .budget()
            .reserve(Kind::Cache, None, 3 * size as u64 + 65536)?;
        let book = db.delegation(&owner.actor, &owner.root)?;
        let cursor = book.change(|e| {
            let mut tree = if let Some(mut tree) = e.root::<Tree>()? {
                if tree.owner != owner {
                    return Err(Error::WrongBinding);
                }
                tree.epoch = tree.epoch.checked_add(1).ok_or(Error::Budget)?;
                // The old owner lost its exclusive lock. No task is silently
                // re-dispatched, even when it was only queued.
                for id in e.ids(None)? {
                    let mut n: Node = e.node(&id)?;
                    if !n.state.terminal() {
                        n.state = State::Review;
                        n.error = Some(if n.meter.pending || n.effect.is_some() {
                            Error::DeliveryUnknown
                        } else {
                            Error::Interrupted
                        });
                        n.record(e, Change::Review, now)?;
                    }
                }
                if tree.config != config_hash {
                    tree.enabled = false;
                    tree.automatic = false
                }
                tree
            } else {
                Tree {
                    owner: owner.clone(),
                    config: config_hash.clone(),
                    epoch: 1,
                    created_ms: now,
                    deadline: now
                        .checked_add(config.limits.timeout_ms)
                        .ok_or(Error::InvalidMessage)?,
                    enabled: config.limits.spawning,
                    automatic: config.limits.allow_automatic,
                    totals: Totals {
                        currency: config.limits.currency.clone(),
                        limit_micros: config.limits.limit_micros,
                        ..Totals::default()
                    },
                    extra: BTreeMap::new(),
                    locks: BTreeMap::new(),
                    withdrawn: BTreeSet::new(),
                }
            };
            if now < tree.created_ms {
                tree.enabled = false;
                tree.automatic = false
            }
            e.save_root(&tree)?;
            e.cursor()
        })?;
        Ok(Self(Rc::new(Inner {
            owner,
            book,
            config,
            config_hash,
            support,
            privacy,
            signal: watch::channel(cursor).0,
            pending: Default::default(),
            waiters: Cell::new(0),
            queues: Default::default(),
            guard: Box::new(guard),
            _lease: lease,
        })))
    }
    fn pool(&self) -> Budget {
        self.0.book.database().budget()
    }
    pub fn owner(&self) -> &Owner {
        &self.0.owner
    }
    pub fn config(&self) -> &Config {
        &self.0.config
    }
    fn update<T>(&self, f: impl FnOnce(&Entry<'_>, &mut Tree) -> Result<T>) -> Result<T> {
        let (v, seq) = self.0.book.change(|e| {
            let mut tree = Tree::load(e)?;
            let v = f(e, &mut tree)?;
            e.save_root(&tree)?;
            Ok((v, e.cursor()?))
        })?;
        self.0.signal.send_if_modified(|prior| {
            if *prior == seq {
                false
            } else {
                *prior = seq;
                true
            }
        });
        Ok(v)
    }
    fn current(&self, t: &Tree, now: u64) -> Result<()> {
        if t.config != self.0.config_hash || t.owner != self.0.owner {
            return Err(Error::RevisionConflict);
        }
        self.parent_store(t.owner.session.as_ref())?;
        if now < t.created_ms || now >= t.deadline {
            return Err(Error::Expired);
        }
        Ok(())
    }
    pub fn totals(&self) -> Result<Totals> {
        self.0.book.read(|e| Ok(Tree::load(e)?.totals))
    }
    pub fn database(&self) -> &Database {
        self.0.book.database()
    }
}
