//! An ACP declaration can select only an exact server already provisioned
//! by the host. It cannot supply a credential, privilege or executable digest.
use super::*;
use super::{
    services::{Checked, Work},
    turn::Turn,
};
use antigem_mcp::{
    Connect, Effect, Endpoint, Exposure, Handle,
    catalog::{Hub, Intent, Monitor, Surface},
    protocol::Session as Authority,
    transport::Review,
};

pub(super) struct Mounted {
    hub: Hub,
    actor: Authority,
    loaded: BTreeSet<Handle>,
    surface: Surface,
    monitors: Vec<Monitor>,
}
impl Drop for Mounted {
    fn drop(&mut self) {
        self.hub.shutdown()
    }
}
impl Agent {
    pub(super) fn match_servers(&self, requests: &[Value]) -> Answer<BTreeSet<RequestId>> {
        if requests.len() > 16 {
            return Err(Fault::LIMIT);
        }
        let mut selected = BTreeSet::new();
        for request in requests {
            let name = RequestId::new(field(request, "name")?)?;
            let server = self
                .config
                .servers
                .iter()
                .find(|s| s.id == name && s.connect != Connect::Disabled)
                .ok_or(Fault::DENIED)?;
            let (allowed, keys): (bool, &[&str]) = match &server.endpoint {
                Endpoint::Stdio {
                    executable,
                    arguments,
                    environment,
                    ..
                } => {
                    let mut env = BTreeMap::new();
                    for item in request["env"].as_array().ok_or(Fault::PARAMS)? {
                        let name = field(item, "name")?.to_owned();
                        let value = item["value"].as_str().ok_or(Fault::PARAMS)?.to_owned();
                        if env.insert(name, value).is_some() {
                            return Err(Fault::PARAMS);
                        }
                    }
                    (
                        request["command"] == *executable
                            && request["args"] == json!(arguments)
                            && env == *environment,
                        &["name", "command", "args", "env", "_meta"],
                    )
                }
                Endpoint::Http {
                    url, oauth: None, ..
                } => (
                    request["type"] == "http"
                        && request["url"] == *url
                        && request["headers"] == json!([]),
                    &["name", "type", "url", "headers", "_meta"],
                ),
                _ => return Err(Fault::DENIED),
            };
            if !allowed
                || !request
                    .as_object()
                    .is_some_and(|o| o.keys().all(|k| keys.contains(&k.as_str())))
                || !selected.insert(name)
            {
                return Err(Fault::DENIED);
            }
        }
        Ok(selected)
    }
}
impl Mounted {
    async fn connect(&mut self, id: &RequestId, turn: &Turn<'_>) -> Answer<()> {
        turn.check()?;
        let server = self.hub.server(id)?;
        let review = Review::new(server.clone(), self.actor.clone(), &turn.auth.privacy)?;
        updates::authorize(
            turn.peer,
            turn.open.id(),
            "Connect an MCP server",
            review.preview(),
            turn.stop,
            turn.agent.config.approval_ms,
        )
        .await?;
        turn.check()?;
        let credential = if server.endpoint.requires_secret() {
            let key = CredentialId::new(format!("mcp-{}", id.as_str()))?;
            Some(review.bind(turn.auth.read(&key)?.to_string())?)
        } else {
            None
        };
        let stamp = review.stamp().to_owned();
        let peer = review.approve(&self.actor, &stamp, credential, &turn.peer.budget())?;
        tokio::select! {
            r=self.hub.connect(id,peer,self.actor.auth_generation)=>{r?;}
            _=turn.stop.stopped()=>return Err(Fault::CANCELLED)
        }
        self.monitors.push(self.hub.monitor(id)?);
        Ok(())
    }
    pub fn handles(&self, name: &str) -> bool {
        self.surface.handles(name)
    }
    pub fn project(
        &mut self,
        profile: &Profile,
        map: &mut BTreeMap<String, Value>,
    ) -> Result<Vec<String>> {
        for key in self.surface.schemas.keys() {
            map.remove(key);
        }
        self.surface = self
            .hub
            .surface(&self.actor, profile.route.dialect, &self.loaded)?;
        for (key, schema) in &self.surface.schemas {
            if map.insert(key.clone(), schema.clone()).is_some() {
                return Err(Error::RequestConflict);
            }
        }
        Ok(self.surface.deferred().cloned().collect())
    }
    pub fn check(&self) -> Result<()> {
        self.hub.recheck_surface(&self.surface)
    }
}
impl Turn<'_> {
    pub(super) async fn mount(&mut self) -> Answer<()> {
        if self.open.servers.is_empty() {
            return Ok(());
        }
        if self.mode != "coding" {
            return Err(Fault::DENIED);
        }
        let actor = Authority {
            actor: self.store().actor().clone(),
            binding: self.store().binding().clone(),
            auth_generation: self.auth.generation,
        };
        let hub = Hub::new(
            actor.clone(),
            self.auth.privacy.clone(),
            self.peer.budget(),
            RequestId::new(random_id("acp-mcp")?)?,
        )?;
        let mut mounted = Mounted {
            hub,
            actor,
            surface: Default::default(),
            loaded: Default::default(),
            monitors: vec![],
        };
        for id in &self.open.servers {
            let server = self
                .agent
                .config
                .servers
                .iter()
                .find(|s| &s.id == id)
                .ok_or(Fault::MISSING)?;
            if server.exposure == Exposure::Native && !self.profile.route.client_search {
                return Err(Fault::PARAMS);
            }
            mounted.hub.add(server.clone())?;
            if server.connect == Connect::Eager {
                mounted.connect(id, self).await?
            }
        }
        self.remote = Some(mounted);
        Ok(())
    }
    pub(super) fn remote_review(&mut self, call: &Call, now: Clock) -> Result<Checked> {
        let mounted = self.remote.as_ref().ok_or(Error::Unavailable)?;
        let mut review = self.ws.review_service_from(call, "editor:mcp", now)?;
        let intent = mounted
            .hub
            .review(&mounted.actor, &mounted.surface, review.call())?
            .constrain(Duration::from_millis(self.agent.config.approval_ms));
        self.ws
            .resolve_service(&mut review, &intent.resolved(), now)?;
        review.describe(intent.preview().into())?;
        Ok(Checked {
            review,
            work: Work::Remote(Box::new(intent)),
            content: vec![],
        })
    }
    pub(super) async fn run_remote(
        &mut self,
        intent: Intent,
        call: &Call,
    ) -> Result<(String, bool)> {
        let mut m = self.remote.take().ok_or(Error::Unavailable)?;
        let writes = intent.effect() != Effect::Read;
        let stamp = intent.authorization();
        let resolved = intent.resolved();
        let permit = intent.approve(&m.actor, call, &stamp)?;
        let mut result = tokio::select! {
            r=m.hub.invoke(permit)=>r?,
            _=self.stop.stopped()=>return Err(if writes{Error::DeliveryUnknown}else{Error::Cancelled}),
        };
        if call.name == "search_tools" {
            let query = call.arguments["query"].as_str().unwrap_or("");
            let id = result.value["lazy"]
                .as_array()
                .and_then(|items| {
                    items
                        .iter()
                        .find(|v| v[1].as_str().is_some_and(|s| s.eq_ignore_ascii_case(query)))
                })
                .and_then(|v| v[0].as_str())
                .map(RequestId::new)
                .transpose()?;
            if let Some(id) = id {
                m.connect(&id, self).await.map_err(Fault::engine)?;
                result.value = json!(m.hub.search(&m.actor, query, None)?);
            }
        }
        let text = result
            .text()
            .and_then(|s| {
                self.ws
                    .filter_service("editor:mcp", &resolved, &s, !result.error)
            })
            .map_err(|e| if writes { Error::DeliveryUnknown } else { e })?;
        if !result.loaded.is_empty() && text != result.text()? {
            return Err(Error::Denied);
        }
        m.loaded.extend(result.loaded);
        self.remote = Some(m);
        Ok((text, writes))
    }
}
