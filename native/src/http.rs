//! One HTTP/1 attempt per start. No redirects, implicit proxy, cookies,
//! decompression or SDK retries. A single idle connection is retained per client.
use antigem_contract::*;
use antigem_engine::{Frame, Transport};
use antigem_providers::{
    chat::Decoder,
    plan::{Authorized, Plan, Scope, destination},
    privacy::Privacy,
    recovery::*,
};
use http_body_util::{BodyExt, Full};
use hyper::{body::Bytes, client::conn::http1, header::HeaderValue};
use hyper_util::rt::TokioIo;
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
    fn inject(&self, scope: &Scope, version: u64, privacy: &mut Privacy) -> Result<HeaderValue>;
}
#[derive(Default)]
pub struct EphemeralVault {
    key: Option<(Scope, u64, Zeroizing<String>)>,
}
impl EphemeralVault {
    pub fn set(&mut self, scope: Scope, version: u64, key: String) -> Result<()> {
        let key = Zeroizing::new(key);
        if key.is_empty() || key.len() > 8192 || !key.bytes().all(|b| b.is_ascii_graphic()) {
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
    fn inject(&self, scope: &Scope, version: u64, privacy: &mut Privacy) -> Result<HeaderValue> {
        let (bound, current, key) = self.key.as_ref().ok_or(Error::Authentication)?;
        if bound != scope || *current != version {
            return Err(Error::Authentication);
        }
        privacy.register(key.to_string())?;
        let value = Zeroizing::new(format!("Bearer {}", key.as_str()));
        let mut header = HeaderValue::from_str(&value).map_err(|_| Error::Authentication)?;
        header.set_sensitive(true);
        Ok(header)
    }
}

#[derive(Debug)]
pub enum Notice {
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
#[derive(Clone, Debug)]
pub struct Outcome {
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
    idle: Instant,
    sender: http1::SendRequest<Full<Bytes>>,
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
            && conn.idle.elapsed() < Duration::from_secs(30)
            && conn.sender.ready().await.is_ok()
        {
            return Ok(conn);
        }
    }
    let uri = destination(p.endpoint())?;
    let tls = uri.scheme_str() == Some("https");
    let host = uri
        .host()
        .ok_or(Error::InvalidMessage)?
        .trim_matches(['[', ']']);
    let port = uri.port_u16().unwrap_or(if tls { 443 } else { 80 });
    let tcp = TcpStream::connect((host, port))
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
        connect(socket, p).await
    } else {
        connect(tcp, p).await
    }
}

enum Wire {
    BeforeUpload(tokio::sync::oneshot::Sender<()>),
    Upload,
    Uploaded,
    Headers(u16, Hint),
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
        let mut builder = http::Request::post(uri.path_and_query().map_or("/", |pq| pq.as_str()))
            .header("host", authority.as_str())
            .header("content-length", p.body().len());
        let mut size = format!("POST {} HTTP/1.1\r\n", uri.path()).len() + 2 + p.body().len();
        for (k, v) in p.headers() {
            if k != "authorization" {
                builder = builder.header(k, v);
            }
        }
        if let Some(scope) = p.scope() {
            let header = self.client.vault.inject(
                scope,
                p.version().ok_or(Error::Authentication)?,
                &mut privacy,
            )?;
            privacy.require_clean(p.endpoint())?;
            privacy.require_clean(p.body())?;
            privacy.validate_json(&antigem_providers::json::parse(p.body().as_bytes())?)?;
            for (name, v) in p.headers() {
                if name != "authorization" {
                    privacy.require_clean(v)?
                }
            }
            builder = builder.header("authorization", header);
        }
        let req = builder
            .body(Full::new(Bytes::copy_from_slice(p.body().as_bytes())))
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
async fn exchange(
    p: &Plan,
    pool: Pool,
    tx: &mpsc::Sender<Wire>,
    req: http::Request<Full<Bytes>>,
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
    send(tx, Wire::Headers(reply.status().as_u16(), hint)).await?;
    if reply
        .headers()
        .get("content-encoding")
        .is_some_and(|h| h != "identity")
    {
        return Err(Error::Unsupported);
    }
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
            send(tx, Wire::Data(bytes)).await?;
        }
    }
    conn.idle = Instant::now();
    pool.lock().map_err(|_| Error::Unavailable)?.replace(conn);
    send(tx, Wire::End).await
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
        mut observe: impl FnMut(Notice) -> Result<()>,
    ) -> Result<Outcome> {
        let plan = auth.plan();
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
        let mut channel = true;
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
                            Some(Control::ApproveRetry)=>op.approve_retry()?,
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
            plan.check(generation, self.now())?;
            let number = op.start(self.now())?;
            let attempt = AttemptId::new(format!("{}-{number}", operation.as_str()))?;
            observe(Notice::Started {
                attempt: attempt.clone(),
                number,
            })?;
            let mut stream = match dispatch.start(&auth, &attempt) {
                Ok(stream) => stream,
                Err(cause) => {
                    observe(Notice::Stopped { cause, delivery })?;
                    return Err(cause);
                }
            };
            let mut decoder = Decoder::new(
                plan.stream(),
                plan.max_response_bytes(),
                std::mem::take(&mut stream.privacy),
            );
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
                    Wire::Headers(code, h) => {
                        hint = h;
                        response = Some(code);
                        op.progress(Stage::FirstEvent, now);
                        observe(Notice::Response { status: code, hint })?;
                        if (300..400).contains(&code) {
                            break Some(Error::Denied);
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
                        if !decoder.complete() {
                            continue;
                        }
                        break None;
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
                        if plan.stream() && !decoder.complete() {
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
                match decoder.finish() {
                    Ok(batch) => {
                        delivery = Delivery::Accepted;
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
            observe(Notice::Stopped { cause, delivery })?;
        }
        Ok(Outcome {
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
            self.attempt = Some(if let Some(old) = &self.attempt {
                session.retry(old, now)?
            } else {
                session.dispatch(now)?
            });
            self.upload_seen = false;
            return Ok(());
        }
        let Some(id) = self.attempt.as_ref() else {
            if let Notice::Stopped { cause, .. } = notice {
                return session.fail(*cause, now);
            }
            return Ok(());
        };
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
            Notice::Frame(frame) => return session.receive(id, frame.clone(), now),
            _ => return Ok(()),
        };
        session.transport(id, data, now)
    }
}
