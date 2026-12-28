use super::*;
use antigem_engine::spend::Spend;
use antigem_native::helper::{self, Helper};
use antigem_store::context::Purpose;
use std::sync::Arc;
pub(super) struct Ticket {
    key: RequestId,
    request: helper::Preview,
    client: Rc<Client>,
    revision: u64,
    epoch: u64,
    deadline: tokio::time::Instant,
    _expiry: Expiry,
}
struct Expiry(tokio::task::JoinHandle<()>);
impl Drop for Expiry {
    fn drop(&mut self) {
        self.0.abort();
    }
}
impl Agent {
    pub(super) async fn extension(
        &self,
        peer: &Peer,
        method: &str,
        p: &Value,
        auth: &Authenticated,
        stop: &Stop,
    ) -> Answer {
        let caps = self.caps.borrow().clone();
        let enabled = match method {
            "_antigem/context/preview" | "_antigem/trace/read" => caps.inspector,
            "_antigem/side/ask" | "_antigem/side/cancel" => caps.side,
            "_antigem/agents/list" | "_antigem/agents/control" => caps.children,
            _ => false,
        };
        if !enabled {
            return Err(Fault::METHOD);
        }
        let s = self.opened(&session_id(p)?)?;
        let store = s.store();
        let options = s.options.borrow().clone();
        let profile = options.profile(&self.config)?;
        match method {
            "_antigem/context/preview" => {
                let snap = store.snapshot(
                    Purpose::Main,
                    true,
                    profile.context_tokens.min(8192),
                    &auth.privacy,
                )?;
                let source_ids = profile
                    .sources
                    .iter()
                    .filter(|s| s.enabled)
                    .map(|s| &s.id)
                    .collect::<Vec<_>>();
                Ok(
                    json!({"version":1,"model":options.model,"mode":options.mode,"cursor":snap.cursor,
                    "selected":snap.selected,"omitted":snap.omitted,"earlier":snap.earlier,
                    "sourceIds":source_ids,"bytes":snap.text.len(),"estimatedTokens":snap.text.len().div_ceil(3),
                    "revision":snap.policy_revision,"memoryEpoch":snap.epoch}),
                )
            }
            "_antigem/trace/read" => {
                let after = p
                    .get("after")
                    .map(|v| v.as_u64().ok_or(Fault::PARAMS))
                    .transpose()?
                    .unwrap_or(0);
                let mut list = vec![];
                for item in store.traces(after)? {
                    let m = &item.record["manifest"];
                    list.push(json!({"position":item.position,"operation":item.operation,"time":item.time,
                        "kind":item.kind,"estimatedInputTokens":m["estimated_input_tokens"],"maxAttempts":m["max_attempts"]}));
                }
                let next = list
                    .last()
                    .and_then(|v| v["position"].as_u64())
                    .unwrap_or(after);
                Ok(json!({"events":list,"after":next,"version":1}))
            }
            "_antigem/side/cancel" => {
                s.side.borrow_mut().take();
                for a in self.active.borrow().values() {
                    if a.session.as_ref() == Some(s.id()) && a.method == "_antigem/side/ask" {
                        a.stop.cancel()
                    }
                }
                Ok(json!({}))
            }
            "_antigem/side/ask" => {
                if p["volatile"] != true {
                    return Err(Fault::DENIED);
                }
                let profile = helper::isolated(&profile, OperationKind::Side)?;
                store.allow_side_destination(&profile)?;
                store.ensure_fresh(wall())?;
                let auth_gen = store.binding().owner_generation;
                if let Some(id) = p.get("approve") {
                    let key = RequestId::new(id.as_str().ok_or(Fault::PARAMS)?)?;
                    let t = s.side.borrow_mut().take().ok_or(Fault::CONFLICT)?;
                    if key != t.key
                        || tokio::time::Instant::now() >= t.deadline
                        || p.get("question").is_some()
                    {
                        return Err(Fault::CONFLICT);
                    }
                    store.guard_context(t.revision, t.epoch)?;
                    let (tx, mut rx) = tokio::sync::mpsc::channel(2);
                    let spend = Spend::new(profile.route.cap_micros);
                    let run = t.request.send_observed(
                        &t.client,
                        &spend,
                        &key,
                        &mut rx,
                        |_| {},
                        |notice| {
                            if matches!(
                                notice,
                                Notice::Progress(antigem_providers::recovery::Stage::Upload)
                            ) {
                                self.check(auth)?;
                                store.guard_context(t.revision, t.epoch)?;
                                store.ensure_fresh(wall())?
                            }
                            Ok(())
                        },
                    );
                    tokio::pin!(run);
                    let answer = tokio::select! {
                        result=&mut run=>result?,
                        _=stop.stopped()=>{let _=tx.try_send(Control::Cancel);return Err(Fault::CANCELLED)},
                        _=tokio::time::sleep_until(t.deadline)=>{let _=tx.try_send(Control::Cancel);return Err(Fault::TIMEOUT)},
                    };
                    auth.privacy.require_clean(answer.text())?;
                    return Ok(
                        json!({"version":1,"volatile":true,"text":answer.text(),"estimatedMicros":answer.cost_micros}),
                    );
                }
                let question = field(p, "question")?;
                auth.privacy.require_clean(question)?;
                let mut guard = auth.privacy.clone();
                let v = config::vault(profile.scope()?, auth, &mut guard)?;
                let client = Rc::new(Client::new(Arc::new(v), guard.clone()));
                let snap = store.snapshot(Purpose::Side, true, 8192, &guard)?;
                let policy = store.context_policy()?.1;
                let request = Helper {
                    profile: &profile,
                    privacy: &guard,
                    generation: auth_gen,
                    now: client.now(),
                    session: s.id(),
                    max_bytes: policy.side_max_bytes,
                }
                .prepare(&snap.text, question)?;
                let ttl = Duration::from_secs(u64::from(policy.side_ttl_s).min(300));
                let deadline = tokio::time::Instant::now() + ttl;
                let key = RequestId::new(random_id("side")?)?;
                let preview: Value = decode(request.plan().approval_text(MAX_MESSAGE)?.as_bytes())?;
                let weak = Rc::downgrade(&s);
                let timer = tokio::task::spawn_local(async move {
                    tokio::time::sleep_until(deadline).await;
                    if let Some(s) = weak.upgrade() {
                        if s.side
                            .borrow()
                            .as_ref()
                            .is_some_and(|v| v.deadline == deadline)
                        {
                            s.side.borrow_mut().take();
                        }
                    }
                });
                s.side.replace(Some(Ticket {
                    key: key.clone(),
                    request,
                    client,
                    revision: snap.policy_revision,
                    epoch: snap.epoch,
                    deadline,
                    _expiry: Expiry(timer),
                }));
                Ok(
                    json!({"version":1,"volatile":true,"preview":preview,"approval":key,"expiresInMs":ttl.as_millis()}),
                )
            }
            #[cfg(feature = "delegation")]
            "_antigem/agents/list" | "_antigem/agents/control" => {
                self.control_agents(peer, method, p, auth, stop, s).await
            }
            _ => {
                let _ = (peer, stop);
                Err(Fault::METHOD)
            }
        }
    }
}
