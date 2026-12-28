use super::*;
use antigem_contract::*;
use antigem_engine::{
    Clock,
    budget::{Budget, MIB},
};
use antigem_providers::privacy::Privacy;
use antigem_store::{Database, SqlStore, portable::*};
use std::{os::unix::fs::PermissionsExt, path::Path};
mod checks;
const REQUEST: &str = "Continue unchanged 🌱\nKeep the entire current request.";
const SECRET: &str = "private-fact-7583";
fn id(s: &str) -> RequestId {
    RequestId::new(s).unwrap()
}
fn actor() -> ActorId {
    ActorId::new("operator").unwrap()
}
fn safe() -> Privacy {
    let mut p = Privacy::default();
    p.register(SECRET.into()).unwrap();
    p
}
fn make(db: &Database, label: &str, runtime: Runtime, workspace: &str) -> Native {
    let local:Binding=serde_json::from_value(json!({
        "threadId":format!("origin-{label}"),"sessionId":label,"ownerGeneration":1,
        "host":"desktop","provider":label,"profile":label,"workspace":workspace,"account":format!("account-{label}")
    })).unwrap();
    db.create(&actor(), local.clone()).unwrap();
    Native {
        local,
        runtime,
        instance: id(label),
        native_id: SessionId::new(format!("native-{label}")).unwrap(),
        model: "basic".into(),
        generation: 1,
    }
}
fn store(db: &Database, n: &Native) -> SqlStore {
    db.attach(&actor(), &n.local.session_id).unwrap()
}
fn open(db: &Database, label: &str) -> (Thread, Native, Native) {
    let a = make(db, &format!("first-{label}"), Runtime::Codex, "project");
    let b = make(
        db,
        &format!("second-{label}"),
        Runtime::ClaudeCode,
        "project",
    );
    (
        db.create_thread(actor(), ThreadId::new(label).unwrap(), a.clone(), safe())
            .unwrap(),
        a,
        b,
    )
}
fn queue(db: &Database, n: &Native) -> Command {
    let c = Command {
        schema_version: VERSION,
        expected_owner_generation: n.local.owner_generation,
        thread_id: n.local.thread_id.clone(),
        session_id: n.local.session_id.clone(),
        client_request_id: id("old-queue"),
        action: Action::Send {
            text: "only first account".into(),
            profile_revision: 1,
        },
    };
    store(db, n).queue(&c).unwrap();
    c
}
fn add(t: &Thread, db: &Database, n: &Native, class: Class, text: &str) {
    let s = store(db, n);
    s.import(&[("note", text)]).unwrap();
    let view = t.status().unwrap();
    let pos = s.message_count().unwrap();
    let turn = Turn {
        source: n.clone(),
        receipt: id(&format!("native-{}", view.tip + 1)),
        parts: vec![Part {
            class,
            position: Some(pos),
        }],
    };
    assert_eq!(t.confirm(view.revision, &turn).unwrap(), view.tip + 1);
    assert_eq!(t.confirm(view.revision, &turn).unwrap(), view.tip + 1);
}
fn plan(t: &Thread, n: &Native, policy: Policy) -> Plan {
    let status = t.status().unwrap();
    let evidence = match t.route(&n.local.session_id) {
        Ok(r) if r.native.local.session_id == status.current.native.local.session_id => {
            Evidence::Live { through: r.cursor }
        }
        Ok(r) => Evidence::Resumed { through: r.cursor },
        Err(Error::Unavailable) => Evidence::Empty,
        Err(e) => panic!("{e:?}"),
    };
    Plan {
        revision: status.revision,
        nonce: id(&format!("proposal-{}", status.revision)),
        request: REQUEST.into(),
        policy,
        edits: vec![],
        after: 0,
        offer: Offer {
            target: n.clone(),
            authorized: true,
            evidence,
            quiescent: true,
            profile_revision: 1,
            tools_revision: 5,
            allow_model_change: false,
            limits: Limits {
                window: 8192,
                history: 4096,
                instructions: 300,
                tools: 500,
                attachments: 42,
                overhead: 10,
                response: 1024,
                margin: 100,
                input_micros_per_million: Some(500_000),
                output_micros_per_million: Some(1_000_000),
            },
        },
    }
}
fn observed(p: &Plan, preview: &Preview, outcome: Outcome) -> Observation {
    Observation {
        nonce: p.nonce.clone(),
        stamp: preview.stamp.clone(),
        target: p.offer.target.clone(),
        proof: id(&format!("proof-{}", p.revision)),
        outcome,
    }
}
fn success() -> Outcome {
    Outcome::Delivered {
        reply: Some("new outcome".into()),
        share: true,
        partial: false,
    }
}
fn send(t: &Thread, p: &Plan, o: &mut Observed) -> Preview {
    let r = t.preview(p).unwrap();
    let delivery = t.dispatch(p, &r.stamp).unwrap();
    assert_eq!(delivery.text(), r.text);
    o.requests += 1;
    t.observe(&observed(p, &r, success())).unwrap();
    r
}
pub(super) fn run(case: &Case, seed: u64, root: &Path, o: &mut Observed) -> Check {
    let path = root.join("vault");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    let before = Budget::process().stats().current;
    {
        let db = Database::open(&path, Budget::process()).unwrap();
        match case.id.as_str() {
            "handoff-round-trip" => {
                let mut variants = ["resume", "lost", "uncertain"];
                variants.rotate_left((seed % 3) as usize);
                for label in variants {
                    o.schedule.push(label.into());
                    trip(&path, label, o)?;
                }
                o.metrics = json!({"billingObservation":500000,"priorTurns":18,"otherTurns":[19,20,21,22],"modelSummaries":0,"quotaRejections":3,"replays":0});
            }
            "handoff-modes" => checks::modes(&db, o)?,
            "handoff-policy" => checks::policy(&db, o)?,
            "handoff-privacy" => checks::privacy(&db, o)?,
            "handoff-long" => checks::long(&db, &path, o)?,
            "handoff-acp" => checks::acp(&db, &root.join("workspace"), o)?,
            _ => return Err("portable case".into()),
        }
        db.integrity().unwrap();
    }
    o.check(
        Budget::process().stats().current == before,
        "all history, handoff and adapter leases returned",
    )
}

fn trip(path: &Path, label: &str, o: &mut Observed) -> Check {
    let db = Database::open(path, Budget::process()).unwrap();
    let (t, a, b) = open(&db, label);
    for i in 1..=18 {
        let (class, text) = match i {
            1 => (Class::Constraint, "never change the schema"),
            3 => (Class::Private, SECRET),
            4 => (Class::Attachment, "file-canary"),
            5 => (Class::Continuation, "continuation-canary"),
            6 => (Class::ToolLog, "tool-canary"),
            7 => (Class::Partial, "partial-canary"),
            14 => (Class::FileOutcome, "updated src/lib.rs"),
            _ => (Class::Text, "routine activity"),
        };
        add(&t, &db, &a, class, text)
    }
    let pinned = queue(&db, &a);
    let first = plan(&t, &a, Policy::Full);
    let r = t.preview(&first).unwrap();
    assert!(r.manifest.included.is_empty());
    let attempt = t.dispatch(&first, &r.stamp).unwrap();
    assert_eq!(attempt.manifest().target, a);
    o.requests += 1;
    let quota = observed(&first, &r, Outcome::QuotaRejected);
    t.observe(&quota).unwrap();
    assert_eq!(t.audit(&first.nonce).unwrap().stage, "quota_rejected");
    assert_eq!(t.status().unwrap().tip, 18);
    assert_eq!(t.status().unwrap().current.native, a);
    let mut second = plan(&t, &b, Policy::Smart);
    second.offer.limits.history = 380;
    let review = t.preview(&second).unwrap();
    let payload: Value = serde_json::from_str(&review.text).unwrap();
    assert_eq!(payload["request"], REQUEST);
    assert!(review.manifest.included.contains(&1) && review.manifest.included.contains(&14));
    assert!(
        review
            .manifest
            .omitted
            .iter()
            .any(|r| r.why == Omission::Budget)
    );
    assert!(
        !review.text.contains("canary")
            && !review.text.contains(SECRET)
            && !review.text.contains("old-queue")
    );
    assert!(review.manifest.estimated_input < 2048 && review.manifest.estimated_micros.is_some());
    let middle = t.dispatch(&second, &review.stamp).unwrap();
    assert_eq!(middle.manifest().target.runtime, Runtime::ClaudeCode);
    assert_eq!(t.status().unwrap().current.cursor, 18);
    o.requests += 1;
    t.observe(&observed(&second, &review, success())).unwrap();
    for i in 20..=22 {
        add(&t, &db, &b, Class::Text, &format!("middle {i}"));
    }
    let current = t.status().unwrap();
    assert_eq!(current.thread.as_str(), label);
    assert_eq!(current.tip, 22);
    assert_eq!(current.current.native, b);
    assert_eq!(t.route(&a.local.session_id).unwrap().cursor, 18);
    assert_eq!(store(&db, &a).next_queued().unwrap(), Some(pinned.clone()));
    assert_eq!(store(&db, &b).next_queued().unwrap(), None);
    assert_eq!(store(&db, &b).message_count().unwrap(), 5);
    assert!(t.turns(18).unwrap().iter().all(|(_, v)| v.source == b));
    o.check(
        t.status().unwrap().current.native == b,
        "quota rejection preserved the request and old queue, no exhausted-provider summary",
    )?;
    if label == "lost" {
        t.lost(current.revision, &a.local.session_id).unwrap();
        let retry = plan(&t, &a, Policy::Full);
        assert_eq!(t.preview(&retry).unwrap_err(), Error::Unavailable);
        let new = make(&db, "new-session", Runtime::Codex, "project");
        let fresh = plan(&t, &new, Policy::Fresh);
        let proposed = t.preview(&fresh).unwrap();
        assert!(proposed.manifest.included.is_empty() && proposed.manifest.boundary == 22);
        t.decline(&fresh.nonce).unwrap();
        return o.check(
            t.status().unwrap().current == current.current && t.routes(None).unwrap().len() == 2,
            "lost session demanded a fresh preview, declining preserved Claude",
        );
    }
    let back = plan(&t, &a, Policy::Full);
    let consent = t.preview(&back).unwrap();
    assert_eq!(consent.manifest.transition, Transition::RestartResume);
    assert_eq!(consent.manifest.included, vec![19, 20, 21, 22]);
    let apply = t.dispatch(&back, &consent.stamp).unwrap();
    assert!(!apply.text().contains("schema"));
    assert_eq!(t.route(&a.local.session_id).unwrap().cursor, 18);
    o.requests += 1;
    let proof = observed(&back, &consent, success());
    drop((apply, t, db));
    let db = Database::open(path, Budget::process()).unwrap();
    let t = db
        .thread(actor(), ThreadId::new(label).unwrap(), safe())
        .unwrap();
    if label == "uncertain" {
        assert_eq!(
            t.dispatch(&back, &consent.stamp).unwrap_err(),
            Error::DeliveryUnknown
        );
        assert_eq!(t.decline(&back.nonce), Err(Error::DeliveryUnknown));
        assert_eq!(
            t.preview(&plan(&t, &b, Policy::Full)).unwrap_err(),
            Error::DeliveryUnknown
        );
        assert_eq!(t.status().unwrap().current.native, b);
        assert_eq!(t.audit(&back.nonce).unwrap().stage, "dispatched");
        assert_eq!(
            store(&db, &a).claim(Clock::default()).err(),
            Some(Error::RequestConflict)
        );
        o.check(
            t.route(&a.local.session_id).unwrap().cursor == 18,
            "lost reply suspended delivery and blocked a second owner across reopen",
        )?;
    }
    t.observe(&proof).unwrap();
    t.observe(&proof).unwrap();
    let status = t.status().unwrap();
    assert_eq!(status.current.native, a);
    assert_eq!(status.current.cursor, 23);
    assert_eq!(store(&db, &a).next_queued().unwrap(), Some(pinned));
    o.check(
        status.thread.as_str() == label && status.tip == 23 && status.pending.is_none(),
        "only turns 19 through 22 crossed back, one confirmed new turn",
    )
}
