use super::*;

pub(super) fn stream(root: &Path, seed: u64, o: &mut Observed) -> Check {
    let (s, _, mut a) = create(root, "desktop", Platform::Linux);
    let phone = database(root, "phone");
    let d = directory(&phone);
    let mut c = connect(&mut a, 1);
    let mut v = viewer(&c);
    select(&d, 0, Target::Linked(&v));
    for i in 0..12 {
        if i == 7 {
            turn(&s, i, &["private-link-", "canary-7189"])
        } else {
            turn(&s, i, &["reviewed answer"])
        }
    }
    let end = s.summary().unwrap().cursor;
    let base = Budget::process().stats().current;
    let mut stalled = vec![];
    for n in 0..16 {
        let g = allow(
            &a,
            &c,
            &format!("slow-{n}"),
            Operation::History { after: 0 },
        );
        let mut sub = a.subscribe(g, NOW).unwrap();
        let bytes = a.pull(&mut sub, NOW).unwrap().unwrap().to_vec();
        for _ in 0..5 {
            assert_eq!(a.pull(&mut sub, NOW).unwrap().unwrap(), &bytes)
        }
        stalled.push(sub);
    }
    let extra = allow(&a, &c, "more", Operation::History { after: 0 });
    assert!(matches!(a.subscribe(extra, NOW), Err(Error::Busy)));
    let retained = Budget::process().stats().current - base;
    assert!(retained <= 4 * MIB);
    let g = allow(&a, &c, "job", process());
    let ready = ready(&mut a, g);
    let call = a.dispatch(ready, NOW).unwrap();
    let signal = a.enter(&call, NOW).unwrap().stop;
    let pool = Budget::process();
    let policy = pool.policy();
    let stats = pool.stats();
    let remaining =
        (policy.budget_mib - policy.control_reserve_mib) * MIB - (stats.current - stats.control);
    let held = pool
        .reserve(antigem_engine::budget::Kind::Cache, None, remaining)
        .unwrap();
    let data = frame(&c, "not-control", send());
    assert_eq!(
        a.review(&c, &data.bytes().unwrap(), NOW).unwrap_err(),
        Error::Budget
    );
    let stop = allow(&a, &c, "stop", Operation::Cancel { request: id("job") });
    let duplicate = allow(&a, &c, "again", Operation::Cancel { request: id("job") });
    let third = frame(&c, "overflow", Operation::Cancel { request: id("job") });
    assert_eq!(
        a.review(&c, &third.bytes().unwrap(), NOW).unwrap_err(),
        Error::Busy
    );
    drop(duplicate);
    a.control(stop, NOW).unwrap();
    assert!(signal.cancelled());
    assert!(
        a.finish(call, Completion::ConfirmedStopped, None, NOW)
            .is_err()
    );
    drop((stalled, held));
    o.check(
        Budget::process().stats().current == base,
        "16 stalled readers bounded, 17th refused, control cancelled work at zero ordinary capacity",
    )?;
    let mut pages = 0;
    let mut seen = 0;
    let mut complete = 0;
    let mut withheld = 0;
    let mut partition = false;
    let mut sub = a
        .subscribe(allow(&a, &c, "page", Operation::History { after: 0 }), NOW)
        .unwrap();
    while let Some(body) = a.pull(&mut sub, NOW).unwrap().map(|b| b.to_vec()) {
        assert!(body.len() <= CHUNK && !String::from_utf8_lossy(&body).contains("private-link"));
        let mut bad: HostPage = decode(&body).unwrap();
        bad.entries[0].seq += 1;
        assert_eq!(
            d.consume(&v, sub.id(), &encode(&bad).unwrap(), &safe(), |_| panic!()),
            Err(Error::CursorGap)
        );
        assert_eq!(
            d.consume(&v, sub.id(), &body, &safe(), |_| Err(Error::Interrupted)),
            Err(Error::Interrupted)
        );
        let ack = d
            .consume(&v, sub.id(), &body, &safe(), |entries| {
                for e in entries {
                    seen += 1;
                    assert_eq!(e.seq, seen);
                    if e.update == Update::Completed {
                        assert_eq!(e.prompt, Some(format!("question {complete}")));
                        if e.reply.is_none() {
                            withheld += 1
                        } else {
                            assert_eq!(e.reply.as_deref(), Some("reviewed answer"))
                        }
                        complete += 1;
                    } else {
                        assert!(e.reply.is_none() && e.prompt.is_none())
                    }
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(
            d.consume(&v, sub.id(), &body, &safe(), |_| panic!())
                .unwrap(),
            ack
        );
        let mut forged = ack.clone();
        forged.through += 1;
        assert_eq!(a.ack(&mut sub, &forged, NOW), Err(Error::CursorGap));
        assert_eq!(a.pull(&mut sub, NOW).unwrap().unwrap(), body);
        pages += 1;
        if !partition && pages == (seed % 3 + 1) {
            partition = true;
            a.disconnect(&c).unwrap();
            d.connectivity(&v, false).unwrap();
            assert!(a.pull(&mut sub, NOW).is_err());
            assert_eq!(
                d.consume(&v, sub.id(), &body, &safe(), |_| panic!()),
                Err(Error::Unavailable)
            );
            c = connect(&mut a, 2);
            v = viewer(&c);
            d.connectivity(&v, true).unwrap();
            let saved = directory(&phone).current().unwrap().after;
            let grant = allow(&a, &c, "resume", Operation::History { after: saved });
            sub = a.subscribe(grant, NOW).unwrap();
            assert_eq!(
                d.consume(&v, sub.id(), &body, &safe(), |_| panic!()),
                Err(Error::WrongBinding)
            );
            continue;
        }
        a.ack(&mut sub, &ack, NOW).unwrap();
        a.ack(&mut sub, &ack, NOW).unwrap();
    }
    assert!(
        partition
            && seen == end
            && complete == 12
            && withheld == 1
            && d.current().unwrap().after == end
    );
    let g = allow(&a, &c, "revoke", Operation::History { after: 0 });
    let mut sub = a.subscribe(g, NOW).unwrap();
    assert!(a.pull(&mut sub, NOW).unwrap().is_some());
    s.revoke_history().unwrap();
    assert_eq!(a.pull(&mut sub, NOW), Err(Error::RevisionConflict));
    o.metrics = json!({"releasedBytes":retained,"pages":pages,"events":seen,"completed":complete,"privateOmissions":withheld,"reconnectAfterPage":seed%3+1});
    o.check(true,"reordered events refused, lost ack reoffered once, cursor resumed on a fresh grant and a split secret stayed private")
}

pub(super) fn migrate(root: &Path, o: &mut Observed) -> Check {
    let phone = database(root, "phone");
    let local = phone.create(&owner(), binding("phone")).unwrap();
    turn(&local, 0, &["standalone"]);
    let d = directory(&phone);
    select(&d, 0, Target::Standalone(&local));
    let (desktop, spec, mut a) = create(root, "desktop", Platform::Linux);
    let (server, _, mut b) = create(root, "server", Platform::HeadlessLinux);
    turn(&desktop, 1, &["desktop history"]);
    turn(&server, 2, &["server history"]);
    let c = connect(&mut a, 1);
    let v = viewer(&c);
    let c2 = connect(&mut b, 1);
    let second = viewer(&c2);
    let staged = d.stage(1, Target::Linked(&v)).unwrap();
    assert_eq!(
        d.select(Target::Linked(&second), &staged, staged.stamp()),
        Err(Error::Denied)
    );
    assert_eq!(d.current().unwrap().version, 1);
    assert_eq!(
        d.select(Target::Linked(&v), &staged, staged.stamp())
            .unwrap(),
        2
    );
    assert!(d.stage(2, Target::Linked(&second)).is_err());
    let f = frame(&v, "original", process());
    d.sending(&v, &f).unwrap();
    let g = grant(&a, &c, &f, NOW);
    let t = ready(&mut a, g);
    let work = a.dispatch(t, NOW).unwrap();
    let stop = a.enter(&work, NOW).unwrap().stop;
    drop(a);
    assert!(stop.cancelled());
    d.connectivity(&v, false).unwrap();
    assert_eq!(
        d.stage(2, Target::Linked(&second)).unwrap_err(),
        Error::DeliveryUnknown
    );
    assert!(
        d.received(
            &second,
            &HostReceipt {
                request: id("original"),
                owner_generation: 1,
                operation: "spoof".into(),
                digest: "spoof".into(),
                stage: Stage::Committed
            }
        )
        .is_err()
    );
    let desktop = desktop.claim(clock()).unwrap();
    let mut a = active(&desktop, &spec);
    let c = connect(&mut a, 2);
    let (origin, receipt) = a.outstanding().unwrap().unwrap();
    assert_eq!(receipt.stage, Stage::Review);
    let g = allow(&a, &c, "replacement", process());
    assert_eq!(a.begin(g, NOW).unwrap_err(), Error::DeliveryUnknown);
    assert!(d.recover_receipt(&second, &receipt).is_err());
    assert_eq!(
        d.recover_receipt(&viewer(&c), &receipt),
        Err(Error::DeliveryUnknown)
    );
    a.reconcile(&origin, &receipt, Completion::ConfirmedStopped)
        .unwrap();
    let g = allow(
        &a,
        &c,
        "check",
        Operation::Inspect {
            request: id("original"),
        },
    );
    let receipt = a.control(g, NOW).unwrap();
    d.recover_receipt(&viewer(&c), &receipt).unwrap();
    let reviewed = d.stage(2, Target::Linked(&second)).unwrap();
    assert_eq!(
        d.select(Target::Linked(&second), &reviewed, "stale"),
        Err(Error::Denied)
    );
    d.select(Target::Linked(&second), &reviewed, reviewed.stamp())
        .unwrap();
    assert!(matches!(
        d.previous(1).unwrap().location,
        Location::Standalone(_)
    ));
    assert_eq!(d.previous(2).unwrap().after, 0);
    assert_eq!(d.current().unwrap().version, 3);
    assert!(d.sending(&v, &f).is_err());
    assert_eq!(
        b.review(&c2, &f.bytes().unwrap(), NOW).unwrap_err(),
        Error::WrongBinding
    );
    d.connectivity(&second, false).unwrap();
    select(&d, 3, Target::Standalone(&local));
    let d = directory(&phone);
    assert_eq!(d.current().unwrap().version, 4);
    for (store, expected) in [
        (&local, "standalone"),
        (&desktop, "desktop history"),
        (&server, "server history"),
    ] {
        assert_eq!(store.message_count().unwrap(), 2);
        assert_eq!(store.read_message(2, &safe()).unwrap().excerpt, expected);
    }
    o.check(true,"three installations reused the same local session ID with independent histories, interrupted migration and explicit return")
}

pub(super) fn ownership(root: &Path, o: &mut Observed) -> Check {
    use antigem_store::portable::{self as p, Native, Runtime};
    let (s, spec, mut a) = create(root, "chroot", Platform::Chroot);
    assert!(matches!(
        Authority::open(s.clone(), spec.clone(), safe()),
        Err(Error::Busy)
    ));
    let c = connect(&mut a, 1);
    let initial = Native {
        local: s.binding().clone(),
        runtime: Runtime::Rust,
        instance: id("service"),
        native_id: SessionId::new("initial").unwrap(),
        generation: 1,
        model: "local".into(),
    };
    let thread = s
        .db()
        .create_thread(
            owner(),
            ThreadId::new("overlay").unwrap(),
            initial.clone(),
            safe(),
        )
        .unwrap();
    let plan = p::Plan {
        revision: 1,
        nonce: id("switch"),
        after: 0,
        request: "continue".into(),
        policy: p::Policy::Full,
        edits: vec![],
        offer: p::Offer {
            target: initial.clone(),
            authorized: true,
            quiescent: true,
            allow_model_change: false,
            evidence: p::Evidence::Live { through: 0 },
            profile_revision: 1,
            tools_revision: 1,
            limits: p::Limits {
                window: 8000,
                history: 1000,
                instructions: 300,
                tools: 200,
                attachments: 0,
                overhead: 1024,
                response: 512,
                margin: 128,
                input_micros_per_million: None,
                output_micros_per_million: None,
            },
        },
    };
    let preview = thread.preview(&plan).unwrap();
    let g = allow(&a, &c, "execute", process());
    let t = ready(&mut a, g);
    assert_eq!(
        thread.dispatch(&plan, &preview.stamp).unwrap_err(),
        Error::Busy
    );
    let call = a.dispatch(t, NOW).unwrap();
    a.enter(&call, NOW).unwrap();
    a.finish(call, Completion::Unknown, None, NOW).unwrap();
    assert_eq!(
        thread.dispatch(&plan, &preview.stamp).unwrap_err(),
        Error::Busy
    );
    let (scope, receipt) = a.outstanding().unwrap().unwrap();
    a.reconcile(&scope, &receipt, Completion::Rejected).unwrap();
    thread.dispatch(&plan, &preview.stamp).unwrap();
    let g = allow(&a, &c, "during-handoff", process());
    assert_eq!(a.begin(g, NOW).unwrap_err(), Error::RequestConflict);
    thread
        .observe(&p::Observation {
            nonce: plan.nonce.clone(),
            target: initial,
            proof: id("declined"),
            stamp: preview.stamp,
            outcome: p::Outcome::Rejected,
        })
        .unwrap();
    let g = allow(&a, &c, "unsent", process());
    let _ticket = ready(&mut a, g);
    drop(a);
    let mut a = active(&s, &spec);
    let c = connect(&mut a, 2);
    let g = allow(
        &a,
        &c,
        "verify",
        Operation::Inspect {
            request: id("unsent"),
        },
    );
    assert_eq!(a.control(g, NOW).unwrap().stage, Stage::Cancelled);
    let g = allow(&a, &c, "missing", process());
    let ticket = ready(&mut a, g);
    assert_eq!(
        a.availability(&id("substituted"), true),
        Err(Error::WrongBinding)
    );
    assert!(a.dispatch(ticket, NOW).is_err());
    assert_eq!(a.connect(peer("phone", 3)), Err(Error::Unavailable));
    let mut edited = spec.clone();
    edited.profile_revision = 8;
    drop(a);
    assert!(matches!(
        Authority::open(s.clone(), edited, safe()),
        Err(Error::RevisionConflict)
    ));
    o.check(thread.status().unwrap().tip==0 && s.message_count().unwrap()==0,
        "portable and linked work mutually fenced, closed owner retired unsent work and replacement resource was unavailable")
}

pub(super) fn crash(root: &Path, seed: u64, o: &mut Observed) -> Check {
    let mut points = ["prepared", "issued", "applied", "recorded"];
    points.rotate_left((seed % 4) as usize);
    for point in points {
        o.schedule.push(point.into());
        let path = root.join(point);
        fs::create_dir(&path).unwrap();
        fs::write(path.join("isolated-link-host"), point).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .current_dir(&path)
            .arg("--host-exit")
            .env_clear()
            .env("HOME", &path)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(86));
        assert!(output.stdout.is_empty());
        let db = database(&path, "desktop");
        let s = db.attach(&owner(), &binding("desktop").session_id).unwrap();
        let spec = config("desktop", Platform::Linux);
        let mut a = active(&s, &spec);
        let installed = path.join("only-effect").is_file();
        assert_eq!(installed, matches!(point, "applied" | "recorded"));
        if installed {
            o.writes += 1
        }
        let c = connect(&mut a, 2);
        let g = allow(&a, &c, "once", process());
        let Start::Recorded(old) = a.begin(g, NOW).unwrap() else {
            panic!("retry after owner exit")
        };
        match point {
            "recorded" => assert_eq!(old.stage, Stage::Committed),
            "prepared" => assert_eq!(old.stage, Stage::Cancelled),
            _ => {
                assert_eq!(old.stage, Stage::Review);
                let (scope, h) = a.outstanding().unwrap().unwrap();
                let mut forged = h.clone();
                forged.digest = "false".into();
                assert!(a.reconcile(&scope, &forged, Completion::Applied).is_err());
                a.reconcile(
                    &scope,
                    &h,
                    if installed {
                        Completion::Applied
                    } else {
                        Completion::Rejected
                    },
                )
                .unwrap();
            }
        }
        assert!(a.outstanding().unwrap().is_none());
        assert_eq!(path.join("only-effect").is_file(), installed);
        db.integrity().unwrap();
    }
    o.check(o.writes==2,"four abrupt exits retained exactly two original effects, no replay and two explicit reconciliations")
}
