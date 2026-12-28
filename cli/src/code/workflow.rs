use super::*;
use antigem_flow::{self as flow, Access, Cancellation, Mode, Operation, Response, WorkerEvent};
use antigem_native::workspace::{ReadResult, ServiceReview};
use antigem_store::workflow as journal;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, os::unix::fs::MetadataExt, time::Instant};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    default: flow::Policy,
    models: BTreeMap<String, flow::Policy>,
}
pub(super) fn load_settings(
    path: &str,
    root: &str,
    profile: &Profile,
) -> Result<Option<flow::Policy>> {
    let file = Path::new(path);
    if profile.preset != Preset::Coding
        || file
            .symlink_metadata()
            .map_err(|_| Error::Unavailable)?
            .is_symlink()
        || file
            .canonicalize()
            .map_err(|_| Error::Unavailable)?
            .starts_with(
                Path::new(root)
                    .canonicalize()
                    .map_err(|_| Error::Unavailable)?,
            )
    {
        return Err(Error::Denied);
    }
    let file = std::fs::File::open(file).map_err(|_| Error::Unavailable)?;
    let meta = file.metadata().map_err(|_| Error::Storage)?;
    if !meta.is_file()
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.nlink() != 1
        || meta.mode() & 0o077 != 0
    {
        return Err(Error::Denied);
    }
    let mut settings: Settings = decode(&crate::profile::read(file)?)?;
    let selected = settings
        .models
        .remove(&profile.model)
        .unwrap_or(settings.default);
    if selected.mode == Mode::Native {
        return Ok(None);
    }
    if selected.languages.contains("rhai") && !cfg!(feature = "rhai") {
        return Err(Error::Unsupported);
    }
    eprintln!("Selected workflow policy for {}", profile.model);
    print_json(&selected)?;
    Ok(Some(selected))
}
pub(super) fn project(
    policy: &flow::Policy,
    base: &BTreeMap<String, Value>,
) -> Result<(BTreeMap<String, Value>, flow::Resolved)> {
    let mut registry = flow::Registry::new();
    for key in base.keys() {
        let access = match key.as_str() {
            "read_file" | "list_files" | "search" => Access::Read,
            "apply_patch" | "restore_checkpoint" => Access::Write,
            #[cfg(feature = "mcp")]
            "call_tool" | "search_tools" | "describe_tools" => {
                if policy.writes {
                    Access::Remote
                } else {
                    Access::RemoteRead
                }
            }
            #[cfg(feature = "mcp")]
            name if name.starts_with("mcp_") => {
                if policy.writes {
                    Access::Remote
                } else {
                    Access::RemoteRead
                }
            }
            _ => continue,
        };
        registry.insert(key.clone(), access);
    }
    let resolved = policy.resolve(&budget::Budget::process(), &registry)?;
    let mut display = base.clone();
    policy.project(&mut display, &resolved)?;
    Ok((display, resolved))
}
pub(super) struct Pending {
    pub review: ServiceReview,
    pub(super) plan: flow::Plan,
}
impl Pending {
    pub fn prepare(
        ws: &mut Workspace,
        store: &SqlStore,
        policy: &flow::Resolved,
        call: &Call,
        privacy: &Privacy,
        clock: Clock,
    ) -> Result<Self> {
        let mut review = ws.review_service_from(call, "workflow", clock)?;
        if review.call().arguments.get("workflow_id") != call.arguments.get("workflow_id") {
            return Err(Error::WrongBinding);
        }
        let plan = policy.prepare(&review.call().arguments, privacy)?;
        if let Some(previous) = store.workflow(plan.id())? {
            print_json(&previous)?;
            eprintln!(
                "Workflow key already recorded. Inspect earlier receipts before authoring a new plan."
            );
            return Err(Error::RequestConflict);
        }
        let preview = json!({"action":"Start bounded workflow. Individual tool policy still applies.","program":review.call().arguments,
            "steps":policy.registry(),"limits":plan.limits(),"digest":plan.digest()});
        review.describe(
            String::from_utf8(bounded_json(&preview, 65536)?).map_err(|_| Error::Protocol)?,
        )?;
        Ok(Self { review, plan })
    }
}
pub(super) enum Controller<'a> {
    Terminal(&'a mut Input),
    #[cfg(feature = "agents")]
    Child {
        run: &'a antigem_agents::Run,
        #[cfg(feature = "mcp")]
        mcp: Option<crate::mcp::Connections>,
    },
}
impl Controller<'_> {
    fn cancelled(&self) -> bool {
        match self {
            Self::Terminal(input) => input.cancel.load(Ordering::Acquire),
            #[cfg(feature = "agents")]
            Self::Child { run, .. } => run.check(run.now()).is_err(),
        }
    }
    async fn receive(&mut self) -> Option<String> {
        match self {
            Self::Terminal(input) => input.rx.recv().await,
            #[cfg(feature = "agents")]
            Self::Child { run, .. } => {
                run.stopped().await;
                None
            }
        }
    }
    fn control(&mut self, text: &str, ws: &Workspace) -> Result<bool> {
        match self {
            Self::Terminal(input) => input.control(text, ws),
            #[cfg(feature = "agents")]
            Self::Child { .. } => Err(Error::Denied),
        }
    }
    async fn prompt(
        &mut self,
        prompt: &str,
        ws: &Workspace,
        _op: &Operation,
        _remaining: u64,
    ) -> Result<String> {
        match self {
            Self::Terminal(input) => input.prompt(prompt, ws).await,
            #[cfg(feature = "agents")]
            Self::Child { run, .. } => {
                if run
                    .ask(
                        &_op.call.name,
                        prompt.to_owned(),
                        run.now().saturating_add(_remaining),
                    )
                    .await?
                {
                    Ok("approve".into())
                } else {
                    Ok("deny".into())
                }
            }
        }
    }
    #[cfg(feature = "mcp")]
    fn side_control(&mut self, value: &str) -> bool {
        match self {
            Self::Terminal(i) => i.panel.handle(value),
            #[cfg(feature = "agents")]
            Self::Child { .. } => false,
        }
    }
    #[cfg(feature = "mcp")]
    fn mcp(&self) -> Option<crate::mcp::Connections> {
        match self {
            Self::Terminal(input) => input.mcp.clone(),
            #[cfg(feature = "agents")]
            Self::Child { mcp, .. } => mcp.clone(),
        }
    }
}
pub(super) struct Runner<'a> {
    pub store: &'a SqlStore,
    pub ws: &'a mut Workspace,
    pub client: &'a Client,
    pub input: Controller<'a>,
    pub privacy: &'a Privacy,
    #[cfg(feature = "mcp")]
    pub surface: &'a antigem_mcp::catalog::Surface,
}
enum Work {
    File(tokio::task::JoinHandle<ReadResult>),
    Ready(Status, String, Option<ArtifactId>),
}
fn map_error(error: Error) -> Status {
    match error {
        Error::Cancelled => Status::Cancelled,
        Error::DeliveryUnknown => Status::Uncertain,
        Error::InvalidMessage | Error::TooLarge | Error::InvalidId => Status::Invalid,
        Error::Denied | Error::Expired | Error::RevisionConflict | Error::WrongBinding => {
            Status::Blocked
        }
        Error::Unavailable => Status::Unavailable,
        _ => Status::Failed,
    }
}
impl Work {
    fn failure(e: Error) -> Self {
        Self::Ready(map_error(e), e.to_string(), None)
    }
}
impl Runner<'_> {
    pub async fn execute(&mut self, pending: Pending, permit: &Permit) -> Result<(Status, String)> {
        let time = now(self.client);
        self.ws.authorize_service(pending.review, permit, time)?;
        let plan = pending.plan;
        let limits = plan.limits();
        let mut steps = steps::Steps::start(permit, limits.steps, limits.approval_ms, time)?;
        let id = plan.id().clone();
        let language = match plan.language() {
            flow::Language::Structured => "structured",
            flow::Language::Rhai => "rhai",
        };
        let journal =
            self.store
                .start_workflow(permit, id.clone(), plan.digest(), language, time.unix_ms)?;
        let outcome = self.drive(plan, &mut steps, &journal).await;
        let result = match outcome {
            Ok(data) => data,
            Err(e) => flow::ResultData {
                output: None,
                error: Some(e),
                metrics: Default::default(),
                location: None,
            },
        };
        let status = result.status();
        journal
            .close(
                journal::Summary {
                    status,
                    error: result.error,
                    active_us: result.metrics.active_us,
                    approval_ms: result.metrics.approval_ms,
                    operations: result.metrics.operations,
                    data_bytes: result.metrics.data_bytes,
                },
                now(self.client).unix_ms,
            )
            .map_err(|_| Error::DeliveryUnknown)?;
        let receipt = self.store.workflow(&id)?.ok_or(Error::Storage)?;
        let statuses: Vec<_> = receipt
            .steps
            .iter()
            .map(|row| json!([row.intent.number, row.outcome.as_ref().map(|v| v.status)]))
            .collect();
        let body = json!({"workflow_id":id,"result":result,"steps":statuses});
        let content =
            String::from_utf8(bounded_json(&body, 32768)?).map_err(|_| Error::Protocol)?;
        let filtered = self
            .ws
            .filter_service(
                "workflow",
                permit.call(),
                &content,
                status == Status::Success,
            )
            .unwrap_or_else(|_| {
                "Workflow result withheld by policy. Inspect the step receipts.".into()
            });
        Ok((status, filtered))
    }
    async fn drive<'parent>(
        &mut self,
        plan: flow::Plan,
        steps: &mut steps::Steps<'parent>,
        journal: &journal::Journal<'parent>,
    ) -> Result<flow::ResultData> {
        let mut worker = flow::Worker::spawn(
            plan,
            &self.store.db().budget(),
            &self.store.binding().session_id,
            self.privacy.clone(),
        )?;
        let cancel = worker.cancellation();
        loop {
            let event = tokio::select! {
                result=worker.next()=>result?,
                input=self.input.receive()=>{
                    let Some(text)=input else{cancel.cancel();return Err(Error::Cancelled)};
                    match self.input.control(&text,self.ws){
                        Ok(true)=>{},Ok(false)=>eprintln!("Enter stop to cancel the workflow."),
                        Err(Error::Cancelled)=>{cancel.cancel();return Err(Error::Cancelled)},
                        Err(e)=>eprintln!("Control unavailable {e}"),
                    }
                    continue
                }
            };
            match event {
                WorkerEvent::Finished(report) => return Ok(report),
                WorkerEvent::Batch(batch) => {
                    let mut approval = Duration::ZERO;
                    let mut issued = Vec::with_capacity(batch.operations.len());
                    let mut failed = false;
                    let start = Instant::now();
                    for op in &batch.operations {
                        let remaining = batch
                            .remaining
                            .saturating_sub(start.elapsed().saturating_sub(approval));
                        let mut dispatch = StepDispatch {
                            journal,
                            steps,
                            approval: &mut approval,
                            remaining,
                            cancel: &cancel,
                        };
                        let action = self.issue(op, &mut dispatch, failed).await?;
                        if matches!(action,Work::Ready(status,..) if status!=Status::Success) {
                            failed = true
                        }
                        issued.push((op.number, action));
                    }
                    let mut replies = Vec::with_capacity(issued.len());
                    let mut uncertain = false;
                    for (number, action) in issued {
                        let work = match action {
                            Work::File(thread) => match thread
                                .await
                                .map_err(|_| Error::Interrupted)
                                .and_then(|r| self.ws.accept_read(r))
                            {
                                Ok(r) => Work::Ready(r.status, r.content, r.checkpoint),
                                Err(e) => Work::failure(e),
                            },
                            ready => ready,
                        };
                        let Work::Ready(status, body, checkpoint) = work else {
                            return Err(Error::Protocol);
                        };
                        journal
                            .finish(
                                number,
                                journal::Outcome {
                                    status,
                                    bytes: body.len(),
                                    ended_ms: now(self.client).unix_ms,
                                    checkpoint,
                                },
                            )
                            .map_err(|_| Error::DeliveryUnknown)?;
                        eprintln!("Workflow step {number} {status:?}");
                        uncertain |= status == Status::Uncertain;
                        let data = if status == Status::Success {
                            serde_json::from_str(&body).unwrap_or(Value::String(body))
                        } else {
                            Value::Null
                        };
                        replies.push(Response {
                            number,
                            status,
                            data,
                        });
                    }
                    if uncertain {
                        return Err(Error::DeliveryUnknown);
                    }
                    batch.respond(replies, approval)?;
                }
            }
        }
    }

    async fn issue(
        &mut self,
        op: &Operation,
        ctx: &mut StepDispatch<'_, '_>,
        skipped: bool,
    ) -> Result<Work> {
        let at = now(self.client);
        let reason = if skipped || ctx.cancel.cancelled() || self.input.cancelled() {
            Some(Error::Cancelled)
        } else if ctx.remaining.is_zero() {
            Some(Error::Timeout)
        } else {
            None
        };
        #[cfg(feature = "mcp")]
        let mut remote = None;
        let (checked, audit) = if reason.is_some() {
            (
                ctx.steps.inspect(op.number, &op.call, &mut DenyAll, at)?,
                None,
            )
        } else if op.access.remote() {
            #[cfg(feature = "mcp")]
            {
                let candidate = self
                    .input
                    .mcp()
                    .as_ref()
                    .ok_or(Error::Unavailable)
                    .and_then(|service| service.review(self.surface, self.ws, &op.call, at));
                match candidate {
                    Ok(mut pending) if op.access.writes() || pending.read_only() => {
                        let review =
                            ctx.steps
                                .inspect(op.number, &op.call, &mut pending.review, at)?;
                        let audit = pending.review.audit();
                        remote = Some(pending);
                        (review, audit)
                    }
                    _ => (
                        ctx.steps.inspect(op.number, &op.call, &mut DenyAll, at)?,
                        None,
                    ),
                }
            }
            #[cfg(not(feature = "mcp"))]
            {
                (
                    ctx.steps.inspect(op.number, &op.call, &mut DenyAll, at)?,
                    None,
                )
            }
        } else {
            let review = ctx.steps.inspect(op.number, &op.call, self.ws, at)?;
            (review, self.ws.audit())
        };
        let mut decision = None;
        let mut preview_hash = None;
        let mut refusal = reason;
        let answer = match checked.review() {
            Review::Confirm(preview) => {
                let shown = Instant::now();
                preview_hash = Some(flow::fingerprint(preview.as_bytes()));
                let remaining = checked.remaining(now(self.client));
                let prompt = format!(
                    "Workflow step {} {}. Review this action separately.\n{}\nEnter approve for this step, deny to reject it or stop.",
                    op.number, op.call.name, preview
                );
                let value = tokio::time::timeout(
                    Duration::from_millis(remaining),
                    self.input.prompt(&prompt, self.ws, op, remaining),
                )
                .await;
                *ctx.approval += shown.elapsed();
                let allow = match value {
                    Ok(Ok(v)) => v == "approve",
                    Ok(Err(e)) => {
                        refusal = Some(e);
                        false
                    }
                    Err(_) => {
                        refusal = Some(Error::Expired);
                        false
                    }
                };
                decision = Some(checked.decision().clone());
                Some(allow)
            }
            Review::Read if !op.access.writes() => None,
            _ => {
                refusal.get_or_insert(Error::Denied);
                None
            }
        };
        let audit_revision = match audit {
            Some(Data::PolicyChecked { revision, .. }) => revision,
            _ => 0,
        };
        let effect = checked.effect().clone();
        let granted = if let Some(e) = refusal {
            Err(e)
        } else {
            checked.authorize(
                self.store.actor(),
                decision.as_ref().zip(answer),
                now(self.client),
            )
        };
        ctx.journal.intent(&journal::Intent {
            number: op.number,
            call: op.call.id.clone(),
            effect,
            tool: op.call.name.clone(),
            revision: op.revision.clone(),
            policy_revision: audit_revision,
            approval: decision,
            approved: granted.is_ok(),
            writes: op.access.writes(),
            created_ms: at.unix_ms,
            approved_payload_hash: preview_hash,
        })?;
        let permit = match granted {
            Ok(v) => v,
            Err(e) => return Ok(Work::failure(e)),
        };
        if self.input.cancelled() || ctx.cancel.cancelled() {
            return Ok(Work::failure(Error::Cancelled));
        }
        #[cfg(feature = "agents")]
        if let Controller::Child { run, .. } = &self.input {
            let writing = op.call.name == "apply_patch";
            let path = if writing {
                self.ws.pending_write_path()
            } else {
                None
            };
            if let Err(e) = run
                .assignment(run.now())
                .and_then(|_| run.tool(&op.call.name, path, run.now()))
            {
                return Ok(Work::failure(e));
            }
        }
        #[cfg(feature = "mcp")]
        if let Some(pending) = remote {
            let Some(service) = self.input.mcp() else {
                return Ok(Work::failure(Error::Unavailable));
            };
            let run = service.execute(
                pending,
                self.ws,
                permit.permit(),
                now(self.client),
                Some(self.store),
            );
            tokio::pin!(run);
            let deadline = tokio::time::sleep(ctx.remaining);
            tokio::pin!(deadline);
            let result = loop {
                tokio::select! {
                    result=&mut run=>break result,
                    _=&mut deadline=>break Err(Error::DeliveryUnknown),
                    line=self.input.receive()=>{
                        let Some(value)=line else{break Err(Error::DeliveryUnknown)};
                        if self.input.side_control(&value){continue}
                        if service.control(&value,Some(self.store))==Err(Error::Cancelled){break Err(Error::DeliveryUnknown)}
                    }
                }
            };
            return Ok(match result {
                Ok((status, text)) => Work::Ready(status, text, None),
                Err(e) => Work::failure(e),
            });
        }
        if op.access.remote() {
            return Ok(Work::failure(Error::Denied));
        }
        if op.access == Access::Read {
            return Ok(match self.ws.prepare_read_step(&permit, now(self.client)) {
                Ok(task) => Work::File(tokio::task::spawn_blocking(move || task.run())),
                Err(e) => Work::failure(e),
            });
        }
        let result = self.ws.perform_step(&permit, || now(self.client));
        #[cfg(feature = "agents")]
        if let Controller::Child { run, .. } = &self.input {
            if op.call.name == "apply_patch"
                && result.as_ref().is_ok_and(|r| r.status != Status::Uncertain)
            {
                run.close_effect(run.now())?
            }
        }
        Ok(match result {
            Ok(r) => Work::Ready(r.status, r.content, r.checkpoint),
            Err(e) => Work::failure(e),
        })
    }
}
struct StepDispatch<'a, 'b> {
    journal: &'a journal::Journal<'b>,
    steps: &'a mut steps::Steps<'b>,
    approval: &'a mut Duration,
    remaining: Duration,
    cancel: &'a Cancellation,
}
