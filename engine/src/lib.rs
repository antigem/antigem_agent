//! One mailbox per binding. The owner invokes a single transition at a time.
//! Effects and transport I/O happen outside this loop, between committed states.
pub mod budget;
pub mod host;
pub mod spend;
pub mod steps;
mod store;
use antigem_contract::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, VecDeque},
    sync::{
        Arc,
        mpsc::{self, Receiver, SyncSender},
    },
};
pub use store::{EventPage, Memory, SessionStore};

#[derive(Clone, Copy, Default, Debug)]
pub struct Clock {
    pub unix_ms: u64,
    pub monotonic_ms: u64,
}
impl Clock {
    pub fn advance(&mut self, elapsed: u64) {
        self.unix_ms = self.unix_ms.saturating_add(elapsed);
        self.monotonic_ms = self.monotonic_ms.saturating_add(elapsed);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub id: CallId,
    pub name: String,
    pub arguments: serde_json::Value,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pair {
    pub call: Call,
    pub status: Status,
    pub content: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub text: String,
    pub profile_revision: u64,
    pub tools: Vec<String>,
    pub pairs: Vec<Pair>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Frame {
    Text(String),
    Usage { input: u64, output: u64 },
    Draft { call: CallId, bytes: u32 },
    Calls(Vec<Call>),
    Done,
    Interrupted,
    Failed(Error),
}
/// An owned replay is passive. It cannot resolve credentials or execute tools.
pub struct Replay(VecDeque<Frame>);
pub trait Transport<R> {
    type Stream;
    fn start(&mut self, request: &R, attempt: &AttemptId) -> Result<Self::Stream>;
}
impl Replay {
    pub fn new(frames: Vec<Frame>) -> Self {
        Self(frames.into())
    }
}
impl Transport<Request> for Replay {
    type Stream = std::collections::vec_deque::IntoIter<Frame>;
    fn start(&mut self, _: &Request, _: &AttemptId) -> Result<Self::Stream> {
        if self.0.is_empty() {
            return Err(Error::Unavailable);
        }
        Ok(std::mem::take(&mut self.0).into_iter())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Ready,
    Streaming,
    Proposed,
    Waiting(DecisionId),
    Authorized,
    Executing,
    Finished,
}
pub enum Review {
    Deny,
    Read,
    Ask(String),
    Confirm(String),
}
pub trait Tools {
    fn review_at(&mut self, call: &Call, _now: Clock) -> Review {
        self.review(call)
    }
    fn audit(&self) -> Option<Data> {
        None
    }
    fn approval_ms(&self) -> u64 {
        60000
    }

    fn review(&mut self, call: &Call) -> Review;
}
pub struct DenyAll;
impl Tools for DenyAll {
    fn review(&mut self, _: &Call) -> Review {
        Review::Deny
    }
}

/// An authority must revalidate the intent against its live grants and file state.
/// Deliberately neither Clone nor Deserialize.
pub struct Permit {
    _fence: Option<Box<dyn std::any::Any>>,
    actor: ActorId,
    effect: EffectId,
    call: Arc<Call>,
    binding: Binding,
    approved: bool,
    deadline: u64,
}
impl Permit {
    pub fn actor(&self) -> &ActorId {
        &self.actor
    }
    pub fn effect(&self) -> &EffectId {
        &self.effect
    }
    pub fn call(&self) -> &Call {
        &self.call
    }
    pub fn binding(&self) -> &Binding {
        &self.binding
    }
    pub fn approved(&self, now: Clock) -> bool {
        self.approved && now.monotonic_ms < self.deadline
    }
}
#[derive(Clone)]
struct Run {
    id: RunId,
    turn: TurnId,
    actor: ActorId,
    state: State,
    attempt: Option<AttemptId>,
    number: u16,
    started: bool,
    uploading: bool,
    retry_pending: bool,
    usage: Option<(u64, u64)>,
    request: Arc<Request>,
    pending: VecDeque<Arc<Call>>,
    pending_lease: Option<budget::Lease>,
    seen: BTreeSet<CallId>,
    deadline: u64,
    question: bool,
    approved: bool,
    effect: Option<EffectId>,
}
impl Run {
    fn active(&self) -> bool {
        !matches!(self.state, State::Idle | State::Finished)
    }
    fn result(&mut self, events: &mut Vec<Data>, status: Status, content: String) -> Result<()> {
        if content.len() > 32768 {
            return Err(Error::TooLarge);
        }
        let call = self.pending.pop_front().ok_or(Error::StaleReply)?;
        events.push(Data::ToolResultReady {
            status,
            content: content.clone(),
        });
        Arc::make_mut(&mut self.request).pairs.push(Pair {
            call: (*call).clone(),
            status,
            content,
        });
        self.state = if self.pending.is_empty() {
            self.pending_lease = None;
            State::Ready
        } else {
            State::Proposed
        };
        self.question = false;
        self.approved = false;
        self.effect = None;
        Ok(())
    }
}
pub struct Session<S> {
    store: S,
    binding: Binding,
    owner: ActorId,
    tools: Vec<String>,
    max_requests: u16,
    seq: u64,
    run: Option<Run>,
    signal: Option<SyncSender<()>>,
    run_lease: Option<budget::Lease>,
}
impl<S: SessionStore> Session<S> {
    pub fn new(
        store: S,
        binding: Binding,
        owner: ActorId,
        tools: Vec<String>,
        max_requests: u16,
    ) -> Result<Self> {
        if max_requests == 0
            || max_requests > 128
            || tools.len() > 256
            || tools.iter().any(|t| t.is_empty() || t.len() > 128)
            || tools.iter().collect::<BTreeSet<_>>().len() != tools.len()
        {
            return Err(Error::InvalidMessage);
        }
        let seq = store.cursor()?;
        Ok(Self {
            store,
            binding,
            owner,
            tools,
            max_requests,
            seq,
            run_lease: None,
            run: None,
            signal: None,
        })
    }
    /// Resume only an already accepted, demonstrably unsent request boundary.
    /// The store must retain the active run and atomically fence the old writer.
    pub fn restore_ready(
        &mut self,
        request: Request,
        run: RunId,
        turn: TurnId,
        completed_requests: u16,
    ) -> Result<()> {
        if self.run.is_some()
            || self.seq == 0
            || request.tools != self.tools
            || completed_requests >= self.max_requests
        {
            return Err(Error::WrongBinding);
        }
        let bytes = encode(&request)?.len();
        let seen = request.pairs.iter().map(|p| p.call.id.clone()).collect();
        self.run_lease = Some(self.store.budget().reserve(
            budget::Kind::Request,
            Some(&self.binding.session_id),
            bytes as u64 * 4 + 8192,
        )?);
        self.run = Some(Run {
            id: run,
            turn,
            actor: self.owner.clone(),
            state: State::Ready,
            attempt: None,
            number: completed_requests,
            started: false,
            uploading: false,
            retry_pending: false,
            usage: None,
            request: Arc::new(request),
            pending: VecDeque::new(),
            pending_lease: None,
            seen,
            deadline: 0,
            question: false,
            approved: false,
            effect: None,
        });
        Ok(())
    }
    pub fn store(&self) -> &S {
        &self.store
    }
    pub fn binding(&self) -> &Binding {
        &self.binding
    }
    pub fn state(&self) -> State {
        self.run.as_ref().map_or(
            if self.seq > 0 {
                State::Finished
            } else {
                State::Idle
            },
            |r| r.state.clone(),
        )
    }
    pub fn checkpoint(&self, bytes: &[u8]) -> Result<()> {
        if bytes.len() > MAX_MESSAGE {
            return Err(Error::TooLarge);
        }
        if let Some(run) = &self.run {
            self.store.checkpoint(&run.id, run.number, bytes)?;
        }
        Ok(())
    }
    pub fn cursor(&self) -> u64 {
        self.seq
    }
    /// Update the next unsent projection. Loaded names have already been
    /// supplied through an authenticated search result, so they may be
    /// proposed without repeating their schemas in the prefix. The dispatcher
    /// rechecks current authority on every proposal.
    pub fn expose(&mut self, visible: Vec<String>, loaded: Vec<String>) -> Result<()> {
        let mut run = self.active()?;
        if run.state != State::Ready {
            return Err(Error::Busy);
        }
        let count = visible.len() + loaded.len();
        if count > 256
            || visible
                .iter()
                .chain(&loaded)
                .any(|s| s.is_empty() || s.len() > 128)
            || visible.iter().chain(&loaded).collect::<BTreeSet<_>>().len() != count
        {
            return Err(Error::InvalidMessage);
        }
        if run.request.tools == visible && self.tools.iter().eq(visible.iter().chain(&loaded)) {
            return Ok(());
        }
        let pool = self.store.budget();
        let _scratch = pool.reserve(
            budget::Kind::Request,
            Some(&self.binding.session_id),
            MAX_MESSAGE as u64 * 3,
        )?;
        let mut names = visible.clone();
        names.extend(loaded);
        Arc::make_mut(&mut run.request).tools = visible;
        let bytes = encode(run.request.as_ref())?.len();
        let lease = pool.reserve(
            budget::Kind::Request,
            Some(&self.binding.session_id),
            bytes as u64 * 4 + 8192 + count as u64 * 160,
        )?;
        self.tools = names;
        self.run = Some(run);
        self.run_lease = Some(lease);
        Ok(())
    }
    pub fn proposed(&self) -> Option<&Call> {
        self.run
            .as_ref()
            .filter(|r| r.state == State::Proposed)?
            .pending
            .front()
            .map(AsRef::as_ref)
    }
    pub fn request(&self) -> Option<&Request> {
        self.run
            .as_ref()
            .filter(|r| r.state == State::Ready)
            .map(|r| r.request.as_ref())
    }
    /// Capacity one wakeup channel. Drain pages to the latest cursor after each
    /// wakeup. Backpressure never blocks a stop or loses an authoritative event.
    pub fn subscribe(&mut self) -> Receiver<()> {
        let (tx, rx) = mpsc::sync_channel(1);
        if self.seq > 0 {
            let _ = tx.try_send(());
        }
        self.signal = Some(tx);
        rx
    }
    fn commit(
        &mut self,
        run: Run,
        batch: Vec<Data>,
        call_id: Option<CallId>,
        now: Clock,
        command: Option<&Command>,
    ) -> Result<Option<Receipt>> {
        let control = matches!(
            run.state,
            State::Waiting(_) | State::Finished | State::Executing | State::Authorized
        );
        let _scratch = self.store.budget().reserve(
            if control {
                budget::Kind::Control
            } else {
                budget::Kind::Stream
            },
            Some(&self.binding.session_id),
            MAX_MESSAGE as u64 * 2,
        )?;
        let mut seq = self.seq;
        let mut events = Vec::with_capacity(batch.len());
        for data in batch {
            seq = seq.checked_add(1).ok_or(Error::Storage)?;
            let event = Event {
                schema_version: VERSION,
                owner_generation: self.binding.owner_generation,
                thread_id: self.binding.thread_id.clone(),
                session_id: self.binding.session_id.clone(),
                run_id: run.id.clone(),
                turn_id: run.turn.clone(),
                seq,
                time: now.unix_ms,
                parent_run_id: None,
                request_attempt_id: run.attempt.clone(),
                call_id: call_id.clone(),
                cause_id: command.map(|c| c.client_request_id.clone()),
                data,
            };
            if encode(&event)?.len() > MAX_MESSAGE - 128 {
                return Err(Error::TooLarge);
            }
            events.push(event);
        }
        let receipt = command.map(|c| Receipt {
            client_request_id: c.client_request_id.clone(),
            run_id: run.id.clone(),
            turn_id: run.turn.clone(),
            owner_generation: self.binding.owner_generation,
            cursor: seq,
            durable: self.store.durable(),
        });
        let ready = (run.state == State::Ready
            && run
                .request
                .pairs
                .iter()
                .all(|p| p.status == Status::Success))
        .then_some((run.request.as_ref(), run.number));
        let mut lease = None;
        if run.state == State::Ready {
            let bytes = encode(run.request.as_ref())?.len();
            lease = Some(self.store.budget().reserve(
                budget::Kind::Request,
                Some(&self.binding.session_id),
                bytes as u64 * 4 + 8192,
            )?);
        }
        self.store.commit(
            self.binding.owner_generation,
            self.seq,
            &events,
            command
                .zip(receipt.as_ref())
                .map(|(c, r)| (&run.actor, c, r)),
            ready,
        )?;
        self.seq = seq;
        if run.state == State::Finished {
            self.run = None;
            self.run_lease = None;
        } else {
            if lease.is_some() {
                self.run_lease = lease;
            }
            self.run = Some(run);
        }
        if let Some(tx) = &self.signal {
            let _ = tx.try_send(());
        }
        Ok(receipt)
    }
    fn active(&self) -> Result<Run> {
        self.run
            .clone()
            .filter(Run::active)
            .ok_or(Error::StaleReply)
    }
    fn next_id(&self, kind: &str) -> String {
        format!(
            "{kind}-{}-{}",
            self.binding.owner_generation,
            self.seq.saturating_add(1)
        )
    }
    pub fn submit(&mut self, actor: &ActorId, command: &Command, now: Clock) -> Result<Receipt> {
        negotiate(command.schema_version, command.schema_version)?;
        if actor != &self.owner {
            return Err(Error::Denied);
        }
        if command.session_id != self.binding.session_id
            || command.thread_id != self.binding.thread_id
        {
            return Err(Error::WrongBinding);
        }
        if command.expected_owner_generation != self.binding.owner_generation {
            return Err(Error::StaleOwner);
        }
        encode(command)?;
        if let Some((mut prior, receipt)) = self.store.lookup(actor, &command.client_request_id)? {
            if matches!(prior.action, Action::Send { .. }) {
                prior.expected_owner_generation = command.expected_owner_generation;
            }
            return if prior == *command {
                Ok(receipt)
            } else {
                Err(Error::RequestConflict)
            };
        }
        let mut batch = vec![];
        let mut call = None;
        let run = match &command.action {
            Action::Send {
                profile_revision,
                text,
            } => {
                if self.run.as_ref().is_some_and(Run::active) {
                    return Err(Error::Busy);
                }
                if text.trim().is_empty() {
                    return Err(Error::InvalidMessage);
                }
                if text.len() > 65536 {
                    return Err(Error::TooLarge);
                }
                batch.push(Data::TurnAccepted { text: text.clone() });
                batch.push(Data::ConfigPinned {
                    binding: self.binding.clone(),
                    profile_revision: *profile_revision,
                    max_requests: self.max_requests,
                });
                Run {
                    id: RunId::new(self.next_id("run"))?,
                    turn: TurnId::new(self.next_id("turn"))?,
                    actor: actor.clone(),
                    state: State::Ready,
                    attempt: None,
                    number: 0,
                    started: false,
                    uploading: false,
                    retry_pending: false,
                    usage: None,
                    request: Arc::new(Request {
                        text: text.clone(),
                        profile_revision: *profile_revision,
                        tools: self.tools.clone(),
                        pairs: vec![],
                    }),
                    pending: VecDeque::new(),
                    pending_lease: None,
                    seen: BTreeSet::new(),
                    deadline: 0,
                    question: false,
                    approved: false,
                    effect: None,
                }
            }
            Action::Stop { run_id } => {
                let mut run = self.active()?;
                if run_id != &run.id {
                    return Err(Error::StaleReply);
                }
                call = run.pending.front().map(|c| c.id.clone());
                batch.push(
                    if run.state == State::Executing
                        || (run.state == State::Streaming && run.uploading)
                    {
                        Data::NeedsReview {
                            error: Error::DeliveryUnknown,
                        }
                    } else {
                        Data::Cancelled {}
                    },
                );
                run.state = State::Finished;
                run
            }
            Action::Decide {
                run_id,
                decision_id,
                ..
            }
            | Action::Answer {
                run_id,
                decision_id,
                ..
            } => {
                let mut run = self.active()?;
                if run_id != &run.id || run.state != State::Waiting(decision_id.clone()) {
                    return Err(Error::StaleReply);
                }
                if now.monotonic_ms >= run.deadline {
                    return Err(Error::Expired);
                }
                call = run.pending.front().map(|c| c.id.clone());
                match &command.action {
                    Action::Decide { allow, .. } if !run.question => {
                        batch.push(Data::DecisionRecorded {
                            allow: *allow,
                            actor: actor.clone(),
                        });
                        if *allow {
                            run.state = State::Authorized;
                            run.approved = true;
                        } else {
                            run.result(&mut batch, Status::Blocked, "denied".into())?;
                        }
                    }
                    Action::Answer { text, .. } if run.question => {
                        batch.push(Data::Answered { text: text.clone() });
                        run.result(&mut batch, Status::Success, text.clone())?;
                    }
                    _ => return Err(Error::StaleReply),
                }
                run
            }
        };
        self.commit(run, batch, call, now, Some(command))?
            .ok_or(Error::Storage)
    }
    /// Complete an explicit host command without creating a fictitious
    /// transport receipt. Only the original unsent input is eligible.
    pub fn local_answer(&mut self, text: String, now: Clock) -> Result<()> {
        let mut r = self.active()?;
        if r.state != State::Ready || r.number != 0 || !r.pending.is_empty() {
            return Err(Error::Busy);
        }
        if text.is_empty() || text.len() > 65536 {
            return Err(Error::InvalidMessage);
        }
        r.state = State::Finished;
        self.commit(
            r,
            vec![Data::TextDelta { text }, Data::Completed {}],
            None,
            now,
            None,
        )?;
        Ok(())
    }
    pub fn dispatch(&mut self, now: Clock) -> Result<AttemptId> {
        let mut r = self.active()?;
        if r.state != State::Ready {
            return Err(Error::Busy);
        }
        if r.number >= self.max_requests {
            self.fail(Error::Budget, now)?;
            return Err(Error::Budget);
        }
        r.number += 1;
        r.started = false;
        r.uploading = false;
        r.retry_pending = false;
        r.usage = None;
        let id = AttemptId::new(self.next_id("attempt"))?;
        r.attempt = Some(id.clone());
        r.state = State::Streaming;
        let number = r.number;
        self.commit(
            r,
            vec![Data::RequestPrepared { number }, Data::AttemptStarted {}],
            None,
            now,
            None,
        )?;
        Ok(id)
    }
    /// Append transport facts to the active attempt. A retry receives a new ID
    /// but retains the original logical request and tool budget.
    pub fn transport(&mut self, id: &AttemptId, data: Data, now: Clock) -> Result<()> {
        let mut r = self.active()?;
        if r.state != State::Streaming || r.attempt.as_ref() != Some(id) {
            return Err(Error::StaleReply);
        }
        if !matches!(
            data,
            Data::UploadStarted {}
                | Data::ResponseSlow { .. }
                | Data::AttemptTimedOut { .. }
                | Data::RetryScheduled { .. }
                | Data::RetryStopped { .. }
        ) {
            return Err(Error::Protocol);
        }
        match data {
            Data::UploadStarted {} if !r.retry_pending => r.uploading = true,
            Data::RetryScheduled { .. } if !r.uploading && !r.started => r.retry_pending = true,
            Data::UploadStarted {} | Data::RetryScheduled { .. } => {
                return Err(Error::DeliveryUnknown);
            }
            _ => {}
        }
        self.commit(r, vec![data], None, now, None)?;
        Ok(())
    }
    pub fn retry(&mut self, id: &AttemptId, now: Clock) -> Result<AttemptId> {
        let mut r = self.active()?;
        if r.state != State::Streaming
            || r.attempt.as_ref() != Some(id)
            || r.started
            || !r.retry_pending
        {
            return Err(Error::StaleReply);
        }
        let next = AttemptId::new(self.next_id("attempt"))?;
        r.retry_pending = false;
        r.attempt = Some(next.clone());
        self.commit(r, vec![Data::AttemptStarted {}], None, now, None)?;
        Ok(next)
    }
    pub fn fail(&mut self, error: Error, now: Clock) -> Result<()> {
        let mut r = self.active()?;
        let outcome = if r.state == State::Executing || error == Error::DeliveryUnknown {
            Data::NeedsReview { error }
        } else {
            Data::Failed { error }
        };
        r.state = State::Finished;
        self.commit(r, vec![outcome], None, now, None)?;
        Ok(())
    }
    pub fn receive(&mut self, id: &AttemptId, frame: Frame, now: Clock) -> Result<()> {
        let mut r = self.active()?;
        if r.retry_pending || r.state != State::Streaming || r.attempt.as_ref() != Some(id) {
            return Err(Error::StaleReply);
        }
        let mut batch = vec![];
        let mut call = None;
        if !r.started && !matches!(frame, Frame::Interrupted | Frame::Failed(_)) {
            batch.push(Data::ResponseStarted {});
            r.started = true;
        }
        match frame {
            Frame::Text(text) => batch.push(Data::TextDelta { text }),
            Frame::Usage { input, output } => {
                if let Some(old) = r.usage {
                    if old == (input, output) {
                        return Ok(());
                    }
                    return self.fail(Error::Protocol, now);
                }
                r.usage = Some((input, output));
                batch.push(Data::UsageObserved { input, output });
            }
            Frame::Draft { call: id, bytes } => {
                call = Some(id);
                batch.push(Data::ToolDraft { bytes });
            }
            Frame::Calls(calls) => {
                if calls.is_empty()
                    || calls.len() > 32
                    || r.seen.len() + calls.len() > 128
                    || encode(&calls).is_err()
                {
                    return self.fail(Error::Protocol, now);
                }
                let raw = encode(&calls)?;
                let n = raw.len() as u64;
                // Include the largest transient copy when a completed pair
                // detaches the active request from an older snapshot.
                let request = self.run_lease.as_ref().map_or(0, budget::Lease::bytes);
                r.pending_lease = Some(self.store.budget().reserve(
                    budget::Kind::Tool,
                    Some(&self.binding.session_id),
                    n * 8 + request + calls.len() as u64 * 65536,
                )?);
                for c in calls {
                    if !r.seen.insert(c.id.clone())
                        || c.name.len() > 128
                        || !c.arguments.is_object()
                    {
                        return self.fail(Error::Protocol, now);
                    }
                    r.pending.push_back(Arc::new(c));
                }
                r.state = State::Proposed;
            }
            Frame::Done => {
                r.state = State::Finished;
                batch.push(Data::Completed {});
            }
            Frame::Interrupted => {
                r.state = State::Finished;
                batch.push(Data::Interrupted {});
            }
            Frame::Failed(e) => return self.fail(e, now),
        }
        self.commit(r, batch, call, now, None)?;
        Ok(())
    }
    pub fn review(&mut self, tools: &mut impl Tools, now: Clock) -> Result<()> {
        let mut r = self.active()?;
        if r.state != State::Proposed {
            return Err(Error::StaleReply);
        }
        let c = r.pending.front().ok_or(Error::StaleReply)?;
        let id = c.id.clone();
        let mut batch = vec![Data::CallProposed {
            name: c.name.clone(),
        }];
        let review = if self.tools.contains(&c.name) {
            let review = tools.review_at(c, now);
            if let Some(data @ Data::PolicyChecked { .. }) = tools.audit() {
                batch.push(data)
            }
            review
        } else {
            Review::Deny
        };
        let decision_id = DecisionId::new(self.next_id("decision"))?;
        let timeout = tools.approval_ms().clamp(1, 60000);
        r.deadline = now.monotonic_ms.saturating_add(timeout);
        let expires_ms = now.unix_ms.saturating_add(timeout);
        match review {
            Review::Deny => r.result(&mut batch, Status::Blocked, "blocked".into())?,
            Review::Read => r.state = State::Authorized,
            Review::Ask(question) => {
                r.state = State::Waiting(decision_id.clone());
                r.question = true;
                batch.push(Data::QuestionPending {
                    decision_id,
                    question,
                    expires_ms,
                });
            }
            Review::Confirm(preview) => {
                r.state = State::Waiting(decision_id.clone());
                batch.push(Data::ApprovalPending {
                    decision_id,
                    preview,
                    actor: r.actor.clone(),
                    host: self.binding.host.clone(),
                    expires_ms,
                });
            }
        }
        self.commit(r, batch, Some(id), now, None)?;
        Ok(())
    }
    pub fn begin(&mut self, now: Clock) -> Result<Permit> {
        let mut r = self.active()?;
        if r.state != State::Authorized {
            return Err(Error::Denied);
        }
        if now.monotonic_ms >= r.deadline {
            return Err(Error::Expired);
        }
        let call = r.pending.front().ok_or(Error::StaleReply)?.clone();
        let effect = EffectId::new(self.next_id("effect"))?;
        let permit = Permit {
            _fence: self.store.fence()?,
            actor: r.actor.clone(),
            effect: effect.clone(),
            call: call.clone(),
            binding: self.binding.clone(),
            approved: r.approved,
            deadline: r.deadline,
        };
        r.state = State::Executing;
        r.effect = Some(effect.clone());
        self.commit(
            r,
            vec![Data::EffectStarted { effect_id: effect }],
            Some(call.id.clone()),
            now,
            None,
        )?;
        Ok(permit)
    }
    pub fn finish(
        &mut self,
        permit: Permit,
        status: Status,
        content: String,
        checkpoint: Option<ArtifactId>,
        now: Clock,
    ) -> Result<()> {
        let mut r = self.active()?;
        if r.state != State::Executing
            || permit.binding != self.binding
            || r.effect.as_ref() != Some(&permit.effect)
        {
            return Err(Error::StaleReply);
        }
        let mut batch = vec![Data::EffectFinished {
            effect_id: permit.effect,
            status,
            checkpoint,
        }];
        r.result(&mut batch, status, content)?;
        if status == Status::Uncertain {
            r.state = State::Finished;
            batch.push(Data::NeedsReview {
                error: Error::DeliveryUnknown,
            });
        }
        self.commit(r, batch, Some(permit.call.id.clone()), now, None)?;
        Ok(())
    }
}
