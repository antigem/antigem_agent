//! ACP v1 editor and external child execution. External programs are trusted
//! processes. Protocol permissions cannot constrain their ambient OS access.
use crate::rpc::{self, Connection, Fault, Stop};
use antigem_contract::*;
use antigem_engine::budget::{Budget, Kind, Lease};
use antigem_providers::privacy::Privacy;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    time::Duration,
};
mod callbacks;
pub mod delegation;
pub mod history;
mod options;
mod process;
mod profile;
mod services;
use callbacks::{Callbacks, Capture};
pub use callbacks::{Interaction, Permission, PermissionOption, Refuse};
pub use options::{Choice, OptionSpec};
pub use profile::{Launch, Listing, Profile, Server, discover};

fn digest(v: &impl Serialize) -> Result<String> {
    use sha2::{Digest, Sha256};
    Ok(format!("{:x}", Sha256::digest(encode(v)?)))
}
fn safe(v: &str, max: usize) -> bool {
    !v.trim().is_empty() && v.len() <= max && !v.chars().any(char::is_control)
}
fn field<'a>(v: &'a Value, key: &str, max: usize) -> Result<&'a str> {
    v[key]
        .as_str()
        .filter(|s| safe(s, max))
        .ok_or(Error::Protocol)
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Saved {
    fingerprint: String,
    native: String,
}
impl Saved {
    pub fn native(&self) -> &str {
        &self.native
    }
}
#[derive(Serialize)]
pub struct Capabilities {
    pub advertised: Value,
    pub client_services: Value,
    pub authorized_servers: BTreeSet<RequestId>,
    pub mounted_servers: BTreeSet<RequestId>,
    pub permissions: bool,
    pub auth_methods: Vec<String>,
}
#[derive(Debug, Serialize)]
pub struct Answer {
    pub reason: String,
    pub text: String,
    pub updates: usize,
    pub late: u64,
}
pub struct Client {
    connection: Connection,
    _process: process::Process,
    launch: Launch,
    caps: Capabilities,
    callbacks: Rc<Callbacks>,
    current: Option<Saved>,
    legacy: bool,
    uncertain: bool,
    _lease: Lease,
}

impl Launch {
    pub async fn approve(self, stamp: &str, interaction: Rc<dyn Interaction>) -> Result<Client> {
        if stamp != self.stamp {
            return Err(Error::StaleReply);
        }
        let checked = tokio::task::spawn_blocking(move || {
            self.recheck()?;
            Ok::<_, Error>(self)
        })
        .await
        .map_err(|_| Error::Interrupted)??;
        checked.start(interaction).await
    }
    async fn start(self, interaction: Rc<dyn Interaction>) -> Result<Client> {
        let pool = Budget::process();
        let lease = pool.reserve(Kind::Cache, None, 1024 * 1024)?;
        let (mut child, socket) = process::Process::spawn(&self)?;
        let (rx, tx) = socket.into_split();
        let callbacks = Rc::new(Callbacks {
            identity: self.profile.id.clone(),
            files: self.profile.files.clone(),
            cwd: self.cwd.clone(),
            form: self.profile.form,
            workspace: self.workspace.clone(),
            interaction,
            permissions: self.profile.permissions,
            privacy: self.guard.clone(),
            capture: Default::default(),
            options: Default::default(),
            session: Default::default(),
            commands: Default::default(),
            auth: Default::default(),
            busy: Default::default(),
            late: Default::default(),
        });
        let connection = rpc::start(rx, tx, callbacks.clone(), pool, 10000)?;
        let peer = connection.peer();
        child.monitor(peer.disconnected())?;
        let mut offered = json!({"session":{"configOptions":{"boolean":{}}}});
        if !self.profile.files.is_empty() {
            offered["fs"] = json!({"readTextFile":true});
        }
        if self.profile.form {
            offered["elicitation"] = json!({"form":{}});
        }
        let hello = peer
            .ask(
                "initialize",
                json!({"protocolVersion":crate::PROTOCOL_VERSION,
            "clientInfo":{"name":"antigem","version":env!("CARGO_PKG_VERSION")},
            "clientCapabilities":offered}),
                &Stop::default(),
                self.profile.timeout_ms.min(30000),
            )
            .await
            .map_err(Fault::engine)?;
        if hello["protocolVersion"] != crate::PROTOCOL_VERSION {
            return Err(Error::IncompatibleVersion);
        }
        let advertised = hello
            .get("agentCapabilities")
            .cloned()
            .unwrap_or_else(|| json!({}));
        if !advertised.is_object() {
            return Err(Error::Protocol);
        }
        bounded_json(&advertised, 65536)?;
        self.guard.validate_json(&advertised)?;
        let mut auth_methods = vec![];
        for item in hello["authMethods"].as_array().into_iter().flatten() {
            if item.get("type").is_some() && item["type"] != "agent" {
                continue;
            }
            let id = field(item, "id", 128)?.to_owned();
            if auth_methods.len() >= 32 || auth_methods.contains(&id) {
                return Err(Error::Protocol);
            }
            self.guard.require_clean(&id)?;
            auth_methods.push(id);
        }
        let caps = Capabilities {
            advertised,
            client_services: offered,
            authorized_servers: self.profile.servers.keys().cloned().collect(),
            mounted_servers: Default::default(),
            permissions: self.profile.permissions,
            auth_methods,
        };
        let mut client = Client {
            connection,
            _process: child,
            launch: self,
            caps,
            callbacks,
            current: None,
            legacy: false,
            uncertain: false,
            _lease: lease,
        };
        if let Some(method) = client.launch.profile.authentication.clone() {
            client.authenticate(&method).await?
        }
        Ok(client)
    }
}
impl Client {
    pub fn capabilities(&self) -> &Capabilities {
        &self.caps
    }
    pub fn options(&self) -> Vec<OptionSpec> {
        self.callbacks.options.borrow().clone()
    }
    pub fn commands(&self) -> Vec<String> {
        self.callbacks.commands.borrow().clone()
    }
    pub fn current(&self) -> Option<&Saved> {
        self.current.as_ref()
    }
    pub fn uncertain(&self) -> bool {
        self.uncertain
    }
    pub fn disconnected(&self) -> Stop {
        self.connection.peer().disconnected()
    }
    pub fn fingerprint(&self) -> &str {
        &self.launch.stamp
    }
    fn supports(&self, key: &str) -> bool {
        self.caps.advertised["sessionCapabilities"][key].is_object()
    }
    fn verified(&self) -> Result<()> {
        if self.disconnected().cancelled() {
            return Err(Error::Unavailable);
        }
        if antigem_native::workspace::Workspace::identity(std::path::Path::new(&self.launch.cwd))?
            != self.launch.workspace
        {
            return Err(Error::WrongBinding);
        }
        Ok(())
    }
    async fn ask(&self, method: &str, p: Value) -> Result<Value> {
        self.verified()?;
        let response = self
            .connection
            .peer()
            .ask(method, p, &Stop::default(), self.launch.profile.timeout_ms)
            .await
            .map_err(Fault::engine)?;
        if !response.is_object() {
            return Err(Error::Protocol);
        }
        bounded_json(&response, MAX_MESSAGE)?;
        self.launch.guard.validate_json(&response)?;
        Ok(response)
    }
    pub async fn authenticate(&mut self, method: &str) -> Result<()> {
        if self.current.is_some() || !self.caps.auth_methods.iter().any(|a| a == method) {
            return Err(Error::Denied);
        }
        self.ask("authenticate", json!({"methodId":method})).await?;
        self.callbacks.auth.replace(Some("authenticated".into()));
        Ok(())
    }
    pub async fn auth_status(&self) -> Result<String> {
        if !self.caps.advertised["auth"]["status"].is_object() {
            return Err(Error::Unsupported);
        }
        let answer = self.ask("auth/status", json!({})).await?;
        let state = field(&answer, "state", 64)?.to_owned();
        self.callbacks.auth.replace(Some(state.clone()));
        Ok(state)
    }
    pub async fn logout(&mut self) -> Result<()> {
        if !self.caps.advertised["auth"]["logout"].is_object() {
            return Err(Error::Unsupported);
        }
        self.ask("logout", json!({})).await?;
        self.callbacks.auth.replace(Some("unauthenticated".into()));
        self.clear();
        Ok(())
    }
    pub async fn list(&self, cursor: Option<&str>) -> Result<Value> {
        if !self.supports("list") {
            return Err(Error::Unsupported);
        }
        let mut p = json!({"cwd":self.launch.cwd});
        if let Some(c) = cursor {
            if !safe(c, 2048) {
                return Err(Error::InvalidMessage);
            }
            p["cursor"] = json!(c);
        }
        let mut result = self.ask("session/list", p).await?;
        let items = result["sessions"].as_array_mut().ok_or(Error::Protocol)?;
        items.retain(|v| v["cwd"] == self.launch.cwd);
        Ok(result)
    }
    pub async fn session_options(&self) -> Result<Vec<OptionSpec>> {
        if !self.supports("options") {
            return Err(Error::Unsupported);
        }
        let v = self
            .ask("session/options", json!({"cwd":self.launch.cwd}))
            .await?;
        options::parse(&v, &self.launch.guard)
    }
    pub async fn create(&mut self) -> Result<Saved> {
        self.setup("new", None).await
    }
    pub async fn restore(&mut self, saved: &Saved, replay: bool) -> Result<Saved> {
        if saved.fingerprint != self.launch.stamp || !safe(&saved.native, 512) {
            return Err(Error::WrongBinding);
        }
        let method = if replay && self.caps.advertised["loadSession"] == true {
            "load"
        } else if !replay && self.supports("resume") {
            "resume"
        } else {
            return Err(Error::Unsupported);
        };
        self.setup(method, Some(saved)).await
    }
    fn capture(&self, id: &str, replay: bool, stop: &Stop) -> Result<()> {
        if self.callbacks.capture.borrow().is_some() {
            return Err(Error::Busy);
        }
        self.callbacks.capture.replace(Some(Capture {
            id: id.into(),
            replay,
            text: String::new(),
            updates: 0,
            stop: stop.clone(),
            callbacks_closed: Stop::default(),
            emitted: 0,
            prompted: Default::default(),
            error: None,
            cancel: false,
            _lease: Budget::process().reserve(Kind::Stream, None, 524288)?,
        }));
        Ok(())
    }
    async fn setup(&mut self, operation: &str, saved: Option<&Saved>) -> Result<Saved> {
        if self.callbacks.auth.borrow().as_deref() == Some("unauthenticated") {
            return Err(Error::Authentication);
        }
        if self.current.is_some() || self.uncertain {
            return Err(Error::Busy);
        }
        for (id, s) in &self.launch.profile.servers {
            if matches!(s, Server::Http { .. })
                && self.caps.advertised["mcpCapabilities"]["http"] != true
            {
                return Err(Error::Unsupported);
            }
            s.wire(id)?;
        }
        let mut params = json!({"cwd":self.launch.cwd,"mcpServers":self.launch.servers});
        if let Some(s) = saved {
            params["sessionId"] = json!(s.native);
            self.capture(&s.native, true, &Stop::default())?;
        }
        self.uncertain = true;
        let response = self.ask(&format!("session/{operation}"), params).await;
        if let Some(c) = self.callbacks.capture.borrow_mut().take() {
            c.stop.cancel();
            if let Some(e) = c.error {
                return Err(e);
            }
        }
        let body = response?;
        let id = match saved {
            Some(s) => {
                if body.get("sessionId").is_some_and(|v| v != &s.native) {
                    return Err(Error::WrongBinding);
                }
                s.native.clone()
            }
            None => field(&body, "sessionId", 512)?.to_owned(),
        };
        self.legacy = body["configOptions"].as_array().is_none_or(Vec::is_empty);
        let options = options::parse(&body, &self.launch.guard)?;
        if !options.is_empty() || saved.is_none() {
            self.callbacks.options.replace(options);
        }
        let session = Saved {
            fingerprint: self.launch.stamp.clone(),
            native: id.clone(),
        };
        self.callbacks.session.replace(Some(id));
        self.current = Some(session.clone());
        self.caps.mounted_servers = self.caps.authorized_servers.clone();
        if let Some(model) = self.launch.profile.model.clone() {
            let spec = self.model_option()?;
            if spec.current != model {
                self.select(&spec.id, json!(model)).await?
            }
        }
        self.uncertain = false;
        Ok(session)
    }
    fn model_option(&self) -> Result<OptionSpec> {
        let mut models = self
            .options()
            .into_iter()
            .filter(|v| v.category.as_deref() == Some("model"));
        let model = models.next().ok_or(Error::Unsupported)?;
        if models.next().is_some() {
            return Err(Error::Protocol);
        }
        Ok(model)
    }
    pub async fn select(&mut self, id: &str, value: Value) -> Result<()> {
        let session = self.current.as_ref().ok_or(Error::Unavailable)?;
        let option = self
            .options()
            .into_iter()
            .find(|p| p.id == id)
            .ok_or(Error::Unsupported)?;
        if !option.accepts(&value) {
            return Err(Error::InvalidMessage);
        }
        if option.category.as_deref() == Some("model")
            && self
                .launch
                .profile
                .model
                .as_ref()
                .is_some_and(|m| value != *m)
        {
            return Err(Error::Denied);
        }
        let all = if self.legacy && id == "mode" {
            self.ask(
                "session/set_mode",
                json!({"sessionId":session.native,"modeId":value}),
            )
            .await?;
            let mut next = self.options();
            next.iter_mut()
                .find(|v| v.id == id)
                .ok_or(Error::Protocol)?
                .current = value.clone();
            next
        } else {
            let result=self.ask("session/set_config_option",json!({"sessionId":session.native,"configId":id,"value":value,"type":if value.is_boolean(){"boolean"}else{"select"}})).await?;
            options::parse(&result, &self.launch.guard)?
        };
        if !all.iter().any(|v| v.id == id && v.current == value) {
            return Err(Error::RevisionConflict);
        }
        self.callbacks.options.replace(all);
        Ok(())
    }
    pub async fn title(&self, title: &str) -> Result<String> {
        if !self.supports("title") {
            return Err(Error::Unsupported);
        }
        if !safe(title, 256) {
            return Err(Error::InvalidMessage);
        }
        self.launch.guard.require_clean(title)?;
        let s = self.current.as_ref().ok_or(Error::Unavailable)?;
        let result = self
            .ask(
                "session/set_title",
                json!({"sessionId":s.native,"title":title}),
            )
            .await?;
        Ok(field(&result, "title", 256)?.into())
    }
    fn clear(&mut self) {
        self.callbacks.session.replace(None);
        self.callbacks.options.borrow_mut().clear();
        self.callbacks.commands.borrow_mut().clear();
        self.caps.mounted_servers.clear();
        self.current = None;
    }
    pub async fn close(&mut self, delete: bool) -> Result<()> {
        let method = if delete { "delete" } else { "close" };
        if !self.supports(method) {
            return Err(Error::Unsupported);
        }
        let s = self.current.as_ref().ok_or(Error::Unavailable)?;
        self.ask(&format!("session/{method}"), json!({"sessionId":s.native}))
            .await?;
        self.clear();
        Ok(())
    }
    /// Bind an independent operator-owned mirror to this exact ACP process
    /// profile and current session. ACP v1 has no native generation counter.
    pub fn portable_target(&self, local: Binding) -> Result<antigem_store::portable::Native> {
        use antigem_store::portable::{Native, Runtime};
        self.verified()?;
        let p = &self.launch.profile;
        let current = self.current.as_ref().ok_or(Error::Unavailable)?;
        if self.uncertain
            || local.profile != p.id
            || local.host != p.host
            || local.account != p.account
            || local.workspace != self.launch.workspace
            || local.provider != p.provider
        {
            return Err(Error::WrongBinding);
        }
        let model = match self.model_option() {
            Ok(spec) => spec.current.as_str().ok_or(Error::Unsupported)?.to_owned(),
            Err(Error::Unsupported) if p.model.is_none() => "agent-default".into(),
            Err(e) => return Err(e),
        };
        Ok(Native {
            local,
            runtime: Runtime::Acp,
            instance: RequestId::new(self.fingerprint())?,
            native_id: SessionId::new(current.native())?,
            generation: 1,
            model,
        })
    }
    /// Consume the one-use delivery. A transport error is not proof of
    /// non-delivery. The host must settle the matching portable observation.
    pub async fn handoff(
        &mut self,
        delivery: antigem_store::portable::Delivery,
        stop: &Stop,
    ) -> Result<Answer> {
        let m = delivery.manifest();
        if self.portable_target(m.target.local.clone())? != m.target
            || self.launch.profile.revision != m.profile_revision
        {
            return Err(Error::WrongBinding);
        }
        self.prompt(delivery.text(), stop).await
    }
    pub async fn prompt(&mut self, text: &str, stop: &Stop) -> Result<Answer> {
        if text.trim().is_empty() || text.len() > 65536 {
            return Err(Error::InvalidMessage);
        }
        self.blocks(vec![json!({"type":"text","text":text})], stop)
            .await
    }
    pub async fn blocks(&mut self, blocks: Vec<Value>, stop: &Stop) -> Result<Answer> {
        self.verified()?;
        if self.uncertain {
            return Err(Error::DeliveryUnknown);
        }
        if stop.cancelled() {
            return Err(Error::Cancelled);
        }
        if self.callbacks.auth.borrow().as_deref() == Some("unauthenticated") {
            return Err(Error::Authentication);
        }
        if let Some(model) = &self.launch.profile.model {
            if self.model_option()?.current != *model {
                return Err(Error::RevisionConflict);
            }
        }
        let id = self
            .current
            .as_ref()
            .ok_or(Error::Unavailable)?
            .native
            .clone();
        if blocks.is_empty() || blocks.len() > 64 {
            return Err(Error::InvalidMessage);
        }
        let caps = &self.caps.advertised["promptCapabilities"];
        for item in &blocks {
            match item["type"].as_str() {
                Some("text") if item["text"].is_string() => {}
                Some("resource_link") if item["name"].is_string() && item["uri"].is_string() => {}
                Some("resource")
                    if caps["embeddedContext"] == true && item["resource"]["text"].is_string() => {}
                Some("image" | "audio")
                    if caps[item["type"].as_str().ok_or(Error::InvalidMessage)?] == true
                        && item["data"].is_string()
                        && item["mimeType"].is_string() => {}
                _ => return Err(Error::Unsupported),
            }
        }
        let params = json!({"sessionId":id,"prompt":blocks});
        bounded_json(&params, MAX_MESSAGE)?;
        self.launch.guard.validate_json(&params)?;
        let turn = Stop::default();
        self.capture(&id, false, &turn)?;
        // Dropping a prompt future must not leave an orphan approval live.
        struct InFlight(Stop);
        impl Drop for InFlight {
            fn drop(&mut self) {
                self.0.cancel()
            }
        }
        let _in_flight = InFlight(
            self.callbacks
                .capture
                .borrow()
                .as_ref()
                .ok_or(Error::StaleReply)?
                .callbacks_closed
                .clone(),
        );
        self.uncertain = true;
        let peer = self.connection.peer();
        let wire = Stop::default();
        let task = peer.ask(
            "session/prompt",
            params,
            &wire,
            self.launch.profile.timeout_ms,
        );
        tokio::pin!(task);
        let answer = tokio::select! {
            biased;
            _=async{tokio::select!{_=stop.stopped()=>{},_=turn.stopped()=>{}}}=>{
                turn.cancel();
                if let Some(c)=self.callbacks.capture.borrow_mut().as_mut(){c.cancel=true;c.callbacks_closed.cancel()}
                let _=peer.notify("session/cancel",json!({"sessionId":id})).await;
                tokio::time::timeout(Duration::from_secs(2),&mut task).await.unwrap_or(Err(Fault::TIMEOUT))
            }
            result=&mut task=>result
        };
        let capture = self
            .callbacks
            .capture
            .borrow_mut()
            .take()
            .ok_or(Error::StaleReply)?;
        capture.callbacks_closed.cancel();
        let cancelled = stop.cancelled();
        turn.cancel();
        if let Some(e) = capture.error {
            return Err(e);
        }
        let result = answer.map_err(|_| Error::DeliveryUnknown)?;
        let reason = field(&result, "stopReason", 64)?;
        if !matches!(
            reason,
            "end_turn" | "max_tokens" | "max_turn_requests" | "refusal" | "cancelled"
        ) || cancelled && reason != "cancelled"
        {
            return Err(Error::DeliveryUnknown);
        }
        self.uncertain = false;
        Ok(Answer {
            reason: reason.into(),
            text: if reason == "cancelled" {
                String::new()
            } else {
                self.launch.guard.clean(&capture.text)
            },
            updates: capture.updates,
            late: self.callbacks.late.get(),
        })
    }
}
