use super::*;
use antigem_engine::{
    Call,
    budget::{Kind, Lease},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use tokio::sync::mpsc as channel;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub tool: String,
    pub args: Value,
}
#[derive(Debug)]
pub struct Operation {
    pub number: u16,
    pub call: Call,
    pub access: Access,
    pub revision: String,
}
#[derive(Clone, Debug)]
pub struct Response {
    pub number: u16,
    pub status: Status,
    pub data: Value,
}
struct Responses {
    outcomes: Vec<Response>,
    approval: Duration,
}
pub struct Batch {
    pub operations: Vec<Operation>,
    reply: mpsc::SyncSender<Responses>,
    pub remaining: Duration,
    pub approval_limit: Duration,
}
impl Batch {
    /// Bound the host's response before allowing an untrusted workflow to use it.
    pub fn respond(self, values: Vec<Response>, approval: Duration) -> Result<()> {
        if values.len() != self.operations.len()
            || values
                .iter()
                .zip(&self.operations)
                .any(|(a, b)| a.number != b.number)
        {
            return Err(Error::StaleReply);
        }
        if approval > self.approval_limit {
            return Err(Error::Expired);
        }
        for item in &values {
            bounded_json(&item.data, 32768)?;
        }
        self.reply
            .try_send(Responses {
                outcomes: values,
                approval,
            })
            .map_err(|_| Error::Cancelled)
    }
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct Metrics {
    pub operations: u64,
    pub steps: u16,
    pub data_bytes: usize,
    pub active_us: u64,
    pub approval_ms: u64,
    pub max_batch: usize,
}
#[derive(Clone, Debug, Serialize)]
pub struct ResultData {
    pub output: Option<Value>,
    pub error: Option<Error>,
    pub metrics: Metrics,
    pub location: Option<(usize, usize)>,
}
impl ResultData {
    pub fn status(&self) -> Status {
        match self.error {
            None => Status::Success,
            Some(Error::Cancelled) => Status::Cancelled,
            Some(
                Error::Denied | Error::Expired | Error::WrongBinding | Error::RevisionConflict,
            ) => Status::Blocked,
            Some(Error::DeliveryUnknown) => Status::Uncertain,
            Some(
                Error::InvalidMessage
                | Error::Unsupported
                | Error::TooLarge
                | Error::InvalidId
                | Error::Protocol,
            ) => Status::Invalid,
            _ => Status::Failed,
        }
    }
}
pub enum WorkerEvent {
    Batch(Batch),
    Finished(ResultData),
}
#[derive(Clone, Default)]
pub struct Cancellation(Arc<AtomicBool>);
impl Cancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release)
    }
    pub fn cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
pub struct Worker {
    rx: channel::Receiver<WorkerEvent>,
    thread: Option<JoinHandle<()>>,
    cancel: Cancellation,
    _resources: Vec<Lease>,
    _slot: antigem_engine::budget::WorkflowSlot,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.rx.close();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
fn worker_bytes(cap: Limits, rhai: bool, source: usize) -> u64 {
    let script_memory = if rhai {
        cap.variables as u64 * (cap.items as u64 * 192 + cap.string_bytes as u64)
            + cap.compiled_nodes as u64 * 256
    } else {
        0
    };
    2 * MIB + source as u64 * 16 + 524288 + script_memory
}
impl Policy {
    /// Resolve the data and parallel read ceilings against the child share
    /// before projecting a schema. Reserve for a worst-case source, the worker,
    /// a bounded receipt and the actual number of simultaneously active reads.
    pub fn fit_child(&mut self, available: u64, per_tool: u64) -> Result<()> {
        self.limits.validate()?;
        if per_tool == 0 {
            return Err(Error::InvalidMessage);
        }
        let cap = &mut self.limits;
        let free = available.saturating_sub(
            worker_bytes(*cap, self.languages.contains("rhai"), cap.source_bytes) + 262144,
        );
        let data = (free.saturating_sub(per_tool)).min(cap.data_bytes as u64);
        if data < 1024 {
            return Err(Error::Budget);
        }
        cap.data_bytes = data as usize;
        cap.parallel = u64::from(cap.parallel).min((free - data) / per_tool) as u16;
        cap.validate()
    }
}
impl Worker {
    pub fn spawn(plan: Plan, pool: &Budget, chat: &SessionId, privacy: Privacy) -> Result<Self> {
        let cap = plan.options.limits;
        let worker_stack = 2 * MIB;
        let _slot = pool.begin_workflow()?;
        let scratch = worker_bytes(cap, plan.language() == Language::Rhai, plan.source_bytes);
        let _resources = vec![
            pool.reserve(Kind::Workflow, Some(chat), cap.data_bytes as u64)?,
            pool.reserve(Kind::Tool, Some(chat), scratch)?,
        ];
        let cancel = Cancellation::default();
        let stopped = cancel.clone();
        let (tx, rx) = channel::channel(1);
        let thread = std::thread::Builder::new()
            .name("antigem-flow".into())
            .stack_size(worker_stack as usize)
            .spawn(move || {
                let rt = Runtime {
                    started: Instant::now(),
                    approval: Duration::ZERO,
                    cancel: stopped,
                    tx: tx.clone(),
                    privacy,
                    options: plan.options,
                    id: plan.id,
                    metrics: Metrics::default(),
                    location: None,
                    failed: None,
                };
                let shared = std::rc::Rc::new(std::cell::RefCell::new(rt));
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let out = match plan.program {
                        Program::Structured(steps, output) => {
                            structured::execute(steps, output, &mut shared.borrow_mut())
                        }
                        #[cfg(feature = "scripting")]
                        Program::Rhai(source) => script::execute(source, &shared),
                    }?;
                    let rt = shared.borrow();
                    rt.check()?;
                    rt.privacy.validate_json(&out)?;
                    bounded_json(&out, cap.result_bytes)?;
                    Ok(out)
                }))
                .unwrap_or(Err(Error::Interrupted));
                let mut rt = shared.borrow_mut();
                let error = rt.failed.or_else(|| result.as_ref().err().copied());
                rt.metrics.active_us = rt.active().as_micros() as u64;
                rt.metrics.approval_ms = rt.approval.as_millis() as u64;
                let done = ResultData {
                    output: if error.is_none() { result.ok() } else { None },
                    error,
                    metrics: rt.metrics.clone(),
                    location: rt.location,
                };
                let _ = tx.blocking_send(WorkerEvent::Finished(done));
            })
            .map_err(|_| Error::Unavailable)?;
        Ok(Self {
            rx,
            thread: Some(thread),
            cancel,
            _resources,
            _slot,
        })
    }
    pub fn cancellation(&self) -> Cancellation {
        self.cancel.clone()
    }
    pub async fn next(&mut self) -> Result<WorkerEvent> {
        self.rx.recv().await.ok_or(Error::Interrupted)
    }
}
pub(crate) struct Runtime {
    started: Instant,
    approval: Duration,
    cancel: Cancellation,
    tx: channel::Sender<WorkerEvent>,
    privacy: Privacy,
    options: Resolved,
    id: RequestId,
    metrics: Metrics,
    pub(crate) location: Option<(usize, usize)>,
    pub(crate) failed: Option<Error>,
}
impl Runtime {
    pub(crate) fn cap(&self) -> Limits {
        self.options.limits
    }
    fn active(&self) -> Duration {
        self.started.elapsed().saturating_sub(self.approval)
    }
    pub(crate) fn check(&self) -> Result<()> {
        if let Some(e) = self.failed {
            return Err(e);
        }
        if self.cancel.cancelled() {
            return Err(Error::Cancelled);
        }
        if self.active() >= Duration::from_millis(self.cap().active_ms) {
            return Err(Error::Timeout);
        }
        Ok(())
    }
    pub(crate) fn tick(&mut self, delta: u64) -> Result<()> {
        self.check()?;
        self.metrics.operations = self
            .metrics
            .operations
            .checked_add(delta)
            .ok_or(Error::Budget)?;
        if self.metrics.operations > self.cap().operations {
            return Err(Error::Budget);
        }
        Ok(())
    }
    pub(crate) fn account(&mut self, v: &Value) -> Result<()> {
        self.tick(1)?;
        let remaining = self
            .cap()
            .data_bytes
            .checked_sub(self.metrics.data_bytes)
            .ok_or(Error::Budget)?;
        let bytes = data::weight(v, self.cap().depth, remaining)?;
        self.metrics.data_bytes += bytes;
        Ok(())
    }
    pub(crate) fn calls(&mut self, specs: Vec<Spec>) -> Result<Vec<Value>> {
        self.tick(1)?;
        let count = specs.len();
        if count == 0
            || count > self.cap().parallel as usize
            || count + self.metrics.steps as usize > self.cap().steps as usize
        {
            return Err(Error::Budget);
        }
        let mut operations = Vec::with_capacity(count);
        for spec in specs {
            let access = *self.options.registry.get(&spec.tool).ok_or(Error::Denied)?;
            if !eligible(&spec.tool)
                || count > 1 && access.writes()
                || self.metrics.steps > 0 && access.remote() && !self.options.policy.forward_data
            {
                return Err(Error::Denied);
            }
            if !spec.args.is_object() {
                return Err(Error::InvalidMessage);
            }
            self.account(&spec.args)?;
            self.privacy.validate_json(&spec.args)?;
            let revision = fingerprint(&bounded_json(&spec, 32768)?);
            let number = self.metrics.steps + operations.len() as u16 + 1;
            let call = Call {
                id: CallId::new(format!(
                    "flow-{}-{number}",
                    &fingerprint(self.id.as_str().as_bytes())[..24]
                ))?,
                name: spec.tool,
                arguments: spec.args,
            };
            operations.push(Operation {
                number,
                call,
                revision,
                access,
            });
        }
        self.metrics.steps += count as u16;
        self.metrics.max_batch = self.metrics.max_batch.max(count);
        let (reply, rx) = mpsc::sync_channel(1);
        let before = Instant::now();
        let remaining = Duration::from_millis(self.cap().active_ms).saturating_sub(self.active());
        let approval_limit = Duration::from_millis(self.cap().approval_ms) * count as u32;
        let batch = Batch {
            operations,
            reply,
            remaining,
            approval_limit,
        };
        self.tx
            .blocking_send(WorkerEvent::Batch(batch))
            .map_err(|_| Error::Cancelled)?;
        let responses = loop {
            if self.cancel.cancelled() {
                return Err(Error::Cancelled);
            }
            if before.elapsed() > remaining + approval_limit {
                return Err(Error::Timeout);
            }
            match rx.recv_timeout(Duration::from_millis(10)) {
                Ok(values) => break values,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(Error::Interrupted),
            }
        };
        self.approval += responses.approval.min(before.elapsed());
        self.check()?;
        let mut out = vec![];
        for response in responses.outcomes {
            if response.status != Status::Success {
                let error = match response.status {
                    Status::Uncertain => Error::DeliveryUnknown,
                    Status::Blocked => Error::Denied,
                    Status::Invalid => Error::InvalidMessage,
                    Status::Cancelled => Error::Cancelled,
                    Status::Unavailable => Error::Unavailable,
                    _ => Error::Interrupted,
                };
                self.failed = Some(error);
                return Err(error);
            }
            self.privacy.validate_json(&response.data)?;
            self.account(&response.data)?;
            out.push(response.data);
        }
        Ok(out)
    }
}
