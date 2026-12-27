use super::*;
use ::http::{HeaderMap, HeaderValue, Method, Request};
use http_body_util::{BodyExt, Full};
use hyper::{
    body::{Bytes, Incoming},
    client::conn::http1,
};
use hyper_util::rt::TokioIo;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::{sync::oneshot, task::JoinHandle, time::timeout};

struct Driver(JoinHandle<()>);
impl Drop for Driver {
    fn drop(&mut self) {
        self.0.abort()
    }
}
struct Stream {
    status: u16,
    kind: String,
    body: Incoming,
    _driver: Driver,
}
struct Shared {
    url: String,
    private_network: bool,
    auth: Authority,
    session: Mutex<Option<Zeroizing<String>>>,
    closed: AtomicBool,
}
pub(super) struct Http {
    shared: Arc<Shared>,
    listen: Mutex<Option<Driver>>,
    expiry: Mutex<Option<Driver>>,
}
impl Http {
    pub(super) fn new(url: String, private_network: bool, auth: Authority) -> Self {
        Self {
            shared: Arc::new(Shared {
                url,
                private_network,
                auth,
                session: Mutex::new(None),
                closed: AtomicBool::new(false),
            }),
            listen: Mutex::new(None),
            expiry: Mutex::new(None),
        }
    }
}
pub(super) fn single<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>> {
    let mut values = headers.get_all(name).into_iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some() {
        return Err(Error::Protocol);
    }
    value.to_str().map(Some).map_err(|_| Error::Protocol)
}
impl Shared {
    fn expired(&self) -> bool {
        self.auth
            .credential
            .as_ref()
            .and_then(|c| c.expires)
            .is_some_and(|t| t <= tokio::time::Instant::now())
    }
    async fn open(
        &self,
        method: Method,
        packet: Option<&Packet>,
        last: Option<&str>,
        other: Vec<u8>,
    ) -> Result<Stream> {
        if self.expired() {
            return Err(Error::Expired);
        }
        self.auth.recheck()?;
        if self.closed.load(Ordering::Acquire) && method != Method::DELETE {
            return Err(Error::Unavailable);
        }
        let uri = antigem_providers::plan::destination(&self.url)?;
        let auth = uri.authority().ok_or(Error::InvalidMessage)?;
        let is_post = method == Method::POST;
        let legacy = packet.is_none_or(|p| p.era == Era::Legacy);
        let mut req = Request::builder()
            .method(method)
            .uri(uri.path_and_query().map_or("/", |v| v.as_str()))
            .header("host", auth.as_str())
            .header("connection", "close")
            .header(
                "accept",
                if is_post {
                    "application/json, text/event-stream"
                } else {
                    "text/event-stream"
                },
            );
        if is_post {
            req = req.header("content-type", "application/json")
        }
        if let Some(p) = packet.filter(|_| is_post) {
            for (k, v) in &p.headers {
                req = req.header(k, v)
            }
        } else {
            req = req.header("mcp-protocol-version", LEGACY)
        }
        if let Some(last) = last {
            req = req.header("last-event-id", last)
        }
        if legacy {
            let lock = self.session.lock().map_err(|_| Error::Unavailable)?;
            if let Some(id) = lock.as_ref() {
                let mut session = HeaderValue::from_str(id).map_err(|_| Error::Protocol)?;
                session.set_sensitive(true);
                req = req.header("mcp-session-id", session);
            }
        }
        if let Some(c) = &self.auth.credential {
            let mut header = HeaderValue::from_str(&format!("Bearer {}", c.value.as_str()))
                .map_err(|_| Error::Authentication)?;
            header.set_sensitive(true);
            req = req.header("authorization", header);
        }
        let body = if let Some(p) = packet.filter(|_| is_post) {
            p.body.clone()
        } else {
            other
        };
        let req = req
            .body(Full::new(Bytes::from(body)))
            .map_err(|_| Error::InvalidMessage)?;
        let socket = antigem_native::http::dial(&self.url, self.private_network).await?;
        let (mut tx, driver) = http1::Builder::new()
            .max_buf_size(65536)
            .handshake(TokioIo::new(socket))
            .await
            .map_err(|_| Error::Protocol)?;
        let driver = Driver(tokio::spawn(async move {
            let _ = driver.await;
        }));
        self.auth.recheck()?;
        if let Some(p) = packet {
            if self.closed.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            p.before_send()?;
        }
        if self.expired() {
            return Err(Error::Expired);
        }
        let reply = tx.send_request(req).await.map_err(|_| Error::Interrupted)?;
        let status = reply.status().as_u16();
        if (300..400).contains(&status) {
            return Err(Error::Denied);
        }
        if matches!(status, 401 | 403) {
            return Err(Error::Authentication);
        }
        if let Some(encoding) = single(reply.headers(), "content-encoding")? {
            if !encoding.eq_ignore_ascii_case("identity") {
                return Err(Error::Unsupported);
            }
        }
        if let Some(id) = single(reply.headers(), "mcp-session-id")? {
            if !legacy || !clean_id(id) {
                return Err(Error::Protocol);
            }
            let mut lock = self.session.lock().map_err(|_| Error::Unavailable)?;
            if packet.is_some_and(|p| p.method == "initialize") && status == 200 {
                *lock = Some(Zeroizing::new(id.into()))
            } else if lock.as_ref().is_none_or(|s| s.as_str() != id) {
                return Err(Error::WrongBinding);
            }
        }
        let kind = single(reply.headers(), "content-type")?
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        Ok(Stream {
            status,
            kind,
            body: reply.into_body(),
            _driver: driver,
        })
    }
    async fn exchange(&self, p: Packet) -> Result<Reply> {
        let mut stream = self.open(Method::POST, Some(&p), None, vec![]).await?;
        let status = stream.status;
        if p.era == Era::Legacy && status == 404 {
            self.auth.close();
            return Err(Error::Unavailable);
        }
        let sse = stream.kind == "text/event-stream";
        if status == 200 && !sse && stream.kind != "application/json" {
            return Err(Error::Protocol);
        }
        let mut left = p.response_limit;
        let mut bytes = vec![];
        let mut events = Events::new(left);
        while let Some(frame) = stream.body.frame().await {
            let data = frame
                .map_err(|_| Error::Interrupted)?
                .into_data()
                .map_err(|_| Error::Protocol)?;
            left = left.checked_sub(data.len()).ok_or(Error::TooLarge)?;
            if !sse {
                bytes.extend_from_slice(&data);
                continue;
            }
            for b in data {
                if let Some(event) = events.push(b)? {
                    let parsed = antigem_providers::json::parse(&event)?;
                    if parsed.get("id").is_some() {
                        if parsed.get("method").is_some() {
                            return Err(Error::Denied);
                        }
                        return Ok(Reply {
                            status,
                            data: event,
                        });
                    }
                    if parsed["jsonrpc"] != "2.0" {
                        return Err(Error::Protocol);
                    }
                    match parsed["method"].as_str() {
                        Some("notifications/progress" | "notifications/message") => {}
                        Some(
                            "notifications/tools/list_changed"
                            | "notifications/resources/list_changed"
                            | "notifications/prompts/list_changed",
                        ) if p.era == Era::Legacy => {
                            if let Some(signal) = self
                                .auth
                                .signal
                                .lock()
                                .map_err(|_| Error::Unavailable)?
                                .as_ref()
                            {
                                signal.invalidate()
                            }
                        }
                        _ => return Err(Error::Unsupported),
                    }
                }
            }
        }
        if sse {
            return Err(Error::Interrupted);
        }
        Ok(Reply {
            status,
            data: bytes,
        })
    }
    async fn follow(&self, p: Packet, mut l: Listener, ready: oneshot::Sender<()>) -> Result<()> {
        let mut ready = Some(ready);
        let mut last = None;
        for turn in 0..=1 {
            let modern = l.era == Era::Modern;
            let method = if modern { Method::POST } else { Method::GET };
            let mut stream = self
                .open(
                    method,
                    if turn == 0 { Some(&p) } else { None },
                    last.as_deref(),
                    vec![],
                )
                .await?;
            if stream.status != 200 || stream.kind != "text/event-stream" {
                return Err(Error::Protocol);
            }
            if !modern {
                if let Some(tx) = ready.take() {
                    let _ = tx.send(());
                }
            }
            let mut events = Events::new(p.response_limit.min(65536));
            while let Some(frame) = stream.body.frame().await {
                let Ok(frame) = frame else { break };
                let data = frame.into_data().map_err(|_| Error::Protocol)?;
                for b in data {
                    if let Some(data) = events.push(b)? {
                        let value = antigem_providers::json::parse(&data)?;
                        l.receive(&value)?;
                        if l.acknowledged() {
                            if let Some(tx) = ready.take() {
                                let _ = tx.send(());
                            }
                        }
                        if !modern {
                            last = events.last.clone()
                        }
                    }
                }
            }
            if modern || last.is_none() {
                break;
            }
            l.signal.invalidate();
        }
        Err(Error::Interrupted)
    }
}
impl Peer for Http {
    fn verify(&self, server: &Server, session: &Session, privacy: &mut Privacy) -> Result<()> {
        self.shared.auth.verify(server, session, privacy)
    }
    fn attach(&self, signal: Signal) {
        self.shared.auth.attach(signal.clone());
        if let Some(expiry) = self.shared.auth.credential.as_ref().and_then(|c| c.expires) {
            *self.expiry.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(Driver(tokio::spawn(async move {
                    tokio::time::sleep_until(expiry).await;
                    signal.close()
                })))
        }
    }
    fn request(&self, p: Packet) -> Pending<'_, Reply> {
        Box::pin(self.shared.exchange(p))
    }
    fn listen(&self, p: Packet, l: Listener) -> Pending<'_, ()> {
        Box::pin(async move {
            let (tx, rx) = oneshot::channel();
            let shared = self.shared.clone();
            let signal = l.signal.clone();
            let task = Driver(tokio::spawn(async move {
                let _ = shared.follow(p, l, tx).await;
                signal.close()
            }));
            rx.await.map_err(|_| Error::Unavailable)?;
            *self.listen.lock().map_err(|_| Error::Unavailable)? = Some(task);
            Ok(())
        })
    }
    fn cancel(&self, era: Era, id: u64) {
        if era == Era::Legacy && !self.shared.closed.load(Ordering::Acquire) {
            let shared = self.shared.clone();
            tokio::spawn(async move {
                let body=json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":id}}).to_string().into_bytes();
                let _ = timeout(
                    Duration::from_secs(2),
                    shared.open(Method::POST, None, None, body),
                )
                .await;
            });
        }
    }
    fn shutdown(&self) {
        if self.shared.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        self.expiry.lock().unwrap_or_else(|e| e.into_inner()).take();
        self.shared.auth.close();
        self.listen.lock().unwrap_or_else(|e| e.into_inner()).take();
        if self.shared.session.lock().is_ok_and(|s| s.is_some()) {
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                let shared = self.shared.clone();
                runtime.spawn(async move {
                    let _ = timeout(
                        Duration::from_secs(2),
                        shared.open(Method::DELETE, None, None, vec![]),
                    )
                    .await;
                });
            }
        }
    }
}
impl Drop for Http {
    fn drop(&mut self) {
        self.shutdown()
    }
}
/// Incremental SSE framing, including split CRLF, comments and multi-line data.
struct Events {
    line: Vec<u8>,
    data: Vec<u8>,
    cr: bool,
    last: Option<String>,
    limit: usize,
}
impl Events {
    fn new(limit: usize) -> Self {
        Self {
            line: vec![],
            data: vec![],
            cr: false,
            last: None,
            limit,
        }
    }
    fn push(&mut self, b: u8) -> Result<Option<Vec<u8>>> {
        if std::mem::take(&mut self.cr) && b == b'\n' {
            return Ok(None);
        }
        if b != b'\r' && b != b'\n' {
            if self.line.len() + self.data.len() >= self.limit {
                return Err(Error::TooLarge);
            }
            self.line.push(b);
            return Ok(None);
        }
        self.cr = b == b'\r';
        if self.line.is_empty() {
            if self.data.is_empty() {
                return Ok(None);
            }
            self.data.pop();
            return Ok(Some(std::mem::take(&mut self.data)));
        }
        let line = std::str::from_utf8(&self.line).map_err(|_| Error::Protocol)?;
        if let Some(text) = line.strip_prefix("data:") {
            self.data
                .extend_from_slice(text.strip_prefix(' ').unwrap_or(text).as_bytes());
            self.data.push(b'\n')
        } else if let Some(id) = line.strip_prefix("id:") {
            let id = id.strip_prefix(' ').unwrap_or(id);
            if !id.is_empty() && !clean_id(id) {
                return Err(Error::Protocol);
            }
            self.last = (!id.is_empty()).then(|| id.into())
        }
        self.line.clear();
        Ok(None)
    }
}
