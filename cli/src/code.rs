//! Interactive host. Local effects and provider disclosures have separate gates.
use crate::{
    live::*,
    profile::{load, print_json},
};
use antigem_contract::*;
use antigem_engine::*;
use antigem_native::{
    http::*,
    workspace::{Workspace, schemas},
};
use antigem_providers::{plan::*, privacy::Privacy};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::mpsc;

struct Input {
    rx: mpsc::Receiver<String>,
    cancel: Arc<AtomicBool>,
}
impl Input {
    fn new(cancel: Arc<AtomicBool>) -> Self {
        let (tx, rx) = mpsc::channel(1);
        let stopped = cancel.clone();
        std::thread::spawn(move || {
            loop {
                let text = line("").unwrap_or_else(|_| "stop".into());
                if text == "stop" {
                    stopped.store(true, Ordering::Release);
                    break;
                }
                if tx.blocking_send(text).is_err() {
                    break;
                }
            }
        });
        Self { rx, cancel }
    }
    async fn prompt(&mut self, prompt: &str) -> Result<String> {
        eprintln!("{prompt}");
        let value = self.rx.recv().await.ok_or(Error::Cancelled)?;
        if self.cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        Ok(value)
    }
    async fn send<S: SessionStore>(
        &mut self,
        client: &Client,
        auth: Authorized,
        session: &mut Session<S>,
    ) -> Result<()> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let mut observer = TurnObserver::default();
        let (tx, mut rx) = mpsc::channel(8);
        let id = RequestId::new(format!("request-{}", session.cursor()))?;
        let limit = auth.plan().manifest().max_attempts;
        let run = client.run(auth, &id, 1, limit, &mut rx, |notice| {
            observer.apply(session, &notice, now(client))?;
            show(&notice);
            Ok(())
        });
        tokio::pin!(run);
        let mut stopping = false;
        loop {
            tokio::select! {
                result=&mut run=>{
                    let outcome=result?;
                    eprintln!("\nDelivery {:?}, {} attempts in {} ms",outcome.delivery,outcome.attempts,outcome.elapsed_ms);
                    return outcome.error.map_or(Ok(()),Err)
                }
                text=self.rx.recv(),if !stopping=>{
                    let command=match text.as_deref(){
                        None=>{stopping=true;Control::Cancel}
                        Some("wait")=>Control::WaitLonger(60000),
                        Some("retry")=>Control::ApproveRetry,
                        Some("off")=>Control::DisableRetries,
                        _=>{eprintln!("During upload or generation use stop, wait, off or retry.");continue}
                    };
                    if tx.try_send(command).is_err(){return Err(Error::Cancelled)}
                }
            }
        }
    }
}
pub fn open(path: &str, root: &str, private: Option<&str>) -> Result<()> {
    let profile = load(path)?;
    if profile.preset == Preset::Blank {
        return Err(Error::Denied);
    }
    let (client, privacy) = connect(&profile)?;
    let actor = ActorId::new("operator")?;
    let binding = Binding {
        thread_id: ThreadId::new("local")?,
        session_id: SessionId::new("volatile")?,
        host: HostId::new("desktop")?,
        workspace: WorkspaceId::new("pending")?,
        provider: profile.provider.clone(),
        account: profile.account.clone(),
        profile: profile.id.clone(),
        owner_generation: 1,
    };
    let write = private
        .filter(|_| profile.preset == Preset::Coding)
        .map(Path::new);
    let ws = Workspace::open(
        Path::new(root),
        write,
        binding,
        actor.clone(),
        privacy.clone(),
        vec![],
    )?;
    eprintln!(
        "Root {:?}, workspace {}. Writes {}. Each request requires approval.",
        root,
        ws.binding().workspace.as_str(),
        if ws.can_edit() { "ask" } else { "disabled" }
    );
    let session = Session::new(
        Memory::new(1, 32 << 20),
        ws.binding().clone(),
        actor.clone(),
        schemas(ws.can_edit()).into_keys().collect(),
        16,
    )?;
    let mut host = Host {
        session,
        ws,
        client,
        privacy,
        actor,
        profile,
    };
    runtime()?.block_on(host.turn())
}
struct Host<S> {
    session: Session<S>,
    ws: Workspace,
    client: Client,
    privacy: Privacy,
    actor: ActorId,
    profile: Profile,
}
impl<S: SessionStore> Host<S> {
    fn submit(&mut self, action: Action) -> Result<Receipt> {
        let b = self.session.binding();
        self.session.submit(
            &self.actor,
            &Command {
                schema_version: VERSION,
                client_request_id: RequestId::new(format!("action-{}", self.session.cursor()))?,
                expected_owner_generation: b.owner_generation,
                thread_id: b.thread_id.clone(),
                session_id: b.session_id.clone(),
                action,
            },
            now(&self.client),
        )
    }
    fn last(&self) -> Result<Event> {
        self.session
            .store()
            .page(PageRequest {
                owner_generation: self.session.binding().owner_generation,
                after: self.session.cursor().saturating_sub(1),
                limit: 1,
            })?
            .events
            .pop()
            .ok_or(Error::CursorGap)
    }
    async fn turn(&mut self) -> Result<()> {
        let text = line("Message")?;
        let receipt = self.submit(Action::Send {
            profile_revision: self.profile.revision,
            text: self.privacy.clean(&text),
        })?;
        let mut input = Input::new(self.ws.cancel_handle());
        let result = self.drive(&mut input, &receipt.run_id).await;
        if let Err(e) = result {
            if self.session.state() != State::Finished {
                if e == Error::Cancelled {
                    self.submit(Action::Stop {
                        run_id: receipt.run_id,
                    })?;
                } else {
                    self.session.fail(e, now(&self.client))?;
                }
            }
        }
        result
    }
    async fn drive(&mut self, input: &mut Input, run: &RunId) -> Result<()> {
        let registry = schemas(self.ws.can_edit());
        loop {
            if input.cancel.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            match self.session.state() {
                State::Ready => {
                    let request = self.session.request().ok_or(Error::Protocol)?;
                    self.ws.validate_disclosure(request)?;
                    let plan = Preparation {
                        privacy: &self.privacy,
                        schemas: &registry,
                        grant_generation: 1,
                        now: self.client.now(),
                        credential_version: self.profile.credential.as_ref().map(|_| 1),
                    }
                    .prepare(&self.profile, request)?;
                    print_json(&plan)?;
                    if input.prompt("Review the destination and entire payload. Type send to authorize this transfer and its unknown cost. Anything else stops.").await?!="send"{return Err(Error::Cancelled)}
                    self.ws.validate_disclosure(request)?;
                    let auth = plan.authorize(1, self.client.now())?;
                    input.send(&self.client, auth, &mut self.session).await?;
                }
                State::Proposed => {
                    self.session.review(&mut self.ws, now(&self.client))?;
                    if let Data::ToolResultReady { status, content } = self.last()?.data {
                        eprintln!("Tool {status:?} {content:?}");
                    }
                }
                State::Authorized => {
                    let result = self.ws.perform(&mut self.session, || now(&self.client))?;
                    eprintln!(
                        "Tool {:?} {}. Checkpoint {:?}",
                        result.status, result.content, result.checkpoint
                    );
                    if result.status == Status::Uncertain {
                        return Err(Error::DeliveryUnknown);
                    }
                }
                State::Waiting(decision_id) => {
                    let event = self.last()?;
                    let (prompt, edit) = match event.data {
                        Data::QuestionPending { question, .. } => {
                            eprintln!("Model question {question:?}");
                            ("Enter an answer or stop.", false)
                        }
                        Data::ApprovalPending {
                            host,
                            preview,
                            actor,
                            expires_ms,
                            ..
                        } => {
                            eprintln!(
                                "Patch on {} for {}. Expires at Unix ms {expires_ms}.\n{}",
                                host.as_str(),
                                actor.as_str(),
                                preview.replace("\r\n", "\\r\n")
                            );
                            (
                                "Enter approve to apply only this diff, deny to reject, or stop.",
                                true,
                            )
                        }
                        _ => return Err(Error::Protocol),
                    };
                    let answer =
                        tokio::time::timeout(Duration::from_secs(60), input.prompt(prompt))
                            .await
                            .map_err(|_| Error::Expired)??;
                    let action = if edit {
                        Action::Decide {
                            run_id: run.clone(),
                            decision_id,
                            allow: answer == "approve",
                        }
                    } else {
                        Action::Answer {
                            run_id: run.clone(),
                            decision_id,
                            text: self.privacy.clean(&answer),
                        }
                    };
                    self.submit(action)?;
                }
                State::Finished => return Ok(()),
                _ => return Err(Error::Protocol),
            }
        }
    }
}
