//! An editor can request a task, never manufacture its own approval result.
//! Use the same narrow caller capability as direct Rust delegation.
use super::*;
use antigem_agents::{Backend, Caller, Choice, Coordinator, Owner, Reason, local::Local, tools};
use std::sync::Arc;
use tokio::task::JoinHandle;
pub(super) struct Bridge {
    c: Coordinator,
    caller: Caller,
    closed: Stop,
    owner: JoinHandle<()>,
    monitor: JoinHandle<()>,
}
impl Drop for Bridge {
    fn drop(&mut self) {
        self.closed.cancel();
        self.owner.abort();
        self.monitor.abort();
    }
}
fn as_json(v: impl Serialize) -> Answer {
    Ok(decode(&encode(&v)?)?)
}

async fn choose(
    peer: &Peer,
    sid: &SessionId,
    review: &mut tools::Review,
    c: &Coordinator,
    stop: &Stop,
    limit: u64,
) -> Answer<()> {
    let Some(p) = review.assignment() else {
        return Ok(());
    };
    if p.resolution.reason == Reason::Ask {
        let mut options = p
            .resolution
            .eligible
            .iter()
            .map(|v| {
                json!({"optionId":format!("choose-{}",v.target.as_str()),
            "name":format!("{} / {}",v.target.as_str(),v.destination.model),"kind":"allow_once"})
            })
            .collect::<Vec<_>>();
        if options.is_empty() {
            return Err(Fault::MISSING);
        }
        options.push(json!({"optionId":"stop","name":"Decline","kind":"reject_once"}));
        let decision=peer.ask("session/request_permission",json!({"sessionId":sid,
            "toolCall":{"toolCallId":random_id("picker")?,"title":"Select a child target","content":[updates::content(&review.preview()?)]},"options":options}),stop,limit).await?;
        let outcome = &decision["outcome"];
        if outcome["outcome"] != "selected" {
            return Err(Fault::DENIED);
        }
        let requested = field(outcome, "optionId")?
            .strip_prefix("choose-")
            .ok_or(Fault::DENIED)?;
        if !p
            .resolution
            .eligible
            .iter()
            .any(|v| v.target.as_str() == requested)
        {
            return Err(Fault::DENIED);
        }
        review.pick(
            c,
            Choice {
                target: Some(RequestId::new(requested)?),
                override_pin: false,
            },
            wall(),
        )?;
    }
    if review
        .assignment()
        .is_some_and(|p| p.resolution.selected.is_none())
    {
        return Err(Fault::MISSING);
    }
    Ok(())
}
impl Agent {
    fn bridge(&self, session: &Open, peer: &Peer, auth: &Authenticated) -> Answer<Bridge> {
        let cfg = self.config.agents.as_ref().ok_or(Fault::METHOD)?;
        let mut guard = auth.privacy.clone();
        let mut clients = vec![];
        for (id, target) in &cfg.targets {
            if target.disabled
                || target.host != session.store().binding().host
                || target.isolated_workspace.is_some()
            {
                continue;
            }
            if let Backend::Api { profile } = &target.backend {
                let mut route = profile.as_ref().clone();
                route.route.operation = OperationKind::Child;
                let vault = config::vault(route.scope()?, auth, &mut guard)?;
                clients.push((id, target, route.credential.as_ref().map(|_| 1), vault));
            }
        }
        let b = session.store().binding();
        let mut local = Local::new(
            b.host.clone(),
            &self.root,
            &self.private,
            self.config.policy.clone(),
            guard.clone(),
        )?;
        local.share_uses(session.uses.clone());
        for (id, t, rev, vault) in clients {
            local.bind(
                id,
                t,
                None,
                Rc::new(Client::new(Arc::new(vault), guard.clone())),
                rev,
            )?;
        }
        let owner = Owner {
            root: RunId::new(format!("editor-{}", stamp(session.id())?))?,
            actor: session.store().actor().clone(),
            host: b.host.clone(),
            workspace: b.workspace.clone(),
            session: None,
            source: None,
        };
        let closed = Stop::default();
        let fence = closed.clone();
        let until = auth.expires;
        let socket = peer.disconnected();
        let c = Coordinator::guarded(
            &self.db,
            owner,
            cfg.clone(),
            local.support(cfg)?,
            guard,
            wall(),
            move || {
                if fence.cancelled() || socket.cancelled() {
                    return Err(Error::Cancelled);
                }
                if until.is_some_and(|t| t <= tokio::time::Instant::now()) {
                    return Err(Error::Authentication);
                }
                Ok(())
            },
        )?;
        let actor = ActorId::new(format!(
            "editor-{}",
            stamp(&(&self.config.id, session.id()))?
        ))?;
        let roles = cfg
            .roles
            .iter()
            .filter_map(|(key, r)| {
                (!r.allow_unmediated && r.children.is_empty()).then_some(key.clone())
            })
            .collect();
        let caller = c.client(
            actor,
            roles,
            wall().saturating_add(cfg.limits.timeout_ms),
            false,
        )?;
        let engine = c.clone();
        let mut rx = c.wakeups();
        let local = Rc::new(local);
        let owner = tokio::task::spawn_local(async move {
            loop {
                rx.borrow_and_update();
                if engine.drain(local.clone(), wall()).await.is_err() {
                    break;
                }
                if rx.changed().await.is_err() {
                    break;
                }
            }
        });
        let engine = c.clone();
        let mut rx = c.wakeups();
        let sid = session.id().clone();
        let editor = peer.clone();
        let cancelled = closed.clone();
        let monitor = tokio::task::spawn_local(async move {
            let mut cursor = *rx.borrow();
            let Ok(controller) = engine.operator() else {
                return;
            };
            loop {
                rx.borrow_and_update();
                let Ok(events) = controller.events(cursor, 50, wall()) else {
                    break;
                };
                for (seq, event) in events.events {
                    let data = json!({"version":1,"sessionId":sid,"seq":seq,"child":event.child,"state":event.state});
                    if editor.notify("_antigem/agents/update", data).await.is_err() {
                        return;
                    }
                }
                cursor = events.cursor;
                for p in engine.pending() {
                    let remaining = p.expires_ms.saturating_sub(wall());
                    let selection = updates::permission(
                        &editor,
                        &sid,
                        p.id.as_str(),
                        &p.tool,
                        &p.preview,
                        &cancelled,
                        remaining,
                    )
                    .await;
                    let _ = engine.decide(
                        &engine.owner().actor,
                        &p.id,
                        &p.child,
                        matches!(selection, Ok(true)),
                        wall(),
                    );
                }
                if !events.more && rx.changed().await.is_err() {
                    break;
                }
            }
        });
        Ok(Bridge {
            c,
            caller,
            closed,
            owner,
            monitor,
        })
    }
    pub(super) async fn control_agents(
        &self,
        peer: &Peer,
        method: &str,
        p: &Value,
        auth: &Authenticated,
        stop: &Stop,
        session: Rc<Open>,
    ) -> Answer {
        if session.options.borrow().mode != "coding" {
            return Err(Fault::DENIED);
        }
        if session.children.borrow().is_none() {
            let bridge = self.bridge(&session, peer, auth)?;
            session.children.replace(Some(bridge));
        }
        let (c, caller) = {
            let b = session.children.borrow();
            let b = b.as_ref().ok_or(Fault::MISSING)?;
            (b.c.clone(), b.caller.clone())
        };
        if method == "_antigem/agents/list" {
            if let Some(role) = p.get("role").and_then(Value::as_str) {
                return as_json(caller.describe(&RequestId::new(role)?, wall())?);
            }
            return as_json(caller.list(wall())?);
        }
        let action = field(p, "action")?;
        let name = match action {
            "spawn" => "agent_spawn",
            "status" => "agent_status",
            "result" => "agent_result",
            "wait" => "agent_wait",
            "cancel" => "agent_cancel",
            "send" => "agent_send",
            _ => return Err(Fault::METHOD),
        };
        let operation = tools::Operation::parse(name, &p["arguments"])?;
        let mut review = caller.prepare(operation, wall())?;
        if matches!(action, "spawn" | "send") {
            choose(
                peer,
                session.id(),
                &mut review,
                &c,
                stop,
                self.config.approval_ms,
            )
            .await?;
            updates::authorize(
                peer,
                session.id(),
                "Authorize delegated operation",
                &review.preview()?,
                stop,
                self.config.approval_ms,
            )
            .await?;
        }
        self.check(auth)?;
        stop.check()?;
        let text = tokio::select! {
            result=review.execute(&c,None,wall())=>result?,
            _=stop.stopped()=>return Err(Fault::CANCELLED),
        };
        Ok(decode(text.as_bytes())?)
    }
}
