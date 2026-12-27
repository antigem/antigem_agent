//! Revision-pinned JSON-RPC. Transports receive complete frames and a fence
//! they must recheck after connecting and before the first upload byte.
use super::*;
use std::{
    future::Future,
    pin::Pin,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};
use tokio::{sync::watch, time::timeout};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Era {
    Modern,
    Legacy,
}
impl Era {
    pub fn version(self) -> &'static str {
        match self {
            Self::Modern => MODERN,
            Self::Legacy => LEGACY,
        }
    }
}
#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq, Eq)]
pub struct Caps {
    pub tools: bool,
    pub prompts: bool,
    pub resources: bool,
    pub tools_changed: bool,
    pub prompts_changed: bool,
    pub resources_changed: bool,
}
impl Caps {
    fn read(v: &Value) -> Result<Self> {
        if !v.is_object() {
            return Err(Error::Protocol);
        }
        for name in ["tools", "prompts", "resources"] {
            if v.get(name).is_some_and(|v| !v.is_object())
                || v[name].get("listChanged").is_some_and(|v| !v.is_boolean())
            {
                return Err(Error::Protocol);
            }
        }
        Ok(Self {
            tools: v["tools"].is_object(),
            prompts: v["prompts"].is_object(),
            resources: v["resources"].is_object(),
            tools_changed: v["tools"]["listChanged"] == true,
            prompts_changed: v["prompts"]["listChanged"] == true,
            resources_changed: v["resources"]["listChanged"] == true,
        })
    }
    pub fn filter(self) -> Value {
        let mut filter = json!({});
        for (enabled, key) in [
            (self.tools_changed, "toolsListChanged"),
            (self.resources_changed, "resourcesListChanged"),
            (self.prompts_changed, "promptsListChanged"),
        ] {
            if enabled {
                filter[key] = json!(true)
            }
        }
        filter
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    epoch: u64,
    closed: bool,
}
#[derive(Clone, Debug)]
pub struct Signal(watch::Sender<Stamp>);
impl Default for Signal {
    fn default() -> Self {
        Self(
            watch::channel(Stamp {
                epoch: 1,
                closed: false,
            })
            .0,
        )
    }
}
impl Signal {
    pub fn epoch(&self) -> u64 {
        self.0.borrow().epoch
    }
    pub fn open(&self) -> bool {
        !self.0.borrow().closed
    }
    pub fn invalidate(&self) {
        self.0.send_modify(|s| {
            s.epoch = s.epoch.saturating_add(1);
            s.closed |= s.epoch == u64::MAX;
        })
    }
    pub fn close(&self) {
        self.0.send_modify(|s| s.closed = true)
    }
    pub fn check(&self, epoch: u64) -> Result<()> {
        let stamp = *self.0.borrow();
        if stamp.closed {
            return Err(Error::Unavailable);
        }
        if stamp.epoch != epoch {
            return Err(Error::RevisionConflict);
        }
        Ok(())
    }
    pub async fn changed(&self, epoch: u64) {
        let mut rx = self.0.subscribe();
        if self.check(epoch).is_ok() {
            let _ = rx.changed().await;
        }
    }
}
/// Transport-specific subscription filters. A mismatched or malformed event
/// cannot silently refresh or keep a stale tool callable.
pub struct Listener {
    pub signal: Signal,
    pub era: Era,
    pub id: u64,
    caps: Caps,
    acked: bool,
}
impl Listener {
    pub fn acknowledged(&self) -> bool {
        self.acked
    }
    pub fn receive(&mut self, notice: &Value) -> Result<()> {
        if notice["jsonrpc"] != "2.0" || notice.get("id").is_some() || !notice["method"].is_string()
        {
            return Err(Error::Protocol);
        }
        let method = notice["method"].as_str().ok_or(Error::Protocol)?;
        if matches!(method, "notifications/progress" | "notifications/message") {
            return Ok(());
        }
        if self.era == Era::Modern {
            if notice["params"]["_meta"][SUBSCRIPTION_KEY] != self.id {
                return Err(Error::WrongBinding);
            }
            if !self.acked {
                if method != "notifications/subscriptions/acknowledged"
                    || notice["params"]["notifications"] != self.caps.filter()
                {
                    return Err(Error::Protocol);
                }
                self.acked = true;
                return Ok(());
            }
        }
        match method {
            "notifications/tools/list_changed" if self.caps.tools_changed => {}
            "notifications/prompts/list_changed" if self.caps.prompts_changed => {}
            "notifications/resources/list_changed" if self.caps.resources_changed => {}
            _ => return Err(Error::Unsupported),
        }
        self.signal.invalidate();
        Ok(())
    }
}
pub type Pending<'a, T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 'a>>;
pub trait Peer: Send + Sync {
    fn verify(&self, _: &Server, _: &Session, _: &mut Privacy) -> Result<()> {
        Ok(())
    }
    fn attach(&self, _: Signal) {}
    fn request(&self, packet: Packet) -> Pending<'_, Reply>;
    fn listen(&self, packet: Packet, listener: Listener) -> Pending<'_, ()>;
    fn cancel(&self, era: Era, id: u64);
    fn shutdown(&self);
}
pub struct Packet {
    pub id: Option<u64>,
    pub method: String,
    pub era: Era,
    pub body: Vec<u8>,
    pub headers: BTreeMap<String, String>,
    pub response_limit: usize,
    pub timeout: Duration,
    expires: Option<tokio::time::Instant>,
    signal: Signal,
    epoch: u64,
    sent: Arc<AtomicBool>,
}
impl Packet {
    pub fn before_send(&self) -> Result<()> {
        self.signal.check(self.epoch)?;
        if self
            .expires
            .is_some_and(|e| tokio::time::Instant::now() >= e)
        {
            return Err(Error::Expired);
        }
        if self.sent.swap(true, Ordering::AcqRel) {
            return Err(Error::RequestConflict);
        }
        Ok(())
    }
}
pub struct Reply {
    pub status: u16,
    pub data: Vec<u8>,
}
impl Reply {
    pub fn ok(value: Value) -> Result<Self> {
        Ok(Self {
            status: 200,
            data: encode(&value)?,
        })
    }
    fn parse(&self, id: u64) -> Result<Value> {
        let body = antigem_providers::json::parse(&self.data)?;
        if body["jsonrpc"] != "2.0"
            || body["id"] != id
            || body.get("method").is_some()
            || (body.get("result").is_some() == body.get("error").is_some())
        {
            return Err(Error::Protocol);
        }
        Ok(body)
    }
}
pub fn metadata() -> Value {
    json!({(VERSION_KEY):MODERN,(INFO_KEY):{"name":"antigem-agent","version":env!("CARGO_PKG_VERSION")},(CAPABILITIES_KEY):{}})
}
#[derive(Clone, Debug)]
pub struct Session {
    pub actor: ActorId,
    pub binding: Binding,
    pub auth_generation: u64,
}
impl Session {
    pub fn check(&self, other: &Self) -> Result<()> {
        if self.actor != other.actor
            || self.binding != other.binding
            || self.auth_generation != other.auth_generation
        {
            return Err(Error::WrongBinding);
        }
        Ok(())
    }
}
pub struct Link {
    pub(crate) session: Session,
    pub(crate) server: Arc<Server>,
    pub(crate) signal: Signal,
    pub(crate) era: Era,
    pub(crate) caps: Caps,
    peer: Arc<dyn Peer>,
    next: AtomicU64,
    pub(crate) privacy: Privacy,
}
impl Drop for Link {
    fn drop(&mut self) {
        self.close()
    }
}
impl Link {
    pub fn close(&self) {
        self.signal.close();
        self.peer.shutdown()
    }
    pub fn era(&self) -> Era {
        self.era
    }
    pub fn caps(&self) -> Caps {
        self.caps
    }
    pub fn signal(&self) -> Signal {
        self.signal.clone()
    }
    fn packet(
        &self,
        method: &str,
        mut params: Value,
        headers: BTreeMap<String, String>,
        epoch: u64,
    ) -> Result<Packet> {
        let id = if method.starts_with("notifications/") {
            None
        } else {
            Some(
                self.next
                    .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                        (n < 9_007_199_254_740_991).then(|| n + 1)
                    })
                    .map_err(|_| Error::Budget)?,
            )
        };
        let mut headers = headers;
        if self.era == Era::Modern {
            if !params.is_object() {
                return Err(Error::InvalidMessage);
            }
            params["_meta"] = metadata();
            if self.server.endpoint.is_http() {
                headers.insert("mcp-method".into(), method.into());
                if matches!(method, "tools/call" | "resources/read" | "prompts/get") {
                    let name = params[if method == "resources/read" {
                        "uri"
                    } else {
                        "name"
                    }]
                    .as_str()
                    .ok_or(Error::InvalidMessage)?;
                    headers.insert("mcp-name".into(), crate::schema::header_value(name)?);
                }
            }
        }
        if self.server.endpoint.is_http() && method != "initialize" {
            headers.insert("mcp-protocol-version".into(), self.era.version().into());
        }
        let mut rpc = json!({"jsonrpc":"2.0","method":method,"params":params});
        if let Some(id) = id {
            rpc["id"] = json!(id)
        }
        self.privacy.validate_json(&rpc)?;
        Ok(Packet {
            id,
            method: method.into(),
            era: self.era,
            body: encode(&rpc)?,
            headers,
            response_limit: self.server.limits.response_bytes,
            timeout: Duration::from_millis(self.server.limits.timeout_ms),
            expires: None,
            signal: self.signal.clone(),
            epoch,
            sent: Arc::new(AtomicBool::new(false)),
        })
    }
    async fn transmit(&self, mut packet: Packet, invoke: bool) -> Result<Reply> {
        let epoch = packet.epoch;
        self.signal.check(epoch)?;
        let sent = packet.sent.clone();
        let id = packet.id;
        let limit = packet.response_limit;
        if packet.method == "server/discover"
            && !self.server.endpoint.is_http()
            && self.server.protocol == Protocol::Auto
        {
            packet.timeout = packet.timeout.min(Duration::from_millis(1800));
        }
        let timer = packet.timeout;
        struct Cancel<'a> {
            link: &'a Link,
            id: Option<u64>,
            sent: Arc<AtomicBool>,
        }
        impl Drop for Cancel<'_> {
            fn drop(&mut self) {
                if self.sent.load(Ordering::Acquire) && self.link.signal.open() {
                    if let Some(id) = self.id {
                        self.link.peer.cancel(self.link.era, id)
                    }
                }
            }
        }
        let mut guard = Cancel {
            link: self,
            id,
            sent: sent.clone(),
        };
        let reply = tokio::select! {
            biased;
            _=self.signal.changed(epoch)=>Err(Error::RevisionConflict),
            res=timeout(timer,self.peer.request(packet))=>res.unwrap_or(Err(Error::Timeout)),
        };
        if !matches!(
            reply,
            Err(Error::Timeout | Error::Cancelled | Error::RevisionConflict)
        ) {
            guard.id = None
        }
        if matches!(reply, Err(Error::Authentication)) {
            self.signal.close();
            return reply;
        }
        if matches!(reply, Err(Error::RateLimited)) {
            return reply;
        }
        if reply.is_err() && sent.load(Ordering::Acquire) && invoke {
            return Err(Error::DeliveryUnknown);
        }
        let reply = reply?;
        if reply.data.len() > limit {
            return Err(if invoke {
                Error::DeliveryUnknown
            } else {
                Error::TooLarge
            });
        }
        if matches!(reply.status, 401 | 403) {
            self.signal.close();
            return Err(Error::Authentication);
        }
        if (300..400).contains(&reply.status) {
            return Err(Error::Denied);
        }
        if reply.status == 429 {
            return Err(Error::RateLimited);
        }
        if reply.status >= 500 {
            return Err(if invoke {
                Error::DeliveryUnknown
            } else {
                Error::Unavailable
            });
        }
        if !sent.load(Ordering::Acquire) {
            return Err(Error::Protocol);
        }
        Ok(reply)
    }
    pub(crate) async fn rpc(
        &self,
        method: &str,
        params: Value,
        headers: BTreeMap<String, String>,
        epoch: u64,
        expires: Option<tokio::time::Instant>,
    ) -> Result<Value> {
        let invoke = expires.is_some();
        let mut packet = self.packet(method, params, headers, epoch)?;
        packet.expires = expires;
        let id = packet.id.ok_or(Error::InvalidId)?;
        let reply = self.transmit(packet, invoke).await?;
        let body = reply
            .parse(id)
            .map_err(|e| if invoke { Error::DeliveryUnknown } else { e })?;
        if reply.status == 404 && self.era == Era::Legacy {
            self.signal.close();
            return Err(Error::Unavailable);
        }
        if let Some(error) = body.get("error") {
            return Err(match error["code"].as_i64() {
                Some(-32020) => {
                    self.signal.invalidate();
                    Error::RevisionConflict
                }
                Some(-32021 | -32601) => Error::Unsupported,
                Some(-32022) => Error::IncompatibleVersion,
                Some(-32602) => Error::InvalidMessage,
                _ if invoke => Error::DeliveryUnknown,
                _ => Error::Protocol,
            });
        }
        if reply.status != 200 {
            return Err(if invoke {
                Error::DeliveryUnknown
            } else {
                Error::Protocol
            });
        }
        let mut result = body;
        let result = result["result"].take();
        if !result.is_object() || self.era == Era::Modern && result["resultType"] != "complete" {
            return Err(if result.get("inputRequests").is_some() {
                Error::Denied
            } else if invoke {
                Error::DeliveryUnknown
            } else {
                Error::Protocol
            });
        }
        self.privacy
            .validate_json(&result)
            .map_err(|e| if invoke { Error::DeliveryUnknown } else { e })?;
        Ok(result)
    }
    async fn probe(&self) -> Result<Option<Caps>> {
        let probe = self.packet(
            "server/discover",
            json!({}),
            BTreeMap::new(),
            self.signal.epoch(),
        )?;
        let id = probe.id.ok_or(Error::Protocol)?;
        let http = self.server.endpoint.is_http();
        let reply = match self.transmit(probe, false).await {
            Err(Error::Timeout) if !http && self.server.protocol == Protocol::Auto => {
                return Ok(None);
            }
            other => other?,
        };
        let parsed = reply.parse(id);
        if let Ok(body) = &parsed {
            if let Some(error) = body.get("error") {
                return match error["code"].as_i64() {
                    Some(-32022) => Err(Error::IncompatibleVersion),
                    Some(-32021 | -32020) => Err(Error::Unsupported),
                    Some(_) if !http || reply.status == 400 => Ok(None),
                    _ => Err(Error::Protocol),
                };
            }
        }
        if http && reply.status == 400 && parsed.is_err() {
            if antigem_providers::json::parse(&reply.data)
                .is_ok_and(|v| matches!(v["error"]["code"].as_i64(), Some(-32022..=-32020)))
            {
                return Err(Error::IncompatibleVersion);
            }
            return Ok(None);
        }
        if reply.status != 200 {
            return Err(Error::Protocol);
        }
        let body = parsed?;
        let result = &body["result"];
        if result["resultType"] != "complete"
            || !result["supportedVersions"]
                .as_array()
                .is_some_and(|versions| versions.iter().any(|v| v == MODERN))
        {
            return Err(Error::IncompatibleVersion);
        }
        Caps::read(&result["capabilities"]).map(Some)
    }
    pub async fn open(
        server: Arc<Server>,
        session: Session,
        peer: Arc<dyn Peer>,
        privacy: Privacy,
    ) -> Result<Self> {
        server.validate(&privacy)?;
        if server.connect == Connect::Disabled || session.auth_generation == 0 {
            return Err(Error::Denied);
        }
        let mut privacy = privacy;
        peer.verify(&server, &session, &mut privacy)?;
        let mut link = Self {
            session,
            server,
            signal: Signal::default(),
            era: Era::Modern,
            caps: Caps::default(),
            peer,
            next: AtomicU64::new(1),
            privacy,
        };
        link.peer.attach(link.signal());
        let caps = if link.server.protocol == Protocol::Legacy {
            None
        } else {
            link.probe().await?
        };
        if let Some(caps) = caps {
            link.caps = caps
        } else {
            if link.server.protocol == Protocol::Modern {
                return Err(Error::IncompatibleVersion);
            }
            link.era = Era::Legacy;
            let result=link.rpc("initialize",json!({"protocolVersion":LEGACY,"capabilities":{},"clientInfo":{"name":"antigem-agent","version":env!("CARGO_PKG_VERSION")}}),BTreeMap::new(),link.signal.epoch(),None).await?;
            if result["protocolVersion"] != LEGACY
                || !result["serverInfo"]["name"].is_string()
                || !result["serverInfo"]["version"].is_string()
            {
                return Err(Error::IncompatibleVersion);
            }
            link.caps = Caps::read(&result["capabilities"])?;
            let notification = link.packet(
                "notifications/initialized",
                json!({}),
                BTreeMap::new(),
                link.signal.epoch(),
            )?;
            let reply = link.transmit(notification, false).await?;
            if reply.status != 202 || !reply.data.is_empty() {
                return Err(Error::Protocol);
            }
        }
        if link.server.notifications && link.caps.filter() != json!({}) {
            let packet = link.packet(
                "subscriptions/listen",
                json!({"notifications":link.caps.filter()}),
                BTreeMap::new(),
                link.signal.epoch(),
            )?;
            let listener = Listener {
                signal: link.signal.clone(),
                era: link.era,
                id: packet.id.ok_or(Error::Protocol)?,
                caps: link.caps,
                acked: link.era == Era::Legacy,
            };
            timeout(packet.timeout, link.peer.listen(packet, listener))
                .await
                .map_err(|_| Error::Timeout)??;
        }
        Ok(link)
    }
}
