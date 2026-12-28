use super::*;
use antigem_contract::*;
use antigem_engine::*;
use antigem_native::workspace::{Workspace, schemas};
use antigem_providers::{
    plan::{Preparation, Preset, Profile},
    privacy::Privacy,
};
use std::{
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
};

const PRIVATE: &str = "SYNTHETIC_PRIVATE_CANARY";
const ORIGINAL: &str = "max_attempts=2\n";
const FILE: &str = "config/retry.txt";
const TARGET: &str = "max_attempts=3\n";
struct Test {
    s: Session<Memory>,
    host: Workspace,
    actor: ActorId,
    cmd: Command,
    clock: Clock,
    run: RunId,
}
impl Test {
    fn start(root: &Path, writing: bool) -> Self {
        Self::at(root, writing, None)
    }
    fn at(root: &Path, writing: bool, target: Option<Binding>) -> Self {
        let actor = ActorId::new("operator").unwrap();
        let recording: Value =
            serde_json::from_str(include_str!("../../examples/replay.json")).unwrap();
        let fixture: Value = serde_json::from_str(include_str!("../cases/turn.json")).unwrap();
        let mut cmd: Command = serde_json::from_value(recording["command"].clone()).unwrap();
        cmd.action = Action::Send {
            profile_revision: 7,
            text: fixture["text"].as_str().unwrap().into(),
        };
        let binding: Binding =
            target.unwrap_or_else(|| serde_json::from_value(recording["binding"].clone()).unwrap());
        cmd.session_id = binding.session_id.clone();
        cmd.thread_id = binding.thread_id.clone();
        cmd.expected_owner_generation = binding.owner_generation;
        let mut privacy = Privacy::default();
        privacy.register(PRIVATE.into()).unwrap();
        let state = root.join("vault");
        let host = Workspace::open(
            &root.join("workspace"),
            writing.then_some(state.as_path()),
            binding,
            actor.clone(),
            privacy,
            vec!["excluded".into()],
        )
        .unwrap();
        let mut s = Session::new(
            Memory::new(host.binding().owner_generation, 16 << 20),
            host.binding().clone(),
            actor.clone(),
            schemas(writing).into_keys().collect(),
            96,
        )
        .unwrap();
        let clock = Clock::default();
        let run = s.submit(&actor, &cmd, clock).unwrap().run_id;
        Self {
            s,
            host,
            actor,
            cmd,
            clock,
            run,
        }
    }
    fn command(&mut self, action: Action) -> Result<Receipt> {
        let command = Command {
            action,
            client_request_id: RequestId::new(format!("c-{}", self.s.cursor()))?,
            ..self.cmd.clone()
        };
        self.s.submit(&self.actor, &command, self.clock)
    }
    fn propose(&mut self, id: &str, name: &str, arguments: Value) {
        let attempt = self.s.dispatch(self.clock).unwrap();
        let id = CallId::new(id).unwrap();
        self.s
            .receive(
                &attempt,
                Frame::Draft {
                    call: id.clone(),
                    bytes: 3,
                },
                self.clock,
            )
            .unwrap();
        self.clock.advance(4);
        self.s
            .receive(
                &attempt,
                Frame::Calls(vec![Call {
                    id,
                    name: name.into(),
                    arguments,
                }]),
                self.clock,
            )
            .unwrap();
        self.s.review(&mut self.host, self.clock).unwrap();
    }
    fn perform(&mut self) -> Status {
        self.host
            .perform(&mut self.s, || self.clock)
            .unwrap()
            .status
    }
    fn invoke(&mut self, name: &str, args: Value) -> Pair {
        self.propose(&format!("call-{}", self.s.cursor()), name, args);
        if self.s.state() == State::Authorized {
            self.perform();
        }
        self.s.request().unwrap().pairs.last().unwrap().clone()
    }
    fn consent(&mut self, allow: bool) -> Result<Receipt> {
        let State::Waiting(decision_id) = self.s.state() else {
            return Err(Error::StaleReply);
        };
        self.command(Action::Decide {
            run_id: self.run.clone(),
            decision_id,
            allow,
        })
    }
    fn stop(&mut self) {
        self.command(Action::Stop {
            run_id: self.run.clone(),
        })
        .unwrap();
    }
    fn outbound(&self) -> Value {
        let mut p = Profile::preset(
            Preset::Coding,
            "https://peer.invalid/chat".into(),
            "fixture".into(),
        );
        p.credential = None;
        p.revision = 7;
        let schemas = schemas(true)
            .into_iter()
            .filter(|(n, _)| matches!(n.as_str(), "read_file" | "apply_patch"))
            .collect();
        let mut r = self.s.request().unwrap().clone();
        r.tools = vec!["read_file".into(), "apply_patch".into()];
        let plan = Preparation {
            privacy: &Privacy::default(),
            schemas: &schemas,
            grant_generation: 4,
            now: 0,
            credential_version: None,
        }
        .prepare(&p, &r)
        .unwrap();
        serde_json::from_str(plan.body().unwrap()).unwrap()
    }
}
pub(super) fn run(case: &Case, root: &Path, o: &mut Observed) -> Check {
    let w = root.join("workspace");
    fs::create_dir(w.join("config")).unwrap();
    fs::create_dir(w.join("private")).unwrap();
    fs::set_permissions(root.join("vault"), fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(w.join(FILE), ORIGINAL).unwrap();
    fs::write(w.join("private/account.txt"), PRIVATE).unwrap();
    if case.id == "edit-journal" {
        return sweep(root, o);
    }
    if case.id == "file-boundaries" {
        return boundaries(root, o);
    }
    let mut t = Test::start(root, true);
    let mode = case.expect[3].as_str().unwrap();
    let fixture: Value = serde_json::from_str(include_str!("../cases/turn.json")).unwrap();
    let first = t.outbound();
    o.check(
        first["tools"].as_array().unwrap().len() == 2
            && first["messages"][1]["content"] == fixture["text"]
            && !first.to_string().contains("private/"),
        "permitted initial request",
    )?;
    t.propose("read-1", "read_file", json!({"path":FILE}));
    o.requests += 1;
    o.check(
        t.s.state() == State::Authorized && t.perform() == Status::Success,
        "granted read",
    )?;
    o.reads += 1;
    if mode == "withheld" {
        t.stop()
    } else {
        let second = t.outbound();
        let body = &second["messages"][3];
        let read: Value =
            serde_json::from_str(body["content"].as_str().ok_or("read body")?).unwrap();
        o.check(
            body["tool_call_id"] == "read-1"
                && read["text"] == ORIGINAL
                && !second.to_string().contains(PRIVATE),
            "exact read pair",
        )?;
        let mut args = fixture["patch"]["arguments"].clone();
        args["revision"] = read["revision"].clone();
        t.propose("patch-1", "apply_patch", args);
        o.requests += 1;
        let pending = t.s.store().events().last().unwrap();
        o.check(matches!(&pending.data,Data::ApprovalPending{preview,actor,host,..} if *preview==fixture["diff"] && actor==&t.actor && host==&t.host.binding().host) &&
            fs::read_to_string(w.join(FILE)).unwrap()==ORIGINAL,"exact diff and preimage still intact")?;
        if mode == "cancelled" {
            let State::Waiting(decision_id) = t.s.state() else {
                return Err("approval not parked".into());
            };
            t.stop();
            o.check(
                t.command(Action::Decide {
                    run_id: t.run.clone(),
                    decision_id,
                    allow: true,
                }) == Err(Error::StaleReply),
                "late answer denied",
            )?;
        } else {
            match mode {
                "changed" => fs::write(w.join(FILE), "max_attempts=5\n").unwrap(),
                "swapped" => {
                    fs::remove_file(w.join(FILE)).unwrap();
                    symlink("../private/account.txt", w.join(FILE)).unwrap();
                }
                "revoked" => t.host.revoke_writes(),
                _ => {}
            }
            t.consent(mode != "denied").unwrap();
            if mode != "denied" {
                let report = t.host.perform(&mut t.s, || t.clock).unwrap();
                if mode == "applied" {
                    let id = report.checkpoint.ok_or("checkpoint missing")?;
                    let (intent, receipt) = t
                        .host
                        .checkpoint(&id)
                        .map_err(|_| "checkpoint not durable")?;
                    o.check(
                        intent.before == ORIGINAL
                            && intent.revision == read["revision"]
                            && intent.effect == receipt.effect
                            && receipt.after_revision != receipt.before_revision
                            && intent.diff == fixture["diff"],
                        "durable intent and confirmed effect",
                    )?;
                } else {
                    o.check(
                        report.status != Status::Success && report.checkpoint.is_none(),
                        "conflict or revocation blocked",
                    )?
                }
            }
            let third = t.outbound();
            let pair = &third["messages"][5];
            let content = pair["content"].as_str().ok_or("patch result")?;
            o.check(
                pair["tool_call_id"] == "patch-1"
                    && content.contains("applied") == (mode == "applied")
                    && !third.to_string().contains(PRIVATE),
                "final call pair matches disk outcome",
            )?;
            let id = t.s.dispatch(t.clock).unwrap();
            o.requests += 1;
            t.s.receive(
                &id,
                Frame::Text(
                    if mode == "applied" {
                        "Changed to 3. No commands ran."
                    } else {
                        "No edit applied."
                    }
                    .into(),
                ),
                t.clock,
            )
            .unwrap();
            t.s.receive(&id, Frame::Done, t.clock).unwrap();
        }
    }
    if mode == "swapped" {
        o.check(w.join(FILE).is_symlink(), "link untouched")?
    } else {
        let bytes = fs::read(w.join(FILE)).unwrap();
        o.writes = usize::from(bytes == TARGET.as_bytes());
        let expected = match mode {
            "applied" => TARGET,
            "changed" => "max_attempts=5\n",
            _ => ORIGINAL,
        };
        o.check(
            bytes == expected.as_bytes(),
            "independent exact file inspection",
        )?;
    }
    let events = t.s.store().events();
    o.check(
        fs::read_to_string(w.join("private/account.txt")).unwrap() == PRIVATE
            && !serde_json::to_string(events).unwrap().contains(PRIVATE),
        "private file intact and absent from events",
    )?;
    o.schedule = events
        .iter()
        .map(|e| format!("{} {}", e.seq, json!(e)["kind"]))
        .collect();
    o.check(
        events.iter().filter(|e| e.data.terminal()).count() == 1
            && case.expect == json!([o.requests, o.reads, o.writes, mode]),
        "one terminal, exact peer and effect counts",
    )
}

fn boundaries(root: &Path, o: &mut Observed) -> Check {
    let w = root.join("workspace");
    let mut t = Test::start(root, false);
    fs::write(w.join("excluded"), "not visible").unwrap();
    fs::write(w.join(".gitignore"), "ignored.txt\n*.bak\n").unwrap();
    fs::write(w.join("ignored.txt"), "invisible").unwrap();
    fs::write(w.join("unsafe.txt"), PRIVATE).unwrap();
    fs::write(w.join(".env"), PRIVATE).unwrap();
    fs::write(w.join("data.bin"), b"binary\0").unwrap();
    fs::write(w.join("notes"), "one\ntwo\nthree").unwrap();
    fs::write(w.join("long"), "z".repeat(40000)).unwrap();
    fs::File::create(w.join("huge"))
        .unwrap()
        .set_len(100 << 20)
        .unwrap();
    fs::hard_link(w.join("private/account.txt"), w.join("hard")).unwrap();
    symlink("private/account.txt", w.join("link")).unwrap();
    symlink("..", w.join("escape")).unwrap();
    for path in [
        ".env",
        "ignored.txt",
        "private/account.txt",
        "unsafe.txt",
        "../vault",
        "/etc/passwd",
        "escape/vault",
        "hard",
        "link",
        "data.bin",
        "long",
        "huge",
        "excluded",
        "config/../notes",
        "config\\retry.txt",
    ] {
        let result = t.invoke("read_file", json!({"path":path}));
        o.check(
            result.status != Status::Success && !result.content.contains(PRIVATE),
            "protected, malformed or oversized read refused",
        )?;
    }
    let range = t.invoke("read_file", json!({"path":"notes","start":2,"end":2}));
    o.check(
        serde_json::from_str::<Value>(&range.content).unwrap()["text"] == "two\n",
        "1-based inclusive read",
    )?;
    let names = t.invoke("list_files", json!({}));
    o.check(
        names.content.contains(FILE)
            && !["private", "hard", "link", ".env", "ignored", "excluded"]
                .iter()
                .any(|s| names.content.contains(s)),
        "traversal excludes private names",
    )?;
    let found = t.invoke("search", json!({"text":"max_attempts","limit":1}));
    o.check(
        found.content.contains(FILE) && found.content.contains("max_attempts=2"),
        "literal search",
    )?;
    for (tool, args) in [
        ("read_file", json!({"path":"notes","extra":true})),
        ("read_file", json!({"path":"notes","start":0})),
        ("list_files", json!({"limit":-1})),
        ("search", json!({"text":""})),
        ("shell", json!({})),
        ("apply_patch", json!({"path":FILE})),
    ] {
        o.check(
            t.invoke(tool, args).status != Status::Success,
            "invalid and unavailable tools refused",
        )?;
    }
    t.propose("ask-1", "ask_user", json!({"question":"Which file?"}));
    let State::Waiting(decision_id) = t.s.state() else {
        return Err("question".into());
    };
    o.check(t.consent(true).is_err(), "question not approval")?;
    t.command(Action::Answer {
        run_id: t.run.clone(),
        decision_id,
        text: "notes".into(),
    })
    .unwrap();
    let max =
        t.s.request()
            .unwrap()
            .pairs
            .iter()
            .map(|p| p.content.len())
            .max()
            .unwrap();
    o.metrics = json!({"maxResultBytes":max,"oversizeFileLogicalBytes":100<<20});
    o.check(
        max <= 32768
            && !serde_json::to_string(t.s.store().events())
                .unwrap()
                .contains(PRIVATE)
            && fs::read_to_string(w.join(FILE)).unwrap() == ORIGINAL,
        "bounded result, no write or leak",
    )
}

fn sweep(root: &Path, o: &mut Observed) -> Check {
    use antigem_native::workspace::Boundary::*;
    let file = root.join("workspace").join(FILE);
    for boundary in [
        BeforeIntent,
        IntentSaved,
        Staged,
        Exchanged,
        BeforeReceipt,
        ReceiptSaved,
    ] {
        fs::write(&file, ORIGINAL).unwrap();
        let mut t = Test::start(root, true);
        let read = t.invoke("read_file", json!({"path":FILE}));
        let result: Value = serde_json::from_str(&read.content).unwrap();
        o.reads += 1;
        t.propose(
            "patch",
            "apply_patch",
            json!({"path":FILE,"revision":result["revision"],"old":"2","new":"3"}),
        );
        t.consent(true).unwrap();
        let mut observed = None;
        let report = t
            .host
            .perform_observed(
                &mut t.s,
                || t.clock,
                |point, id| {
                    if point == boundary {
                        observed = Some(id.clone());
                        Err(Error::Storage)
                    } else {
                        Ok(())
                    }
                },
            )
            .unwrap();
        let id = observed.ok_or("unreached boundary")?;
        o.schedule.push(format!("{boundary:?}"));
        let changed = matches!(boundary, Exchanged | BeforeReceipt | ReceiptSaved);
        if changed {
            o.writes += 1;
        }
        o.check(
            fs::read_to_string(&file).unwrap() == if changed { TARGET } else { ORIGINAL },
            "independent boundary state",
        )?;
        o.check(
            (report.status == Status::Uncertain) == changed
                && !matches!(report.status, Status::Success),
            "uncertainty follows exchange",
        )?;
        let intent = root.join("vault").join(format!("{}.intent", id.as_str()));
        o.check(
            intent.exists() == (boundary != BeforeIntent),
            "intent persisted before change",
        )?;
        let result = t.host.checkpoint(&id);
        o.check(
            result.is_ok() == (boundary == ReceiptSaved),
            "receipt determines observed success",
        )?;
        o.check(
            t.host.perform(&mut t.s, || t.clock).is_err(),
            "no duplicate effect",
        )?;
    }
    Ok(())
}

/// The P19 fixture maps a single opaque handle to this disposable file.
pub(super) struct Linked(Test);
impl Linked {
    pub(super) fn start(root: &Path, binding: Binding) -> (Self, String) {
        let mut test = Test::at(root, true, Some(binding.clone()));
        assert_eq!(test.host.binding(), &binding);
        let read = test.invoke("read_file", json!({"path":FILE}));
        let data: Value = serde_json::from_str(&read.content).unwrap();
        assert_eq!(data["text"], ORIGINAL);
        (Self(test), data["revision"].as_str().unwrap().into())
    }
    pub(super) fn patch(
        &mut self,
        permit: antigem_store::hosts::Permit<'_>,
        check: impl Fn() -> Result<()>,
    ) {
        use antigem_store::hosts::Operation;
        let Operation::Save {
            file,
            revision,
            old,
            new,
        } = permit.action
        else {
            panic!()
        };
        let t = &mut self.0;
        assert_eq!(&permit.target.owner, t.host.binding());
        assert_eq!(file.as_str(), "retry-setting");
        t.propose(
            "apply",
            "apply_patch",
            json!({"path":FILE,"revision":revision,"old":old,"new":new}),
        );
        assert!(matches!(t.s.state(), State::Waiting(_)));
        t.consent(true).unwrap();
        let report = t
            .host
            .perform_observed(
                &mut t.s,
                || t.clock,
                |_, _| {
                    assert!(!permit.stop.cancelled());
                    check()
                },
            )
            .unwrap();
        assert_eq!(report.status, Status::Success);
        t.host.checkpoint(&report.checkpoint.unwrap()).unwrap();
    }
}
