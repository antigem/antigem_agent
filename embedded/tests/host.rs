#![cfg(unix)]
use antigem_contract::*;
use antigem_embedded::{Backend, Grant, Operation, Submission};
use antigem_engine::{
    Clock,
    budget::{Budget, Resources},
};
use antigem_providers::{
    plan::{Preset, Profile, Source, SourceKind},
    privacy::Privacy,
};
use antigem_store::{Database, SqlStore};
use std::os::unix::fs::PermissionsExt;

fn setup() -> (tempfile::TempDir, SqlStore, Profile, HostCapabilities) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let db = Database::open(dir.path(), Budget::new(Resources::default()).unwrap()).unwrap();
    let mut profile = Profile::preset(
        Preset::Coding,
        "https://fixture.invalid/model".into(),
        "example".into(),
    );
    profile.sources.push(Source {
        id: "project".into(),
        kind: SourceKind::Project,
        enabled: true,
        required: true,
        revision: 1,
        text: Some("Reviewed project guidance".into()),
    });
    let binding = Binding {
        thread_id: ThreadId::new("thread").unwrap(),
        session_id: SessionId::new("local").unwrap(),
        host: HostId::new("device").unwrap(),
        workspace: WorkspaceId::new("workspace").unwrap(),
        provider: profile.provider.clone(),
        account: profile.account.clone(),
        profile: profile.id.clone(),
        owner_generation: 1,
    };
    let caps = HostCapabilities {
        host: binding.host.clone(),
        generation: 1,
        available: vec![
            Capability::Consent,
            Capability::History,
            Capability::Streaming,
            Capability::Cancel,
        ],
        max_batch_bytes: 4096,
    };
    let store = db.create(&ActorId::new("owner").unwrap(), binding).unwrap();
    (dir, store, profile, caps)
}

#[test]
fn wrong_bindings_and_missing_atomic_edit_fail_closed() {
    let (_dir, store, p, caps) = setup();
    let grant = Grant {
        name: "host_replace".into(),
        handle: RequestId::new("selection").unwrap(),
        description: "Selected file".into(),
        revision: 1,
        expires_ms: 60000,
        operation: Operation::AtomicReplace,
    };
    assert!(matches!(
        Backend::open(
            store.clone(),
            p.clone(),
            caps.clone(),
            Privacy::default(),
            vec![grant]
        ),
        Err(Error::Denied)
    ));
    let mut wrong = caps.clone();
    wrong.generation += 1;
    assert!(matches!(
        Backend::open(store.clone(), p.clone(), wrong, Privacy::default(), vec![]),
        Err(Error::WrongBinding)
    ));
    let mut wrong = p.clone();
    wrong.account = AccountId::new("unrelated").unwrap();
    assert!(matches!(
        Backend::open(
            store.clone(),
            wrong,
            caps.clone(),
            Privacy::default(),
            vec![]
        ),
        Err(Error::WrongBinding)
    ));
    let original = Backend::open(
        store.clone(),
        p.clone(),
        caps.clone(),
        Privacy::default(),
        vec![],
    )
    .unwrap();
    let mut edited = p;
    edited.model = "unreviewed".into();
    assert!(matches!(
        Backend::open(store, edited, caps, Privacy::default(), vec![]),
        Err(Error::RevisionConflict)
    ));
    assert_eq!(original.summary().unwrap().cursor, 0);
}

#[test]
fn detail_and_consent_stay_bound_to_viewer_and_route() {
    let (_dir, store, p, caps) = setup();
    let mut host = Backend::open(store, p, caps, Privacy::default(), vec![]).unwrap();
    let now = Clock::default();
    let viewer = host.attach(0).unwrap();
    let binding = host.binding();
    let mut command = Command {
        schema_version: VERSION,
        client_request_id: RequestId::new("one").unwrap(),
        thread_id: binding.thread_id.clone(),
        session_id: binding.session_id.clone(),
        expected_owner_generation: 1,
        action: Action::Send {
            profile_revision: 1,
            text: "x".repeat(8192),
        },
    };
    let bytes = encode(&command).unwrap();
    command.thread_id = ThreadId::new("wrong").unwrap();
    assert_eq!(
        host.submit(&viewer, &encode(&command).unwrap(), now),
        Err(Error::WrongBinding)
    );
    assert!(matches!(
        host.submit(&viewer, &bytes, now).unwrap(),
        Submission::Accepted(_)
    ));
    let raw = host.batch(&viewer).unwrap();
    let page: Page = decode(&raw).unwrap();
    assert!(raw.len() <= 4096 && matches!(page.events[0].data, Data::DetailAvailable { .. }));
    let event = host.detail(&viewer, page.cursor).unwrap();
    assert!(matches!(event.data,Data::TurnAccepted{text} if text.len()==8192));
    host.vault_changed(Some(7), now).unwrap();
    let prior = host.preview(&viewer, now).unwrap();
    assert!(prior.text.contains("Reviewed project guidance"));
    let next = host.attach(0).unwrap();
    assert!(host.approve(&viewer, &prior.ticket, now).is_err());
    assert!(host.approve(&next, &prior.ticket, now).is_err());
    let approved = host.preview(&next, now).unwrap();
    let route = host.approve(&next, &approved.ticket, now).unwrap();
    assert_eq!(route.vault_version, Some(7));
    assert!(host.upload(&route, 1, &mut [0; 8], now).is_err());
    host.vault_changed(None, now).unwrap();
    assert!(host.upload(&route, 0, &mut [0; 8], now).is_err());
    assert_eq!(host.resources().provider_attempts, 0);
}
