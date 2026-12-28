//! Private local transcript and native binding. Loading a peer replays into
//! the observer only. The local journal never imports the same turns twice.
use super::*;
use antigem_engine::{Clock, Frame, Session, SessionStore};
use antigem_store::{
    Database, Direction, SqlStore, Window,
    editor::{Editor, Scope},
    random_id,
};
use std::time::{SystemTime, UNIX_EPOCH};
fn now() -> Clock {
    Clock {
        unix_ms: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64,
        monotonic_ms: 0,
    }
}
fn actor(p: &Profile) -> Result<ActorId> {
    ActorId::new(format!(
        "picker-{}",
        digest(&(&p.id, &p.provider, &p.account))?
    ))
}
fn scope(db: &Database, p: &Profile, workspace: WorkspaceId) -> Result<Scope> {
    db.editor(actor(p)?, p.host.clone(), workspace)
}
pub struct History {
    owner: Editor,
    engine: Session<SqlStore>,
    saved: Saved,
    revision: u64,
}
pub fn read(
    db: &Database,
    p: &Profile,
    workspace: WorkspaceId,
    id: &SessionId,
    before: Option<u64>,
) -> Result<Window> {
    let scope = scope(db, p, workspace)?;
    scope.metadata::<Saved>(id)?;
    db.attach(&actor(p)?, id)?
        .window(Direction::Before, before, 50)
}
/// A trusted operator may settle one pending turn without contacting a peer.
pub fn recover(
    db: &Database,
    p: &Profile,
    workspace: WorkspaceId,
    id: &SessionId,
    decision: Option<(u64, antigem_store::Resolution)>,
) -> Result<antigem_store::Summary> {
    let scope = scope(db, p, workspace)?;
    let (version, _) = scope.metadata::<Saved>(id)?;
    let owner = scope.open(id, version, now())?;
    if let Some((cursor, resolution)) = decision {
        if owner.store().summary()?.cursor != cursor {
            return Err(Error::StaleReply);
        }
        owner.store().acknowledge(resolution)?;
    }
    owner.store().summary()
}
impl History {
    pub async fn open(
        client: &mut Client,
        db: &Database,
        resume: Option<(&SessionId, bool)>,
    ) -> Result<Self> {
        let p = client.launch.profile.clone();
        let workspace = client.launch.workspace.clone();
        let scope = scope(db, &p, workspace.clone())?;
        let (owner, saved) = if let Some((id, replay)) = resume {
            let (version, saved) = scope.metadata::<Saved>(id)?;
            if saved.fingerprint != client.launch.stamp {
                return Err(Error::RevisionConflict);
            }
            let editor = scope.open(id, version, now())?;
            if editor.store().summary()?.phase != antigem_store::Phase::Idle {
                return Err(Error::DeliveryUnknown);
            }
            client.restore(&saved, replay).await?;
            (editor, saved)
        } else {
            let binding = Binding {
                thread_id: ThreadId::new(random_id("thread")?)?,
                session_id: SessionId::new(random_id("picker")?)?,
                host: p.host,
                workspace,
                profile: p.id,
                provider: p.provider,
                account: p.account,
                owner_generation: 1,
            };
            let saved = client.create().await?;
            (scope.create(binding, &saved)?, saved)
        };
        let engine = owner.store().engine(vec![], 1)?;
        Ok(Self {
            owner,
            saved,
            engine,
            revision: p.revision,
        })
    }
    pub fn id(&self) -> &str {
        self.owner.store().id()
    }
    pub async fn prompt(&mut self, client: &mut Client, text: &str, stop: &Stop) -> Result<Answer> {
        if self.owner.store().summary()?.phase != antigem_store::Phase::Idle
            || client.current() != Some(&self.saved)
            || client.uncertain
        {
            return Err(Error::WrongBinding);
        }
        if text.trim().is_empty() || text.len() > 65536 || stop.cancelled() {
            return Err(Error::InvalidMessage);
        }
        client.launch.guard.require_clean(text)?;
        client.verified()?;
        let s = self.owner.store();
        let b = s.binding();
        let command = Command {
            schema_version: VERSION,
            client_request_id: RequestId::new(random_id("prompt")?)?,
            thread_id: b.thread_id.clone(),
            session_id: b.session_id.clone(),
            expected_owner_generation: b.owner_generation,
            action: Action::Send {
                profile_revision: self.revision,
                text: text.into(),
            },
        };
        let _fence = s.fence()?;
        self.engine.submit(s.actor(), &command, now())?;
        let attempt = self.engine.dispatch(now())?;
        self.engine
            .transport(&attempt, Data::UploadStarted {}, now())?;
        let answer = match client.prompt(text, stop).await {
            Ok(v) => v,
            Err(e) => {
                self.engine.fail(
                    if client.uncertain {
                        Error::DeliveryUnknown
                    } else {
                        e
                    },
                    now(),
                )?;
                return Err(e);
            }
        };
        if !answer.text.is_empty() {
            self.engine
                .receive(&attempt, Frame::Text(answer.text.clone()), now())?
        }
        let frame = match answer.reason.as_str() {
            "end_turn" => Frame::Done,
            "cancelled" => Frame::Interrupted,
            "refusal" => Frame::Failed(Error::Denied),
            _ => Frame::Failed(Error::Budget),
        };
        self.engine.receive(&attempt, frame, now())?;
        Ok(answer)
    }
}
