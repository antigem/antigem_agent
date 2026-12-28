use super::*;
pub(super) fn modes(db: &Database, o: &mut Observed) -> Check {
    let (t, a, b) = open(db, "modes");
    for i in 1..=4 {
        add(&t, db, &a, Class::Text, &format!("source-{i}"))
    }
    let mut selected = plan(&t, &b, Policy::Selected { turns: vec![1, 3] });
    selected.edits.push(Edit {
        turn: 1,
        part: 0,
        text: "user edit".into(),
    });
    let r = send(&t, &selected, o);
    assert_eq!(r.manifest.included, vec![1, 3]);
    assert_eq!(r.manifest.edited, [(1, 0)]);
    assert!(r.text.contains("user edit") && !r.text.contains("source-1"));
    assert_eq!(
        store(db, &a).read_message(1, &safe()).unwrap().excerpt,
        "source-1"
    );
    assert!(!r.text.contains("source-2") && !r.text.contains("source-4"));
    let summary = plan(
        &t,
        &a,
        Policy::Summary {
            note: "Only the reviewed note.".into(),
        },
    );
    let r = send(&t, &summary, o);
    assert!(
        r.text.contains("reviewed note")
            && !r.text.contains("new outcome")
            && r.manifest.included.is_empty()
    );
    let mut back = plan(&t, &b, Policy::Full);
    back.offer.evidence = Evidence::Live { through: 5 };
    let r = send(&t, &back, o);
    assert_eq!(r.manifest.transition, Transition::Return);
    assert_eq!(r.manifest.included, vec![2, 4, 6]);
    assert!(!r.text.contains("source-1") && !r.text.contains("source-3"));
    let r = send(&t, &plan(&t, &a, Policy::Full), o);
    assert_eq!(r.manifest.included, vec![5, 7]);
    o.check(
        t.status().unwrap().tip == 8,
        "selected and summary-only transfers leave exact holes below the high water mark",
    )?;
    let c = make(db, "fresh", Runtime::Rust, "project");
    let r = send(&t, &plan(&t, &c, Policy::Fresh), o);
    assert_eq!(r.manifest.boundary, 8);
    assert_eq!(t.status().unwrap().current.boundary, 8);
    assert_eq!(
        t.preview(&plan(&t, &c, Policy::Fresh)).unwrap_err(),
        Error::Unsupported
    );
    send(&t, &plan(&t, &b, Policy::Smart), o);
    let r = send(&t, &plan(&t, &c, Policy::Full), o);
    assert_eq!(r.manifest.included, vec![10]);
    assert!(
        r.manifest
            .omitted
            .iter()
            .any(|range| range.last == 8 && range.why == Omission::Boundary)
    );
    let st = t.status().unwrap();
    assert_eq!(t.moves(0).unwrap().len(), 7);
    assert_eq!(t.routes(None).unwrap().len(), 3);
    assert_eq!(t.routes(Some(&a.local.session_id)).unwrap().len(), 2);
    assert_eq!(t.unlink(st.revision - 1), Err(Error::RevisionConflict));
    t.unlink(st.revision).unwrap();
    assert!(matches!(
        db.create_thread(actor(), st.thread, a.clone(), safe()),
        Err(Error::RequestConflict)
    ));
    o.check(
        t.status().is_err() && store(db, &a).message_count().unwrap() == 8,
        "fresh boundary survived return and unlink preserved the original histories",
    )
}

pub(super) fn policy(db: &Database, o: &mut Observed) -> Check {
    let (t, a, b) = open(db, "policy");
    add(&t, db, &a, Class::Constraint, "keep this constraint");
    assert!(
        db.thread(
            ActorId::new("other").unwrap(),
            ThreadId::new("policy").unwrap(),
            safe()
        )
        .is_err()
    );
    assert!(
        db.create_thread(actor(), ThreadId::new("alias").unwrap(), a.clone(), safe())
            .is_err()
    );
    let mut p = plan(&t, &a, Policy::Full);
    p.offer.evidence = Evidence::Live { through: 0 };
    assert_eq!(t.preview(&p).unwrap_err(), Error::CursorGap);
    p.offer.evidence = Evidence::Lost;
    assert_eq!(t.preview(&p).unwrap_err(), Error::Unavailable);
    p.offer.evidence = Evidence::Live { through: 1 };
    p.offer.target.generation += 1;
    assert_eq!(t.preview(&p).unwrap_err(), Error::WrongBinding);
    p.offer.target = a.clone();
    p.offer.target.model = "other-model".into();
    assert_eq!(t.preview(&p).unwrap_err(), Error::Unsupported);
    p.offer.allow_model_change = true;
    let updated = p.offer.target.clone();
    let r = send(&t, &p, o);
    assert_eq!(r.manifest.transition, Transition::ChangeModel);
    assert_eq!(t.status().unwrap().current.native, updated);
    let rows = t.turns(0).unwrap();
    assert_eq!(rows[0].1.source.model, "basic");
    assert_eq!(rows[1].1.source.model, "other-model");
    let r = send(&t, &plan(&t, &updated, Policy::Full), o);
    assert_eq!(r.manifest.transition, Transition::Reuse);
    let stale = plan(&t, &b, Policy::Full);
    let claim = store(db, &a).claim(Clock::default()).unwrap();
    assert_eq!(t.preview(&stale).unwrap_err(), Error::WrongBinding);
    t.refresh(stale.revision, &a.local.session_id).unwrap();
    assert_eq!(t.preview(&stale).unwrap_err(), Error::RevisionConflict);
    assert_eq!(t.status().unwrap().current.native.local, *claim.binding());
    let p = plan(&t, &b, Policy::Full);
    let mut wrong = p.clone();
    wrong.offer.authorized = false;
    assert_eq!(t.preview(&wrong).unwrap_err(), Error::Denied);
    wrong = p.clone();
    wrong.offer.quiescent = false;
    assert_eq!(t.preview(&wrong).unwrap_err(), Error::Busy);
    wrong = p.clone();
    wrong.offer.target.local.account = AccountId::new("renamed").unwrap();
    assert_eq!(t.preview(&wrong).unwrap_err(), Error::WrongBinding);
    wrong = p.clone();
    wrong.offer.limits.history = 2;
    wrong.policy = Policy::Smart;
    assert_eq!(t.preview(&wrong).unwrap_err(), Error::Budget);
    wrong = p.clone();
    wrong.offer.limits.response = u32::MAX;
    assert_eq!(t.preview(&wrong).unwrap_err(), Error::Budget);
    let r = t.preview(&p).unwrap();
    assert_eq!(t.preview(&p).unwrap().stamp, r.stamp);
    wrong = p.clone();
    wrong.request.push_str(" edited");
    assert_eq!(
        t.dispatch(&wrong, &r.stamp).unwrap_err(),
        Error::RevisionConflict
    );
    assert_eq!(
        t.dispatch(&p, "without-consent").unwrap_err(),
        Error::Denied
    );
    wrong = p.clone();
    wrong.offer.tools_revision += 1;
    assert_eq!(
        t.dispatch(&wrong, &r.stamp).unwrap_err(),
        Error::RevisionConflict
    );
    let mut engine = claim.engine(vec![], 1).unwrap();
    let cmd = Command {
        client_request_id: id("turn"),
        schema_version: VERSION,
        expected_owner_generation: claim.binding().owner_generation,
        thread_id: a.local.thread_id.clone(),
        session_id: a.local.session_id.clone(),
        action: Action::Send {
            profile_revision: 1,
            text: "busy".into(),
        },
    };
    engine.submit(&actor(), &cmd, Clock::default()).unwrap();
    engine.dispatch(Clock::default()).unwrap();
    assert_eq!(t.dispatch(&p, &r.stamp).unwrap_err(), Error::Busy);
    t.decline(&p.nonce).unwrap();
    assert_eq!(
        t.preview(&plan(&t, &b, Policy::Full)).unwrap_err(),
        Error::Busy
    );
    engine
        .fail(Error::DeliveryUnknown, Clock::default())
        .unwrap();
    assert_eq!(
        t.preview(&plan(&t, &b, Policy::Full)).unwrap_err(),
        Error::Busy
    );
    claim
        .acknowledge(antigem_store::Resolution::AbandonWithoutReplay)
        .unwrap();
    let current = t.status().unwrap();
    t.freeze(current.revision, true).unwrap();
    assert_eq!(
        t.preview(&plan(&t, &b, Policy::Full)).unwrap_err(),
        Error::Denied
    );
    t.freeze(t.status().unwrap().revision, false).unwrap();
    let last = t.status().unwrap().current.native;
    queue(db, &last);
    let mut p = plan(&t, &last, Policy::Full);
    p.offer.target.model = "late".into();
    p.offer.allow_model_change = true;
    assert_eq!(t.preview(&p).unwrap_err(), Error::Busy);
    o.check(t.status().unwrap().current.native==last,"model approval with live limits, stale writer, unsupported resume, unresolved effect and queue gates")
}

pub(super) fn privacy(db: &Database, o: &mut Observed) -> Check {
    let (t, a, b) = open(db, "privacy");
    let source = store(db, &a);
    source
        .import(&[
            ("user", "visible"),
            ("tool", "hidden-log"),
            ("assistant", SECRET),
        ])
        .unwrap();
    let mut turn = Turn {
        source: a.clone(),
        receipt: id("one"),
        parts: vec![Part {
            position: Some(2),
            class: Class::Text,
        }],
    };
    assert_eq!(t.confirm(1, &turn), Err(Error::Denied));
    turn.parts[0].position = Some(3);
    assert_eq!(t.confirm(1, &turn), Err(Error::Denied));
    turn.parts = vec![Part {
        position: Some(1),
        class: Class::Constraint,
    }];
    for class in [
        Class::Attachment,
        Class::Continuation,
        Class::Private,
        Class::ToolLog,
        Class::Partial,
    ] {
        turn.parts.push(Part {
            class,
            position: None,
        });
    }
    t.confirm(1, &turn).unwrap();
    let mut edit = plan(&t, &b, Policy::Selected { turns: vec![1] });
    edit.edits.push(Edit {
        turn: 1,
        part: 1,
        text: "forged".into(),
    });
    assert_eq!(t.preview(&edit).unwrap_err(), Error::Denied);
    let mut tainted = plan(&t, &b, Policy::Full);
    tainted.request = SECRET.into();
    assert_eq!(t.preview(&tainted).unwrap_err(), Error::Denied);
    tainted.request = "Bearer unauthorized-canary".into();
    assert_eq!(t.preview(&tainted).unwrap_err(), Error::Denied);
    let p = plan(&t, &b, Policy::Full);
    let r = t.preview(&p).unwrap();
    assert!(
        r.text.contains("visible") && !r.text.contains(SECRET) && !r.text.contains("hidden-log")
    );
    assert_eq!(r.manifest.withheld.len(), 5);
    source.revoke_history().unwrap();
    assert_eq!(
        t.dispatch(&p, &r.stamp).unwrap_err(),
        Error::RevisionConflict
    );
    t.decline(&p.nonce).unwrap();
    let p = plan(&t, &b, Policy::Full);
    let r = t.preview(&p).unwrap();
    assert!(!r.text.contains("visible"));
    t.dispatch(&p, &r.stamp).unwrap();
    o.requests += 1;
    let mut proof = observed(&p, &r, success());
    proof.target.local.account = AccountId::new("attacker").unwrap();
    assert_eq!(t.observe(&proof), Err(Error::StaleReply));
    proof.target = b.clone();
    proof.outcome = Outcome::Delivered {
        reply: Some(SECRET.into()),
        share: true,
        partial: true,
    };
    t.observe(&proof).unwrap();
    let audit = t.audit(&p.nonce).unwrap();
    assert_eq!(audit.stage, "partial");
    assert_eq!(audit.text.as_ref(), Some(&r.text));
    assert!(!json!(audit).to_string().contains(SECRET));
    let mut conflicting = proof.clone();
    conflicting.outcome = Outcome::Rejected;
    assert_eq!(t.observe(&conflicting), Err(Error::RequestConflict));
    store(db, &b).revoke_history().unwrap();
    assert!(t.audit(&p.nonce).unwrap().text.is_none());
    assert_eq!(store(db, &b).message_count().unwrap(), 1);
    let r = send(&t, &plan(&t, &a, Policy::Full), o);
    assert!(r.manifest.included.is_empty());
    assert_eq!(t.purge_payloads().unwrap(), 1);
    o.check(t.audit(&r.manifest.nonce).unwrap().text.is_none(),"revocation invalidated consent and cached disclosure, restricted records and partial answers omitted")
}
pub(super) fn acp(db: &Database, root: &Path, o: &mut Observed) -> Check {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    tokio::task::LocalSet::new().block_on(&rt,async{
        let mut peer=crate::p15::portable_peer(root).await;
        let ws=antigem_native::workspace::Workspace::identity(root).unwrap();
        let a=make(db,"original",Runtime::Codex,ws.as_str());
        let t=db.create_thread(actor(),ThreadId::new("through-acp").unwrap(),a.clone(),safe()).unwrap();
        add(&t,db,&a,Class::Private,SECRET);
        add(&t,db,&a,Class::Constraint,"peer-approved");
        let binding:Binding=serde_json::from_value(json!({"host":"desktop","workspace":ws,
            "profile":"adapter","account":"local","provider":"fixture","ownerGeneration":1,
            "threadId":"editor-copy","sessionId":"local-peer"})).unwrap();
        db.create(&actor(),binding.clone()).unwrap();
        let mut wrong=binding.clone();
        wrong.account=AccountId::new("changed").unwrap();
        assert_eq!(peer.portable_target(wrong),Err(Error::WrongBinding));
        let b=peer.portable_target(binding).unwrap();
        assert_eq!(b.model,"review");
        let mut p=plan(&t,&b,Policy::Full);
        p.request="new ACP request".into();
        let review=t.preview(&p).unwrap();
        let dispatch=t.dispatch(&p,&review.stamp).unwrap();
        o.requests+=1;
        let result=peer.handoff(dispatch,&antigem_acp::Stop::default()).await.unwrap();
        assert_eq!(result.reason,"end_turn");
        assert_eq!(result.text,"reply 🌱 [redacted]");
        let outcome=Outcome::Delivered{reply:Some(result.text),share:true,partial:false};
        t.observe(&observed(&p,&review,outcome)).unwrap();
        let supported=&peer.capabilities().advertised;
        assert!(supported["loadSession"]==true && supported["sessionCapabilities"]["resume"].is_object());
        o.metrics=json!({"protocol":1,"model":"review","prompt":true,"advertisedResume":true,"advertisedLoad":true,"historyReceipt":false});
        peer.close(false).await.unwrap();
        let back=send(&t,&plan(&t,&a,Policy::Full),o);
        o.check(back.manifest.included==[3] && back.text.contains("new ACP request") && !back.text.contains("peer-approved"),
            "actual ACP v1 prompt and scoped callback, local terminal observation, no native cursor inferred from ACP")
    })
}

pub(super) fn long(db: &Database, path: &Path, o: &mut Observed) -> Check {
    let (t, a, b) = open(db, "long");
    let mut raw = rusqlite::Connection::open(path.join("agent.sqlite")).unwrap();
    let tx = raw.transaction().unwrap();
    // Populate only the fixture off-path. Selection, receipt and paging use
    // the same production database as the other cases.
    let body = serde_json::to_string(&Turn {
        source: a.clone(),
        receipt: id("native-NUM"),
        parts: vec![Part {
            class: Class::Text,
            position: Some(0),
        }],
    })
    .unwrap();
    tx.execute("WITH RECURSIVE series(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM series WHERE n<100000)
         INSERT INTO messages(session,position,role,preview,bytes) SELECT ?1,n,'note','note-'||n,length('note-'||n) FROM series",
        [a.local.session_id.as_str()]).unwrap();
    tx.execute(
        r#"INSERT INTO portable_turns SELECT 'long',position,session,'native-'||position,3,position,
        CAST(replace(replace(?1,'NUM',position),'"position":0','"position":'||position) AS BLOB)
        FROM messages WHERE session=?2"#,
        rusqlite::params![body, a.local.session_id.as_str()],
    )
    .unwrap();
    tx.execute(
        "UPDATE portable_routes SET cursor=100000,last_source=100000 WHERE session=?",
        [a.local.session_id.as_str()],
    )
    .unwrap();
    tx.execute(
        "UPDATE portable_threads SET revision=100001,tip=100000 WHERE id='long'",
        [],
    )
    .unwrap();
    tx.commit().unwrap();
    drop(raw);
    let pool = db.budget();
    let before = pool.stats().current;
    assert_eq!(t.turns(99950).unwrap().len(), 50);
    assert_eq!(
        t.preview(&plan(&t, &b, Policy::Full)).unwrap_err(),
        Error::Budget
    );
    let smart = plan(&t, &b, Policy::Smart);
    let review = t.preview(&smart).unwrap();
    assert_eq!(review.manifest.included.last(), Some(&100000));
    assert!(review.manifest.included.len() <= 128 && review.manifest.omitted.len() == 1);
    t.decline(&smart.nonce).unwrap();
    drop(review);
    let selected = plan(
        &t,
        &b,
        Policy::Selected {
            turns: vec![1, 100000],
        },
    );
    let r = send(&t, &selected, o);
    let retained = pool.stats().current - before;
    assert_eq!(r.manifest.included, [1, 100000]);
    assert_eq!(r.manifest.omitted.len(), 1);
    assert!(r.text.contains("note-100000") && !r.text.contains("note-99999"));
    assert_eq!(
        (r.manifest.omitted[0].first, r.manifest.omitted[0].last),
        (2, 99999)
    );
    drop(r);
    assert!(retained <= 2 * MIB && pool.stats().current == before);
    o.metrics = json!({"turns":100000,"selected":2,"retainedPreview":retained,"peakCharged":pool.stats().peak});
    o.check(t.status().unwrap().tip==100001,"100k turns, bounded selection, exact omitted range, full overflow refused and leases returned")
}
