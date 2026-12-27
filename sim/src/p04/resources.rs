use super::*;
use antigem_native::http::{Notice, TurnObserver};
use antigem_providers::recovery::{Class, Delivery, Failure, Operation, Policy};
use antigem_providers::{
    plan::{Preparation, Preset as ProfilePreset, Profile, Source, SourceKind},
    privacy::Privacy,
};
use std::{
    io::Cursor,
    sync::{Arc, Barrier},
    time::{Duration, Instant, SystemTime},
};

pub(super) fn capacity(o: &mut Observed) -> Check {
    let pool = Budget::new(Resources::default()).unwrap();
    let ordinary = pool.reserve(Kind::Cache, None, 59 * MIB).unwrap();
    let barrier = Arc::new(Barrier::new(3));
    let mut winners = vec![];
    for _ in 0..2 {
        let p = pool.clone();
        let b = barrier.clone();
        winners.push(std::thread::spawn(move || {
            b.wait();
            p.reserve(Kind::Request, None, MIB)
        }))
    }
    barrier.wait();
    let mut won: Vec<_> = winners
        .into_iter()
        .filter_map(|h| h.join().unwrap().ok())
        .collect();
    o.check(
        won.len() == 1 && pool.stats().current == 60 * MIB,
        "only one winner",
    )?;
    let winner = won.pop().unwrap();
    let clone = winner.clone();
    drop(winner);
    o.check(
        pool.stats().current == 60 * MIB && pool.reserve(Kind::Request, None, 2 * MIB).is_err(),
        "failed growth retains old backing",
    )?;
    drop(ordinary);
    o.check(pool.stats().current == MIB, "shared backing counted once")?;
    drop(clone);
    o.check(
        pool.stats().current == 0 && pool.stats().peak == 60 * MIB,
        "last drop releases capacity",
    )?;
    o.metrics = json!(pool.stats());
    Ok(())
}
pub(super) fn reload(o: &mut Observed) -> Check {
    let pool = Budget::new(Resources::default()).unwrap();
    let active = pool.reserve(Kind::Stream, None, 50 * MIB).unwrap();
    pool.reload(Resources::preset(Preset::Compact)).unwrap();
    o.check(
        pool.stats().pending && pool.reserve(Kind::Cache, None, 100).is_err(),
        "pending lower bound stops growth",
    )?;
    let control = pool.reserve(Kind::Control, None, 4096);
    // A decrease must never revoke the already committed control reserve.
    o.check(control.is_ok(), "protected control while draining")?;
    drop(control);
    drop(active);
    o.check(
        !pool.stats().pending && pool.stats().current == 0,
        "drained",
    )?;
    for (path, v) in [
        ("budget_mib", json!(-1)),
        ("budget_mib", json!(u64::MAX)),
        ("history/page_events", json!(51)),
        ("trim_start_percent", json!(10)),
        ("control_reserve_mib", json!(60)),
        ("unknown", json!(1)),
        ("provider/chunk_kib", json!(0)),
    ] {
        let result = Settings::default().edit(&format!("/resources/{path}"), Some(v));
        o.check(
            result.is_err() && pool.policy().preset == Preset::Compact,
            "invalid override leaves policy intact",
        )?;
    }
    let disabled = Settings::default()
        .edit("/resources/history/prefetch_pages", Some(json!(0)))
        .unwrap();
    o.check(
        disabled.resolve().unwrap().history.prefetch_pages == 0
            && disabled
                .edit("/resources/history", None)
                .unwrap()
                .resolve()
                .unwrap()
                == Resources::default(),
        "disable and reset",
    )?;
    pool.reload(Resources::default()).unwrap();
    o.metrics = json!(pool.stats());
    o.check(pool.policy().budget_mib == 64, "restored balanced")
}
pub(super) fn pressure(root: &Path, o: &mut Observed) -> Check {
    struct Approver;
    impl antigem_engine::Tools for Approver {
        fn review(&mut self, _: &Call) -> Review {
            Review::Confirm("synthetic write".into())
        }
    }
    let s = open(root);
    let pool = s.budget();
    let mut engine = s.engine(vec!["edit".into()], 2).unwrap();
    let cmd = command(&s, "start");
    let now = Clock::default();
    let receipt = engine.submit(&actor(), &cmd, now).unwrap();
    let id = engine.dispatch(now).unwrap();
    engine
        .receive(
            &id,
            Frame::Calls(vec![Call {
                id: CallId::new("proposal").unwrap(),
                name: "edit".into(),
                arguments: json!({}),
            }]),
            now,
        )
        .unwrap();
    engine.review(&mut Approver, now).unwrap();
    o.requests = 1;
    let active = pool
        .reserve(Kind::Cache, None, 60 * MIB - pool.stats().current)
        .unwrap();
    o.check(
        matches!(engine.state(), State::Waiting(_)) && pool.reserve(Kind::Tool, None, MIB).is_err(),
        "approval survives pressure",
    )?;
    let stopped = engine
        .submit(
            &actor(),
            &Command {
                action: Action::Stop {
                    run_id: receipt.run_id,
                },
                client_request_id: RequestId::new("stop").unwrap(),
                ..cmd
            },
            now,
        )
        .unwrap();
    o.check(
        stopped.durable
            && matches!(s.event(stopped.cursor).unwrap().data, Data::Cancelled {})
            && pool.stats().peak <= 64 * MIB,
        "terminal receipt preserved",
    )?;
    drop(active);
    drop(engine);
    drop(s);
    o.metrics = json!(pool.stats());
    o.check(pool.stats().current == 0, "no retained leases")
}
pub(super) fn slow(root: &Path, o: &mut Observed) -> Check {
    let s = open(root);
    let pool = s.budget();
    let mut engine = s.engine(vec![], 2).unwrap();
    let mut clock = Clock::default();
    let mut observer = TurnObserver::default();
    let first = engine.subscribe();
    engine
        .submit(&actor(), &command(&s, "start"), clock)
        .unwrap();
    observer
        .apply(
            &mut engine,
            &Notice::Started {
                attempt: AttemptId::new("test").unwrap(),
                number: 1,
            },
            clock,
        )
        .unwrap();
    let started = Instant::now();
    for n in 0..8192 {
        let text = format!("{n:08}{}", "🌱".repeat(30));
        clock.advance(1);
        observer
            .apply(&mut engine, &Notice::Frame(Frame::Text(text)), clock)
            .unwrap();
        if n == 4095 {
            o.check(first.try_iter().count() == 1, "bounded display wakeup")?;
        }
    }
    drop(first);
    let last = engine.subscribe();
    observer
        .apply(&mut engine, &Notice::Frame(Frame::Done), clock)
        .unwrap();
    o.requests = 1;
    o.check(last.try_iter().count() == 1, "reattach receipt")?;
    let mut cursor = 0;
    let mut count = 0;
    let mut bytes = 0;
    let mut terminal = 0;
    loop {
        let page = s
            .page(PageRequest {
                after: cursor,
                owner_generation: 1,
                limit: 50,
            })
            .unwrap();
        if page.events.len() > 50 || encode(&page).is_err() {
            return Err("unbounded page".into());
        }
        for event in page.events {
            if event.data.terminal() {
                terminal += 1;
            }
            if let Data::TextDelta { text } = event.data {
                bytes += text.len();
                for block in text.as_bytes().chunks(128) {
                    if block.len() != 128 || block[..8] != *format!("{count:08}").as_bytes() {
                        return Err("text loss".into());
                    }
                    count += 1;
                }
            }
        }
        cursor = page.cursor;
        if !page.more {
            break;
        }
    }
    o.check(
        terminal == 1 && count == 8192 && bytes == 1 << 20 && cursor < 100,
        "1 MiB stream, first and last, coalesced snapshots",
    )?;
    let elapsed = started.elapsed().as_micros() as u64;
    let large = "z".repeat(900000);
    let wire = format!(
        "data: {}\n\ndata: [DONE]\n\n",
        json!({"choices":[{"delta":{"content":large},"finish_reason":"stop"}]})
    );
    let mut d = antigem_providers::chat::Decoder::new(true, 1 << 20, Privacy::default());
    let mut emitted = 0;
    for piece in wire.as_bytes().chunks(4093) {
        for frame in d
            .feed(piece)
            .map_err(|e| format!("large event {e}"))?
            .frames
        {
            if let Frame::Text(t) = frame {
                if t.len() > 32768 {
                    return Err("oversize delta".into());
                }
                emitted += t.len();
            }
        }
    }
    let complete = d.finish().map_err(|_| "large frame terminal")?;
    for frame in &complete.frames {
        if let Frame::Text(t) = frame {
            if t.len() > 32768 {
                return Err("oversize final delta".into());
            }
            emitted += t.len();
        }
    }
    o.check(
        matches!(complete.frames.last(), Some(Frame::Done)) && emitted == 900000,
        "large SSE split into bounded events",
    )?;
    o.metrics = json!({"bytes":bytes,"inputFrames":count,"events":cursor,"elapsedUs":elapsed,"inputFramesPerSecond":8_192_000_000_u64/elapsed.max(1),"pool":pool.stats()});
    Ok(())
}
pub(super) fn history(root: &Path, o: &mut Observed) -> Check {
    let s = open(root);
    let start = Instant::now();
    for batch in 0..400 {
        let labels: Vec<_> = (1..=250)
            .map(|i| format!("sample {:06}", batch * 250 + i))
            .collect();
        s.import(
            &labels
                .iter()
                .map(|v| ("user", v.as_str()))
                .collect::<Vec<_>>(),
        )
        .unwrap();
    }
    let pool = s.budget();
    let mut viewer = Viewer::default();
    for i in 1..=10 {
        let c = s
            .db()
            .create(&actor(), binding(&format!("side-{i}")))
            .unwrap();
        c.import(&[("user", "one")]).unwrap();
        viewer.open(&c).unwrap();
    }
    let tail = viewer.open(&s).unwrap();
    o.check(
        tail.messages[49].position == 100000,
        "tail seek after switches",
    )?;
    let mut after = None;
    let mut expected = 1;
    loop {
        let page = s.window(Direction::After, after, 50).unwrap();
        if page.encoded_bytes > MAX_MESSAGE as u64 || page.messages.len() > 50 {
            return Err("window size".into());
        }
        for item in &page.messages {
            if item.position != expected || item.preview != format!("sample {expected:06}") {
                return Err("message order".into());
            }
            expected += 1;
        }
        after = page.cursor(Direction::After);
        if !page.more {
            break;
        }
    }
    pool.pressure();
    viewer.trim(&pool);
    o.check(
        expected == 100001 && viewer.windows() == 1,
        "100K complete, cold pages evicted",
    )?;
    let mut export = std::io::sink();
    s.export(&mut export).unwrap();
    let fork = s
        .fork(
            SessionId::new("backup").unwrap(),
            ThreadId::new("other").unwrap(),
        )
        .unwrap();
    o.check(
        fork.message_count().unwrap() == 100000,
        "bounded fork and export",
    )?;
    fork.delete().unwrap();
    o.metrics = json!({"messages":100000,"elapsedUs":start.elapsed().as_micros() as u64,"pool":pool.stats()});
    Ok(())
}
pub(super) fn spool(root: &Path, o: &mut Observed) -> Check {
    let s = open(root);
    let failed = s.publish("text/plain", std::io::repeat(1).take(200000), 100000);
    o.check(failed == Err(Error::Budget), "spool quota refuses overflow")?;
    let orphan = root.join("vault/blob-00000000000000000000000000000000.partial");
    fs::write(&orphan, b"orphan").unwrap();
    let a = s
        .publish("text/plain", Cursor::new(b"committed"), 100)
        .unwrap();
    s.attach_artifact(&a, "tool").unwrap();
    drop(s);
    let db = Database::open(&root.join("vault"), Budget::process()).unwrap();
    let s = db
        .attach(&actor(), &SessionId::new("main").unwrap())
        .unwrap();
    o.check(
        db.collect(SystemTime::now() + Duration::from_secs(4000))
            .unwrap()
            == 6
            && !orphan.exists(),
        "reclaim only abandoned file",
    )?;
    let bytes = s
        .read_range(&ArtifactRange {
            artifact: a,
            offset: 0,
            length: 9,
        })
        .unwrap();
    o.check(&bytes[..] == b"committed", "protected committed artifact")
}
pub(super) fn huge(root: &Path, o: &mut Observed) -> Check {
    let s = open(root);
    let pool = s.budget();
    let settings = Settings::default()
        .edit("/resources/disk/total_spool_mib", Some(json!(768)))
        .unwrap();
    s.db().save_settings(&settings).unwrap();
    for (size, tag, role) in [(100 * MIB, 0x41, "user"), (500 * MIB, 0x42, "tool")] {
        let a = s
            .publish("text/plain", std::io::repeat(tag).take(size), size)
            .map_err(|e| format!("large artifact {e}"))?;
        s.attach_artifact(&a, role).unwrap();
        for offset in [0, size / 2, size - 37] {
            let bytes = s
                .read_range(&ArtifactRange {
                    artifact: a.clone(),
                    offset,
                    length: 37,
                })
                .unwrap();
            o.check(
                bytes.len() == 37 && bytes.iter().all(|&b| b == tag),
                "exact artifact range",
            )?;
        }
    }
    s.import(&[("assistant", "next")]).unwrap();
    let page = s.window(Direction::After, None, 3).unwrap();
    o.check(
        page.messages[0].truncated
            && page.messages[1].truncated
            && page.messages[2].preview == "next",
        "cursor advances across large body",
    )?;
    let raw = vec![0; MAX_MESSAGE + 1];
    o.check(
        decode::<Command>(&raw) == Err(Error::TooLarge),
        "large envelope refused",
    )?;
    o.metrics = json!({"logicalBytes":600*MIB,"pool":pool.stats(),"diskBytes":s.db().disk_bytes().unwrap()});
    o.check(pool.stats().peak < 64 * MIB, "bounded references")
}
pub(super) fn copy(root: &Path, o: &mut Observed) -> Check {
    let s = open(root);
    let pool = s.budget();
    let mut p = Profile::preset(
        ProfilePreset::Coding,
        "https://fixture.invalid/chat".into(),
        "example".into(),
    );
    p.context_tokens = 1_000_000;
    p.credential = None;
    p.sources.push(Source {
        id: "context".into(),
        kind: SourceKind::History,
        enabled: true,
        required: true,
        revision: 1,
        text: Some("segment".repeat(160000)),
    });
    let mut plan = Preparation {
        privacy: &Privacy::default(),
        schemas: &Default::default(),
        grant_generation: 1,
        now: 0,
        credential_version: None,
    }
    .prepare_for(
        &p,
        &Request {
            text: "next".into(),
            profile_revision: 1,
            tools: vec![],
            pairs: vec![],
        },
        &pool,
        Some(&s.binding().session_id),
    )
    .unwrap();
    let approved = plan.body().unwrap().as_bytes().to_vec();
    s.db().spool(&mut plan).unwrap();
    o.check(plan.body().is_none(), "large request on private spool")?;
    let mut op = Operation::new(
        Policy {
            jitter_percent: 0,
            ..Default::default()
        },
        0,
        2,
        37,
    )
    .unwrap();
    op.start(0).unwrap();
    let mut sent = vec![];
    plan.payload().copy(&mut sent).unwrap();
    o.check(sent == approved, "same bytes after spill")?;
    op.failure(Failure::new(Class::Network, Delivery::Unsent), 0);
    op.start(1000).unwrap();
    sent.clear();
    let retry = plan.clone();
    retry.payload().copy(&mut sent).unwrap();
    op.cancel();
    o.check(
        sent == approved && op.next_wake().is_none() && op.attempts() == 2,
        "stable retry and cancellation",
    )?;
    let size = sent.len();
    drop(plan);
    drop(retry);
    drop(s);
    o.metrics = json!({"bytes":size,"pool":pool.stats()});
    o.check(pool.stats().current == 0, "request released")
}

pub(super) fn disk(root: &Path, o: &mut Observed) -> Check {
    let s = open(root);
    let mut cmd = command(&s, "submission");
    cmd.action = Action::Send {
        profile_revision: 7,
        text: "q".repeat(64000),
    };
    let now = Clock::default();
    s.import(&[("user", "saved history")]).unwrap();
    let mut engine = s.engine(vec![], 2).unwrap();
    s.db().set_max_pages(1).unwrap();
    o.check(
        engine.submit(&actor(), &cmd, now) == Err(Error::Storage)
            && s.cursor().unwrap() == 0
            && s.lookup(&actor(), &cmd.client_request_id)
                .unwrap()
                .is_none(),
        "real SQLite full rollback",
    )?;
    s.db().set_max_pages(65536).unwrap();
    let receipt = engine.submit(&actor(), &cmd, now).unwrap();
    drop(s);
    drop(engine);
    let file = root.join("vault/agent.sqlite");
    let raw = rusqlite::Connection::open(file).unwrap();
    raw.execute_batch(
        "DROP INDEX sessions_actor; CREATE INDEX sessions_actor ON sessions(generation);",
    )
    .unwrap();
    drop(raw);
    let db = Database::open(&root.join("vault"), Budget::process()).unwrap();
    db.rebuild_indexes().unwrap();
    let old = db
        .attach(&actor(), &SessionId::new("main").unwrap())
        .unwrap();
    let item = old.window(Direction::After, None, 1).unwrap();
    o.check(
        item.messages[0].preview == "saved history"
            && old
                .lookup(&actor(), &cmd.client_request_id)
                .unwrap()
                .unwrap()
                .1
                == receipt,
        "index rebuild preserves history and pending work",
    )?;
    o.metrics = json!({"pool":db.budget().stats(),"diskBytes":db.disk_bytes().unwrap()});
    Ok(())
}
