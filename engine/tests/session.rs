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

#[test]
fn workflow_steps_have_distinct_owner_decisions_and_expiry() {
    let (mut s, owner, cmd) = setup(131072);
    let mut now = Clock::default();
    let receipt = s.submit(&owner, &cmd, now).unwrap();
    s.expose(vec!["execute_workflow".into()], vec![]).unwrap();
    let attempt = s.dispatch(now).unwrap();
    let mut command = call();
    command.name = "execute_workflow".into();
    s.receive(&attempt, Frame::Calls(vec![command.clone()]), now)
        .unwrap();
    s.review(&mut Approval, now).unwrap();
    let State::Waiting(parent) = s.state() else {
        panic!()
    };
    let cmd = Command {
        client_request_id: RequestId::new("allow").unwrap(),
        action: Action::Decide {
            run_id: receipt.run_id,
            decision_id: parent.clone(),
            allow: true,
        },
        ..cmd
    };
    s.submit(&owner, &cmd, now).unwrap();
    let permit = s.begin(now).unwrap();
    let mut steps = steps::Steps::start(&permit, 5, 30, now).unwrap();
    assert!(steps.inspect(1, &command, &mut Approval, now).is_err());
    let first = steps.inspect(1, &call(), &mut Approval, now).unwrap();
    let old = first.decision().clone();
    assert!(matches!(
        first.authorize(&owner, Some((&parent, true)), now),
        Err(Error::Denied)
    ));
    assert!(steps.inspect(1, &call(), &mut Approval, now).is_err());
    let second = steps.inspect(2, &call(), &mut Approval, now).unwrap();
    assert_ne!(second.decision(), &old);
    assert!(matches!(
        second.authorize(&owner, Some((&old, true)), now),
        Err(Error::Denied)
    ));
    let third = steps.inspect(3, &call(), &mut Approval, now).unwrap();
    let token = third.decision().clone();
    assert!(matches!(
        third.authorize(
            &ActorId::new("unrelated").unwrap(),
            Some((&token, true)),
            now
        ),
        Err(Error::WrongBinding)
    ));
    let fourth = steps.inspect(4, &call(), &mut Approval, now).unwrap();
    let token = fourth.decision().clone();
    now.advance(30);
    assert!(matches!(
        fourth.authorize(&owner, Some((&token, true)), now),
        Err(Error::Expired)
    ));
    let fifth = steps.inspect(5, &call(), &mut Approval, now).unwrap();
    let token = fifth.decision().clone();
    let scoped = fifth.authorize(&owner, Some((&token, true)), now).unwrap();
    assert!(scoped.permit().approved(now));
    assert_ne!(scoped.permit().effect(), permit.effect());
    assert!(steps.inspect(6, &call(), &mut Approval, now).is_err());
}
