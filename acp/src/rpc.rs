//! One JSON-RPC object per UTF-8 line. Arbitrary peer errors and malformed
//! messages never flow into diagnostics. Incoming and outgoing IDs are
//! separate namespaces. Only the writer task owns the output stream.
use antigem_contract::{Error, Result, bounded_json};
use antigem_engine::budget::{Budget, Kind, Lease};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    sync::{mpsc, oneshot, watch},
    task::JoinSet,
    time::timeout,
};

pub const LINE_LIMIT: usize = 2 << 20;
pub const PENDING: usize = 16;
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
#[serde(untagged)]
pub enum Id {
    Number(i64),
    Text(String),
}
impl Id {
    fn read(raw: &Value) -> Answer<Self> {
        match raw {
            Value::String(s) if s.len() <= 256 && !s.chars().any(char::is_control) => {
                Ok(Self::Text(s.clone()))
            }
            Value::Number(n) => n.as_i64().map(Self::Number).ok_or(Fault::INVALID),
            _ => Err(Fault::INVALID),
        }
    }
}
pub type Answer<T = Value> = std::result::Result<T, Fault>;
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize)]
pub struct Fault {
    pub code: i32,
    pub message: &'static str,
}
impl Fault {
    pub const PARSE: Self = Self {
        code: -32700,
        message: "Parse error",
    };
    pub const INVALID: Self = Self {
        code: -32600,
        message: "Invalid request",
    };
    pub const METHOD: Self = Self {
        code: -32601,
        message: "Method not found",
    };
    pub const PARAMS: Self = Self {
        code: -32602,
        message: "Invalid params",
    };
    pub const INTERNAL: Self = Self {
        code: -32603,
        message: "Internal error",
    };
    pub const CANCELLED: Self = Self {
        code: -32800,
        message: "Request cancelled",
    };
    pub const AUTH: Self = Self {
        code: -32000,
        message: "Authentication required",
    };
    pub const MISSING: Self = Self {
        code: -32002,
        message: "Resource not found",
    };
    pub const BUDGET: Self = Self {
        code: -32003,
        message: "Quota exceeded",
    };
    pub const BUSY: Self = Self {
        code: -32004,
        message: "Overloaded",
    };
    pub const DENIED: Self = Self {
        code: -32010,
        message: "Permission denied",
    };
    pub const CONFLICT: Self = Self {
        code: -32011,
        message: "Stale session or conflicting revision",
    };
    pub const LIMIT: Self = Self {
        code: -32012,
        message: "Local resource limit",
    };
    pub const UNKNOWN: Self = Self {
        code: -32013,
        message: "Delivery requires review",
    };
    pub const TIMEOUT: Self = Self {
        code: -32014,
        message: "Deadline exceeded",
    };
    pub const CLOSED: Self = Self {
        code: -32015,
        message: "Connection closed",
    };
    pub const PROVIDER: Self = Self {
        code: -32016,
        message: "Provider unavailable",
    };
    pub fn engine(self) -> Error {
        match self.code {
            -32800 => Error::Cancelled,
            -32000 => Error::Authentication,
            -32002 => Error::Unavailable,
            -32003 => Error::Budget,
            -32004 => Error::Busy,
            -32601 => Error::Unsupported,
            -32602 => Error::InvalidMessage,
            -32014 => Error::Timeout,
            -32011 => Error::RevisionConflict,
            -32013 => Error::DeliveryUnknown,
            -32015 => Error::Interrupted,
            _ => Error::Denied,
        }
    }
}
impl From<Error> for Fault {
    fn from(e: Error) -> Self {
        match e {
            Error::Protocol
            | Error::InvalidId
            | Error::InvalidMessage
            | Error::Unsupported
            | Error::IncompatibleVersion => Self::PARAMS,
            Error::Denied | Error::WrongBinding => Self::DENIED,
            Error::Storage => Self::INTERNAL,
            Error::StaleOwner
            | Error::StaleReply
            | Error::RequestConflict
            | Error::RevisionConflict
            | Error::CursorGap => Self::CONFLICT,
            Error::Cancelled => Self::CANCELLED,
            Error::Budget => Self::BUDGET,
            Error::Timeout | Error::Expired => Self::TIMEOUT,
            Error::Authentication => Self::AUTH,
            Error::Busy | Error::RateLimited => Self::BUSY,
            Error::Unavailable => Self::MISSING,
            Error::Interrupted => Self::CLOSED,
            Error::DeliveryUnknown => Self::UNKNOWN,
            Error::TooLarge => Self::LIMIT,
        }
    }
}
#[derive(Clone)]
pub struct Stop(watch::Sender<bool>);
impl Default for Stop {
    fn default() -> Self {
        Self(watch::channel(false).0)
    }
}
impl Stop {
    pub fn cancel(&self) {
        self.0.send_replace(true);
    }
    pub fn cancelled(&self) -> bool {
        *self.0.borrow()
    }
    pub fn check(&self) -> Answer<()> {
        if self.cancelled() {
            Err(Fault::CANCELLED)
        } else {
            Ok(())
        }
    }
    pub async fn stopped(&self) {
        let mut rx = self.0.subscribe();
        let _ = rx.wait_for(|v| *v).await;
    }
}
#[derive(Debug)]
pub enum Message {
    Call {
        id: Option<Id>,
        method: String,
        params: Value,
    },
    Reply {
        id: Id,
        result: Answer,
    },
}
pub fn parse(bytes: &[u8]) -> Answer<Message> {
    if bytes.len() > LINE_LIMIT {
        return Err(Fault::LIMIT);
    }
    let value = antigem_providers::json::parse(bytes).map_err(|e| {
        if e == Error::TooLarge {
            Fault::LIMIT
        } else {
            Fault::PARSE
        }
    })?;
    let Value::Object(mut item) = value else {
        return Err(Fault::INVALID);
    };
    if item.remove("jsonrpc").as_ref().and_then(Value::as_str) != Some("2.0") {
        return Err(Fault::INVALID);
    }
    let id = item.remove("id").as_ref().map(Id::read).transpose()?;
    if let Some(method) = item.remove("method") {
        let Value::String(method) = method else {
            return Err(Fault::INVALID);
        };
        if method.is_empty()
            || method.len() > 256
            || method.chars().any(char::is_control)
            || item.contains_key("error")
            || item.contains_key("result")
        {
            return Err(Fault::INVALID);
        }
        return Ok(Message::Call {
            id,
            method,
            params: item.remove("params").unwrap_or_else(|| json!({})),
        });
    }
    let id = id.ok_or(Fault::INVALID)?;
    let result = match (item.remove("result"), item.remove("error")) {
        (Some(v), None) => Ok(v),
        (None, Some(e)) if e["message"].is_string() => {
            let n = e["code"]
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .ok_or(Fault::INVALID)?;
            Err(Fault {
                code: n,
                message: "Peer request failed",
            })
        }
        _ => return Err(Fault::INVALID),
    };
    Ok(Message::Reply { id, result })
}

struct Frame {
    bytes: Vec<u8>,
    _charge: Lease,
}
struct Output {
    complete: Option<Id>,
    frame: Frame,
    ack: oneshot::Sender<Answer<()>>,
}
struct Waiter {
    method: String,
    response: oneshot::Sender<Answer>,
}
struct Core {
    tx: mpsc::Sender<Output>,
    counter: Cell<u64>,
    pending: RefCell<BTreeMap<Id, Waiter>>,
    incoming: RefCell<BTreeMap<Id, Stop>>,
    pool: Budget,
    disconnected: Stop,
    write_ms: u64,
}
#[derive(Clone)]
pub struct Peer(Rc<Core>);
struct Pending(Peer, Id);
impl Drop for Pending {
    fn drop(&mut self) {
        self.0.0.pending.borrow_mut().remove(&self.1);
    }
}
impl Peer {
    pub fn budget(&self) -> Budget {
        self.0.pool.clone()
    }
    pub fn disconnected(&self) -> Stop {
        self.0.disconnected.clone()
    }
    pub fn pending_count(&self) -> usize {
        self.0.pending.borrow().len()
    }
    async fn write(&self, msg: Value, complete: Option<Id>) -> Answer<()> {
        if self.0.disconnected.cancelled() {
            return Err(Fault::CLOSED);
        }
        let mut bytes = bounded_json(&msg, LINE_LIMIT)?;
        bytes.push(b'\n');
        let kind = if bytes.len() <= 1024
            && (msg.get("error").is_some()
                || msg["result"]["stopReason"] == "cancelled"
                || matches!(
                    msg["method"].as_str(),
                    Some(
                        "$/cancel_request"
                            | "session/cancel"
                            | "terminal/kill"
                            | "terminal/release"
                    )
                )) {
            Kind::Control
        } else {
            Kind::Stream
        };
        let lease = self
            .0
            .pool
            .reserve(kind, None, bytes.capacity() as u64 + 1024)?;
        let (ack, wait) = oneshot::channel();
        let out = Output {
            complete,
            frame: Frame {
                bytes,
                _charge: lease,
            },
            ack,
        };
        let delivery = async {
            self.0.tx.send(out).await.map_err(|_| Fault::CLOSED)?;
            wait.await.map_err(|_| Fault::CLOSED)?
        };
        timeout(Duration::from_millis(self.0.write_ms), delivery)
            .await
            .map_err(|_| {
                self.0.disconnected.cancel();
                Fault::TIMEOUT
            })?
    }
    pub async fn notify(&self, method: &str, params: Value) -> Answer<()> {
        self.write(
            json!({"jsonrpc":"2.0","method":method,"params":params}),
            None,
        )
        .await
    }
    pub async fn reply(&self, id: Option<Id>, result: Answer) -> Answer<()> {
        self.response(id, result, None).await
    }
    async fn response(&self, id: Option<Id>, result: Answer, complete: Option<Id>) -> Answer<()> {
        let packet = match result {
            Ok(value) => json!({"jsonrpc":"2.0","id":id,"result":value}),
            Err(fault) => json!({"jsonrpc":"2.0","id":id,"error":fault}),
        };
        self.write(packet, complete).await
    }
    pub async fn ask(&self, method: &str, params: Value, stop: &Stop, deadline_ms: u64) -> Answer {
        stop.check()?;
        if self.pending_count() >= PENDING {
            return Err(Fault::BUSY);
        }
        let n = self.0.counter.get().checked_add(1).ok_or(Fault::LIMIT)?;
        self.0.counter.set(n);
        let id = Id::Text(format!("host-{n}"));
        let (send, wait) = oneshot::channel();
        self.0.pending.borrow_mut().insert(
            id.clone(),
            Waiter {
                method: method.to_owned(),
                response: send,
            },
        );
        let _guard = Pending(self.clone(), id.clone());
        self.write(
            json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}),
            None,
        )
        .await?;
        let error = tokio::select! {
            biased;
            _=stop.stopped()=>Fault::CANCELLED,
            r=wait=>return r.map_err(|_|Fault::CLOSED)?,
            _=self.0.disconnected.stopped()=>return Err(Fault::CLOSED),
            _=tokio::time::sleep(Duration::from_millis(deadline_ms.min(86400000)))=>Fault::TIMEOUT,
        };
        self.notify("$/cancel_request", json!({"requestId":id}))
            .await?;
        Err(error)
    }
}

pub type LocalTask<T> = std::pin::Pin<Box<dyn std::future::Future<Output = T>>>;
/// Admission runs synchronously with the reader so that a cancellation on
/// the next line can find the request even before its future is first polled.
pub trait Handler: 'static {
    fn request(
        self: Rc<Self>,
        peer: Peer,
        id: Id,
        method: String,
        params: Value,
        stop: Stop,
    ) -> LocalTask<Answer>;
    /// Observe the reply boundary before reading any following notification.
    fn received(&self, _method: &str, _result: &Answer) {}
    fn notification(&self, peer: &Peer, method: &str, params: Value);
    fn completed(&self, _id: &Id) {}
    fn disconnect(&self);
}
struct Reader<R> {
    input: BufReader<R>,
    line: Vec<u8>,
    chunks: Vec<Lease>,
    pool: Budget,
    discard: bool,
}
impl<R: AsyncRead + Unpin> Reader<R> {
    /// Keep partially read state across cancellation of the read future.
    async fn next(&mut self) -> Result<Option<Answer<(Message, Vec<Lease>)>>> {
        loop {
            let bytes = self
                .input
                .fill_buf()
                .await
                .map_err(|_| Error::Interrupted)?;
            if bytes.is_empty() {
                if self.line.is_empty() && !self.discard {
                    return Ok(None);
                }
                // A half-written command must never run at EOF.
                return Err(Error::Interrupted);
            }
            let end = bytes.iter().position(|b| *b == b'\n');
            let used = end.unwrap_or(bytes.len());
            let new_len = self.line.len() + used;
            if new_len > LINE_LIMIT {
                self.line = vec![];
                self.chunks.clear();
                self.discard = true;
            }
            if !self.discard {
                if new_len > self.line.capacity() {
                    let cap = new_len.next_power_of_two().clamp(1024, LINE_LIMIT);
                    let old = self.line.capacity();
                    // The per-connection 64 KiB lease covers the first KiB
                    // while parsing a control frame under ordinary pressure.
                    if cap > 1024 {
                        self.chunks.push(self.pool.reserve(
                            Kind::Stream,
                            None,
                            ((cap - old) * 3) as u64,
                        )?);
                    }
                    self.line
                        .try_reserve_exact(cap - self.line.len())
                        .map_err(|_| Error::Budget)?;
                }
                self.line.extend_from_slice(&bytes[..used]);
            }
            self.input.consume(used + usize::from(end.is_some()));
            if end.is_some() {
                if std::mem::take(&mut self.discard) {
                    return Ok(Some(Err(Fault::LIMIT)));
                }
                let line = std::mem::take(&mut self.line);
                let mut leases = std::mem::take(&mut self.chunks);
                let line = line.strip_suffix(b"\r").unwrap_or(&line);
                if line.is_empty() {
                    return Ok(Some(Err(Fault::PARSE)));
                }
                let nodes = line
                    .iter()
                    .filter(|v| matches!(v, b'{' | b'[' | b',' | b':'))
                    .take(16384)
                    .count();
                if !leases.is_empty() || nodes > 64 {
                    leases.push(self.pool.reserve(
                        Kind::Stream,
                        None,
                        4096 + nodes as u64 * 128,
                    )?);
                }
                return Ok(Some(parse(line).map(|msg| (msg, leases))));
            }
        }
    }
}
pub struct Connection {
    peer: Peer,
    driver: Option<tokio::task::JoinHandle<Result<()>>>,
}
impl Connection {
    pub fn peer(&self) -> Peer {
        self.peer.clone()
    }
    pub async fn join(mut self) -> Result<()> {
        let result = self
            .driver
            .as_mut()
            .ok_or(Error::Interrupted)?
            .await
            .map_err(|_| Error::Interrupted)?;
        self.driver = None;
        result
    }
}
impl Drop for Connection {
    fn drop(&mut self) {
        self.peer.0.disconnected.cancel();
    }
}

pub fn start<R, W, H>(
    reader: R,
    mut writer: W,
    handler: Rc<H>,
    pool: Budget,
    write_ms: u64,
) -> Result<Connection>
where
    R: AsyncRead + Unpin + 'static,
    W: AsyncWrite + Unpin + 'static,
    H: Handler,
{
    if !(10..=300000).contains(&write_ms) {
        return Err(Error::InvalidMessage);
    }
    let lease = pool.reserve(Kind::Stream, None, 65536)?;
    let (tx, mut rx) = mpsc::channel::<Output>(8);
    let peer = Peer(Rc::new(Core {
        tx,
        counter: Default::default(),
        pending: Default::default(),
        incoming: Default::default(),
        pool: pool.clone(),
        disconnected: Stop::default(),
        write_ms,
    }));
    let conn = peer.clone();
    let driver = tokio::task::spawn_local(async move {
        let _lease = lease;
        let closed = conn.disconnected();
        let signal = closed.clone();
        let owner = handler.clone();
        let connection = Rc::downgrade(&conn.0);
        let send = tokio::task::spawn_local(async move {
            while let Some(output) = rx.recv().await {
                // The editor may observe a complete line before flush returns.
                // Retire only the admitted call, in writer order, before any
                // reply bytes become visible. Duplicate-ID errors carry no key.
                if let Some(id) = output.complete {
                    if let Some(core) = connection.upgrade() {
                        core.incoming.borrow_mut().remove(&id);
                    }
                    owner.completed(&id);
                }
                let result = timeout(Duration::from_millis(write_ms), async {
                    writer.write_all(&output.frame.bytes).await?;
                    writer.flush().await
                })
                .await;
                let ok = matches!(result, Ok(Ok(())));
                let _ = output
                    .ack
                    .send(if ok { Ok(()) } else { Err(Fault::CLOSED) });
                if !ok {
                    signal.cancel();
                    break;
                }
            }
        });
        let mut input = Reader {
            input: BufReader::new(reader),
            line: vec![],
            chunks: vec![],
            pool,
            discard: false,
        };
        let mut jobs = JoinSet::new();
        let result = async {
            loop {
                let packet = tokio::select! {
                    biased;
                    _=closed.stopped()=>break,
                    job=jobs.join_next(),if !jobs.is_empty()=>{
                        job.ok_or(Error::Interrupted)?.map_err(|_|Error::Interrupted)??;
                        continue
                    }
                    value=input.next()=>value?,
                };
                let Some(frame) = packet else { break };
                let (message, mut leases) = match frame {
                    Ok(m) => m,
                    Err(f) => {
                        conn.reply(None, Err(f)).await.map_err(Fault::engine)?;
                        continue;
                    }
                };
                match message {
                    Message::Reply { id, result } => {
                        let waiter = conn.0.pending.borrow_mut().remove(&id);
                        if let Some(waiter) = waiter {
                            handler.received(&waiter.method, &result);
                            let _ = waiter.response.send(result);
                        }
                    }
                    Message::Call {
                        id: None,
                        method,
                        params,
                    } => {
                        if method == "$/cancel_request" {
                            if let Ok(id) = Id::read(&params["requestId"]) {
                                if let Some(stop) = conn.0.incoming.borrow().get(&id) {
                                    stop.cancel()
                                }
                            }
                        } else if params.is_object() {
                            handler.notification(&conn, &method, params)
                        }
                    }
                    Message::Call {
                        id: Some(id),
                        method,
                        params,
                    } => {
                        let error = if conn.0.incoming.borrow().contains_key(&id) {
                            Some(Fault::INVALID)
                        } else if conn.0.incoming.borrow().len() >= PENDING {
                            Some(Fault::BUSY)
                        } else if !params.is_object() {
                            Some(Fault::PARAMS)
                        } else {
                            None
                        };
                        if let Some(e) = error {
                            conn.reply(Some(id), Err(e)).await.map_err(Fault::engine)?;
                            continue;
                        }
                        // A retained request must have its own lease. Notifications
                        // such as cancellation are handled inline above.
                        if leases.is_empty() {
                            match conn.0.pool.reserve(Kind::Stream, None, 12288) {
                                Ok(lease) => leases.push(lease),
                                Err(_) => {
                                    conn.reply(Some(id), Err(Fault::BUDGET))
                                        .await
                                        .map_err(Fault::engine)?;
                                    continue;
                                }
                            }
                        }
                        let stop = Stop::default();
                        conn.0
                            .incoming
                            .borrow_mut()
                            .insert(id.clone(), stop.clone());
                        let calls = conn.clone();
                        let task =
                            handler
                                .clone()
                                .request(conn.clone(), id.clone(), method, params, stop);
                        jobs.spawn_local(async move {
                            let _lease = leases;
                            let outcome = task.await;
                            calls
                                .response(Some(id.clone()), outcome, Some(id))
                                .await
                                .map_err(Fault::engine)
                        });
                    }
                }
            }
            Ok(())
        }
        .await;
        closed.cancel();
        for stop in conn.0.incoming.borrow().values() {
            stop.cancel()
        }
        conn.0.pending.borrow_mut().clear();
        handler.disconnect();
        if timeout(Duration::from_secs(2), async {
            while jobs.join_next().await.is_some() {}
        })
        .await
        .is_err()
        {
            jobs.shutdown().await
        }
        conn.0.incoming.borrow_mut().clear();
        send.abort();
        let _ = send.await;
        result
    });
    Ok(Connection {
        peer,
        driver: Some(driver),
    })
}
