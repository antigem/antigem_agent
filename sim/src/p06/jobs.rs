use super::*;
use antigem_engine::{Clock, Frame, Session, State as RunState};
use antigem_native::{
    jobs::{State, program_digest},
    workspace::Workspace,
};
use antigem_store::{Database, SqlStore};
use std::{
    io::Write,
    os::unix::fs::PermissionsExt,
    time::{Duration, Instant},
};

const CANARY: &str = "synthetic-split-value";
pub(super) fn helper(args: &[String]) -> Check {
    if !Path::new("harness-owned").is_file() || std::env::var("FIXTURE").as_deref() != Ok("yes") {
        return Err("missing isolated job grant".into());
    }
    if std::env::vars().any(|(k, _)| !matches!(k.as_str(), "PATH" | "FIXTURE")) {
        return Err("inherited environment".into());
    }
    match args.get(1).map(String::as_str) {
        Some("capture") => {
            let mut output = std::io::stdout().lock();
            output.write_all(b"visible synthetic-spl").unwrap();
            output.flush().unwrap();
            output.write_all(b"it-value and public\n").unwrap();
            eprintln!("diagnostic");
        }
        Some("overflow") => {
            for _ in 0..2048 {
                println!("{}", "abc".repeat(128));
            }
        }
        Some("park") => std::thread::park_timeout(Duration::from_secs(90)),
        _ => return Err("unknown job mode".into()),
    }
    Ok(())
}
struct Test {
    workspace: Workspace,
    engine: Session<SqlStore>,
    clock: Clock,
    run_id: RunId,
}
impl Test {
    fn open(root: &Path, config: Policy) -> Self {
        let project = root.join("workspace");
        fs::write(project.join("harness-owned"), b"").unwrap();
        let dir = root.join("vault");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        let db = Database::open(&dir, antigem_engine::budget::Budget::process()).unwrap();
        let mut who = principal();
        who.binding.owner_generation = 1;
        let mut privacy = Privacy::default();
        privacy.register(CANARY.into()).unwrap();
        let mut workspace = Workspace::open(
            &project,
            Some(&dir),
            who.binding,
            who.actor.clone(),
            privacy,
            vec![],
        )
        .unwrap();
        workspace.configure(config).unwrap();
        let store = db.create(&who.actor, workspace.binding().clone()).unwrap();
        let mut engine = store
            .engine(workspace.registry().into_keys().collect(), 90)
            .unwrap();
        let clock = Clock::default();
        let run_id = engine
            .submit(
                &who.actor,
                &Command {
                    schema_version: 1,
                    client_request_id: RequestId::new("send").unwrap(),
                    expected_owner_generation: 1,
                    thread_id: workspace.binding().thread_id.clone(),
                    session_id: workspace.binding().session_id.clone(),
                    action: antigem_contract::Action::Send {
                        profile_revision: 7,
                        text: "fixture".into(),
                    },
                },
                clock,
            )
            .unwrap()
            .run_id;
        Self {
            workspace,
            engine,
            clock,
            run_id,
        }
    }
    fn propose(&mut self, mut call: Call) {
        let id = self.engine.dispatch(self.clock).unwrap();
        call.id = CallId::new(format!("call-{}", self.engine.cursor())).unwrap();
        self.engine
            .receive(&id, Frame::Calls(vec![call]), self.clock)
            .unwrap();
        self.engine.review(&mut self.workspace, self.clock).unwrap();
    }
    fn decide(&mut self, allow: bool) -> Result<Receipt> {
        let RunState::Waiting(decision_id) = self.engine.state() else {
            return Err(Error::StaleReply);
        };
        let who = self.workspace.principal();
        self.engine.submit(
            &who.actor,
            &Command {
                schema_version: 1,
                client_request_id: RequestId::new(format!("decision-{}", self.engine.cursor()))
                    .unwrap(),
                expected_owner_generation: 1,
                thread_id: who.binding.thread_id,
                session_id: who.binding.session_id,
                action: antigem_contract::Action::Decide {
                    run_id: self.run_id.clone(),
                    decision_id,
                    allow,
                },
            },
            self.clock,
        )
    }
    fn perform(&mut self) -> (Status, Value) {
        let result = self
            .workspace
            .perform(&mut self.engine, || self.clock)
            .unwrap();
        (
            result.status,
            serde_json::from_str(&result.content).unwrap_or_else(
                |_| json!({"status":result.content,"checkpoint":result.checkpoint}),
            ),
        )
    }
    fn invoke(&mut self, call: Call) -> (Status, Value) {
        self.propose(call);
        if matches!(self.engine.state(), RunState::Waiting(_)) {
            self.decide(true).unwrap();
        }
        if self.engine.state() != RunState::Authorized {
            return (Status::Blocked, Value::Null);
        }
        self.perform()
    }
    fn launch(&mut self, mode: &str, timeout: u64) -> Check<RequestId> {
        let call = call(
            "run_process",
            json!({"program":"approved","args":["--job-helper",mode],"environment":["FIXTURE"],"timeout_ms":timeout}),
        );
        self.propose(call);
        if !matches!(self.engine.state(), RunState::Waiting(_)) {
            return Err("approved helper not reviewable".into());
        }
        self.decide(true).unwrap();
        let (status, result) = self.perform();
        if status != Status::Success {
            return Err(format!("launch {mode} failed: {status:?}"));
        }
        serde_json::from_value(result["id"].clone()).map_err(|_| "no job ID".into())
    }
    fn wait(&self, id: &RequestId) -> Check<State> {
        let who = self.workspace.principal();
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let state = self.workspace.jobs().status(&who, id).unwrap().state;
            if state != State::Running {
                return Ok(state);
            }
            if Instant::now() >= until {
                return Err("job deadline".into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
fn counts() -> (usize, usize) {
    (
        fs::read_dir("/proc/self/fd").unwrap().count(),
        fs::read_dir("/proc/self/task").unwrap().count(),
    )
}
pub(super) fn run(root: &Path, o: &mut Observed) -> Check {
    let start = counts();
    let exe = std::env::current_exe()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let hash = program_digest(&exe).map_err(|e| format!("helper identity {e}"))?;
    let mut policy = gate();
    policy.mode = Mode::Trusted;
    policy.approval_ms = 60000;
    let p = policy.programs.get_mut("approved").unwrap();
    p.executable = exe;
    p.sha256 = hash;
    p.isolation = Isolation::TrustedProcess;
    p.environment = BTreeMap::from([("FIXTURE".into(), "yes".into())]);
    p.arguments = ["capture", "overflow", "park"]
        .iter()
        .map(|m| vec!["--job-helper".into(), m.to_string()])
        .collect();
    let mut t = Test::open(root, policy);
    let actor = t.workspace.principal();
    let mut other = actor.clone();
    other.actor = ActorId::new("not-owner").unwrap();
    let first = t.launch("park", 80000)?;
    let held = fs::File::open(root.join("workspace")).unwrap();
    o.check(
        rustix::fs::flock(&held, rustix::fs::FlockOperation::NonBlockingLockExclusive).is_err(),
        "workspace writer fenced while active",
    )?;
    drop(held);
    let second = t.launch("capture", 10000)?;
    o.check(
        t.wait(&second)? == State::Exited
            && t.workspace.jobs().status(&actor, &second).unwrap().code == Some(0),
        "benign stderr/stdout job exited",
    )?;
    o.check(
        matches!(
            t.workspace.jobs().status(&other, &first),
            Err(Error::Denied)
        ) && t.workspace.jobs().cancel(&other, &first).is_err()
            && t.workspace.jobs().output(&other, &second, 0, 100).is_err(),
        "no cross-actor access",
    )?;
    let (status, v) = t.invoke(call(
        "read_output",
        json!({"id":second,"offset":0,"limit":1024}),
    ));
    let out = v["content"].as_str().ok_or("no output")?;
    o.check(
        status == Status::Success
            && !out.contains(CANARY)
            && out.contains("visible [redacted]")
            && out.contains("diagnostic"),
        "split canary filtered before result",
    )?;
    o.check(
        t.workspace.jobs().status(&actor, &first).unwrap().state == State::Running,
        "independent job unaffected",
    )?;
    let (status, _) = t.invoke(call("stop_job", json!({"id":first})));
    o.check(
        status == Status::Success && t.wait(&first)? == State::Cancelled,
        "selected job cancelled and reaped",
    )?;
    let third = t.launch("park", 25)?;
    o.check(t.wait(&third)? == State::TimedOut, "timeout and cleanup")?;
    let fourth = t.launch("overflow", 10000)?;
    o.check(
        t.wait(&fourth)? == State::Exited
            && t.workspace
                .jobs()
                .status(&actor, &fourth)
                .unwrap()
                .truncated,
        "bounded output and pipe drain",
    )?;
    o.check(
        t.workspace
            .jobs()
            .output(&actor, &fourth, usize::MAX, 10)
            .is_err(),
        "invalid range denied",
    )?;
    let mut export = vec![];
    t.engine.store().export(&mut export).unwrap();
    o.check(
        !String::from_utf8(export).unwrap().contains(CANARY),
        "no secret in audit or export",
    )?;
    for _ in 0..5 {
        let id = t.launch("capture", 10000)?;
        o.check(
            t.wait(&id)? == State::Exited && t.workspace.jobs().list(&actor).len() <= 4,
            "bounded retained jobs after repeated launch",
        )?;
    }
    t.workspace.shutdown_jobs();
    let journal = root.join("vault");
    let recorded = |id: &RequestId| {
        antigem_native::workspace::job_receipt(&journal, &actor.actor, &actor.binding, id)
    };
    o.check(
        recorded(&first).unwrap().state == State::Cancelled
            && recorded(&third).unwrap().state == State::TimedOut
            && recorded(&second).unwrap().code == Some(0),
        "durable job outcomes",
    )?;
    o.check(
        antigem_native::workspace::job_receipt(&journal, &other.actor, &actor.binding, &first)
            .is_err(),
        "durable outcome is owner scoped",
    )?;
    fs::remove_file(journal.join(format!("{}.finish", second.as_str()))).unwrap();
    o.check(
        recorded(&second).unwrap().state == State::Unknown,
        "lost exit receipt never becomes success",
    )?;
    o.check(t.workspace.jobs().active() == 0, "no remaining active work")?;
    drop(t);
    let end = counts();
    o.check(
        start == end,
        "file descriptors and worker count return to baseline",
    )?;
    o.metrics = json!({"start":start,"end":end,"processes":9,"timeouts":1,"cancellations":1});
    Ok(())
}
pub(super) fn restore(root: &Path, o: &mut Observed) -> Check {
    let file = root.join("workspace/notes");
    fs::write(&file, "keep\noriginal\n").unwrap();
    let mut config = Policy::default();
    config.hooks.push(Hook {
        event: Trigger::AfterPatch,
        ..hook("post", Action::Deny)
    });
    let mut t = Test::open(root, config);
    let (_, read) = t.invoke(call("read_file", json!({"path":"notes"})));
    t.propose(call(
        "apply_patch",
        json!({"path":"notes","revision":read["revision"],"old":"original","new":"changed"}),
    ));
    t.decide(true).unwrap();
    let applied = t.workspace.perform(&mut t.engine, || t.clock).unwrap();
    o.check(
        applied.status == Status::Success
            && applied.content.contains("withheld")
            && fs::read_to_string(&file).unwrap() == "keep\nchanged\n",
        "post failure cannot reverse or retry committed patch",
    )?;
    let id = applied.checkpoint.unwrap();
    o.writes += 1;
    fs::write(&file, "manual\nchanged\n").unwrap();
    let (_, fresh) = t.invoke(call("read_file", json!({"path":"notes"})));
    let args = json!({"checkpoint":id,"revision":fresh["revision"]});
    t.propose(call("restore_checkpoint", args.clone()));
    t.decide(false).unwrap();
    o.check(
        fs::read_to_string(&file).unwrap() == "manual\nchanged\n",
        "restore independently denied",
    )?;
    let (status, _) = t.invoke(call("restore_checkpoint", args));
    o.check(
        status == Status::Success && fs::read_to_string(&file).unwrap() == "manual\noriginal\n",
        "three-way restore preserves unrelated work",
    )?;
    o.writes += 1;
    let start = fs::read_to_string(&file).unwrap();
    let (status, _) = t.invoke(call(
        "restore_checkpoint",
        json!({"checkpoint":id,"revision":fresh["revision"]}),
    ));
    o.check(
        status == Status::Blocked && fs::read_to_string(&file).unwrap() == start,
        "stale restore refused",
    )?;
    Ok(())
}
