use super::*;
use antigem_contract::*;
use antigem_engine::*;

struct Project {
    fixture: Value,
    file: String,
}
impl Tools for Project {
    fn review(&mut self, c: &Call) -> Review {
        let v = json!(c);
        if v == self.fixture["read"] {
            Review::Read
        } else if v == self.fixture["patch"] {
            Review::Confirm(self.fixture["diff"].as_str().unwrap().into())
        } else if c.name == "ask_user" {
            Review::Ask("Select limit".into())
        } else {
            Review::Deny
        }
    }
}

fn execute(case: &Case, seed: u64, obs: &mut Observed) -> Check<Vec<Event>> {
    let f: Value = serde_json::from_str(include_str!("../cases/turn.json")).unwrap();
    let mut project = Project {
        fixture: f.clone(),
        file: f["files"]["config/retry.txt"].as_str().unwrap().into(),
    };
    let rec: Value = serde_json::from_str(include_str!("../../examples/replay.json")).unwrap();
    let actor = ActorId::new("reader").unwrap();
    let mut cmd: Command = serde_json::from_value(rec["command"].clone()).unwrap();
    let mut expected = json!({"text":f["text"],"profile_revision":7,"tools":f["tools"],"pairs":[]});
    let scenario = case.id.as_str();
    let question = scenario == "question";
    if question {
        expected["tools"] = json!(["ask_user"])
    }
    cmd.action = Action::Send {
        profile_revision: 7,
        text: f["text"].as_str().unwrap().into(),
    };
    let mut s = Session::new(
        Memory::new(4, 16 << 20),
        serde_json::from_value(rec["binding"].clone()).unwrap(),
        actor.clone(),
        serde_json::from_value(expected["tools"].clone()).unwrap(),
        3,
    )
    .unwrap();
    let signal = s.subscribe();
    let mut clock = Clock::default();
    let receipt = s.submit(&actor, &cmd, clock).unwrap();
    let run_id = receipt.run_id.clone();
    obs.check(!receipt.durable, "volatile receipt")?;
    let control = |action| Command {
        client_request_id: RequestId::new("decision").unwrap(),
        action,
        ..cmd.clone()
    };
    if scenario == "duplicate-send" {
        obs.check(
            s.submit(&actor, &cmd, clock) == Ok(receipt.clone()),
            "matching receipt",
        )?;
        let mut conflict = cmd.clone();
        conflict.action = Action::Send {
            profile_revision: 8,
            text: "different".into(),
        };
        obs.check(
            s.submit(&actor, &conflict, clock) == Err(Error::RequestConflict),
            "conflict",
        )?;
        conflict.expected_owner_generation = 3;
        obs.check(
            s.submit(&actor, &conflict, clock) == Err(Error::StaleOwner),
            "owner fence",
        )?;
    }
    let mut rng = seed;
    let mut mismatch = false;
    let mut attempt = None;
    let mut status = "Completed";
    for step in 1..=24 {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
        clock.advance(1 + (rng >> 32) % 19);
        obs.schedule
            .push(format!("{step} @{} {:?}", clock.monotonic_ms, s.state()));
        match s.state() {
            State::Ready => {
                let req = s.request().unwrap().clone();
                let mut actual = json!(req);
                if scenario == "peer-self-test" && obs.requests == 2 {
                    obs.check(actual == expected, "uncorrupted request matches")?;
                    actual["pairs"][1]["call"]["id"] = json!("wrong");
                }
                if actual != expected {
                    if scenario == "peer-self-test"
                        && obs.requests == 2
                        && actual.pointer("/pairs/1/call/id") == Some(&json!("wrong"))
                    {
                        mismatch = true;
                        status = "Mismatch";
                        break;
                    }
                    return Err("unexpected model request".into());
                }
                let id = s.dispatch(clock).unwrap();
                attempt = Some(id.clone());
                obs.requests += 1;
                let mut frames = vec![Frame::Usage {
                    input: 10,
                    output: 4,
                }];
                match obs.requests {
                    1 if question => {
                        let ask = json!({"id":"ask-1","name":"ask_user","arguments":{}});
                        frames.push(Frame::Calls(vec![
                            serde_json::from_value(ask.clone()).unwrap(),
                        ]));
                        expected["pairs"] = json!([{"call":ask,"status":"success","content":"3"}]);
                    }
                    1 if scenario == "event-burst" => {
                        for _ in 0..8192 {
                            s.receive(&id, Frame::Text("x".repeat(128)), clock).unwrap();
                        }
                        frames.push(Frame::Done);
                    }
                    1 => {
                        s.receive(
                            &id,
                            Frame::Draft {
                                call: CallId::new("read-1").unwrap(),
                                bytes: 8,
                            },
                            clock,
                        )
                        .unwrap();
                        obs.check(
                            s.begin(clock).is_err() && s.review(&mut project, clock).is_err(),
                            "draft cannot execute",
                        )?;
                        clock.advance(8);
                        if scenario == "interruption" {
                            frames = vec![Frame::Interrupted];
                            status = "Interrupted";
                        } else {
                            frames.push(Frame::Calls(vec![
                                serde_json::from_value(f["read"].clone()).unwrap(),
                            ]));
                            expected["pairs"] = json!([{"call":f["read"],"status":"success","content":"max_attempts=2\nv2"}]);
                        }
                    }
                    2 if !question => {
                        frames.push(Frame::Calls(vec![
                            serde_json::from_value(f["patch"].clone()).unwrap(),
                        ]));
                        expected["pairs"]
                            .as_array_mut()
                            .unwrap()
                            .push(if scenario == "refuse" {
                                json!({"call":f["patch"],"status":"blocked","content":"denied"})
                            } else {
                                json!({"call":f["patch"],"status":"success","content":"applied"})
                            });
                    }
                    2 | 3 => {
                        frames.push(Frame::Text(if question {
                            "Recorded 3".into()
                        } else if scenario == "refuse" {
                            "No changes".into()
                        } else {
                            format!("{}No commands ran.", f["diff"].as_str().unwrap())
                        }));
                        frames.push(Frame::Done);
                    }
                    _ => return Err("exhausted script".into()),
                }
                for frame in Replay::new(frames).start(&req, &id).unwrap() {
                    s.receive(&id, frame, clock).map_err(|e| e.to_string())?;
                }
            }
            State::Proposed => s.review(&mut project, clock).unwrap(),
            State::Waiting(decision_id) => {
                obs.check(
                    project.file == "max_attempts=2\n"
                        && s.dispatch(clock) == Err(Error::Busy)
                        && s.begin(clock).is_err(),
                    "parked without dispatch",
                )?;
                let decision = control(if question {
                    Action::Answer {
                        run_id: run_id.clone(),
                        decision_id,
                        text: "3".into(),
                    }
                } else {
                    Action::Decide {
                        run_id: run_id.clone(),
                        decision_id,
                        allow: scenario != "refuse",
                    }
                });
                obs.check(
                    s.submit(&ActorId::new("peer").unwrap(), &decision, clock)
                        == Err(Error::Denied),
                    "actor bound",
                )?;
                if scenario == "cancel-approval" {
                    s.submit(
                        &actor,
                        &control(Action::Stop {
                            run_id: run_id.clone(),
                        }),
                        clock,
                    )
                    .unwrap();
                    let late = Command {
                        client_request_id: RequestId::new("late").unwrap(),
                        ..decision
                    };
                    obs.check(
                        s.submit(&actor, &late, clock) == Err(Error::StaleReply),
                        "late approval refused",
                    )?;
                    status = "Cancelled";
                } else {
                    let r = s.submit(&actor, &decision, clock).unwrap();
                    obs.check(s.submit(&actor, &decision, clock) == Ok(r), "one decision")?;
                }
            }
            State::Authorized => {
                let permit = s.begin(clock).unwrap();
                let result = match permit.call().name.as_str() {
                    "read_file" => {
                        obs.reads += 1;
                        format!("{}v2", project.file)
                    }
                    "apply_patch"
                        if permit.approved(clock) && project.file == "max_attempts=2\n" =>
                    {
                        obs.writes += 1;
                        project.file = "max_attempts=3\n".into();
                        "applied".into()
                    }
                    _ => return Err("unexpected effect".into()),
                };
                s.finish(permit, Status::Success, result, None, clock)
                    .unwrap();
            }
            State::Finished => break,
            _ => return Err("unhandled state".into()),
        }
    }
    obs.check(
        case.expect == json!([obs.requests, obs.reads, obs.writes, status]),
        "exact request and effect counts",
    )?;
    obs.check(
        project.file
            == if obs.writes == 1 {
                "max_attempts=3\n"
            } else {
                "max_attempts=2\n"
            },
        "file postcondition",
    )?;
    if mismatch {
        return Ok(s.store().events().to_vec());
    }
    obs.check(
        s.state() == State::Finished
            && s.receive(&attempt.unwrap(), Frame::Done, clock) == Err(Error::StaleReply),
        "late terminal ignored",
    )?;
    obs.check(
        s.submit(&actor, &cmd, clock) == Ok(receipt),
        "duplicate after termination",
    )?;
    let events = s.store().events();
    obs.check(
        events
            .iter()
            .filter(|e| matches!(e.data, Data::TurnAccepted { .. }))
            .count()
            == 1
            && events.iter().filter(|e| e.data.terminal()).count() == 1
            && json!(events.last().unwrap())["kind"] == status,
        "one acceptance and terminal",
    )?;
    let mut cursor = 0;
    obs.check(signal.try_iter().count() == 1, "one coalesced wakeup")?;
    loop {
        let page = s
            .store()
            .page(PageRequest {
                owner_generation: 4,
                after: cursor,
                limit: if scenario == "slow-consumer" { 1 } else { 50 },
            })
            .unwrap();
        if page.events != events[cursor as usize..page.cursor as usize] {
            return Err("page mismatch".into());
        }
        cursor = page.cursor;
        if !page.more {
            break;
        }
    }
    obs.check(
        cursor == s.cursor()
            && events
                .iter()
                .enumerate()
                .all(|(i, e)| e.seq == 1 + i as u64),
        "cursor sequence",
    )?;
    let log = serde_json::to_string(events).unwrap();
    obs.check(
        !log.contains("SYNTHETIC_PRIVATE") && !log.contains("private/account"),
        "protected data excluded",
    )?;
    obs.metrics =
        json!({"events":events.len(),"bytes":log.len(),"elapsedVirtualMs":clock.monotonic_ms});
    Ok(events.to_vec())
}
pub(super) fn run(case: &Case, seed: u64, obs: &mut Observed) -> Check {
    let events = execute(case, seed, obs)?;
    let mut other = Observed::default();
    let repeated = execute(case, seed, &mut other)?;
    obs.check(
        *obs == other && events == repeated,
        "same seed repeats schedule and all events",
    )
}
