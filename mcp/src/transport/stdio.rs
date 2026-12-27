use super::*;
use rustix::{fs, process};
use std::{
    io::ErrorKind,
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::{net::UnixStream as Local, process::CommandExt},
    },
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{UnixStream, unix::OwnedWriteHalf},
    sync::{Mutex as AsyncMutex, oneshot},
    task::JoinHandle,
};

struct Subscription {
    listener: Listener,
    ready: Option<oneshot::Sender<()>>,
}
type Waiters = BTreeMap<u64, oneshot::Sender<Result<Reply>>>;
struct State {
    auth: Authority,
    closed: AtomicBool,
    pending: Mutex<Waiters>,
    subscription: Mutex<Option<Subscription>>,
    writer: AsyncMutex<OwnedWriteHalf>,
    child: Mutex<Option<Child>>,
}
impl State {
    fn finish(&self) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        self.auth.close();
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.subscription
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(mut child) = self.child.lock().unwrap_or_else(|e| e.into_inner()).take() {
            // Until wait() the group leader's pid cannot be reused.
            if let Some(pid) = process::Pid::from_raw(child.id() as i32) {
                let _ = process::kill_process_group(pid, process::Signal::KILL);
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    fn deliver(&self, body: Vec<u8>) -> Result<()> {
        let value = antigem_providers::json::parse(&body)?;
        if value["jsonrpc"] != "2.0" {
            return Err(Error::Protocol);
        }
        if let Some(id) = value.get("id") {
            if value.get("method").is_some() {
                return Err(Error::Unsupported);
            }
            let id = id.as_u64().ok_or(Error::Protocol)?;
            if let Some(waiter) = self
                .pending
                .lock()
                .map_err(|_| Error::Unavailable)?
                .remove(&id)
            {
                let _ = waiter.send(Ok(Reply {
                    status: 200,
                    data: body,
                }));
            } else if self
                .subscription
                .lock()
                .map_err(|_| Error::Unavailable)?
                .as_ref()
                .is_some_and(|s| s.listener.id == id)
            {
                return Err(Error::Interrupted);
            }
        } else if !matches!(
            value["method"].as_str(),
            Some("notifications/progress" | "notifications/message")
        ) {
            let mut sub = self.subscription.lock().map_err(|_| Error::Unavailable)?;
            let Some(sub) = sub.as_mut() else {
                // Unsolicited list changes must close any prior call certificate,
                // including a legacy peer sending one before listening starts.
                if matches!(
                    value["method"].as_str(),
                    Some(
                        "notifications/tools/list_changed"
                            | "notifications/resources/list_changed"
                            | "notifications/prompts/list_changed"
                    )
                ) {
                    if let Some(signal) = self
                        .auth
                        .signal
                        .lock()
                        .map_err(|_| Error::Unavailable)?
                        .as_ref()
                    {
                        signal.invalidate()
                    }
                    return Ok(());
                }
                return Err(Error::Unsupported);
            };
            sub.listener.receive(&value)?;
            if sub.listener.acknowledged() {
                if let Some(tx) = sub.ready.take() {
                    let _ = tx.send(());
                }
            }
        }
        Ok(())
    }
    async fn write(&self, p: &Packet) -> Result<()> {
        let mut writer = self.writer.lock().await;
        if self.closed.load(Ordering::Acquire) {
            return Err(Error::Unavailable);
        }
        self.auth.recheck()?;
        p.before_send()?;
        // Cancellation part-way through a line would otherwise join the next
        // message to a fragment. Retire that channel instead.
        struct Writing<'a>(&'a State, bool);
        impl Drop for Writing<'_> {
            fn drop(&mut self) {
                if !self.1 {
                    self.0.finish()
                }
            }
        }
        let mut guard = Writing(self, false);
        writer
            .write_all(&p.body)
            .await
            .map_err(|_| Error::Interrupted)?;
        writer
            .write_all(b"\n")
            .await
            .map_err(|_| Error::Interrupted)?;
        guard.1 = true;
        Ok(())
    }
}
impl Drop for State {
    fn drop(&mut self) {
        self.finish()
    }
}
struct Waiting<'a>(&'a State, u64);
impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.1);
    }
}
pub(super) struct StdioPeer {
    state: Arc<State>,
    reader: JoinHandle<()>,
}
impl StdioPeer {
    pub(super) fn open(server: &Server, auth: Authority) -> Result<Self> {
        let Endpoint::Stdio {
            executable,
            sha256,
            directory,
            arguments,
            environment,
            credential_env,
            trusted_process: true,
        } = &server.endpoint
        else {
            return Err(Error::Denied);
        };
        let file = antigem_native::program::pin(executable, sha256)?;
        let directory = fs::openat2(
            fs::CWD,
            directory.as_str(),
            fs::OFlags::DIRECTORY | fs::OFlags::CLOEXEC | fs::OFlags::RDONLY,
            fs::Mode::empty(),
            fs::ResolveFlags::NO_SYMLINKS | fs::ResolveFlags::NO_MAGICLINKS,
        )
        .map_err(|_| Error::Denied)?;
        let (socket, other) = Local::pair().map_err(|_| Error::Unavailable)?;
        socket
            .set_nonblocking(true)
            .map_err(|_| Error::Unavailable)?;
        let (reader, writer) = UnixStream::from_std(socket)
            .map_err(|_| Error::Unavailable)?
            .into_split();
        let mut command = Command::new(format!("/proc/self/fd/{}", file.as_raw_fd()));
        command
            .current_dir(format!("/proc/self/fd/{}", directory.as_raw_fd()))
            .env_clear()
            .envs(environment)
            .args(arguments)
            .stdin(Stdio::from(OwnedFd::from(
                other.try_clone().map_err(|_| Error::Storage)?,
            )))
            .stdout(Stdio::from(OwnedFd::from(other)))
            .stderr(Stdio::null())
            .process_group(0);
        if let (Some(name), Some(credential)) = (credential_env, &auth.credential) {
            command.env(name, credential.value.as_str());
        }
        auth.recheck()?;
        let child = command.spawn().map_err(|e| match e.kind() {
            ErrorKind::PermissionDenied => Error::Denied,
            _ => Error::Unavailable,
        })?;
        let state = Arc::new(State {
            auth,
            writer: AsyncMutex::new(writer),
            child: Mutex::new(Some(child)),
            closed: AtomicBool::new(false),
            pending: Mutex::new(BTreeMap::new()),
            subscription: Mutex::new(None),
        });
        let limit = server.limits.response_bytes;
        let watch = state.clone();
        let reader = tokio::spawn(async move {
            let mut reader = BufReader::with_capacity(8192, reader);
            let mut line = vec![];
            while let Ok(data) = reader.fill_buf().await {
                if data.is_empty() {
                    break;
                }
                let n = data
                    .iter()
                    .position(|b| *b == b'\n')
                    .map_or(data.len(), |n| n + 1);
                if line.len() + n > limit + 2 {
                    break;
                }
                line.extend_from_slice(&data[..n]);
                reader.consume(n);
                if line.last() == Some(&b'\n') {
                    line.pop();
                    if line.last() == Some(&b'\r') {
                        line.pop();
                    }
                    if line.len() > limit || watch.deliver(std::mem::take(&mut line)).is_err() {
                        break;
                    }
                }
            }
            watch.finish()
        });
        Ok(Self { state, reader })
    }
}
impl Peer for StdioPeer {
    fn verify(&self, s: &Server, p: &Session, privacy: &mut Privacy) -> Result<()> {
        self.state.auth.verify(s, p, privacy)
    }
    fn attach(&self, signal: Signal) {
        self.state.auth.attach(signal);
        if self.state.closed.load(Ordering::Acquire) {
            self.state.auth.close()
        }
    }
    fn request(&self, p: Packet) -> Pending<'_, Reply> {
        Box::pin(async move {
            let Some(id) = p.id else {
                self.state.write(&p).await?;
                return Ok(Reply {
                    status: 202,
                    data: vec![],
                });
            };
            let (tx, rx) = oneshot::channel();
            {
                let mut pending = self.state.pending.lock().map_err(|_| Error::Unavailable)?;
                if pending.len() >= 8 {
                    return Err(Error::Busy);
                }
                pending.insert(id, tx);
            }
            let _waiting = Waiting(&self.state, id);
            self.state.write(&p).await?;
            rx.await.map_err(|_| Error::Interrupted)?
        })
    }
    fn listen(&self, p: Packet, listener: Listener) -> Pending<'_, ()> {
        Box::pin(async move {
            let (tx, rx) = oneshot::channel();
            let modern = listener.era == Era::Modern;
            *self
                .state
                .subscription
                .lock()
                .map_err(|_| Error::Unavailable)? = Some(Subscription {
                listener,
                ready: modern.then_some(tx),
            });
            if modern {
                self.state.write(&p).await?;
                rx.await.map_err(|_| Error::Interrupted)?;
            }
            Ok(())
        })
    }
    fn cancel(&self, _: Era, id: u64) {
        let state = self.state.clone();
        tokio::spawn(async move {
            let text = format!(
                "{}\n",
                json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":id}})
            );
            let write = async { state.writer.lock().await.write_all(text.as_bytes()).await };
            if !matches!(
                tokio::time::timeout(Duration::from_millis(500), write).await,
                Ok(Ok(()))
            ) {
                state.finish()
            }
        });
    }
    fn shutdown(&self) {
        self.reader.abort();
        self.state.finish()
    }
}
impl Drop for StdioPeer {
    fn drop(&mut self) {
        self.shutdown()
    }
}
