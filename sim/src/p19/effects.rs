use super::*;
pub(super) fn lost(root: &Path, o: &mut Observed) -> Check {
    use antigem_native::workspace::Workspace;
    let phone = database(root, "phone");
    let local = phone.create(&owner(), binding("phone")).unwrap();
    local.import(&[("note", "standalone history")]).unwrap();
    let phone_file = root.join("phone/retry.txt");
    fs::write(&phone_file, "phone original").unwrap();
    let path = root.join("workspace/config/retry.txt");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "max_attempts=2\n").unwrap();
    let db = database(root, "vault");
    let mut b = binding("desktop");
    b.workspace = Workspace::identity(&root.join("workspace")).unwrap();
    let s = db.create(&owner(), b.clone()).unwrap();
    let (mut adapter, revision) = crate::p03::Linked::start(root, b);
    o.reads += 1;
    let config = config("desktop", Platform::Linux);
    let mut a = active(&s, &config);
    let c = connect(&mut a, 1);
    let v = viewer(&c);
    let d = directory(&phone);
    select(&d, 0, Target::Linked(&v));
    let save = Operation::Save {
        file: id("retry-setting"),
        revision,
        old: "2".into(),
        new: "3".into(),
    };
    let denied = frame(&v, "refused", save.clone());
    d.sending(&v, &denied).unwrap();
    let receipt = a.decline(review(&a, &c, &denied, NOW), NOW).unwrap();
    assert_eq!(receipt.stage, Stage::Declined);
    d.received(&v, &receipt).unwrap();
    let g = grant(&a, &c, &denied, NOW);
    assert!(matches!(a.begin(g,NOW).unwrap(),Start::Recorded(prior) if prior==receipt));
    let f = frame(&v, "save", save.clone());
    d.sending(&v, &f).unwrap();
    let g = grant(&a, &c, &f, NOW);
    let ticket = ready(&mut a, g);
    let work = a.dispatch(ticket, NOW).unwrap();
    let permit = a.enter(&work, NOW).unwrap();
    adapter.patch(permit, || a.checkpoint(&work, NOW));
    o.writes += 1;
    let result = a.finish(work, Completion::Applied, None, NOW).unwrap();
    assert_eq!(result.receipt.stage, Stage::Committed);
    // Transport drops the reply after the independent durable patch receipt.
    drop(result);
    d.connectivity(&v, false).unwrap();
    a.disconnect(&c).unwrap();
    assert_eq!(d.sending(&v, &f), Err(Error::Unavailable));
    assert_eq!(
        d.stage(1, Target::Standalone(&local)).unwrap_err(),
        Error::DeliveryUnknown
    );
    assert_eq!(
        a.review(&c, &f.bytes().unwrap(), NOW).unwrap_err(),
        Error::StaleOwner
    );
    drop((a, d));
    let d = directory(&phone);
    let mut a = active(&s, &config);
    assert_eq!(a.connect(peer("phone", 1)), Err(Error::StaleOwner));
    let c = connect(&mut a, 2);
    let v = viewer(&c);
    d.connectivity(&v, true).unwrap();
    let retry = frame(&v, "save", save);
    assert_eq!(d.sending(&v, &retry), Err(Error::DeliveryUnknown));
    let duplicate = grant(&a, &c, &retry, NOW);
    let Start::Recorded(receipt) = a.begin(duplicate, NOW).unwrap() else {
        panic!()
    };
    assert_eq!(receipt.stage, Stage::Committed);
    let mut conflict = retry.clone();
    if let Operation::Save { new, .. } = &mut conflict.operation {
        *new = "4".into()
    }
    let bad = grant(&a, &c, &conflict, NOW);
    assert_eq!(a.begin(bad, NOW).unwrap_err(), Error::RequestConflict);
    let other = a.connect(peer("third", 1)).unwrap();
    let unknown = allow(
        &a,
        &other,
        "inspect",
        Operation::Inspect {
            request: id("save"),
        },
    );
    assert_eq!(a.control(unknown, NOW), Err(Error::Unavailable));
    d.received(&v, &receipt).unwrap();
    let mut rotated = peer("phone", 3);
    rotated.pin_revision += 1;
    let rotated = a.connect(rotated).unwrap();
    let g = allow(
        &a,
        &rotated,
        "query",
        Operation::Inspect {
            request: id("save"),
        },
    );
    assert_eq!(a.control(g, NOW), Err(Error::Denied));
    let g = allow(&a, &rotated, "save", retry.operation);
    assert_eq!(a.begin(g, NOW).unwrap_err(), Error::Denied);
    assert_eq!(local.message_count().unwrap(), 1);
    assert!(s.next_queued().unwrap().is_none());
    o.check(
        fs::read_to_string(&path).unwrap() == "max_attempts=3\n"
            && fs::read_to_string(phone_file).unwrap() == "phone original",
        "one real journaled fixture patch on the desktop, no local fallback or cross-peer receipt",
    )
}
pub(super) fn revoke(root: &Path, seed: u64, o: &mut Observed) -> Check {
    let mut trials = ["before", "during", "after"];
    trials.rotate_left((seed % 3) as usize);
    for name in trials {
        o.schedule.push(name.into());
        let (s, spec, mut a) = create(root, name, Platform::Termux);
        let c = connect(&mut a, 1);
        let g = allow(&a, &c, "process", process());
        let t = ready(&mut a, g);
        assert_eq!(s.claim(clock()).err(), Some(Error::Busy));
        let held = allow(&a, &c, "late", process());
        if name == "before" {
            a.disable(Service::Process, true).unwrap();
            assert!(a.dispatch(t, NOW).is_err());
            let check = allow(
                &a,
                &c,
                "inspect",
                Operation::Inspect {
                    request: id("process"),
                },
            );
            assert_eq!(a.control(check, NOW).unwrap().stage, Stage::Cancelled);
        } else {
            let task = a.dispatch(t, NOW).unwrap();
            let token = a.enter(&task, NOW).unwrap().stop;
            assert!(a.enter(&task, NOW).is_err());
            let g = allow(&a, &c, "concurrent", process());
            assert_eq!(a.begin(g, NOW).unwrap_err(), Error::Busy);
            let g = allow(
                &a,
                &c,
                "stop",
                Operation::Cancel {
                    request: id("process"),
                },
            );
            let receipt = a.control(g, NOW).unwrap();
            assert!(token.cancelled() && receipt.stage == Stage::Dispatched);
            assert_eq!(a.checkpoint(&task, NOW), Err(Error::Cancelled));
            a.disable(Service::Process, true).unwrap();
            let state = if name == "during" {
                Completion::ConfirmedStopped
            } else {
                Completion::Applied
            };
            assert_eq!(
                a.finish(task, state, None, NOW).unwrap_err(),
                Error::Cancelled
            );
            let g = allow(
                &a,
                &c,
                "query",
                Operation::Inspect {
                    request: id("process"),
                },
            );
            let receipt = a.control(g, NOW).unwrap();
            assert_eq!(
                receipt.stage,
                if name == "during" {
                    Stage::Cancelled
                } else {
                    Stage::Committed
                }
            );
        }
        a.disable(Service::Process, false).unwrap();
        assert_eq!(a.begin(held, NOW).unwrap_err(), Error::Denied);
        a.disable(Service::Process, true).unwrap();
        drop(a);
        let mut a = active(&s, &spec);
        assert!(!a.enabled(Service::Process));
        let c = connect(&mut a, 2);
        let f = frame(&c, "another", process());
        assert_eq!(
            a.review(&c, &f.bytes().unwrap(), NOW).unwrap_err(),
            Error::Denied
        );
        a.disable(Service::Process, false).unwrap();
        let g = grant(&a, &c, &f, NOW);
        let t = ready(&mut a, g);
        let task = a.dispatch(t, NOW).unwrap();
        let token = a.enter(&task, NOW).unwrap().stop;
        a.expire(50000).unwrap();
        assert!(token.cancelled());
        assert!(
            a.finish(task, Completion::ConfirmedStopped, None, 50000)
                .is_err()
        );
        a.availability(&spec.resource, false).unwrap();
        assert_eq!(a.connect(peer("phone", 3)), Err(Error::Unavailable));
        assert!(s.next_queued().unwrap().is_none());
    }
    o.check(true,"before, during and after cancellation preserved real outcomes, old grants stayed dead after re-enable")
}
fn provision(a: &mut Authority, c: &Channel, f: &Frame) -> Grant {
    let r = review(a, c, f, NOW);
    let key = r.operator_key().to_owned();
    a.provision_once(&key, NOW + 100, NOW).unwrap();
    let answer = a.from_policy(r, NOW).unwrap();
    assert_eq!(
        a.from_policy(review(a, c, f, NOW), NOW).unwrap_err(),
        Error::Denied
    );
    answer
}
pub(super) fn headless(root: &Path, o: &mut Observed) -> Check {
    let (s, _, mut a) = create(root, "server", Platform::HeadlessLinux);
    let c = connect(&mut a, 1);
    let f = frame(&c, "prompt", send());
    let r = review(&a, &c, &f, NOW);
    let stamp = r.stamp().to_owned();
    assert_eq!(a.approve(r, &stamp, NOW).unwrap_err(), Error::Denied);
    assert_eq!(
        a.from_policy(review(&a, &c, &f, NOW), NOW).unwrap_err(),
        Error::Denied
    );
    let g = provision(&mut a, &c, &f);
    a.credential(2, NOW).unwrap();
    assert_eq!(a.begin(g, NOW).unwrap_err(), Error::Denied);
    assert_eq!(
        a.review(&c, &f.bytes().unwrap(), NOW).unwrap_err(),
        Error::Authentication
    );
    assert_eq!(a.credential(1, NOW + 200), Err(Error::RevisionConflict));
    a.credential(3, NOW + 1000).unwrap();
    let edited = frame(
        &c,
        "prompt",
        Operation::Send {
            text: "substituted".into(),
        },
    );
    let key = review(&a, &c, &f, NOW).operator_key().to_owned();
    a.provision_once(&key, NOW + 100, NOW).unwrap();
    assert!(a.from_policy(review(&a, &c, &edited, NOW), NOW).is_err());
    let g = a.from_policy(review(&a, &c, &f, NOW), NOW).unwrap();
    let ticket = ready(&mut a, g);
    let mut engine = s.engine(vec![], 1).unwrap();
    let reply = a.accept(ticket, &mut engine, clock()).unwrap();
    assert_eq!(reply.receipt.stage, Stage::Committed);
    assert_eq!(engine.request().unwrap().text, "explicit prompt");
    let g = provision(&mut a, &c, &f);
    assert!(matches!(a.begin(g, NOW).unwrap(), Start::Recorded(_)));
    let other = a.connect(peer("other", 1)).unwrap();
    let stop = Operation::Cancel {
        request: id("prompt"),
    };
    let g = provision(&mut a, &other, &frame(&other, "wrong", stop.clone()));
    assert_eq!(
        a.stop_turn(g, &mut engine, clock()),
        Err(Error::Unavailable)
    );
    let g = provision(&mut a, &c, &frame(&c, "stop", stop));
    a.stop_turn(g, &mut engine, clock()).unwrap();
    assert_eq!(s.message_count().unwrap(), 1);
    assert_eq!(s.summary().unwrap().phase, antigem_store::Phase::Idle);
    let read = Operation::Read {
        file: id("doc"),
        offset: 0,
        bytes: 100,
    };
    let g = provision(&mut a, &c, &frame(&c, "read", read));
    let t = ready(&mut a, g);
    let effect = a.dispatch(t, NOW).unwrap();
    a.enter(&effect, NOW).unwrap();
    assert_eq!(
        a.finish(effect, Completion::Applied, Some(SECRET.into()), NOW)
            .unwrap_err(),
        Error::Denied
    );
    o.check(s.next_queued().unwrap().is_none(),"server-only policy admitted one exact durable Rust prompt, scoped stop, expiry and result redaction")
}

pub(super) fn decision(root: &Path, o: &mut Observed) -> Check {
    use antigem_engine::{Call, State, Tools};
    use sha2::{Digest, Sha256};
    struct Ask;
    impl Tools for Ask {
        fn review(&mut self, _: &Call) -> antigem_engine::Review {
            antigem_engine::Review::Confirm("only this synthetic change".into())
        }
    }
    let (s, _, mut a) = create(root, "desktop", Platform::Linux);
    let c = connect(&mut a, 1);
    let other = a.connect(peer("other", 1)).unwrap();
    let mut engine = s.engine(vec!["approved_edit".into()], 2).unwrap();
    let g = allow(&a, &c, "start", send());
    let ticket = ready(&mut a, g);
    a.accept(ticket, &mut engine, clock()).unwrap();
    let attempt = engine.dispatch(clock()).unwrap();
    o.requests += 1;
    engine
        .receive(
            &attempt,
            ModelFrame::Calls(vec![Call {
                id: CallId::new("one").unwrap(),
                name: "approved_edit".into(),
                arguments: json!({}),
            }]),
            clock(),
        )
        .unwrap();
    engine.review(&mut Ask, clock()).unwrap();
    let State::Waiting(decision) = engine.state() else {
        panic!()
    };
    let last = s.event(s.summary().unwrap().cursor).unwrap();
    let digest = format!("{:x}", Sha256::digest(encode(&last).unwrap()));
    let op = Operation::Decide {
        request: id("start"),
        decision,
        approval_digest: digest,
        allow: false,
    };
    let f = frame(&c, "answer", op.clone());
    assert_eq!(
        a.review(&c, &f.bytes().unwrap(), NOW).unwrap_err(),
        Error::Denied
    );
    a.foreground(true).unwrap();
    let forged = frame(&other, "answer", op);
    assert_eq!(
        a.review(&other, &forged.bytes().unwrap(), NOW).unwrap_err(),
        Error::Unavailable
    );
    let mut stale = f.clone();
    if let Operation::Decide {
        approval_digest, ..
    } = &mut stale.operation
    {
        *approval_digest = "b".repeat(64)
    }
    assert_eq!(
        a.review(&c, &stale.bytes().unwrap(), NOW).unwrap_err(),
        Error::StaleReply
    );
    let r = review(&a, &c, &f, NOW);
    assert_eq!(json!(r)["decision_preview"], "only this synthetic change");
    let stamp = r.stamp().to_owned();
    let g = a.approve(r, &stamp, NOW).unwrap();
    let t = ready(&mut a, g);
    a.foreground(false).unwrap();
    assert!(a.accept(t, &mut engine, clock()).is_err());
    assert!(matches!(engine.state(), State::Waiting(_)));
    a.foreground(true).unwrap();
    let mut next = f.clone();
    next.nonce = id("fresh-answer");
    let g = grant(&a, &c, &next, NOW);
    let t = ready(&mut a, g);
    a.accept(t, &mut engine, clock()).unwrap();
    assert!(a.review(&c, &f.bytes().unwrap(), NOW).is_err());
    assert_eq!(engine.request().unwrap().pairs[0].status, Status::Blocked);
    let g = allow(
        &a,
        &c,
        "cancel",
        Operation::Cancel {
            request: id("start"),
        },
    );
    a.stop_turn(g, &mut engine, clock()).unwrap();
    o.check(s.summary().unwrap().phase==antigem_store::Phase::Idle,"actor-bound Rust decision denied tool use, late, changed, background and cross-peer answers rejected")
}
