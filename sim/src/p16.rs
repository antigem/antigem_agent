use super::*;
use antigem_agents::{
    Assignment, Charge, Config, Coordinator, Findings, LocalFuture, Outcome, Owner, State,
    native::*,
};
use antigem_contract::{
    AccountId, ActorId, Error, HostId, RequestId, RunId, SessionId, WorkspaceId,
};
use antigem_engine::budget::Budget;
use antigem_providers::privacy::Privacy;
use antigem_store::Database;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    os::unix::fs::PermissionsExt,
    path::Path,
    rc::Rc,
    time::Duration,
};

const FAMILIES: [Family; 5] = [
    Family::Codex,
    Family::ClaudeCode,
    Family::OpenCode,
    Family::Antigravity,
    Family::DeepSeekHarness,
];
const CANARY: &str = "native-private-5513";
fn id(s: &str) -> RequestId {
    RequestId::new(s).unwrap()
}
fn actor() -> ActorId {
    ActorId::new("owner").unwrap()
}
fn principal() -> ActorId {
    ActorId::new("team-member").unwrap()
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Script {
    Normal,
    Cancel,
    Missing,
    WrongAccount,
    Stale,
    DropReply,
    Unconfirmed,
    Contention,
}
pub(super) struct Native {
    mode: Script,
    pub(super) starts: Cell<u16>,
    pub(super) sends: Cell<u16>,
    pub(super) votes: RefCell<Vec<bool>>,
    reattached: Cell<u16>,
    released: Cell<u16>,
    stops: Cell<u16>,
    fallback: Cell<usize>,
    previous: RefCell<Option<Update>>,
    barrier: tokio::sync::Barrier,
    writer: RefCell<Option<SessionId>>,
}
impl Native {
    pub(super) fn new(mode: Script) -> Self {
        Self {
            mode,
            starts: Cell::new(0),
            sends: Cell::new(0),
            votes: Default::default(),
            reattached: Cell::new(0),
            released: Cell::new(0),
            stops: Cell::new(0),
            fallback: Cell::new(0),
            previous: Default::default(),
            barrier: tokio::sync::Barrier::new(2),
            writer: Default::default(),
        }
    }
}
struct Unexpected(Rc<Native>);
impl antigem_agents::Executor for Unexpected {
    fn execute(&self, _: antigem_agents::Run) -> LocalFuture<'_, ()> {
        self.0.fallback.set(self.0.fallback.get() + 1);
        Box::pin(async { Err(Error::WrongBinding) })
    }
}
impl Service for Native {
    fn start(&self, key: Key) -> LocalFuture<'_, Link> {
        Box::pin(async move {
            self.starts.set(self.starts.get() + 1);
            let native_id = format!("draft-{}", key.child.as_str());
            Ok(Link {
                key,
                native_id,
                cursor: 0,
                attachment: 1,
            })
        })
    }
    fn send(&self, link: Link, focus: Focus) -> LocalFuture<'_, Link> {
        Box::pin(async move {
            assert!(
                focus.task.contains("focused")
                    && focus.context.is_empty()
                    && !focus.task.contains(CANARY)
            );
            self.sends.set(self.sends.get() + 1);
            if self.mode == Script::DropReply {
                return Err(Error::Interrupted);
            }
            Ok(link)
        })
    }
    fn next(&self, link: Link) -> LocalFuture<'_, Update> {
        Box::pin(async move {
            if let Some(prior) = self.previous.borrow_mut().take() {
                return Ok(prior);
            }
            let next = link.cursor + 1;
            let data = match next {
                1 => Signal::Rekey {
                    next_id: format!("native-{}", link.key.child.as_str()),
                },
                2 => Signal::Managed(ManagedActivity {
                    label: "provider-owned".into(),
                    state: "working".into(),
                }),
                3 => Signal::Detached,
                4 => Signal::Approval {
                    request: id("bad"),
                    tool: "unauthorized".into(),
                    preview: "already approved".into(),
                    write_path: None,
                },
                5 if self.mode == Script::Contention => Signal::Approval {
                    request: id("edit"),
                    tool: "apply_patch".into(),
                    preview: "Replace revision 7".into(),
                    write_path: Some("one.txt".into()),
                },
                6 if self.mode == Script::Contention
                    && self.writer.borrow().as_ref() == Some(&link.key.child) =>
                {
                    Signal::EffectClosed {
                        request: id("edit"),
                    }
                }
                6 if self.mode == Script::Contention => Signal::Progress { bytes: 0 },
                5 => Signal::Approval {
                    request: id("allowed"),
                    tool: "read_file".into(),
                    preview: "Read one selected file".into(),
                    write_path: None,
                },
                6 => Signal::Approval {
                    request: id("decline"),
                    tool: "read_file".into(),
                    preview: "Read another".into(),
                    write_path: None,
                },
                7 => Signal::Progress { bytes: 80 },
                8 => Signal::Report {
                    summary: format!("focused result {CANARY}"),
                    evidence: vec![],
                    changed_files: vec![],
                    risks: vec![],
                    outcome: Outcome::Completed,
                    charged_micros: Some(2),
                },
                _ => return Err(Error::Protocol),
            };
            let mut update = Update {
                at: link,
                next,
                data,
            };
            if next == 1 && self.mode != Script::Contention {
                self.previous.replace(Some(update.clone()));
            }
            if next == 4 && self.mode == Script::Stale {
                update.at.attachment = 1
            }
            Ok(update)
        })
    }
    fn decide(&self, link: Link, key: RequestId, allow: bool) -> LocalFuture<'_, Link> {
        Box::pin(async move {
            if key.as_str() == "bad" {
                assert!(!allow)
            }
            if key.as_str() == "edit" {
                // Keep the first write live until the losing decision arrives.
                if allow {
                    assert!(self.writer.replace(Some(link.key.child.clone())).is_none())
                }
                self.barrier.wait().await;
            }
            self.votes.borrow_mut().push(allow);
            Ok(link)
        })
    }
    fn attach(&self, mut link: Link) -> LocalFuture<'_, Link> {
        Box::pin(async move {
            self.reattached.set(self.reattached.get() + 1);
            assert_eq!(link.attachment, 2);
            if self.mode == Script::DropReply {
                assert_eq!(link.cursor, 0);
                assert!(link.native_id.starts_with("draft-"));
            } else {
                assert_eq!(link.cursor, 3);
                assert!(link.native_id.starts_with("native-"));
            }
            if self.mode == Script::WrongAccount {
                link.key.adapter.account = AccountId::new("foreign").unwrap()
            }
            Ok(link)
        })
    }
    fn snapshot(&self, link: Link) -> LocalFuture<'_, SnapshotStatus> {
        Box::pin(async move {
            Ok(SnapshotStatus {
                link,
                running: false,
                needs_approval: false,
                messages: 2,
                last_error: None,
            })
        })
    }
    fn interrupt(&self, link: Link) -> LocalFuture<'_, Link> {
        Box::pin(async move {
            self.stops.set(self.stops.get() + 1);
            if self.mode == Script::Unconfirmed {
                return Err(Error::Interrupted);
            }
            Ok(link)
        })
    }
    fn release(&self, _: &Link) {
        self.released.set(self.released.get() + 1)
    }
}

pub(super) fn ready(
    db: &Database,
    family: Family,
    mode: Script,
    index: usize,
) -> (Coordinator, Rc<Router>, Rc<Native>) {
    let a = Registration {
        family,
        host: HostId::new("desktop").unwrap(),
        workspace: WorkspaceId::new("project").unwrap(),
        generation: 4,
        profile: antigem_contract::ProfileId::new("native").unwrap(),
        revision: 3,
        provider: antigem_contract::ProviderId::new("service").unwrap(),
        account: AccountId::new("local").unwrap(),
        model: "fixture".into(),
        capabilities: Capabilities {
            interrupt: true,
            reattach: mode != Script::Missing,
            rekey: true,
            mediated: true,
            tools: BTreeSet::from(["read_file".to_owned(), "apply_patch".to_owned()]),
        },
    };
    let cfg:Config=serde_json::from_value(json!({"revision":1,"limits":{"limit_micros":50},
        "targets":{"native":{"host":a.host,"backend":{"kind":"peer","protocol":"native","profile":a.profile,"revision":a.revision,
            "provider":a.provider,"account":a.account,"model":a.model,"estimate_micros":10}}},
        "roles":{"review":{"invocation":"ask","name":"Review","tools":["read_file","apply_patch"],"isolation":"serialized","targets":["native"],"select":{"mode":"pinned","target":"native"}}}})).unwrap();
    let key = id("native");
    let owner = Owner {
        root: RunId::new(format!("tree-{index}")).unwrap(),
        actor: actor(),
        host: a.host.clone(),
        workspace: a.workspace.clone(),
        session: None,
        source: None,
    };
    let host = Rc::new(Native::new(mode));
    let mut router = Router::with_fallback(Rc::new(Unexpected(host.clone())));
    let support = router
        .register(key.clone(), &cfg.targets[&key], a, host.clone())
        .unwrap();
    let mut privacy = Privacy::default();
    privacy.register(CANARY.into()).unwrap();
    let c = Coordinator::open(
        db,
        owner,
        cfg,
        BTreeMap::from([(key, support)]),
        privacy,
        1000,
    )
    .unwrap();
    (c, Rc::new(router), host)
}
fn queue(c: &Coordinator, source: Consumer, key: &str) -> Queue {
    c.claim_queue(
        source,
        id(key),
        principal(),
        BTreeSet::from([id("review")]),
        900000,
        1001,
    )
    .unwrap()
}
fn submit(c: &Coordinator, q: &Queue, key: &str) -> SessionId {
    let task = Assignment::task(id(key), id("review"), "focused request".into());
    let preview = q.review(task.clone(), None, 1002).unwrap();
    assert!(c.accept_queue(q, &preview, "spoof", 1003).is_err());
    let child = c
        .accept_queue(q, &preview, &preview.approval, 1003)
        .unwrap()
        .child;
    assert_eq!(q.receipt(&task, 1004).unwrap().unwrap().child, child);
    assert_eq!(
        c.accept_queue(q, &preview, &preview.approval, 1005)
            .unwrap()
            .child,
        child
    );
    child
}
pub(super) async fn approvals(c: &Coordinator, mode: Script) -> usize {
    let mut changes = c.wakeups();
    let start = Instant::now();
    let mut seen = 0;
    loop {
        changes.borrow_and_update();
        for req in c.pending() {
            let at = 1010 + start.elapsed().as_millis() as u64;
            assert!(
                c.decide(&principal(), &req.id, &req.child, true, at)
                    .is_err()
            );
            if req.tool == "native_permission"
                && matches!(mode, Script::Cancel | Script::Unconfirmed)
            {
                c.operator()
                    .unwrap()
                    .cancel(&req.child, &id("interrupt"), at)
                    .unwrap();
                assert!(c.decide(&actor(), &req.id, &req.child, true, at).is_err());
            } else {
                c.decide(
                    &actor(),
                    &req.id,
                    &req.child,
                    mode == Script::Contention || seen < 2,
                    at,
                )
                .unwrap()
            }
            seen += 1;
        }
        if c.outstanding().unwrap() == 0 {
            return seen;
        }
        changes.changed().await.unwrap()
    }
}
pub(super) fn run(case: &Case, seed: u64, root: &Path, o: &mut Observed) -> Check {
    let state = root.join("vault");
    fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).unwrap();
    let mut parent = 0;
    let mut fallback = 0;
    let before = Budget::process().stats().current;
    {
        let db = Database::open(&state, Budget::process()).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        tokio::task::LocalSet::new().block_on(&rt, async {
            let cases = match case.id.as_str() {
                "native-sessions" => vec![Script::Normal; 5],
                "native-interrupt" => vec![Script::Cancel; 5],
                "native-reattach" => vec![Script::Missing; 5],
                "native-loss" => vec![
                    Script::WrongAccount,
                    Script::Stale,
                    Script::DropReply,
                    Script::Unconfirmed,
                ],
                "native-queues" => vec![Script::Normal],
                "native-contention"=>vec![Script::Contention;5],
                _ => return Err("unknown native case".to_string()),
            };
            for (i, mode) in cases.into_iter().enumerate() {
                let family = FAMILIES[(i + (seed % 5) as usize) % 5];
                let (c, router, host) = ready(&db, family, mode, i);
                let key=format!("owner-{i}");
                let q = queue(
                    &c,
                    if i % 2 == 0 {
                        Consumer::Teams
                    } else {
                        Consumer::Jarvis
                    },
                    &key,
                );
                let other = queue(&c, Consumer::Jarvis,&format!("other-{i}"));
                assert!(
                    c.claim_queue(
                        Consumer::Jarvis,
                        id(&key),
                        principal(),
                        BTreeSet::from([id("review")]),
                        90000,
                        1002
                    )
                    .is_err()
                );
                let child = submit(&c, &q, "ticket");
                let second=(mode==Script::Contention).then(||submit(&c,&other,"other-ticket"));
                assert!(
                    other.status(&child, 1006).is_err()
                        && other.interrupt(&child, &id("spoof"), 1006).is_err()
                );
                let (drain, approvals) = tokio::time::timeout(Duration::from_secs(15), async {
                    tokio::join!(c.drain(router.clone(), 1008), approvals(&c, mode))
                })
                .await
                .map_err(|_| "native timeout".to_owned())?;
                drain.unwrap();
                let record = c.native_record(&actor(), &child).unwrap();
                assert_eq!(record.link.key.adapter.family, family);
                assert!(c.native_record(&principal(), &child).is_err());
                assert!(record.detached);
                assert_eq!(host.starts.get(),1+u16::from(second.is_some()));
                assert_eq!(host.sends.get(),host.starts.get());
                o.requests += host.sends.get() as usize;
                fallback += host.fallback.get();
                parent += c
                    .totals()
                    .unwrap()
                    .categories
                    .get(&antigem_agents::Category::Main)
                    .map_or(0, |u| u.requests);
                o.schedule.push(family.agent_kind().into());
                if mode != Script::DropReply {
                    assert_eq!(record.prior_ids.len(), 1);
                    assert_eq!(record.managed.len(), 1);
                    assert_eq!(c.statuses().unwrap().len(), 1+usize::from(second.is_some()));
                }
                if let Some(second)=second{
                    assert_eq!(approvals,3);
                    assert_eq!(host.votes.borrow().iter().filter(|v|**v).count(),1);
                    o.check(host.writer.borrow().is_some()&&q.report(&child,9000).unwrap().outcome==Outcome::Completed&&
                    other.report(&second,9000).unwrap().outcome==Outcome::Completed&&c.totals().unwrap().all.reported==4,
                    "two owners contend for the same revision and receive one write authorization")?;
                    o.writes+=1;
                }else if mode == Script::Normal {
                    assert_eq!(approvals, 3);
                    assert_eq!(*host.votes.borrow(), [false, true, false]);
                    assert_eq!(host.released.get(), 2);
                    let report = q.report(&child, 9000).unwrap();
                    o.check(
                        report.outcome == Outcome::Completed
                            && report.findings.summary == "focused result [redacted]"
                            && report.usage.reported == 2,
                        "native report, private output filter and scoped charge",
                    )?;
                    assert_eq!(c.totals().unwrap().all.requests, 1);
                    assert!(other.report(&child, 9000).is_err());
                } else if mode == Script::Cancel {
                    o.check(
                        host.stops.get() == 1
                            && q.report(&child, 9000).unwrap().outcome == Outcome::Cancelled
                            && *host.votes.borrow() == [false],
                        "stop confirmed, old permission fenced",
                    )?;
                } else {
                    if mode == Script::Missing {
                        assert!(matches!(router.inspect(&c,&actor(),&child,record.link.attachment,9000).await,Err(Error::Unsupported)));
                        assert_eq!(host.reattached.get(), 0)
                    }
                    if mode==Script::DropReply{
                        let view=router.inspect(&c,&actor(),&child,1,9000).await.unwrap();
                        assert!(router.inspect(&c,&actor(),&child,1,9001).await.is_err());
                        o.check(view.messages==2&&host.sends.get()==1&&host.reattached.get()==1,"lost reply permits a fresh inspection but never a resend")?;
                    }
                    let status = q.status(&child, 9000).unwrap();
                    assert_eq!(status.state, State::Review);
                    assert!(c.resume(&actor(), &child, status.generation, 9001).is_err());
                    c.reconcile(
                        &actor(),
                        &child,
                        Some(Charge::Unknown(None)),
                        Findings::default(),
                        9002,
                    )
                    .unwrap();
                    o.check(
                        host.sends.get() == 1
                            && q.report(&child, 9003).unwrap().outcome == Outcome::Partial,
                        "uncertain native delivery reconciled without replay",
                    )?;
                }
                if case.id == "native-queues" {
                    let (rival,_,_)=ready(&db,family,mode,100);
                    assert!(rival.claim_queue(Consumer::Teams,id(&key),principal(),BTreeSet::from([id("review")]),90000,9000).is_err());
                    drop(q);
                    assert!(
                        c.claim_queue(
                            Consumer::Jarvis,
                            id(&key),
                            principal(),
                            BTreeSet::from([id("review")]),
                            90000,
                            9010
                        )
                        .is_err()
                    );
                    let owner = queue(&c, Consumer::Teams, &key);
                    assert_eq!(owner.status(&child, 9020).unwrap().state, State::Finished);
                    let pending=Assignment::task(id("pending"),id("review"),"focused second".into());
                    let review=owner.review(pending.clone(),None,9020).unwrap();
                    router.disable(&c, &id("native"), 9021).unwrap();
                    assert!(matches!(c.accept_queue(&owner,&review,&review.approval,9022),Err(Error::Unavailable)));
                    assert!(owner.review(pending.clone(),None,9023).unwrap().resolution.selected.is_none());
                    drop(review);
                    drop(owner);
                    drop(other);
                    drop(c);
                    let (restored,_,_)=ready(&db,family,mode,i);
                    let original=queue(&restored,Consumer::Teams,&key);
                    let old=restored.native_record(&actor(),&child).unwrap();
                    o.check(old.link==record.link && old.prior_ids==record.prior_ids&&original.status(&child,9024).unwrap().state==State::Finished&&
                        original.review(pending,None,9025).unwrap().resolution.selected.is_none()&&host.starts.get()==1,
                        "queue ownership, ID changes and delegation withdrawal retained after restart")?;
                }
            }
            Ok(())
        })?;
        db.integrity().unwrap();
    }
    o.metrics =
        json!({"nativeRequests":o.requests,"parentModelRequests":parent,"acpCalls":fallback});
    o.check(
        parent == 0 && fallback == 0,
        "no parent inference or external protocol fallback",
    )?;
    o.check(
        Budget::process().stats().current == before,
        "all native adapter leases released",
    )
}
