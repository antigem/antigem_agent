//! Trusted terminal namespace. A side interaction is never returned to the
//! ordinary input handler. Only a separate confirmation can create new input.
use crate::{live::connect, profile::load};
use antigem_contract::*;
use antigem_engine::spend::Spend;
use antigem_native::{
    helper::{Answer, Helper, Preview, isolated},
    http::{Client, Control},
};
use antigem_providers::{editor::OperationKind, plan::Profile, privacy::Privacy};
use antigem_store::{
    SqlStore,
    context::{ContextPolicy, Purpose},
    random_id,
};
use std::{cell::RefCell, rc::Rc, time::Duration};
use tokio::{
    sync::mpsc,
    task::{JoinHandle, spawn_local},
    time::Instant,
};
struct Peer {
    profile: Profile,
    client: Rc<Client>,
    privacy: Privacy,
}
pub struct Panel {
    peer: Option<Peer>,
    pub spend: Spend,
    #[cfg(all(feature = "agents", target_os = "linux"))]
    pub tree: Option<antigem_agents::Coordinator>,
    store: Option<SqlStore>,
    session: SessionId,
    parent_revision: u64,
    history: bool,
    committed: Option<String>,
    parent_privacy: Privacy,
    state: Rc<RefCell<State>>,
    expiry: Option<JoinHandle<()>>,
}
#[derive(Default)]
enum State {
    #[default]
    Closed,
    Inspect {
        preview: Box<Preview>,
        revision: u64,
        epoch: u64,
        deadline: Instant,
    },
    Running {
        stop: mpsc::Sender<Control>,
        task: JoinHandle<()>,
    },
    Answer {
        answer: Answer,
        selection: Option<(usize, usize)>,
    },
}
impl State {
    fn close(&mut self) {
        if let Self::Running { stop, task } = self {
            let _ = stop.try_send(Control::Cancel);
            task.abort();
        }
        *self = Self::Closed
    }
}
impl Drop for Panel {
    fn drop(&mut self) {
        self.close()
    }
}
pub fn reserved(value: &str) -> bool {
    let name = value.split_whitespace().next().unwrap_or_default();
    name == "/btw" || name.starts_with("/btw-")
}
impl Panel {
    pub fn new(
        base: &Profile,
        parent_privacy: &Privacy,
        path: Option<&str>,
        binding: &Binding,
        store: Option<SqlStore>,
    ) -> Result<Self> {
        let peer = if path.is_none() && base.credential.is_some() {
            None
        } else {
            let choice = path.map(load).transpose()?;
            let selected = choice.as_ref().unwrap_or(base);
            if selected.route.price.as_ref().map(|p| &p.currency)
                != base.route.price.as_ref().map(|p| &p.currency)
                && base.route.cap_micros.is_some()
            {
                return Err(Error::Budget);
            }
            match isolated(selected, OperationKind::Side) {
                Ok(profile) => {
                    let (client, privacy) = connect(&profile)?;
                    Some(Peer {
                        profile,
                        client: Rc::new(client),
                        privacy,
                    })
                }
                Err(_) if path.is_none() => None,
                Err(e) => return Err(e),
            }
        };
        Ok(Self {
            peer,
            spend: Spend::new(base.route.cap_micros),
            #[cfg(all(feature = "agents", target_os = "linux"))]
            tree: None,
            store,
            session: binding.session_id.clone(),
            parent_revision: base.revision,
            history: false,
            committed: None,
            parent_privacy: parent_privacy.clone(),
            state: Rc::default(),
            expiry: None,
        })
    }
    pub fn committed(&mut self, input: &str, history: bool) {
        self.history = history;
        if self.store.is_none() {
            self.committed = Some(input.into())
        }
    }
    fn close(&mut self) {
        if let Some(expiry) = self.expiry.take() {
            expiry.abort()
        }
        self.state.borrow_mut().close();
    }
    fn open(&mut self, question: &str) -> Result<()> {
        if !matches!(*self.state.borrow(), State::Closed) {
            return Err(Error::Busy);
        }
        let Some(peer) = self.peer.as_ref() else {
            eprintln!(
                "No independent side route. Use --side PROFILE to select one before starting."
            );
            return Err(Error::Unavailable);
        };
        let (policy, revision, epoch, snapshot, generation, point) =
            if let Some(store) = &self.store {
                let (_, p) = store.context_policy()?;
                if !p.side {
                    return Err(Error::Denied);
                }
                store.ensure_fresh(crate::live::now(&peer.client).unix_ms)?;
                store.allow_side_destination(&peer.profile)?;
                let snap = store.snapshot(
                    Purpose::Side,
                    self.history,
                    peer.profile.context_tokens,
                    &self.parent_privacy,
                )?;
                (
                    p,
                    snap.policy_revision,
                    snap.epoch,
                    snap.text,
                    store.binding().owner_generation,
                    snap.cursor,
                )
            } else {
                (
                    ContextPolicy::default(),
                    0,
                    0,
                    self.committed.clone().unwrap_or_default(),
                    1,
                    0,
                )
            };
        self.parent_privacy.require_clean(question)?;
        let preview = Helper {
            profile: &peer.profile,
            privacy: &peer.privacy,
            generation,
            now: peer.client.now(),
            session: &self.session,
            max_bytes: policy.side_max_bytes,
        }
        .prepare(&snapshot, question)?;
        let deadline = Instant::now() + Duration::from_secs(policy.side_ttl_s as u64);
        eprintln!(
            "Side snapshot through event {point}. This terminal and the upstream provider may retain content. No tools. Review the separate destination, payload and possible charges.\n{}\nEnter /btw-send to send this preview, /btw-stop to cancel, /btw-close to clear.",
            serde_json::to_string_pretty(preview.plan()).map_err(|_| Error::InvalidMessage)?
        );
        *self.state.borrow_mut() = State::Inspect {
            preview: Box::new(preview),
            revision,
            epoch,
            deadline,
        };
        let shared = self.state.clone();
        if let Some(expiry) = self.expiry.take() {
            expiry.abort()
        }
        self.expiry = Some(spawn_local(async move {
            tokio::time::sleep_until(deadline).await;
            shared.borrow_mut().close();
            eprintln!("[Side] expired");
        }));
        Ok(())
    }
    fn send(&mut self) -> Result<()> {
        let mut state = self.state.borrow_mut();
        if !matches!(*state, State::Inspect { .. }) {
            return Err(Error::StaleReply);
        }
        let State::Inspect {
            preview,
            revision,
            epoch,
            deadline,
        } = std::mem::take(&mut *state)
        else {
            unreachable!()
        };
        if Instant::now() >= deadline {
            return Err(Error::Expired);
        }
        if let Some(store) = &self.store {
            store.ensure_fresh(
                crate::live::now(&self.peer.as_ref().ok_or(Error::Unavailable)?.client).unix_ms,
            )?;
            store.guard_context(revision, epoch)?
        }
        let peer = self.peer.as_ref().ok_or(Error::Unavailable)?;
        let client = peer.client.clone();
        let parent_privacy = self.parent_privacy.clone();
        let spend = self.spend.clone();
        let shared = self.state.clone();
        let (stop, mut rx) = mpsc::channel(4);
        let operation = RequestId::new(random_id("side")?)?;
        #[cfg(all(feature = "agents", target_os = "linux"))]
        let mut cost = self
            .tree
            .as_ref()
            .map(|tree| {
                crate::agents::Cost::start(tree, antigem_agents::Category::Side, preview.plan())
            })
            .transpose()?;
        let task = spawn_local(async move {
            let result = preview
                .send_observed(
                    &client,
                    &spend,
                    &operation,
                    &mut rx,
                    |text| eprintln!("[Side] {:?}", parent_privacy.clean(text)),
                    |_n| {
                        #[cfg(all(feature = "agents", target_os = "linux"))]
                        if let Some(m) = &mut cost {
                            m.observe(_n)?;
                        }
                        Ok(())
                    },
                )
                .await;
            #[cfg(all(feature = "agents", target_os = "linux"))]
            if let Some(m) = cost {
                if let Err(e) = m.close(result.as_ref().ok().and_then(|a| a.cost_micros), 0, 0) {
                    eprintln!("Side accounting needs review {e}");
                    *shared.borrow_mut() = State::Closed;
                    return;
                }
            }
            let mut state = shared.borrow_mut();
            *state = match result {
                Ok(answer) if parent_privacy.require_clean(answer.text()).is_ok() => {
                    eprintln!(
                        "[Side] complete. Estimated charge {:?}. Use /btw-select START END with UTF-8 byte offsets or /btw-close.",
                        answer.cost_micros
                    );
                    State::Answer {
                        answer,
                        selection: None,
                    }
                }
                Ok(_) => {
                    eprintln!("[Side] blocked by privacy policy");
                    State::Closed
                }
                Err(e) => {
                    eprintln!("[Side] stopped {e}");
                    State::Closed
                }
            };
        });
        *state = State::Running { stop, task };
        Ok(())
    }
    fn promote(&mut self, fork: bool) -> Result<()> {
        let text = {
            let state = self.state.borrow();
            let State::Answer {
                answer,
                selection: Some((start, end)),
            } = &*state
            else {
                return Err(Error::StaleReply);
            };
            let selection = answer
                .text()
                .get(*start..*end)
                .ok_or(Error::InvalidMessage)?;
            format!("User-selected side excerpt\n{selection}")
        };
        self.parent_privacy.require_clean(&text)?;
        let store = self.store.as_ref().ok_or(Error::Unsupported)?;
        let target = if fork {
            store.fork(
                SessionId::new(random_id("session")?)?,
                ThreadId::new(random_id("thread")?)?,
            )?
        } else {
            store.clone()
        };
        let cmd = Command {
            schema_version: VERSION,
            client_request_id: RequestId::new(random_id("share")?)?,
            expected_owner_generation: target.binding().owner_generation,
            session_id: target.binding().session_id.clone(),
            thread_id: target.binding().thread_id.clone(),
            action: Action::Send {
                text,
                profile_revision: self.parent_revision,
            },
        };
        target.queue(&cmd)?;
        eprintln!(
            "[Side] selection queued for review on resume in {}",
            target.id()
        );
        self.close();
        Ok(())
    }
    fn command(&mut self, value: &str) -> Result<()> {
        let name = value
            .split_whitespace()
            .next()
            .ok_or(Error::InvalidMessage)?;
        let rest = value.trim_start()[name.len()..].trim();
        match (name, rest) {
            ("/btw", text) if !text.is_empty() => self.open(text),
            ("/btw-send", "") => self.send(),
            ("/btw-close" | "/btw-stop", "") => {
                self.close();
                eprintln!("[Side] cleared");
                Ok(())
            }
            ("/btw-wait" | "/btw-off" | "/btw-retry", "") => {
                let state = self.state.borrow();
                let State::Running { stop, .. } = &*state else {
                    return Err(Error::StaleReply);
                };
                let control = match name {
                    "/btw-wait" => Control::WaitLonger(60000),
                    "/btw-off" => Control::DisableRetries,
                    _ => Control::ApproveRetry,
                };
                stop.try_send(control).map_err(|_| Error::Busy)
            }
            ("/btw-select", range) => {
                let (start, end) = range.split_once(' ').ok_or(Error::InvalidMessage)?;
                let start = start.parse::<usize>().map_err(|_| Error::InvalidMessage)?;
                let end = end.parse::<usize>().map_err(|_| Error::InvalidMessage)?;
                let mut state = self.state.borrow_mut();
                let State::Answer { answer, selection } = &mut *state else {
                    return Err(Error::StaleReply);
                };
                let text = answer
                    .text()
                    .get(start..end)
                    .filter(|t| !t.trim().is_empty() && t.len() <= 64000)
                    .ok_or(Error::InvalidMessage)?;
                *selection = Some((start, end));
                eprintln!(
                    "Queue this exact new input in a durable chat with /btw-main confirm or /btw-fork confirm after the main turn ends.\n{:?}",
                    format!("User-selected side excerpt\n{text}")
                );
                Ok(())
            }
            ("/btw-main" | "/btw-fork", "confirm") => self.promote(name == "/btw-fork"),
            _ => Err(Error::InvalidMessage),
        }
    }
    pub fn handle(&mut self, value: &str) -> bool {
        if !reserved(value) {
            return false;
        }
        if let Err(e) = self.command(value) {
            eprintln!("[Side] unavailable {e}")
        }
        true
    }
    pub async fn finish(&mut self, rx: &mut mpsc::Receiver<String>) {
        if matches!(*self.state.borrow(), State::Closed) {
            return;
        }
        eprintln!("Main turn ended. Use /btw-close to clear the side panel.");
        while !matches!(*self.state.borrow(), State::Closed) {
            tokio::select! {
                text=rx.recv()=>if let Some(text)=text{self.handle(&text);}else{self.close()},
                _=async{if let Some(t)=self.expiry.as_mut(){let _=t.await;}else{std::future::pending::<()>().await}}=>break
            }
        }
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn only_trusted_leading_commands() {
        for s in [
            "/btw",
            "  /btw x",
            "/btw\ttext",
            "/btw-send",
            "/btw-unknown",
        ] {
            assert!(super::reserved(s))
        }
        for s in ["quote /btw", "/btweens", "' /btw'", "code\n/btw"] {
            assert!(!super::reserved(s))
        }
    }
}
