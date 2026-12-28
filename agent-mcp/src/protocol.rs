use super::*;
use antigem_mcp::{CAPABILITIES_KEY, INFO_KEY, LEGACY, MODERN, VERSION_KEY};
use rpc::{Answer, Id};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    New,
    Initializing,
    Legacy,
    Modern,
}
struct Session {
    access: Access,
    phase: Cell<Phase>,
    active: RefCell<BTreeMap<Id, Stop>>,
}
impl Access {
    /// Supply a pre-authenticated stream. Do not place the credential in
    /// JSON-RPC parameters, headers, tool schemas or model context.
    pub fn serve<R, W>(self, input: R, output: W) -> Result<rpc::Connection>
    where
        R: tokio::io::AsyncRead + Unpin + 'static,
        W: tokio::io::AsyncWrite + Unpin + 'static,
    {
        let s = &self.server;
        let remaining = s.grant.expires_ms.saturating_sub(s.check()?);
        let revoked = s.revoked.clone();
        let pool = s.authority.database().budget();
        let session = Rc::new(Session {
            access: self,
            phase: Cell::new(Phase::New),
            active: Default::default(),
        });
        let connection = rpc::start(input, output, session, pool, 10000)?;
        let closed = connection.peer().disconnected();
        tokio::task::spawn_local(async move {
            tokio::select! {
                _=closed.stopped()=>return,
                _=revoked.stopped()=>{},
                _=tokio::time::sleep(Duration::from_millis(remaining))=>{}
            }
            closed.cancel()
        });
        Ok(connection)
    }
}
fn complete(mut body: Value, phase: Phase) -> Value {
    if phase == Phase::Modern {
        body["resultType"] = "complete".into()
    }
    body
}
fn metadata(p: &Value) -> Answer<()> {
    let meta = &p["_meta"];
    if meta[VERSION_KEY] != MODERN {
        return Err(Fault {
            code: -32022,
            message: "Unsupported MCP protocol version",
        });
    }
    if !meta[CAPABILITIES_KEY].is_object()
        || !meta[INFO_KEY]["name"].is_string()
        || !meta[INFO_KEY]["version"].is_string()
    {
        return Err(Fault::PARAMS);
    }
    Ok(())
}
impl Session {
    fn negotiate(&self, method: &str, p: &Value) -> Answer<Option<Value>> {
        self.access.server.check()?;
        let info = json!({"name":"antigem-agent-mcp","version":env!("CARGO_PKG_VERSION")});
        match method {
            "server/discover" if matches!(self.phase.get(), Phase::New | Phase::Modern) => {
                metadata(p)?;
                self.phase.set(Phase::Modern);
                Ok(Some(
                    json!({"resultType":"complete","supportedVersions":[MODERN],"serverInfo":info,"capabilities":{"tools":{}}}),
                ))
            }
            "initialize" if self.phase.get() == Phase::New => {
                if p["protocolVersion"] != LEGACY
                    || !p["capabilities"].is_object()
                    || !p["clientInfo"]["name"].is_string()
                {
                    return Err(Fault::PARAMS);
                }
                self.phase.set(Phase::Initializing);
                Ok(Some(
                    json!({"protocolVersion":LEGACY,"serverInfo":info,"capabilities":{"tools":{}}}),
                ))
            }
            "initialize" | "server/discover" => Err(Fault::INVALID),
            _ => {
                match self.phase.get() {
                    Phase::Legacy if p["_meta"].get(VERSION_KEY).is_none() => {}
                    Phase::Modern => metadata(p)?,
                    _ => return Err(Fault::INVALID),
                }
                Ok(None)
            }
        }
    }
    async fn handle(&self, peer: &Peer, method: &str, p: Value) -> Answer {
        let _lease =
            self.access
                .server
                .authority
                .database()
                .budget()
                .reserve(Kind::Tool, None, 1048576)?;
        self.access.server.check()?;
        if bounded_json(&p, 131072).is_err() {
            return Err(Fault::LIMIT);
        }
        let value = match method {
            "ping" => json!({}),
            "tools/list" => {
                if p.get("cursor").is_some_and(|v| !v.is_null()) {
                    return Err(Fault::PARAMS);
                }
                self.access.schemas()?
            }
            "tools/call" => {
                let name = p["name"].as_str().ok_or(Fault::PARAMS)?;
                if p.as_object().is_none_or(|m| {
                    m.keys()
                        .any(|k| !matches!(k.as_str(), "name" | "arguments" | "_meta"))
                }) {
                    return Err(Fault::PARAMS);
                }
                if !self.access.server.grant.methods.contains(name) {
                    return Err(Fault::METHOD);
                }
                let progress = p["_meta"]
                    .get("progressToken")
                    .filter(|_| name == "agent_wait");
                if let Some(token) = progress {
                    if !(token.is_i64()
                        || token.as_str().is_some_and(|s| {
                            !s.is_empty() && s.len() <= 128 && !s.contains("agm1-")
                        }))
                    {
                        return Err(Fault::PARAMS);
                    }
                    self.access.server.guard.validate_json(token)?;
                    peer.notify(
                        "notifications/progress",
                        json!({"progressToken":token,"progress":0,"total":1}),
                    )
                    .await?;
                }
                let empty = json!({});
                let data = self
                    .access
                    .call(name, p.get("arguments").unwrap_or(&empty))
                    .await;
                if let Some(token) = progress {
                    self.access.server.check()?;
                    peer.notify(
                        "notifications/progress",
                        json!({"progressToken":token,"progress":1,"total":1}),
                    )
                    .await?;
                }
                data
            }
            _ => return Err(Fault::METHOD),
        };
        self.access.server.check()?;
        Ok(complete(value, self.phase.get()))
    }
}
impl Handler for Session {
    fn request(
        self: Rc<Self>,
        peer: Peer,
        id: Id,
        method: String,
        params: Value,
        stop: Stop,
    ) -> LocalTask<Answer> {
        match self.negotiate(&method, &params) {
            Ok(Some(value)) => return Box::pin(async move { Ok(value) }),
            Err(fault) => return Box::pin(async move { Err(fault) }),
            Ok(None) => {}
        }
        self.active.borrow_mut().insert(id, stop.clone());
        Box::pin(async move {
            tokio::select! {
                biased;
                _=stop.stopped()=>Err(Fault::CANCELLED),
                _=self.access.server.revoked.stopped()=>Err(Fault::DENIED),
                answer=self.handle(&peer,&method,params)=>answer
            }
        })
    }
    fn notification(&self, _: &Peer, method: &str, p: Value) {
        match method {
            "notifications/initialized" if self.phase.get() == Phase::Initializing => {
                self.phase.set(Phase::Legacy)
            }
            "notifications/cancelled" => {
                if let Ok(id) = serde_json::from_value::<Id>(p["requestId"].clone()) {
                    if let Some(stop) = self.active.borrow().get(&id) {
                        stop.cancel()
                    }
                }
            }
            _ => {}
        }
    }
    fn completed(&self, id: &Id) {
        self.active.borrow_mut().remove(id);
    }
    fn disconnect(&self) {
        self.access.close()
    }
}
