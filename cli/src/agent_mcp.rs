//! Local-only MCP connector. The owner and the requesting process have
//! separate streams. The owner never interprets peer text as console input.
use crate::{
    agents::{Launch, now},
    live,
    profile::read,
};
use antigem_agent_mcp::{AUDIENCE, Consent, Decision, Grant, Review, Server, TICKET_LEN};
use antigem_contract::*;
use antigem_providers::privacy::Privacy;
use antigem_store::random_id;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{IsTerminal, Write},
    os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
    sync::{mpsc, oneshot},
};
use zeroize::Zeroizing;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    principal: ActorId,
    profile: ProfileId,
    roles: BTreeSet<RequestId>,
    methods: BTreeSet<String>,
    max_children: u16,
    limit_micros: Option<u64>,
    ttl_ms: u64,
    cancel_on_disconnect: bool,
}
fn private(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(path)
        .map_err(|_| Error::Unavailable)?;
    let info = file.metadata().map_err(|_| Error::Storage)?;
    if !info.is_file()
        || info.nlink() != 1
        || info.mode() & 0o077 != 0
        || info.uid() != rustix::process::geteuid().as_raw()
    {
        return Err(Error::Denied);
    }
    Ok(file)
}
type Pending = (Review, oneshot::Sender<Decision>);
struct Console(mpsc::Sender<Pending>);
impl Consent for Console {
    fn review(&self, review: Review) -> antigem_agent_mcp::DecisionFuture {
        let (tx, rx) = oneshot::channel();
        if self.0.try_send((review, tx)).is_err() {
            return Box::pin(async { Decision::Deny });
        }
        Box::pin(async move { rx.await.unwrap_or(Decision::Deny) })
    }
}
struct Paths {
    ticket: PathBuf,
    socket: PathBuf,
}
impl Drop for Paths {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.ticket);
        let _ = fs::remove_file(&self.socket);
    }
}
fn peer(socket: &UnixStream) -> Result<()> {
    let uid = socket.peer_cred().map_err(|_| Error::Denied)?.uid();
    if uid != rustix::process::geteuid().as_raw() {
        return Err(Error::Denied);
    }
    Ok(())
}
async fn connect(path: &Path) -> Result<()> {
    let parent = path.parent().ok_or(Error::Denied)?;
    antigem_native::workspace::private_dir(parent)?;
    if path.extension().is_some() {
        return Err(Error::Denied);
    }
    let mut ticket = Zeroizing::new([0u8; TICKET_LEN]);
    let mut file = private(path)?;
    if file.metadata().map_err(|_| Error::Storage)?.len() != TICKET_LEN as u64 {
        return Err(Error::Denied);
    }
    std::io::Read::read_exact(&mut file, &mut *ticket).map_err(|_| Error::Denied)?;
    drop(file);
    let address = path.with_extension("sock");
    if !fs::symlink_metadata(&address).is_ok_and(|i| i.file_type().is_socket()) {
        return Err(Error::Denied);
    }
    let mut socket = UnixStream::connect(address)
        .await
        .map_err(|_| Error::Unavailable)?;
    peer(&socket)?;
    tokio::time::timeout(Duration::from_secs(5), async {
        socket.write_all(&ticket[..]).await?;
        socket.read_u8().await
    })
    .await
    .map_err(|_| Error::Timeout)?
    .map_err(|_| Error::Authentication)
    .and_then(|v| {
        if v == 1 {
            Ok(())
        } else {
            Err(Error::Authentication)
        }
    })?;
    drop(ticket);
    let (mut rx, mut tx) = socket.into_split();
    let mut input = tokio::io::stdin();
    let mut output = tokio::io::stdout();
    tokio::select! {
        result=tokio::io::copy(&mut input,&mut tx)=>{result.map_err(|_|Error::Interrupted)?;}
        result=tokio::io::copy(&mut rx,&mut output)=>{result.map_err(|_|Error::Interrupted)?;}
    }
    Ok(())
}
async fn session(mut socket: UnixStream, service: Rc<Server>) -> Result<()> {
    peer(&socket)?;
    let mut ticket = Zeroizing::new([0u8; TICKET_LEN]);
    tokio::time::timeout(Duration::from_secs(3), socket.read_exact(&mut ticket[..]))
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(|_| Error::Denied)?;
    let access = service.authenticate(AUDIENCE, &ticket[..])?;
    drop(ticket);
    socket.write_u8(1).await.map_err(|_| Error::Interrupted)?;
    let (rx, tx) = socket.into_split();
    access.serve(rx, tx)?.join().await
}
async fn serve(
    private_dir: &Path,
    root: &Path,
    config: &Path,
    policy: &Path,
    tree: Option<RunId>,
) -> Result<()> {
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return Err(Error::Denied);
    }
    let project = root.canonicalize().map_err(|_| Error::Unavailable)?;
    let dir = private_dir.canonicalize().map_err(|_| Error::Unavailable)?;
    if dir.starts_with(&project)
        || project.starts_with(&dir)
        || policy
            .canonicalize()
            .map_err(|_| Error::Unavailable)?
            .starts_with(&project)
    {
        return Err(Error::Denied);
    }
    let grant: Policy = decode(&read(private(policy)?)?)?;
    let db = crate::database::open(dir.to_str().ok_or(Error::Denied)?)?;
    let mut privacy = Privacy::default();
    let mut panel = Launch {
        private: dir.clone(),
        root: project,
        path: config.into(),
    }
    .open(&db, None, tree, &mut privacy)?;
    let owner = panel.c.owner();
    let at = now();
    let (tx, mut requests) = mpsc::channel(16);
    let grant = Grant {
        host: owner.host.clone(),
        workspace: owner.workspace.clone(),
        parent: owner.root.clone(),
        principal: grant.principal,
        profile: grant.profile,
        roles: grant.roles,
        methods: grant.methods,
        max_children: grant.max_children,
        limit_micros: grant.limit_micros,
        expires_ms: at.checked_add(grant.ttl_ms).ok_or(Error::Budget)?,
        cancel_on_disconnect: grant.cancel_on_disconnect,
    };
    let (server, key) = Server::issue(panel.c.clone(), grant, Rc::new(Console(tx)), privacy, at)?;
    eprintln!("[Agent MCP grant] {}", serde_json::json!(server.grant()));
    if live::line("Type serve to grant this local session.")? != "serve" {
        return Err(Error::Denied);
    }
    let ticket = dir.join(random_id("grant")?);
    let socket = ticket.with_extension("sock");
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&ticket)
        .map_err(|_| Error::Storage)?;
    let listener = UnixListener::bind(&socket).map_err(|_| {
        let _ = fs::remove_file(&ticket);
        Error::Unavailable
    })?;
    let paths = Paths { ticket, socket };
    file.write_all(key.expose().as_bytes())
        .map_err(|_| Error::Storage)?;
    drop(file);
    drop(key);
    eprintln!(
        "Agent MCP connection file {}",
        serde_json::json!(paths.ticket)
    );
    eprintln!("Use /mcp-revoke to close this grant. Direct controls stay separate.");
    let (lines, mut input) = mpsc::channel(4);
    std::thread::spawn(move || {
        while let Ok(s) = live::line("owner>") {
            let end = matches!(s.as_str(), "exit" | "stop");
            if lines.blocking_send(s).is_err() || end {
                break;
            }
        }
    });
    let mut pending = BTreeMap::<String, oneshot::Sender<Decision>>::new();
    let mut connections = tokio::task::JoinSet::new();
    let expires = tokio::time::Instant::now()
        + Duration::from_millis(server.grant().expires_ms.saturating_sub(now()));
    loop {
        pending.retain(|_, tx| !tx.is_closed());
        tokio::select! {
            _=tokio::time::sleep_until(expires)=>break,
            Some((item,answer))=requests.recv()=>{
                if answer.is_closed(){continue}
                let id=random_id("permit")?;
                eprintln!("[Agent MCP review] {}",serde_json::json!(item));
                eprintln!("Use /mcp-approve {id}, /mcp-deny {id} or /mcp-pick {id} TARGET");
                pending.insert(id,answer);
            }
            msg=input.recv()=>{
                let Some(msg)=msg else{break};
                let parts=msg.split_whitespace().collect::<Vec<_>>();
                let (id,decision)=match parts.as_slice(){
                    ["exit"|"stop"]=>{server.revoke();drop(paths);return panel.console(&mut input,true,true).await}
                    ["/mcp-revoke"]=>break,
                    ["/mcp-approve",id]=>(*id,Decision::Allow),
                    ["/mcp-deny",id]=>(*id,Decision::Deny),
                    ["/mcp-pick",id,target]=>(*id,Decision::Pick(RequestId::new(*target)?)),
                    _=>{if !matches!(panel.control(&msg),Ok(true)){eprintln!("Unknown or unavailable owner action.")}continue}
                };
                if let Some(tx)=pending.remove(id){let _=tx.send(decision);}else{eprintln!("Stale review.")}
            }
            accepted=listener.accept(),if connections.len()<8=>{
                let (socket,_)=accepted.map_err(|_|Error::Unavailable)?;
                connections.spawn_local(session(socket,server.clone()));
            }
            Some(_)=connections.join_next(),if !connections.is_empty()=>{}
        }
    }
    server.revoke();
    drop((listener, paths, pending));
    connections.shutdown().await;
    eprintln!("Agent MCP revoked.");
    panel.console(&mut input, true, false).await
}
pub fn run(args: &[String]) -> Result<()> {
    let rt = live::runtime()?;
    let result = tokio::task::LocalSet::new().block_on(&rt, async {
        match args {
            [op, path] if op == "connect" => connect(Path::new(path)).await,
            [op, dir, root, config, policy, extra @ ..] if op == "serve" && extra.len() <= 1 => {
                serve(
                    Path::new(dir),
                    Path::new(root),
                    Path::new(config),
                    Path::new(policy),
                    extra.first().map(RunId::new).transpose()?,
                )
                .await
            }
            _ => Err(Error::InvalidMessage),
        }
    });
    rt.shutdown_timeout(Duration::from_secs(1));
    result
}
