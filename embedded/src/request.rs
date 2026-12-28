//! Host callbacks carry the opaque route returned for this exact attempt.
//! The host owns the socket and vault. Rust owns approval, decoding and time.
use super::*;
use antigem_engine::{Frame, budget::AttemptSlot, spend::Reservation};
use antigem_providers::{
    host::HostExchange,
    plan::{Preparation, Scope},
    recovery::{Class, Delivery, Failure, Next, Operation, Stage},
};
use antigem_store::context::{Selection, SelectionOptions};

pub struct Preview {
    pub ticket: RequestId,
    pub text: String,
    _lease: Lease,
}
pub(super) struct Pending {
    ticket: RequestId,
    selected: Selection,
}
#[derive(Clone, Serialize, PartialEq, Eq, Debug)]
pub struct Route {
    pub ticket: RequestId,
    pub attempt: AttemptId,
    pub binding: Binding,
    pub destination: String,
    pub headers: BTreeMap<String, String>,
    pub credential: Option<Scope>,
    pub vault_version: Option<u64>,
    pub bytes: usize,
}
#[derive(Serialize)]
pub struct Countdown {
    pub stage: Stage,
    pub remaining_ms: u64,
    pub retry_in_ms: Option<u64>,
    pub next_wake_ms: Option<u64>,
    pub attempts: u16,
    pub ask: bool,
}
pub(super) struct Attempt {
    route: Route,
    selected: Selection,
    socket: HostExchange,
    timer: Operation,
    sent: bool,
    ask: bool,
    slot: Option<AttemptSlot>,
    charge: Reservation,
    _fence: Option<Box<dyn std::any::Any>>,
    _lease: Lease,
}
impl Attempt {
    fn persist(&self, engine: &Session<SqlStore>, now: Clock) -> Result<()> {
        let delivery = if self.sent {
            Delivery::Unknown
        } else {
            Delivery::Unsent
        };
        let mut snap = self
            .timer
            .checkpoint(now.monotonic_ms, now.unix_ms, delivery, None);
        snap.reserved_micros = self.selected.plan.manifest().reserved_micros;
        engine.checkpoint(&encode(&snap)?)
    }
}

impl Backend {
    /// Version refers to a scoped vault entry. No secret crosses this API.
    pub fn vault_changed(&mut self, version: Option<u64>, now: Clock) -> Result<()> {
        if version == Some(0) {
            return Err(Error::InvalidMessage);
        }
        if version != self.vault {
            #[cfg(feature = "side")]
            self.cancel_side();
            self.vault = version;
            self.pending = None;
            if self.active.is_some() && self.profile.credential.is_some() {
                self.abort_transport(Error::Authentication, now)?
            }
        }
        Ok(())
    }
    pub fn preview(&mut self, v: &Viewer, now: Clock) -> Result<Preview> {
        self.current(v)?;
        if self.profile.credential.is_some() && self.vault.is_none() {
            return Err(Error::Authentication);
        }
        let schemas = self
            .grants
            .iter()
            .filter(|(_, g)| g.expires_ms > now.unix_ms)
            .map(|(k, g)| (k.clone(), g.schema()))
            .collect::<BTreeMap<_, _>>();
        self.engine
            .expose(schemas.keys().cloned().collect(), vec![])?;
        let prep = Preparation {
            privacy: &self.privacy,
            schemas: &schemas,
            grant_generation: self.caps.generation,
            now: now.monotonic_ms,
            credential_version: self.profile.credential.as_ref().and(self.vault),
        };
        let selected = self.store().plan_context(
            &prep,
            &self.profile,
            self.engine.request().ok_or(Error::Busy)?,
            SelectionOptions {
                history: self.profile.preset != Preset::Blank,
                now_ms: now.unix_ms,
                continuation: Some(&self.continuation),
            },
        )?;
        let lease = self.store().budget().reserve(
            Kind::Request,
            Some(&self.binding().session_id),
            MAX_MESSAGE as u64 * 4,
        )?;
        let text = selected.plan.approval_text(MAX_MESSAGE)?;
        self.privacy.require_clean(&text)?;
        let ticket = RequestId::new(random_id("consent")?)?;
        self.pending = Some(Pending {
            ticket: ticket.clone(),
            selected,
        });
        Ok(Preview {
            ticket,
            text,
            _lease: lease,
        })
    }
    pub fn approve(&mut self, v: &Viewer, ticket: &RequestId, now: Clock) -> Result<Route> {
        self.current(v)?;
        let p = self
            .pending
            .take()
            .filter(|p| p.ticket == *ticket)
            .ok_or(Error::StaleReply)?;
        let plan = &p.selected.plan;
        let generation = self.caps.generation;
        let auth = plan.clone().authorize(generation, now.monotonic_ms)?;
        let manifest = plan.manifest();
        let slot = self.store().budget().begin_attempt(false)?;
        let lease = self.store().budget().reserve(
            Kind::Stream,
            Some(&self.binding().session_id),
            manifest.effective_response_bytes as u64 + 65536,
        )?;
        let charge = self.spend.reserve(manifest.reserved_micros)?;
        let key = random_id("attempt")?;
        let mut timer = Operation::new(
            manifest.recovery.clone(),
            now.monotonic_ms,
            manifest.max_attempts,
            u64::from_str_radix(&key[key.len() - 16..], 16).map_err(|_| Error::Protocol)?,
        )?;
        timer.start(now.monotonic_ms)?;
        let fence = self.store().fence()?;
        self.store()
            .commit_disclosure(&p.selected.report, now.unix_ms)?;
        let id = self.engine.dispatch(now)?;
        let route = Route {
            ticket: p.ticket,
            attempt: id.clone(),
            binding: self.binding().clone(),
            destination: plan.endpoint().into(),
            headers: plan.headers().clone(),
            credential: plan.scope().cloned(),
            vault_version: plan.version(),
            bytes: plan.payload().len(),
        };
        let socket =
            HostExchange::open(auth, id, generation, now.monotonic_ms, self.privacy.clone())?;
        self.active = Some(Attempt {
            route: route.clone(),
            selected: p.selected,
            socket,
            timer,
            sent: false,
            ask: false,
            slot: Some(slot),
            charge,
            _fence: fence,
            _lease: lease,
        });
        self.persist(now)?;
        Ok(route)
    }
    fn persist(&self, now: Clock) -> Result<()> {
        self.active
            .as_ref()
            .ok_or(Error::StaleReply)?
            .persist(&self.engine, now)
    }
    pub(super) fn abort_transport(&mut self, cause: Error, now: Clock) -> Result<()> {
        if let Some(mut a) = self.active.take() {
            a.socket.cancel();
            self.continuation = Default::default();
            self.engine.fail(
                if a.sent {
                    Error::DeliveryUnknown
                } else {
                    cause
                },
                now,
            )?;
        }
        Ok(())
    }
    fn check_route(&mut self, route: &Route, now: Clock) -> Result<()> {
        let a = self
            .active
            .as_ref()
            .filter(|a| a.route == *route)
            .ok_or(Error::StaleReply)?;
        let report = &a.selected.report;
        let valid = self
            .store()
            .guard_context(report.revision, report.epoch)
            .and_then(|_| self.store().ensure_fresh(now.unix_ms));
        if let Err(e) = valid {
            self.abort_transport(e, now)?;
            return Err(e);
        }
        if now.monotonic_ms >= a.timer.deadline().0 {
            self.engine.transport(
                &route.attempt,
                Data::AttemptTimedOut {
                    stage: format!("{:?}", a.timer.deadline().1),
                },
                now,
            )?;
            self.abort_transport(Error::Timeout, now)?;
            return Err(Error::Timeout);
        }
        Ok(())
    }
    pub fn countdown(&self, v: &Viewer, now: Clock) -> Result<Option<Countdown>> {
        self.current(v)?;
        Ok(self.active.as_ref().map(|a| Countdown {
            stage: a.timer.stage(),
            attempts: a.timer.attempts(),
            ask: a.ask,
            remaining_ms: a.timer.deadline().0.saturating_sub(now.monotonic_ms),
            next_wake_ms: a.timer.next_wake(),
            retry_in_ms: a
                .timer
                .waiting()
                .map(|at| at.saturating_sub(now.monotonic_ms)),
        }))
    }
    pub fn tick(&mut self, route: &Route, now: Clock) -> Result<()> {
        self.check_route(route, now)?;
        let a = self.active.as_mut().ok_or(Error::StaleReply)?;
        if a.timer.warn(now.monotonic_ms) {
            self.engine.transport(
                &route.attempt,
                Data::ResponseSlow {
                    stage: format!("{:?}", a.timer.stage()),
                    elapsed_ms: a
                        .selected
                        .plan
                        .manifest()
                        .recovery
                        .slow_warning_ms
                        .unwrap_or(0),
                },
                now,
            )?;
        }
        Ok(())
    }
    pub fn extend_once(
        &mut self,
        v: &Viewer,
        route: &Route,
        extra_ms: u64,
        now: Clock,
    ) -> Result<()> {
        self.current(v)?;
        self.check_route(route, now)?;
        self.active
            .as_mut()
            .ok_or(Error::StaleReply)?
            .timer
            .extend(now.monotonic_ms, extra_ms)?;
        self.persist(now)
    }
    pub fn disable_retries(&mut self, v: &Viewer, route: &Route, now: Clock) -> Result<()> {
        self.current(v)?;
        self.check_route(route, now)?;
        let a = self.active.as_mut().ok_or(Error::StaleReply)?;
        a.timer.disable_retries();
        a.persist(&self.engine, now)?;
        if !a.timer.active() {
            self.abort_transport(Error::Cancelled, now)?
        }
        Ok(())
    }
    /// Only a failure before releasing the first byte can schedule a retry.
    pub fn failed(
        &mut self,
        route: &Route,
        class: Class,
        minimum_ms: u64,
        now: Clock,
    ) -> Result<Next> {
        self.check_route(route, now)?;
        let a = self.active.as_mut().ok_or(Error::StaleReply)?;
        if a.timer.waiting().is_some() {
            return Err(Error::StaleReply);
        }
        let mut f = Failure::new(
            class,
            if a.sent {
                Delivery::Unknown
            } else {
                Delivery::Unsent
            },
        );
        f.retry_after_ms = minimum_ms;
        let next = a.timer.failure(f, now.monotonic_ms);
        match next {
            Next::Retry { at, ask, .. } => {
                a.ask = ask;
                a.slot = None;
                self.engine.transport(
                    &route.attempt,
                    Data::RetryScheduled {
                        delay_ms: at.saturating_sub(now.monotonic_ms),
                        ask,
                    },
                    now,
                )?;
                self.persist(now)?;
            }
            Next::Stop(e) => self.abort_transport(e, now)?,
            Next::Review | Next::Lookup => self.abort_transport(Error::DeliveryUnknown, now)?,
        }
        Ok(next)
    }
    pub fn retry(&mut self, route: &Route, approval: Option<&Viewer>, now: Clock) -> Result<Route> {
        self.check_route(route, now)?;
        if let Some(v) = approval {
            self.current(v)?
        }
        let a = self.active.as_mut().ok_or(Error::StaleReply)?;
        if a.sent || a.timer.waiting().is_none_or(|at| at > now.monotonic_ms) {
            return Err(Error::Busy);
        }
        if a.ask && approval.is_none() {
            return Err(Error::Denied);
        }
        let auth = a
            .selected
            .plan
            .clone()
            .authorize(self.caps.generation, now.monotonic_ms)?;
        let slot = self.engine.store().budget().begin_attempt(false)?;
        if a.ask {
            a.timer.approve_retry()?;
            a.ask = false
        }
        a.timer.start(now.monotonic_ms)?;
        let id = self.engine.retry(&route.attempt, now)?;
        a.socket = HostExchange::open(
            auth,
            id.clone(),
            self.caps.generation,
            now.monotonic_ms,
            self.privacy.clone(),
        )?;
        a.route.attempt = id;
        a.slot = Some(slot);
        a.persist(&self.engine, now)?;
        Ok(a.route.clone())
    }
    pub fn upload(
        &mut self,
        route: &Route,
        offset: usize,
        bytes: &mut [u8],
        now: Clock,
    ) -> Result<usize> {
        self.check_route(route, now)?;
        let a = self.active.as_mut().ok_or(Error::StaleReply)?;
        if a.timer.waiting().is_some() {
            return Err(Error::Busy);
        }
        if !a.sent {
            if offset != 0 || bytes.is_empty() {
                return Err(Error::CursorGap);
            }
            a.selected
                .plan
                .check(self.caps.generation, now.monotonic_ms)?;
            self.engine
                .transport(&route.attempt, Data::UploadStarted {}, now)?;
            a.sent = true;
            a.charge.dispatch();
            a.persist(&self.engine, now)?;
        }
        let count = a
            .socket
            .upload(&route.attempt, self.caps.generation, offset, bytes)?;
        if count > 0 {
            a.timer.progress(
                if offset + count == route.bytes {
                    Stage::Headers
                } else {
                    Stage::Upload
                },
                now.monotonic_ms,
            )
        }
        Ok(count)
    }
    pub fn headers(&mut self, route: &Route, status: u16, now: Clock) -> Result<()> {
        self.check_route(route, now)?;
        let a = self.active.as_mut().ok_or(Error::StaleReply)?;
        if !a.sent {
            return Err(Error::StaleReply);
        }
        if let Err(e) = a
            .socket
            .headers(&route.attempt, self.caps.generation, status)
        {
            if e == Error::DeliveryUnknown {
                self.abort_transport(e, now)?
            }
            return Err(e);
        }
        a.timer.progress(Stage::FirstEvent, now.monotonic_ms);
        Ok(())
    }
    pub fn receive(&mut self, route: &Route, offset: u64, bytes: &[u8], now: Clock) -> Result<()> {
        self.check_route(route, now)?;
        let a = self.active.as_mut().ok_or(Error::StaleReply)?;
        let batch = match a
            .socket
            .receive(&route.attempt, self.caps.generation, offset, bytes)
        {
            Ok(b) => b,
            Err(e @ (Error::CursorGap | Error::StaleReply)) => return Err(e),
            Err(e) => {
                self.abort_transport(e, now)?;
                return Err(e);
            }
        };
        if batch.progress {
            a.timer.progress(Stage::StreamIdle, now.monotonic_ms)
        }
        self.frames(route, batch.frames, now)
    }
    pub fn finish(&mut self, route: &Route, now: Clock) -> Result<()> {
        self.check_route(route, now)?;
        let a = self.active.as_mut().ok_or(Error::StaleReply)?;
        if !a.sent {
            return Err(Error::StaleReply);
        }
        match a
            .socket
            .finish_with_details(&route.attempt, self.caps.generation)
        {
            Ok(b) => {
                if let Err(e) = self.continuation.extend(b.continuation) {
                    self.abort_transport(e, now)?;
                    return Err(e);
                }
                self.frames(route, b.batch.frames, now)?;
                if self.engine.state() == State::Finished {
                    self.continuation = Default::default()
                }
            }
            Err(e) => {
                self.abort_transport(e, now)?;
                return Err(e);
            }
        }
        if self.active.is_some() {
            self.abort_transport(Error::Protocol, now)?;
            return Err(Error::Protocol);
        }
        Ok(())
    }
    fn frames(&mut self, route: &Route, frames: Vec<Frame>, now: Clock) -> Result<()> {
        for f in frames {
            self.engine.receive(&route.attempt, f, now)?;
        }
        if self.engine.state() != State::Streaming {
            let a = self.active.take().ok_or(Error::StaleReply)?;
            a.charge.settle(None)?;
        }
        Ok(())
    }
}
