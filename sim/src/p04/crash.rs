use super::*;
use antigem_native::workspace::{Boundary, Workspace, schemas};
use antigem_providers::{privacy::Privacy, recovery::*};
use std::process::Command as Process;
const FILE: &str = "config/retry.txt";

fn exit_at(target: &str, point: &str) {
    if point == target {
        std::process::exit(73)
    }
}
fn dispatch(engine: &mut Session<SqlStore>, now: Clock) -> AttemptId {
    let attempt = engine.dispatch(now).unwrap();
    engine
        .transport(&attempt, Data::UploadStarted {}, now)
        .unwrap();
    let mut file = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open("peer")
        .unwrap();
    std::io::Write::write_all(&mut file, b"1").unwrap();
    file.sync_all().unwrap();
    attempt
}
pub(super) fn child(point: &str) -> Check {
    if !Path::new("synthetic-crash").is_file() {
        return Err("missing sandbox".into());
    }
    let now = Clock {
        unix_ms: 1000,
        monotonic_ms: 0,
    };
    let root = Path::new("workspace");
    let private = Path::new("state");
    let db = Database::open(private, Budget::process()).unwrap();
    let mut ws = Workspace::open(
        root,
        Some(private),
        binding("main"),
        actor(),
        Privacy::default(),
        vec![],
    )
    .unwrap();
    let store = db.create(&actor(), ws.binding().clone()).unwrap();
    let mut engine = store
        .engine(schemas(true).into_keys().collect(), 3)
        .unwrap();
    let command = command(&store, "submit");
    store.queue(&command).unwrap();
    exit_at(point, "queued");
    let receipt = engine.submit(&actor(), &command, now).unwrap();
    exit_at(point, "accepted");
    let attempt = dispatch(&mut engine, now);
    exit_at(point, "sent");
    engine
        .receive(&attempt, Frame::Text("partial text".into()), now)
        .unwrap();
    exit_at(point, "partial");
    let read = Call {
        id: CallId::new("read").unwrap(),
        name: "read_file".into(),
        arguments: json!({"path":FILE}),
    };
    engine
        .receive(&attempt, Frame::Calls(vec![read]), now)
        .unwrap();
    engine.review(&mut ws, now).unwrap();
    let result = ws.perform(&mut engine, || now).unwrap();
    let body: Value = serde_json::from_str(&result.content).unwrap();
    let attempt = dispatch(&mut engine, now);
    let patch = Call {
        id: CallId::new("patch").unwrap(),
        name: "apply_patch".into(),
        arguments: json!({"path":FILE,"revision":body["revision"],"old":"2","new":"3"}),
    };
    engine
        .receive(&attempt, Frame::Calls(vec![patch]), now)
        .unwrap();
    engine.review(&mut ws, now).unwrap();
    let State::Waiting(decision_id) = engine.state() else {
        return Err("missing approval".into());
    };
    exit_at(point, "waiting");
    engine
        .submit(
            &actor(),
            &Command {
                client_request_id: RequestId::new("approval").unwrap(),
                action: Action::Decide {
                    run_id: receipt.run_id,
                    decision_id,
                    allow: true,
                },
                ..command
            },
            now,
        )
        .unwrap();
    exit_at(point, "approved");
    ws.perform_observed(
        &mut engine,
        || now,
        |stage, id| {
            if stage == Boundary::BeforeIntent {
                fs::write("handle", id.as_str()).unwrap()
            }
            exit_at(point, &format!("{stage:?}"));
            Ok(())
        },
    )
    .unwrap();
    exit_at(point, "paired");
    let attempt = dispatch(&mut engine, now);
    engine.receive(&attempt, Frame::Done, now).unwrap();
    exit_at(point, "completed");
    Err("missing barrier".into())
}
pub(super) fn run(root: &Path, o: &mut Observed) -> Check {
    for point in [
        "queued",
        "accepted",
        "sent",
        "partial",
        "waiting",
        "approved",
        "BeforeIntent",
        "IntentSaved",
        "Staged",
        "Exchanged",
        "BeforeReceipt",
        "ReceiptSaved",
        "paired",
        "completed",
    ] {
        let dir = root.join(point);
        fs::create_dir(&dir).unwrap();
        let private = dir.join("state");
        fs::create_dir(&private).unwrap();
        fs::set_permissions(&private, fs::Permissions::from_mode(0o700)).unwrap();
        let workspace = dir.join("workspace");
        fs::create_dir_all(workspace.join("config")).unwrap();
        fs::write(workspace.join(FILE), "max_attempts=2\n").unwrap();
        fs::write(dir.join("synthetic-crash"), b"").unwrap();
        let result = Process::new(std::env::current_exe().unwrap())
            .env_clear()
            .env("HOME", &dir)
            .current_dir(&dir)
            .args(["--crash-helper", point])
            .status()
            .unwrap();
        if result.code() != Some(73) {
            return Err(format!("helper missed {point}"));
        }
        let sent = fs::read(dir.join("peer")).unwrap_or_default();
        let expected = match point {
            "queued" | "accepted" => 0,
            "sent" | "partial" => 1,
            "completed" => 3,
            _ => 2,
        };
        o.check(sent.len() == expected, "peer receipt before restart")?;
        o.requests += sent.len();
        let changed = matches!(
            point,
            "Exchanged" | "BeforeReceipt" | "ReceiptSaved" | "paired" | "completed"
        );
        let actual = fs::read_to_string(workspace.join(FILE)).unwrap();
        o.check(
            actual
                == if changed {
                    "max_attempts=3\n"
                } else {
                    "max_attempts=2\n"
                },
            "disk state after process exit",
        )?;
        o.writes += usize::from(changed);
        let db = Database::open(&private, Budget::process()).unwrap();
        let old = db
            .attach(&actor(), &SessionId::new("main").unwrap())
            .unwrap();
        let now = Clock {
            unix_ms: 9000,
            monotonic_ms: 1,
        };
        let stale = command(&old, "submit");
        let current = old.claim(now).unwrap();
        o.check(old.cursor() == Err(Error::StaleOwner), "stale viewer")?;
        let info = current.summary().unwrap();
        let phase = match point {
            "queued" | "waiting" | "approved" | "completed" => Phase::Idle,
            "accepted" | "paired" => Phase::Ready,
            _ => Phase::Review,
        };
        o.check(info.phase == phase, "correct restart gate")?;
        o.schedule.push(format!("{point} -> {phase:?}"));
        let mut submit = command(&current, "submit");
        if point == "queued" {
            o.check(
                current.next_queued().unwrap().as_ref() == Some(&submit),
                "one unaccepted queue row",
            )?;
            current
                .engine(schemas(true).into_keys().collect(), 3)
                .unwrap()
                .submit(&actor(), &submit, now)
                .unwrap();
        }
        let (_, receipt) = current
            .lookup(&actor(), &submit.client_request_id)
            .unwrap()
            .ok_or("missing receipt")?;
        o.check(
            receipt.durable && current.summary().unwrap().queued == 0,
            "durable acceptance retires queue",
        )?;
        if phase == Phase::Review {
            o.check(
                current.engine(vec![], 3).is_err(),
                "unresolved operation blocks new work",
            )?;
            if classified_edit(point) {
                let id = fs::read_to_string(dir.join("handle")).unwrap();
                o.check(
                    private.join(format!("{id}.result")).is_file() == (point == "ReceiptSaved"),
                    "independent journal result",
                )?;
            }
            current
                .acknowledge(Resolution::AbandonWithoutReplay)
                .unwrap();
        }
        let mut engine = current
            .engine(schemas(true).into_keys().collect(), 3)
            .unwrap();
        o.check(
            engine.submit(&actor(), &submit, now) == Ok(receipt.clone()),
            "same receipt after rebind",
        )?;
        let late = Command {
            action: Action::Decide {
                run_id: receipt.run_id,
                decision_id: DecisionId::new("expired").unwrap(),
                allow: true,
            },
            ..stale
        };
        o.check(
            engine.submit(&actor(), &late, now) == Err(Error::StaleOwner),
            "stale approval blocked",
        )?;
        submit.action = Action::Send {
            profile_revision: 7,
            text: "conflict".into(),
        };
        o.check(
            engine.submit(&actor(), &submit, now) == Err(Error::RequestConflict),
            "payload conflict after rebind",
        )?;
        if point == "paired" {
            let request = engine.request().ok_or("unsent continuation")?;
            o.check(
                request.pairs.len() == 2
                    && request.pairs[1].call.id.as_str() == "patch"
                    && request.pairs[1].content.contains("applied"),
                "stored pair only",
            )?;
        }
        let events = current
            .page(PageRequest {
                after: 0,
                owner_generation: 2,
                limit: 50,
            })
            .unwrap()
            .events;
        o.check(
            events
                .iter()
                .filter(|e| matches!(e.data, Data::TurnAccepted { .. }))
                .count()
                == 1
                && events.iter().filter(|e| e.data.terminal()).count() <= 1
                && fs::read(dir.join("peer")).unwrap_or_default() == sent
                && fs::read_to_string(workspace.join(FILE)).unwrap() == actual,
            "no duplicate work",
        )?;
        db.integrity().unwrap();
    }
    Ok(())
}
fn classified_edit(s: &str) -> bool {
    matches!(
        s,
        "BeforeIntent" | "IntentSaved" | "Staged" | "Exchanged" | "BeforeReceipt" | "ReceiptSaved"
    )
}

pub(super) fn cooldown(root: &Path, o: &mut Observed) -> Check {
    let s = open(root);
    let mut engine = s.engine(vec![], 3).unwrap();
    let run = engine
        .submit(&actor(), &command(&s, "send"), Clock::default())
        .unwrap()
        .run_id;
    let id = engine.dispatch(Clock::default()).unwrap();
    let mut op = Operation::new(
        Policy {
            max_retries: 2,
            overall_timeout_ms: 60000,
            ..Default::default()
        },
        0,
        3,
        37,
    )
    .unwrap();
    op.start(0).unwrap();
    let mut fail = Failure::new(Class::Rate, Delivery::Rejected);
    fail.retry_after_ms = 12000;
    op.failure(fail, 0);
    let snapshot = op.checkpoint(
        0,
        100000,
        Delivery::Rejected,
        Some(RequestId::new("receipt-1").unwrap()),
    );
    s.save_attempt(&run, 1, &snapshot).unwrap();
    engine
        .transport(
            &id,
            Data::RetryScheduled {
                delay_ms: 12000,
                ask: false,
            },
            Clock::default(),
        )
        .unwrap();
    drop(engine);
    drop(s);
    let db = Database::open(&root.join("vault"), Budget::process()).unwrap();
    let s = db
        .attach(&actor(), &SessionId::new("main").unwrap())
        .unwrap();
    let state = s.attempt(&run, 1).unwrap().unwrap();
    o.requests += 1;
    o.check(
        state.restart(105000)
            == Restart::EligibleAfter {
                wait_ms: 7000,
                remaining_ms: 55000,
                attempts_left: 2,
            }
            && state.receipt == snapshot.receipt,
        "restart at five seconds",
    )?;
    o.check(
        state.restart(99999) == Restart::Review && state.restart(160000) == Restart::Exhausted,
        "clock reversal and deadline",
    )?;
    let claimed = s.claim(Clock::default()).unwrap();
    o.check(
        claimed.summary().unwrap().phase == Phase::Review,
        "no implicit resend",
    )
}
