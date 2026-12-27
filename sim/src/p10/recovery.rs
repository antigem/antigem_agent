use super::*;
use antigem_native::workspace::Workspace;
use antigem_store::{
    Database, SqlStore,
    workflow::{Intent, Outcome, Summary},
};
use std::os::unix::fs::PermissionsExt;

fn work(lang: Language) -> Value {
    match lang {
        Language::Structured => json!({"workflow_id":"one-edit","language":"structured","steps":[
            {"op":"call","tool":"read_file","args":{"path":"file"},"as":"read"},
            {"op":"call","tool":"apply_patch","args":{"path":"file","revision":{"$":"read","path":"/revision"},"old":"base","new":"changed"},"as":"edit"},
            {"op":"call","tool":"read_file","args":{"path":".env"},"as":"blocked"}],"output":{"$":"edit"}}),
        Language::Rhai => json!({"workflow_id":"one-edit","language":"rhai","source":
            r#"let f=tool("read_file",#{path:"file"}); let w=tool("apply_patch",#{path:"file",revision:get(f,"/revision"),old:"base","new":"changed"}); return tool("read_file",#{path:".env"});"#}),
    }
}
fn start(store: &SqlStore, spec: &Value) -> (Session<SqlStore>, antigem_engine::Permit) {
    let now = Clock::default();
    let mut engine = store.engine(vec!["execute_workflow".into()], 2).unwrap();
    let run = submit(
        &mut engine,
        Action::Send {
            text: "Review changes.".into(),
            profile_revision: 1,
        },
    )
    .run_id;
    let a = engine.dispatch(now).unwrap();
    engine
        .receive(
            &a,
            Frame::Calls(vec![Call {
                id: CallId::new("outer").unwrap(),
                name: "execute_workflow".into(),
                arguments: spec.clone(),
            }]),
            now,
        )
        .unwrap();
    engine.review(&mut Registry, now).unwrap();
    approve(&mut engine, &run);
    let permit = engine.begin(now).unwrap();
    (engine, permit)
}
pub(super) async fn run(root: &Path, o: &mut Observed) -> Check {
    for language in [Language::Structured, Language::Rhai] {
        let temp = tempfile::tempdir_in(root).unwrap();
        let dir = temp.path().join("project");
        let state = temp.path().join("private");
        fs::create_dir(&dir).unwrap();
        fs::create_dir(&state).unwrap();
        fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(dir.join("file"), "base\n").unwrap();
        fs::write(dir.join(".env"), "private-canary").unwrap();
        let mut ws = Workspace::open(
            &dir,
            Some(&state),
            binding(),
            actor(),
            Privacy::default(),
            vec![],
        )
        .unwrap();
        let mut b = ws.binding().clone();
        b.owner_generation = 1;
        let db = Database::open(&state, Budget::process()).unwrap();
        let s = db.create(&actor(), b).unwrap();
        let registry = flow::Registry::from([
            ("read_file".into(), Access::Read),
            ("apply_patch".into(), Access::Write),
        ]);
        let cfg = Policy {
            mode: Mode::Hybrid,
            languages: ["structured".into(), "rhai".into()].into_iter().collect(),
            tools: registry.keys().cloned().collect(),
            writes: true,
            ..Default::default()
        };
        let spec = work(language);
        let plan = cfg
            .resolve(&db.budget(), &registry)
            .unwrap()
            .prepare(&spec, &Privacy::default())
            .unwrap();
        let digest = plan.digest().to_owned();
        let key = plan.id().clone();
        let (mut engine, permit) = start(&s, &spec);
        let now = Clock::default();
        let mut scope = ws.enter_workflow(&permit, now).unwrap();
        let mut steps = Steps::start(&permit, 30, 60000, now).unwrap();
        let lang = if language == Language::Rhai {
            "rhai"
        } else {
            "structured"
        };
        let journal = s
            .start_workflow(&permit, key.clone(), &digest, lang, 0)
            .unwrap();
        let mut worker = Worker::spawn(
            plan,
            &db.budget(),
            &s.binding().session_id,
            Privacy::default(),
        )
        .unwrap();
        let output = loop {
            match worker.next().await.unwrap() {
                WorkerEvent::Finished(data) => break data,
                WorkerEvent::Batch(batch) => {
                    let op = &batch.operations[0];
                    let check = steps
                        .inspect(op.number, &op.call, &mut *scope, now)
                        .unwrap();
                    let decision = matches!(check.review(), Review::Confirm(_))
                        .then(|| check.decision().clone());
                    let hash = if let Review::Confirm(text) = check.review() {
                        Some(flow::fingerprint(text.as_bytes()))
                    } else {
                        None
                    };
                    let record = Intent {
                        number: op.number,
                        call: op.call.id.clone(),
                        effect: check.effect().clone(),
                        tool: op.call.name.clone(),
                        revision: op.revision.clone(),
                        policy_revision: 1,
                        approval: decision.clone(),
                        approved: !matches!(check.review(), Review::Deny),
                        writes: op.access.writes(),
                        created_ms: 0,
                        approved_payload_hash: hash,
                    };
                    journal.intent(&record).unwrap();
                    let (status, data, checkpoint) = match check.authorize(
                        &actor(),
                        decision.as_ref().map(|v| (v, true)),
                        now,
                    ) {
                        Ok(authorized) => {
                            let result = scope.perform_step(&authorized, || now).unwrap();
                            if result.checkpoint.is_some() {
                                o.writes += 1
                            } else {
                                o.reads += 1
                            }
                            (
                                result.status,
                                serde_json::from_str(&result.content).unwrap(),
                                result.checkpoint,
                            )
                        }
                        Err(Error::Denied) => (Status::Blocked, Value::Null, None),
                        Err(_) => return Err("incorrect authority".into()),
                    };
                    journal
                        .finish(
                            op.number,
                            Outcome {
                                status,
                                bytes: encode(&data).unwrap().len(),
                                ended_ms: 0,
                                checkpoint,
                            },
                        )
                        .unwrap();
                    let response = Response {
                        number: op.number,
                        status,
                        data,
                    };
                    batch.respond(vec![response], Duration::ZERO).unwrap()
                }
            }
        };
        drop(worker);
        journal
            .close(
                Summary {
                    status: output.status(),
                    error: output.error,
                    active_us: output.metrics.active_us,
                    approval_ms: 0,
                    operations: output.metrics.operations,
                    data_bytes: output.metrics.data_bytes,
                },
                0,
            )
            .unwrap();
        engine
            .finish(permit, output.status(), "review receipts".into(), None, now)
            .unwrap();
        let a = engine.dispatch(now).unwrap();
        engine.receive(&a, Frame::Done, now).unwrap();
        let stored = s.workflow(&key).unwrap().unwrap();
        o.check(
            output.error == Some(Error::Denied)
                && stored.steps.len() == 3
                && stored.steps[1]
                    .outcome
                    .as_ref()
                    .unwrap()
                    .checkpoint
                    .is_some()
                && stored.steps[2].outcome.as_ref().unwrap().status == Status::Blocked,
            "exact edit followed by blocked protected read, receipts retained",
        )?;
        let sid = s.binding().session_id.clone();
        drop(engine);
        drop(s);
        drop(db);
        let db = Database::open(&state, Budget::process()).unwrap();
        let s = db.attach(&actor(), &sid).unwrap().claim(now).unwrap();
        let (mut resumed, permit) = start(&s, &spec);
        o.check(
            matches!(
                s.start_workflow(&permit, key.clone(), &digest, lang, 10),
                Err(Error::RequestConflict)
            ) && fs::read_to_string(dir.join("file")).unwrap() == "changed\n"
                && fs::read_dir(&state)
                    .unwrap()
                    .flatten()
                    .filter(|e| e.path().extension().is_some_and(|v| v == "result"))
                    .count()
                    == 1,
            "same key after takeover cannot repeat confirmed write",
        )?;
        resumed
            .finish(permit, Status::Blocked, "existing".into(), None, now)
            .unwrap();
        let mut export = vec![];
        s.export(&mut export).unwrap();
        o.check(
            !String::from_utf8(export)
                .unwrap()
                .contains("private-canary"),
            "denied secret not in export",
        )?;
        o.requests += 3;
    }
    Ok(())
}
