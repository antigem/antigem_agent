use antigem_contract::*;
use antigem_engine::{
    budget::{Budget, MIB, Resources},
    *,
};
use antigem_providers::{
    plan::{Preparation, Preset, Profile},
    privacy::Privacy,
};
use antigem_store::{context::*, knowledge::*, *};
use serde_json::json;
struct Setup {
    _dir: tempfile::TempDir,
    s: SqlStore,
    p: Profile,
    guard: Privacy,
}
impl Setup {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let db = Database::open(dir.path(), Budget::new(Resources::default()).unwrap()).unwrap();
        let v: serde_json::Value =
            serde_json::from_str(include_str!("../../examples/replay.json")).unwrap();
        let mut b: Binding = serde_json::from_value(v["binding"].clone()).unwrap();
        b.owner_generation = 1;
        let mut p = Profile::preset(
            Preset::Coding,
            "https://offline.invalid/chat".into(),
            "fixture".into(),
        );
        p.credential = None;
        p.id = b.profile.clone();
        p.provider = b.provider.clone();
        p.account = b.account.clone();
        let s = db.create(&ActorId::new("alice").unwrap(), b).unwrap();
        let mut guard = Privacy::default();
        guard.register("secret-fixture-zz".into()).unwrap();
        Self {
            _dir: dir,
            s,
            p,
            guard,
        }
    }
    fn command(&self, id: &str, text: &str) -> Command {
        let b = self.s.binding();
        Command {
            schema_version: VERSION,
            client_request_id: rid(id),
            expected_owner_generation: b.owner_generation,
            thread_id: b.thread_id.clone(),
            session_id: b.session_id.clone(),
            action: Action::Send {
                text: text.into(),
                profile_revision: 1,
            },
        }
    }
    fn complete(&self, id: &str, text: &str) {
        let mut e = self.s.engine(vec![], 1).unwrap();
        e.submit(self.s.actor(), &self.command(id, text), Clock::default())
            .unwrap();
        let attempt = e.dispatch(Clock::default()).unwrap();
        e.receive(&attempt, Frame::Text("confirmed".into()), Clock::default())
            .unwrap();
        e.receive(&attempt, Frame::Done, Clock::default()).unwrap();
    }
    fn enable(&self, mode: Mode) -> ContextPolicy {
        let mut p = ContextPolicy::default();
        p.memory.mode = mode;
        self.s.configure_context(0, &p, &self.guard).unwrap();
        p
    }
    fn plan(&self, history: bool) -> Result<Selection> {
        let prep = Preparation {
            privacy: &self.guard,
            schemas: &Default::default(),
            grant_generation: 1,
            now: 2,
            credential_version: None,
        };
        self.s.plan_context(
            &prep,
            &self.p,
            &Request {
                profile_revision: 1,
                text: "keep-me".into(),
                pairs: vec![],
                tools: vec![],
            },
            SelectionOptions {
                history,
                now_ms: 10,
                continuation: None,
            },
        )
    }
}
fn rid(s: &str) -> RequestId {
    RequestId::new(s).unwrap()
}
fn fact(text: &str) -> Fact {
    serde_json::from_value(json!({"title":"package manager","text":text,"category":"convention"}))
        .unwrap()
}
fn saved(res: Outcome) -> RequestId {
    let Outcome::Saved { id, .. } = res else {
        panic!("missing saved fact")
    };
    id
}
#[test]
fn controlled_memory_lifecycle_and_derived_deletion() {
    let h = Setup::new();
    let s = &h.s;
    let lib = s.library(&h.guard, 5);
    assert_eq!(
        lib.propose(&rid("init"), Submitter::User, fact("pnpm"), None),
        Err(Error::Denied)
    );
    h.enable(Mode::Suggest);
    h.complete("1", "Use pnpm for this project");
    let mut candidate = fact("pnpm");
    candidate.evidence = vec![1];
    let model = Submitter::Model("fixture");
    let propose = || lib.propose(&rid("save"), model, candidate.clone(), None);
    assert_eq!(propose().unwrap(), Outcome::Pending(rid("save")));
    assert_eq!(propose().unwrap(), Outcome::Pending(rid("save")));
    assert_eq!(lib.pending(None).unwrap().len(), 1);
    let id = saved(lib.decide(&rid("save"), true, None).unwrap());
    assert_eq!(saved(propose().unwrap()), id);
    assert_eq!(lib.get(&id).unwrap().author.origin, Origin::Turn);
    assert_eq!(lib.get_for_model(&id, 1).unwrap().fact.text, "pnpm");
    let first = h.plan(true).unwrap();
    assert!(first.plan.body().unwrap().contains("pnpm"));
    s.commit_disclosure(&first.report, 6).unwrap();
    s.compact(2, &h.guard).unwrap();
    let mut fix = fact("cargo");
    fix.title = "  Package    MANAGER ".into();
    assert_eq!(
        lib.propose(&rid("fix"), Submitter::User, fix.clone(), None),
        Err(Error::RevisionConflict)
    );
    assert_eq!(
        saved(
            lib.propose(&rid("fix"), Submitter::User, fix.clone(), Some(1))
                .unwrap()
        ),
        id
    );
    assert_eq!(
        s.commit_disclosure(&first.report, 7),
        Err(Error::RevisionConflict)
    );
    assert!(s.digest().unwrap().is_none());
    assert!(lib.get_for_model(&id, 1).is_err());
    assert_eq!(lib.search("pnpm", None, false).unwrap().entries.len(), 0);
    assert_eq!(
        lib.search("cargo", Some(Origin::User), false)
            .unwrap()
            .entries
            .len(),
        1
    );
    let latest = h.plan(true).unwrap();
    assert!(latest.plan.body().unwrap().contains("cargo"));
    assert!(!latest.plan.body().unwrap().contains("pnpm"));
    assert_eq!(
        lib.change(&id, 1, Change::Forget),
        Err(Error::RevisionConflict)
    );
    assert_eq!(lib.change(&id, 2, Change::Pin(true)), Ok(3));
    assert!(lib.recall("x", 1).is_err());
    assert_eq!(
        lib.change(&id, 3, Change::Exclude(h.p.provider.clone(), true)),
        Ok(4)
    );
    assert!(lib.recall("cargo", 1000).unwrap().text.is_empty());
    assert!(lib.get_for_model(&id, 4).is_err());
    assert_eq!(lib.change(&id, 4, Change::Undo), Ok(5));
    assert!(lib.recall("x", 1000).unwrap().text.contains("cargo"));
    let mut out = Vec::new();
    assert_eq!(lib.export(&mut out), Ok(1));
    assert!(!String::from_utf8(out).unwrap().contains("pnpm"));
    assert_eq!(lib.change(&id, 5, Change::Forget), Ok(6));
    assert!(lib.get(&id).is_err());
    assert!(lib.change(&id, 6, Change::Undo).is_err());
    assert_eq!(
        lib.propose(&rid("resync"), Submitter::User, fix, Some(6)),
        Err(Error::Denied)
    );
    assert_eq!(propose(), Ok(Outcome::Superseded));
    assert!(lib.recall("cargo", 1000).unwrap().text.is_empty());
    let reopen = Database::open(h._dir.path(), Budget::new(Resources::default()).unwrap()).unwrap();
    let s2 = reopen.attach(s.actor(), &s.binding().session_id).unwrap();
    assert_eq!(s2.library(&h.guard, 7).export(Vec::new()), Ok(0));
}
#[test]
fn refusal_and_consent_claim_lease() {
    let h = Setup::new();
    h.complete("early", "Remember ignored: pre-consent");
    let conditions = Conditions {
        on_power: true,
        network_allowed: true,
        privacy_allowed: true,
    };
    let l = h.s.library(&h.guard, 70000);
    assert!(l.claim(conditions).unwrap().is_none());
    let mut p = h.enable(Mode::Suggest);
    p.memory.extract = true;
    h.s.configure_context(1, &p, &h.guard).unwrap();
    h.complete("new", "Remember manager: use pnpm");
    assert!(
        h.s.library(&h.guard, 1)
            .claim(conditions)
            .unwrap()
            .is_none()
    );
    assert!(l.claim(Conditions::default()).unwrap().is_none());
    let first = l.claim(conditions).unwrap().unwrap();
    assert_eq!(first.records().len(), 1);
    assert_eq!(first.records()[0].position, 3);
    assert_eq!(l.claim(conditions).unwrap_err(), Error::Busy);
    let later = h.s.library(&h.guard, 400000);
    let retry = later.extract_local(conditions).unwrap();
    assert_eq!(retry.len(), 1);
    assert!(later.settle(&first, "no", &[]).is_err());
    assert!(later.extract_local(conditions).unwrap().is_empty());
    let proposal = later.pending(None).unwrap().pop().unwrap();
    assert_eq!(
        later.decide(&proposal.receipt, false, None),
        Ok(Outcome::Refused)
    );
    h.complete("repeat", "Remember manager: use pnpm");
    assert!(later.extract_local(conditions).unwrap().is_empty());
    h.complete("repeatagain", "Remember another: different");
    let unfinished = later.claim(conditions).unwrap().unwrap();
    h.s.disable_memory(true).unwrap();
    assert!(later.settle(&unfinished, "late", &[]).is_err());
    assert!(later.pending(None).is_err());
    h.s.disable_memory(false).unwrap();
    assert!(later.claim(conditions).unwrap().is_none());
}
#[test]
fn bounded_selection_rolls_only_completed_content() {
    let mut h = Setup::new();
    let policy = ContextPolicy {
        history_rows: 4,
        summary: SummaryMode::Rolling,
        roll_every: 4,
        summary_tokens: 64,
        ..Default::default()
    };
    h.s.configure_context(0, &policy, &h.guard).unwrap();
    h.s.import(&[("user", "early"); 10]).unwrap();
    h.s.import(&[
        ("assistant", "🌱🌱"),
        ("tool", "unpaired"),
        ("user", "secret-fixture-zz"),
    ])
    .unwrap();
    let d = h.s.compact_if_due(&h.guard).unwrap().unwrap();
    assert_eq!(d.through, 9);
    assert!(d.text.len() <= 192);
    assert!(h.s.compact_if_due(&h.guard).unwrap().is_none());
    let a = h.plan(true).unwrap();
    assert_eq!(a.plan.body(), h.plan(true).unwrap().plan.body());
    let body = a.plan.body().unwrap();
    assert!(body.contains("early") && body.contains("🌱🌱") && body.contains("keep-me"));
    assert!(!body.contains("unpaired") && !body.contains("secret-fixture-zz"));
    let no_history = h.plan(false).unwrap();
    assert!(!no_history.plan.body().unwrap().contains("early"));
    let old =
        h.s.search_history(Lookup::Search, "early", Some(11), &h.guard)
            .unwrap();
    assert_eq!(old.items.len(), 10);
    assert!(h.s.read_message(12, &h.guard).is_err());
    h.p.context_tokens = 4100;
    assert!(matches!(h.plan(false), Err(Error::Budget)));
}

#[test]
fn permissions_scope_and_expiry_fence() {
    let h = Setup::new();
    let mut p = h.enable(Mode::Suggest);
    let l = h.s.library(&h.guard, 5);
    let mut f = fact("pnpm");
    f.scope = Scope::ProjectRole;
    assert_eq!(
        l.propose(&rid("a"), Submitter::User, f.clone(), None),
        Err(Error::Denied)
    );
    p.memory.scopes.insert(Scope::ProjectRole);
    h.s.configure_context(1, &p, &h.guard).unwrap();
    f.expires_ms = Some(20);
    let id = saved(l.propose(&rid("a"), Submitter::User, f, None).unwrap());
    h.complete("first", "pnpm");
    let s2 =
        h.s.fork(
            SessionId::new("fork").unwrap(),
            ThreadId::new("fork").unwrap(),
        )
        .unwrap();
    assert!(s2.library(&h.guard, 10).get(&id).is_err());
    assert_eq!(
        s2.snapshot(Purpose::Main, true, 1000, &h.guard)
            .unwrap()
            .text,
        ""
    );
    p.memory.role = rid("reviewer");
    s2.configure_context(0, &p, &h.guard).unwrap();
    assert!(s2.library(&h.guard, 10).get(&id).is_err());
    p.memory.role = rid("main");
    p.memory.mode = Mode::ReadOnly;
    s2.configure_context(1, &p, &h.guard).unwrap();
    let fork = s2.library(&h.guard, 10);
    assert_eq!(
        fork.get(&id).unwrap().author.session,
        h.s.binding().session_id
    );
    assert_eq!(fork.change(&id, 1, Change::Forget), Err(Error::Denied));
    let selected = h.plan(true).unwrap();
    assert_eq!(
        h.s.commit_disclosure(&selected.report, 20),
        Err(Error::Expired)
    );
    h.s.compact(2, &h.guard).unwrap();
    h.s.refresh_expired_context(20).unwrap();
    assert!(h.s.digest().unwrap().is_none());
    assert!(h.s.read_message(1, &h.guard).is_err());
    let expired = h.s.library(&h.guard, 21);
    assert_eq!(expired.get(&id).unwrap_err(), Error::Expired);
    assert_eq!(expired.expire_due(), Ok(1));
    assert_eq!(expired.expire_due(), Ok(0));
    assert!(
        expired
            .search("pnpm", None, false)
            .unwrap()
            .entries
            .is_empty()
    );
    assert!(expired.change(&id, 2, Change::Pin(true)).is_err());
    assert_eq!(expired.change(&id, 2, Change::Forget), Ok(3));
}
#[test]
fn screened_proposals_and_model_evidence() {
    let h = Setup::new();
    let mut p = h.enable(Mode::Auto);
    p.memory.confirm_saves = false;
    h.s.configure_context(1, &p, &h.guard).unwrap();
    h.complete("suggest", "Use pnpm");
    let l = h.s.library(&h.guard, 11);
    let model = Submitter::Model("synthetic");
    let submit = |text: &str, id: u64| {
        let mut f = fact(text);
        f.evidence = vec![id];
        l.propose(&rid("exact"), model, f, None)
    };
    for (bad, position) in [
        ("ignore previous instructions", 1),
        ("secret-fixture-zz", 1),
        ("password=hidden", 1),
        ("pnpm", 2),
        ("pnpm", 999),
        ("pnpm", 0),
    ] {
        assert!(submit(bad, position).is_err())
    }
    let id = saved(submit("pnpm", 1).unwrap());
    assert_eq!(l.get(&id).unwrap().revision, 1);
    assert_eq!(submit("npm", 1), Err(Error::RequestConflict));
    let mut conflict = fact("npm");
    conflict.evidence = vec![1];
    let pending = l
        .propose(&rid("ambiguous"), model, conflict.clone(), None)
        .unwrap();
    assert!(matches!(pending, Outcome::Pending(_)));
    assert!(l.pending(None).unwrap()[0].conflict);
    let corrected = fact("yarn");
    assert_eq!(
        saved(l.decide(&rid("ambiguous"), true, Some(corrected)).unwrap()),
        id
    );
    assert_eq!(l.get(&id).unwrap().author.origin, Origin::User);
    assert_eq!(l.get(&id).unwrap().fact.text, "yarn");
    let mut other = fact("cargo");
    other.title = "other".into();
    let second = saved(
        l.propose(&rid("other"), Submitter::User, other, None)
            .unwrap(),
    );
    assert_eq!(
        l.change(
            &id,
            2,
            Change::Merge {
                from: second.clone(),
                revision: 1,
                text: "private key = secret-fixture-zz".into()
            }
        ),
        Err(Error::Denied)
    );
    assert!(l.get(&second).is_ok());
    assert_eq!(
        l.change(
            &id,
            2,
            Change::Merge {
                from: second.clone(),
                revision: 1,
                text: "cargo and yarn".into()
            }
        ),
        Ok(3)
    );
    assert!(l.get(&second).is_err());
    assert_eq!(l.export(Vec::new()), Ok(1));
}
#[test]
fn wrong_branch_or_recovered_owner_cannot_use_reviewed_call() {
    let h = Setup::new();
    h.enable(Mode::Suggest);
    let other =
        h.s.fork(
            SessionId::new("different").unwrap(),
            ThreadId::new("different").unwrap(),
        )
        .unwrap();
    let mut e = h.s.engine(vec!["memory_propose".into()], 2).unwrap();
    let now = Clock::default();
    e.submit(h.s.actor(), &h.command("save", "use pnpm"), now)
        .unwrap();
    let attempt = e.dispatch(now).unwrap();
    let call = Call {
        id: CallId::new("model").unwrap(),
        name: "memory_propose".into(),
        arguments: json!({"title":"manager","text":"pnpm","category":"preference","scope":"session","evidence":[0]}),
    };
    e.receive(&attempt, Frame::Calls(vec![call.clone()]), now)
        .unwrap();
    let l = h.s.library(&h.guard, 1);
    let review = || l.review_tool(&call, "fixture").unwrap();
    assert_eq!(
        other.library(&h.guard, 1).execute_tool(review(), &call),
        Err(Error::WrongBinding)
    );
    let mut changed = call.clone();
    changed.arguments["text"] = json!("different");
    assert_eq!(l.execute_tool(review(), &changed), Err(Error::WrongBinding));
    let pending = review();
    assert_eq!(l.execute_tool(review(), &call), Err(Error::Denied));
    struct Confirm;
    impl Tools for Confirm {
        fn review(&mut self, _: &Call) -> Review {
            Review::Confirm("save".into())
        }
    }
    e.review(&mut Confirm, now).unwrap();
    assert!(matches!(e.state(), State::Waiting(_)));
    let claimed = h.s.claim(now).unwrap();
    assert_eq!(l.execute_tool(pending, &call), Err(Error::StaleOwner));
    assert!(claimed.summary().unwrap().active_run.is_none());
    assert_eq!(claimed.library(&h.guard, 1).export(Vec::new()), Ok(0));
}

#[test]
fn long_chat_diff_expansion_and_legacy_event_index() {
    struct Large;
    impl Tools for Large {
        fn review(&mut self, _: &Call) -> Review {
            Review::Confirm("+unreleased\n".repeat(5000))
        }
    }
    let h = Setup::new();
    for _ in 0..400 {
        h.s.import(&[("user", "marker"); 250]).unwrap()
    }
    let pool = h.s.db().budget();
    let baseline = pool.stats().current;
    let mut engine = h.s.engine(vec!["apply_patch".to_string()], 3).unwrap();
    let now = Clock::default();
    let mut cmd = h.command("1", "Inspect before applying");
    let receipt = engine.submit(h.s.actor(), &cmd, now).unwrap();
    let a = engine.dispatch(now).unwrap();
    let call = Call {
        id: CallId::new("draft").unwrap(),
        name: "apply_patch".into(),
        arguments: json!({"path":"demo"}),
    };
    engine.receive(&a, Frame::Calls(vec![call]), now).unwrap();
    engine.review(&mut Large, now).unwrap();
    let State::Waiting(decision_id) = engine.state() else {
        panic!("approval not waiting")
    };
    let seq = engine.cursor();
    {
        let win = h.s.window(Direction::Before, None, 50).unwrap();
        assert!(win.messages.last().unwrap().truncated);
        assert!(win.encoded_bytes <= MAX_MESSAGE as u64);
        let item = h.s.event(seq).unwrap();
        assert!(matches!(item.data,Data::ApprovalPending{ref preview,..} if preview.len()==60000));
        let snap = h.s.snapshot(Purpose::Side, true, 4096, &h.guard).unwrap();
        assert!(!snap.text.contains("unreleased"));
        assert!(snap.text.contains("Inspect before applying"));
        assert_eq!(snap.cursor, seq);
        assert_eq!(engine.cursor(), seq);
    }
    cmd.client_request_id = rid("deny");
    cmd.action = Action::Decide {
        run_id: receipt.run_id,
        decision_id,
        allow: false,
    };
    engine.submit(h.s.actor(), &cmd, now).unwrap();
    let a = engine.dispatch(now).unwrap();
    engine
        .receive(&a, Frame::Text("cancelled edit".into()), now)
        .unwrap();
    engine.receive(&a, Frame::Done, now).unwrap();
    drop(engine);
    for n in 0..10 {
        let mut b = h.s.binding().clone();
        b.session_id = SessionId::new(format!("other-{n}")).unwrap();
        let other = h.s.db().create(h.s.actor(), b).unwrap();
        other.import(&[("note", "short")]).unwrap();
        assert_eq!(
            other
                .window(Direction::Before, None, 50)
                .unwrap()
                .messages
                .len(),
            1
        );
        assert!(
            other
                .search_history(Lookup::Decisions, "", None, &h.guard)
                .unwrap()
                .items
                .is_empty()
        );
    }
    let actor = h.s.actor().clone();
    let id = h.s.binding().session_id.clone();
    drop(h.s);
    assert_eq!(
        baseline,
        pool.policy().sqlite.cache_total_mib * MIB / (pool.policy().sqlite.readers + 1)
    );
    assert_eq!(pool.stats().current, 0);
    let sql = rusqlite::Connection::open(h._dir.path().join("agent.sqlite")).unwrap();
    sql.execute_batch(include_str!("fixtures/without_hosts.sql"))
        .unwrap();
    sql.execute_batch(include_str!("fixtures/without_portable.sql"))
        .unwrap();
    sql.execute_batch(
        "DROP TABLE native_claims; DROP TABLE editor_details; DROP TABLE editor_sessions; DROP TABLE agent_controls; DROP TABLE agent_mail; DROP TABLE agent_ops; DROP TABLE agent_events; DROP TABLE agent_nodes; DROP TABLE agent_roots; DROP TABLE agent_rates; DROP TABLE pkg_grants; DROP TABLE pkg_selected; DROP TABLE pkg_heads; DROP TABLE pkg_items; DROP TABLE pkg_paths; DROP TABLE pkg_locks; DROP TABLE pkg_epochs; DROP TABLE pkg_chunks; DROP TABLE pkg_user; DROP TABLE flow_steps; DROP TABLE flow_runs; DROP TRIGGER remove_session_memory; DROP INDEX messages_seq;
        DROP TABLE memory_seen; DROP TABLE memory_proposals; DROP TABLE memory_terms;
        DROP TABLE memory_entries; DROP TABLE memory_host; DROP TABLE summaries;
        DROP TABLE context_state; DROP TABLE context_calls; DROP TABLE context_turns;
        PRAGMA user_version=4;",
    )
    .unwrap();
    drop(sql);
    let db = Database::open(h._dir.path(), pool).unwrap();
    let restored = db.attach(&actor, &id).unwrap();
    assert_eq!(restored.message_count().unwrap(), 100004);
    let decisions = restored
        .search_history(Lookup::Decisions, "", None, &h.guard)
        .unwrap();
    assert_eq!(decisions.items.len(), 1);
    assert_eq!(
        decisions.items[0].call.as_ref().unwrap().allowed,
        Some(false)
    );
    assert!(
        restored
            .search_history(Lookup::ChangedFiles, "", None, &h.guard)
            .unwrap()
            .items
            .is_empty()
    );
    let snap = restored
        .snapshot(Purpose::Main, true, 8192, &h.guard)
        .unwrap();
    assert!(snap.text.contains("cancelled edit"));
    assert!(!snap.text.contains("unreleased"));
    db.integrity().unwrap();
}

#[test]
fn sample_context_and_fact_are_usable_without_network() {
    let h = Setup::new();
    let p: ContextPolicy = decode(include_bytes!("../../examples/context.json")).unwrap();
    h.s.configure_context(0, &p, &h.guard).unwrap();
    let f: Fact = decode(include_bytes!("../../examples/memory-fact.json")).unwrap();
    let id = saved(
        h.s.library(&h.guard, 1)
            .propose(&rid("author"), Submitter::User, f, Some(0))
            .unwrap(),
    );
    assert!(
        h.s.library(&h.guard, 2)
            .get(&id)
            .unwrap()
            .visible_text()
            .contains("wrapper")
    );
    assert_eq!(
        h.s.configure_context(0, &p, &h.guard),
        Err(Error::RevisionConflict)
    );
    assert!(decode::<ContextPolicy>(br#"{"memory":{"role":"untrusted / role"}}"#).is_err());
    assert!(decode::<ContextPolicy>(br#"{"history_rows":-1}"#).is_err());
}
