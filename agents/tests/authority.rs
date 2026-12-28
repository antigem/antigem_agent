use antigem_agents::*;
use antigem_contract::{AccountId, ActorId, Error, HostId, RunId, SessionId, WorkspaceId};
use antigem_engine::budget::{Budget, Kind, MIB, Resources};
use antigem_providers::{
    editor::Price,
    plan::{Preset, Profile},
    privacy::Privacy,
};
use antigem_store::Database;
use std::collections::{BTreeMap, BTreeSet};
fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn ws() -> WorkspaceId {
    WorkspaceId::new("project").unwrap()
}
fn host() -> HostId {
    HostId::new("linux").unwrap()
}
fn target(name: &str, cost: u64) -> Target {
    let mut p = Profile::preset(
        Preset::Review,
        "https://one.invalid/chat".into(),
        name.into(),
    );
    p.credential = None;
    p.account = AccountId::new(if name == "third" {
        "separate"
    } else {
        "shared"
    })
    .unwrap();
    p.context_tokens = 10000;
    p.output_reserve = 1000;
    p.route.price = Some(Price {
        version: 1,
        currency: "USD".into(),
        input: cost * 100,
        output: 0,
        cached: None,
        cache_write: None,
    });
    Target {
        host: host(),
        backend: Backend::Api {
            profile: Box::new(p),
        },
        disabled: false,
        isolated_workspace: None,
        bucket: Some(id("chat")),
        max_active: None,
        max_micros: None,
        latency_rank: 1,
    }
}
fn config() -> Config {
    let role = Role {
        name: "Review".into(),
        instructions: Some("Explain code".into()),
        invocation: Invocation::Ask,
        targets: vec![id("first"), id("second"), id("third")],
        select: Selection::Pinned {
            target: id("second"),
        },
        max_requests: 1,
        retries: 0,
        ..Default::default()
    };
    let scout = Role {
        name: "Explore".into(),
        select: Selection::Pool {
            prefer: Prefer::Order,
            allow_suggestion: false,
        },
        ..role.clone()
    };
    Config {
        revision: 1,
        limits: Limits {
            limit_micros: Some(100),
            ..Default::default()
        },
        roles: BTreeMap::from([(id("review"), role), (id("explore"), scout)]),
        targets: BTreeMap::from([
            (id("first"), target("first", 40)),
            (id("second"), target("second", 30)),
            (id("third"), target("third", 10)),
        ]),
    }
}
fn support() -> BTreeMap<Id, Support> {
    ["first", "second", "third"]
        .into_iter()
        .map(|s| (id(s), Support::local(ws())))
        .collect()
}
fn actor() -> ActorId {
    ActorId::new("owner").unwrap()
}
fn owner() -> Owner {
    Owner {
        actor: actor(),
        root: RunId::new("root").unwrap(),
        host: host(),
        workspace: ws(),
        session: None,
        source: None,
    }
}
fn task(role: &str, key: &str) -> Assignment {
    Assignment::task(id(key), id(role), "Check changes".into())
}
fn open(db: &Database, cfg: Config) -> Coordinator {
    Coordinator::open(db, owner(), cfg, support(), Privacy::default(), 10).unwrap()
}
fn setup(cfg: Config) -> (tempfile::TempDir, Database, Coordinator) {
    let dir = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let db = Database::open(dir.path(), Budget::new(Resources::default()).unwrap()).unwrap();
    let coord = open(&db, cfg);
    (dir, db, coord)
}
fn submit(c: &Coordinator, caller: &Caller, role: &str, key: &str) -> SessionId {
    let p = caller.proposal(task(role, key), 12).unwrap();
    c.admit(caller, &p, Some(&p.approval), 13).unwrap().child
}
#[test]
fn pin_refusal_mention_inherit_and_filtered_pool() {
    let mut cfg = config();
    let first = cfg.targets[&id("first")].clone();
    let Backend::Api { profile } = first.backend else {
        unreachable!()
    };
    let d = Destination::api(&profile, host(), &Support::local(ws())).unwrap();
    let selected = id("first");
    let mut available = support();
    available.remove(&id("second"));
    let allowed = cfg.roles.keys().cloned().collect();
    let routing = Routing {
        support: &available,
        parent: Some((&selected, &d)),
        local: &host(),
        workspace: &ws(),
        allowed: &allowed,
        guard: &Privacy::default(),
    };
    let (ask, mut choice) =
        Choice::mention("@review/third Inspect the new input", id("choose")).unwrap();
    let proposal = cfg.resolve(&ask, &Intent::Model, &routing).unwrap();
    assert_eq!(proposal.reason, Reason::Unavailable);
    assert!(proposal.selected.is_none());
    assert_eq!(proposal.exclusions[&id("second")], Error::Unavailable);
    assert!(matches!(
        cfg.resolve(&ask, &Intent::Owner(choice.clone()), &routing),
        Err(Error::Denied)
    ));
    choice.override_pin = true;
    let once = cfg.resolve(&ask, &Intent::Owner(choice), &routing).unwrap();
    assert_eq!(once.reason, Reason::Override);
    assert!(once.transfer && once.confirmation);
    assert_eq!(once.selected.unwrap().destination.model, "third");
    let mut other = task("explore", "one");
    other.preferred = Some(id("third"));
    for (select, reason) in [
        (
            Selection::Pool {
                prefer: Prefer::Latency,
                allow_suggestion: false,
            },
            Reason::Latency,
        ),
        (Selection::AlwaysAsk, Reason::Ask),
        (Selection::Inherit, Reason::Inherited),
        (
            Selection::Pool {
                prefer: Prefer::Price,
                allow_suggestion: false,
            },
            Reason::Price,
        ),
        (
            Selection::Pool {
                prefer: Prefer::Order,
                allow_suggestion: true,
            },
            Reason::Suggestion,
        ),
    ] {
        cfg.roles.get_mut(&id("explore")).unwrap().select = select;
        let r = cfg.resolve(&other, &Intent::Model, &routing).unwrap();
        assert_eq!(r.reason, reason);
        assert_eq!(
            r.selected.map(|c| c.target),
            match reason {
                Reason::Ask => None,
                Reason::Suggestion | Reason::Price => Some(id("third")),
                _ => Some(id("first")),
            }
        )
    }
    cfg.roles
        .get_mut(&id("explore"))
        .unwrap()
        .tools
        .insert("unknown".into());
    assert!(
        cfg.resolve(&other, &Intent::Model, &routing)
            .unwrap()
            .eligible
            .is_empty()
    );
    other.text = "/btw test".into();
    assert!(matches!(
        cfg.resolve(&other, &Intent::Model, &routing),
        Err(Error::Denied)
    ));
}
#[test]
fn reserve_only_once_and_recover_lost_receipt() {
    let (_dir, db, c) = setup(config());
    assert!(matches!(
        Coordinator::open(&db, owner(), config(), support(), Privacy::default(), 0),
        Err(Error::Busy)
    ));
    let actor = c.operator().unwrap();
    let op = id("main");
    c.reserve(&op, Category::Main, Some(80), false, 10).unwrap();
    c.attempted(&op, false, 10).unwrap();
    c.uploaded(&op, 10).unwrap();
    c.settle(&op, Some(Charge::Reported(35)), 100, 200).unwrap();
    let p = actor.proposal(task("explore", "one"), 11).unwrap();
    assert!(matches!(c.admit(&actor, &p, None, 12), Err(Error::Denied)));
    let first = c.admit(&actor, &p, Some(&p.approval), 12).unwrap();
    assert_eq!(
        first.child,
        c.admit(&actor, &p, Some(&p.approval), 12).unwrap().child
    );
    assert_eq!(
        actor.lookup(&p.task, 12).unwrap().unwrap().child,
        first.child
    );
    assert!(matches!(
        actor.lookup(&task("review", "one"), 12),
        Err(Error::RequestConflict)
    ));
    let p2 = actor.proposal(task("review", "two"), 12).unwrap();
    assert!(p2.resolution.selected.is_none());
    assert_eq!(p2.resolution.exclusions[&id("second")], Error::Budget);
    let choices = actor.describe(&id("explore"), 12).unwrap();
    assert_eq!(choices.candidates.len(), 1);
    assert_eq!(choices.candidates[0].target, id("third"));
    assert!(matches!(
        c.admit(&actor, &p2, Some(&p2.approval), 12),
        Err(Error::Budget)
    ));
    assert_eq!(c.totals().unwrap().remaining(), Some(25));
    let run = c.schedule(13).unwrap().run.unwrap();
    run.attempt(1, 14).unwrap();
    run.upload(15).unwrap();
    assert_eq!(run.upload(15), Err(Error::RequestConflict));
    run.settle(Charge::Reported(20), 15, 30, 16).unwrap();
    assert_eq!(
        run.settle(Charge::Reported(20), 15, 30, 16),
        Err(Error::StaleReply)
    );
    run.finish(Outcome::Completed, Findings::default(), None, 16)
        .unwrap();
    let totals = c.totals().unwrap();
    assert_eq!(totals.remaining(), Some(45));
    assert_eq!(totals.all.reported, 55);
    assert_eq!(totals.all.reserved, 0);
    assert_eq!(totals.categories[&Category::Child].input_tokens, 15);
    assert_eq!(db.budget().stats().active_children, 0);
}

#[test]
fn safe_restart_fences_old_requests_and_keeps_uncertain_charges() {
    let (_dir, db, c) = setup(config());
    let owner = c.operator().unwrap();
    let one = submit(&c, &owner, "review", "a");
    let two = submit(&c, &owner, "explore", "b");
    let r = c.schedule(20).unwrap().run.unwrap();
    r.attempt(1, 21).unwrap();
    r.upload(22).unwrap();
    drop(r);
    drop(owner);
    drop(c);
    let c = open(&db, config());
    let op = c.operator().unwrap();
    assert!(c.schedule(25).unwrap().run.is_none());
    assert_eq!(op.status(&one, 25).unwrap().state, State::Review);
    assert_eq!(c.resume(&actor(), &one, 1, 26), Err(Error::DeliveryUnknown));
    assert_eq!(
        c.reconcile(&actor(), &one, None, Findings::default(), 26),
        Err(Error::DeliveryUnknown)
    );
    c.reconcile(
        &actor(),
        &one,
        Some(Charge::Unknown(None)),
        Findings::default(),
        27,
    )
    .unwrap();
    assert_eq!(c.totals().unwrap().all.uncertain, 30);
    c.resume(&actor(), &two, 1, 27).unwrap();
    assert_eq!(c.resume(&actor(), &two, 1, 27), Err(Error::StaleReply));
    let r = c.schedule(28).unwrap().run.unwrap();
    assert_eq!(r.generation(), 2);
    c.set_spawning(false).unwrap();
    assert!(op.proposal(task("review", "new"), 29).is_err());
    assert_eq!(op.status(&two, 29).unwrap().state, State::Running);
    r.finish(
        Outcome::Refused,
        Findings::default(),
        Some(Error::Denied),
        30,
    )
    .unwrap();
    assert_eq!(c.totals().unwrap().remaining(), Some(70));
    assert_eq!(op.result(&one, 30).unwrap().outcome, Outcome::Partial);
    assert_eq!(
        op.lookup(&task("review", "a"), 31).unwrap().unwrap().child,
        one
    );
}

#[tokio::test]
async fn waiters_are_parked_and_approval_cannot_be_spoofed() {
    let (_dir, _db, c) = setup(config());
    let alice = c
        .client(
            ActorId::new("alice").unwrap(),
            BTreeSet::from([id("review")]),
            30000,
            false,
        )
        .unwrap();
    let other = c
        .client(
            ActorId::new("bob").unwrap(),
            BTreeSet::from([id("review")]),
            30000,
            false,
        )
        .unwrap();
    let child = submit(&c, &alice, "review", "a");
    let mut sub = alice.subscribe(0, 14).unwrap();
    assert_eq!(sub.next(1, 100, 14).await.unwrap().events.len(), 1);
    assert!(other.status(&child, 15).is_err());
    assert!(other.result(&child, 15).is_err());
    assert!(other.events(0, 50, 15).unwrap().events.is_empty());
    assert_eq!(other.cancel(&child, &id("a"), 15), Err(Error::Denied));
    assert!(matches!(
        alice
            .wait(std::slice::from_ref(&child), WaitFor::Any, 2, 15)
            .await,
        Err(Error::Timeout)
    ));
    assert_eq!(alice.status(&child, 17).unwrap().state, State::Queued);
    let r = c.schedule(18).unwrap().run.unwrap();
    let driver = async {
        let a = c.pending().pop().unwrap();
        assert_eq!(a.child, child);
        assert_eq!(a.destination.model, "second");
        assert_eq!(
            c.decide(other.actor(), &a.id, &child, true, 21),
            Err(Error::Denied)
        );
        assert_eq!(
            c.decide(&actor(), &a.id, &SessionId::new("wrong").unwrap(), true, 21),
            Err(Error::WrongBinding)
        );
        c.decide(&actor(), &a.id, &child, false, 22).unwrap();
        assert_eq!(
            c.decide(&actor(), &a.id, &child, true, 22),
            Err(Error::StaleReply)
        );
    };
    let (answer, ()) =
        tokio::join!(biased;r.ask("excluded","deny this operation".into(),9999),driver);
    assert!(!answer.unwrap());
    let cancel = async { assert_eq!(alice.cancel(&child, &id("cancel"), 25).unwrap(), 1) };
    let (answer, ()) = tokio::join!(biased;r.ask("send","review payload".into(),9999),cancel);
    assert_eq!(answer, Err(Error::Cancelled));
    assert!(c.pending().is_empty());
    r.finish(Outcome::Completed, Findings::default(), None, 26)
        .unwrap();
    assert_eq!(
        alice.result(&child, 27).unwrap().outcome,
        Outcome::Cancelled
    );
    assert_eq!(alice.cancel(&child, &id("cancel"), 28).unwrap(), 1);
    assert!(alice.status(&child, 30000).is_err());
}
#[tokio::test]
async fn descend_once_release_lane_and_reject_cycle() {
    let mut cfg = config();
    cfg.limits.active = 1;
    cfg.limits.depth = 3;
    for (parent, child) in [("explore", "review"), ("review", "explore")] {
        cfg.roles
            .get_mut(&id(parent))
            .unwrap()
            .children
            .insert(id(child));
    }
    let (_dir, db, c) = setup(cfg);
    let caller = c.operator().unwrap();
    let first = submit(&c, &caller, "explore", "a");
    let mut a = c.schedule(15).unwrap().run.unwrap();
    let nested = a.caller(16).unwrap();
    let p = nested.proposal(task("review", "b"), 17).unwrap();
    let second = c.admit(&nested, &p, Some(&p.approval), 18).unwrap().child;
    assert!(c.schedule(19).unwrap().run.is_none());
    let job = async {
        let b = c.schedule(20).unwrap().run.unwrap();
        assert_eq!(b.id(), &second);
        assert_eq!(caller.status(&first, 20).unwrap().state, State::Parked);
        assert_eq!(db.budget().stats().active_children, 1);
        let grand = b.caller(21).unwrap();
        assert!(matches!(
            grand.proposal(task("explore", "c"), 22),
            Err(Error::RequestConflict)
        ));
        b.finish(Outcome::Completed, Findings::default(), None, 23)
            .unwrap();
    };
    let (wait, ()) =
        tokio::join!(biased;a.wait_children(std::slice::from_ref(&second),WaitFor::All,1000),job);
    assert_eq!(wait.unwrap()[0].receipt.child, second);
    assert_eq!(caller.status(&first, 24).unwrap().state, State::Running);
    a.finish(Outcome::Completed, Findings::default(), None, 25)
        .unwrap();
    assert_eq!(db.budget().stats().active_children, 0);
}
#[test]
fn class_limits_and_pressure_protect_interactive_work() {
    let mut cfg = config();
    cfg.limits.interactive_reserve = 50;
    cfg.limits.allow_automatic = true;
    let (_dir, db, c) = setup(cfg);
    let op = c.operator().unwrap();
    let job = id("index");
    c.block_automatic(true).unwrap();
    assert_eq!(
        c.reserve(&job, Category::Memory, Some(10), true, 11),
        Err(Error::Denied)
    );
    c.block_automatic(false).unwrap();
    c.reserve(&job, Category::Memory, Some(10), true, 11)
        .unwrap();
    c.attempted(&job, false, 11).unwrap();
    c.block_automatic(true).unwrap();
    assert_eq!(c.uploaded(&job, 11), Err(Error::Denied));
    c.settle(&job, None, 0, 0).unwrap();
    let child = submit(&c, &op, "review", "one");
    assert_eq!(
        c.reserve(&id("more"), Category::Summary, Some(21), false, 15),
        Err(Error::Budget)
    );
    c.reserve(&id("priority"), Category::Main, Some(70), false, 15)
        .unwrap();
    let r = c.schedule(16).unwrap().run.unwrap();
    let pool = db.budget();
    assert!(pool.reserve(Kind::Window, Some(&child), 13 * MIB).is_err());
    assert!(pool.reserve(Kind::Tool, Some(&child), 12 * MIB).is_err());
    let a = pool.begin_scoped_attempt(false, true).unwrap();
    assert!(pool.begin_scoped_attempt(false, true).is_err());
    let b = pool.begin_attempt(false).unwrap();
    drop((a, b));
    let held = pool
        .reserve(Kind::Cache, None, 60 * MIB - pool.stats().current)
        .unwrap();
    assert_eq!(op.cancel(&child, &id("stop"), 17).unwrap(), 1);
    r.finish(
        Outcome::Cancelled,
        Findings::default(),
        Some(Error::Cancelled),
        18,
    )
    .unwrap();
    drop(held);
    c.settle(&id("priority"), None, 0, 0).unwrap();
    assert_eq!(c.totals().unwrap().remaining(), Some(100));
    assert_eq!(pool.stats().provider_attempts, 0);
}
#[test]
fn retries_and_mail_are_bound_to_one_attempt_sequence() {
    let mut cfg = config();
    cfg.limits.max_attempts = 2;
    cfg.roles.get_mut(&id("review")).unwrap().retries = 1;
    let (_dir, _db, c) = setup(cfg);
    let caller = c.operator().unwrap();
    let child = submit(&c, &caller, "review", "one");
    let r = c.schedule(14).unwrap().run.unwrap();
    assert_eq!(caller.send(&child, &id("m"), "Important", 14).unwrap(), 1);
    assert_eq!(caller.send(&child, &id("m"), "Important", 15).unwrap(), 1);
    assert_eq!(
        caller.send(&child, &id("m"), "Changed", 15),
        Err(Error::RequestConflict)
    );
    let (seq, message) = r.message(15).unwrap().unwrap();
    assert_eq!(message.from, actor());
    r.acknowledge_message(seq, 16).unwrap();
    assert!(r.message(17).unwrap().is_none());
    assert_eq!(r.attempt(2, 18), Err(Error::Budget));
    r.attempt(1, 19).unwrap();
    r.rate_limited(20, 12000).unwrap();
    assert_eq!(r.cooldown(5020).unwrap(), 7000);
    assert_eq!(r.attempt(2, 12019), Err(Error::RateLimited));
    r.attempt(2, 12020).unwrap();
    assert_eq!(r.attempt(2, 12021), Err(Error::Budget));
    r.upload(12021).unwrap();
    r.settle(Charge::Reported(25), 1, 1, 12022).unwrap();
    r.finish(Outcome::Completed, Findings::default(), None, 12023)
        .unwrap();
    assert_eq!(c.totals().unwrap().all.attempts, 2);
    assert_eq!(c.totals().unwrap().remaining(), Some(75));
}

fn parent(db: &Database) -> antigem_store::SqlStore {
    let mut b: antigem_contract::Binding = serde_json::from_value(
        serde_json::from_str::<serde_json::Value>(include_str!("../../examples/replay.json"))
            .unwrap()["binding"]
            .clone(),
    )
    .unwrap();
    b.host = host();
    b.provider = antigem_contract::ProviderId::new("custom").unwrap();
    b.account = AccountId::new("shared").unwrap();
    b.workspace = ws();
    b.owner_generation = 1;
    db.create(&actor(), b).unwrap()
}
fn source_engine(store: &antigem_store::SqlStore, cfg: Config) -> Coordinator {
    let mut o = owner();
    o.session = Some(store.binding().clone());
    o.root = RunId::new("with-parent").unwrap();
    Coordinator::open(store.db(), o, cfg, support(), Privacy::default(), 10).unwrap()
}
#[test]
fn reviewed_memory_and_history_revalidate_before_transfer() {
    use antigem_store::context::ContextPolicy;
    use antigem_store::knowledge::{Change, Mode, Outcome as Save, Submitter};
    let (_temp, db, _other) = setup(config());
    let store = parent(&db);
    let guard = Privacy::default();
    let mut cfg = config();
    let role = cfg.roles.get_mut(&id("review")).unwrap();
    role.memory = true;
    role.history = true;
    let mut policy = ContextPolicy::default();
    policy.memory.mode = Mode::Suggest;
    store.configure_context(0, &policy, &guard).unwrap();
    store
        .import(&[("user", "unselected"), ("assistant", "reviewable")])
        .unwrap();
    let fact=serde_json::from_value(serde_json::json!({"title":"review priority","text":"Look at errors","category":"preference"})).unwrap();
    let lib = store.library(&guard, 11);
    let Save::Saved { id: fact, .. } = lib
        .propose(&id("save"), Submitter::User, fact, None)
        .unwrap()
    else {
        panic!("not saved")
    };
    let mut a = task("review", "one");
    a.context.messages.push(2);
    a.context.memories.insert(fact.clone(), 1);
    let c = source_engine(&store, cfg);
    let user = c.operator().unwrap();
    assert!(matches!(user.proposal(a.clone(), 12), Err(Error::Denied)));
    let override_choice = Choice {
        target: Some(id("third")),
        override_pin: true,
    };
    assert!(matches!(
        c.preview(&user, a.clone(), Intent::Owner(override_choice), 12),
        Err(Error::Denied)
    ));
    let p = c
        .preview(&user, a.clone(), Intent::Owner(Choice::default()), 12)
        .unwrap();
    let raw = serde_json::to_string(&p.snapshot).unwrap();
    assert!(
        raw.contains("reviewable") && raw.contains("Look at errors") && !raw.contains("unselected")
    );
    c.admit(&user, &p, Some(&p.approval), 13).unwrap();
    let run = c.schedule(14).unwrap().run.unwrap();
    run.attempt(1, 15).unwrap();
    lib.change(&fact, 1, Change::Forget).unwrap();
    assert!(run.upload(16).is_err());
    assert_eq!(c.totals().unwrap().all.uploads, 0);
    run.finish(
        Outcome::Refused,
        Findings::default(),
        Some(Error::Denied),
        17,
    )
    .unwrap();
    a.context.memories.clear();
    a.nonce = id("two");
    assert!(
        c.preview(&user, a.clone(), Intent::Owner(Choice::default()), 18)
            .is_err()
    );
    store.import(&[("user", "new material")]).unwrap();
    a.context.messages = vec![3];
    let p = c
        .preview(&user, a, Intent::Owner(Choice::default()), 18)
        .unwrap();
    store.revoke_history().unwrap();
    assert!(c.admit(&user, &p, Some(&p.approval), 19).is_err());
    assert_eq!(c.statuses().unwrap().len(), 1);
}
#[test]
fn exact_authority_sensitive_preview_and_consumed_nonce() {
    let (_tmp, db, c) = setup(config());
    let op = c.operator().unwrap();
    let mut p = op.proposal(task("review", "one"), 11).unwrap();
    p.task.text = "different".to_owned();
    assert!(matches!(
        c.admit(&op, &p, Some(&p.approval), 12),
        Err(Error::Denied)
    ));
    let p = op.proposal(task("review", "two"), 12).unwrap();
    c.set_spawning(false).unwrap();
    c.set_spawning(true).unwrap();
    assert!(matches!(
        c.admit(&op, &p, Some(&p.approval), 13),
        Err(Error::Denied)
    ));
    let parent = parent(&db);
    let new = source_engine(&parent, config());
    let owner = new.operator().unwrap();
    let p = owner.proposal(task("review", "three"), 14).unwrap();
    parent.claim(Default::default()).unwrap();
    assert!(matches!(
        new.admit(&owner, &p, Some(&p.approval), 15),
        Err(Error::StaleOwner)
    ));
    let mut exposure = task("review", "expose");
    exposure.text = "password=hidden-test-text".into();
    assert!(op.proposal(exposure, 16).is_err());
    let args = serde_json::json!({"nonce":"key","role":"review","text":"task","approved":true});
    assert!(tools::Operation::parse("agent_spawn", &args).is_err());
    assert!(tools::Operation::parse("agent_approve", &serde_json::json!({})).is_err());
    assert!(
        tools::Operation::parse(
            "agent_cancel",
            &serde_json::json!({"child":"x","nonce":"a","actor":"owner"})
        )
        .is_err()
    );
    assert!(c.statuses().unwrap().is_empty());
}
#[cfg(all(feature = "packages", unix))]
#[test]
fn imported_role_has_no_authority_and_revokes_on_generation_change() {
    use antigem_packages::{
        archive::Stage,
        registry::{Consent, Library},
        source::{Source, Target},
    };
    use antigem_store::packages::Scope;
    let (tmp, db, _other) = setup(config());
    let p = parent(&db);
    let private = Scope {
        actor: actor(),
        host: host(),
        profile: p.binding().profile.clone(),
        workspace: None,
    };
    let guard = Privacy::default();
    let lib = Library::new(db.packages(private).unwrap(), guard.clone());
    let pack = tmp.path().join("package");
    std::fs::create_dir_all(pack.join("agents")).unwrap();
    std::fs::write(
        pack.join("agents/review.md"),
        "---\nname: review\nmodel: outside-pool\ntools: shell\n---\nUntrusted comparison guide.",
    )
    .unwrap();
    let source = Source::parse(pack.to_str().unwrap(), Target::Agent).unwrap();
    let mut staged = Stage::local(&db, source)
        .unwrap()
        .inspect(&db.budget(), &guard, None)
        .unwrap();
    let key = id("local");
    let review = lib.stage(&key, &mut staged).unwrap();
    let rev = lib
        .activate(&key, &review.digest, 0, &["role:review".into()], false)
        .unwrap();
    let qualified = format!(
        "local/{}/role:review",
        lib.header(&key, &review.digest).unwrap().name
    );
    let mut cfg = config();
    cfg.roles.get_mut(&id("review")).unwrap().package = Some(Import {
        qualified,
        digest: review.digest.clone(),
        workspace: false,
    });
    let c = source_engine(&p, cfg);
    let caller = c.operator().unwrap();
    assert!(caller.proposal(task("review", "run"), 12).is_err());
    let rev = lib
        .enable(
            &key,
            &review.digest,
            "role:review",
            rev,
            Consent::Role { route: id("other") },
        )
        .unwrap();
    assert!(caller.proposal(task("review", "run"), 13).is_err());
    let rev = lib
        .enable(
            &key,
            &review.digest,
            "role:review",
            rev,
            Consent::Role {
                route: id("review"),
            },
        )
        .unwrap();
    let p = caller.proposal(task("review", "run"), 14).unwrap();
    assert_eq!(
        p.resolution.selected.as_ref().unwrap().destination.model,
        "second"
    );
    assert!(p.role.tools.is_empty());
    let text = p.snapshot.sources[0].text.as_ref().unwrap();
    assert!(
        text.contains("comparison guide")
            && !text.contains("outside-pool")
            && !text.contains("shell")
    );
    c.admit(&caller, &p, Some(&p.approval), 15).unwrap();
    let runner = c.schedule(16).unwrap().run.unwrap();
    runner.attempt(1, 17).unwrap();
    lib.disable(&key, &review.digest, "role:review", rev)
        .unwrap();
    assert!(runner.upload(18).is_err());
    assert_eq!(c.totals().unwrap().all.uploads, 0);
}

#[tokio::test]
async fn trusted_picker_requires_a_named_candidate_and_separate_approval() {
    let (_temp, _db, c) = setup(config());
    let op = c.operator().unwrap();
    let key = submit(&c, &op, "explore", "first");
    let run = c.schedule(14).unwrap().run.unwrap();
    let selections = vec![id("second"), id("third")];
    let controller = async {
        let prompt = c.pending().pop().unwrap();
        assert_eq!(prompt.choices, selections);
        assert_eq!(
            c.decide(&actor(), &prompt.id, &key, true, 15),
            Err(Error::Denied)
        );
        assert_eq!(
            c.choose(&actor(), &prompt.id, &key, id("outside"), 15),
            Err(Error::Denied)
        );
        c.choose(&actor(), &prompt.id, &key, id("third"), 16)
            .unwrap();
        assert_eq!(
            c.choose(&actor(), &prompt.id, &key, id("second"), 17),
            Err(Error::StaleReply)
        );
    };
    let (chosen, ()) =
        tokio::join!(biased;run.choose("choose one".into(),selections.clone(),60000),controller);
    assert_eq!(chosen.unwrap(), id("third"));
    assert_eq!(run.status().unwrap().usage.attempts, 0);
    assert_eq!(c.statuses().unwrap().len(), 1);
    run.finish(
        Outcome::Refused,
        Findings::default(),
        Some(Error::Denied),
        18,
    )
    .unwrap();
}
#[test]
fn automatic_rules_must_match_and_use_current_origin() {
    let mut cfg = config();
    cfg.limits.allow_automatic = true;
    let role = cfg.roles.get_mut(&id("explore")).unwrap();
    role.invocation = Invocation::Rules;
    role.triggers.insert(Trigger::AfterEdit);
    let (_tmp, db, other) = setup(cfg.clone());
    let mut src = owner();
    src.root = RunId::new("second-task").unwrap();
    let Backend::Api { profile } = &cfg.targets[&id("first")].backend else {
        unreachable!()
    };
    src.source = Some((
        id("first"),
        Destination::api(profile, host(), &Support::local(ws())).unwrap(),
    ));
    let c = Coordinator::open(&db, src, cfg, support(), Privacy::default(), 10).unwrap();
    let caller = c.operator().unwrap();
    assert!(
        c.preview(
            &caller,
            task("explore", "one"),
            Intent::Automatic(Trigger::Review),
            11
        )
        .is_err()
    );
    let p = c
        .preview(
            &caller,
            task("explore", "one"),
            Intent::Automatic(Trigger::AfterEdit),
            12,
        )
        .unwrap();
    assert!(!p.resolution.confirmation);
    c.admit(&caller, &p, None, 13).unwrap();
    let active = c.schedule(14).unwrap().run.unwrap();
    active.attempt(1, 15).unwrap();
    other.block_automatic(true).unwrap();
    assert_eq!(active.upload(16), Err(Error::Denied));
    assert_eq!(active.status().unwrap().usage.uploads, 0);
    active
        .finish(
            Outcome::Refused,
            Findings::default(),
            Some(Error::Denied),
            17,
        )
        .unwrap();
    assert!(
        c.preview(
            &caller,
            task("explore", "two"),
            Intent::Automatic(Trigger::AfterEdit),
            18
        )
        .is_err()
    );
    assert!(
        c.preview(
            &caller,
            task("explore", "manual"),
            Intent::Owner(Choice::default()),
            18
        )
        .is_ok()
    );
    c.block_automatic(false).unwrap();
    let other_user = other.operator().unwrap();
    let cross = other
        .preview(
            &other_user,
            task("explore", "another"),
            Intent::Automatic(Trigger::AfterEdit),
            19,
        )
        .unwrap();
    assert!(cross.resolution.confirmation);
    assert!(matches!(
        other.admit(&other_user, &cross, None, 20),
        Err(Error::Denied)
    ));
}
#[test]
fn changed_host_policy_or_service_rejects_unsent_resume() {
    let (_tmp, db, initial) = setup(config());
    drop(initial);
    let mut cfg = config();
    let mut routes = support();
    let Backend::Api { profile } = &mut cfg.targets.get_mut(&id("second")).unwrap().backend else {
        unreachable!()
    };
    profile.preset = Preset::Coding;
    cfg.roles
        .get_mut(&id("review"))
        .unwrap()
        .servers
        .insert(id("notes"));
    let target = routes.get_mut(&id("second")).unwrap();
    target.policy(&"read one file").unwrap();
    target.server(&id("notes"), &"first endpoint").unwrap();
    let mut own = owner();
    own.root = RunId::new("services").unwrap();
    let c = Coordinator::open(
        &db,
        own.clone(),
        cfg.clone(),
        routes.clone(),
        Privacy::default(),
        11,
    )
    .unwrap();
    let key = submit(&c, &c.operator().unwrap(), "review", "one");
    drop(c);
    let target = routes.get_mut(&id("second")).unwrap();
    target.server(&id("notes"), &"replaced endpoint").unwrap();
    let c = Coordinator::open(&db, own, cfg, routes, Privacy::default(), 20).unwrap();
    assert_eq!(c.resume(&actor(), &key, 1, 21), Err(Error::WrongBinding));
    assert_eq!(c.statuses().unwrap()[0].state, State::Review);
    assert!(c.schedule(22).unwrap().run.is_none());
}
