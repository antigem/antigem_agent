//! Only harness-owned identities can enter these ports. Peers share neither
//! a store nor a workspace. No bridge, sockets, Kotlin or emulator.
use super::*;
use antigem_contract::*;
use antigem_engine::{
    Clock, Frame as ModelFrame,
    budget::{Budget, MIB},
};
use antigem_providers::privacy::Privacy;
use antigem_store::{Database, SqlStore, hosts::*};
use std::{os::unix::fs::PermissionsExt, path::Path};
mod effects;
mod recovery;
const NOW: u64 = 1000;
const SECRET: &str = "private-link-canary-7189";
fn safe() -> Privacy {
    let mut p = Privacy::default();
    p.register(SECRET.into()).unwrap();
    p
}
fn id(s: &str) -> RequestId {
    RequestId::new(s).unwrap()
}
fn owner() -> ActorId {
    ActorId::new("operator").unwrap()
}
fn host(s: &str) -> HostId {
    HostId::new(s).unwrap()
}
fn peer(name: &str, generation: u64) -> Peer {
    Peer {
        installation: host(name),
        profile: ProfileId::new("viewer").unwrap(),
        pin_revision: 3,
        connection_generation: generation,
        actor: owner(),
        principal: Principal::Human,
    }
}
fn database(root: &Path, name: &str) -> Database {
    let path = root.join(name);
    fs::create_dir_all(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    Database::open(&path, Budget::process()).unwrap()
}
fn binding(name: &str) -> Binding {
    serde_json::from_value(json!({"host":name,"ownerGeneration":1,"sessionId":"shared-id",
        "threadId":"chat","workspace":"workspace","account":"account","profile":"profile","provider":"offline"})).unwrap()
}
fn config(name: &str, platform: Platform) -> Registration {
    let row = matrix()
        .into_iter()
        .find(|r| r.platform == platform && r.root != Root::ChatOnly)
        .unwrap();
    Registration {
        platform,
        root: row.root,
        execution: host(name),
        storage: host(name),
        credentials: host(name),
        consent: host(name),
        resource: id(&format!("resource-{name}")),
        revision: 1,
        profile_revision: 7,
        enabled: row.possible,
    }
}
fn create(root: &Path, name: &str, platform: Platform) -> (SqlStore, Registration, Authority) {
    let db = database(root, name);
    let s = db.create(&owner(), binding(name)).unwrap();
    let spec = config(name, platform);
    let authority = active(&s, &spec);
    (s, spec, authority)
}
fn active(s: &SqlStore, spec: &Registration) -> Authority {
    let mut authority = Authority::open(s.clone(), spec.clone(), safe()).unwrap();
    authority.availability(&spec.resource, true).unwrap();
    authority.credential(1, 60000).unwrap();
    authority
}
fn connect(authority: &mut Authority, n: u64) -> Channel {
    authority.connect(peer("phone", n)).unwrap()
}
fn viewer(c: &Channel) -> Channel {
    Channel::viewer(c.peer().clone(), c.endpoint().clone()).unwrap()
}
fn directory(db: &Database) -> Directory {
    db.directory(owner(), host("phone"), ThreadId::new("visible").unwrap())
}
fn select(d: &Directory, n: u64, target: Target<'_>) {
    let stage = d
        .stage(
            n,
            match target {
                Target::Linked(c) => Target::Linked(c),
                Target::Standalone(s) => Target::Standalone(s),
            },
        )
        .unwrap();
    assert_eq!(d.select(target, &stage, stage.stamp()).unwrap(), n + 1)
}
fn review(a: &Authority, c: &Channel, f: &Frame, at: u64) -> Review {
    a.review(c, &f.bytes().unwrap(), at).unwrap()
}
fn grant(a: &Authority, c: &Channel, f: &Frame, at: u64) -> Grant {
    let r = review(a, c, f, at);
    let stamp = r.stamp().to_owned();
    a.approve(r, &stamp, at).unwrap()
}
fn frame(c: &Channel, k: &str, op: Operation) -> Frame {
    c.request(id(k), op, 50000)
}
fn allow(a: &Authority, c: &Channel, k: &str, op: Operation) -> Grant {
    grant(a, c, &frame(c, k, op), NOW)
}
fn ready(a: &mut Authority, g: Grant) -> Box<Ticket> {
    match a.begin(g, NOW).unwrap() {
        Start::Ready(t) => t,
        _ => panic!("unexpected receipt"),
    }
}
fn process() -> Operation {
    Operation::Process {
        definition: id("registered"),
        revision: 4,
    }
}
fn send() -> Operation {
    Operation::Send {
        text: "explicit prompt".into(),
    }
}
fn clock() -> Clock {
    Clock {
        unix_ms: NOW,
        monotonic_ms: NOW,
    }
}
fn turn(store: &SqlStore, n: u64, answer: &[&str]) {
    let b = store.binding();
    let mut engine = store.engine(vec![], 1).unwrap();
    let cmd = Command {
        schema_version: VERSION,
        client_request_id: id(&format!("local-{n}")),
        thread_id: b.thread_id.clone(),
        session_id: b.session_id.clone(),
        expected_owner_generation: b.owner_generation,
        action: Action::Send {
            profile_revision: 7,
            text: format!("question {n}"),
        },
    };
    engine.submit(store.actor(), &cmd, clock()).unwrap();
    let ticket = engine.dispatch(clock()).unwrap();
    for s in answer {
        engine
            .receive(&ticket, ModelFrame::Text((*s).into()), clock())
            .unwrap()
    }
    engine.receive(&ticket, ModelFrame::Done, clock()).unwrap();
}
pub(super) fn run(case: &Case, seed: u64, root: &Path, o: &mut Observed) -> Check {
    let baseline = Budget::process().stats().current;
    match case.id.as_str() {
        "host-matrix" => capabilities(root, o)?,
        "host-loss" => effects::lost(root, o)?,
        "host-revoke" => effects::revoke(root, seed, o)?,
        "host-headless" => effects::headless(root, o)?,
        "host-decision" => effects::decision(root, o)?,
        "host-stream" => recovery::stream(root, seed, o)?,
        "host-migrate" => recovery::migrate(root, o)?,
        "host-crash" => recovery::crash(root, seed, o)?,
        "host-ownership" => recovery::ownership(root, o)?,
        _ => return Err("unknown host case".into()),
    }
    o.check(
        Budget::process().stats().current == baseline,
        "authority, packet, admission and viewer leases dropped",
    )
}
fn capabilities(root: &Path, o: &mut Observed) -> Check {
    let rows = matrix();
    assert_eq!(rows.len(), 18);
    for (n, row) in rows.into_iter().enumerate() {
        let name = format!("target-{n}");
        let s = database(root, &name)
            .create(&owner(), binding(&name))
            .unwrap();
        let mut reg = config(&name, row.platform);
        reg.root = row.root;
        reg.enabled = row.possible;
        assert_eq!(
            reg.enabled.contains(&Service::Camera),
            row.root == Root::Document
        );
        assert_eq!(
            reg.enabled.contains(&Service::Process),
            !matches!(row.root, Root::Document | Root::ChatOnly)
        );
        assert_eq!(
            reg.enabled.contains(&Service::Save),
            row.root != Root::ChatOnly
        );
        for role in 0..4 {
            let mut bad = reg.clone();
            let other = host("phone");
            match role {
                0 => bad.execution = other,
                1 => bad.credentials = other,
                2 => bad.storage = other,
                _ => bad.consent = other,
            }
            assert_eq!(bad.validate(s.binding()), Err(Error::WrongBinding));
        }
        let mut bad = reg.clone();
        bad.root = if row.root == Root::Termux {
            Root::Chroot
        } else {
            Root::Termux
        };
        if row.platform == Platform::Termux {
            bad.root = Root::Document
        }
        assert_eq!(bad.validate(s.binding()), Err(Error::Unsupported));
        let mut a = Authority::open(s.clone(), reg.clone(), safe()).unwrap();
        assert_eq!(a.connect(peer("phone", 1)), Err(Error::Unavailable));
        assert_eq!(
            a.availability(&id("missing"), true),
            Err(Error::WrongBinding)
        );
        a.availability(&reg.resource, true).unwrap();
        let c = connect(&mut a, 1);
        let v = viewer(&c);
        let f = frame(&v, "preview", send());
        assert_eq!(
            a.review(&c, &f.bytes().unwrap(), NOW).unwrap_err(),
            Error::Authentication
        );
        a.credential(4, 30000).unwrap();
        assert_eq!(
            a.review(&v, &f.bytes().unwrap(), NOW).unwrap_err(),
            Error::StaleOwner
        );
        assert!(a.review(&c, &vec![0; CHUNK + 1], NOW).is_err());
        let mut spoof = json!(f);
        spoof["actor"] = "admin".into();
        assert_eq!(
            a.review(&c, &encode(&spoof).unwrap(), NOW).unwrap_err(),
            Error::InvalidMessage
        );
        let mut wrong = f.clone();
        wrong.schema = 2;
        assert_eq!(
            a.review(&c, &wrong.bytes().unwrap(), NOW).unwrap_err(),
            Error::IncompatibleVersion
        );
        wrong = f.clone();
        wrong.deadline_ms = NOW;
        assert_eq!(
            a.review(&c, &wrong.bytes().unwrap(), NOW).unwrap_err(),
            Error::Expired
        );
        let r = review(&a, &c, &f, NOW);
        assert_eq!(a.approve(r, "wrong-stamp", NOW).unwrap_err(), Error::Denied);
        let camera = frame(
            &v,
            "photo",
            Operation::Camera {
                device: id("camera"),
            },
        );
        assert!(a.review(&c, &camera.bytes().unwrap(), NOW).is_err());
        a.foreground(true).unwrap();
        if reg.root == Root::Document {
            let g = grant(&a, &c, &camera, NOW);
            let ticket = ready(&mut a, g);
            a.foreground(false).unwrap();
            assert!(a.dispatch(ticket, NOW).is_err());
        } else {
            assert!(a.review(&c, &camera.bytes().unwrap(), NOW).is_err())
        }
        assert_eq!(a.connect(peer("phone", 1)), Err(Error::StaleOwner));
        a.disconnect(&c).unwrap();
        let c2 = connect(&mut a, 2);
        assert_eq!(
            a.review(&c2, &f.bytes().unwrap(), NOW).unwrap_err(),
            Error::WrongBinding
        );
        let mut old = peer("phone", 3);
        old.pin_revision = 2;
        assert_eq!(a.connect(old), Err(Error::StaleOwner));
        assert!(s.next_queued().unwrap().is_none());
    }
    o.metrics = json!({"platforms":9,"workspaceCombinations":18,"ownerMismatches":72});
    o.check(true,"18 capability bounds, no authority from pairing, no mismatched owners, no implicit platform service")
}

pub(super) fn exit_host() -> Check {
    let path = Path::new(".");
    let point =
        fs::read_to_string(path.join("isolated-link-host")).map_err(|_| "fixture marker")?;
    if !matches!(
        point.as_str(),
        "prepared" | "issued" | "applied" | "recorded"
    ) || path.join("desktop").exists()
        || path.join("only-effect").exists()
    {
        return Err("empty isolated link fixture required".into());
    }
    let (_, _, mut a) = create(path, "desktop", Platform::Linux);
    let c = connect(&mut a, 1);
    let grant = allow(&a, &c, "once", process());
    let ticket = ready(&mut a, grant);
    if point == "prepared" {
        std::process::exit(86)
    }
    let task = a.dispatch(ticket, NOW).unwrap();
    let permit = a.enter(&task, NOW).unwrap();
    assert_eq!(permit.action, &process());
    if point == "issued" {
        std::process::exit(86)
    }
    a.checkpoint(&task, NOW).unwrap();
    let mut marker = fs::File::create_new(path.join("only-effect")).unwrap();
    std::io::Write::write_all(&mut marker, b"1").unwrap();
    marker.sync_all().unwrap();
    if point == "recorded" {
        a.finish(task, Completion::Applied, None, NOW).unwrap();
    }
    std::process::exit(86)
}
