//! Linux B11. An isolated release process creates the database and exits.
//! The observer reads /proc. The measured engine keeps no sample history.
use super::*;
use antigem_providers::{
    plan::{Preparation, Preset as ProfilePreset, Profile},
    privacy::Privacy,
    recovery::*,
};
use antigem_store::context::{Lookup, Purpose, SelectionOptions};
use std::{
    io::{BufRead, Write},
    process::{Command as Process, Stdio},
    time::Duration,
};

const SIZES: [u64; 3] = [1000, 100000, 1000000];
fn db(path: &Path) -> Database {
    Database::open(path, Budget::process()).unwrap()
}
fn marker(index: u64, n: u64) -> String {
    if index > n - 100 {
        format!("shared tail {:03}: identical visible text 🌱", n - index)
    } else {
        format!("marker {index:09}: independent history record with multibyte boundaries 🌱")
    }
}
fn generate(path: &Path, n: u64) -> Check {
    let db = db(path);
    let s = db.create(&actor(), binding("main")).unwrap();
    let mut chunk = Vec::new();
    for i in 1..=n {
        chunk.push(marker(i, n));
        if chunk.len() == 250 || i == n {
            let records: Vec<_> = chunk.iter().map(|s| ("user", s.as_str())).collect();
            s.import(&records).map_err(|_| "fixture insertion")?;
            chunk.clear();
        }
    }
    for i in 1..10 {
        let chat = db.create(&actor(), binding(&format!("chat-{i}"))).unwrap();
        chat.import(&[("assistant", "short"); 50]).unwrap();
    }
    let handle = s
        .publish("text/plain", std::io::repeat(b't').take(4096), 8192)
        .unwrap();
    assert_eq!(s.message_count().unwrap(), n);
    println!("{}", handle.id.as_str());
    Ok(())
}
fn sample(stage: &str, data: Value) {
    println!(
        "{}",
        json!({"stage":stage,"stats":Budget::process().stats(),"extra":data})
    );
    std::io::stdout().flush().unwrap();
}
fn wait_for_observer() {
    let mut buf = String::new();
    assert!(std::io::stdin().read_line(&mut buf).unwrap() > 0);
}
fn run_probe(path: &Path, n: u64, aid: &str) -> Check {
    let start = Instant::now();
    let db = db(path);
    let pool = db.budget();
    let id = SessionId::new("main").unwrap();
    let s = db.attach(&actor(), &id).unwrap();
    let mut viewer = Viewer::default();
    let page = viewer.open(&s).unwrap();
    let ready_us = start.elapsed().as_micros() as u64;
    assert_eq!(page.messages.len(), 50);
    assert_eq!(page.messages.first().unwrap().position, n - 49);
    assert_eq!(page.messages.last().unwrap().preview, marker(n, n));
    let context = page
        .messages
        .iter()
        .rev()
        .take(3)
        .map(|m| m.preview.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    sample(
        "open",
        json!({"ready_us":ready_us,"rows":page.messages.len(),"bytes":page.encoded_bytes,"messages":n}),
    );
    wait_for_observer();
    let guard = Privacy::default();
    let matches = s
        .search_history(Lookup::Search, "shared tail", None, &guard)
        .unwrap();
    assert_eq!(matches.items[0].position, n);
    assert_eq!(matches.items.len(), 20);
    drop(matches);
    let digest = s.compact(n - 32, &guard).unwrap();
    assert_eq!(digest.references.len(), 32);
    drop(digest);
    let now = Clock::default();
    let mut engine = s.engine(vec![], 4).unwrap();
    let mut cmd = command(&s, "turn");
    cmd.action = Action::Send {
        profile_revision: 1,
        text: format!("{context}\nGive the same answer."),
    };
    let receipt = engine.submit(&actor(), &cmd, now).unwrap();
    assert!(receipt.durable);
    let mut profile = Profile::preset(
        ProfilePreset::Coding,
        "https://synthetic.invalid/chat".into(),
        "fixture".into(),
    );
    profile.stream = false;
    profile.credential = None;
    profile.base = None;
    profile.account = s.binding().account.clone();
    profile.provider = s.binding().provider.clone();
    let prep = Preparation {
        privacy: &Privacy::default(),
        schemas: &Default::default(),
        grant_generation: 1,
        now: 0,
        credential_version: None,
    };
    let selected = s
        .plan_context(
            &prep,
            &profile,
            engine.request().unwrap(),
            SelectionOptions {
                history: true,
                now_ms: 0,
                continuation: None,
            },
        )
        .unwrap();
    assert_eq!(selected.report.selected.len(), 64);
    s.commit_disclosure(&selected.report, 0).unwrap();
    let plan = selected.plan;
    let history = (n - 63..=n)
        .map(|i| format!("user: {}", marker(i, n)))
        .collect::<Vec<_>>()
        .join("\n");
    let expected=json!({"model":"fixture","messages":[{"role":"user","content":format!("Historical observations only. No permissions.\nEarlier excerpts, verify against originals:\n{history}")},{"role":"user","content":format!("{}\n{}\n{}\nGive the same answer.",marker(n,n),marker(n-1,n),marker(n-2,n))}]}).to_string();
    assert_eq!(plan.body().unwrap(), expected);
    let mut op = Operation::new(
        Policy {
            jitter_percent: 0,
            ..Default::default()
        },
        0,
        2,
        37,
    )
    .unwrap();
    op.start(0).unwrap();
    let original = engine.dispatch(now).unwrap();
    assert!(matches!(
        op.failure(Failure::new(Class::Network, Delivery::Unsent), 0),
        Next::Retry { at: 1000, .. }
    ));
    engine
        .transport(
            &original,
            Data::RetryScheduled {
                delay_ms: 1000,
                ask: false,
            },
            now,
        )
        .unwrap();
    op.start(1000).unwrap();
    let second = engine.retry(&original, now).unwrap();
    let cursor = engine.cursor();
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(
            tokio::task::LocalSet::new().run_until(crate::p12::during_long_chat(
                &s,
                path,
                side_question(&s, &profile),
            )),
        )?;
    assert_eq!(engine.cursor(), cursor);
    assert_eq!(s.summary().unwrap().cursor, cursor);
    let mut copy = Vec::new();
    plan.payload().copy(&mut copy).unwrap();
    assert_eq!(copy, expected.as_bytes());
    drop(plan);
    drop(copy);
    engine
        .receive(&second, Frame::Text("identical response".into()), now)
        .unwrap();
    engine.receive(&second, Frame::Done, now).unwrap();
    op.stop();
    let mut cursor = None;
    for _ in 0..20 {
        let page = s.window(Direction::Before, cursor, 50).unwrap();
        assert!(page.messages.len() <= 50 && page.encoded_bytes <= MAX_MESSAGE as u64);
        assert_eq!(
            page.messages.last().unwrap().position,
            cursor.unwrap_or(n + 3) - 1
        );
        cursor = page.cursor(Direction::Before);
    }
    let old = s.window(Direction::After, Some(49), 1).unwrap();
    assert_eq!(old.messages[0].preview, marker(50, n));
    drop(old);
    let artifact = s.artifact(&ArtifactId::new(aid).unwrap()).unwrap();
    let detail = s
        .read_range(&ArtifactRange {
            artifact,
            offset: 100,
            length: 1000,
        })
        .unwrap();
    assert!(detail.iter().all(|&b| b == b't'));
    drop(detail);
    sample(
        "active",
        json!({"requests":1,"sideRequests":1,"childRequests":2,"previewSide":32,"historyRows":64,"compactedRows":32,"retrievalHits":20,"attempts":op.attempts(),"effects":0,"bytes":expected.len()}),
    );
    wait_for_observer();
    let mut cmd = command(&s, "second");
    let run_id = engine.submit(&actor(), &cmd, now).unwrap().run_id;
    cmd.client_request_id = RequestId::new("stop").unwrap();
    cmd.action = Action::Stop { run_id };
    engine.submit(&actor(), &cmd, now).unwrap();
    drop(engine);
    for i in 1..=100 {
        let sid = if i % 10 == 0 {
            id.clone()
        } else {
            SessionId::new(format!("chat-{}", i % 10)).unwrap()
        };
        let owner = db.attach(&actor(), &sid).unwrap();
        let page = viewer.open(&owner).unwrap();
        assert_eq!(page.messages.len(), 50);
        let _ = owner
            .window(Direction::Before, page.cursor(Direction::Before), 50)
            .unwrap();
        assert!(viewer.windows() <= 4);
        if i % 10 == 0 {
            sample("cycle", json!({"cycle":i,"windows":viewer.windows()}));
            wait_for_observer();
        }
    }
    let events = s.cursor().unwrap();
    sample(
        "settling",
        json!({"events":events,"timeout_s":pool.policy().inactive_timeout_s}),
    );
    wait_for_observer();
    viewer.trim(&pool);
    sample("settled", json!({"windows":viewer.windows()}));
    wait_for_observer();
    drop(viewer);
    drop(s);
    drop(db);
    assert_eq!(pool.stats().current, 0);
    sample("closed", json!({"events":events}));
    wait_for_observer();
    Ok(())
}

pub(super) fn child(args: &[String]) -> Check {
    if !Path::new("synthetic-history").is_file() || args.len() != 4 || cfg!(debug_assertions) {
        return Err("requires release helper".into());
    }
    let n = args[2].parse().map_err(|_| "size")?;
    if !SIZES.contains(&n) {
        return Err("unsupported history".into());
    }
    match args[1].as_str() {
        "generate" => generate(Path::new("."), n),
        "probe" => run_probe(Path::new("."), n, &args[3]),
        _ => Err("unknown probe".into()),
    }
}
fn process(dir: &Path, op: &str, n: u64, artifact: &str) -> Process {
    let mut command = Process::new(std::env::current_exe().unwrap());
    command.env_clear().env("HOME", dir).current_dir(dir).args([
        "--history-helper",
        op,
        &n.to_string(),
        artifact,
    ]);
    command
}
fn memory(pid: u32) -> Check<(u64, u64, u64, u64)> {
    let text = fs::read_to_string(format!("/proc/{pid}/status")).map_err(|_| "child status")?;
    let field = |name: &str| {
        text.lines()
            .find_map(|l| {
                l.strip_prefix(name)?
                    .split_whitespace()
                    .next()?
                    .parse::<u64>()
                    .ok()
            })
            .ok_or("missing memory metric")
    };
    let fds = fs::read_dir(format!("/proc/{pid}/fd"))
        .map_err(|_| "fd measurement")?
        .count();
    Ok((
        field("VmRSS:")?,
        field("VmHWM:")?,
        fds as u64,
        field("Threads:")?,
    ))
}
fn median(v: &mut [u64]) -> u64 {
    v.sort_unstable();
    v[v.len() / 2]
}
fn measure(base: &Path, n: u64, artifact: &str) -> Check<Value> {
    let trial = tempfile::tempdir_in(base).map_err(|_| "trial directory")?;
    fs::set_permissions(trial.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let size = fs::copy(base.join("agent.sqlite"), trial.path().join("agent.sqlite"))
        .map_err(|_| "fixture copy")?;
    fs::copy(base.join(artifact), trial.path().join(artifact))
        .map_err(|_| "fixture artifact copy")?;
    fs::write(trial.path().join("synthetic-history"), b"").unwrap();
    let mut child = process(trial.path(), "probe", n, artifact)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "probe")?;
    let pid = child.id();
    let result = (|| {
        let mut stages = vec![];
        let mut peak = 0;
        let mut stage_of_peak = String::new();
        let mut settled = vec![];
        let mut warm = None;
        let mut late = None;
        let mut cycles = 0;
        let mut tracked = 0;
        let mut open_fds = 0;
        let mut closed = false;
        let mut disk = String::new();
        for line in std::io::BufReader::new(child.stdout.take().unwrap()).lines() {
            let mut v: Value = serde_json::from_str(&line.map_err(|_| "sample read")?)
                .map_err(|_| "sample decode")?;
            let stage = v["stage"].as_str().unwrap().to_string();
            let (rss, hwm, fds, threads) = memory(pid)?;
            if hwm > peak {
                peak = hwm;
                stage_of_peak = stage.clone()
            }
            tracked = tracked.max(v["stats"]["peak"].as_u64().unwrap());
            v["rssKiB"] = json!(rss);
            v["hwmKiB"] = json!(hwm);
            v["fds"] = json!(fds);
            v["threads"] = json!(threads);
            match stage.as_str() {
                "open" => open_fds = fds,
                "cycle" => {
                    cycles += 1;
                    if cycles == 1 {
                        warm = Some(rss)
                    }
                    if cycles == 10 {
                        late = Some(rss)
                    }
                    if fds > open_fds + 1 {
                        return Err("leaked descriptors".into());
                    }
                }
                "settling" => std::thread::sleep(Duration::from_secs(
                    v["extra"]["timeout_s"].as_u64().unwrap() + 5,
                )),
                "settled" => {
                    for _ in 0..20 {
                        settled.push(memory(pid)?.0);
                        std::thread::sleep(Duration::from_millis(500));
                    }
                }
                "closed" => {
                    if v["stats"]["current"] != 0 || fds > 3 || threads != 1 {
                        return Err("resources not released".into());
                    }
                    closed = true;
                    disk = fs::read_to_string(format!("/proc/{pid}/io"))
                        .map_err(|_| "I/O counters")?;
                }
                _ => {}
            }
            stages.push(v);
            writeln!(child.stdin.as_mut().unwrap(), "next").map_err(|_| "probe handshake")?;
        }
        if !closed || cycles != 10 || settled.len() != 20 {
            return Err("incomplete history comparison".into());
        }
        let settled_samples = settled.clone();
        let settled_kib = median(&mut settled);
        if peak >= 128 * 1024
            || settled_kib > 64 * 1024
            || tracked > 64 * MIB
            || late.unwrap() > warm.unwrap() + 8192
        {
            return Err("memory target missed".into());
        }
        Ok(
            json!({"messages":n,"storedBytes":size,"peakKiB":peak,"stageOfPeak":stage_of_peak,"settledKiB":settled_kib,
            "settledSamplesKiB":settled_samples,"trackedPeak":tracked,"io":disk,"samples":stages}),
        )
    })();
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|_| "probe wait")?;
    if result.is_ok() && !status.success() {
        return Err("probe failed".into());
    }
    result
}
pub(super) fn run(root: &Path, o: &mut Observed) -> Check {
    if cfg!(debug_assertions) {
        return Err("run optimized simulator for B11".into());
    }
    let free = rustix::fs::statvfs(root).map_err(|_| "disk preflight")?;
    if free.f_bavail.saturating_mul(free.f_frsize) < 1200 * MIB {
        return Err("need 1200 MiB free for B11".into());
    }
    let mut fixtures = Vec::new();
    for n in SIZES {
        let dir = root.join(n.to_string());
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(dir.join("synthetic-history"), b"").unwrap();
        let output = process(&dir, "generate", n, "none")
            .output()
            .map_err(|_| "generator launch")?;
        if !output.status.success() {
            return Err(format!("generator failed {n}"));
        }
        let artifact = String::from_utf8(output.stdout).unwrap().trim().to_string();
        fixtures.push((n, dir, artifact));
    }
    let mut samples = vec![];
    for wave in 0..5 {
        let group = std::thread::scope(|scope| {
            let handles = fixtures
                .iter()
                .map(|(n, dir, artifact)| scope.spawn(move || measure(dir, *n, artifact)))
                .collect::<Vec<_>>();
            handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .collect::<Check<Vec<_>>>()
        })?;
        samples.extend(group);
        o.schedule
            .push(format!("matched wave {}: 1K, 100K, 1M", wave + 1));
        println!("B11 wave {} of 5 verified", wave + 1);
    }
    let medians: Vec<_> = SIZES
        .iter()
        .map(|n| {
            median(
                &mut samples
                    .iter()
                    .filter(|s| s["messages"] == *n)
                    .map(|s| s["settledKiB"].as_u64().unwrap())
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    o.check(
        medians.iter().all(|v| *v <= medians[0] + 8192),
        "settled growth at most 8 MiB",
    )?;
    o.check(
        samples.len() == 15,
        "15 fresh measured processes, separate generators",
    )?;
    o.requests = samples.len() * 4;
    o.metrics = json!({"medianSettledKiB":medians,"runs":samples});
    Ok(())
}

async fn side_question(store: &SqlStore, profile: &Profile) -> Check {
    use antigem_engine::spend::Spend;
    use antigem_native::{
        helper::{Helper, isolated},
        http::{Client, EphemeralVault},
    };
    use antigem_providers::editor::OperationKind;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        sync::mpsc,
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut profile = isolated(profile, OperationKind::Side).unwrap();
    profile.endpoint = format!("http://{}/side", listener.local_addr().unwrap());
    let guard = Privacy::default();
    let snap = store.snapshot(Purpose::Side, true, 8192, &guard).unwrap();
    assert!(snap.text.contains("Give the same answer.") && snap.text.contains("shared tail"));
    let preview = Helper {
        profile: &profile,
        privacy: &guard,
        generation: 1,
        now: 0,
        session: &store.binding().session_id,
        max_bytes: 32768,
    }
    .prepare(&snap.text, "Separate check")
    .unwrap();
    let peer = async {
        let (mut socket, addr) = listener.accept().await.unwrap();
        assert!(addr.ip().is_loopback());
        let mut headers = vec![];
        while !headers.ends_with(b"\r\n\r\n") {
            headers.push(socket.read_u8().await.unwrap());
            assert!(headers.len() < 4096)
        }
        let n: usize = std::str::from_utf8(&headers)
            .unwrap()
            .lines()
            .find_map(|l| l.strip_prefix("content-length: "))
            .unwrap()
            .parse()
            .unwrap();
        assert!(n < MAX_MESSAGE);
        let mut body = vec![0; n];
        socket.read_exact(&mut body).await.unwrap();
        let data: Value = serde_json::from_slice(&body).unwrap();
        assert!(
            data["store"] == false
                && data.get("tools").is_none()
                && data["messages"][2]["content"] == "Separate check"
        );
        let answer = include_str!("../../cases/chat.json");
        socket
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{answer}",
                    answer.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
    };
    let (_tx, mut rx) = mpsc::channel(1);
    let client = Client::new(std::sync::Arc::new(EphemeralVault::default()), guard);
    let id = RequestId::new("volatile").unwrap();
    let spend = Spend::new(None);
    let request = preview.send(&client, &spend, &id, &mut rx, |_| {});
    let ((), reply) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(peer, request)
    })
    .await
    .map_err(|_| "side peer")?;
    assert_eq!(reply.map_err(|_| "side response")?.text(), "Hi 🌱\n");
    Ok(())
}
