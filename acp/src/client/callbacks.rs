use super::*;
use crate::rpc::{Answer, Fault, Handler, Id, LocalTask, Peer};

/// Only the owning host implements decisions. Peer text is display data.
/// Returning None means cancelled, never an implicit grant.
pub trait Interaction {
    fn choose(&self, review: Permission) -> LocalTask<Option<String>>;
    fn form(&self, _question: Value) -> LocalTask<Option<String>> {
        Box::pin(async { None })
    }
    fn update(&self, _session: &str, _body: &Value, _replay: bool) {}
}
#[derive(Debug, Serialize)]
pub struct Permission {
    pub source: &'static str,
    pub profile: ProfileId,
    pub workspace: WorkspaceId,
    pub session: String,
    pub call: Value,
    pub options: Vec<PermissionOption>,
}
#[derive(Debug, Serialize, Clone)]
pub struct PermissionOption {
    pub id: String,
    pub name: String,
    pub kind: String,
}
pub struct Refuse;
impl Interaction for Refuse {
    fn choose(&self, _: Permission) -> LocalTask<Option<String>> {
        Box::pin(async { None })
    }
}
pub(super) struct Capture {
    pub id: String,
    pub replay: bool,
    pub text: String,
    pub updates: usize,
    pub stop: Stop,
    pub callbacks_closed: Stop,
    pub emitted: usize,
    pub prompted: BTreeSet<String>,
    pub error: Option<Error>,
    pub cancel: bool,
    pub _lease: Lease,
}
pub(super) struct Callbacks {
    pub cwd: String,
    pub files: BTreeSet<String>,
    pub form: bool,
    pub identity: ProfileId,
    pub workspace: WorkspaceId,
    pub interaction: Rc<dyn Interaction>,
    pub permissions: bool,
    pub privacy: Privacy,
    pub capture: RefCell<Option<Capture>>,
    pub options: RefCell<Vec<OptionSpec>>,
    pub session: RefCell<Option<String>>,
    pub commands: RefCell<Vec<String>>,
    pub auth: RefCell<Option<String>>,
    pub busy: Cell<bool>,
    pub late: Cell<u64>,
}
fn cancelled() -> Value {
    json!({"outcome":{"outcome":"cancelled"}})
}
impl Callbacks {
    fn permission(&self, p: &Value) -> Result<Option<(Permission, Stop)>> {
        let mut active = self.capture.borrow_mut();
        let Some(c) = active.as_mut() else {
            return Ok(None);
        };
        if c.replay
            || c.cancel
            || c.stop.cancelled()
            || c.callbacks_closed.cancelled()
            || !self.permissions
            || p["sessionId"] != c.id
            || self.busy.get()
        {
            return Ok(None);
        }
        let tool = &p["toolCall"];
        let key = field(tool, "toolCallId", 256)?;
        if c.prompted.len() >= 128 || !c.prompted.insert(key.to_owned()) {
            return Ok(None);
        }
        bounded_json(p, 32768)?;
        self.privacy.validate_json(p)?;
        let mut ids = BTreeSet::new();
        let mut options = vec![];
        let entries = p["options"].as_array().ok_or(Error::Protocol)?;
        if entries.is_empty() || entries.len() > 32 {
            return Err(Error::Protocol);
        }
        for entry in entries {
            let id = field(entry, "optionId", 256)?;
            if !ids.insert(id) {
                return Err(Error::Protocol);
            }
            let kind = field(entry, "kind", 64)?;
            if !matches!(kind, "allow_once" | "reject_once") {
                continue;
            }
            options.push(PermissionOption {
                id: id.into(),
                name: field(entry, "name", 512)?.into(),
                kind: kind.into(),
            });
        }
        if options.is_empty() {
            return Ok(None);
        }
        Ok(Some((
            Permission {
                source: "peer",
                profile: self.identity.clone(),
                workspace: self.workspace.clone(),
                session: c.id.clone(),
                call: tool.clone(),
                options,
            },
            c.callbacks_closed.clone(),
        )))
    }
    fn event(&self, session: &str, u: &Value) -> Result<()> {
        let mut active = self.capture.borrow_mut();
        let capture = active.as_mut().filter(|c| c.id == session);
        let replay = capture.as_ref().is_some_and(|c| c.replay);
        let current = self.session.borrow().as_deref() == Some(session);
        if capture.is_none() && !current {
            return Err(Error::WrongBinding);
        }
        let kind = field(u, "sessionUpdate", 128)?;
        if let Some(c) = capture.as_ref() {
            if c.callbacks_closed.cancelled() || c.stop.cancelled() {
                self.late.set(self.late.get().saturating_add(1));
                return Ok(());
            }
            if c.updates >= 16384 {
                return Err(Error::Budget);
            }
        }
        match kind {
            "config_option_update" => {
                self.options.replace(options::parse(u, &self.privacy)?);
            }
            "current_mode_update" => {
                let value = &u["currentModeId"];
                let mut options = self.options.borrow_mut();
                if let Some(m) = options
                    .iter_mut()
                    .find(|p| p.category.as_deref() == Some("mode"))
                {
                    if !m.accepts(value) {
                        return Err(Error::Protocol);
                    }
                    m.current = value.clone();
                }
            }
            "available_commands_update" => {
                let commands = u["availableCommands"].as_array().ok_or(Error::Protocol)?;
                if commands.len() > 128 {
                    return Err(Error::Budget);
                }
                let mut names = Vec::new();
                for item in commands {
                    names.push(field(item, "name", 128)?.to_owned())
                }
                self.privacy.validate_json(&json!(names))?;
                self.commands.replace(names);
            }
            _ if capture.is_none() => {
                self.late.set(self.late.get().saturating_add(1));
                return Ok(());
            }
            _ => {}
        }
        let mut notification = u.clone();
        if let Some(c) = capture {
            c.updates += 1;
            if c.cancel || c.stop.cancelled() {
                self.late.set(self.late.get().saturating_add(1));
                return Ok(());
            }
            match kind {
                "agent_message_chunk" | "user_message_chunk" | "agent_thought_chunk" => {
                    let block = &u["content"];
                    let text = block["text"].as_str().unwrap_or_default();
                    if !c.replay && kind == "agent_message_chunk" && block["type"] == "text" {
                        if c.text.len() + text.len() > 65536 {
                            return Err(Error::TooLarge);
                        }
                        c.text.push_str(text);
                    }
                    // A registered secret can span chunks. Release only
                    // screened complete public lines before the final reply.
                    notification =
                        json!({"sessionUpdate":kind,"type":block["type"],"bytes":text.len()});
                    if kind == "agent_message_chunk" && !c.replay && text.contains('\n') {
                        if let Some(end) = c
                            .text
                            .rfind('\n')
                            .map(|n| n + 1)
                            .filter(|end| *end > c.emitted)
                        {
                            let line = self.privacy.clean(&c.text[c.emitted..end]);
                            c.emitted = end;
                            notification["text"] = json!(line);
                        }
                    }
                }
                "plan"
                | "tool_call"
                | "tool_call_update"
                | "usage_update"
                | "session_info_update"
                | "config_option_update"
                | "available_commands_update"
                | "current_mode_update" => {}
                _ => return Ok(()),
            }
        }
        bounded_json(&notification, 65536)?;
        self.privacy.validate_json(&notification)?;
        drop(active);
        self.interaction.update(session, &notification, replay);
        Ok(())
    }
}
impl Handler for Callbacks {
    fn request(
        self: Rc<Self>,
        _: Peer,
        _: Id,
        method: String,
        p: Value,
        stop: Stop,
    ) -> LocalTask<Answer> {
        let read = method == "fs/read_text_file" && !self.files.is_empty();
        let form = method == "elicitation/create" && self.form;
        if read || form {
            let Ok(turn) = self.active(&p) else {
                return Box::pin(async { Err(Fault::DENIED) });
            };
            if self.busy.replace(true) {
                return Box::pin(async { Err(Fault::BUSY) });
            }
            return Box::pin(async move {
                let service = async {
                    if read {
                        self.read(&p).await
                    } else {
                        self.elicit(&p).await
                    }
                };
                let answer = tokio::select! {
                    biased;
                    _=turn.stopped()=>Err(Fault::CANCELLED),
                    _=stop.stopped()=>Err(Fault::CANCELLED),
                    r=tokio::time::timeout(Duration::from_secs(60),service)=>r.unwrap_or(Err(Fault::TIMEOUT))
                };
                self.busy.set(false);
                answer
            });
        }
        if method != "session/request_permission" {
            return Box::pin(async { Err(Fault::METHOD) });
        }
        let Ok(Some((prompt, turn))) = self.permission(&p) else {
            return Box::pin(async { Ok(cancelled()) });
        };
        self.busy.set(true);
        Box::pin(async move {
            let choices = prompt.options.clone();
            let answer = tokio::select! {
                biased;
                _=turn.stopped()=>None,
                _=stop.stopped()=>None,
                result=tokio::time::timeout(Duration::from_secs(60),self.interaction.choose(prompt))=>result.ok().flatten()
            };
            self.busy.set(false);
            if !turn.cancelled() && !stop.cancelled() {
                if let Some(id) = answer.filter(|id| choices.iter().any(|s| s.id == *id)) {
                    return Ok(json!({"outcome":{"outcome":"selected","optionId":id}}));
                }
            }
            Ok(cancelled())
        })
    }
    fn received(&self, method: &str, result: &Answer) {
        match method {
            "session/prompt" | "session/load" | "session/resume" => {
                if let Some(c) = self.capture.borrow().as_ref() {
                    c.callbacks_closed.cancel()
                }
            }
            "session/new" => {
                if let Ok(body) = result {
                    if let Ok(id) = field(body, "sessionId", 512) {
                        self.session.replace(Some(id.to_owned()));
                    }
                }
            }
            _ => {}
        }
    }
    fn notification(&self, _: &Peer, method: &str, p: Value) {
        if method == "auth/status_update" {
            if p["state"] == "unauthenticated" {
                if let Some(c) = self.capture.borrow_mut().as_mut() {
                    c.error = Some(Error::Authentication);
                    c.callbacks_closed.cancel();
                    c.stop.cancel();
                }
            }
            self.auth.replace(
                p["state"]
                    .as_str()
                    .filter(|s| matches!(*s, "authenticated" | "unauthenticated" | "not_required"))
                    .map(str::to_owned),
            );
            return;
        }
        if method != "session/update" {
            return;
        }
        let Some(id) = p["sessionId"].as_str() else {
            return;
        };
        if let Err(e) = self.event(id, &p["update"]) {
            if let Some(c) = self.capture.borrow_mut().as_mut().filter(|c| c.id == id) {
                c.error = Some(e);
                c.callbacks_closed.cancel();
                c.stop.cancel();
            }
        }
    }
    fn disconnect(&self) {
        if let Some(c) = self.capture.borrow().as_ref() {
            c.callbacks_closed.cancel();
            c.stop.cancel()
        }
    }
}
