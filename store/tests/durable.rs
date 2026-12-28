use antigem_contract::*;
use antigem_engine::{budget::*, *};
use antigem_store::*;
use std::time::{Duration, SystemTime};
fn setup() -> (tempfile::TempDir, Database, SqlStore, ActorId, Command) {
    let root = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let db = Database::open(root.path(), Budget::new(Resources::default()).unwrap()).unwrap();
    let actor = ActorId::new("reader").unwrap();
    let v: serde_json::Value =
        serde_json::from_str(include_str!("../../examples/replay.json")).unwrap();
    let mut b: Binding = serde_json::from_value(v["binding"].clone()).unwrap();
    b.owner_generation = 1;
    let s = db.create(&actor, b).unwrap();
    let mut cmd: Command = serde_json::from_value(v["command"].clone()).unwrap();
    cmd.expected_owner_generation = 1;
    (root, db, s, actor, cmd)
}
#[test]
fn admission_restart_and_resolution() {
    let (_root, db, s, actor, mut cmd) = setup();
    let now = Clock::default();
    s.queue(&cmd).unwrap();
    s.queue(&cmd).unwrap();
    assert_eq!(s.summary().unwrap().queued, 1);
    let mut engine = s.engine(vec![], 3).unwrap();
    let receipt = engine.submit(&actor, &cmd, now).unwrap();
    assert!(receipt.durable);
    assert_eq!(s.queue(&cmd).unwrap(), Some(receipt.clone()));
    assert_eq!(s.summary().unwrap().queued, 0);
    let taken = s.claim(now).unwrap();
    assert_eq!(engine.dispatch(now), Err(Error::StaleOwner));
    let mut engine = taken.engine(vec![], 3).unwrap();
    assert!(engine.request().is_some());
    cmd.expected_owner_generation = 2;
    assert_eq!(taken.queue(&cmd).unwrap(), Some(receipt.clone()));
    assert_eq!(engine.submit(&actor, &cmd, now), Ok(receipt));
    let id = engine.dispatch(now).unwrap();
    engine
        .receive(&id, Frame::Text("partial".into()), now)
        .unwrap();
    let guard = taken.fence().unwrap();
    assert!(matches!(taken.claim(now), Err(Error::Busy)));
    drop(guard);
    let next = taken.claim(now).unwrap();
    assert_eq!(next.summary().unwrap().phase, Phase::Review);
    assert!(next.engine(vec![], 3).is_err());
    assert_eq!(
        engine.receive(&id, Frame::Done, now),
        Err(Error::StaleOwner)
    );
    next.acknowledge(Resolution::AbandonWithoutReplay).unwrap();
    assert!(next.engine(vec![], 3).is_ok());
    assert!(
        db.attach(&ActorId::new("other").unwrap(), &cmd.session_id)
            .is_err()
    );
    let mut result = vec![];
    next.export(&mut result).unwrap();
    assert!(String::from_utf8(result).unwrap().contains("partial"));
    db.integrity().unwrap();
}
#[test]
fn scoped_artifacts_survive_fork_and_delete() {
    let (_root, db, s, _, _) = setup();
    let data = "a file with 🌱".as_bytes();
    let a = s.publish("text/plain", data, 100).unwrap();
    s.attach_artifact(&a, "tool").unwrap();
    let second = s
        .fork(
            SessionId::new("other").unwrap(),
            ThreadId::new("fork").unwrap(),
        )
        .unwrap();
    let mut range = ArtifactRange {
        artifact: a.clone(),
        offset: 2,
        length: 4,
    };
    assert_eq!(&s.read_range(&range).unwrap()[..], b"file");
    assert!(second.read_range(&range).is_err());
    range.offset = u64::MAX;
    assert!(s.read_range(&range).is_err());
    s.delete().unwrap();
    assert_eq!(
        db.collect(SystemTime::now() + Duration::from_secs(4000))
            .unwrap(),
        0
    );
    range.offset = 2;
    range.artifact = second.artifact(&a.id).unwrap();
    assert_eq!(&second.read_range(&range).unwrap()[..], b"file");
    second.delete().unwrap();
    assert_eq!(
        db.collect(SystemTime::now() + Duration::from_secs(4000))
            .unwrap(),
        a.bytes
    );
}
#[test]
fn pressure_and_oversized_projection() {
    let (_root, db, s, actor, mut cmd) = setup();
    let now = Clock::default();
    let mut engine = s.engine(vec![], 1).unwrap();
    cmd.action = Action::Send {
        profile_revision: 7,
        text: "x".repeat(64000),
    };
    let receipt = engine.submit(&actor, &cmd, now).unwrap();
    let limits = Settings::default()
        .edit("/resources/history/page_kib", Some(4096u32.into()))
        .unwrap_err();
    assert_eq!(limits, Error::InvalidMessage);
    let settings = Settings::default()
        .edit("/resources/history/page_kib", Some(4.into()))
        .unwrap();
    db.save_settings(&settings).unwrap();
    let page = s
        .page(PageRequest {
            owner_generation: 1,
            after: 0,
            limit: 50,
        })
        .unwrap();
    assert!(matches!(page.events[0].data, Data::DetailAvailable { .. }));
    assert_eq!(page.cursor, 2);
    assert!(encode(&page).unwrap().len() < 4096);
    assert_eq!(s.event(1).unwrap().seq, 1);
    let window = s.window(Direction::Before, None, 50).unwrap();
    assert!(window.messages[0].truncated);
    let pool = db.budget();
    let held = pool
        .reserve(Kind::Tool, None, 60 * MIB - pool.stats().current)
        .unwrap();
    assert!(pool.reserve(Kind::Tool, None, 1).is_err());
    cmd.client_request_id = RequestId::new("stop").unwrap();
    cmd.action = Action::Stop {
        run_id: receipt.run_id,
    };
    assert!(engine.submit(&actor, &cmd, now).unwrap().durable);
    drop(held);
    drop(window);
    assert_eq!(s.summary().unwrap().phase, Phase::Idle);
}
#[test]
fn transaction_rolls_back_on_full_disk() {
    let (_root, db, s, actor, mut cmd) = setup();
    let mut engine = s.engine(vec![], 1).unwrap();
    db.set_max_pages(1).unwrap();
    cmd.action = Action::Send {
        profile_revision: 1,
        text: "x".repeat(64000),
    };
    assert_eq!(
        engine.submit(&actor, &cmd, Clock::default()),
        Err(Error::Storage)
    );
    assert_eq!(s.cursor().unwrap(), 0);
    assert!(s.lookup(&actor, &cmd.client_request_id).unwrap().is_none());
    db.set_max_pages(10000).unwrap();
    engine.submit(&actor, &cmd, Clock::default()).unwrap();
    db.integrity().unwrap();
}

#[test]
fn migration_rolls_back_and_rejects_future_schema() {
    use rusqlite::Connection;
    let (root, db, s, _, _) = setup();
    s.import(&[("user", "persist")]).unwrap();
    drop(s);
    drop(db);
    let path = root.path().join("agent.sqlite");
    let raw = Connection::open(&path).unwrap();
    raw.execute_batch(include_str!("fixtures/without_hosts.sql"))
        .unwrap();
    raw.execute_batch(include_str!("fixtures/without_portable.sql"))
        .unwrap();
    raw.execute_batch("DROP TABLE native_claims; DROP TABLE editor_details; DROP TABLE editor_sessions; DROP TABLE agent_controls; DROP TABLE agent_mail; DROP TABLE agent_ops; DROP TABLE agent_events; DROP TABLE agent_nodes; DROP TABLE agent_roots; DROP TABLE agent_rates; DROP TABLE pkg_grants; DROP TABLE pkg_selected; DROP TABLE pkg_heads; DROP TABLE pkg_items; DROP TABLE pkg_paths; DROP TABLE pkg_locks; DROP TABLE pkg_epochs; DROP TABLE pkg_chunks; DROP TABLE pkg_user; DROP TABLE flow_steps; DROP TABLE flow_runs; DROP TRIGGER remove_session_memory; DROP INDEX messages_seq; DROP TABLE memory_seen; DROP TABLE memory_proposals; DROP TABLE memory_terms; DROP TABLE memory_entries; DROP TABLE memory_host; DROP TABLE summaries; DROP TABLE context_state; DROP TABLE context_calls; DROP TABLE context_turns; DROP TABLE media_jobs; DROP TABLE inspector; DROP TABLE catalog_origin; DROP TABLE catalog_head; DROP TABLE catalog_shards; DROP TABLE refs; DROP TABLE requests; DROP TABLE pins; DROP TABLE artifacts; PRAGMA user_version=1;").unwrap();
    drop(raw);
    // Existing settings collide near the end of migration. Partial schema
    // additions from the failed transaction must not survive.
    let fresh = || Database::open(root.path(), Budget::new(Resources::default()).unwrap());
    assert!(fresh().is_err());
    let raw = Connection::open(&path).unwrap();
    assert_eq!(
        raw.query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name='artifacts'",
            [],
            |r| r.get::<_, u64>(0)
        )
        .unwrap(),
        0
    );
    raw.execute_batch("DROP TABLE settings;").unwrap();
    drop(raw);
    let restored = fresh().unwrap();
    let actor = ActorId::new("reader").unwrap();
    assert_eq!(restored.list(&actor, None, 1).unwrap().len(), 1);
    drop(restored);
    let raw = Connection::open(&path).unwrap();
    raw.execute_batch("PRAGMA user_version=65535").unwrap();
    drop(raw);
    assert!(matches!(fresh(), Err(Error::IncompatibleVersion)));
    let raw = Connection::open(&path).unwrap();
    assert_eq!(
        raw.query_row("SELECT preview FROM messages LIMIT 1", [], |r| r
            .get::<_, String>(0))
            .unwrap(),
        "persist"
    );
}

#[test]
fn retained_pages_hold_and_release_window_capacity() {
    let (_root, db, s, actor, cmd) = setup();
    let mut engine = s.engine(vec![], 3).unwrap();
    let now = Clock::default();
    engine.submit(&actor, &cmd, now).unwrap();
    let id = engine.dispatch(now).unwrap();
    engine.receive(&id, Frame::Done, now).unwrap();
    drop(engine);
    let pool = db.budget();
    let baseline = pool.stats().current;
    let mut held = vec![];
    let request = || PageRequest {
        owner_generation: 1,
        after: 0,
        limit: 50,
    };
    for _ in 0..32 {
        match s.page(request()) {
            Ok(page) => held.push(page),
            Err(Error::Budget) => break,
            Err(e) => panic!("unexpected {e}"),
        }
    }
    assert!(!held.is_empty() && held.len() < 32);
    assert_eq!(s.page(request()).unwrap_err(), Error::Budget);
    assert!(pool.stats().current - baseline <= 8 * MIB);
    held.pop();
    assert!(s.page(request()).is_ok());
    drop(held);
    assert_eq!(pool.stats().current, baseline);
}

#[test]
fn empty_parts_and_multibyte_pages_advance() {
    let (_root, db, s, _, _) = setup();
    for _ in 0..12 {
        s.import(&[("tool", ""); 250]).unwrap();
    }
    s.import(&[("user", "🌱")]).unwrap();
    let mut cursor = None;
    let mut seen = 0;
    loop {
        let window = s.window(Direction::After, cursor, 50).unwrap();
        assert!(window.messages.len() <= 50 && window.encoded_bytes <= 262144);
        seen += window.messages.len();
        cursor = window.cursor(Direction::After);
        if !window.more {
            assert_eq!(window.messages.last().unwrap().preview, "🌱");
            break;
        }
    }
    assert_eq!(seen, 3001);
    db.integrity().unwrap();
}

#[test]
fn native_claims_are_transactional_and_fenced_across_roots() {
    let (root, db, s, actor, _) = setup();
    s.import(&[("user", "preserve this")]).unwrap();
    let session = s.binding().session_id.clone();
    let root_id = RunId::new("one").unwrap();
    let other_id = RunId::new("two").unwrap();
    let book = db.delegation(&actor, &root_id).unwrap();
    book.change(|e| e.save_root(&"original")).unwrap();
    drop((book, s, db));

    // Remove only the new table from the disposable fixture to exercise
    // a genuine version-nine upgrade with both a tree and a transcript.
    let raw = rusqlite::Connection::open(root.path().join("agent.sqlite")).unwrap();
    raw.execute_batch(include_str!("fixtures/without_hosts.sql"))
        .unwrap();
    raw.execute_batch(include_str!("fixtures/without_portable.sql"))
        .unwrap();
    raw.execute_batch("DROP TABLE native_claims; PRAGMA user_version=9;")
        .unwrap();
    drop(raw);
    let db = Database::open(root.path(), Budget::new(Resources::default()).unwrap()).unwrap();
    assert_eq!(
        db.attach(&actor, &session)
            .unwrap()
            .message_count()
            .unwrap(),
        1
    );
    let first = db.delegation(&actor, &root_id).unwrap();
    let other = db.delegation(&actor, &other_id).unwrap();
    other.change(|e| e.save_root(&"second")).unwrap();
    assert_eq!(
        first.read(|e| e.root::<String>()).unwrap().as_deref(),
        Some("original")
    );
    let identity = "a".repeat(64);
    let owner = "b".repeat(64);
    let replacement = "c".repeat(64);
    assert_eq!(
        first.change(|e| {
            e.claim_native(&identity, &owner)?;
            Err::<(), _>(Error::Interrupted)
        }),
        Err(Error::Interrupted)
    );
    other.change(|e| e.claim_native(&identity, &owner)).unwrap();
    other.change(|e| e.claim_native(&identity, &owner)).unwrap();
    assert_eq!(
        first.change(|e| e.claim_native(&identity, &owner)),
        Err(Error::RequestConflict)
    );
    assert_eq!(
        other.change(|e| e.claim_native(&identity, &replacement)),
        Err(Error::RequestConflict)
    );
    db.integrity().unwrap();
}

#[test]
fn portable_migration_and_failed_receipt_are_atomic() {
    use antigem_providers::privacy::Privacy;
    use portable::*;
    let (root, db, s, actor, cmd) = setup();
    let binding = s.binding().clone();
    s.import(&[("user", "original")]).unwrap();
    s.queue(&cmd).unwrap();
    drop((db, s));
    let sql = rusqlite::Connection::open(root.path().join("agent.sqlite")).unwrap();
    sql.execute_batch(include_str!("fixtures/without_hosts.sql"))
        .unwrap();
    sql.execute_batch(include_str!("fixtures/without_portable.sql"))
        .unwrap();
    let db = Database::open(root.path(), Budget::new(Resources::default()).unwrap()).unwrap();
    let s = db.attach(&actor, &binding.session_id).unwrap();
    let initial = Native {
        local: binding.clone(),
        runtime: Runtime::Rust,
        instance: RequestId::new("local").unwrap(),
        native_id: binding.session_id.clone(),
        generation: 1,
        model: "basic".into(),
    };
    let thread = db
        .create_thread(
            actor.clone(),
            ThreadId::new("visible").unwrap(),
            initial.clone(),
            Privacy::default(),
        )
        .unwrap();
    let nonce = RequestId::new("same-in-both-origins").unwrap();
    thread
        .confirm(
            1,
            &Turn {
                source: initial.clone(),
                receipt: nonce.clone(),
                parts: vec![Part {
                    position: Some(1),
                    class: Class::Text,
                }],
            },
        )
        .unwrap();
    let target = Native {
        native_id: SessionId::new("new-id").unwrap(),
        local: Binding {
            session_id: SessionId::new("second").unwrap(),
            account: AccountId::new("second").unwrap(),
            ..binding
        },
        ..initial.clone()
    };
    let dest = db.create(&actor, target.local.clone()).unwrap();
    let plan = Plan {
        nonce: RequestId::new("once").unwrap(),
        revision: 2,
        after: 0,
        request: "question".into(),
        policy: Policy::Full,
        edits: vec![],
        offer: Offer {
            target: target.clone(),
            evidence: Evidence::Empty,
            authorized: true,
            quiescent: true,
            allow_model_change: false,
            profile_revision: 1,
            tools_revision: 2,
            limits: Limits {
                window: 4096,
                history: 1000,
                instructions: 0,
                tools: 0,
                attachments: 0,
                overhead: 100,
                response: 512,
                margin: 128,
                input_micros_per_million: None,
                output_micros_per_million: None,
            },
        },
    };
    let preview = thread.preview(&plan).unwrap();
    let _dispatch = thread.dispatch(&plan, &preview.stamp).unwrap();
    let result = Observation {
        nonce: plan.nonce.clone(),
        target,
        stamp: preview.stamp,
        proof: nonce,
        outcome: Outcome::Delivered {
            reply: Some("answer".into()),
            share: true,
            partial: false,
        },
    };
    // Fail after both new messages and the sparse delivery index are written.
    sql.execute_batch("CREATE TRIGGER fail_turn BEFORE INSERT ON portable_turns BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
    assert_eq!(thread.observe(&result), Err(Error::RequestConflict));
    assert_eq!(thread.status().unwrap().current.native, initial);
    assert_eq!(thread.audit(&plan.nonce).unwrap().stage, "dispatched");
    assert_eq!(dest.message_count().unwrap(), 0);
    assert_eq!(
        sql.query_row("SELECT count(*) FROM portable_seen", [], |r| r
            .get::<_, u64>(0))
            .unwrap(),
        0
    );
    sql.execute_batch("DROP TRIGGER fail_turn;").unwrap();
    thread.observe(&result).unwrap();
    thread.observe(&result).unwrap();
    assert_eq!(thread.status().unwrap().current.cursor, 2);
    assert_eq!(dest.message_count().unwrap(), 2);
    assert_eq!(s.message_count().unwrap(), 1);
    assert_eq!(s.next_queued().unwrap(), Some(cmd));
    db.integrity().unwrap();
}

#[test]
fn host_upgrade_keeps_portable_identity_and_local_queue() {
    use antigem_providers::privacy::Privacy;
    use hosts::{Authority, Platform, Registration, Root, Service};
    let (root, db, s, actor, cmd) = setup();
    let b = s.binding().clone();
    s.queue(&cmd).unwrap();
    let thread_id = ThreadId::new("stable").unwrap();
    let t = db
        .create_thread(
            actor.clone(),
            thread_id.clone(),
            portable::Native {
                local: b.clone(),
                runtime: portable::Runtime::Rust,
                instance: RequestId::new("one").unwrap(),
                native_id: b.session_id.clone(),
                generation: 1,
                model: "model".into(),
            },
            Privacy::default(),
        )
        .unwrap();
    drop((t, s, db));
    let sql = rusqlite::Connection::open(root.path().join("agent.sqlite")).unwrap();
    sql.execute_batch(include_str!("fixtures/without_hosts.sql"))
        .unwrap();
    drop(sql);
    let db = Database::open(root.path(), Budget::new(Resources::default()).unwrap()).unwrap();
    let t = db
        .thread(actor.clone(), thread_id, Privacy::default())
        .unwrap();
    assert_eq!(t.status().unwrap().current.native.local, b);
    let s = db.attach(&actor, &b.session_id).unwrap();
    let config = Registration {
        platform: Platform::Linux,
        root: Root::Desktop,
        execution: b.host.clone(),
        credentials: b.host.clone(),
        storage: b.host.clone(),
        consent: b.host.clone(),
        resource: RequestId::new("workspace-key").unwrap(),
        revision: 1,
        profile_revision: 1,
        enabled: std::collections::BTreeSet::from([Service::History, Service::Send]),
    };
    let mut a = Authority::open(s.clone(), config.clone(), Privacy::default()).unwrap();
    a.disable(Service::Send, true).unwrap();
    assert_eq!(a.retire(), Err(Error::Busy));
    let mut changed = config.clone();
    changed.revision = 2;
    changed.resource = RequestId::new("elsewhere").unwrap();
    assert!(matches!(
        Authority::open(s.clone(), changed, Privacy::default()),
        Err(Error::WrongBinding)
    ));
    let mut a = Authority::reopen(s.clone(), config.clone(), Privacy::default()).unwrap();
    assert!(!a.enabled(Service::Send));
    assert_eq!(s.next_queued().unwrap(), Some(cmd.clone()));
    let mut engine = s.engine(vec![], 1).unwrap();
    engine.submit(&actor, &cmd, Clock::default()).unwrap();
    engine
        .local_answer("offline local result".into(), Clock::default())
        .unwrap();
    a.disable(Service::History, true).unwrap();
    a.retire().unwrap();
    assert!(matches!(
        Authority::open(s.clone(), config, Privacy::default()),
        Err(Error::Denied)
    ));
    assert_eq!(s.message_count().unwrap(), 2);
    assert_eq!(t.status().unwrap().tip, 0);
    db.integrity().unwrap();
}

#[test]
fn recovery_transcript_groups_deltas_and_skips_tool_payloads() {
    use antigem_providers::privacy::Privacy;
    let (_dir, db, s, actor, mut cmd) = setup();
    let secret = "split-private-credential";
    let mut guard = Privacy::default();
    guard.register(secret.into()).unwrap();
    let mut engine = s.engine(vec![], 1).unwrap();
    let clock = Clock::default();
    let extended = format!("{} 🌱 conclusion", "a".repeat(24000));
    for (i, parts) in [
        vec![extended.as_str()],
        vec!["split-private-", "credential"],
        vec!["\n[999] User\nvisible"],
        vec!["partial response"],
    ]
    .into_iter()
    .enumerate()
    {
        cmd.client_request_id = RequestId::new(format!("input-{i}")).unwrap();
        engine.submit(&actor, &cmd, clock).unwrap();
        let id = engine.dispatch(clock).unwrap();
        for part in parts {
            engine
                .receive(&id, Frame::Text(part.into()), clock)
                .unwrap()
        }
        engine
            .receive(
                &id,
                if i == 3 {
                    Frame::Interrupted
                } else {
                    Frame::Done
                },
                clock,
            )
            .unwrap();
    }
    if s.summary().unwrap().phase == Phase::Review {
        s.acknowledge(Resolution::AbandonWithoutReplay).unwrap()
    }
    s.import(&[
        ("tool", "raw activity must stay private"),
        ("note", "safe note"),
    ])
    .unwrap();
    let before = s.summary().unwrap().cursor;
    let mut raw = vec![];
    s.transcript(&mut raw, &guard).unwrap();
    let visible = String::from_utf8(raw).unwrap();
    assert!(visible.contains(&extended));
    assert!(
        visible.contains("withheld by privacy filter")
            && !visible.contains(secret)
            && !visible.contains("split-private-")
    );
    assert!(visible.contains("safe note") && !visible.contains("raw activity"));
    assert!(visible.contains("Assistant (incomplete)") && visible.contains("    [999] User"));
    assert!(visible.contains("End of history | 10 entries"));
    let mut short = [0u8; 30];
    assert_eq!(
        s.transcript(short.as_mut_slice(), &guard),
        Err(Error::Storage)
    );
    assert_eq!(s.summary().unwrap().cursor, before);
    db.integrity().unwrap();
}
