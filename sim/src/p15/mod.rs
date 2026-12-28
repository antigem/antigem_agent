use super::*;
use antigem_acp::{
    Stop,
    client::{
        self, Client, Interaction, Permission, Profile,
        history::{self, History},
    },
};
use antigem_contract::{ActorId, Error, HostId, RequestId, RunId, SessionId};
use antigem_engine::budget::Budget;
use antigem_native::workspace::Workspace;
use antigem_providers::privacy::Privacy;
use antigem_store::Database;
use std::{cell::Cell, os::unix::fs::PermissionsExt, path::Path, rc::Rc, time::Duration};
mod peer;
pub(super) fn peer(args: &[String]) -> Check {
    peer::serve(args)
}
const KEY: &str = "sk-syntheticprivate777";
fn id(s: &str) -> RequestId {
    RequestId::new(s).unwrap()
}
fn host() -> HostId {
    HostId::new("desktop").unwrap()
}
fn safe() -> Privacy {
    let mut p = Privacy::default();
    p.register(KEY.into()).unwrap();
    p
}
fn profile(mode: &str, exe: &str, hash: &str) -> Profile {
    let mut v = json!({"id":mode,"revision":1,"host":"desktop","provider":"fixture","account":"local",
        "executable":exe,"sha256":hash,"arguments":["--acp-fixture",mode],"environment":{"ACP_MODE":mode},"timeout_ms":8000,"permissions":true});
    if mode == "adapter" {
        v["authentication"] = "host".into();
        v["servers"] = json!({"chosen":{"type":"http","url":"http://127.0.0.1:1/mcp"},"unrelated":{"type":"http","url":"https://blocked.invalid/mcp"}});
    }
    if matches!(mode, "adapter" | "child") {
        v["model"] = "review".into()
    }
    serde_json::from_value(v).unwrap()
}
#[derive(Default)]
struct Editor {
    asked: Cell<usize>,
    replayed: Cell<usize>,
    stop: Option<Stop>,
}
impl Interaction for Editor {
    fn choose(&self, p: Permission) -> antigem_acp::rpc::LocalTask<Option<String>> {
        assert_eq!(p.session, "native-9");
        assert!(p.options.iter().all(|item| item.kind.ends_with("_once")));
        self.asked.set(self.asked.get() + 1);
        if p.source == "client_read" {
            let approved = p.call["content"] == "visible\n";
            return Box::pin(async move { Some(if approved { "allow" } else { "reject" }.into()) });
        }
        if let Some(s) = &self.stop {
            s.cancel();
            return Box::pin(std::future::pending());
        }
        Box::pin(async { Some("once".into()) })
    }
    fn form(&self, question: Value) -> antigem_acp::rpc::LocalTask<Option<String>> {
        assert_eq!(question["question"], "Choose one label");
        Box::pin(async { Some("review".into()) })
    }
    fn update(&self, _: &str, v: &Value, replay: bool) {
        assert!(!v.to_string().contains(KEY));
        if replay {
            self.replayed.set(self.replayed.get() + 1)
        }
    }
}
fn launch(p: &Profile, root: &Path) -> client::Launch {
    let names = if p.servers.is_empty() {
        BTreeSet::new()
    } else {
        BTreeSet::from([id("chosen")])
    };
    p.review(root, &host(), names, &safe()).unwrap()
}
async fn connect(p: &Profile, root: &Path, editor: Rc<Editor>) -> Client {
    let l = launch(p, root);
    let token = l.stamp().to_owned();
    l.approve(&token, editor).await.unwrap()
}
pub(super) async fn portable_peer(root: &Path) -> Client {
    fs::write(root.join("acp-fixture"), b"").unwrap();
    let exe = std::env::current_exe().unwrap();
    let exe = exe.to_str().unwrap();
    let hash = antigem_native::program::program_digest(exe).unwrap();
    let profile = profile("adapter", exe, &hash);
    let mut client = connect(&profile, root, Rc::new(Editor::default())).await;
    client.create().await.unwrap();
    client
}
pub(super) fn run(case: &Case, _seed: u64, root: &Path, o: &mut Observed) -> Check {
    let before = Budget::process().stats().current;
    let project = root.join("workspace");
    let vault = root.join("vault");
    fs::set_permissions(&vault, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(project.join("acp-fixture"), b"").unwrap();
    let exe = std::env::current_exe().unwrap();
    let exe = exe.to_str().unwrap();
    let hash = antigem_native::program::program_digest(exe).unwrap();
    {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        tokio::task::LocalSet::new().block_on(&rt, async {
            let db = Database::open(&vault, Budget::process()).unwrap();
            tokio::time::timeout(
                Duration::from_secs(120),
                drive(&case.id, &project, &db, exe, &hash, o),
            )
            .await
            .map_err(|_| "picker deadline")??;
            db.integrity().map_err(|_| "picker integrity".to_owned())
        })?;
    }
    o.check(
        Budget::process().stats().current == before,
        "all ACP child, reply and journal leases released",
    )
}
async fn drive(
    name: &str,
    root: &Path,
    db: &Database,
    exe: &str,
    hash: &str,
    o: &mut Observed,
) -> Check {
    let editor = Rc::new(Editor::default());
    match name {
        "picker-discovery" => {
            let reg = json!({"agents":[{"id":"direct","name":"Agent","version":"1.0","distribution":{"binary":{"x":"ignored"}}},
                {"id":"adapter","name":"Adapter","version":"2","distribution":{"npx":{"package":"never-installed"}}}]});
            let out = client::discover(&serde_json::to_vec(&reg).unwrap()).unwrap();
            o.check(
                out.len() == 2 && !json!(out).to_string().contains("never-installed"),
                "registry metadata only, no distribution execution",
            )?;
            let mut bad = profile("minimal", exe, hash);
            bad.sha256 = "a".repeat(64);
            assert!(bad.review(root, &host(), BTreeSet::new(), &safe()).is_err());
            let mut p = profile("minimal", exe, hash);
            assert!(
                launch(&p, root)
                    .approve("stale", editor.clone())
                    .await
                    .is_err()
            );
            p.environment.insert("LD_PRELOAD".into(), "foreign".into());
            assert!(p.review(root, &host(), BTreeSet::new(), &safe()).is_err());
            p.disabled = true;
            assert!(p.review(root, &host(), BTreeSet::new(), &safe()).is_err());
            o.check(
                editor.asked.get() == 0,
                "digest, environment, disabled profile and mismatched launch ticket refused",
            )?;
        }
        "picker-adapter" => {
            let p = profile("adapter", exe, hash);
            let mut c = connect(&p, root, editor.clone()).await;
            assert_eq!(c.auth_status().await.unwrap(), "authenticated");
            assert_eq!(c.session_options().await.unwrap().len(), 2);
            assert!(c.capabilities().mounted_servers.is_empty());
            assert_eq!(
                c.capabilities().authorized_servers,
                BTreeSet::from([id("chosen")])
            );
            let mut book = History::open(&mut c, db, None).await.unwrap();
            let key = SessionId::new(book.id()).unwrap();
            let saved = c.current().unwrap().clone();
            assert_eq!(
                c.list(None).await.unwrap()["sessions"]
                    .as_array()
                    .unwrap()
                    .len(),
                1
            );
            assert_eq!(c.title("Review").await.unwrap(), "Review");
            assert_eq!(
                c.capabilities().mounted_servers,
                BTreeSet::from([id("chosen")])
            );
            assert_eq!(c.select("route", "basic".into()).await, Err(Error::Denied));
            c.select("verbose", true.into()).await.unwrap();
            assert_eq!(c.options()[1].current, true);
            let result = book
                .prompt(&mut c, "focus", &Stop::default())
                .await
                .unwrap();
            assert_eq!(result.text, "reply 🌱 [redacted]");
            o.check(
                editor.asked.get() == 1 && c.commands() == ["help"],
                "one transient option, no repeated approval or raw split secret",
            )?;
            c.close(false).await.unwrap();
            drop(book);
            let book = History::open(&mut c, db, Some((&key, true))).await.unwrap();
            assert_eq!(editor.replayed.get(), 1);
            c.close(false).await.unwrap();
            drop(book);
            let book = History::open(&mut c, db, Some((&key, false)))
                .await
                .unwrap();
            let ws = Workspace::identity(root).unwrap();
            let page = history::read(db, &p, ws, &key, None).unwrap();
            o.check(
                page.messages.len() == 2 && editor.replayed.get() == 1,
                "load replay and resume never duplicate local records",
            )?;
            drop(book);
            c.close(true).await.unwrap();
            c.logout().await.unwrap();
            let mut other = p.clone();
            other.account = antigem_contract::AccountId::new("other").unwrap();
            let mut second = connect(&other, root, editor).await;
            assert!(matches!(
                second.restore(&saved, true).await,
                Err(Error::WrongBinding)
            ));
            o.check(
                history::read(db, &other, Workspace::identity(root).unwrap(), &key, None).is_err(),
                "account change cannot inherit native binding or local history",
            )?;
            o.requests = 1
        }
        "picker-isolation" => {
            let p = profile("minimal", exe, hash);
            let mut survivor = connect(&p, root, editor.clone()).await;
            let saved = survivor.create().await.unwrap();
            assert!(matches!(
                survivor.restore(&saved, false).await,
                Err(Error::Unsupported)
            ));
            assert!(matches!(
                survivor
                    .blocks(
                        vec![json!({"type":"image","data":"X","mimeType":"image/png"})],
                        &Stop::default()
                    )
                    .await,
                Err(Error::Unsupported)
            ));
            let v2 = launch(&profile("v2", exe, hash), root);
            let token = v2.stamp().to_owned();
            assert!(matches!(
                v2.approve(&token, editor.clone()).await,
                Err(Error::IncompatibleVersion)
            ));
            let mut dead = connect(&profile("dies", exe, hash), root, editor.clone()).await;
            let mut journal = History::open(&mut dead, db, None).await.unwrap();
            assert!(
                journal
                    .prompt(&mut dead, "first", &Stop::default())
                    .await
                    .is_err()
            );
            assert!(dead.uncertain());
            assert!(
                journal
                    .prompt(&mut dead, "never retry", &Stop::default())
                    .await
                    .is_err()
            );
            let reply = survivor
                .prompt("independent", &Stop::default())
                .await
                .unwrap();
            o.check(
                reply.reason == "end_turn" && reply.text == "reply 🌱 [redacted]",
                "dead profile and wrong version leave independent standard client usable",
            )?;
            o.requests = 2
        }
        "picker-services" => {
            let mut p = profile("service", exe, hash);
            p.files = BTreeSet::from(["allowed.txt".into(), "link".into(), "other.txt".into()]);
            p.form = true;
            fs::write(root.join("allowed.txt"), "hidden\nvisible\n").unwrap();
            fs::write(root.join("other.txt"), "hidden\nunapproved\n").unwrap();
            std::os::unix::fs::symlink("allowed.txt", root.join("link")).unwrap();
            let mut c = connect(&p, root, editor.clone()).await;
            c.create().await.unwrap();
            let r = c
                .prompt("read a selection", &Stop::default())
                .await
                .unwrap();
            o.check(r.reason=="end_turn"&&editor.asked.get()==2,"exact reviewed excerpt, denial, symlink and unlisted file refused, scoped form only")?;
            o.requests = 1;
            o.reads = 2;
        }
        "picker-loss" => {
            let mut p = profile("minimal", exe, hash);
            p.servers.insert(
                id("chosen"),
                client::Server::Http {
                    url: "http://127.0.0.1:1/mcp".into(),
                },
            );
            let mut client = connect(&p, root, editor.clone()).await;
            assert!(matches!(client.create().await, Err(Error::Unsupported)));
            assert!(client.capabilities().mounted_servers.is_empty());
            let p = profile("overflow", exe, hash);
            let mut doomed = connect(&p, root, editor).await;
            let mut history = History::open(&mut doomed, db, None).await.unwrap();
            let key = SessionId::new(history.id()).unwrap();
            assert!(
                history
                    .prompt(&mut doomed, "one upload", &Stop::default())
                    .await
                    .is_err()
            );
            drop(history);
            let ws = Workspace::identity(root).unwrap();
            let state = history::recover(db, &p, ws.clone(), &key, None).unwrap();
            assert_eq!(state.phase, antigem_store::Phase::Review);
            assert!(
                history::recover(
                    db,
                    &p,
                    ws.clone(),
                    &key,
                    Some((0, antigem_store::Resolution::ObservedApplied))
                )
                .is_err()
            );
            let closed = history::recover(
                db,
                &p,
                ws,
                &key,
                Some((
                    state.cursor,
                    antigem_store::Resolution::AbandonWithoutReplay,
                )),
            )
            .unwrap();
            o.check(closed.phase==antigem_store::Phase::Idle&&doomed.uncertain(),"oversize peer exit requires original cursor and no repeat, unavailable MCP not mounted")?;
            o.requests = 1
        }
        "picker-cancel" => {
            let stop = Stop::default();
            let actor = Rc::new(Editor {
                stop: Some(stop.clone()),
                ..Default::default()
            });
            let mut c = connect(&profile("cancel", exe, hash), root, actor.clone()).await;
            c.create().await.unwrap();
            let reply = c.prompt("cancel at permission", &stop).await.unwrap();
            assert_eq!(reply.reason, "cancelled");
            assert!(reply.text.is_empty() && reply.late == 1);
            let reply = c.prompt("new turn", &Stop::default()).await.unwrap();
            o.check(
                actor.asked.get() == 1 && reply.text == "reply 🌱 [redacted]",
                "cancel answered pending permission and isolated late chunk",
            )?;
            o.requests = 2
        }
        "picker-child" => child(db, root, profile("child", exe, hash), o).await?,
        _ => return Err("unknown ACP client case".into()),
    }
    Ok(())
}
async fn child(db: &Database, root: &Path, p: Profile, o: &mut Observed) -> Check {
    use antigem_agents::{Assignment, Choice, Config, Coordinator, Intent, Owner, local::Local};
    let config:Config=serde_json::from_value(json!({"revision":1,"targets":{"peer":{"host":"desktop","backend":{"kind":"peer","protocol":"acp",
        "profile":"child","provider":"fixture","model":"review","account":"local","revision":1,"estimate_micros":null}}},
        "roles":{"review":{"name":"Review","allow_unmediated":true,"tools":["acp_permission"],"select":{"mode":"pinned","target":"peer"},"targets":["peer"]}}})).unwrap();
    let actor = ActorId::new("operator").unwrap();
    let owner = Owner {
        root: RunId::new("tree").unwrap(),
        actor: actor.clone(),
        workspace: Workspace::identity(root).unwrap(),
        host: host(),
        source: None,
        session: None,
    };
    let local = Local::new(
        host(),
        root,
        &root.parent().unwrap().join("vault"),
        Default::default(),
        safe(),
    )
    .unwrap();
    let mut router = client::delegation::Router::new(Rc::new(local), root, safe());
    let mut capped = config.clone();
    capped.limits.limit_micros = Some(10);
    assert!(router.register(&id("peer"), p.clone(), &capped).is_err());
    let support = router.register(&id("peer"), p, &config).unwrap();
    assert!(!support.guarded && !support.lineage);
    let c = Coordinator::open(
        db,
        owner,
        config,
        std::collections::BTreeMap::from([(id("peer"), support)]),
        safe(),
        1000,
    )
    .unwrap();
    let caller = c.operator().unwrap();
    let task = Assignment::task(id("unique"), id("review"), "focused review".into());
    let preview = c
        .preview(
            &caller,
            task,
            Intent::Owner(Choice {
                target: None,
                override_pin: false,
            }),
            1001,
        )
        .unwrap();
    let r = c
        .admit(&caller, &preview, Some(&preview.approval), 1002)
        .unwrap();
    let approve = async {
        let mut rx = c.wakeups();
        let mut choices = vec![];
        let started = Instant::now();
        loop {
            rx.borrow_and_update();
            for req in c.pending() {
                choices.push(req.tool.clone());
                c.decide(
                    &actor,
                    &req.id,
                    &req.child,
                    req.tool != "acp_permission",
                    1003 + started.elapsed().as_millis() as u64,
                )
                .unwrap()
            }
            if c.outstanding().unwrap() == 0 {
                return choices;
            }
            rx.changed().await.unwrap()
        }
    };
    let (completed, choices) = tokio::join!(c.drain(Rc::new(router), 1003), approve);
    completed.unwrap();
    assert_eq!(choices, ["acp_launch", "acp_prompt", "acp_permission"]);
    let report = caller.result(&r.child, 100000).unwrap();
    assert_eq!(report.usage.tools, 1);
    o.check(
        report.findings.summary == "reply 🌱 [redacted]"
            && report.usage.uploads == 1
            && c.totals().unwrap().all.requests == 1,
        "one exact external child with scoped denial and no Rust parent model",
    )?;
    o.requests = 1;
    Ok(())
}
