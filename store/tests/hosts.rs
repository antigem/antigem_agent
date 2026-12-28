//! Cross-platform contract replay, on the current OS only. Each execution
//! identity has its own store and an independent viewer projection.
#![cfg(unix)]
use antigem_contract::*;
use antigem_engine::{
    Clock,
    budget::{Budget, Resources},
};
use antigem_providers::privacy::Privacy;
use antigem_store::{Database, hosts::*};
use std::os::unix::fs::PermissionsExt;

fn setup() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let db = Database::open(dir.path(), Budget::new(Resources::default()).unwrap()).unwrap();
    (dir, db)
}
fn connect(host: &mut Authority, generation: u64) -> (Channel, Channel) {
    let peer = Peer {
        installation: HostId::new("viewer").unwrap(),
        profile: ProfileId::new("selected").unwrap(),
        pin_revision: 1,
        connection_generation: generation,
        actor: ActorId::new("reader").unwrap(),
        principal: Principal::Human,
    };
    let viewer = Channel::viewer(peer.clone(), host.endpoint().clone()).unwrap();
    (host.connect(peer).unwrap(), viewer)
}
fn allow(host: &mut Authority, c: &Channel, frame: &Frame) -> Grant {
    let r = host.review(c, &frame.bytes().unwrap(), 10).unwrap();
    if host.endpoint().platform == Platform::HeadlessLinux {
        host.provision_once(r.operator_key(), 80, 10).unwrap();
        host.from_policy(r, 10).unwrap()
    } else {
        let stamp = r.stamp().to_owned();
        host.approve(r, &stamp, 10).unwrap()
    }
}
fn send(c: &Channel) -> Frame {
    c.request(
        RequestId::new("same").unwrap(),
        Operation::Send {
            text: "one request".into(),
        },
        90,
    )
}
#[test]
fn every_registration_reconnects_with_one_durable_turn() {
    for row in matrix() {
        let (_exec, db) = setup();
        let (_client, local) = setup();
        let client = HostId::new("viewer").unwrap();
        let actor = ActorId::new("reader").unwrap();
        let owner = HostId::new("execution").unwrap();
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../examples/replay.json")).unwrap();
        let mut binding: Binding = serde_json::from_value(fixture["binding"].clone()).unwrap();
        binding.host = owner.clone();
        binding.owner_generation = 1;
        let s = db.create(&actor, binding.clone()).unwrap();
        let standalone = local
            .create(
                &actor,
                Binding {
                    host: client.clone(),
                    ..binding
                },
            )
            .unwrap();
        standalone.import(&[("user", "only on viewer")]).unwrap();
        let directory = local.directory(actor, client, ThreadId::new("visible").unwrap());
        let name = RequestId::new("root-handle").unwrap();
        let spec = Registration {
            execution: owner.clone(),
            storage: owner.clone(),
            consent: owner.clone(),
            credentials: owner,
            platform: row.platform,
            root: row.root,
            resource: name.clone(),
            enabled: row.possible,
            revision: 1,
            profile_revision: 1,
        };
        let mut host = Authority::open(s.clone(), spec.clone(), Privacy::default()).unwrap();
        host.availability(&name, true).unwrap();
        host.credential(1, 1000).unwrap();
        let (sender, receiver) = connect(&mut host, 1);
        let review = directory.stage(0, Target::Linked(&receiver)).unwrap();
        directory
            .select(Target::Linked(&receiver), &review, review.stamp())
            .unwrap();
        let request = send(&receiver);
        directory.sending(&receiver, &request).unwrap();
        let g = allow(&mut host, &sender, &request);
        let Start::Ready(ticket) = host.begin(g, 10).unwrap() else {
            panic!()
        };
        let mut engine = s.engine(vec![], 1).unwrap();
        let clock = Clock {
            unix_ms: 10,
            monotonic_ms: 10,
        };
        let issued = host.accept(ticket, &mut engine, clock).unwrap();
        engine
            .local_answer("independent answer".into(), clock)
            .unwrap();
        host.disconnect(&sender).unwrap();
        directory.connectivity(&receiver, false).unwrap();
        assert!(directory.received(&receiver, &issued.receipt).is_err());
        assert!(directory.stage(1, Target::Standalone(&standalone)).is_err());
        drop(host);
        let mut host = Authority::reopen(s.clone(), spec, Privacy::default()).unwrap();
        host.availability(&name, true).unwrap();
        host.credential(2, 1000).unwrap();
        let (sender, receiver) = connect(&mut host, 2);
        directory.connectivity(&receiver, true).unwrap();
        let again = send(&receiver);
        let g = allow(&mut host, &sender, &again);
        let Start::Recorded(saved) = host.begin(g, 10).unwrap() else {
            panic!()
        };
        assert_eq!(issued.receipt, saved);
        directory.received(&receiver, &saved).unwrap();
        assert_eq!(s.message_count().unwrap(), 2);
        assert_eq!(standalone.message_count().unwrap(), 1);
        let read = receiver.request(
            RequestId::new("watch").unwrap(),
            Operation::History { after: 0 },
            90,
        );
        let g = allow(&mut host, &sender, &read);
        let mut sub = host.subscribe(g, 10).unwrap();
        let bytes = host.pull(&mut sub, 10).unwrap().unwrap().to_vec();
        let ack = directory
            .consume(
                &receiver,
                sub.id(),
                &bytes,
                &Privacy::default(),
                |entries| {
                    assert_eq!(
                        entries.last().unwrap().reply.as_deref(),
                        Some("independent answer")
                    );
                    Ok(())
                },
            )
            .unwrap();
        host.ack(&mut sub, &ack, 10).unwrap();
        assert_eq!(sub.cursor(), s.summary().unwrap().cursor);
        host.disable(Service::History, true).unwrap();
        assert_eq!(host.pull(&mut sub, 10), Err(Error::Denied));
    }
}
