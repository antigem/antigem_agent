//! Stdio is a local host boundary. Clients get opaque session IDs, selected
//! operations and sanitized updates. They do not get a vault or a shell.
use crate::rpc::{self, Answer, Fault, Handler, Id, LocalTask, Peer, Stop};
use antigem_contract::*;
use antigem_engine::{
    Call, Clock, DenyAll, Permit, Session, SessionStore, State,
    budget::{Kind, Lease},
};
use antigem_native::{
    http::{Client, Control, EphemeralVault, Notice, TurnObserver},
    policy::{Policy, Trigger},
    workspace::{ServiceReview, Workspace},
};
use antigem_providers::{
    editor::{Dialect, OperationKind},
    plan::{Preparation, Preset, Profile, Source, SourceKind},
    privacy::Privacy,
    wire::Continuation,
};
use antigem_store::{
    Database, Phase, SqlStore,
    editor::{Editor, Scope},
    random_id,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    rc::Rc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::watch;
pub mod config;
use config::Authenticated;
pub use config::{Config, Credentials, Files};
#[cfg(feature = "delegation")]
mod children;
mod extensions;
#[cfg(feature = "media")]
mod media;
#[cfg(feature = "mcp")]
mod remote;
mod services;
mod sessions;
mod turn;
mod updates;
use sessions::Open;

pub const INSPECTOR: &str = "ai.antigem/inspector";
pub const SIDE: &str = "ai.antigem/side";
pub const CHILDREN: &str = "ai.antigem/agents";
fn stamp<T: Serialize>(value: &T) -> Result<String> {
    use sha2::{Digest, Sha256};
    Ok(format!("{:x}", Sha256::digest(encode(value)?)))
}
fn field<'a>(value: &'a Value, name: &str) -> Answer<&'a str> {
    value
        .get(name)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(Fault::PARAMS)
}
fn session_id(value: &Value) -> Answer<SessionId> {
    Ok(SessionId::new(field(value, "sessionId")?)?)
}
fn clock(client: &Client) -> Clock {
    Clock {
        unix_ms: wall(),
        monotonic_ms: client.now(),
    }
}
fn wall() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
#[derive(Default, Clone)]
struct Capabilities {
    read: bool,
    write: bool,
    terminal: bool,
    form: bool,
    inspector: bool,
    side: bool,
    children: bool,
}
struct Activity {
    method: String,
    session: Option<SessionId>,
    stop: Stop,
}
pub struct Agent {
    config: Config,
    root: PathBuf,
    private: PathBuf,
    workspace: WorkspaceId,
    uses: antigem_native::policy::Uses,
    db: Database,
    scope: Scope,
    signature: String,
    login: RefCell<Option<Rc<Authenticated>>>,
    expiry: RefCell<Option<tokio::task::JoinHandle<()>>>,
    credentials: Rc<dyn Credentials>,
    generation: Cell<u64>,
    connected: Cell<bool>,
    ready: Cell<bool>,
    caps: RefCell<Capabilities>,
    slots: std::sync::Arc<tokio::sync::Semaphore>,
    opened: RefCell<BTreeMap<SessionId, Rc<Open>>>,
    active: RefCell<BTreeMap<Id, Activity>>,
    changed: watch::Sender<()>,
    after: RefCell<BTreeMap<Id, (Peer, SessionId)>>,
    _lease: Lease,
}
impl Agent {
    pub fn new(
        config: Config,
        root: PathBuf,
        private: PathBuf,
        db: Database,
        credentials: Rc<dyn Credentials>,
    ) -> Result<Rc<Self>> {
        config.validate()?;
        let signature = stamp(&config)?;
        let _lease =
            db.budget()
                .reserve(Kind::Cache, None, encode(&config)?.len() as u64 * 4 + 65536)?;
        let workspace = Workspace::identity(&root)?;
        let root = root.canonicalize().map_err(|_| Error::Unavailable)?;
        antigem_native::workspace::private_dir(&private)?;
        let private = private.canonicalize().map_err(|_| Error::Storage)?;
        if root.starts_with(&private)
            || private.starts_with(&root)
            || root.parent().is_none()
            || Workspace::identity(&root)? != workspace
        {
            return Err(Error::Denied);
        }
        let actor = ActorId::new(format!("editor-{}", &stamp(&config.id)?[..32]))?;
        let scope = db.editor(actor, HostId::new("desktop")?, workspace.clone())?;
        let initial = if config.needs_auth() {
            None
        } else {
            Some(Rc::new(Authenticated::provision(
                &config,
                &*credentials,
                1,
            )?))
        };
        Ok(Rc::new(Self {
            slots: std::sync::Arc::new(tokio::sync::Semaphore::new(config.max_sessions.into())),
            config,
            root,
            private,
            workspace,
            uses: Default::default(),
            scope,
            db,
            credentials,
            signature,
            login: RefCell::new(initial),
            expiry: Default::default(),
            connected: Cell::new(false),
            ready: Cell::new(false),
            generation: Cell::new(1),
            caps: Default::default(),
            opened: Default::default(),
            active: Default::default(),
            changed: watch::channel(()).0,
            after: Default::default(),
            _lease,
        }))
    }
    pub fn connection<R, W>(self: Rc<Self>, input: R, output: W) -> Result<rpc::Connection>
    where
        R: tokio::io::AsyncRead + Unpin + 'static,
        W: tokio::io::AsyncWrite + Unpin + 'static,
    {
        // Authentication, callback IDs and negotiated grants belong to one
        // stream. A reconnect must construct a fresh host and load explicitly.
        if self.connected.replace(true) {
            return Err(Error::Busy);
        }
        let pool = self.db.budget();
        rpc::start(input, output, self, pool, 30000)
    }
    fn initialize(&self, p: &Value) -> Answer {
        if self.ready.get() {
            return Err(Fault::CONFLICT);
        }
        if p["protocolVersion"].as_u64().is_none_or(|n| n > 65535) {
            return Err(Fault::PARAMS);
        }
        let client = &p["clientCapabilities"];
        if !client.is_null() && !client.is_object() {
            return Err(Fault::PARAMS);
        }
        let meta = &client["_meta"];
        let options = &self.config.services;
        let caps = Capabilities {
            read: options.client_read && client["fs"]["readTextFile"] == true,
            write: options.client_write
                && client["fs"]["readTextFile"] == true
                && client["fs"]["writeTextFile"] == true,
            terminal: !options.terminals.is_empty() && client["terminal"] == true,
            form: options.ask_user && client["elicitation"]["form"].is_object(),
            inspector: options.inspector && meta[INSPECTOR] == 1,
            side: options.side && meta[SIDE] == 1,
            children: options.agent_control && self.delegation_supported() && meta[CHILDREN] == 1,
        };
        let mut agent = json!({"loadSession":true,"sessionCapabilities":{"list":{},"options":{},"resume":{},"close":{},"title":{}},
            "promptCapabilities":{"embeddedContext":true,"image":self.vision_supported()},
            "auth":{"status":{}},"mcpCapabilities":{"http":self.http_servers()}});
        if options.fork {
            agent["sessionCapabilities"]["fork"] = json!({})
        }
        if options.delete {
            agent["sessionCapabilities"]["delete"] = json!({})
        }
        if options.system_prompt && self.config.default_profile().preset != Preset::Blank {
            agent["sessionCapabilities"]["systemPrompt"] = if options.override_prompt {
                json!({"mode":{"override":{}}})
            } else {
                json!({})
            }
        }
        for (key, enabled) in [
            (INSPECTOR, caps.inspector),
            (SIDE, caps.side),
            (CHILDREN, caps.children),
        ] {
            if enabled {
                agent["_meta"][key] = json!(1)
            }
        }
        let methods = if self.config.needs_auth() {
            agent["auth"]["logout"] = json!({});
            json!([{"id":"host","name":"Use the configured host credential store"}])
        } else {
            json!([])
        };
        self.caps.replace(caps);
        self.ready.set(true);
        Ok(
            json!({"protocolVersion":crate::PROTOCOL_VERSION,"agentInfo":{"name":"antigem","title":"AntiGem Agent","version":env!("CARGO_PKG_VERSION")},
            "agentCapabilities":agent,"authMethods":methods}),
        )
    }
    fn delegation_supported(&self) -> bool {
        #[cfg(feature = "delegation")]
        {
            self.config.agents.is_some()
        }
        #[cfg(not(feature = "delegation"))]
        {
            false
        }
    }
    fn http_servers(&self) -> bool {
        #[cfg(feature = "mcp")]
        {
            self.config
                .servers
                .iter()
                .any(|s| s.endpoint.is_http() && s.connect != antigem_mcp::Connect::Disabled)
        }
        #[cfg(not(feature = "mcp"))]
        {
            false
        }
    }
    fn vision_supported(&self) -> bool {
        #[cfg(feature = "media")]
        {
            self.config
                .images
                .as_ref()
                .is_some_and(|images| images.vision.is_some())
        }
        #[cfg(not(feature = "media"))]
        {
            false
        }
    }
    fn cancel(&self, id: Option<&SessionId>, except: Option<&Id>) {
        for (key, activity) in self.active.borrow().iter() {
            if Some(key) != except && id.is_none_or(|sid| activity.session.as_ref() == Some(sid)) {
                activity.stop.cancel()
            }
        }
    }
    fn revoke(&self, except: Option<&Id>) {
        self.cancel(None, except);
        if let Some(timer) = self.expiry.borrow_mut().take() {
            timer.abort();
        }
        self.login.borrow_mut().take();
        self.opened.borrow_mut().clear();
    }
    fn auth(&self) -> Answer<Rc<Authenticated>> {
        let login = self.login.borrow().clone().ok_or(Fault::AUTH)?;
        if !login.valid() {
            self.revoke(None);
            return Err(Fault::AUTH);
        }
        Ok(login)
    }
    fn state(&self) -> Value {
        let state = if !self.config.needs_auth() {
            "not_required"
        } else if self.login.borrow().as_ref().is_some_and(|a| a.valid()) {
            "authenticated"
        } else {
            "unauthenticated"
        };
        json!({"state":state,"accounts":[]})
    }
    fn check(&self, auth: &Authenticated) -> Result<()> {
        if !auth.valid()
            || self
                .login
                .borrow()
                .as_ref()
                .is_none_or(|a| a.generation != auth.generation)
        {
            return Err(Error::Authentication);
        }
        if Workspace::identity(&self.root)? != self.workspace {
            return Err(Error::WrongBinding);
        }
        Ok(())
    }
    fn busy(&self, id: &SessionId, except: Option<&Id>) -> bool {
        self.active.borrow().iter().any(|(k, a)| {
            Some(k) != except
                && a.session.as_ref() == Some(id)
                && !matches!(
                    a.method.as_str(),
                    "_antigem/context/preview"
                        | "_antigem/trace/read"
                        | "_antigem/side/ask"
                        | "_antigem/agents/list"
                        | "_antigem/agents/control"
                )
        })
    }
    async fn handle(
        self: Rc<Self>,
        peer: Peer,
        key: Id,
        method: &str,
        p: Value,
        stop: Stop,
    ) -> Answer {
        if !self.ready.get() {
            return Err(Fault::INVALID);
        }
        stop.check()?;
        match method {
            "auth/status" => return Ok(self.state()),
            "authenticate" => {
                if !self.config.needs_auth() || field(&p, "methodId")? != "host" {
                    return Err(Fault::PARAMS);
                }
                if self.auth().is_ok() {
                    return Ok(json!({}));
                }
                let generation = self.generation.get().checked_add(1).ok_or(Fault::LIMIT)?;
                let auth = Authenticated::provision(&self.config, &*self.credentials, generation)
                    .map_err(|_| Fault::AUTH)?;
                self.generation.set(generation);
                // Revoke idle sessions and their children too. A subsequent
                // login cannot inherit the previous expiry callback.
                let at = auth.expires.ok_or(Fault::AUTH)?;
                let weak = Rc::downgrade(&self);
                let editor = peer.clone();
                self.login.replace(Some(Rc::new(auth)));
                self.expiry
                    .replace(Some(tokio::task::spawn_local(async move {
                        tokio::time::sleep_until(at).await;
                        let Some(agent) = weak.upgrade() else { return };
                        if agent.generation.get() == generation {
                            agent.expiry.borrow_mut().take();
                            agent.revoke(None);
                            let _ = editor.notify("auth/status_update", agent.state()).await;
                        }
                    })));
                peer.notify("auth/status_update", self.state()).await?;
                return Ok(json!({}));
            }
            "logout" if self.config.needs_auth() => {
                self.revoke(Some(&key));
                peer.notify("auth/status_update", self.state()).await?;
                return Ok(json!({}));
            }
            _ => {}
        }
        if !method.starts_with("session/") && !method.starts_with("_antigem/") {
            return Err(Fault::METHOD);
        }
        let auth = self.auth()?;
        self.check(&auth)?;
        let response = match method {
            "session/prompt" => self.prompt(&peer, &p, &auth, &stop).await,
            "session/new"
            | "session/load"
            | "session/resume"
            | "session/list"
            | "session/options"
            | "session/set_config_option"
            | "session/set_mode"
            | "session/set_title"
            | "session/fork"
            | "session/delete"
            | "session/close" => self.session(&peer, &key, method, &p, &auth, &stop).await,
            _ if method.starts_with("_antigem/") => {
                self.extension(&peer, method, &p, &auth, &stop).await
            }
            _ => Err(Fault::METHOD),
        };
        if !auth.valid() {
            return Err(Fault::AUTH);
        }
        response
    }
}
impl Handler for Agent {
    fn request(
        self: Rc<Self>,
        peer: Peer,
        id: Id,
        method: String,
        params: Value,
        stop: Stop,
    ) -> LocalTask<Answer> {
        if method == "initialize" {
            let result = self.initialize(&params);
            return Box::pin(async move { result });
        }
        if !self.ready.get() {
            return Box::pin(async { Err(Fault::INVALID) });
        }
        let session = session_id(&params).ok();
        if let Some(s) = &session {
            let allowed = matches!(
                method.as_str(),
                "session/close" | "session/delete" | "session/options"
            ) || method.starts_with('_');
            if !allowed && self.busy(s, None) {
                return Box::pin(async { Err(Fault::BUSY) });
            }
            if self.active.borrow().values().any(|a| {
                a.session.as_ref() == Some(s)
                    && (matches!(method.as_str(), "session/close" | "session/delete")
                        && matches!(a.method.as_str(), "session/close" | "session/delete")
                        || a.method == method && method == "_antigem/side/ask")
            }) {
                return Box::pin(async { Err(Fault::BUSY) });
            }
        }
        self.active.borrow_mut().insert(
            id.clone(),
            Activity {
                method: method.clone(),
                session,
                stop: stop.clone(),
            },
        );
        Box::pin(async move {
            let result = self.handle(peer, id, &method, params, stop).await;
            if method == "session/prompt" && result == Err(Fault::CANCELLED) {
                Ok(json!({"stopReason":"cancelled"}))
            } else {
                result
            }
        })
    }
    fn notification(&self, _: &Peer, method: &str, p: Value) {
        if !self.ready.get() {
            return;
        }
        if let Ok(id) = session_id(&p) {
            if method == "_antigem/side/cancel" && self.caps.borrow().side {
                if let Ok(s) = self.opened(&id) {
                    s.side.borrow_mut().take();
                }
            }
            for task in self
                .active
                .borrow()
                .values()
                .filter(|a| a.session.as_ref() == Some(&id))
            {
                if method == "session/cancel" && task.method == "session/prompt"
                    || method == "_antigem/side/cancel"
                        && self.caps.borrow().side
                        && task.method == "_antigem/side/ask"
                {
                    task.stop.cancel()
                }
            }
        }
    }
    fn completed(&self, id: &Id) {
        self.active.borrow_mut().remove(id);
        self.changed.send_replace(());
        if let Some((peer, sid)) = self.after.borrow_mut().remove(id) {
            if self.opened.borrow().contains_key(&sid) {
                tokio::task::spawn_local(async move {
                    let _ = updates::emit(&peer, &sid, updates::commands()).await;
                });
            }
        }
    }
    fn disconnect(&self) {
        self.revoke(None)
    }
}
