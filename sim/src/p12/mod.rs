use super::*;
use antigem_agents::{local::Local, *};
use antigem_contract::{AccountId, ActorId, Binding, Error, HostId, RunId, SessionId, ThreadId};
use antigem_engine::budget::Budget;
use antigem_native::{
    http::{Client, EphemeralVault},
    policy::Policy,
    workspace::Workspace,
};
use antigem_providers::{
    editor::Price,
    plan::{Preset, Profile},
    privacy::Privacy,
};
use antigem_store::{Database, SqlStore};
use std::{
    collections::BTreeMap, os::unix::fs::PermissionsExt, path::Path, rc::Rc, sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::LocalSet,
};
mod peers;
mod schedule;
fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn actor() -> ActorId {
    ActorId::new("operator").unwrap()
}
fn host() -> HostId {
    HostId::new("fixture").unwrap()
}
fn config(url: &str) -> Config {
    let mut cfg = Config {
        revision: 1,
        limits: Limits {
            limit_micros: Some(100),
            ..Default::default()
        },
        targets: BTreeMap::new(),
        roles: BTreeMap::new(),
    };
    for (key, cost) in [("alpha", 40), ("beta", 30), ("gamma", 10)] {
        let mut p = Profile::preset(Preset::Coding, url.into(), key.into());
        p.credential = None;
        p.account = AccountId::new(if key == "gamma" { "second" } else { "first" }).unwrap();
        p.stream = false;
        p.context_tokens = 10000;
        p.output_reserve = 512;
        p.route.price = Some(Price {
            currency: "USD".into(),
            version: 1,
            input: cost * 100,
            output: 0,
            cached: None,
            cache_write: None,
        });
        cfg.targets.insert(
            id(key),
            Target {
                backend: Backend::Api {
                    profile: Box::new(p),
                },
                host: host(),
                disabled: false,
                isolated_workspace: None,
                bucket: Some(id("chat")),
                max_active: None,
                max_micros: None,
                latency_rank: 1,
            },
        );
    }
    for (role, select) in [
        ("review", Selection::Pinned { target: id("beta") }),
        (
            "explore",
            Selection::Pool {
                prefer: Prefer::Order,
                allow_suggestion: false,
            },
        ),
    ] {
        cfg.roles.insert(
            id(role),
            Role {
                revision: 1,
                name: role.into(),
                purpose: "synthetic inspection".into(),
                select,
                targets: vec![id("alpha"), id("beta"), id("gamma")],
                max_requests: 1,
                retries: 0,
                instructions: Some(format!("Role {role} only.")),
                invocation: Invocation::Ask,
                ..Default::default()
            },
        );
    }
    cfg
}
fn job(role: &str, key: &str) -> Assignment {
    Assignment::task(id(key), id(role), format!("Task {key}"))
}
struct Lab {
    c: Coordinator,
    operator: Caller,
    local: Rc<Local>,
    parent: SqlStore,
}
impl Lab {
    fn open(root: &Path, config: Config, policy: Policy) -> Self {
        let path = root.join("workspace");
        let private = root.join("vault");
        fs::set_permissions(&private, fs::Permissions::from_mode(0o700)).unwrap();
        let privacy = Privacy::default();
        let db = Database::open(&private, Budget::process()).unwrap();
        let mut local = Local::new(host(), &path, &private, policy, privacy.clone()).unwrap();
        for (key, t) in &config.targets {
            if t.host == host() && !t.disabled {
                local
                    .bind(
                        key,
                        t,
                        None,
                        Rc::new(Client::new(
                            Arc::new(EphemeralVault::default()),
                            privacy.clone(),
                        )),
                        None,
                    )
                    .unwrap();
            }
        }
        let support = local.support(&config).unwrap();
        let ws = Workspace::identity(&path).unwrap();
        let source = &config.targets[&id("alpha")];
        let Backend::Api { profile } = &source.backend else {
            unreachable!()
        };
        let d = Destination::api(profile, host(), &Support::local(ws.clone())).unwrap();
        let b = Binding {
            thread_id: ThreadId::new("thread").unwrap(),
            session_id: SessionId::new("parent").unwrap(),
            host: host(),
            workspace: ws.clone(),
            account: d.account.clone(),
            profile: d.profile.clone(),
            provider: d.provider.clone(),
            owner_generation: 1,
        };
        let parent = db.create(&actor(), b.clone()).unwrap();
        parent
            .import(&[
                ("user", "parent-only-material"),
                ("assistant", "selected history line"),
            ])
            .unwrap();
        let owner = Owner {
            root: RunId::new("root").unwrap(),
            actor: actor(),
            host: host(),
            workspace: ws,
            session: Some(b),
            source: Some((id("alpha"), d)),
        };
        let c = Coordinator::open(&db, owner, config, support, privacy, 1000).unwrap();
        let operator = c.operator().unwrap();
        Self {
            c,
            operator,
            local: Rc::new(local),
            parent,
        }
    }
    fn choose(&self, a: Assignment, target: Option<&str>) -> Preview {
        self.c
            .preview(
                &self.operator,
                a,
                Intent::Owner(Choice {
                    target: target.map(id),
                    override_pin: false,
                }),
                1001,
            )
            .unwrap()
    }
    fn spawn(&self, p: &Preview) -> SessionId {
        self.c
            .admit(&self.operator, p, Some(&p.approval), 1002)
            .unwrap()
            .child
    }
    async fn approvals(&self, approve: impl Fn(&Approval) -> bool) -> Check<usize> {
        let mut count = 0;
        let started = Instant::now();
        let mut rx = self.c.wakeups();
        loop {
            rx.borrow_and_update();
            for p in self.c.pending() {
                let allow = approve(&p);
                self.c
                    .decide(
                        &actor(),
                        &p.id,
                        &p.child,
                        allow,
                        1003 + started.elapsed().as_millis() as u64,
                    )
                    .map_err(|e| e.to_string())?;
                count += 1
            }
            if self.c.outstanding().unwrap() == 0 {
                return Ok(count);
            }
            rx.changed().await.map_err(|_| "closed scheduler")?;
        }
    }
}
async fn listener() -> (TcpListener, String) {
    let peer = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/chat", peer.local_addr().unwrap());
    (peer, endpoint)
}
async fn receive(listener: &TcpListener) -> Check<(TcpStream, Vec<u8>)> {
    let (mut socket, addr) = listener.accept().await.map_err(|_| "accept")?;
    if !addr.ip().is_loopback() {
        return Err("nonlocal peer".into());
    }
    let mut bytes = vec![];
    while !bytes.ends_with(b"\r\n\r\n") {
        bytes.push(socket.read_u8().await.map_err(|_| "header")?);
        if bytes.len() > 8192 {
            return Err("header bound".into());
        }
    }
    let head = String::from_utf8(bytes)
        .map_err(|_| "non-text header")?
        .to_ascii_lowercase();
    if head.contains("authorization:") {
        return Err("unexpected credentials".into());
    }
    let n: usize = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length: "))
        .ok_or("no length")?
        .parse()
        .map_err(|_| "length")?;
    if n > 1 << 20 {
        return Err("bound".into());
    }
    let mut data = vec![0; n];
    socket.read_exact(&mut data).await.map_err(|_| "body")?;
    if String::from_utf8_lossy(&data).contains("parent-only-material") {
        return Err("unselected context".into());
    }
    Ok((socket, data))
}
async fn respond(socket: &mut TcpStream, status: u16, v: Value) -> Check {
    let reply = v.to_string();
    let limit = if status == 429 {
        "Retry-After: 12\r\n"
    } else {
        ""
    };
    let msg = format!(
        "HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\n{limit}Connection: close\r\nContent-Length: {}\r\n\r\n{reply}",
        reply.len()
    );
    socket
        .write_all(msg.as_bytes())
        .await
        .map_err(|_| "send".into())
}
fn answer(text: &str) -> Value {
    json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":text}}],"usage":{"prompt_tokens":15,"completion_tokens":4}})
}
fn call(tool: &str, id: &str, arguments: Value) -> Value {
    json!({"choices":[{"finish_reason":"tool_calls","message":{"role":"assistant","tool_calls":[{"id":id,"type":"function","function":{
        "name":tool,"arguments":arguments.to_string()}}]}}],"usage":{"prompt_tokens":15,"completion_tokens":4}})
}
pub(super) fn run(case: &Case, seed: u64, root: &Path, o: &mut Observed) -> Check {
    let start = Budget::process().stats().current;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let scope = LocalSet::new();
    scope.block_on(&runtime, async {
        tokio::time::timeout(Duration::from_secs(60), async {
            match case.id.as_str() {
                "child-image" => peers::image(root, o).await,
                "delegation-paths" => peers::direct(root, o).await,
                "child-budget-race" => schedule::race(root, o, seed).await,
                "child-cooldown" => schedule::cooldown(root, o),
                "child-branch" => schedule::branch(root, o).await,
                "child-collision" => peers::collision(root, o).await,
                "children-share" => schedule::pressure(root, o).await,
                "child-pressure" => peers::pressure(root, o).await,
                _ => Err("unknown child case".into()),
            }
        })
        .await
        .map_err(|_| "child deadline")?
    })?;
    drop(scope);
    drop(runtime);
    let stats = Budget::process().stats();
    o.check(
        stats.current == start && stats.provider_attempts == 0 && stats.active_children == 0,
        "all child reservations and worker lanes released",
    )
}

/// Exercise two live in-process child engines with the same connection and
/// process budget as the current B11 chat. Keep the approvals open through
/// the volatile request, then release both into the shared transport limit.
pub(crate) async fn during_long_chat(
    store: &SqlStore,
    private: &Path,
    side: impl std::future::Future<Output = Check>,
) -> Check {
    let dir = tempfile::tempdir().map_err(|_| "temporary project")?;
    let (peer, url) = listener().await;
    let cfg = config(&url);
    let guard = Privacy::default();
    let mut local = Local::new(
        host(),
        dir.path(),
        private,
        Policy::default(),
        guard.clone(),
    )
    .unwrap();
    for (key, t) in &cfg.targets {
        local
            .bind(
                key,
                t,
                None,
                Rc::new(Client::new(
                    Arc::new(EphemeralVault::default()),
                    guard.clone(),
                )),
                None,
            )
            .unwrap();
    }
    let owner = Owner {
        root: RunId::new("history-children").unwrap(),
        actor: store.actor().clone(),
        host: host(),
        workspace: Workspace::identity(dir.path()).unwrap(),
        session: None,
        source: None,
    };
    let c = Coordinator::open(
        store.db(),
        owner,
        cfg.clone(),
        local.support(&cfg).unwrap(),
        guard,
        1000,
    )
    .unwrap();
    let lab = Lab {
        operator: c.operator().unwrap(),
        c,
        local: Rc::new(local),
        parent: store.clone(),
    };
    lab.spawn(&lab.choose(job("review", "one"), None));
    lab.spawn(&lab.choose(job("explore", "two"), None));
    let control = async {
        let mut rx = lab.c.wakeups();
        loop {
            rx.borrow_and_update();
            if lab.c.pending().len() == 2 {
                break;
            }
            if lab.c.statuses().unwrap().iter().any(|n| n.state.terminal()) {
                return Err("child stopped before approval".to_owned());
            }
            rx.changed().await.map_err(|_| "event channel")?;
        }
        assert_eq!(store.db().budget().stats().active_children, 2);
        let data = crate::p07::image(128, 128, 255);
        let image =
            antigem_media::pixels::ingest(store, data.as_slice(), Default::default(), false)
                .map_err(|_| "image intake")?;
        let preview = antigem_media::pixels::thumbnail(store, &image.artifact, 32)
            .map_err(|_| "thumbnail")?;
        if preview.width != 32 || preview.height != 32 {
            return Err("preview mismatch".to_owned());
        }
        side.await?;
        store
            .release(&preview.artifact.id)
            .map_err(|_| "drop preview")?;
        store
            .release(&image.artifact.id)
            .map_err(|_| "drop image")?;
        assert_eq!(lab.approvals(|p| p.tool == "provider_request").await?, 2);
        Ok(())
    };
    let serve = async {
        for _ in 0..2 {
            let (mut socket, bytes) = receive(&peer).await?;
            let text = String::from_utf8(bytes).unwrap();
            if text.contains("shared tail") || text.contains("Separate check") {
                return Err("child disclosure".to_owned());
            }
            respond(&mut socket, 200, answer("Acknowledged")).await?;
        }
        Ok(())
    };
    let jobs = async {
        lab.c
            .drain(lab.local.clone(), 1003)
            .await
            .map_err(|e| e.to_string())
    };
    tokio::time::timeout(Duration::from_secs(15), async {
        tokio::try_join!(jobs, control, serve)
    })
    .await
    .map_err(|_| "child timeout")??;
    if lab
        .c
        .statuses()
        .unwrap()
        .iter()
        .any(|n| n.error.is_some() || n.state != State::Finished || n.usage.uploads != 1)
    {
        return Err("child outcome".into());
    }
    Ok(())
}
