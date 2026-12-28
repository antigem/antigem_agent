use super::*;
use antigem_contract::*;
use antigem_embedded::{
    Admission, Backend, Grant, IDENTITY, Operation, Route, Submission, Viewer, route,
};
use antigem_engine::{
    Clock, State,
    budget::{Budget, Kind, MIB},
};
use antigem_providers::{
    plan::{Preset, Profile},
    privacy::Privacy,
    recovery::{Class, Next},
};
use antigem_store::{Database, Direction, Phase, SqlStore};
use std::{os::unix::fs::PermissionsExt, path::Path};

fn setup(root: &Path) -> (SqlStore, Profile) {
    let dir = root.join("vault");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let db = Database::open(&dir, Budget::process()).unwrap();
    let mut p = Profile::preset(
        Preset::Coding,
        "https://embedded.invalid/chat".into(),
        "local".into(),
    );
    p.stream = false;
    p.recovery.jitter_percent = 0;
    let b = Binding {
        thread_id: ThreadId::new("thread").unwrap(),
        session_id: SessionId::new("session").unwrap(),
        host: HostId::new("phone").unwrap(),
        workspace: WorkspaceId::new("selected").unwrap(),
        profile: p.id.clone(),
        account: p.account.clone(),
        provider: p.provider.clone(),
        owner_generation: 1,
    };
    (
        db.create(&ActorId::new("local-owner").unwrap(), b).unwrap(),
        p,
    )
}
fn open(store: &SqlStore, profile: &Profile, grants: Vec<Grant>) -> Backend {
    let caps = HostCapabilities {
        host: store.binding().host.clone(),
        generation: store.binding().owner_generation,
        available: vec![
            Capability::Read,
            Capability::AtomicEdit,
            Capability::Consent,
            Capability::ArtifactRead,
            Capability::Streaming,
            Capability::Cancel,
            Capability::History,
        ],
        max_batch_bytes: 4096,
    };
    Backend::open(
        store.clone(),
        profile.clone(),
        caps,
        Privacy::default(),
        grants,
    )
    .unwrap()
}
fn cmd(b: &Backend, key: &str, action: Action) -> Vec<u8> {
    let x = b.binding();
    encode(&Command {
        schema_version: VERSION,
        thread_id: x.thread_id.clone(),
        session_id: x.session_id.clone(),
        client_request_id: RequestId::new(key).unwrap(),
        expected_owner_generation: x.owner_generation,
        action,
    })
    .unwrap()
}
fn send(b: &Backend, id: &str) -> Vec<u8> {
    cmd(
        b,
        id,
        Action::Send {
            profile_revision: 1,
            text: format!("task {id}"),
        },
    )
}
fn accepted(r: Submission) -> Receipt {
    let Submission::Accepted(r) = r else {
        panic!("missing acceptance")
    };
    assert!(r.durable);
    r
}
fn start(b: &mut Backend, v: &Viewer, time: Clock) -> Route {
    let preview = b.preview(v, time).unwrap();
    let route = b.approve(v, &preview.ticket, time).unwrap();
    assert!(preview.text.contains(&route.destination));
    assert!(b.approve(v, &preview.ticket, time).is_err());
    route
}
fn upload(b: &mut Backend, r: &Route, now: Clock) -> Value {
    let mut bytes = vec![];
    while bytes.len() < r.bytes {
        let mut buf = [0; 1024];
        let n = b.upload(r, bytes.len(), &mut buf, now).unwrap();
        assert!(n > 0);
        bytes.extend_from_slice(&buf[..n])
    }
    assert_eq!(bytes.len(), r.bytes);
    serde_json::from_slice(&bytes).unwrap()
}
fn reply(b: &mut Backend, r: &Route, now: Clock, body: &[u8], fragment: usize) {
    b.headers(r, 200, now).unwrap();
    for (n, part) in body.chunks(fragment).enumerate() {
        b.receive(r, (n * fragment) as u64, part, now).unwrap()
    }
    b.finish(r, now).unwrap();
    assert!(b.finish(r, now).is_err())
}

pub(super) fn run(case: &Case, seed: u64, root: &Path, o: &mut Observed) -> Check {
    let before = Budget::process().stats().current;
    let (store, p) = setup(root);
    let mut now = Clock {
        unix_ms: 1000,
        monotonic_ms: 0,
    };
    let chunk = (seed % 77 + 1) as usize;
    match case.id.as_str() {
        "embedded-rotation" => {
            o.check(
                route("local", true, Some((1, 1))) == Admission::Existing
                    && route("legacy", false, None) == Admission::Existing
                    && route(IDENTITY, true, None) == Admission::Unavailable
                    && route(IDENTITY, true, Some((2, 2))) == Admission::Unavailable
                    && route(IDENTITY, true, Some((1, 2))) == Admission::Embedded,
                "offline and legacy identities stay independent of library and version",
            )?;
            let mut b = open(&store, &p, vec![]);
            let v = b.attach(0).unwrap();
            let mut send1 = send(&b, "one");
            let r = accepted(b.submit(&v, &send1, now).unwrap());
            assert_eq!(r, accepted(b.submit(&v, &send1, now).unwrap()));
            o.check(
                matches!(b.preview(&v, now), Err(Error::Authentication)),
                "locked vault blocks preview before disclosure",
            )?;
            b.vault_changed(Some(9), now).unwrap();
            let ticket = b.preview(&v, now).unwrap().ticket;
            b.vault_changed(None, now).unwrap();
            assert!(b.approve(&v, &ticket, now).is_err());
            b.vault_changed(Some(10), now).unwrap();
            let route = start(&mut b, &v, now);
            let send2 = send(&b, "two");
            for _ in 0..2 {
                assert!(matches!(
                    b.submit(&v, &send2, now).unwrap(),
                    Submission::Queued(_)
                ))
            }
            assert_eq!(b.summary().unwrap().queued, 1);
            let first = b.batch(&v).unwrap();
            b.detach(&v).unwrap();
            let body = upload(&mut b, &route, now);
            assert!(
                body.to_string().contains("task one") && !body.to_string().contains("task two")
            );
            let next = b.attach(0).unwrap();
            let offered: Page = decode(&first).unwrap();
            let replay: Page = decode(&b.batch(&next).unwrap()).unwrap();
            o.check(
                offered.events == replay.events && offered.cursor == replay.cursor && replay.more,
                "unacknowledged range survives rotation with new work available",
            )?;
            assert_eq!(b.submit(&v, &send1, now), Err(Error::StaleOwner));
            assert_eq!(accepted(b.submit(&next, &send1, now).unwrap()), r);
            send1 = cmd(
                &b,
                "one",
                Action::Send {
                    profile_revision: 1,
                    text: "different".into(),
                },
            );
            assert_eq!(b.submit(&next, &send1, now), Err(Error::RequestConflict));
            reply(
                &mut b,
                &route,
                now,
                include_bytes!("../cases/chat.json"),
                chunk,
            );
            let mut terminal = 0;
            loop {
                let bytes = b.batch(&next).unwrap();
                assert!(bytes.len() <= 4096);
                let page: Page = decode(&bytes).unwrap();
                if page.events.is_empty() {
                    break;
                }
                terminal += page.events.iter().filter(|e| e.data.terminal()).count();
                b.acknowledge(&next, page.cursor).unwrap();
                assert!(b.acknowledge(&next, page.cursor).is_err())
            }
            o.check(
                terminal == 1
                    && b.history(&next, Direction::Before, None, 10)
                        .unwrap()
                        .messages
                        .len()
                        == 2,
                "rotation reoffers the batch and releases one terminal",
            )?;
            b.admission(false);
            assert!(b.start_queued(now).is_err());
            assert_eq!(b.summary().unwrap().queued, 1);
            b.admission(true);
            let two = b.start_queued(now).unwrap().unwrap();
            assert_eq!(accepted(b.submit(&next, &send2, now).unwrap()), two);
            let stop = cmd(&b, "stop", Action::Stop { run_id: two.run_id });
            b.submit(&next, &stop, now).unwrap();
            o.check(
                b.summary().unwrap().queued == 0 && b.summary().unwrap().phase == Phase::Idle,
                "single queue consumer across disable, redelivery and stop",
            )?;
            o.requests = 1
        }
        "embedded-retry" => {
            let mut b = open(&store, &p, vec![]);
            let v = b.attach(0).unwrap();
            b.vault_changed(Some(1), now).unwrap();
            b.submit(&v, &send(&b, "retry"), now).unwrap();
            let first = start(&mut b, &v, now);
            let wait = b.failed(&first, Class::Rate, 12000, now).unwrap();
            assert!(matches!(wait, Next::Retry { at: 12000, .. }));
            b.detach(&v).unwrap();
            now.advance(5000);
            let v = b.attach(0).unwrap();
            let c = b.countdown(&v, now).unwrap().unwrap();
            o.check(
                c.retry_in_ms == Some(7000)
                    && c.attempts == 1
                    && b.retry(&first, None, now) == Err(Error::Busy),
                "reattach retains the same 12-second delay",
            )?;
            now.advance(7000);
            let route = b.retry(&first, Some(&v), now).unwrap();
            assert_ne!(route.attempt, first.attempt);
            assert!(b.upload(&first, 0, &mut [0; 32], now).is_err());
            let before = b.countdown(&v, now).unwrap().unwrap();
            b.extend_once(&v, &route, 5000, now).unwrap();
            let after = b.countdown(&v, now).unwrap().unwrap();
            o.check(
                after.remaining_ms == before.remaining_ms + 5000
                    && after.attempts == 2
                    && b.extend_once(&v, &route, 1000, now).is_err(),
                "one extension on this request only",
            )?;
            upload(&mut b, &route, now);
            reply(
                &mut b,
                &route,
                now,
                include_bytes!("../cases/chat.json"),
                chunk,
            );
            b.submit(&v, &send(&b, "stop"), now).unwrap();
            let route = start(&mut b, &v, now);
            b.failed(&route, Class::Rate, 12000, now).unwrap();
            b.disable_retries(&v, &route, now).unwrap();
            now.advance(13000);
            o.check(
                b.retry(&route, None, now).is_err() && b.countdown(&v, now).unwrap().is_none(),
                "stop parks no orphan timer",
            )?;
            o.requests = 1
        }
        "embedded-death" => {
            let mut b = open(&store, &p, vec![]);
            let v = b.attach(0).unwrap();
            let first = accepted(b.submit(&v, &send(&b, "first"), now).unwrap());
            drop(b);
            let recovered = store.claim(now).unwrap();
            assert!(store.summary().is_err());
            let mut b = open(&recovered, &p, vec![]);
            let v = b.attach(0).unwrap();
            assert_eq!(
                first,
                accepted(b.submit(&v, &send(&b, "first"), now).unwrap())
            );
            b.vault_changed(Some(1), now).unwrap();
            let route = start(&mut b, &v, now);
            upload(&mut b, &route, now);
            assert!(recovered.claim(now).is_err());
            drop(b);
            let after = recovered.claim(now).unwrap();
            let mut frozen = open(&after, &p, vec![]);
            let view = frozen.attach(0).unwrap();
            assert!(!frozen.batch(&view).unwrap().is_empty());
            assert_eq!(
                frozen.submit(&view, &send(&frozen, "blocked"), now),
                Err(Error::DeliveryUnknown)
            );
            o.check(
                after.summary().unwrap().phase == Phase::Review
                    && after.engine(vec![], 32).is_err(),
                "lost process keeps upload in review under new generation",
            )?;
            o.requests = 1
        }
        "embedded-interrupt" => interrupt(&store, p, now, o)?,
        "embedded-exit" => {
            let dir = root.join("isolated");
            fs::create_dir(&dir).unwrap();
            fs::create_dir(dir.join("vault")).unwrap();
            fs::write(dir.join("host-fixture"), b"").unwrap();
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .current_dir(&dir)
                .arg("--embedded-exit")
                .env_clear()
                .env("HOME", &dir)
                .output()
                .unwrap();
            assert_eq!(child.status.code(), Some(79));
            let reopened = Database::open(&dir.join("vault"), Budget::process()).unwrap();
            let s = reopened
                .attach(
                    &ActorId::new("local-owner").unwrap(),
                    &SessionId::new("session").unwrap(),
                )
                .unwrap()
                .claim(now)
                .unwrap();
            o.check(
                s.summary().unwrap().phase == Phase::Review
                    && fs::read(dir.join("observed")).unwrap() == b"1",
                "abrupt owner exit after one upload cannot authorize replay",
            )?;
            reopened.integrity().unwrap();
            o.requests = 1;
        }
        "embedded-grants" => grants(&store, &p, now, o)?,
        "embedded-side" => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(side(&store, p, now, o))?,
        "embedded-pressure" => pressure(&store, &p, root, o)?,
        _ => return Err("unknown host case".into()),
    }
    store.db().integrity().unwrap();
    drop(store);
    o.check(
        Budget::process().stats().current == before,
        "released host buffers, network slots and store leases",
    )
}
fn grants(store: &SqlStore, p: &Profile, now: Clock, o: &mut Observed) -> Check {
    let doc = Grant {
        name: "host_write".into(),
        description: "Write the selected document".into(),
        operation: Operation::AtomicReplace,
        handle: RequestId::new("uri-owner").unwrap(),
        revision: 7,
        expires_ms: 100000,
    };
    let handler = Grant {
        name: "host_info".into(),
        description: "Query an in-process handler".into(),
        operation: Operation::Invoke,
        handle: RequestId::new("own-handler").unwrap(),
        ..doc.clone()
    };
    let mut b = open(store, p, vec![doc.clone(), handler.clone()]);
    let mut v = b.attach(0).unwrap();
    b.vault_changed(Some(4), now).unwrap();
    let receipt = accepted(b.submit(&v, &send(&b, "edit"), now).unwrap());
    for (i, (name, args)) in [
        ("host_write", json!({"revision":6,"text":"bad"})),
        ("host_write", json!({"revision":7,"text":"edit"})),
        ("host_info", json!({"input":"read"})),
    ]
    .into_iter()
    .enumerate()
    {
        let r = start(&mut b, &v, now);
        let request = upload(&mut b, &r, now);
        assert!(!request.to_string().contains("uri-owner"));
        if i == 2 {
            assert!(!request["tools"].to_string().contains("host_write"))
        }
        let response = json!({"choices":[{"message":{"role":"assistant","tool_calls":[{"id":format!("call-{i}"),"type":"function","function":{"name":name,"arguments":args.to_string()}}]},"finish_reason":"tool_calls"}]});
        reply(&mut b, &r, now, &serde_json::to_vec(&response).unwrap(), 43);
        b.review_tool(now).unwrap();
        if i == 0 {
            assert_eq!(b.state(), State::Ready);
            assert!(b.begin_tool(now).is_err());
            continue;
        }
        let State::Waiting(decision_id) = b.state() else {
            return Err("host consent missing".into());
        };
        let decide = cmd(
            &b,
            &format!("grant-{i}"),
            Action::Decide {
                run_id: receipt.run_id.clone(),
                decision_id,
                allow: true,
            },
        );
        let next = b.attach(0).unwrap();
        assert_eq!(b.submit(&v, &decide, now), Err(Error::StaleOwner));
        v = next;
        b.submit(&v, &decide, now).unwrap();
        if i == 1 {
            b.revoke(&doc.handle, now).unwrap();
            o.check(
                b.begin_tool(now).is_err() && b.state() == State::Ready,
                "revoked document after approval never dispatched",
            )?;
        } else {
            let action = b.begin_tool(now).unwrap();
            assert!(action.grant == handler && action.binding == *store.binding());
            assert!(
                b.reply_host_call(&doc.handle, Status::Success, "wrong", now)
                    .is_err()
            );
            b.reply_host_call(&action.ticket, Status::Success, "scoped", now)
                .unwrap();
            assert!(
                b.reply_host_call(&action.ticket, Status::Success, "late", now)
                    .is_err()
            );
        }
    }
    let r = start(&mut b, &v, now);
    let body = upload(&mut b, &r, now);
    o.check(
        body.to_string().contains("scoped") && !body.to_string().contains("wrong"),
        "one callback result returned to the same reviewed destination",
    )?;
    b.vault_changed(None, now).unwrap();
    o.check(
        b.summary().unwrap().phase == Phase::Review && b.headers(&r, 200, now).is_err(),
        "locked vault after upload blocks late response and automatic retry",
    )?;
    o.requests = 4;
    Ok(())
}
fn pressure(store: &SqlStore, p: &Profile, root: &Path, o: &mut Observed) -> Check {
    use antigem_packages::{
        archive::Stage,
        source::{Source, Target},
    };
    use antigem_store::knowledge::{Mode, Outcome, Submitter};
    let mut b = open(store, p, vec![]);
    let now = Clock::default();
    let v = b.attach(0).unwrap();
    let (version, mut context) = b.context().unwrap();
    context.memory.mode = Mode::Manual;
    b.configure_context(version, &context).unwrap();
    let lib = b.memory(&v, now).unwrap();
    let proposal = RequestId::new("record").unwrap();
    let fact = serde_json::from_value(
        json!({"title":"Docs","text":"Use short headings","category":"preference"}),
    )
    .unwrap();
    let result = lib.propose(&proposal, Submitter::User, fact, None).unwrap();
    let saved = if matches!(result, Outcome::Pending(_)) {
        lib.decide(&proposal, true, None).unwrap()
    } else {
        result
    };
    o.check(
        matches!(saved, Outcome::Saved { .. }),
        "explicit host memory save without background generation",
    )?;
    let skill = root.join("workspace");
    fs::write(
        skill.join("SKILL.md"),
        "---\nname: demo\ndescription: Test skill\n---\nfixture\n",
    )
    .unwrap();
    let stage = Stage::local(
        store.db(),
        Source::parse(skill.to_str().unwrap(), Target::Agent).unwrap(),
    )
    .unwrap();
    assert_eq!(b.inspect(&v, stage).unwrap().report().components.len(), 1);
    let image = antigem_media::pixels::ingest(
        store,
        crate::p07::image(64, 64, 255).as_slice(),
        Default::default(),
        false,
    )
    .unwrap();
    let small = b.thumbnail(&v, &image.artifact.id, 32).unwrap();
    let mut range = ArtifactRange {
        artifact: small,
        offset: 0,
        length: 8,
    };
    assert_eq!(&*b.artifact(&v, &range).unwrap(), b"\x89PNG\r\n\x1a\n");
    range.artifact.session_id = SessionId::new("unrelated").unwrap();
    o.check(
        b.artifact(&v, &range).is_err(),
        "bounded image range refuses a different owner",
    )?;
    let settings = b
        .settings()
        .unwrap()
        .edit("/resources/history/visible_messages", Some(json!(20)))
        .unwrap();
    b.configure(&settings).unwrap();
    assert_eq!(store.db().budget().policy().history.visible_messages, 20);
    let receipt = accepted(b.submit(&v, &send(&b, "pressure"), now).unwrap());
    b.vault_changed(Some(3), now).unwrap();
    let review = b.preview(&v, now).unwrap();
    b.pressure().unwrap();
    assert!(b.approve(&v, &review.ticket, now).is_err());
    drop(review);
    let pool = store.db().budget();
    let used = pool.stats();
    let fill = pool
        .reserve(Kind::Cache, None, 60 * MIB - used.current + used.control)
        .unwrap();
    assert!(b.preview(&v, now).is_err());
    let stop = cmd(
        &b,
        "stop",
        Action::Stop {
            run_id: receipt.run_id,
        },
    );
    b.detach(&v).unwrap();
    assert!(b.interrupt(&send(&b, "not-stop"), now).is_err());
    accepted(b.interrupt(&stop, now).unwrap());
    let v = b.attach(0).unwrap();
    drop(fill);
    let mut v = v;
    for _ in 0..100 {
        b.detach(&v).unwrap();
        v = b.attach(0).unwrap();
        let bytes = b.batch(&v).unwrap();
        let page: Page = decode(&bytes).unwrap();
        b.acknowledge(&v, page.cursor).unwrap();
    }
    let stats = b.resources();
    o.metrics = json!({"rotations":100,"peak":stats.peak,"evictions":stats.evictions,"denied":stats.blocked});
    o.check(
        stats.peak <= 64 * MIB
            && stats.evictions > 0
            && stats.blocked > 0
            && b.summary().unwrap().phase == Phase::Idle,
        "pressure drops preview, preserves stop and supports 100 reattachments",
    )
}

pub(super) fn exit_after_send() -> Check {
    let root = Path::new(".");
    if !root.join("host-fixture").is_file() || root.join("vault/agent.sqlite").exists() {
        return Err("isolated host required".into());
    }
    let (store, p) = setup(root);
    let mut b = open(&store, &p, vec![]);
    let v = b.attach(0).unwrap();
    let now = Clock::default();
    b.vault_changed(Some(7), now).unwrap();
    b.submit(&v, &send(&b, "exit"), now).unwrap();
    let r = start(&mut b, &v, now);
    assert!(upload(&mut b, &r, now).to_string().contains("task exit"));
    let mut marker = fs::File::create_new("observed").unwrap();
    std::io::Write::write_all(&mut marker, b"1").unwrap();
    marker.sync_all().unwrap();
    std::process::exit(79)
}
fn interrupt(store: &SqlStore, mut p: Profile, mut now: Clock, o: &mut Observed) -> Check {
    p.stream = true;
    p.recovery.slow_warning_ms = Some(500);
    let mut b = open(store, &p, vec![]);
    let v = b.attach(0).unwrap();
    let r = accepted(b.submit(&v, &send(&b, "interruption"), now).unwrap());
    b.vault_changed(Some(1), now).unwrap();
    let route = start(&mut b, &v, now);
    let mut forged = route.clone();
    forged.destination = "https://unexpected.invalid".into();
    assert_eq!(
        b.upload(&forged, 0, &mut [0; 8], now),
        Err(Error::StaleReply)
    );
    upload(&mut b, &route, now);
    b.headers(&route, 200, now).unwrap();
    now.advance(501);
    b.tick(&route, now).unwrap();
    b.tick(&route, now).unwrap();
    let payload =
        "data: {\"choices\":[{\"delta\":{\"content\":\"partial 🌱\\n\"}}]}\n\n".as_bytes();
    for (offset, byte) in payload.iter().enumerate() {
        b.receive(&route, offset as u64, std::slice::from_ref(byte), now)
            .unwrap();
    }
    b.detach(&v).unwrap();
    let stop = cmd(&b, "stop", Action::Stop { run_id: r.run_id });
    let stopped = accepted(b.interrupt(&stop, now).unwrap());
    let again = accepted(b.interrupt(&stop, now).unwrap());
    assert_eq!(stopped, again);
    let next = b.attach(0).unwrap();
    let page: Page = decode(&b.batch(&next).unwrap()).unwrap();
    o.check(
        page.events
            .iter()
            .filter(|e| matches!(e.data, Data::ResponseSlow { .. }))
            .count()
            == 1
            && page
                .events
                .iter()
                .any(|e| matches!(&e.data,Data::TextDelta{text} if text.contains("partial")))
            && page.events.iter().filter(|e| e.data.terminal()).count() == 1,
        "one slow warning and one terminal across background stop",
    )?;
    o.check(
        b.summary().unwrap().phase == Phase::Review
            && b.finish(&route, now).is_err()
            && b.resources().provider_attempts == 0,
        "post-upload interrupt fences late callbacks and preserves delivery uncertainty",
    )?;
    o.requests = 1;
    Ok(())
}
async fn side(store: &SqlStore, mut p: Profile, now: Clock, o: &mut Observed) -> Check {
    use antigem_native::http::{Client, EphemeralVault};
    use std::{rc::Rc, sync::Arc, time::Duration};
    let peer = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    p.endpoint = format!("http://{}/chat", peer.local_addr().unwrap());
    p.credential = None;
    let mut b = open(store, &p, vec![]);
    let v = b.attach(0).unwrap();
    let main = accepted(b.submit(&v, &send(&b, "main"), now).unwrap());
    let route = start(&mut b, &v, now);
    let before = b.summary().unwrap().cursor;
    let client = Rc::new(Client::new(
        Arc::new(EphemeralVault::default()),
        Privacy::default(),
    ));
    let question = "volatile-only-side-question";
    let review = b.review_side(&v, client.clone(), question, now).unwrap();
    assert!(review.preview().unwrap().contains(question));
    let task = b.approve_side(&v, review).unwrap();
    let server = async {
        let (mut socket, body) = crate::p13::next(&peer, false).await;
        assert!(
            body.to_string().contains(question)
                && body["store"] == false
                && body.get("tools").is_none()
        );
        crate::p13::reply(&mut socket, crate::p13::say("volatile-only-answer")).await;
    };
    let (answer, ()) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(task.run(), server)
    })
    .await
    .unwrap();
    assert_eq!(answer.unwrap().text(), "volatile-only-answer");
    let review = b.review_side(&v, client, question, now).unwrap();
    let second = b.approve_side(&v, review).unwrap();
    b.detach(&v).unwrap();
    assert!(matches!(second.run().await, Err(Error::Cancelled)));
    let next = b.attach(0).unwrap();
    o.check(
        before == b.summary().unwrap().cursor && b.countdown(&next, now).unwrap().is_some(),
        "side answer and cancelled second ticket leave main request in place",
    )?;
    b.failed(&route, Class::Quota, 0, now).unwrap();
    let mut out = vec![];
    store.export(&mut out).unwrap();
    o.check(
        !String::from_utf8(out).unwrap().contains("volatile-only") && main.durable,
        "neither side text entered export",
    )?;
    o.requests = 1;
    Ok(())
}
