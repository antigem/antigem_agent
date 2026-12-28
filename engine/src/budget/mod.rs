//! Shared admission control. Leases account for backing capacity, including
//! transient replacement allocations. A clone shares a lease only with the
//! same backing allocation. Control space never becomes ordinary capacity.
mod config;
use antigem_contract::{Error, Result, SessionId};
pub use config::*;
use serde::Serialize;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
pub const MIB: u64 = 1 << 20;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Control,
    Sqlite,
    Window,
    Inactive,
    Request,
    Stream,
    Tool,
    Job,
    Artifact,
    Child,
    Media,
    Queue,
    Cache,
    Discovery,
    Workflow,
}
#[derive(Debug, Default, Clone, Serialize)]
pub struct Stats {
    pub current: u64,
    pub peak: u64,
    pub control: u64,
    pub blocked: u64,
    pub leases: u64,
    pub decoders: u64,
    pub provider_attempts: u64,
    pub side_requests: u64,
    pub background_attempts: u64,
    pub active_children: u64,
    pub peak_children: u64,
    pub workflow_workers: u64,
    pub peak_decoders: u64,
    pub pressure: bool,
    pub pending: bool,
    pub evictions: u64,
    pub spilled: u64,
    pub categories: BTreeMap<Kind, u64>,
    pub chats: BTreeMap<SessionId, u64>,
    pub last_limit: Option<&'static str>,
    pub rss_bytes: Option<u64>,
}
struct State {
    policy: Resources,
    stats: Stats,
    hold_until: Option<Instant>,
    last_sample: Option<Instant>,
    by_chat: BTreeMap<(SessionId, Kind), u64>,
    children: std::collections::BTreeSet<SessionId>,
}
#[derive(Clone)]
pub struct Budget(Arc<Mutex<State>>);
/// Enforces process-wide concurrency even across unrelated task trees.
pub struct ChildSlot(Budget, SessionId);
impl Drop for ChildSlot {
    fn drop(&mut self) {
        let mut state = self.0.state();
        state.children.remove(&self.1);
        state.stats.active_children -= 1;
        state.refresh()
    }
}
pub struct AttemptSlot(Budget, bool, bool);
impl Drop for AttemptSlot {
    fn drop(&mut self) {
        let mut s = self.0.state();
        s.stats.provider_attempts -= 1;
        if self.2 {
            s.stats.background_attempts -= 1
        }
        if self.1 {
            s.stats.side_requests -= 1
        }
    }
}
pub struct WorkflowSlot(Budget);
impl Drop for WorkflowSlot {
    fn drop(&mut self) {
        self.0.state().stats.workflow_workers -= 1;
    }
}
pub struct DecodeSlot(Budget);
impl Drop for DecodeSlot {
    fn drop(&mut self) {
        self.0.state().stats.decoders -= 1
    }
}
struct Charge {
    pool: Budget,
    kind: Kind,
    chat: Option<SessionId>,
    bytes: u64,
}
#[derive(Clone)]
pub struct Lease(Arc<Charge>);
impl Lease {
    pub fn bytes(&self) -> u64 {
        self.0.bytes
    }
}
impl std::fmt::Debug for Lease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Lease").field(&self.bytes()).finish()
    }
}
impl Drop for Charge {
    fn drop(&mut self) {
        let mut state = self.pool.0.lock().unwrap_or_else(|e| e.into_inner());
        state.stats.current -= self.bytes;
        state.stats.leases -= 1;
        if self.kind == Kind::Control {
            state.stats.control -= self.bytes
        }
        if let Some(chat) = &self.chat {
            if self.kind != Kind::Control {
                release(&mut state.stats.chats, chat, self.bytes);
                release(&mut state.by_chat, &(chat.clone(), self.kind), self.bytes);
            }
        }
        release(&mut state.stats.categories, &self.kind, self.bytes);
        state.refresh();
    }
}
fn release<K: Ord>(map: &mut BTreeMap<K, u64>, key: &K, n: u64) {
    if let Some(v) = map.get_mut(key) {
        *v -= n;
        if *v == 0 {
            map.remove(key);
        }
    }
}
impl State {
    fn chat_capacity(&self, id: &SessionId) -> u64 {
        if self.children.contains(id) {
            self.policy.children.per_child_mib * MIB
        } else {
            self.policy.foreground_chat_mib * MIB
        }
    }
    fn excess(&self) -> bool {
        let p = &self.policy;
        self.stats.current > p.budget_mib * MIB
            || self.stats.current - self.stats.control
                > (p.budget_mib - p.control_reserve_mib) * MIB
            || self
                .stats
                .chats
                .iter()
                .any(|(id, n)| *n > self.chat_capacity(id))
            || self
                .stats
                .categories
                .iter()
                .any(|(&k, &n)| n > self.limit(k))
            || self
                .by_chat
                .iter()
                .any(|((_, k), n)| *n > self.chat_limit(*k))
    }
    fn limit(&self, k: Kind) -> u64 {
        let p = self.policy;
        match k {
            Kind::Control => p.control_reserve_mib * MIB,
            Kind::Sqlite => (p.sqlite.cache_total_mib + p.sqlite.mapped_mib) * MIB,
            Kind::Job => p.tools.job_buffers_mib * MIB,
            Kind::Discovery => p.context.schema_cache_mib * MIB,
            Kind::Workflow => p.tools.workflow_mib * MIB,
            Kind::Inactive => p.inactive_total_mib * MIB,
            _ => (p.budget_mib - p.control_reserve_mib) * MIB,
        }
    }
    fn chat_limit(&self, k: Kind) -> u64 {
        let p = self.policy;
        match k {
            Kind::Media => p.images.decoded_total_mib * MIB,
            Kind::Window => p.history.window_mib * MIB,
            Kind::Child => p.children.per_child_mib * MIB,
            Kind::Queue => p.queues.display_kib * 1024,
            _ => p.foreground_chat_mib * MIB,
        }
    }
    fn pressure(&mut self) {
        self.stats.pressure = true;
        self.hold_until =
            Some(Instant::now() + Duration::from_millis(self.policy.recovery_delay_ms));
    }
    fn refresh(&mut self) {
        self.stats.pending = self.excess();
        if self.stats.pending
            || self.stats.current * 100
                >= self.policy.budget_mib * MIB * self.policy.trim_start_percent
        {
            self.pressure()
        } else if self.stats.current * 100
            <= self.policy.budget_mib * MIB * self.policy.trim_target_percent
            && self.hold_until.is_none_or(|t| t <= Instant::now())
        {
            self.stats.pressure = false;
        }
    }
    fn reject(&mut self, reason: &'static str) -> Result<Lease> {
        self.stats.last_limit = Some(reason);
        self.stats.blocked += 1;
        self.pressure();
        Err(Error::Budget)
    }
}
impl Budget {
    pub fn new(policy: Resources) -> Result<Self> {
        policy.validate()?;
        Ok(Self(Arc::new(Mutex::new(State {
            policy,
            stats: Stats::default(),
            hold_until: None,
            last_sample: None,
            by_chat: BTreeMap::new(),
            children: Default::default(),
        }))))
    }
    pub fn process() -> Self {
        static POOL: OnceLock<Budget> = OnceLock::new();
        POOL.get_or_init(|| Self::new(Resources::default()).expect("built-in policy"))
            .clone()
    }
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn policy(&self) -> Resources {
        self.state().policy
    }
    pub fn stats(&self) -> Stats {
        let mut s = self.state();
        s.refresh();
        s.stats.clone()
    }
    pub fn reload(&self, policy: Resources) -> Result<()> {
        policy.validate()?;
        let mut s = self.state();
        s.policy = policy;
        s.refresh();
        Ok(())
    }
    pub fn pressure(&self) {
        self.state().pressure()
    }
    pub fn evicted(&self) {
        self.state().stats.evictions += 1
    }
    pub fn spilled(&self, n: u64) {
        let mut s = self.state();
        s.stats.spilled = s.stats.spilled.saturating_add(n)
    }
    /// Called at work boundaries, never from a periodic idle worker.
    pub fn sample(&self) {
        let mut s = self.state();
        if s.last_sample
            .is_some_and(|t| t.elapsed() < Duration::from_millis(500))
        {
            return;
        }
        s.last_sample = Some(Instant::now());
        #[cfg(target_os = "linux")]
        if let Ok(text) = std::fs::read_to_string("/proc/self/status") {
            if let Some(rss) = text.lines().find_map(|l| {
                l.strip_prefix("VmRSS:")?
                    .split_whitespace()
                    .next()?
                    .parse::<u64>()
                    .ok()
            }) {
                s.stats.rss_bytes = Some(rss * 1024);
                if rss > s.policy.budget_mib * 1024 {
                    s.pressure()
                }
            }
        }
    }
    pub fn child_available(&self, id: &SessionId) -> Option<u64> {
        let s = self.state();
        s.children.contains(id).then(|| {
            s.chat_capacity(id)
                .saturating_sub(s.stats.chats.get(id).copied().unwrap_or(0))
        })
    }
    pub fn begin_child(&self, id: &SessionId) -> Result<ChildSlot> {
        let mut s = self.state();
        s.refresh();
        if s.stats.active_children >= s.policy.children.max_active || s.children.contains(id) {
            return Err(Error::Busy);
        }
        if s.stats.pending
            || s.stats.chats.get(id).copied().unwrap_or(0) > s.policy.children.per_child_mib * MIB
        {
            return Err(Error::Budget);
        }
        s.children.insert(id.clone());
        s.stats.active_children += 1;
        s.stats.peak_children = s.stats.peak_children.max(s.stats.active_children);
        Ok(ChildSlot(self.clone(), id.clone()))
    }
    pub fn begin_attempt(&self, side: bool) -> Result<AttemptSlot> {
        self.begin_scoped_attempt(side, false)
    }
    pub fn begin_scoped_attempt(&self, side: bool, child: bool) -> Result<AttemptSlot> {
        let mut s = self.state();
        s.refresh();
        let auxiliary = side || child;
        // Leave a lane for the foreground. A single-lane host serializes all work.
        if auxiliary
            && s.stats.background_attempts
                >= s.policy
                    .provider
                    .concurrent_attempts
                    .saturating_sub(1)
                    .max(1)
            || s.stats.provider_attempts >= s.policy.provider.concurrent_attempts
            || side
                && (s.stats.pressure
                    || s.stats.side_requests >= s.policy.children.side_requests
                    || s.stats.side_requests + 1 >= s.policy.provider.concurrent_attempts)
        {
            return Err(Error::Busy);
        }
        s.stats.provider_attempts += 1;
        if side {
            s.stats.side_requests += 1
        }
        if auxiliary {
            s.stats.background_attempts += 1;
        }
        Ok(AttemptSlot(self.clone(), side, auxiliary))
    }
    pub fn begin_workflow(&self) -> Result<WorkflowSlot> {
        let mut s = self.state();
        // A workflow never needs a second interpreter to service a call.
        if s.stats.workflow_workers >= s.policy.tools.parallel_reads.min(8) {
            return Err(Error::Busy);
        }
        s.stats.workflow_workers += 1;
        Ok(WorkflowSlot(self.clone()))
    }
    pub fn begin_decode(&self) -> Result<DecodeSlot> {
        let mut s = self.state();
        if s.stats.decoders >= s.policy.images.concurrent_decodes {
            return Err(Error::Busy);
        }
        s.stats.decoders += 1;
        s.stats.peak_decoders = s.stats.peak_decoders.max(s.stats.decoders);
        Ok(DecodeSlot(self.clone()))
    }
    pub fn reserve(&self, kind: Kind, chat: Option<&SessionId>, bytes: u64) -> Result<Lease> {
        let mut s = self.state();
        let n = bytes.max(128);
        let total = s.stats.current.checked_add(n).ok_or(Error::Budget)?;
        // During a decrease the earlier reservations are draining. Keep the
        // protected control share available even above the new ordinary limit.
        if total > s.policy.budget_mib * MIB && !(s.stats.pending && kind == Kind::Control) {
            return s.reject("budget_mib");
        }
        if kind != Kind::Control {
            if s.stats.pending
                || total - s.stats.control
                    > (s.policy.budget_mib - s.policy.control_reserve_mib) * MIB
            {
                return s.reject("ordinary capacity");
            }
            if let Some(id) = chat {
                if s.stats.chats.get(id).copied().unwrap_or(0) + n > s.chat_capacity(id) {
                    return s.reject("foreground_chat_mib");
                }
                if s.by_chat.get(&(id.clone(), kind)).copied().unwrap_or(0) + n > s.chat_limit(kind)
                {
                    return s.reject("chat category");
                }
            }
        }
        if s.stats.categories.get(&kind).copied().unwrap_or(0) + n > s.limit(kind) {
            return s.reject("category");
        }
        if kind == Kind::Control {
            s.stats.control += n
        } else if let Some(id) = chat {
            *s.stats.chats.entry(id.clone()).or_default() += n;
            *s.by_chat.entry((id.clone(), kind)).or_default() += n;
        }
        s.stats.current = total;
        s.stats.peak = s.stats.peak.max(total);
        s.stats.leases += 1;
        *s.stats.categories.entry(kind).or_default() += n;
        s.refresh();
        Ok(Lease(Arc::new(Charge {
            pool: self.clone(),
            kind,
            chat: chat.cloned(),
            bytes: n,
        })))
    }
}
