//! Trusted CLI configuration for a single invocation. Catalogs and credentials
//! are private to this actor and never copied to a provider tool definition.
use crate::{
    live::line,
    profile::{print_json, read},
};
use antigem_contract::*;
use antigem_engine::Tools;
use antigem_engine::{Call, Clock, budget::Budget};
use antigem_mcp::{
    catalog::{Hub, Intent, Monitor, Output, Surface},
    protocol::Session,
    transport::Review,
    *,
};
use antigem_native::workspace::{ServiceReview, Workspace};
use antigem_providers::{plan::Profile, privacy::Privacy};
use antigem_store::{SqlStore, random_id};
use serde::Deserialize;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::MetadataExt,
    path::Path,
    rc::Rc,
};
use zeroize::Zeroizing;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    servers: Vec<Server>,
}
struct Grant {
    fence: Option<antigem_store::packages::Fence>,
    signal: protocol::Signal,
    token: Option<Zeroizing<String>>,
    generation: Cell<u64>,
    monitor: RefCell<Option<Monitor>>,
}
struct Service {
    hub: Hub,
    session: Session,
    grants: RefCell<BTreeMap<ServerId, Rc<Grant>>>,
    privacy: Privacy,
}
impl Drop for Service {
    fn drop(&mut self) {
        self.hub.shutdown()
    }
}
#[derive(Clone)]
pub struct Connections {
    owner: Rc<Service>,
    loaded: Rc<RefCell<BTreeSet<Handle>>>,
}
#[cfg(any(feature = "workflow", feature = "agents"))]
impl Pending {
    pub fn read_only(&self) -> bool {
        self.intent.effect() == Effect::Read
    }
}
pub struct Pending {
    pub review: ServiceReview,
    intent: Intent,
}
fn load(path: &str, project: &Path) -> Result<Vec<Server>> {
    let input = Path::new(path);
    let canonical = input.canonicalize().map_err(|_| Error::Unavailable)?;
    if canonical.starts_with(project)
        || input
            .symlink_metadata()
            .map_err(|_| Error::Storage)?
            .is_symlink()
    {
        return Err(Error::Denied);
    }
    let file = fs::File::open(canonical).map_err(|_| Error::Unavailable)?;
    let meta = file.metadata().map_err(|_| Error::Storage)?;
    if !meta.is_file()
        || meta.mode() & 0o077 != 0
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.nlink() != 1
    {
        return Err(Error::Denied);
    }
    let list = decode::<File>(&read(file)?)?.servers;
    if list.is_empty() || list.len() > 32 {
        return Err(Error::InvalidMessage);
    }
    Ok(list)
}
pub fn name(name: &str) -> bool {
    name.starts_with("mcp_")
        || matches!(
            name,
            "call_tool" | "describe_tools" | "search_tools" | catalog::NATIVE_SEARCH
        )
}
impl Connections {
    pub async fn open(
        path: Option<&str>,
        imported: Vec<(Server, antigem_store::packages::Fence)>,
        project: &Path,
        profile: &Profile,
        actor: &ActorId,
        binding: &Binding,
        privacy: &mut Privacy,
    ) -> Result<Self> {
        if profile.preset != antigem_providers::plan::Preset::Coding {
            return Err(Error::Denied);
        }
        let session = Session {
            actor: actor.clone(),
            binding: binding.clone(),
            auth_generation: 1,
        };
        let hub = Hub::new(
            session.clone(),
            privacy.clone(),
            Budget::process(),
            RequestId::new(random_id("mcp")?)?,
        )?;
        let mut servers = imported
            .into_iter()
            .map(|(server, fence)| (server, Some(fence)))
            .collect::<Vec<_>>();
        if let Some(path) = path {
            servers.extend(
                load(path, project)?
                    .into_iter()
                    .map(|server| (server, None)),
            )
        }
        if servers.len() > 32 {
            return Err(Error::Budget);
        }
        let mut grants = BTreeMap::new();
        let mut eager = vec![];
        for (server, fence) in servers {
            let id = server.id.clone();
            let mode = server.connect;
            let requires = server.endpoint.requires_secret()
                && !matches!(server.endpoint, Endpoint::Http { oauth: Some(_), .. });
            if mode != Connect::Disabled
                && server.exposure == Exposure::Native
                && !profile.route.client_search
            {
                return Err(Error::Unsupported);
            }
            hub.add(server)?;
            if mode == Connect::Disabled {
                continue;
            }
            let review = Review::new(hub.server(&id)?, session.clone(), privacy)?;
            eprintln!("Review MCP connection and grants\n{}", review.preview());
            let prompt = if mode == Connect::Lazy {
                "Type trust to allow first-use discovery or skip."
            } else {
                "Type trust to connect now or skip."
            };
            if line(prompt)? != "trust" {
                hub.disable(&id)?;
                continue;
            }
            let token = if requires {
                eprintln!("Separate credential for {} (input hidden)", id.as_str());
                let value = Zeroizing::new(
                    console::Term::stderr()
                        .read_secure_line()
                        .map_err(|_| Error::Authentication)?,
                );
                let _ = review.bind(value.to_string())?;
                privacy.register(value.to_string())?;
                Some(value)
            } else {
                None
            };
            grants.insert(
                id.clone(),
                Rc::new(Grant {
                    fence,
                    signal: protocol::Signal::default(),
                    token,
                    generation: Cell::new(0),
                    monitor: RefCell::new(None),
                }),
            );
            if mode == Connect::Eager {
                eager.push(id)
            }
        }
        let connections = Self {
            owner: Rc::new(Service {
                hub,
                session,
                privacy: privacy.clone(),
                grants: RefCell::new(grants),
            }),
            loaded: Rc::default(),
        };
        for id in eager {
            if let Err(e) = connections.connect(&id).await {
                eprintln!("MCP {} unavailable {e}", id.as_str());
            }
        }
        eprintln!(
            "MCP controls /mcp, /mcp-connect ID, /mcp-refresh ID, /mcp-disconnect ID, /mcp-disable ID."
        );
        Ok(connections)
    }
    async fn connect(&self, id: &ServerId) -> Result<()> {
        let grant = self
            .owner
            .grants
            .borrow()
            .get(id)
            .cloned()
            .ok_or(Error::Denied)?;
        grant.signal.invalidate();
        let epoch = grant.signal.epoch();
        let generation = grant.generation.get().checked_add(1).ok_or(Error::Budget)?;
        grant.generation.set(generation);
        let session = Session {
            auth_generation: generation,
            ..self.owner.session.clone()
        };
        let review = Review::new(
            self.owner.hub.server(id)?,
            session.clone(),
            &self.owner.privacy,
        )?;
        let review = if let Some(fence) = grant.fence.clone() {
            review.guarded(std::sync::Arc::new(move || fence.check()))?
        } else {
            review
        };
        let stamp = review.stamp().to_owned();
        let token = if matches!(
            &self.owner.hub.server(id)?.endpoint,
            Endpoint::Http { oauth: Some(_), .. }
        ) {
            tokio::select! {
                biased;
                _=grant.signal.changed(epoch)=>return Err(Error::Cancelled),
                result=review.oauth(&stamp,|url|{eprintln!("Open this authorization URL on the current host. It expires in three minutes.\n{url}");Ok(())})=>Some(result?),
            }
        } else {
            grant
                .token
                .as_ref()
                .map(|s| review.bind(s.to_string()))
                .transpose()?
        };
        grant.signal.check(epoch)?;
        let peer = review.approve(&session, &stamp, token, &Budget::process())?;
        let diff = self.owner.hub.connect(id, peer, generation).await?;
        *grant.monitor.borrow_mut() = Some(self.owner.hub.monitor(id)?);
        eprintln!(
            "MCP {} ready, {} pages and {} visible additions. {} invalid entries excluded.",
            id.as_str(),
            diff.pages,
            diff.added,
            diff.rejected
        );
        Ok(())
    }
    pub fn control(&self, text: &str, store: Option<&SqlStore>) -> Result<bool> {
        let mut parts = text.split_whitespace();
        let Some(cmd) = parts.next() else {
            return Ok(false);
        };
        if cmd == "/mcp" {
            print_json(&self.owner.hub.status())?;
            return Ok(true);
        }
        if !cmd.starts_with("/mcp-") {
            return Ok(false);
        }
        let id = ServerId::new(parts.next().ok_or(Error::InvalidMessage)?)?;
        if parts.next().is_some() {
            return Err(Error::InvalidMessage);
        }
        match cmd {
            "/mcp-disable" | "/mcp-forget" => {
                self.owner.hub.disable(&id)?;
                if let Some(grant) = self.owner.grants.borrow_mut().remove(&id) {
                    grant.signal.close()
                }
                eprintln!("MCP {} revoked", id.as_str());
                if cmd == "/mcp-forget" {
                    if let Some(store) = store {
                        store.revoke_history()?;
                    }
                    return Err(Error::Cancelled);
                }
            }
            "/mcp-disconnect" => {
                self.owner.hub.disconnect(&id)?;
                if let Some(grant) = self.owner.grants.borrow().get(&id) {
                    grant.signal.invalidate();
                    grant.monitor.borrow_mut().take();
                }
                eprintln!("MCP {} offline", id.as_str())
            }
            "/mcp-connect" | "/mcp-refresh" => {
                let connect = cmd == "/mcp-connect";
                let live = self.clone();
                tokio::task::spawn_local(async move {
                    let result = if connect {
                        live.connect(&id).await
                    } else {
                        live.owner
                            .hub
                            .refresh(&id)
                            .await
                            .map(|d| eprintln!("Refreshed {} pages", d.pages))
                    };
                    if let Err(e) = result {
                        eprintln!("MCP {} unavailable {e}", id.as_str())
                    }
                });
            }
            _ => return Err(Error::Unsupported),
        }
        Ok(true)
    }
    pub fn surface(&self, profile: &Profile) -> Result<Surface> {
        let set = self.loaded.borrow();
        let view = self
            .owner
            .hub
            .surface(&self.owner.session, profile.route.dialect, &set)?;
        if view.deferred().count() != set.len() {
            return Err(Error::RevisionConflict);
        }
        Ok(view)
    }
    pub fn check(&self, surface: &Surface) -> Result<()> {
        self.owner.hub.recheck_surface(surface)
    }
    pub fn review(
        &self,
        surface: &Surface,
        ws: &mut Workspace,
        call: &Call,
        now: Clock,
    ) -> Result<Pending> {
        let mut review = ws.review_service_from(call, "mcp", now)?;
        let intent = self
            .owner
            .hub
            .review(&self.owner.session, surface, review.call())?
            .constrain(std::time::Duration::from_millis(ws.approval_ms()));
        ws.resolve_service(&mut review, &intent.resolved(), now)?;
        review.describe(intent.preview().into())?;
        Ok(Pending { review, intent })
    }
    pub async fn execute(
        &self,
        pending: Pending,
        workspace: &mut Workspace,
        permit: &antigem_engine::Permit,
        now: Clock,
        store: Option<&SqlStore>,
    ) -> Result<(Status, String)> {
        let call = workspace.authorize_service(pending.review, permit, now)?;
        let stamp = pending.intent.authorization();
        let resolved = pending.intent.resolved();
        let uncertain = pending.intent.effect() != Effect::Read;
        let after_effect = |e| if uncertain { Error::DeliveryUnknown } else { e };
        let approved = pending.intent.approve(&self.owner.session, &call, &stamp)?;
        let mut result = self.owner.hub.invoke(approved).await?;
        if call.name == "search_tools" {
            // A non-empty exact label is a request for this already trusted
            // lazy service. A broad search never starts a process.
            let query = call.arguments["query"].as_str().unwrap_or_default();
            let lazy = result.value["lazy"]
                .as_array()
                .and_then(|rows| {
                    rows.iter().find(|pair| {
                        pair[1]
                            .as_str()
                            .is_some_and(|s| s.eq_ignore_ascii_case(query))
                    })
                })
                .and_then(|pair| pair[0].as_str())
                .map(ServerId::new)
                .transpose()?;
            if let Some(id) = lazy {
                self.connect(&id).await?;
                let found = self.owner.hub.search(&self.owner.session, query, None)?;
                result.value = serde_json::json!(found);
            }
        }
        let status = if result.error {
            Status::Failed
        } else {
            Status::Success
        };
        let text = present(&mut result, store).map_err(after_effect)?;
        let text = workspace
            .filter_service("mcp", &resolved, &text, !result.error)
            .map_err(after_effect)?;
        if text.len() > 32768 {
            return Err(after_effect(Error::TooLarge));
        }
        if !result.loaded.is_empty() {
            if text != result.text()? {
                return Err(Error::Denied);
            }
            self.loaded.borrow_mut().extend(result.loaded);
        }
        Ok((status, text))
    }
}
fn present(result: &mut Output, store: Option<&SqlStore>) -> Result<String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    if let Some(parts) = result
        .value
        .get_mut("content")
        .and_then(serde_json::Value::as_array_mut)
    {
        for part in parts {
            if part["type"] == "image" {
                let Some(state) = store else {
                    return Err(Error::Unsupported);
                };
                let bytes = STANDARD
                    .decode(part["data"].as_str().ok_or(Error::Protocol)?)
                    .map_err(|_| Error::Protocol)?;
                #[cfg(feature = "media")]
                {
                    let image = antigem_media::pixels::ingest(
                        state,
                        bytes.as_slice(),
                        Default::default(),
                        false,
                    )?;
                    *part = serde_json::json!({"type":"image","privateArtifact":image.artifact,"width":image.width,"height":image.height});
                }
                #[cfg(not(feature = "media"))]
                {
                    let _ = (state, bytes);
                    return Err(Error::Unsupported);
                }
            }
        }
    }
    result.text()
}

#[cfg(feature = "agents")]
pub(crate) struct ChildServers {
    items: BTreeMap<ServerId, (Server, Option<Zeroizing<String>>)>,
}
#[cfg(feature = "agents")]
impl ChildServers {
    pub fn configure(
        servers: Vec<Server>,
        config: &antigem_agents::Config,
        guard: &mut Privacy,
    ) -> Result<Self> {
        let mut items = BTreeMap::new();
        if servers.len() > 32 {
            return Err(Error::Budget);
        }
        for server in servers {
            server.validate(guard)?;
            let id = server.id.clone();
            if items.contains_key(&id) {
                return Err(Error::RequestConflict);
            }
            if server.connect == Connect::Disabled
                || server.exposure == Exposure::Hidden
                || !config
                    .roles
                    .values()
                    .any(|role| role.enabled() && role.servers.contains(&id))
            {
                continue;
            }
            if matches!(server.endpoint, Endpoint::Host { .. }) {
                return Err(Error::Unsupported);
            }
            let key = if server.endpoint.requires_secret()
                && !matches!(&server.endpoint, Endpoint::Http { oauth: Some(_), .. })
            {
                eprintln!(
                    "Provision child MCP {}. {}",
                    id.as_str(),
                    serde_json::json!(&server.endpoint)
                );
                if line("Type trust to supply an independent child service credential or skip.")?
                    != "trust"
                {
                    continue;
                }
                let data = Zeroizing::new(
                    console::Term::stderr()
                        .read_secure_line()
                        .map_err(|_| Error::Authentication)?,
                );
                guard.register(data.to_string())?;
                Some(data)
            } else {
                None
            };
            items.insert(id, (server, key));
        }
        Ok(Self { items })
    }
    pub fn support(&self, offered: &mut antigem_agents::Support) -> Result<()> {
        for (id, (server, _)) in &self.items {
            offered.server(id, server)?;
            if matches!(server.endpoint, Endpoint::Stdio { .. }) {
                offered.process_servers.insert(id.clone());
            }
            if server
                .grants
                .tools
                .values()
                .any(|g| g.effect != Effect::Read)
            {
                offered.writing_servers.insert(id.clone());
            }
        }
        Ok(())
    }
    pub async fn bind(
        &self,
        run: &antigem_agents::Run,
        role: &antigem_agents::Role,
        profile: &Profile,
        store: &SqlStore,
        privacy: &Privacy,
    ) -> Result<Connections> {
        let session = Session {
            actor: store.actor().clone(),
            binding: store.binding().clone(),
            auth_generation: 1,
        };
        let hub = Hub::new(
            session.clone(),
            privacy.clone(),
            store.db().budget(),
            RequestId::new(random_id("child-mcp")?)?,
        )?;
        let mut grants = BTreeMap::new();
        let mut eager = vec![];
        for id in &role.servers {
            let (server, secret) = self.items.get(id).ok_or(Error::Unavailable)?;
            if server.exposure == Exposure::Native && !profile.route.client_search {
                return Err(Error::Unsupported);
            }
            if matches!(server.endpoint, Endpoint::Stdio { .. })
                && (!role.allow_unmediated
                    || run.coordinator().config().limits.limit_micros.is_some())
            {
                return Err(Error::Denied);
            }
            hub.add(server.clone())?;
            let review = Review::new(hub.server(id)?, session.clone(), privacy)?;
            if !run
                .ask(
                    "mcp_connect",
                    review.preview().to_owned(),
                    run.now().saturating_add(60000),
                )
                .await?
            {
                return Err(Error::Denied);
            }
            if server.connect == Connect::Eager {
                eager.push(id.clone());
            }
            grants.insert(
                id.clone(),
                Rc::new(Grant {
                    fence: None,
                    signal: protocol::Signal::default(),
                    token: secret.clone(),
                    generation: Cell::new(0),
                    monitor: RefCell::new(None),
                }),
            );
        }
        let connections = Connections {
            owner: Rc::new(Service {
                hub,
                session,
                privacy: privacy.clone(),
                grants: RefCell::new(grants),
            }),
            loaded: Rc::default(),
        };
        for id in eager {
            run.assignment(run.now())?;
            tokio::select! {
                r=connections.connect(&id)=>r?,
                e=run.stopped()=>return Err(e),
            }
        }
        Ok(connections)
    }
}
