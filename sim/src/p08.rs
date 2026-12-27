use super::*;
use antigem_contract::*;
use antigem_engine::{
    budget::{Budget, Kind, MIB},
    spend::Spend,
    *,
};
use antigem_native::{
    helper::{Helper, isolated},
    http::*,
    workspace::Workspace,
};
use antigem_providers::{
    editor::OperationKind,
    plan::{Preparation, Preset, Profile},
    privacy::Privacy,
    wire::Continuation,
};
use antigem_store::{
    context::*,
    knowledge::{Mode, Submitter},
    *,
};
use std::{os::unix::fs::PermissionsExt, path::Path, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc,
};

const MARK: &str = "volatile-leaf-94726";
const PARTIAL: &str = "unfinished-burst";
const FILE: &str = "settings.txt";
fn id(name: &str) -> RequestId {
    RequestId::new(name).unwrap()
}
struct Rig {
    s: SqlStore,
    ws: Workspace,
    e: Session<SqlStore>,
    profile: Profile,
    guard: Privacy,
    continuation: Continuation,
}
impl Rig {
    fn new(root: &Path, enabled: bool) -> Self {
        let vault = root.join("private");
        let work = root.join("project");
        fs::create_dir_all(&vault).unwrap();
        fs::create_dir_all(&work).unwrap();
        fs::set_permissions(&vault, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(work.join(FILE), "threshold=5\n").unwrap();
        let mut profile = Profile::preset(
            Preset::Coding,
            "https://offline.invalid/chat".into(),
            "fixture".into(),
        );
        profile.credential = None;
        profile.stream = false;
        let b = Binding {
            thread_id: ThreadId::new("t").unwrap(),
            session_id: SessionId::new("s").unwrap(),
            host: HostId::new("lab").unwrap(),
            account: profile.account.clone(),
            profile: profile.id.clone(),
            provider: profile.provider.clone(),
            workspace: WorkspaceId::new("project").unwrap(),
            owner_generation: 1,
        };
        let actor = ActorId::new("owner").unwrap();
        let guard = Privacy::default();
        let ws =
            Workspace::open(&work, Some(&vault), b, actor.clone(), guard.clone(), vec![]).unwrap();
        let db = Database::open(&vault, Budget::process()).unwrap();
        let s = db.create(&actor, ws.binding().clone()).unwrap();
        s.pin_profile(&profile).unwrap();
        let mut p = ContextPolicy {
            task: Some("keep original constraints".into()),
            ..Default::default()
        };
        if enabled {
            p.memory.mode = Mode::Suggest;
            p.history_tools = true
        }
        s.configure_context(0, &p, &guard).unwrap();
        let mut registry = ws.registry();
        s.context_tools(&mut registry).unwrap();
        let e = s.engine(registry.into_keys().collect(), 16).unwrap();
        Self {
            s,
            ws,
            e,
            profile,
            guard,
            continuation: Continuation::default(),
        }
    }
    fn submit(&mut self, action: Action) -> Receipt {
        self.e
            .submit(
                self.s.actor(),
                &Command {
                    thread_id: self.s.binding().thread_id.clone(),
                    session_id: self.s.binding().session_id.clone(),
                    schema_version: VERSION,
                    expected_owner_generation: 1,
                    client_request_id: id(&format!("c{}", self.e.cursor())),
                    action,
                },
                Clock::default(),
            )
            .unwrap()
    }
    fn start(&mut self, text: &str) {
        self.submit(Action::Send {
            profile_revision: 1,
            text: text.into(),
        });
    }
    fn approve(&mut self) {
        let State::Waiting(decision_id) = self.e.state() else {
            panic!("expected approval")
        };
        self.submit(Action::Decide {
            run_id: self.s.summary().unwrap().active_run.unwrap(),
            decision_id,
            allow: true,
        });
    }
    fn plan(&self) -> Selection {
        let mut schemas = self.ws.registry();
        self.s.context_tools(&mut schemas).unwrap();
        let prep = Preparation {
            privacy: &self.guard,
            schemas: &schemas,
            grant_generation: 1,
            now: 0,
            credential_version: None,
        };
        self.s
            .plan_context(
                &prep,
                &self.profile,
                self.e.request().unwrap(),
                SelectionOptions {
                    history: true,
                    now_ms: 0,
                    continuation: Some(&self.continuation),
                },
            )
            .unwrap()
    }
    fn proposed(&mut self, c: &str, name: &str, args: Value) {
        let attempt = self.e.dispatch(Clock::default()).unwrap();
        self.e
            .receive(
                &attempt,
                Frame::Calls(vec![Call {
                    id: CallId::new(c).unwrap(),
                    name: name.into(),
                    arguments: args,
                }]),
                Clock::default(),
            )
            .unwrap()
    }
    fn tool(&mut self, c: &str, name: &str, args: Value) -> Value {
        let now = Clock::default();
        self.proposed(c, name, args);
        let call = self.e.proposed().unwrap();
        let mut review = self.ws.review_service(call, now).unwrap();
        let lib = self.s.library(&self.guard, 0);
        let intent = lib.review_tool(review.call(), &self.profile.model).unwrap();
        review.describe(intent.preview().into()).unwrap();
        self.e.review(&mut review, now).unwrap();
        self.approve();
        let permit = self.e.begin(now).unwrap();
        let call = self.ws.authorize_service(review, &permit, now).unwrap();
        let result = self
            .s
            .library(&self.guard, 0)
            .execute_tool(intent, &call)
            .unwrap();
        let parsed = serde_json::from_str(&result).unwrap();
        self.e
            .finish(permit, Status::Success, result, None, now)
            .unwrap();
        parsed
    }
    fn finish(&mut self) {
        let attempt = self.e.dispatch(Clock::default()).unwrap();
        self.e
            .receive(&attempt, Frame::Text("done".into()), Clock::default())
            .unwrap();
        self.e
            .receive(&attempt, Frame::Done, Clock::default())
            .unwrap()
    }
}
pub(super) fn run(case: &Case, root: &Path, o: &mut Observed) -> Check {
    match case.id.as_str() {
        "memory-lifecycle" => memory(root, o),
        "context-selection" => selection(root, o),
        "volatile-pressure" => pressure(root, o),
        "btw-isolation" => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(pair(root, o)),
        _ => Err("missing case".into()),
    }
}
fn memory(root: &Path, o: &mut Observed) -> Check {
    let mut r = Rig::new(root, true);
    r.start("This project uses pnpm");
    let f = json!({"title":"Package manager","category":"convention","text":"pnpm","scope":"session","evidence":[0]});
    let initial = r.tool("remember", "memory_propose", f.clone());
    let memory = initial["saved"]["id"].as_str().ok_or("saved entry")?;
    let got = r.tool("recall", "memory_get", json!({"id":memory,"revision":1}));
    o.check(
        got["observation"].as_str().unwrap().contains("pnpm") && got["evidence"] == json!([1]),
        "model-proposed fact has bound message provenance",
    )?;
    r.finish();
    r.s.compact(r.s.message_count().unwrap(), &r.guard).unwrap();
    r.start("Correction. Use cargo instead.");
    let mut edit = f.clone();
    edit["text"] = json!("cargo");
    let corrected = r.tool(
        "correction",
        "memory_correct",
        json!({"id":memory,"revision":1,"fact":edit}),
    );
    o.check(
        corrected["saved"]["revision"] == 2
            && r.s.digest().unwrap().is_none()
            && r.s.check_chain().is_err(),
        "correction invalidates summary and old chain",
    )?;
    r.submit(Action::Stop {
        run_id: r.s.summary().unwrap().active_run.unwrap(),
    });
    r.start("Forget the package manager.");
    let fresh = r.plan();
    let body = fresh.plan.body().unwrap();
    o.check(
        !body.contains("pnpm") && body.contains("cargo"),
        "old fact absent from newly selected request",
    )?;
    r.s.commit_disclosure(&fresh.report, 0).unwrap();
    let erased = r.tool(
        "delete",
        "memory_correct",
        json!({"id":memory,"revision":2,"forget":true}),
    );
    o.check(
        erased["forgotten"] == memory,
        "reviewed removal of the corrected version",
    )?;
    r.submit(Action::Stop {
        run_id: r.s.summary().unwrap().active_run.unwrap(),
    });
    r.start("Continue without any prior claims.");
    let next = r.plan();
    let text = next.plan.body().unwrap();
    let lib = r.s.library(&r.guard, 1);
    o.check(
        !text.contains("pnpm")
            && !text.contains("cargo")
            && lib.export(Vec::new()).unwrap() == 0
            && lib
                .propose(
                    &id("legacy-copy"),
                    Submitter::Model("fixture"),
                    serde_json::from_value(f).unwrap(),
                    Some(2),
                )
                .is_err(),
        "no stale model, sync or export resurrection",
    )?;
    o.requests = 5;
    o.writes = 3;
    o.reads = 1;
    Ok(())
}
fn selection(root: &Path, o: &mut Observed) -> Check {
    let mut r = Rig::new(root, false);
    let full = "x".repeat(32768);
    for _ in 0..400 {
        r.s.import(&[("user", "previous"); 250]).unwrap()
    }
    r.s.import(&[
        ("assistant", &full),
        ("tool", "orphan"),
        ("note", "stable tail"),
    ])
    .unwrap();
    let d = r.s.compact(100000, &r.guard).unwrap();
    o.check(
        d.references.len() <= 32 && d.text.len() <= 3072,
        "bounded extractive compaction after 100K",
    )?;
    r.start("intact user prompt");
    let a = r.plan();
    let b = r.plan();
    let text = a.plan.body().unwrap();
    o.check(
        text == b.plan.body().unwrap()
            && text.contains("intact user prompt")
            && text.contains("stable tail")
            && !text.contains("orphan")
            && text.contains("[message 100001]"),
        "oversized range replaces detail with reference and preserves current input",
    )?;
    let mut schemas = Default::default();
    r.s.context_tools(&mut schemas).unwrap();
    o.check(
        schemas.is_empty() && o.requests == 0,
        "disabled helpers publish no schemas and send no requests",
    )?;
    o.metrics = json!({"history":100003,"selected":a.report.selected.len(),"tokens":a.plan.manifest().estimated_input_tokens});
    Ok(())
}

fn pressure(root: &Path, o: &mut Observed) -> Check {
    let mut r = Rig::new(root, false);
    r.start("Keep working");
    let pool = Budget::process();
    let held = pool
        .reserve(Kind::Tool, None, 60 * MIB - pool.stats().current)
        .unwrap();
    let p = isolated(&r.profile, OperationKind::Side).unwrap();
    let helper = Helper {
        profile: &p,
        privacy: &r.guard,
        generation: 1,
        now: 0,
        session: &r.s.binding().session_id,
        max_bytes: 16384,
    };
    let before = r.s.db().disk_bytes().unwrap();
    o.check(
        helper.prepare("snapshot", MARK).is_err() && r.s.db().disk_bytes().unwrap() == before,
        "pressure refusal leaves private disk unchanged",
    )?;
    drop(held);
    let separate = Budget::new(Default::default()).unwrap();
    let first = separate.begin_attempt(true).unwrap();
    o.check(
        separate.begin_attempt(true).is_err() && separate.begin_attempt(false).is_ok(),
        "side saturation preserves main slot",
    )?;
    drop(first);
    o.check(separate.stats().side_requests == 0, "slots released")?;
    r.submit(Action::Stop {
        run_id: r.s.summary().unwrap().active_run.unwrap(),
    });
    o.check(
        r.s.summary().unwrap().phase == Phase::Idle,
        "main control reserve remains available",
    )
}
async fn side(r: &Rig, script: &str, o: &mut Observed) -> Check {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut profile = isolated(&r.profile, OperationKind::Side).unwrap();
    profile.endpoint = format!("http://{}/chat", listener.local_addr().unwrap());
    profile.recovery.max_retries = 0;
    let snapshot = r.s.snapshot(Purpose::Side, true, 8192, &r.guard).unwrap();
    let helper = Helper {
        profile: &profile,
        privacy: &r.guard,
        generation: 1,
        now: 0,
        session: &r.s.binding().session_id,
        max_bytes: 16384,
    };
    let preview = helper.prepare(&snapshot.text, MARK).unwrap();
    o.check(
        r.s.trace_plan(&id("side"), preview.plan()).is_err(),
        "trace service rejects side requests",
    )?;
    let client = Client::new(Arc::new(EphemeralVault::default()), r.guard.clone());
    let (tx, mut rx) = mpsc::channel(1);
    let peer = async {
        let (mut socket, addr) = listener.accept().await.unwrap();
        assert!(addr.ip().is_loopback());
        let mut raw = vec![];
        while !raw.ends_with(b"\r\n\r\n") {
            raw.push(socket.read_u8().await.unwrap());
            assert!(raw.len() < 8192)
        }
        let count: usize = std::str::from_utf8(&raw)
            .unwrap()
            .lines()
            .find_map(|l| l.strip_prefix("content-length: "))
            .unwrap()
            .parse()
            .unwrap();
        assert!(count < MAX_MESSAGE);
        let mut data = vec![0; count];
        socket.read_exact(&mut data).await.unwrap();
        let body: Value = serde_json::from_slice(&data).unwrap();
        let content = body.to_string();
        assert!(
            body["store"] == false
                && body.get("tools").is_none()
                && content.contains(MARK)
                && content.contains("change threshold")
                && !content.contains(PARTIAL)
                && !content.contains("threshold=8")
        );
        if script != "ok" {
            assert!(content.contains("threshold=5") && content.contains("read_file"))
        }
        if script == "drop" {
            return;
        }
        if script == "cancel" {
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 500\r\n\r\n")
                .await
                .unwrap();
            tx.send(Control::Cancel).await.unwrap();
            let _ = socket.read_u8().await;
            return;
        }
        let response=match script{
            "ok"=>json!({"choices":[{"index":0,"finish_reason":"stop","message":{"role":"assistant","content":MARK}}]}),
            "quota"=>json!({"error":{"code":"insufficient_quota"}}),
            name=>json!({"choices":[{"index":0,"finish_reason":"tool_calls","message":{"role":"assistant","content":null,"tool_calls":[{"type":"function","id":"hostile","function":{"name":name,"arguments":"{}"}}]}}]}),
        }.to_string();
        let status = if script == "quota" { 429 } else { 200 };
        let text = format!(
            "HTTP/1.1 {status} answer\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
            response.len()
        );
        socket.write_all(text.as_bytes()).await.unwrap();
    };
    let spend = Spend::new(None);
    let operation = id("side");
    let send = preview.send(&client, &spend, &operation, &mut rx, |_| {});
    let ((), result) =
        tokio::time::timeout(Duration::from_secs(3), async { tokio::join!(peer, send) })
            .await
            .map_err(|_| "side timeout")?;
    o.requests += 1;
    o.schedule.push(script.into());
    let ok = match script {
        "ok" => result.is_ok_and(|v| v.text() == MARK),
        "drop" => matches!(result, Err(Error::Interrupted | Error::Unavailable)),
        "cancel" => matches!(result, Err(Error::Cancelled)),
        "quota" => matches!(result, Err(Error::Budget)),
        _ => matches!(result, Err(Error::Denied)),
    };
    o.check(
        ok,
        "independent side outcome, no tools or persistent observer",
    )
}
fn clean(root: &Path) -> bool {
    fs::read_dir(root).unwrap().all(|entry| {
        let p = entry.unwrap().path();
        if p.is_dir() {
            clean(&p)
        } else {
            !fs::read(&p)
                .unwrap()
                .windows(MARK.len())
                .any(|w| w == MARK.as_bytes())
        }
    })
}
async fn exercise(root: &Path, with_side: bool, o: &mut Observed) -> Check<Value> {
    let mut r = Rig::new(root, true);
    let now = Clock::default();
    let mut prompts = vec![];
    r.start("change threshold to eight");
    prompts.push(r.plan().plan.body().unwrap().to_owned());
    let attempt = r.e.dispatch(now).unwrap();
    r.e.receive(&attempt, Frame::Text(PARTIAL.into()), now)
        .unwrap();
    if with_side {
        side(&r, "ok", o).await?
    }
    r.e.receive(
        &attempt,
        Frame::Calls(vec![Call {
            id: CallId::new("read").unwrap(),
            name: "read_file".into(),
            arguments: json!({"path":FILE}),
        }]),
        now,
    )
    .unwrap();
    r.e.review(&mut r.ws, now).unwrap();
    let read = r.ws.perform(&mut r.e, || now).unwrap();
    o.reads += 1;
    let old: Value = serde_json::from_str(&read.content).unwrap();
    let revision = old["revision"].as_str().unwrap();
    prompts.push(
        r.plan()
            .plan
            .body()
            .unwrap()
            .replace(revision, "read-revision"),
    );
    r.proposed(
        "edit",
        "apply_patch",
        json!({"path":FILE,"old":"threshold=5","new":"threshold=8","revision":revision}),
    );
    r.e.review(&mut r.ws, now).unwrap();
    let cursor = r.e.cursor();
    let waiting = r.e.state();
    let mut before = vec![];
    r.s.export(&mut before).unwrap();
    if with_side {
        for script in ["apply_patch", "memory_propose", "cancel", "drop", "quota"] {
            side(&r, script, o).await?;
            o.check(
                r.e.cursor() == cursor
                    && r.e.state() == waiting
                    && matches!(waiting, State::Waiting(_)),
                "main approval identity and cursor preserved",
            )?;
        }
    }
    let mut after = vec![];
    r.s.export(&mut after).unwrap();
    o.check(
        before == after && clean(root),
        "pending transcript, diagnostics and files untouched",
    )?;
    r.approve();
    let effect = r.ws.perform(&mut r.e, || now).unwrap();
    o.writes += 1;
    let changed: Value = serde_json::from_str(&effect.content).unwrap();
    let new = changed["revision"].as_str().unwrap();
    prompts.push(
        r.plan()
            .plan
            .body()
            .unwrap()
            .replace(revision, "read-revision")
            .replace(new, "write-revision"),
    );
    r.finish();
    o.requests += 3;
    let queue = r.s.summary().unwrap().queued;
    let task = r.s.context_policy().unwrap().1.task;
    let memory = r.s.library(&r.guard, 0).export(Vec::new()).unwrap();
    let continuation = r.continuation.receipt().cloned();
    let file = fs::read_to_string(root.join("project").join(FILE)).unwrap();
    let actor = r.s.actor().clone();
    let binding = r.s.binding().clone();
    drop(r);
    let db = Database::open(&root.join("private"), Budget::process()).unwrap();
    let s = db.attach(&actor, &binding.session_id).unwrap();
    let mut export = vec![];
    s.export(&mut export).unwrap();
    let mut e = s.engine(vec![], 1).unwrap();
    e.submit(
        &actor,
        &Command {
            schema_version: 1,
            expected_owner_generation: 1,
            client_request_id: id("again"),
            thread_id: binding.thread_id,
            session_id: binding.session_id,
            action: Action::Send {
                text: "Continue".into(),
                profile_revision: 1,
            },
        },
        now,
    )
    .unwrap();
    let mut profile = Profile::preset(
        Preset::Coding,
        "https://offline.invalid/chat".into(),
        "fixture".into(),
    );
    profile.stream = false;
    profile.credential = None;
    let follow = s
        .plan_context(
            &Preparation {
                privacy: &Privacy::default(),
                schemas: &Default::default(),
                grant_generation: 1,
                now: 0,
                credential_version: None,
            },
            &profile,
            e.request().unwrap(),
            SelectionOptions {
                history: true,
                continuation: None,
                now_ms: 0,
            },
        )
        .unwrap();
    let next = follow
        .plan
        .body()
        .unwrap()
        .replace(revision, "read-revision")
        .replace(new, "write-revision");
    o.check(
        !String::from_utf8(export).unwrap().contains(MARK)
            && !next.contains(MARK)
            && clean(root)
            && file == "threshold=8\n",
        "reopened private root, SQLite, export and next request are clean",
    )?;
    Ok(
        json!({"prompts":prompts,"next":next,"queue":queue,"task":task,"memory":memory,"cursor":cursor,"continuation":continuation,"file":file}),
    )
}
async fn pair(root: &Path, o: &mut Observed) -> Check {
    let baseline = exercise(&root.join("baseline"), false, o).await?;
    let with = exercise(&root.join("with"), true, o).await?;
    o.check(
        baseline == with,
        "paired main inputs and effects match after normalizing inode-derived revisions",
    )?;
    o.metrics = json!({"paired":true,"side_requests":6,"main_per_copy":3,"side_effects":0,"durable_side_bytes":0});
    Ok(())
}
