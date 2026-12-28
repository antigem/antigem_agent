//! Explicit local ACP picker. Terminal input is never sourced from peer output.
use crate::{
    live,
    profile::{print_json, read},
};
use antigem_acp::{
    Stop,
    client::{
        self, Interaction, Permission, Profile,
        history::{self, History},
    },
};
use antigem_contract::*;
use antigem_native::workspace::Workspace;
use antigem_providers::privacy::Privacy;
use antigem_store::random_id;
use serde_json::{Value, json};
use std::{fs::File, path::Path, rc::Rc};
use tokio::sync::{mpsc, oneshot};

type Question = (Value, oneshot::Sender<Option<String>>);
struct Console(mpsc::Sender<Question>);
impl Interaction for Console {
    fn choose(&self, p: Permission) -> antigem_acp::rpc::LocalTask<Option<String>> {
        self.form(json!(p))
    }
    fn form(&self, p: Value) -> antigem_acp::rpc::LocalTask<Option<String>> {
        let (tx, rx) = oneshot::channel();
        if self.0.try_send((p, tx)).is_err() {
            return Box::pin(async { None });
        }
        Box::pin(async move { rx.await.ok().flatten() })
    }
    fn update(&self, session: &str, u: &Value, replay: bool) {
        eprintln!(
            "[ACP update] {}",
            json!({"session":session,"replay":replay,"update":u})
        );
    }
}
pub fn run(args: &[String]) -> Result<()> {
    let [op, rest @ ..] = args else {
        return Err(Error::InvalidMessage);
    };
    match (op.as_str(), rest) {
        ("discover", [file]) => {
            return print_json(&client::discover(&read(
                File::open(file).map_err(|_| Error::Unavailable)?,
            )?)?);
        }
        ("digest", [file]) => return print_json(&antigem_native::program::program_digest(file)?),
        _ => {}
    }
    let [private, root, path, action, extra @ ..] = rest else {
        return Err(Error::InvalidMessage);
    };
    let project = Path::new(root);
    let profile = Profile::load(Path::new(path), project)?;
    if profile.host != HostId::new("desktop")? {
        return Err(Error::WrongBinding);
    }
    let db = crate::database::open(private)?;
    let private = Path::new(private)
        .canonicalize()
        .map_err(|_| Error::Denied)?;
    let canonical = project.canonicalize().map_err(|_| Error::Denied)?;
    if private.starts_with(&canonical) || canonical.starts_with(&private) {
        return Err(Error::Denied);
    }
    if op == "recover" {
        use antigem_store::Resolution;
        let decision = match extra {
            [] => None,
            [cursor, decision] => Some((
                cursor.parse().map_err(|_| Error::InvalidMessage)?,
                match decision.as_str() {
                    "applied" => Resolution::ObservedApplied,
                    "not-applied" => Resolution::ObservedNotApplied,
                    "abandon" => Resolution::AbandonWithoutReplay,
                    _ => return Err(Error::InvalidMessage),
                },
            )),
            _ => return Err(Error::InvalidMessage),
        };
        return print_json(&history::recover(
            &db,
            &profile,
            Workspace::identity(project)?,
            &SessionId::new(action)?,
            decision,
        )?);
    }
    if op == "history" {
        let before = match extra {
            [] => None,
            [n] => Some(n.parse().map_err(|_| Error::InvalidMessage)?),
            _ => return Err(Error::InvalidMessage),
        };
        return print_json(&history::read(
            &db,
            &profile,
            Workspace::identity(project)?,
            &SessionId::new(action)?,
            before,
        )?);
    }
    if op != "connect" {
        return Err(Error::InvalidMessage);
    }
    let (resume, servers) = match (action.as_str(), extra) {
        ("new", items) => (None, items),
        ("load" | "resume", [id, items @ ..]) => {
            (Some((SessionId::new(id)?, action == "load")), items)
        }
        _ => return Err(Error::InvalidMessage),
    };
    let names = servers.iter().map(RequestId::new).collect::<Result<_>>()?;
    let review = profile.review(
        project,
        &HostId::new("desktop")?,
        names,
        &Privacy::default(),
    )?;
    eprintln!("[ACP launch] {}", review.preview());
    let confirmation = live::line(&format!(
        "Enter launch {} to run this process:",
        review.stamp()
    ))?;
    let stamp = confirmation.strip_prefix("launch ").ok_or(Error::Denied)?;
    let rt = live::runtime()?;
    let local = tokio::task::LocalSet::new();
    let session = async {
        let (tx, mut callbacks) = mpsc::channel(1);
        let mut peer = review.approve(stamp, Rc::new(Console(tx))).await?;
        print_json(peer.capabilities())?;
        let mut journal = History::open(
            &mut peer,
            &db,
            resume.as_ref().map(|(id, replay)| (id, *replay)),
        )
        .await?;
        eprintln!("ACP history {}", journal.id());
        print_json(&peer.options())?;
        let (tx, mut input) = mpsc::channel(1);
        std::thread::spawn(move || {
            while let Ok(line) = live::line("acp>") {
                let end = matches!(line.as_str(), "exit" | "logout" | "delete confirm");
                if tx.blocking_send(line).is_err() || end {
                    break;
                }
            }
        });
        let disconnect = peer.disconnected();
        loop {
            let line = tokio::select! {_=disconnect.stopped()=>return Err(Error::Interrupted),line=input.recv()=>line};
            let Some(line) = line else { break };
            match line.as_str() {
                "exit" => break,
                "logout" => {
                    peer.logout().await?;
                    return Ok(());
                }
                "delete confirm" => {
                    peer.close(true).await?;
                    return Ok(());
                }
                "options" => print_json(&peer.options())?,
                "commands" => print_json(&peer.commands())?,
                "capabilities" => print_json(peer.capabilities())?,
                "auth" => print_json(&peer.auth_status().await?)?,
                "list" => print_json(&peer.list(None).await?)?,
                _ if line.starts_with("list ") => print_json(&peer.list(Some(&line[5..])).await?)?,
                _ if line.starts_with("title ") => print_json(&peer.title(&line[6..]).await?)?,
                _ if line.starts_with("set ") => {
                    let (id, value) = line[4..].split_once(' ').ok_or(Error::InvalidMessage)?;
                    let value = serde_json::from_str(value).map_err(|_| Error::InvalidMessage)?;
                    peer.select(id, value).await?;
                    print_json(&peer.options())?;
                }
                _ if line.starts_with("send ") => {
                    let stop = Stop::default();
                    let task = journal.prompt(&mut peer, &line[5..], &stop);
                    tokio::pin!(task);
                    let mut pending = None;
                    loop {
                        tokio::select! {
                            result=&mut task=>{print_json(&result?)?;break}
                            Some((permission,answer))=callbacks.recv()=>{
                                if answer.is_closed(){continue}
                                let ticket=random_id("choice")?;
                                eprintln!("[ACP interaction] {permission}");
                                let kind=if permission.get("question").is_some(){"ANSWER"}else{"OPTION"};
                                eprintln!("Use choose {ticket} {kind} or stop");
                                pending=Some((ticket,answer));
                            }
                            command=input.recv(),if !stop.cancelled()=>{
                                let Some(command)=command else{stop.cancel();continue};
                                if command=="stop"||command=="exit"{stop.cancel();continue}
                                if let Some((ticket,answer))=pending.take(){
                                    let id=command.strip_prefix(&format!("choose {ticket} ")).map(str::to_owned);
                                    let _=answer.send(id);
                                }
                            }
                        }
                    }
                }
                _ => eprintln!(
                    "Use send TEXT, set ID JSON, title TEXT, list, commands, capabilities, auth, logout, options, delete confirm or exit"
                ),
            }
        }
        if peer.capabilities().advertised["sessionCapabilities"]["close"].is_object() {
            peer.close(false).await?
        }
        Ok(())
    };
    local.block_on(&rt, session)
}
