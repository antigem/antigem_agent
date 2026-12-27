//! Request-local monotonic state. The host schedules a single next wakeup.
//! No transport-provided status code by itself proves non-acceptance.
use antigem_contract::{Error, Result};
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Off,
    Ask,
    SafeAutomatic,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Curve {
    Fixed,
    Linear,
    Exponential,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    pub mode: Mode,
    pub max_retries: u16,
    pub on_network_error: Option<Mode>,
    pub on_rate_limit: Option<Mode>,
    pub on_provider_error: Option<Mode>,
    pub connect_timeout_ms: Option<u64>,
    pub upload_idle_timeout_ms: Option<u64>,
    pub headers_timeout_ms: Option<u64>,
    pub first_event_timeout_ms: Option<u64>,
    pub stream_idle_timeout_ms: Option<u64>,
    pub slow_warning_ms: Option<u64>,
    pub attempt_timeout_ms: u64,
    pub overall_timeout_ms: u64,
    pub offline_wait_ms: Option<u64>,
    pub backoff: Curve,
    pub multiplier: u16,
    pub initial_delay_ms: u64,
    pub max_delay_ms: u64,
    pub jitter_percent: u8,
    pub max_auto_server_wait_ms: u64,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            mode: Mode::SafeAutomatic,
            max_retries: 1,
            on_network_error: None,
            on_rate_limit: None,
            on_provider_error: None,
            connect_timeout_ms: Some(10000),
            upload_idle_timeout_ms: Some(30000),
            headers_timeout_ms: Some(60000),
            first_event_timeout_ms: Some(90000),
            stream_idle_timeout_ms: Some(45000),
            slow_warning_ms: Some(20000),
            attempt_timeout_ms: 300000,
            overall_timeout_ms: 480000,
            offline_wait_ms: Some(30000),
            backoff: Curve::Exponential,
            multiplier: 2,
            initial_delay_ms: 1000,
            max_delay_ms: 30000,
            jitter_percent: 100,
            max_auto_server_wait_ms: 90000,
        }
    }
}
pub const MAX_TIME: u64 = 86_400_000;
impl Policy {
    pub fn validate(&self) -> Result<()> {
        if self.max_retries > 32
            || self.multiplier == 0
            || self.jitter_percent > 100
            || [
                self.connect_timeout_ms,
                self.upload_idle_timeout_ms,
                self.headers_timeout_ms,
                self.first_event_timeout_ms,
                self.stream_idle_timeout_ms,
                self.slow_warning_ms,
                self.offline_wait_ms,
                Some(self.attempt_timeout_ms),
                Some(self.overall_timeout_ms),
                Some(self.initial_delay_ms),
                Some(self.max_delay_ms),
                Some(self.max_auto_server_wait_ms),
            ]
            .into_iter()
            .flatten()
            .any(|t| !(1..=MAX_TIME).contains(&t))
        {
            return Err(Error::InvalidMessage);
        }
        Ok(())
    }
    pub fn max_attempts(&self) -> u16 {
        if self.mode == Mode::Off {
            1
        } else {
            self.max_retries.saturating_add(1)
        }
    }
    pub fn delay(&self, n: u16, random: u64) -> u64 {
        let factor = match self.backoff {
            Curve::Fixed => 1,
            Curve::Linear => n as u64,
            Curve::Exponential => {
                u64::from(self.multiplier).saturating_pow(n.saturating_sub(1).into())
            }
        };
        let cap = self
            .initial_delay_ms
            .saturating_mul(factor)
            .min(self.max_delay_ms);
        let span = cap.saturating_mul(self.jitter_percent.into()) / 100;
        cap.saturating_sub(random % (span + 1)).max(10)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    Capacity,
    Offline,
    Connect,
    Upload,
    Headers,
    FirstEvent,
    StreamIdle,
    Attempt,
    Overall,
    Backoff,
    Decision,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Class {
    Network,
    Rate,
    Provider,
    ExpiredCredential,
    Credential,
    Quota,
    Certificate,
    Invalid,
    Partial,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Delivery {
    Unsent,
    Rejected,
    Unknown,
    Accepted,
    /// The host obtained a route-specific guarantee for this immutable operation.
    Deduplicated {
        valid_until: u64,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Next {
    Retry { at: u64, ask: bool, refresh: bool },
    Stop(Error),
    Review,
    Lookup,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hint {
    None,
    Malformed,
    Expired,
    Delay(u64),
}
pub fn retry_after(value: Option<&str>, now: SystemTime) -> Hint {
    let Some(s) = value.map(str::trim) else {
        return Hint::None;
    };
    if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
        return Hint::Delay(s.parse::<u64>().unwrap_or(u64::MAX).saturating_mul(1000));
    }
    match httpdate::parse_http_date(s) {
        Err(_) => Hint::Malformed,
        Ok(t) => match t.duration_since(now) {
            Ok(d) if !d.is_zero() => {
                Hint::Delay(d.as_nanos().div_ceil(1_000_000).min(u64::MAX as u128) as u64)
            }
            _ => Hint::Expired,
        },
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Failure {
    pub class: Class,
    pub delivery: Delivery,
    pub retry_after_ms: u64,
    pub shared_until: u64,
    pub lookup_available: bool,
    pub refresh_available: bool,
}
impl Failure {
    pub fn new(class: Class, delivery: Delivery) -> Self {
        Self {
            class,
            delivery,
            retry_after_ms: 0,
            shared_until: 0,
            lookup_available: false,
            refresh_available: false,
        }
    }
}

/// All instants are milliseconds on the same host clock. Persist relative
/// allowances and a separate wall-clock checkpoint across process restarts.
#[derive(Clone, Debug, Serialize)]
pub struct Operation {
    policy: Policy,
    started: u64,
    overall: u64,
    attempt_end: u64,
    stage_started: u64,
    stage: Stage,
    uploaded: Option<u64>,
    last_progress: u64,
    warned: bool,
    extension: u64,
    extended: bool,
    attempts: u16,
    limit: u16,
    disabled: bool,
    cancelled: bool,
    revoked: bool,
    stopped: bool,
    waiting: Option<u64>,
    needs_approval: bool,
    refresh_used: bool,
    valid_until: Option<u64>,
    random: u64,
}
impl Operation {
    pub fn new(policy: Policy, now: u64, limit: u16, seed: u64) -> Result<Self> {
        policy.validate()?;
        Ok(Self {
            started: now,
            overall: now.saturating_add(policy.overall_timeout_ms),
            attempt_end: u64::MAX,
            stage_started: now,
            stage: Stage::Capacity,
            uploaded: None,
            last_progress: now,
            warned: false,
            extension: 0,
            extended: false,
            attempts: 0,
            limit: limit.min(policy.max_attempts()),
            disabled: false,
            cancelled: false,
            revoked: false,
            stopped: false,
            waiting: None,
            needs_approval: false,
            refresh_used: false,
            valid_until: None,
            random: seed,
            policy,
        })
    }
    pub fn attempts(&self) -> u16 {
        self.attempts
    }
    pub fn stage(&self) -> Stage {
        self.stage
    }
    pub fn waiting(&self) -> Option<u64> {
        self.waiting
    }
    pub fn overall(&self) -> u64 {
        self.overall
    }
    pub fn active(&self) -> bool {
        !self.stopped
    }
    pub fn stop(&mut self) {
        self.stopped = true;
        self.waiting = None;
    }
    pub fn cancel(&mut self) {
        self.cancelled = true;
        self.stop();
    }
    pub fn revoke(&mut self) {
        self.revoked = true;
        self.stop();
    }
    pub fn disable_retries(&mut self) {
        self.disabled = true;
        if self.waiting.is_some() {
            self.stop();
        }
    }
    pub fn approve_retry(&mut self) -> Result<()> {
        if !self.needs_approval || self.stopped {
            return Err(Error::StaleReply);
        }
        self.needs_approval = false;
        self.stage = Stage::Backoff;
        Ok(())
    }
    pub fn offline(&mut self, now: u64) -> Result<()> {
        if self.stage != Stage::Capacity || self.stopped {
            return Err(Error::Busy);
        }
        if self.policy.offline_wait_ms.is_none() {
            self.stop();
            return Err(Error::Unavailable);
        }
        self.progress(Stage::Offline, now);
        Ok(())
    }
    pub fn start(&mut self, now: u64) -> Result<u16> {
        if self.cancelled {
            return Err(Error::Cancelled);
        }
        if self.revoked {
            return Err(Error::Denied);
        }
        if self.stopped || self.attempts >= self.limit || (self.attempts > 0 && self.disabled) {
            return Err(Error::Budget);
        }
        if self.waiting.is_some_and(|t| now < t)
            || self.needs_approval
            || (self.attempts > 0 && self.waiting.is_none())
        {
            return Err(Error::Busy);
        }
        if now >= self.deadline().0 || self.valid_until.is_some_and(|v| v <= now) {
            self.stop();
            return Err(Error::Timeout);
        }
        self.attempts += 1;
        self.waiting = None;
        self.attempt_end = now.saturating_add(self.policy.attempt_timeout_ms);
        self.uploaded = None;
        self.progress(Stage::Connect, now);
        Ok(self.attempts)
    }
    pub fn progress(&mut self, stage: Stage, now: u64) {
        if self.stopped {
            return;
        }
        if stage == Stage::Headers && self.uploaded.is_none() {
            self.uploaded = Some(now);
        }
        self.stage = stage;
        self.stage_started = now;
        if stage != Stage::FirstEvent {
            self.last_progress = now;
            self.warned = false;
        }
        if stage != Stage::FirstEvent {
            self.extension = 0;
        }
    }
    pub fn extend(&mut self, now: u64, extra: u64) -> Result<()> {
        if self.extended
            || self.stopped
            || now >= self.deadline().0
            || !(1..=300000).contains(&extra)
            || self.waiting.is_some()
        {
            return Err(Error::Denied);
        }
        self.overall = self
            .overall
            .saturating_add(extra)
            .min(self.started.saturating_add(MAX_TIME));
        self.attempt_end = self.attempt_end.saturating_add(extra);
        self.extension = extra;
        self.extended = true;
        Ok(())
    }
    pub fn deadline(&self) -> (u64, Stage) {
        let mut end = (self.overall, Stage::Overall);
        if self.attempt_end < end.0 {
            end = (self.attempt_end, Stage::Attempt)
        }
        let p = &self.policy;
        let timer = match self.stage {
            Stage::Offline => p.offline_wait_ms,
            Stage::Connect => p.connect_timeout_ms,
            Stage::Upload => p.upload_idle_timeout_ms,
            Stage::Headers => p.headers_timeout_ms,
            Stage::StreamIdle => p.stream_idle_timeout_ms,
            _ => None,
        };
        if let Some(ms) = timer {
            let t = self
                .stage_started
                .saturating_add(ms)
                .saturating_add(self.extension);
            if t < end.0 {
                end = (t, self.stage)
            }
        }
        if matches!(self.stage, Stage::Headers | Stage::FirstEvent) {
            if let (Some(start), Some(ms)) = (self.uploaded, p.first_event_timeout_ms) {
                let t = start.saturating_add(ms).saturating_add(self.extension);
                if t < end.0 {
                    end = (t, Stage::FirstEvent)
                }
            }
        }
        end
    }
    pub fn next_wake(&self) -> Option<u64> {
        if self.stopped {
            return None;
        }
        let deadline = self.deadline().0;
        if let Some(at) = self.waiting {
            return Some(if self.needs_approval {
                deadline
            } else {
                at.min(deadline)
            });
        }
        Some(if self.warned {
            deadline
        } else {
            self.policy.slow_warning_ms.map_or(deadline, |ms| {
                deadline.min(self.last_progress.saturating_add(ms))
            })
        })
    }
    pub fn warn(&mut self, now: u64) -> bool {
        if !self.stopped
            && !self.warned
            && self.waiting.is_none()
            && self
                .policy
                .slow_warning_ms
                .is_some_and(|ms| now >= self.last_progress.saturating_add(ms))
        {
            self.warned = true;
            true
        } else {
            false
        }
    }
    pub fn failure(&mut self, f: Failure, now: u64) -> Next {
        if self.stopped || self.waiting.is_some() || self.attempts == 0 {
            return Next::Stop(Error::StaleReply);
        }
        let next = self.classify(f, now);
        match next {
            Next::Retry { at, ask, refresh } => {
                self.waiting = Some(at);
                self.needs_approval = ask;
                self.refresh_used |= refresh;
                self.valid_until = match f.delivery {
                    Delivery::Deduplicated { valid_until } => Some(valid_until),
                    _ => None,
                };
                self.attempt_end = u64::MAX;
                self.stage = if ask { Stage::Decision } else { Stage::Backoff };
            }
            _ => self.stop(),
        }
        next
    }
    fn classify(&mut self, f: Failure, now: u64) -> Next {
        if matches!(f.delivery, Delivery::Unknown | Delivery::Accepted) {
            return if f.lookup_available {
                Next::Lookup
            } else {
                Next::Review
            };
        }
        if f.class == Class::Partial {
            return Next::Review;
        }
        let p = &self.policy;
        let (mode, err) = match f.class {
            Class::Network => (p.on_network_error, Error::Unavailable),
            Class::Rate => (p.on_rate_limit, Error::RateLimited),
            Class::Provider => (p.on_provider_error, Error::Protocol),
            Class::ExpiredCredential if f.refresh_available && !self.refresh_used => {
                (None, Error::Authentication)
            }
            Class::Credential | Class::ExpiredCredential => {
                return Next::Stop(Error::Authentication);
            }
            Class::Quota => return Next::Stop(Error::Budget),
            Class::Certificate => return Next::Stop(Error::Denied),
            _ => return Next::Stop(Error::Protocol),
        };
        let mode = mode.unwrap_or(p.mode);
        if mode == Mode::Off || self.disabled || self.attempts >= self.limit {
            return Next::Stop(err);
        }
        self.random = self
            .random
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let delay = p
            .delay(self.attempts, self.random >> 16)
            .max(f.retry_after_ms)
            .max(f.shared_until.saturating_sub(now));
        let at = now.saturating_add(delay);
        if let Delivery::Deduplicated { valid_until } = f.delivery {
            if at >= valid_until {
                return Next::Review;
            }
        }
        if at >= self.overall
            || f.retry_after_ms.max(f.shared_until.saturating_sub(now)) > p.max_auto_server_wait_ms
        {
            return Next::Stop(Error::Timeout);
        }
        Next::Retry {
            at,
            ask: mode == Mode::Ask,
            refresh: f.class == Class::ExpiredCredential,
        }
    }
}

use antigem_contract::RequestId;
/// A wall-clock discontinuity is a review boundary. Never recreate allowance
/// using a fresh profile or by assuming no time elapsed during shutdown.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttemptSnapshot {
    pub policy: Policy,
    pub attempts: u16,
    pub saved_ms: u64,
    pub remaining_ms: u64,
    pub eligible_ms: u64,
    pub delivery: Delivery,
    pub receipt: Option<RequestId>,
    pub reserved_micros: Option<u64>,
    pub retries_disabled: bool,
    pub extended: bool,
}
#[derive(Debug, Serialize, PartialEq, Eq)]
pub enum Restart {
    Review,
    Exhausted,
    EligibleAfter {
        wait_ms: u64,
        remaining_ms: u64,
        attempts_left: u16,
    },
}
impl AttemptSnapshot {
    pub fn restart(&self, wall_ms: u64) -> Restart {
        if wall_ms < self.saved_ms
            || !matches!(self.delivery, Delivery::Rejected | Delivery::Unsent)
        {
            return Restart::Review;
        }
        let remaining_ms = self.remaining_ms.saturating_sub(wall_ms - self.saved_ms);
        let wait_ms = self.eligible_ms.saturating_sub(wall_ms);
        let attempts_left = self.policy.max_attempts().saturating_sub(self.attempts);
        if self.retries_disabled || attempts_left == 0 || wait_ms >= remaining_ms {
            Restart::Exhausted
        } else {
            Restart::EligibleAfter {
                wait_ms,
                remaining_ms,
                attempts_left,
            }
        }
    }
}

impl Operation {
    pub fn checkpoint(
        &self,
        now: u64,
        wall: u64,
        delivery: Delivery,
        receipt: Option<RequestId>,
    ) -> AttemptSnapshot {
        AttemptSnapshot {
            policy: self.policy.clone(),
            attempts: self.attempts,
            saved_ms: wall,
            remaining_ms: self.overall.saturating_sub(now),
            eligible_ms: wall.saturating_add(self.waiting.unwrap_or(now).saturating_sub(now)),
            delivery,
            receipt,
            reserved_micros: None,
            retries_disabled: self.disabled,
            extended: self.extended,
        }
    }
}
