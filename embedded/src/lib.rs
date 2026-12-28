//! Safe, service-owned half of the embedded host. No device IO, raw pointers,
//! implicit model calls or screen-owned workers.
use antigem_contract::*;
use antigem_engine::{
    Clock, Session, SessionStore, State,
    budget::{Kind, Lease, Settings},
    host::View,
    spend::Spend,
};
use antigem_providers::{
    plan::{Preset, Profile},
    privacy::Privacy,
};
use antigem_store::{
    Direction, RangeBytes, SqlStore, Summary, Window, context::ContextPolicy, random_id,
};
use serde::Serialize;
use std::collections::BTreeMap;
mod request;
#[cfg(feature = "side")]
mod side;
#[cfg(feature = "side")]
pub use side::{SideReview, SideTask};
mod tools;
pub use request::{Countdown, Preview, Route};
pub use tools::{Grant, HostCall, Operation};

pub const IDENTITY: &str = "antigem-api-v1";

/// A missing library or an old identity must not claim another backend's queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    Existing,
    Unavailable,
    Embedded,
}
pub fn route(identity: &str, enabled: bool, versions: Option<(u16, u16)>) -> Admission {
    if identity != IDENTITY {
        return Admission::Existing;
    }
    if enabled && versions.is_some_and(|(min, max)| negotiate(min, max).is_ok()) {
        Admission::Embedded
    } else {
        Admission::Unavailable
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub enum Submission {
    Queued(RequestId),
    Accepted(Receipt),
}

/// Generated afresh on rotation. Never a session or grant generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Viewer(RequestId);

pub struct Backend {
    engine: Session<SqlStore>,
    profile: Profile,
    privacy: Privacy,
    caps: HostCapabilities,
    foreground: Option<Viewer>,
    #[cfg(feature = "side")]
    side: Option<(tokio::sync::watch::Sender<()>, tokio::time::Instant)>,
    view: View,
    enabled: bool,
    vault: Option<u64>,
    grants: BTreeMap<String, Grant>,
    pending: Option<request::Pending>,
    active: Option<request::Attempt>,
    effect: Option<tools::Effect>,
    spend: Spend,
    continuation: antigem_providers::wire::Continuation,
    _lease: Lease,
}

impl Backend {
    /// The caller authenticates the principal and supplies an already scoped
    /// store. A restart must claim its writer generation first.
    pub fn open(
        store: SqlStore,
        profile: Profile,
        caps: HostCapabilities,
        privacy: Privacy,
        grants: Vec<Grant>,
    ) -> Result<Self> {
        let view = View::attach(store.binding(), &caps, VERSION, VERSION, 0)?;
        if ![
            Capability::Cancel,
            Capability::Consent,
            Capability::Streaming,
        ]
        .iter()
        .all(|c| caps.available.contains(c))
            || profile.route.preview_only
            || profile.route.operation != antigem_providers::editor::OperationKind::Chat
        {
            return Err(Error::Unsupported);
        }
        let grants = tools::validate(grants, &caps, &profile, &privacy)?;
        let names = grants.keys().cloned().collect();
        let lease = store.budget().reserve(
            Kind::Cache,
            Some(&store.binding().session_id),
            (encode(&profile)?.len() + encode(&grants)?.len()) as u64 * 4 + 65536,
        )?;
        store.pin_profile(&profile)?;
        let summary = store.summary()?;
        let engine = if summary.phase == antigem_store::Phase::Review {
            // History remains readable. Only local reconciliation can clear
            // the store's admission hold. Never reconstruct an active upload.
            Session::new(
                store.clone(),
                store.binding().clone(),
                store.actor().clone(),
                vec![],
                32,
            )?
        } else {
            store.engine(names, 32)?
        };
        let spend = Spend::new(profile.route.cap_micros);
        if summary.phase == antigem_store::Phase::Ready {
            let run = summary.active_run.as_ref().ok_or(Error::Storage)?;
            for step in 1..=32 {
                let Some(saved) = store.attempt(run, step)? else {
                    break;
                };
                let mut prior = spend.reserve(saved.reserved_micros)?;
                prior.dispatch();
                prior.settle(None)?;
            }
        }
        Ok(Self {
            engine,
            profile,
            privacy,
            caps,
            foreground: None,
            #[cfg(feature = "side")]
            side: None,
            view,
            enabled: true,
            vault: None,
            grants,
            pending: None,
            active: None,
            effect: None,
            spend,
            continuation: Default::default(),
            _lease: lease,
        })
    }
    fn store(&self) -> &SqlStore {
        self.engine.store()
    }
    pub fn summary(&self) -> Result<Summary> {
        self.store().summary()
    }
    pub fn subscribe(&mut self) -> std::sync::mpsc::Receiver<()> {
        self.engine.subscribe()
    }
    pub fn balance(&self) -> antigem_engine::spend::Balance {
        self.spend.balance()
    }
    pub fn state(&self) -> State {
        self.engine.state()
    }
    pub fn binding(&self) -> &Binding {
        self.engine.binding()
    }
    pub fn resources(&self) -> antigem_engine::budget::Stats {
        self.store().budget().stats()
    }
    pub fn memory(&self, v: &Viewer, now: Clock) -> Result<antigem_store::knowledge::Library<'_>> {
        self.current(v)?;
        Ok(self.store().library(&self.privacy, now.unix_ms))
    }
    pub fn settings(&self) -> Result<Settings> {
        self.store().db().settings()
    }
    pub fn configure(&self, settings: &Settings) -> Result<()> {
        self.summary()?;
        self.store().db().save_settings(settings)
    }
    pub fn configure_context(&mut self, revision: u64, policy: &ContextPolicy) -> Result<u64> {
        if self.active.is_some() || self.effect.is_some() {
            return Err(Error::Busy);
        }
        let result = self
            .store()
            .configure_context(revision, policy, &self.privacy)?;
        self.pending = None;
        Ok(result)
    }
    pub fn context(&self) -> Result<(u64, ContextPolicy)> {
        self.store().context_policy()
    }
    pub fn admission(&mut self, enabled: bool) {
        #[cfg(feature = "side")]
        if !enabled {
            self.cancel_side()
        }
        self.enabled = enabled
    }
    pub fn pressure(&mut self) -> Result<()> {
        self.pending = None;
        #[cfg(feature = "side")]
        self.cancel_side();
        self.store().budget().pressure();
        self.store().db().trim()
    }
    pub fn attach(&mut self, after: u64) -> Result<Viewer> {
        if after > self.summary()?.cursor {
            return Err(Error::CursorGap);
        }
        // Keep an outstanding offer across viewer rotation, even if the
        // provider has appended events in the meantime.
        if self.view.cursor() != after {
            self.view = View::attach(self.binding(), &self.caps, VERSION, VERSION, after)?;
        }
        self.pending = None;
        let token = Viewer(RequestId::new(random_id("viewer")?)?);
        #[cfg(feature = "side")]
        self.cancel_side();
        self.foreground = Some(token.clone());
        Ok(token)
    }
    fn current(&self, v: &Viewer) -> Result<()> {
        if self.foreground.as_ref() != Some(v) {
            return Err(Error::StaleOwner);
        }
        self.summary().map(|_| ())
    }
    pub fn detach(&mut self, v: &Viewer) -> Result<()> {
        self.current(v)?;
        #[cfg(feature = "side")]
        self.cancel_side();
        self.foreground = None;
        self.pending = None;
        Ok(())
    }
    pub fn batch(&mut self, v: &Viewer) -> Result<Vec<u8>> {
        self.current(v)?;
        self.view.batch(&self.engine)
    }
    pub fn acknowledge(&mut self, v: &Viewer, seq: u64) -> Result<()> {
        self.current(v)?;
        self.view.acknowledge(seq)
    }
    pub fn history(
        &self,
        v: &Viewer,
        direction: Direction,
        cursor: Option<u64>,
        limit: u16,
    ) -> Result<Window> {
        self.current(v)?;
        self.store().window(direction, cursor, limit)
    }
    pub fn detail(&self, v: &Viewer, seq: u64) -> Result<Event> {
        self.current(v)?;
        self.store().event(seq)
    }
    pub fn artifact(&self, v: &Viewer, range: &ArtifactRange) -> Result<RangeBytes> {
        self.current(v)?;
        if !self.caps.available.contains(&Capability::ArtifactRead) {
            return Err(Error::Denied);
        }
        self.store().read_range(range)
    }
    #[cfg(feature = "media")]
    pub fn thumbnail(&self, v: &Viewer, id: &ArtifactId, side: u32) -> Result<ArtifactRef> {
        self.current(v)?;
        if !self.caps.available.contains(&Capability::ArtifactRead) {
            return Err(Error::Denied);
        }
        Ok(
            antigem_media::pixels::thumbnail(self.store(), &self.store().artifact(id)?, side)?
                .artifact,
        )
    }
    #[cfg(feature = "skills")]
    pub fn inspect(
        &self,
        v: &Viewer,
        stage: antigem_packages::archive::Stage,
    ) -> Result<antigem_packages::inspect::Inspected> {
        self.current(v)?;
        stage.inspect(&self.store().budget(), &self.privacy, None)
    }
    pub fn submit(&mut self, v: &Viewer, raw: &[u8], now: Clock) -> Result<Submission> {
        self.current(v)?;
        self.deliver(decode(raw)?, now)
    }
    /// A service control can interrupt an owned run without a foreground
    /// viewer. It cannot manufacture a permission or a queued send.
    pub fn interrupt(&mut self, raw: &[u8], now: Clock) -> Result<Submission> {
        let cmd: Command = decode(raw)?;
        if !matches!(cmd.action, Action::Stop { .. }) {
            return Err(Error::Denied);
        }
        self.summary()?;
        self.deliver(cmd, now)
    }
    fn deliver(&mut self, cmd: Command, now: Clock) -> Result<Submission> {
        if cmd.session_id != self.binding().session_id
            || cmd.thread_id != self.binding().thread_id
            || cmd.expected_owner_generation != self.caps.generation
        {
            return Err(Error::WrongBinding);
        }
        let actor = self.store().actor().clone();
        if let Some((mut prior, r)) = self.store().lookup(&actor, &cmd.client_request_id)? {
            if matches!(prior.action, Action::Send { .. }) {
                prior.expected_owner_generation = self.caps.generation
            }
            return if prior == cmd {
                Ok(Submission::Accepted(r))
            } else {
                Err(Error::RequestConflict)
            };
        }
        match &cmd.action {
            Action::Send {
                profile_revision,
                text,
            } => {
                if self.summary()?.phase == antigem_store::Phase::Review {
                    return Err(Error::DeliveryUnknown);
                }
                if !self.enabled {
                    return Err(Error::Unavailable);
                }
                if *profile_revision != self.profile.revision {
                    return Err(Error::RevisionConflict);
                }
                self.privacy.require_clean(text)?;
                if let Some(r) = self.store().queue(&cmd)? {
                    return Ok(Submission::Accepted(r));
                }
                if self.summary()?.phase != antigem_store::Phase::Idle
                    || self.store().next_queued()?.as_ref() != Some(&cmd)
                {
                    return Ok(Submission::Queued(cmd.client_request_id));
                }
                self.start_queued(now)?
                    .map(Submission::Accepted)
                    .ok_or(Error::Busy)
            }
            Action::Answer { text, .. } => {
                self.privacy.require_clean(text)?;
                self.engine
                    .submit(&actor, &cmd, now)
                    .map(Submission::Accepted)
            }
            Action::Decide { .. } => self
                .engine
                .submit(&actor, &cmd, now)
                .map(Submission::Accepted),
            Action::Stop { .. } => {
                let r = self.engine.submit(&actor, &cmd, now)?;
                self.active = None;
                self.effect = None;
                self.pending = None;
                self.continuation = Default::default();
                Ok(Submission::Accepted(r))
            }
        }
    }
    pub fn start_queued(&mut self, now: Clock) -> Result<Option<Receipt>> {
        if !self.enabled || self.summary()?.phase != antigem_store::Phase::Idle {
            return Err(Error::Busy);
        }
        let Some(c) = self.store().next_queued()? else {
            return Ok(None);
        };
        let Action::Send {
            profile_revision,
            text,
        } = &c.action
        else {
            return Err(Error::WrongBinding);
        };
        if *profile_revision != self.profile.revision {
            return Err(Error::RevisionConflict);
        }
        self.privacy.require_clean(text)?;
        let actor = self.store().actor().clone();
        let r = self.engine.submit(&actor, &c, now)?;
        self.continuation = Default::default();
        self.spend = Spend::new(self.profile.route.cap_micros);
        Ok(Some(r))
    }
}
