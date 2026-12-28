//! Optional client capabilities. The client is a separate authority. A
//! caller's advertised service never changes local workspace permissions.
use super::*;
use super::{
    turn::Turn,
    updates::{self, Display},
};

#[derive(Default)]
pub(super) struct Clients {
    docs: BTreeMap<String, String>,
    _leases: BTreeMap<String, Lease>,
}
pub(super) enum Work {
    Read(String),
    Write {
        path: String,
        before: String,
        after: String,
    },
    Terminal(config::Terminal),
    Plan(Value),
    #[cfg(feature = "media")]
    Image(Box<antigem_media::request::Prepared>),
    #[cfg(feature = "mcp")]
    Remote(Box<antigem_mcp::catalog::Intent>),
}
pub(super) struct Checked {
    pub(super) review: ServiceReview,
    pub(super) work: Work,
    pub(super) content: Vec<Value>,
}
fn compact(v: &impl Serialize) -> Result<String> {
    String::from_utf8(bounded_json(v, 32768)?).map_err(|_| Error::InvalidMessage)
}
impl Clients {
    pub fn new(a: &Agent, mode: &str, map: &mut BTreeMap<String, Value>) -> Self {
        let clients = Self::default();
        if mode == "chat" {
            return clients;
        }
        let caps = a.caps.borrow();
        let mut add = |key: &str, desc: &str, fields: Value, required: &[&str]| {
            map.insert(
                key.to_owned(),
                json!({"name":key,"description":desc,"parameters":{"type":"object",
                "properties":fields,"required":required,"additionalProperties":false}}),
            );
        };
        let text = json!({"type":"string"});
        let path = json!({"type":"string","description":"Relative path in the approved project."});
        if caps.read {
            add(
                "client_read_file",
                "Read the editor version with an opaque revision.",
                json!({"path":path}),
                &["path"],
            );
        }
        if caps.write && mode == "coding" {
            add(
                "client_apply_patch",
                "Propose one exact substitution to a previously read editor document.",
                json!({"path":path,"revision":text,"old":text,"new":text}),
                &["path", "revision", "old", "new"],
            );
        }
        if caps.terminal && mode == "coding" {
            add(
                "client_terminal",
                "Ask the client to run one preconfigured command in this project.",
                json!({"program":{"type":"string","enum":a.config.services.terminals.keys().collect::<Vec<_>>()}}),
                &["program"],
            );
        }
        add(
            "update_plan",
            "Display the proposed steps in the editor.",
            json!({"entries":{"type":"array","maxItems":32,"items":{"type":"object","required":["content","priority","status"],"properties":{
                "content":text,"priority":{"enum":["high","medium","low"]},"status":{"enum":["pending","in_progress","completed"]}}}}}),
            &["entries"],
        );
        clients
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    path: String,
    revision: String,
    old: String,
    new: String,
}
impl Turn<'_> {
    fn review_client(&self, call: &Call) -> Result<Option<Work>> {
        let args = &call.arguments;
        let one = |name: &str| -> Result<String> {
            if args.as_object().is_none_or(|m| m.len() != 1) {
                return Err(Error::InvalidMessage);
            }
            Ok(field(args, name).map_err(|e| e.engine())?.into())
        };
        Ok(Some(match call.name.as_str() {
            "client_read_file" => Work::Read(one("path")?),
            "client_apply_patch" => {
                let Edit {
                    path,
                    revision,
                    old,
                    new,
                } = serde_json::from_value(args.clone()).map_err(|_| Error::InvalidMessage)?;
                let before = self
                    .services
                    .docs
                    .get(&path)
                    .ok_or(Error::RevisionConflict)?;
                if self.ws.editor_path(&path)?.to_str().is_none()
                    || stamp(&before)? != revision
                    || old.is_empty()
                    || old == new
                    || before.match_indices(&old).count() != 1
                {
                    return Err(Error::RevisionConflict);
                }
                let at = before.find(&old).ok_or(Error::RevisionConflict)?;
                if before[at + old.chars().next().ok_or(Error::InvalidMessage)?.len_utf8()..]
                    .contains(&old)
                {
                    return Err(Error::RevisionConflict);
                }
                let after = before.replacen(&old, &new, 1);
                self.auth.privacy.require_clean(&after)?;
                if after.len() > 24576 {
                    return Err(Error::TooLarge);
                }
                Work::Write {
                    path,
                    before: before.clone(),
                    after,
                }
            }
            "client_terminal" => {
                let id = RequestId::new(one("program")?)?;
                Work::Terminal(
                    self.agent
                        .config
                        .services
                        .terminals
                        .get(&id)
                        .ok_or(Error::Denied)?
                        .clone(),
                )
            }
            "update_plan" => {
                let entries = args["entries"]
                    .as_array()
                    .filter(|v| !v.is_empty() && v.len() <= 32)
                    .ok_or(Error::InvalidMessage)?;
                let mut rows = vec![];
                for item in entries {
                    let content = field(item, "content").map_err(|_| Error::InvalidMessage)?;
                    if content.len() > 1024
                        || !matches!(item["priority"].as_str(), Some("low" | "medium" | "high"))
                        || !matches!(
                            item["status"].as_str(),
                            Some("pending" | "in_progress" | "completed")
                        )
                    {
                        return Err(Error::InvalidMessage);
                    }
                    rows.push(json!({"content":content,"priority":item["priority"],"status":item["status"]}));
                }
                Work::Plan(json!({"sessionUpdate":"plan","entries":rows}))
            }
            _ => return Ok(None),
        }))
    }
    fn prepare(&mut self, call: &Call, at: Clock) -> Result<Option<Checked>> {
        if !self.registry.contains_key(&call.name) {
            #[cfg(feature = "mcp")]
            if self.remote.as_ref().is_some_and(|m| m.handles(&call.name)) {
                return self.remote_review(call, at).map(Some);
            }
            return Err(Error::Denied);
        }
        #[cfg(feature = "mcp")]
        if self.remote.as_ref().is_some_and(|m| m.handles(&call.name)) {
            return self.remote_review(call, at).map(Some);
        }
        #[cfg(feature = "media")]
        if matches!(
            call.name.as_str(),
            "generate_image" | "edit_image" | "view_image"
        ) {
            return self.image_review(call, at).map(Some);
        }
        if !call.name.starts_with("client_") && call.name != "update_plan" {
            return Ok(None);
        }
        let mut review = self.ws.review_service_from(call, "editor:native", at)?;
        let effective = review.call().clone();
        if effective != *call {
            return Err(Error::Denied);
        }
        if let Some(name) = call
            .name
            .strip_prefix("client_")
            .filter(|n| matches!(*n, "read_file" | "apply_patch"))
        {
            self.ws.resolve_service(
                &mut review,
                &Call {
                    name: name.into(),
                    ..call.clone()
                },
                at,
            )?;
        }
        let work = self.review_client(call)?.ok_or(Error::Unsupported)?;
        let mut content = vec![];
        let preview = match &work {
            Work::Read(path) => format!("Read the editor copy of {:?}", self.ws.editor_path(path)?),
            Work::Write {
                path,
                before,
                after,
            } => {
                let destination = self.ws.editor_path(path)?;
                content.push(
                    json!({"type":"diff","path":destination,"oldText":before,"newText":after}),
                );
                format!(
                    "Replace the editor copy at {destination:?}. A fresh comparison precedes the write. ACP v1 has no atomic compare-and-write."
                )
            }
            Work::Terminal(t) => format!(
                "Client-managed program with the client's filesystem and network access. Working directory {:?}. Command {}",
                self.agent.root,
                compact(t)?
            ),
            Work::Plan(v) => compact(v)?,
            #[cfg(any(feature = "media", feature = "mcp"))]
            _ => return Err(Error::Denied),
        };
        review.describe(preview)?;
        Ok(Some(Checked {
            review,
            work,
            content,
        }))
    }
    pub(super) async fn tool(&mut self) -> Answer<()> {
        let call = self.engine.proposed().ok_or(Fault::INTERNAL)?.clone();
        let at = clock(&self.client);
        let seq = self.engine.cursor() + 1;
        let mut pending = match self.prepare(&call, at) {
            Ok(Some(mut action)) => {
                self.engine.review(&mut action.review, at)?;
                Some(action)
            }
            Ok(None) => {
                self.engine.review(&mut self.ws, at)?;
                None
            }
            Err(_) => {
                self.engine.review(&mut DenyAll, at)?;
                None
            }
        };
        if matches!(self.engine.state(), State::Waiting(_) | State::Authorized) {
            let mut locations = vec![];
            if let Some(path) = call.arguments["path"].as_str() {
                if let Ok(path) = self.ws.editor_path(path) {
                    locations.push(json!({"path":path}))
                }
            }
            let mut content = pending
                .as_mut()
                .map_or_else(Vec::new, |a| std::mem::take(&mut a.content));
            if pending.is_none() {
                if let Some((path, old, new)) = self.ws.pending_diff(65536)? {
                    content.push(json!({"type":"diff","path":self.agent.root.join(path),"oldText":old,"newText":new}))
                }
            }
            if !locations.is_empty() || !content.is_empty() {
                let item = Display::Tool { locations, content };
                self.auth
                    .privacy
                    .validate_json(&serde_json::to_value(&item).map_err(|_| Fault::INTERNAL)?)?;
                self.open.editor.annotate(seq, &item)?;
            }
        }
        self.flush().await?;
        if let State::Waiting(decision_id) = self.engine.state() {
            let event = self.store().event(self.engine.cursor())?;
            let run_id = event.run_id;
            let tool = updates::tool_id(&run_id, &call.id)?;
            let action = match event.data {
                Data::ApprovalPending {
                    preview,
                    expires_ms,
                    ..
                } => {
                    let wait = expires_ms
                        .saturating_sub(wall())
                        .min(self.agent.config.approval_ms);
                    let allow = updates::permission(
                        self.peer,
                        self.open.id(),
                        &tool,
                        &call.name,
                        &preview,
                        self.stop,
                        wait,
                    )
                    .await?;
                    self.ws.filter(Trigger::Approval, &call.name)?;
                    Action::Decide {
                        run_id,
                        decision_id,
                        allow,
                    }
                }
                Data::QuestionPending {
                    question,
                    expires_ms,
                    ..
                } if self.agent.caps.borrow().form => {
                    let answer=self.peer.ask("elicitation/create",json!({"mode":"form","sessionId":self.open.id(),
                        "toolCallId":tool,"message":question,"requestedSchema":{"type":"object",
                        "properties":{"answer":{"type":"string","title":"Answer","maxLength":4096}},"required":["answer"]}}),
                        self.stop,expires_ms.saturating_sub(wall()).min(self.agent.config.approval_ms)).await?;
                    if answer["action"] != "accept" {
                        return Err(Fault::CANCELLED);
                    }
                    let value = field(&answer["content"], "answer")?;
                    if value.len() > 4096 {
                        return Err(Fault::LIMIT);
                    }
                    self.auth.privacy.require_clean(value)?;
                    Action::Answer {
                        run_id,
                        decision_id,
                        text: value.into(),
                    }
                }
                _ => return Err(Fault::DENIED),
            };
            self.check()?;
            super::turn::submit(&mut self.engine, action, clock(&self.client))?;
            self.flush().await?;
        }
        if self.engine.state() != State::Authorized {
            return Ok(());
        }
        self.check()?;
        let time = clock(&self.client);
        if let Some(action) = pending {
            let permit = self.engine.begin(time)?;
            self.flush().await?;
            let mut detail = None;
            let response = self.service(action, &permit, &mut detail).await;
            let (status, body) = match response {
                Ok(content) => (Status::Success, content),
                Err(Error::DeliveryUnknown) => (
                    Status::Uncertain,
                    "The operation needs reconciliation.".into(),
                ),
                Err(Error::Cancelled) => (Status::Cancelled, "cancelled".into()),
                Err(e) => (Status::Blocked, e.to_string()),
            };
            self.engine
                .finish(permit, status, body, None, clock(&self.client))?;
            if let Some(note) = detail {
                self.open.editor.annotate(self.engine.cursor(), &note)?
            }
        } else if matches!(call.name.as_str(), "read_file" | "list_files" | "search") {
            let permit = self.engine.begin(time)?;
            self.flush().await?;
            let input = self
                .ws
                .prepare_read(&permit, time, &self.store().budget())?;
            let mut work = tokio::task::spawn_blocking(move || input.run());
            let result = tokio::select! {
                result=&mut work=>result.map_err(|_|Fault::INTERNAL)?,
                _=self.stop.stopped()=>{
                    self.ws.cancel_handle().store(true,std::sync::atomic::Ordering::Release);
                    let _=work.await;
                    self.engine.finish(permit,Status::Cancelled,"cancelled".into(),None,clock(&self.client))?;
                    return Err(Fault::CANCELLED)
                }
            };
            let report = self.ws.accept_read(result)?;
            self.engine.finish(
                permit,
                report.status,
                report.content,
                None,
                clock(&self.client),
            )?;
        } else {
            let c = self.client.clone();
            self.ws.perform(&mut self.engine, || clock(&c))?;
        }
        self.flush().await
    }
    async fn service(
        &mut self,
        p: Checked,
        permit: &Permit,
        detail: &mut Option<Display>,
    ) -> Result<String> {
        self.check().map_err(Fault::engine)?;
        let call = self
            .ws
            .authorize_service(p.review, permit, clock(&self.client))?;
        let (value, writes) = match p.work {
            Work::Read(path) => {
                let body = self.read_editor(&path).await?;
                // Never keep a raw copy for future diffs when either policy
                // would withhold or transform the editor document.
                let native = Call {
                    name: "read_file".into(),
                    ..call.clone()
                };
                for source in [&native, &call] {
                    if self
                        .ws
                        .filter_service("editor:native", source, &body, true)?
                        != body
                    {
                        return Err(Error::Denied);
                    }
                }
                let revision = stamp(&body)?;
                if self.services.docs.len() >= 16 && !self.services.docs.contains_key(&path) {
                    return Err(Error::Budget);
                }
                let lease = self.peer.budget().reserve(
                    Kind::Tool,
                    Some(self.open.id()),
                    body.len() as u64 + 2048,
                )?;
                let value = compact(&json!({"text":body,"revision":revision}))?;
                self.services.docs.insert(path.clone(), body);
                self.services._leases.insert(path, lease);
                (value, false)
            }
            Work::Write {
                path,
                before,
                after,
            } => {
                if self.read_editor(&path).await? != before {
                    return Err(Error::RevisionConflict);
                }
                self.check().map_err(Fault::engine)?;
                let dest = self.ws.editor_path(&path)?;
                self.services.docs.remove(&path);
                self.services._leases.remove(&path);
                let response = self
                    .peer
                    .ask(
                        "fs/write_text_file",
                        json!({"sessionId":self.open.id(),"path":dest,"content":after}),
                        self.stop,
                        self.agent.config.approval_ms,
                    )
                    .await
                    .map_err(|_| Error::DeliveryUnknown)?;
                if !response.is_object() {
                    return Err(Error::DeliveryUnknown);
                }
                (
                    compact(&json!({"saved":true,"revision":stamp(&after)?}))?,
                    true,
                )
            }
            Work::Terminal(t) => (self.terminal(t, permit).await?, true),
            Work::Plan(v) => {
                *detail = Some(Display::Plan(v));
                ("Plan displayed".into(), false)
            }
            #[cfg(feature = "media")]
            Work::Image(prepared) => self.run_image(*prepared, permit, detail).await?,
            #[cfg(feature = "mcp")]
            Work::Remote(intent) => self.run_remote(*intent, &call).await?,
        };
        self.ws
            .filter_service("editor:native", &call, &value, true)
            .and_then(|s| {
                if s.len() > 32768 {
                    Err(Error::TooLarge)
                } else {
                    Ok(s)
                }
            })
            .map_err(|e| if writes { Error::DeliveryUnknown } else { e })
    }
    async fn read_editor(&self, path: &str) -> Result<String> {
        let full = self.ws.editor_path(path)?;
        let response = self
            .peer
            .ask(
                "fs/read_text_file",
                json!({"sessionId":self.open.id(),"path":full}),
                self.stop,
                self.agent.config.approval_ms,
            )
            .await
            .map_err(Fault::engine)?;
        self.ws.editor_path(path)?;
        let text = response["content"].as_str().ok_or(Error::Protocol)?;
        if text.len() > 24576 {
            return Err(Error::TooLarge);
        }
        self.auth
            .privacy
            .require_clean(&text.replace("\r\n", "\n"))?;
        Ok(text.to_owned())
    }
    async fn terminal(&self, program: config::Terminal, permit: &Permit) -> Result<String> {
        let id = self.open.id();
        let created=self.peer.ask("terminal/create",json!({"sessionId":id,"cwd":self.agent.root,
            "command":program.executable,"args":program.arguments,"env":[],"outputByteLimit":16384}),
            self.stop,self.agent.config.approval_ms).await.map_err(|_|Error::DeliveryUnknown)?;
        let terminal = field(&created, "terminalId").map_err(|_| Error::DeliveryUnknown)?;
        if terminal.len() > 512 || terminal.chars().any(char::is_control) {
            return Err(Error::DeliveryUnknown);
        }
        let params = json!({"sessionId":id,"terminalId":terminal});
        let observed=async{
            self.auth.privacy.require_clean(terminal)?;
            let run=self.store().event(self.engine.cursor())?.run_id;
            updates::emit(self.peer,id,json!({"sessionUpdate":"tool_call_update",
                "toolCallId":updates::tool_id(&run,&permit.call().id)?,
                "content":[{"type":"terminal","terminalId":terminal}]})).await.map_err(Fault::engine)?;
            let done=self.peer.ask("terminal/wait_for_exit",params.clone(),self.stop,program.timeout_ms).await.map_err(Fault::engine)?;
            let output=self.peer.ask("terminal/output",params.clone(),self.stop,5000).await.map_err(Fault::engine)?;
            let text=output["output"].as_str().ok_or(Error::Protocol)?;
            if text.len()>16384||!output["truncated"].is_boolean(){return Err(Error::TooLarge)}
            compact(&json!({"output":self.auth.privacy.clean(text),"truncated":output["truncated"],
                "exitCode":done.get("exitCode").and_then(Value::as_i64),"signal":done.get("signal").and_then(Value::as_str).map(|s|self.auth.privacy.clean(s))}))
        }.await;
        let cleanup = Stop::default();
        if observed.is_err() {
            let _ = self
                .peer
                .ask("terminal/kill", params.clone(), &cleanup, 1500)
                .await;
        }
        self.peer
            .ask("terminal/release", params, &cleanup, 1500)
            .await
            .map_err(|_| Error::DeliveryUnknown)?;
        observed.map_err(|_| Error::DeliveryUnknown)
    }
}
