//! One HTTP/1 attempt per start. No redirects, implicit proxy, cookies,
//! decompression or SDK retries. A single idle connection is retained per client.
use antigem_contract::*;
use antigem_engine::budget::{Budget, Kind, MIB};
use antigem_engine::{Frame, Transport};
use antigem_providers::payload::Payload;
use antigem_providers::{
    editor::{Auth, Units, escape},
    plan::{Authorized, Plan, Scope, wire_destination as destination},
    privacy::Privacy,
    recovery::*,
    wire::{Continuation, decode::Decoder},
};
use http_body_util::BodyExt;
use hyper::{body::Bytes, client::conn::http1, header::HeaderValue};
use hyper_util::rt::TokioIo;
use std::future::Future;
use std::{
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
    time::{Duration, SystemTime},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
    sync::{mpsc, watch},
    task::JoinHandle,
    time::Instant,
};
use tokio_rustls::{
    TlsConnector,
    rustls::{ClientConfig, RootCertStore, pki_types::ServerName},
};
use zeroize::Zeroizing;

pub trait Vault: Send + Sync {
    fn sign(&self, _: &Plan, _: &mut Privacy) -> Result<Vec<(String, HeaderValue)>> {
        Err(Error::Unsupported)
    }
    fn inject(&self, scope: &Scope, version: u64, privacy: &mut Privacy) -> Result<HeaderValue>;
}
#[derive(Default)]
pub struct EphemeralVault {
    key: Option<(Scope, u64, Zeroizing<String>)>,
}
impl EphemeralVault {
    pub fn set(&mut self, scope: Scope, version: u64, key: String) -> Result<()> {
        let key = Zeroizing::new(key);
        if key.is_empty()
            || key.len() > 8192
            || !key.bytes().all(|b| {
                b.is_ascii_alphanumeric()
                    || b"-_.~+/=".contains(&b)
                    || (b == b':' && matches!(scope.auth, Auth::Aws { .. }))
            })
        {
            return Err(Error::Authentication);
        }
        self.key = Some((scope, version, key));
        Ok(())
    }
    pub fn revoke(&mut self) {
        self.key = None;
    }
}
impl Vault for EphemeralVault {
    fn sign(&self, plan: &Plan, privacy: &mut Privacy) -> Result<Vec<(String, HeaderValue)>> {
        let (bound, version, key) = self.key.as_ref().ok_or(Error::Authentication)?;
        if plan.scope() != Some(bound) || plan.version() != Some(*version) {
            return Err(Error::Authentication);
        }
        crate::aws::sign(plan, key, SystemTime::now(), privacy)
    }
    fn inject(&self, scope: &Scope, version: u64, privacy: &mut Privacy) -> Result<HeaderValue> {
        let (bound, current, key) = self.key.as_ref().ok_or(Error::Authentication)?;
        if bound != scope || *current != version {
            return Err(Error::Authentication);
        }
        privacy.register(key.to_string())?;
        let value = Zeroizing::new(match scope.auth {
            Auth::Bearer | Auth::OAuth => format!("Bearer {}", key.as_str()),
            Auth::Header { .. } | Auth::Query { .. } => key.to_string(),
            Auth::Aws { .. } => return Err(Error::Denied),
        });
        let mut header = HeaderValue::from_str(&value).map_err(|_| Error::Authentication)?;
        header.set_sensitive(true);
        Ok(header)
    }
}

pub struct ServiceBytes(Bytes, Arc<std::sync::atomic::AtomicBool>);
impl ServiceBytes {
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
    pub fn mark_progress(&self) {
        self.1.store(true, std::sync::atomic::Ordering::Release);
    }
}
impl std::fmt::Debug for ServiceBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("service bytes").field(&self.0.len()).finish()
    }
}
#[derive(Debug)]
pub enum Notice {
    ServiceBytes(ServiceBytes),
    Checkpoint(Box<AttemptSnapshot>),
    Started { attempt: AttemptId, number: u16 },
    Progress(Stage),
    Slow { stage: Stage, elapsed_ms: u64 },
    Timeout(Stage),
    Response { status: u16, hint: Hint },
    Frame(Frame),
    Retry { delay_ms: u64, ask: bool },
    Countdown { remaining_ms: u64 },
    Stopped { cause: Error, delivery: Delivery },
}
#[derive(Clone, Copy, Debug)]
pub enum Control {
    Cancel,
    Revoke,
    WaitLonger(u64),
    DisableRetries,
    ApproveRetry,
}
#[derive(Debug)]
pub struct Outcome {
    pub continuation: Continuation,
    pub usage: Option<Units>,
    pub cost_micros: Option<u64>,
    pub embedding: Option<Vec<f32>>,
    pub attempts: u16,
    pub delivery: Delivery,
    pub error: Option<Error>,
    pub elapsed_ms: u64,
}

/// The task driving the connection must not outlive a cancelled exchange.
struct Driver(JoinHandle<()>);
impl Drop for Driver {
    fn drop(&mut self) {
        self.0.abort()
    }
}
struct Connection {
    endpoint: String,
    scope: Option<Scope>,
    version: Option<u64>,
    private_network: bool,
    idle: Instant,
    sender: http1::SendRequest<Upload>,
    _driver: Driver,
    progress: watch::Receiver<usize>,
}
type Pool = Arc<Mutex<Option<Connection>>>;

/// Count bytes accepted by TCP/TLS, independent of body production in Hyper.
struct CountWrites<S> {
    inner: S,
    tx: watch::Sender<usize>,
}
impl<S: AsyncRead + Unpin> AsyncRead for CountWrites<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}
impl<S: AsyncWrite + Unpin> AsyncWrite for CountWrites<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.inner).poll_write(cx, buf);
        if let Poll::Ready(Ok(n)) = result {
            if n > 0 {
                self.tx.send_modify(|v| *v = v.saturating_add(n));
            }
        }
        result
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
async fn connect<S: AsyncRead + AsyncWrite + Send + Unpin + 'static>(
    io: S,
    p: &Plan,
) -> Result<Connection> {
    let (tx, progress) = watch::channel(0);
    let (sender, conn) = http1::Builder::new()
        .max_buf_size(65536)
        .handshake(TokioIo::new(CountWrites { inner: io, tx }))
        .await
        .map_err(|_| Error::Protocol)?;
    let driver = Driver(tokio::spawn(async move {
        let _ = conn.await;
    }));
    Ok(Connection {
        endpoint: p.endpoint().into(),
        scope: p.scope().cloned(),
        version: p.version(),
        private_network: p.route().private_network,
        idle: Instant::now(),
        sender,
        _driver: driver,
        progress,
    })
}
async fn acquire(p: &Plan, pool: &Pool) -> Result<Connection> {
    let previous = pool.lock().map_err(|_| Error::Unavailable)?.take();
    if let Some(mut conn) = previous {
        if conn.endpoint == p.endpoint()
            && conn.scope.as_ref() == p.scope()
            && conn.version == p.version()
            && conn.private_network == p.route().private_network
            && conn.idle.elapsed() < Duration::from_millis(p.manifest().keep_alive_ms)
            && conn.sender.ready().await.is_ok()
        {
            return Ok(conn);
        }
    }
    connect(dial(p.endpoint(), p.route().private_network).await?, p).await
}
pub trait Socket: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Socket for T {}
/// Exact address screening and TLS verification shared by independently
/// authorized transports. The caller owns endpoint approval and credentials.
pub async fn dial(endpoint: &str, private_network: bool) -> Result<Box<dyn Socket>> {
    let uri = destination(endpoint)?;
    let tls = uri.scheme_str() == Some("https");
    let host = uri
        .host()
        .ok_or(Error::InvalidMessage)?
        .trim_matches(['[', ']']);
    let port = uri.port_u16().unwrap_or(if tls { 443 } else { 80 });
    // Connect to the exact resolution checked here. Never re-resolve a
    // previously screened hostname inside the HTTP layer.
    let mut addresses = tokio::net::lookup_host((host, port))
        .await
        .map_err(|_| Error::InvalidMessage)?
        .take(32)
        .collect::<Vec<_>>();
    addresses.retain(|a| destination_allowed(host, a.ip(), private_network));
    if addresses.is_empty() {
        return Err(Error::Denied);
    }
    let tcp = TcpStream::connect(addresses.as_slice())
        .await
        .map_err(|e| match e.kind() {
            io::ErrorKind::TimedOut
            | io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::NetworkUnreachable
            | io::ErrorKind::HostUnreachable => Error::Unavailable,
            _ => Error::InvalidMessage,
        })?;
    if tls {
        let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let config = ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let name = ServerName::try_from(host.to_owned()).map_err(|_| Error::InvalidMessage)?;
        let socket = TlsConnector::from(Arc::new(config))
            .connect(name, tcp)
            .await
            .map_err(|_| Error::Denied)?;
        Ok(Box::new(socket))
    } else {
        Ok(Box::new(tcp))
    }
}

enum Wire {
    BeforeUpload(tokio::sync::oneshot::Sender<()>),
    Upload,
    Uploaded,
    Headers(u16, Hint, Option<RequestId>),
    Data(Bytes),
    End,
    Fault(Error),
}
pub struct Exchange {
    rx: mpsc::Receiver<Wire>,
    _driver: Driver,
    privacy: Privacy,
}
struct Dispatch<'a> {
    client: &'a Client,
    generation: u64,
}
impl Transport<Authorized> for Dispatch<'_> {
    type Stream = Exchange;
    fn start(&mut self, auth: &Authorized, _: &AttemptId) -> Result<Exchange> {
        let p = auth.plan();
        p.check(self.generation, self.client.now())?;
        let mut privacy = self.client.privacy.clone();
        let uri = destination(p.endpoint())?;
        let authority = uri.authority().ok_or(Error::InvalidMessage)?;
        let mut path = uri
            .path_and_query()
            .map_or("/", |pq| pq.as_str())
            .to_owned();
        let mut dispatched = vec![];
        if let Some(scope) = p.scope() {
            if matches!(scope.auth, Auth::Aws { .. }) {
                dispatched = self.client.vault.sign(p, &mut privacy)?;
            } else {
                let credential = self.client.vault.inject(
                    scope,
                    p.version().ok_or(Error::Authentication)?,
                    &mut privacy,
                )?;
                match &scope.auth {
                    Auth::Query { name } => {
                        path.push(if path.contains('?') { '&' } else { '?' });
                        path.push_str(name);
                        path.push('=');
                        path.push_str(&escape(
                            credential.to_str().map_err(|_| Error::Authentication)?,
                        ));
                    }
                    Auth::Header { name } => {
                        dispatched.push((name.to_ascii_lowercase(), credential))
                    }
                    _ => dispatched.push(("authorization".into(), credential)),
                }
            }
            privacy.require_clean(p.endpoint())?;
            privacy.check_payload(p.payload())?;
        }
        let mut builder = http::Request::post(path.as_str())
            .header("host", authority.as_str())
            .header("content-length", p.payload().len());
        let mut size = format!("POST {path} HTTP/1.1\r\n").len() + 2 + p.payload().len();
        for (k, v) in p.headers() {
            if !dispatched
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(k))
            {
                privacy.require_clean(v)?;
                builder = builder.header(k, v);
            }
        }
        for (name, header) in dispatched {
            builder = builder.header(name, header);
        }
        let req = builder
            .body(Upload {
                payload: p.payload().clone(),
                offset: 0,
                reading: None,
            })
            .map_err(|_| Error::InvalidMessage)?;
        for (k, v) in req.headers() {
            size += k.as_str().len() + v.len() + 4;
        }
        let (tx, rx) = mpsc::channel(4);
        let pool = self.client.pool.clone();
        let plan = p.clone();
        let origin = self.client.origin;
        let driver = Driver(tokio::spawn(async move {
            let result = exchange(&plan, pool, &tx, req, size, origin).await;
            if let Err(e) = result {
                let _ = tx.send(Wire::Fault(e)).await;
            }
        }));
        Ok(Exchange {
            rx,
            _driver: driver,
            privacy,
        })
    }
}
async fn send(tx: &mpsc::Sender<Wire>, event: Wire) -> Result<()> {
    tx.send(event).await.map_err(|_| Error::Cancelled)
}
struct Inflate {
    left: usize,
    buf: Vec<u8>,
}
impl std::io::Write for Inflate {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.left {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.left -= bytes.len();
        self.buf.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
async fn decoded(tx: &mpsc::Sender<Wire>, buf: &mut Vec<u8>) -> Result<()> {
    let mut chunk = Bytes::from(std::mem::take(buf));
    while !chunk.is_empty() {
        let size = chunk.len().min(65536);
        send(tx, Wire::Data(chunk.split_to(size))).await?;
    }
    Ok(())
}
async fn exchange(
    p: &Plan,
    pool: Pool,
    tx: &mpsc::Sender<Wire>,
    req: http::Request<Upload>,
    size: usize,
    origin: Instant,
) -> Result<()> {
    let mut conn = acquire(p, &pool).await?;
    let base = *conn.progress.borrow_and_update();
    p.check(
        p.manifest().grant_generation,
        origin.elapsed().as_millis() as u64,
    )?;
    let (ready, wait) = tokio::sync::oneshot::channel();
    send(tx, Wire::BeforeUpload(ready)).await?;
    wait.await.map_err(|_| Error::Cancelled)?;
    p.check(
        p.manifest().grant_generation,
        origin.elapsed().as_millis() as u64,
    )?;
    let response = conn.sender.send_request(req);
    tokio::pin!(response);
    let mut uploaded = false;
    let reply = loop {
        tokio::select! {
            biased;
            change=conn.progress.changed(),if !uploaded=>{
                change.map_err(|_|Error::Interrupted)?;
                let n=(*conn.progress.borrow_and_update()).saturating_sub(base);
                uploaded=n>=size;
                send(tx,if uploaded{Wire::Uploaded}else{Wire::Upload}).await?;
            }
            res=&mut response=>break res.map_err(|_|Error::Interrupted)?,
        }
    };
    if !uploaded {
        send(tx, Wire::Uploaded).await?
    }
    let hint = retry_after(
        reply
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok()),
        SystemTime::now(),
    );
    let receipt = reply
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| RequestId::new(s).ok());
    send(tx, Wire::Headers(reply.status().as_u16(), hint, receipt)).await?;
    let mut unzip = match reply
        .headers()
        .get("content-encoding")
        .map(|v| v.as_bytes())
    {
        None | Some(b"identity") => None,
        Some(b"gzip") if p.route().gzip => Some(flate2::write::GzDecoder::new(Inflate {
            left: p.max_response_bytes(),
            buf: vec![],
        })),
        _ => return Err(Error::Unsupported),
    };
    if reply
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok()?.parse::<u64>().ok())
        .is_some_and(|n| n > p.max_response_bytes() as u64)
    {
        return Err(Error::TooLarge);
    }
    let mut body = reply.into_body();
    let mut left = p.max_response_bytes();
    while let Some(frame) = body.frame().await {
        if let Ok(bytes) = frame.map_err(|_| Error::Interrupted)?.into_data() {
            left = left.checked_sub(bytes.len()).ok_or(Error::TooLarge)?;
            if let Some(decoder) = &mut unzip {
                for part in bytes.chunks(4096) {
                    std::io::Write::write_all(decoder, part).map_err(|e| {
                        if e.kind() == io::ErrorKind::FileTooLarge {
                            Error::TooLarge
                        } else {
                            Error::Protocol
                        }
                    })?;
                    decoded(tx, &mut decoder.get_mut().buf).await?;
                }
            } else {
                send(tx, Wire::Data(bytes)).await?;
            }
        }
    }
    if let Some(z) = unzip {
        let mut result = z.finish().map_err(|_| Error::Interrupted)?;
        decoded(tx, &mut result.buf).await?;
    }
    conn.idle = Instant::now();
    if p.manifest().keep_alive_ms > 0 {
        pool.lock().map_err(|_| Error::Unavailable)?.replace(conn);
    }
    send(tx, Wire::End).await
}

/// A child shares the engine budget. Its owner supplies the current shared
/// account cooldown before every network attempt, including retries.
pub struct Traffic<'a, F> {
    pub pool: Budget,
    pub child: Option<&'a SessionId>,
    pub cooldown: F,
}
static SLOTS: std::sync::OnceLock<watch::Sender<()>> = std::sync::OnceLock::new();
struct NetworkSlot(Option<antigem_engine::budget::AttemptSlot>);
impl Drop for NetworkSlot {
    fn drop(&mut self) {
        drop(self.0.take());
        if let Some(sender) = SLOTS.get() {
            sender.send_replace(());
        }
    }
}
pub struct Client {
    vault: Arc<dyn Vault>,
    privacy: Privacy,
    pool: Pool,
    origin: Instant,
}
impl Client {
    pub fn new(vault: Arc<dyn Vault>, privacy: Privacy) -> Self {
        Self {
            vault,
            privacy,
            pool: Arc::default(),
            origin: Instant::now(),
        }
    }
    /// Extend the inbound redaction set before decoder or storage access.
    /// Retain the exact route's vault, time origin and connection pool.
    pub fn screened(&self, guard: &Privacy) -> Result<Self> {
        let mut privacy = self.privacy.clone();
        privacy.absorb(guard)?;
        Ok(Self {
            vault: self.vault.clone(),
            privacy,
            pool: self.pool.clone(),
            origin: self.origin,
        })
    }
    pub fn now(&self) -> u64 {
        self.origin.elapsed().as_millis() as u64
    }
    /// Consume a one-shot authorization. The observer can veto any transition,
    /// including the durable intent before the first possible byte leaves.
    pub async fn run(
        &self,
        auth: Authorized,
        operation: &RequestId,
        generation: u64,
        limit: u16,
        controls: &mut mpsc::Receiver<Control>,
        observe: impl FnMut(Notice) -> Result<()>,
    ) -> Result<Outcome> {
        self.run_with(
            auth,
            operation,
            generation,
            limit,
            controls,
            Traffic {
                pool: Budget::process(),
                child: None,
                cooldown: &|| Ok(0),
            },
            observe,
        )
        .await
    }
    #[allow(clippy::too_many_arguments)]
    pub async fn run_with(
        &self,
        auth: Authorized,
        operation: &RequestId,
        generation: u64,
        limit: u16,
        controls: &mut mpsc::Receiver<Control>,
        traffic: Traffic<'_, impl Fn() -> Result<u64>>,
        mut observe: impl FnMut(Notice) -> Result<()>,
    ) -> Result<Outcome> {
        let plan = auth.plan();
        let pool = &traffic.pool;
        let settings = pool.policy();
        let mut slots = traffic
            .child
            .map(|_| SLOTS.get_or_init(|| watch::channel(()).0).subscribe());
        let start = self.now();
        let seed = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
        let mut op = Operation::new(plan.manifest().recovery.clone(), start, limit, seed)?;
        let mut dispatch = Dispatch {
            client: self,
            generation,
        };
        let mut delivery = Delivery::Unsent;
        let mut failure = None;
        let mut continuation = Continuation::default();
        let mut usage = None;
        let mut embedding = None;
        let mut channel = true;
        let mut receipt = None;
        let checkpoint = |op: &Operation, delivery, receipt| {
            Notice::Checkpoint(Box::new(
                op.checkpoint(
                    self.now(),
                    SystemTime::now()
                        .duration_since(SystemTime::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis() as u64,
                    delivery,
                    receipt,
                ),
            ))
        };
        'attempts: loop {
            while let Ok(control) = controls.try_recv() {
                match control {
                    Control::Cancel => op.cancel(),
                    Control::Revoke => op.revoke(),
                    Control::DisableRetries => op.disable_retries(),
                    Control::ApproveRetry => {
                        let _ = op.approve_retry();
                    }
                    Control::WaitLonger(ms) => {
                        let _ = op.extend(self.now(), ms);
                    }
                }
            }
            if !op.active() {
                failure = Some(Error::Cancelled);
                break;
            }
            if let Some(at) = op.waiting() {
                if self.now() >= op.overall() {
                    failure = Some(Error::Timeout);
                    break;
                }
                if !channel && op.stage() == Stage::Decision {
                    op.cancel();
                    continue;
                }
                if self.now() < at || op.stage() == Stage::Decision {
                    tokio::select! {
                        _=tokio::time::sleep_until(self.origin+Duration::from_millis(op.next_wake().unwrap().min(if at>self.now(){self.now().saturating_add(1000)}else{u64::MAX})))=>{
                            if self.now()<at{observe(Notice::Countdown{remaining_ms:at.saturating_sub(self.now())})?}
                        }
                        ctl=controls.recv(),if channel=>match ctl{
                            Some(Control::ApproveRetry)=>{let _=op.approve_retry();},
                            Some(Control::DisableRetries)=>op.disable_retries(),
                            Some(Control::Revoke)=>op.revoke(),
                            Some(Control::Cancel)=>op.cancel(),
                            Some(Control::WaitLonger(_))=>{},
                            None=>{channel=false;if op.stage()==Stage::Decision{op.cancel()}}
                        }
                    }
                    continue;
                }
            }
            let _attempt = loop {
                let delay = (traffic.cooldown)()?;
                let remaining = op.overall().saturating_sub(self.now());
                if remaining == 0 || delay >= remaining {
                    return Err(Error::Timeout);
                }
                if delay > plan.manifest().recovery.max_auto_server_wait_ms {
                    return Err(Error::RateLimited);
                }
                if delay == 0 {
                    if let Some(rx) = &mut slots {
                        rx.borrow_and_update();
                    }
                    match pool.begin_scoped_attempt(
                        plan.manifest().operation == antigem_providers::editor::OperationKind::Side,
                        traffic.child.is_some(),
                    ) {
                        Ok(v) => break NetworkSlot(Some(v)),
                        Err(Error::Busy) if slots.is_some() => {}
                        Err(e) => return Err(e),
                    }
                } else {
                    observe(Notice::Countdown {
                        remaining_ms: delay,
                    })?;
                }
                tokio::select! {
                    _=tokio::time::sleep(Duration::from_millis(if delay==0{remaining}else{delay}))=>{},
                    _=async { if let Some(rx)=&mut slots{let _=rx.changed().await;} },if delay==0&&slots.is_some()=>{},
                    ctl=controls.recv(),if channel=>match ctl{
                        Some(Control::Cancel|Control::Revoke)=>{op.cancel();continue 'attempts},
                        Some(Control::DisableRetries)=>op.disable_retries(),
                        Some(_)=>{},
                        None=>channel=false
                    }
                }
            };
            let _lease = pool.reserve(
                Kind::Stream,
                traffic.child,
                // Service responses have their own bounded receiver and never
                // feed the text event or tool-draft decoder.
                (if plan.is_service() {
                    0
                } else {
                    settings.provider.event_kib * 4 + settings.provider.draft_total_kib * 2
                } + settings.provider.chunk_kib * 6)
                    * 1024
                    + MIB,
            )?;
            plan.check(generation, self.now())?;
            let number = op.start(self.now())?;
            let attempt = AttemptId::new(format!("{}-{number}", operation.as_str()))?;
            observe(Notice::Started {
                attempt: attempt.clone(),
                number,
            })?;
            observe(checkpoint(&op, delivery, receipt.clone()))?;
            let mut stream = match dispatch.start(&auth, &attempt) {
                Ok(stream) => stream,
                Err(cause) => {
                    observe(Notice::Stopped { cause, delivery })?;
                    return Err(cause);
                }
            };
            let mut decoder = Decoder::for_plan(plan, std::mem::take(&mut stream.privacy));
            let mut response = None;
            let mut hint = Hint::None;
            let mut error_body = Vec::new();
            let stop = loop {
                let now = self.now();
                if !op.active() {
                    break Some(Error::Cancelled);
                }
                let (deadline, stage) = op.deadline();
                if now >= deadline {
                    observe(Notice::Timeout(stage))?;
                    break Some(Error::Timeout);
                }
                if op.warn(now) {
                    observe(Notice::Slow {
                        stage: op.stage(),
                        elapsed_ms: now - start,
                    })?
                }
                let wake = op.next_wake().ok_or(Error::Cancelled)?;
                let wire = tokio::select! {
                    biased;
                    ctl=controls.recv(),if channel=>{
                        match ctl{
                            Some(Control::Cancel)=>op.cancel(),Some(Control::Revoke)=>op.revoke(),
                            Some(Control::DisableRetries)=>op.disable_retries(),
                            Some(Control::WaitLonger(ms))=>{let _=op.extend(self.now(),ms);},
                            Some(Control::ApproveRetry)=>{},None=>channel=false,
                        }
                        continue
                    }
                    _=tokio::time::sleep_until(self.origin+Duration::from_millis(wake))=>continue,
                    event=stream.rx.recv()=>event.unwrap_or(Wire::Fault(Error::Interrupted)),
                };
                let now = self.now();
                match wire {
                    Wire::BeforeUpload(ready) => {
                        delivery = Delivery::Unknown;
                        op.progress(Stage::Upload, now);
                        observe(Notice::Progress(Stage::Upload))?;
                        observe(checkpoint(&op, delivery, receipt.clone()))?;
                        if ready.send(()).is_err() {
                            break Some(Error::Interrupted);
                        }
                    }
                    Wire::Upload => {
                        op.progress(Stage::Upload, now);
                        observe(Notice::Progress(Stage::Upload))?;
                    }
                    Wire::Uploaded => {
                        op.progress(Stage::Headers, now);
                        observe(Notice::Progress(Stage::Headers))?;
                    }
                    Wire::Headers(code, h, reference) => {
                        if let Some(value) = reference.filter(|v| decoder.can_display(v.as_str())) {
                            receipt = Some(value);
                            observe(checkpoint(&op, delivery, receipt.clone()))?;
                        }
                        hint = h;
                        response = Some(code);
                        op.progress(Stage::FirstEvent, now);
                        observe(Notice::Response { status: code, hint })?;
                        if (300..400).contains(&code) {
                            break Some(Error::Denied);
                        }
                    }
                    Wire::Data(bytes)
                        if plan.is_service() && matches!(response, Some(200..=202)) =>
                    {
                        if !bytes.is_empty() {
                            let useful = Arc::new(std::sync::atomic::AtomicBool::new(false));
                            observe(Notice::ServiceBytes(ServiceBytes(bytes, useful.clone())))?;
                            if !plan.stream() || useful.load(std::sync::atomic::Ordering::Acquire) {
                                op.progress(Stage::StreamIdle, now);
                            }
                        }
                    }
                    Wire::Data(bytes) if response != Some(200) => {
                        if error_body.len() + bytes.len() > 65536 {
                            break Some(Error::TooLarge);
                        }
                        error_body.extend_from_slice(&bytes);
                    }
                    Wire::Data(bytes) => {
                        let batch = match decoder.feed(&bytes) {
                            Ok(b) => b,
                            Err(e) => break Some(e),
                        };
                        if batch.progress {
                            op.progress(Stage::StreamIdle, now)
                        }
                        for frame in batch.frames {
                            observe(Notice::Frame(frame))?
                        }
                        if !decoder.complete() || plan.route().gzip {
                            continue;
                        }
                        break None;
                    }
                    Wire::End if plan.is_service() && matches!(response, Some(200..=202)) => {
                        delivery = Delivery::Accepted;
                        observe(checkpoint(&op, delivery, receipt.clone()))?;
                        break 'attempts;
                    }
                    Wire::End => {
                        if response != Some(200) {
                            let specific = antigem_providers::json::parse(&error_body)
                                .map(|v| antigem_providers::chat::classify_error(&v))
                                .unwrap_or(Error::Protocol);
                            break Some(match response {
                                Some(401) => Error::Authentication,
                                Some(403) => Error::Denied,
                                Some(429) if specific != Error::Budget => Error::RateLimited,
                                _ => specific,
                            });
                        }
                        if plan.stream()
                            && !decoder.complete()
                            && matches!(
                                plan.route().dialect,
                                antigem_providers::editor::Dialect::ChatCompletions
                            )
                        {
                            break Some(Error::Interrupted);
                        }
                        break None;
                    }
                    Wire::Fault(e) => break Some(e),
                }
            };
            drop(stream);
            let cause = if let Some(err) = stop {
                for frame in decoder.partial() {
                    observe(Notice::Frame(frame))?
                }
                err
            } else {
                match decoder.finish_with_details() {
                    Ok(decoded) => {
                        usage = decoded.usage;
                        embedding = decoded.embedding;
                        continuation = decoded.continuation;
                        if receipt.is_none() {
                            receipt = continuation.receipt().cloned()
                        }
                        let batch = decoded.batch;
                        delivery = Delivery::Accepted;
                        observe(checkpoint(&op, delivery, receipt.clone()))?;
                        for frame in batch.frames {
                            if let Frame::Failed(e) = frame {
                                failure = Some(e)
                            }
                            observe(Notice::Frame(frame))?
                        }
                        break 'attempts;
                    }
                    Err(err) => err,
                }
            };
            let class = match cause {
                Error::RateLimited => Class::Rate,
                Error::Authentication => Class::Credential,
                Error::Budget => Class::Quota,
                Error::Unavailable | Error::Timeout | Error::Interrupted => Class::Network,
                Error::Denied => Class::Certificate,
                _ => Class::Invalid,
            };
            let mut f = Failure::new(class, delivery);
            if let Hint::Delay(ms) = hint {
                f.retry_after_ms = ms;
            }
            match op.failure(f, self.now()) {
                Next::Retry { at, ask, .. } => {
                    observe(checkpoint(&op, delivery, receipt.clone()))?;
                    observe(Notice::Retry {
                        delay_ms: at.saturating_sub(self.now()),
                        ask,
                    })?;
                    continue 'attempts;
                }
                _ => {
                    failure = Some(cause);
                    break;
                }
            }
        }
        if let Some(cause) = failure {
            observe(checkpoint(&op, delivery, receipt.clone()))?;
            observe(Notice::Stopped { cause, delivery })?;
        }
        let cost_micros = match (plan.manifest().pricing.as_ref(), usage) {
            (Some(price), Some(units)) => Some(price.micros(units)?),
            _ => None,
        };
        Ok(Outcome {
            continuation,
            usage,
            cost_micros,
            embedding,
            attempts: op.attempts(),
            delivery,
            error: failure,
            elapsed_ms: self.now() - start,
        })
    }
}

/// Common observer for CLI and other direct Rust clients. Recording a failed
/// intent aborts the transport before it can send anything.
#[derive(Default)]
pub struct TurnObserver {
    pending: String,
    last_save: Option<u64>,
    _lease: Option<antigem_engine::budget::Lease>,
    fence: Option<Box<dyn std::any::Any>>,
    attempt: Option<AttemptId>,
    upload_seen: bool,
}
impl TurnObserver {
    pub fn apply<S: antigem_engine::SessionStore>(
        &mut self,
        session: &mut antigem_engine::Session<S>,
        notice: &Notice,
        now: antigem_engine::Clock,
    ) -> Result<()> {
        if let Notice::Started { .. } = notice {
            self.fence = session.store().fence()?;
            self.attempt = Some(if let Some(old) = &self.attempt {
                session.retry(old, now)?
            } else {
                session.dispatch(now)?
            });
            self.last_save = None;
            self.upload_seen = false;
            return Ok(());
        }
        let Some(id) = self.attempt.as_ref() else {
            if let Notice::Stopped { cause, .. } = notice {
                return session.fail(*cause, now);
            }
            return Ok(());
        };
        if let Notice::Frame(Frame::Text(text)) = notice {
            let pool = session.store().budget();
            let queues = pool.policy().queues;
            let cap = queues.display_kib.min(32) as usize * 1024;
            if self
                .last_save
                .is_some_and(|t| now.monotonic_ms.saturating_sub(t) < queues.save_ms)
                && text.len() + self.pending.len() <= cap
            {
                if self._lease.is_none() {
                    self._lease = Some(pool.reserve(
                        Kind::Queue,
                        Some(&session.binding().session_id),
                        cap as u64,
                    )?);
                }
                self.pending.push_str(text);
                return Ok(());
            }
            self.last_save = Some(now.monotonic_ms);
        }
        if !self.pending.is_empty() {
            session.receive(id, Frame::Text(std::mem::take(&mut self.pending)), now)?;
            self._lease = None;
            self.last_save = Some(now.monotonic_ms);
        }
        if matches!(
            notice,
            Notice::Retry { .. }
                | Notice::Stopped { .. }
                | Notice::Frame(Frame::Calls(_) | Frame::Done | Frame::Failed(_))
        ) {
            self.fence = None;
        }
        let data = match notice {
            Notice::Progress(Stage::Upload) if !self.upload_seen => {
                self.upload_seen = true;
                Data::UploadStarted {}
            }
            Notice::Slow { stage, elapsed_ms } => Data::ResponseSlow {
                stage: format!("{stage:?}"),
                elapsed_ms: *elapsed_ms,
            },
            Notice::Timeout(stage) => Data::AttemptTimedOut {
                stage: format!("{stage:?}"),
            },
            Notice::Retry { delay_ms, ask } => Data::RetryScheduled {
                delay_ms: *delay_ms,
                ask: *ask,
            },
            Notice::Stopped { cause, delivery }
                if session.state() == antigem_engine::State::Streaming =>
            {
                let uncertain = matches!(delivery, Delivery::Unknown | Delivery::Accepted);
                session.transport(
                    id,
                    Data::RetryStopped {
                        cause: *cause,
                        uncertain,
                    },
                    now,
                )?;
                return session.fail(
                    if uncertain {
                        Error::DeliveryUnknown
                    } else {
                        *cause
                    },
                    now,
                );
            }
            Notice::Checkpoint(snapshot) => return session.checkpoint(&encode(snapshot.as_ref())?),
            Notice::Frame(frame) => return session.receive(id, frame.clone(), now),
            _ => return Ok(()),
        };
        session.transport(id, data, now)
    }
}

struct Upload {
    payload: Payload,
    offset: usize,
    reading: Option<JoinHandle<Result<Bytes>>>,
}
impl hyper::body::Body for Upload {
    type Data = Bytes;
    type Error = Error;
    fn size_hint(&self) -> hyper::body::SizeHint {
        hyper::body::SizeHint::with_exact((self.payload.len() - self.offset) as u64)
    }
    fn is_end_stream(&self) -> bool {
        self.payload.len() == self.offset
    }
    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<hyper::body::Frame<Bytes>>>> {
        let offset = self.offset;
        if offset == self.payload.len() {
            return Poll::Ready(None);
        }
        let n = self.payload.chunk().min(self.payload.len() - offset);
        let bytes = if let Some(text) = self.payload.resident_bytes() {
            Bytes::copy_from_slice(&text[offset..offset + n])
        } else {
            if self.reading.is_none() {
                let payload = self.payload.clone();
                self.reading = Some(tokio::task::spawn_blocking(move || {
                    let mut data = vec![0; n];
                    payload.read(offset, &mut data)?;
                    Ok(Bytes::from(data))
                }));
            }
            let result = std::task::ready!(Pin::new(self.reading.as_mut().unwrap()).poll(cx));
            self.reading = None;
            result.map_err(|_| Error::Storage)??
        };
        self.offset += n;
        Poll::Ready(Some(Ok(hyper::body::Frame::data(bytes))))
    }
}

fn destination_allowed(host: &str, ip: std::net::IpAddr, private: bool) -> bool {
    let ip = ip.to_canonical();
    if ip.is_multicast() || ip.is_unspecified() {
        return false;
    }
    if ip.is_loopback() {
        return host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|value| value.to_canonical() == ip)
            || private;
    }
    match ip {
        std::net::IpAddr::V4(v) => {
            !v.is_link_local()
                && !v.is_broadcast()
                && (private
                    || !(v.is_private()
                        || (v.octets()[0] == 100 && (64..128).contains(&v.octets()[1]))))
        }
        std::net::IpAddr::V6(v) => !v.is_unicast_link_local() && (private || !v.is_unique_local()),
    }
}
#[cfg(test)]
mod destinations {
    #[test]
    fn private_network_requires_explicit_opt_in() {
        use super::destination_allowed as allowed;
        for ip in [
            "127.0.0.1",
            "::1",
            "10.1.2.3",
            "192.168.1.1",
            "fd00::1",
            "::ffff:172.19.0.1",
        ] {
            assert!(!allowed("provider.invalid", ip.parse().unwrap(), false));
            assert!(allowed("provider.invalid", ip.parse().unwrap(), true));
        }
        assert!(allowed("127.0.0.1", "127.0.0.1".parse().unwrap(), false));
        assert!(!allowed(
            "provider.invalid",
            "169.254.169.254".parse().unwrap(),
            true
        ));
    }
}
