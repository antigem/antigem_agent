use super::*;
use antigem_engine::SessionStore;
use base64::{Engine, engine::general_purpose::STANDARD};

async fn drive(lab: &Lab, approve: impl Fn(&Approval) -> bool) -> Check<usize> {
    let (result, approvals) =
        tokio::join!(lab.c.drain(lab.local.clone(), 1003), lab.approvals(approve));
    result.map_err(|e| format!("child driver {e}"))?;
    approvals
}
async fn finish<T>(
    lab: &Lab,
    client: impl std::future::Future<Output = Check<T>>,
    peer: impl std::future::Future<Output = Check>,
) -> Check<T> {
    let report = async {
        let answer = client.await?;
        for child in lab.c.statuses().unwrap() {
            if child.state != State::Finished || child.error.is_some() {
                return Err(format!("child {:?} {:?}", child.state, child.error));
            }
        }
        Ok(answer)
    };
    let (answer, ()) = tokio::try_join!(report, peer)?;
    Ok(answer)
}
pub(super) async fn image(root: &Path, o: &mut Observed) -> Check {
    use antigem_media::request::Format;
    let (peer, url) = listener().await;
    let mut cfg = config(&url);
    let p = crate::p07::profile(Format::Images, url);
    cfg.targets.get_mut(&id("beta")).unwrap().backend = Backend::Image {
        profile: Box::new(p),
        model: "art".into(),
    };
    let r = cfg.roles.get_mut(&id("review")).unwrap();
    r.images = true;
    r.retries = 1;
    let lab = Lab::open(root, cfg, Policy::default());
    let key = lab.spawn(&lab.choose(job("review", "art"), None));
    let serve = async {
        let (mut socket, body) = receive(&peer).await?;
        let request: Value = serde_json::from_slice(&body).map_err(|_| "image body")?;
        if request["model"] != "art"
            || !request["prompt"]
                .as_str()
                .is_some_and(|s| s.ends_with("Task art"))
        {
            return Err("wrong image target".into());
        }
        let bytes = crate::p07::image(64, 32, 255);
        respond(
            &mut socket,
            200,
            json!({"data":[{"b64_json":STANDARD.encode(bytes)}]}),
        )
        .await
    };
    let approvals = finish(
        &lab,
        drive(&lab, |p| {
            p.tool == "image_request" && !p.preview.contains("iVBOR")
        }),
        serve,
    )
    .await?;
    let report = lab.operator.result(&key, 2000).unwrap();
    let image = report.findings.artifacts.first().ok_or("no image")?;
    let child = lab.c.database().attach(&actor(), &key).unwrap();
    let info =
        antigem_media::pixels::inspect(&child, &child.artifact(image).unwrap(), false).unwrap();
    o.check(
        info.width == 64
            && info.height == 32
            && approvals == 1
            && lab.parent.artifact(image).is_err(),
        "direct image route, child-bound normalized output",
    )?;
    o.check(
        lab.c.totals().unwrap().categories[&Category::Image].estimated == 20
            && report.usage.attempts == 1,
        "one approved image transfer and estimated charge",
    )?;
    let mut edit = job("review", "edited");
    let input = antigem_media::pixels::ingest(
        &lab.parent,
        crate::p07::image(64, 32, 255).as_slice(),
        Default::default(),
        false,
    )
    .unwrap();
    let mask = antigem_media::pixels::ingest(
        &lab.parent,
        crate::p07::image(64, 32, 0).as_slice(),
        Default::default(),
        true,
    )
    .unwrap();
    edit.context.image = Some(input.artifact.id.clone());
    edit.context.mask = Some(mask.artifact.id.clone());
    let edit_id = lab.spawn(&lab.choose(edit, None));
    let serve = async {
        let (mut socket, body) = receive(&peer).await?;
        let request = String::from_utf8_lossy(&body);
        if !request.contains("name=\"image\"")
            || !request.contains("name=\"mask\"")
            || request.contains("SYNTHETIC_MEDIA_METADATA")
            || !request.contains("Task edited")
        {
            return Err("edited image input".into());
        }
        respond(
            &mut socket,
            200,
            json!({"data":[{"b64_json":STANDARD.encode(crate::p07::image(32,16,255))}]}),
        )
        .await
    };
    let approved = finish(
        &lab,
        drive(&lab, |p| {
            p.tool == "image_request" && p.preview.contains("mask") && !p.preview.contains("iVBOR")
        }),
        serve,
    )
    .await?;
    let edit = lab.operator.result(&edit_id, 3000).unwrap();
    o.check(
        approved == 1
            && edit.findings.artifacts.len() == 1
            && lab.parent.artifact(&input.artifact.id).is_ok()
            && lab.parent.artifact(&edit.findings.artifacts[0]).is_err()
            && lab.c.totals().unwrap().categories[&Category::Image].estimated == 40,
        "edited normalized inputs, explicit mask and separate output handle",
    )?;
    o.requests = 2;
    o.metrics = json!({"generated":1,"edited":1,"estimatedMicros":40,"peak":lab.c.database().budget().stats().peak});
    Ok(())
}
pub(super) async fn direct(root: &Path, o: &mut Observed) -> Check {
    let (peer, endpoint) = listener().await;
    let mut cfg = config(&endpoint);
    cfg.limits.limit_micros = Some(300);
    for role in cfg.roles.values_mut() {
        role.tools.insert("read_file".into());
        role.max_requests = 2;
        role.history = true;
    }
    let policy:Policy=serde_json::from_value(json!({"rules":[{"id":"refuse","when":{"origin":"child","role":"review","tool":"read_file"},"decision":"deny"}]})).unwrap();
    let lab = Lab::open(root, cfg, policy);
    fs::write(
        root.join("workspace").join("allowed.txt"),
        "visible-after-explicit-read",
    )
    .unwrap();
    let initial = lab.parent.cursor().unwrap();
    let pid = std::process::id();
    let path = format!("/proc/{pid}/task/{pid}/children");
    let before = fs::read_to_string(&path).unwrap();
    let mut selected = job("explore", "chosen");
    selected.context.messages.push(2);
    let a = lab.spawn(&lab.choose(selected, Some("gamma")));
    let b = lab.spawn(&lab.choose(job("review", "pinned"), None));
    let next = lab.choose(job("explore", "next"), None);
    o.check(
        next.resolution.selected.unwrap().destination.model == "alpha",
        "one-time picker did not change saved role",
    )?;
    let serve = async {
        let mut count = BTreeMap::new();
        for _ in 0..4 {
            let (mut socket, raw) = receive(&peer).await?;
            let req: Value = serde_json::from_slice(&raw).map_err(|_| "chat body")?;
            let model = req["model"].as_str().ok_or("model")?;
            let text = req.to_string();
            let selected = model == "gamma";
            if !matches!(model, "beta" | "gamma")
                || selected != text.contains("selected history line")
                || !text.contains(if selected {
                    "Role explore only."
                } else {
                    "Role review only."
                })
                || req["tools"]
                    .as_array()
                    .is_none_or(|a| a.len() != 1 || a[0]["function"]["name"] != "read_file")
            {
                return Err("role, projection or snapshot".into());
            }
            let n = count.entry(model.to_owned()).or_insert(0);
            *n += 1;
            let reply = if *n == 1 {
                call("read_file", "read", json!({"path":"allowed.txt"}))
            } else {
                let last = req["messages"].as_array().unwrap().last().unwrap();
                if last["role"] != "tool"
                    || last["tool_call_id"] != "read"
                    || selected != last.to_string().contains("visible-after-explicit-read")
                    || !selected && !last.to_string().contains("blocked")
                {
                    return Err("direct mediated read".into());
                }
                answer("Done")
            };
            respond(&mut socket, 200, reply).await?;
        }
        if count.values().any(|n| *n != 2) {
            return Err("duplicate model request".into());
        }
        Ok(())
    };
    let approvals = finish(
        &lab,
        drive(&lab, |p| {
            p.tool == "provider_request" && !p.preview.contains("parent-only-material")
        }),
        serve,
    )
    .await?;
    for id in [&a, &b] {
        let report = lab.operator.result(id, 2000).unwrap();
        o.check(
            report.usage.attempts == 2
                && report.findings.summary == "Done"
                && report.usage.tools == 1,
            "successful child report with two attempts",
        )?;
    }
    o.check(
        initial == lab.parent.cursor().unwrap()
            && approvals == 4
            && fs::read_to_string(path).unwrap() == before,
        "no parent event, external process or private context",
    )?;
    o.requests = 4;
    o.reads = 1;
    o.metrics =
        json!({"providerRequests":4,"parentRequests":0,"acp":0,"mcp":0,"services":0,"denied":1});
    Ok(())
}

pub(super) async fn pressure(root: &Path, o: &mut Observed) -> Check {
    let (peer, url) = listener().await;
    let mut cfg = config(&url);
    cfg.limits.descendants = 100;
    cfg.limits.fanout = 100;
    cfg.limits.max_attempts = 100;
    cfg.limits.limit_micros = Some(4000);
    let pool = Budget::process();
    let previous = pool.policy();
    let mut options = previous;
    options.children.wait_queue = 100;
    options.provider.concurrent_attempts = 3;
    pool.reload(options).unwrap();
    let lab = Lab::open(root, cfg, Policy::default());
    let mut children = vec![];
    for i in 0..100 {
        children.push(lab.spawn(&lab.choose(job("explore", &format!("task-{i}")), None)))
    }
    let start = Instant::now();
    let queued = lab
        .c
        .statuses()
        .unwrap()
        .iter()
        .filter(|d| d.state == State::Queued)
        .count();
    o.check(
        queued == 100 && pool.stats().active_children == 0,
        "100 queued assignments with no active worker",
    )?;
    let mut seen = BTreeSet::new();
    let mut total_bytes = 0;
    let serve = async {
        for _ in 0..100 {
            let (mut socket, body) = receive(&peer).await?;
            total_bytes += body.len();
            let request: Value = serde_json::from_slice(&body).map_err(|_| "child body")?;
            let task = request["messages"].as_array().unwrap().last().unwrap()["content"]
                .as_str()
                .unwrap();
            if !seen.insert(task.to_owned())
                || !task.starts_with("Task task-")
                || pool.stats().active_children > 2
            {
                return Err("duplicate or unbounded task".into());
            }
            respond(&mut socket, 200, answer("one result")).await?;
        }
        Ok(())
    };
    let count = finish(&lab, drive(&lab, |p| p.tool == "provider_request"), serve).await?;
    let elapsed = start.elapsed().as_micros();
    let stats = pool.stats();
    let peak = fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|line| {
            line.strip_prefix("VmHWM:")?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()
        })
        .unwrap();
    o.check(
        stats.peak_children == 2
            && stats.active_children == 0
            && seen.len() == 100
            && count == 100
            && stats.peak <= 64 << 20
            && peak <= 128 * 1024,
        "real API jobs stay inside process and concurrency budgets",
    )?;
    let results = lab
        .operator
        .wait(&children, WaitFor::All, 1000, 55000)
        .await
        .unwrap();
    o.check(
        results.len() == 100 && lab.c.totals().unwrap().all.reserved == 0,
        "one child report per queued task and zero outstanding balance",
    )?;
    o.requests = count;
    o.metrics = json!({"requests":count,"payloadBytes":total_bytes,"elapsedUs":elapsed as u64,"peakChildren":stats.peak_children,"tracked":stats.peak,"peakKiB":peak,"queued":queued});
    pool.reload(previous).unwrap();
    Ok(())
}

async fn side(lab: &Lab) -> Check {
    use antigem_engine::spend::Spend;
    use antigem_native::helper::{Helper, isolated};
    use antigem_providers::editor::OperationKind;
    let (server, url) = listener().await;
    let Backend::Api { profile } = &lab.c.config().targets[&id("gamma")].backend else {
        unreachable!()
    };
    let mut p = isolated(profile, OperationKind::Side).unwrap();
    p.endpoint = url;
    let guard = Privacy::default();
    let preview = Helper {
        privacy: &guard,
        profile: &p,
        generation: 1,
        now: 0,
        session: &lab.parent.binding().session_id,
        max_bytes: 32768,
    }
    .prepare("Selected side snapshot", "A separate question")
    .unwrap();
    let (_tx, mut rx) = tokio::sync::mpsc::channel(1);
    let client = Client::new(Arc::new(EphemeralVault::default()), guard);
    let send = async {
        let result = preview
            .send(&client, &Spend::new(None), &id("side"), &mut rx, |_| {})
            .await
            .map_err(|e| e.to_string())?;
        if result.text() != "Separate answer" {
            return Err("side response".to_owned());
        }
        Ok(())
    };
    let peer = async {
        let (mut s, bytes) = receive(&server).await?;
        let req: Value = serde_json::from_slice(&bytes).unwrap();
        assert!(req.get("tools").is_none() && !req.to_string().contains("Task "));
        respond(&mut s, 200, answer("Separate answer")).await
    };
    tokio::try_join!(send, peer)?;
    Ok(())
}
pub(super) async fn collision(root: &Path, o: &mut Observed) -> Check {
    let (peer, url) = listener().await;
    let mut cfg = config(&url);
    cfg.limits.limit_micros = Some(500);
    for r in cfg.roles.values_mut() {
        r.isolation = Isolation::Serialized;
        r.max_requests = 3;
        r.tools = BTreeSet::from(["read_file".into(), "apply_patch".into()]);
    }
    let pool = Budget::process();
    let old = pool.policy();
    let mut limits = old;
    limits.provider.concurrent_attempts = 4;
    pool.reload(limits).unwrap();
    let lab = Lab::open(root, cfg, Policy::default());
    let path = root.join("workspace/sample.txt");
    fs::write(&path, "old\n").unwrap();
    let cursor = lab.parent.cursor().unwrap();
    for name in ["explore", "review"] {
        lab.spawn(&lab.choose(job(name, name), None));
    }
    let denied = lab.spawn(&lab.choose(job("explore", "rate"), Some("gamma")));
    let mut results = vec![];
    let peer_task = async {
        for _ in 0..7 {
            let (mut s, body) = receive(&peer).await?;
            let req: Value = serde_json::from_slice(&body).unwrap();
            let model = req["model"].as_str().unwrap();
            if model == "gamma" {
                respond(&mut s, 429, json!({"error":{"type":"rate_limit_error"}})).await?;
                continue;
            }
            let rows = req["messages"].as_array().ok_or("messages")?;
            let last = rows.last().ok_or("empty")?;
            let reply = if last["role"] == "user" {
                call("read_file", "read", json!({"path":"sample.txt"}))
            } else if last["tool_call_id"] == "read" {
                let raw: Value = serde_json::from_str(last["content"].as_str().unwrap()).unwrap();
                if raw["text"] != "old\n" {
                    return Err("did not read same revision".into());
                }
                call(
                    "apply_patch",
                    "edit",
                    json!({"path":"sample.txt","revision":raw["revision"],"old":"old","new":model}),
                )
            } else {
                if last["tool_call_id"] != "edit" {
                    return Err("unexpected effect".into());
                }
                results.push(last.to_string().contains("applied"));
                answer("Reviewed changes")
            };
            respond(&mut s, 200, reply).await?;
        }
        Ok(())
    };
    let control = async {
        let mut rx = lab.c.wakeups();
        let mut edits = 0;
        loop {
            rx.borrow_and_update();
            let statuses = lab.c.statuses().unwrap();
            if statuses.iter().all(|s| s.state.terminal()) {
                break;
            }
            for p in lab.c.pending() {
                if p.tool == "apply_patch" {
                    if !statuses.iter().any(|s| s.usage.attempts == 3) {
                        continue;
                    }
                    edits += 1
                }
                lab.c.decide(&actor(), &p.id, &p.child, true, 1005).unwrap();
            }
            rx.changed().await.unwrap()
        }
        Ok::<_, String>(edits)
    };
    let jobs = async {
        lab.c
            .drain(lab.local.clone(), 1003)
            .await
            .map_err(|e| e.to_string())
    };
    let ((), (), edits, ()) = tokio::try_join!(peer_task, jobs, control, side(&lab))?;
    let contents = fs::read_to_string(&path).unwrap();
    o.check(
        edits == 1
            && matches!(contents.as_str(), "alpha\n" | "beta\n")
            && results.len() == 2
            && results.iter().filter(|v| **v).count() == 1,
        "one path lease, one confirmed patch, other child sees blocked",
    )?;
    o.check(
        cursor == lab.parent.cursor().unwrap() && lab.parent.message_count().unwrap() == 2,
        "side request and child transcripts isolated",
    )?;
    let limited = lab.operator.status(&denied, 2000).unwrap();
    o.check(
        limited.state == State::Review && limited.usage.attempts == 1,
        "rate limit without proof of non-acceptance has no automatic replay",
    )?;
    lab.c
        .reconcile(
            &actor(),
            &denied,
            Some(Charge::Reported(0)),
            Findings::default(),
            2001,
        )
        .unwrap();
    o.requests = 8;
    o.writes = 1;
    o.reads = 2;
    o.metrics = json!({"overlapping":2,"edits":edits,"rateLimited":1,"side":1,"peakChildren":pool.stats().peak_children,"tracked":pool.stats().peak});
    pool.reload(old).unwrap();
    Ok(())
}
