use antigem_contract::*;
use antigem_engine::*;
use serde_json::{Value, json};

fn setup(cap: usize) -> (Session<Memory>, ActorId, Command) {
    let data: Value = serde_json::from_str(include_str!("../../examples/replay.json")).unwrap();
    let actor = ActorId::new("reader").unwrap();
    let s = Session::new(
        Memory::new(4, cap),
        serde_json::from_value(data["binding"].clone()).unwrap(),
        actor.clone(),
        vec!["edit".into()],
        1,
    )
    .unwrap();
    (
        s,
        actor,
        serde_json::from_value(data["command"].clone()).unwrap(),
    )
}
fn call() -> Call {
    Call {
        id: CallId::new("c").unwrap(),
        name: "edit".into(),
        arguments: json!({}),
    }
}
#[test]
fn capacity_failure_is_atomic() {
    let (mut s, actor, command) = setup(512);
    assert_eq!(
        s.submit(&actor, &command, Clock::default()),
        Err(Error::Storage)
    );
    assert_eq!(s.state(), State::Idle);
    assert!(s.store().events().is_empty());
    assert!(
        s.store()
            .lookup(&actor, &command.client_request_id)
            .unwrap()
            .is_none()
    );
}
#[test]
fn denial_and_budget() {
    let (mut s, actor, cmd) = setup(32768);
    let now = Clock::default();
    s.submit(&actor, &cmd, now).unwrap();
    let id = s.dispatch(now).unwrap();
    s.receive(&id, Frame::Calls(vec![call()]), now).unwrap();
    s.review(&mut DenyAll, now).unwrap();
    assert!(s.begin(now).is_err());
    assert_eq!(s.request().unwrap().pairs[0].status, Status::Blocked);
    assert_eq!(s.dispatch(now), Err(Error::Budget));
    assert_eq!(s.state(), State::Finished);
    assert_eq!(
        s.store().page(PageRequest {
            owner_generation: 4,
            after: 99,
            limit: 1
        }),
        Err(Error::CursorGap)
    );
    assert_eq!(
        s.store().page(PageRequest {
            owner_generation: 3,
            after: 0,
            limit: 1
        }),
        Err(Error::StaleOwner)
    );
}
struct Approval;
impl Tools for Approval {
    fn review(&mut self, _: &Call) -> Review {
        Review::Confirm("edit".into())
    }
}
#[test]
fn expiry_or_cancel_after_intent() {
    for expired in [true, false] {
        let (mut s, actor, mut cmd) = setup(32768);
        let mut now = Clock::default();
        let run_id = s.submit(&actor, &cmd, now).unwrap().run_id;
        let id = s.dispatch(now).unwrap();
        s.receive(&id, Frame::Calls(vec![call()]), now).unwrap();
        s.review(&mut Approval, now).unwrap();
        let State::Waiting(decision_id) = s.state() else {
            panic!()
        };
        cmd.client_request_id = RequestId::new("approve").unwrap();
        cmd.action = Action::Decide {
            run_id: run_id.clone(),
            decision_id,
            allow: true,
        };
        if expired {
            now.advance(60000);
            assert_eq!(s.submit(&actor, &cmd, now), Err(Error::Expired));
            assert!(s.begin(now).is_err());
        } else {
            s.submit(&actor, &cmd, now).unwrap();
            let permit = s.begin(now).unwrap();
            assert!(s.begin(now).is_err());
            cmd.client_request_id = RequestId::new("stop").unwrap();
            cmd.action = Action::Stop { run_id };
            s.submit(&actor, &cmd, now).unwrap();
            assert_eq!(
                s.finish(permit, Status::Success, String::new(), None, now),
                Err(Error::StaleReply)
            );
            assert!(matches!(
                s.store().events().last().unwrap().data,
                Data::NeedsReview { .. }
            ));
        }
    }
}
#[test]
fn repeated_provider_call_or_usage() {
    let (mut s, actor, cmd) = setup(32768);
    let now = Clock::default();
    s.submit(&actor, &cmd, now).unwrap();
    let id = s.dispatch(now).unwrap();
    for _ in 0..2 {
        s.receive(
            &id,
            Frame::Usage {
                input: 5,
                output: 10,
            },
            now,
        )
        .unwrap();
    }
    s.receive(&id, Frame::Calls(vec![call(), call()]), now)
        .unwrap();
    assert_eq!(
        s.store()
            .events()
            .iter()
            .filter(|e| matches!(e.data, Data::UsageObserved { .. }))
            .count(),
        1
    );
    assert!(matches!(
        s.store().events().last().unwrap().data,
        Data::Failed {
            error: Error::Protocol
        }
    ));
}

#[test]
fn retries_fence_old_frames_and_uploaded_attempts() {
    let (mut s, actor, cmd) = setup(32768);
    let now = Clock::default();
    s.submit(&actor, &cmd, now).unwrap();
    let id = s.dispatch(now).unwrap();
    assert_eq!(s.retry(&id, now), Err(Error::StaleReply));
    s.transport(
        &id,
        Data::RetryScheduled {
            delay_ms: 10,
            ask: false,
        },
        now,
    )
    .unwrap();
    assert_eq!(s.receive(&id, Frame::Done, now), Err(Error::StaleReply));
    let retry = s.retry(&id, now).unwrap();
    assert_ne!(id, retry);
    assert_eq!(s.receive(&id, Frame::Done, now), Err(Error::StaleReply));
    s.transport(&retry, Data::UploadStarted {}, now).unwrap();
    assert_eq!(
        s.transport(
            &retry,
            Data::RetryScheduled {
                delay_ms: 10,
                ask: false
            },
            now
        ),
        Err(Error::DeliveryUnknown)
    );
    assert!(s.retry(&retry, now).is_err());
    s.fail(Error::DeliveryUnknown, now).unwrap();
}
