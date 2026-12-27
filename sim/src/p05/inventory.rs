use super::*;
use antigem_providers::catalog::*;
use antigem_store::Database;
use sha2::{Digest, Sha256};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
pub(super) fn run(c: &Case, root: &Path, o: &mut Observed) -> Check {
    let ledger = include_str!("../../../research/providers.md")
        .split("## Per-ID starting queue")
        .nth(1)
        .unwrap();
    let expected = ledger
        .lines()
        .filter(|l| l.starts_with("| `"))
        .map(|line| line.split('`').nth(1).unwrap())
        .collect::<Vec<_>>();
    let started = Instant::now();
    let mut counts = BTreeMap::<&str, usize>::new();
    let mut seen = BTreeSet::new();
    let mut feeds = [0; 3];
    for (i, item) in rows().enumerate() {
        let entry = item.map_err(|_| format!("invalid inventory row {i}"))?;
        if !seen.insert(entry.id) || expected.get(i) != Some(&entry.id) || entry.live_verified {
            return Err(format!("duplicate, missing or live claim row {i}"));
        }
        feeds[match entry.feed {
            "both" => 0,
            "v1" => 1,
            _ => 2,
        }] += 1;
        if entry.opt_in && entry.auth != "subscription" {
            return Err("opt-in route lost".into());
        }
        match entry.disposition {
            "partial" => {
                let d = entry.preferred.ok_or("missing route")?;
                if !d.caps().tools || entry.chat.unwrap_or(0) == 0 {
                    return Err("incompatible chat".into());
                }
                let mut p = profile(serde_json::to_value(d).unwrap().as_str().unwrap(), false);
                p.provider = ProviderId::new(entry.id).unwrap();
                p.model = "unlisted-manual-v1".into();
                let route = prepare(&p).map_err(|e| format!("{} {e}", entry.id))?;
                if route.manifest().provider != p.provider || route.manifest().model != p.model {
                    return Err("lost manual pin".into());
                }
            }
            "pending" | "blocked" => {}
            _ => return Err("unmapped row".into()),
        }
        *counts.entry(entry.disposition).or_default() += 1;
    }
    let catalog_us = started.elapsed().as_micros() as u64;
    o.check(
        c.expect["providers"] == seen.len()
            && expected.len() == seen.len()
            && feeds == [328, 2, 8]
            && counts.iter().all(|(k, v)| c.expect[*k] == *v),
        "complete pinned union and explicit coverage",
    )?;
    for source in ["openai-codex", "openai-chatgpt"] {
        o.check(lookup(source).unwrap().opt_in, "opt-in preserved")?;
    }
    let start = Instant::now();
    let hits = search("google", 0, 10).unwrap();
    let search_us = start.elapsed().as_micros() as u64;
    o.check(
        !hits.is_empty() && PLUGINS.lines().count() >= 18 && NOTICE.contains("MIT License"),
        "separate plugin ledger and attribution",
    )?;
    let source = ProviderId::new("trusted").unwrap();
    let first = built_in("openai").unwrap();
    let mut second = first.clone();
    second.endpoint = "https://another.invalid/v2".into();
    let mut bad = first.clone();
    bad.endpoint = "https://unknown@bad.invalid/".into();
    for id in ["openai", "anthropic", "google"] {
        let shard = built_in(id).unwrap();
        o.check(
            prepare(
                &shard
                    .profile(&shard.models[0].id, shard.models[0].dialect)
                    .unwrap(),
            )
            .is_ok(),
            "load selected shard only",
        )?;
    }
    let package = |s: Shard, n| {
        serde_json::to_vec(&Update {
            schema: 1,
            source: source.clone(),
            revision: n,
            license: "fixture".into(),
            shards: vec![s],
        })
        .unwrap()
    };
    let hash = |b: &[u8]| format!("{:x}", Sha256::digest(b));
    let a = package(first.clone(), 1);
    let b = package(second.clone(), 2);
    let invalid = package(bad, 3);
    let dir = root.join("vault");
    #[cfg(unix)]
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let db = Database::open(&dir, Budget::process()).unwrap();
    o.check(
        db.install_catalog(&a, "wrong", 0) == Err(Error::Denied),
        "unverified snapshot refused",
    )?;
    db.install_catalog(&a, &hash(&a), 0).unwrap();
    let pinned = db.provider(&source, &first.provider).unwrap();
    let diff = db.inspect_catalog(&b).unwrap();
    o.check(
        diff.changed_routes == [first.provider.clone()]
            && db.provider(&source, &first.provider).unwrap() == first,
        "destination review no activation",
    )?;
    db.install_catalog(&b, &hash(&b), 1).unwrap();
    o.check(
        db.install_catalog(&invalid, &hash(&invalid), 2).is_err()
            && db.provider(&source, &second.provider).unwrap() == second
            && pinned == first,
        "bad update leaves both current and pins intact",
    )?;
    o.check(
        db.rollback_catalog(&source, 2).unwrap() == 1
            && db.provider(&source, &first.provider).unwrap() == first
            && db.install_catalog(&b, &hash(&b), 1) == Err(Error::RevisionConflict),
        "rollback with replay protection",
    )?;
    o.check(
        merge_discovery(&first, &[], false) == Err(Error::Interrupted),
        "incomplete discovery keeps selection",
    )?;
    let mut m = first.models[0].clone();
    m.id = "unknown".into();
    o.check(
        merge_discovery(&first, &[vec![m]], true)
            .unwrap()
            .models
            .len()
            == 2,
        "bounded discovery merge",
    )?;
    o.metrics = json!({"rows":seen.len(),"metadataBytes":INDEX.len(),"status":counts,"catalogUs":catalog_us,"searchUs":search_us,"live":0,"pluginEntries":PLUGINS.lines().count()-1});
    Ok(())
}

pub(super) fn privacy(root: &Path, o: &mut Observed) -> Check {
    use antigem_engine::budget::Settings;
    let dir = root.join("vault");
    #[cfg(unix)]
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let db = Database::open(&dir, Budget::new(Default::default()).unwrap()).unwrap();
    let p = profile("responses", false);
    let binding = Binding {
        thread_id: ThreadId::new("thread").unwrap(),
        session_id: SessionId::new("main").unwrap(),
        host: HostId::new("local").unwrap(),
        workspace: WorkspaceId::new("project").unwrap(),
        account: p.account.clone(),
        provider: p.provider.clone(),
        profile: p.id.clone(),
        owner_generation: 1,
    };
    let actor = ActorId::new("local-user").unwrap();
    let s = db.create(&actor, binding).unwrap();
    let plan = prepare(&p).unwrap();
    let id = RequestId::new("capture").unwrap();
    s.trace_plan(&id, &plan).unwrap();
    o.check(s.traces(0).unwrap().is_empty(), "capture defaults off")?;
    let settings = Settings::default()
        .edit("/resources/disk/trace_mib", Some(json!(1)))
        .unwrap();
    db.save_settings(&settings).unwrap();
    s.trace_plan(&id, &plan).unwrap();
    let mut guard = Privacy::default();
    let key = "synthetic-private-trace";
    guard.register(key.into()).unwrap();
    s.trace_frame(&id, &Frame::Text(format!("value {key}")), &guard)
        .unwrap();
    let captured = json!(s.traces(0).unwrap()).to_string();
    o.check(
        captured.contains("redacted") && !captured.contains(key) && captured.contains("hello"),
        "local redacted record",
    )?;
    let mut export = vec![];
    s.export(&mut export).unwrap();
    let other = s
        .fork(
            SessionId::new("other").unwrap(),
            ThreadId::new("fork").unwrap(),
        )
        .unwrap();
    o.check(
        !String::from_utf8(export).unwrap().contains("hello")
            && other.traces(0).unwrap().is_empty()
            && db
                .attach(&ActorId::new("external").unwrap(), &s.binding().session_id)
                .is_err(),
        "no inherited or external traces",
    )?;
    let text = Frame::Text("g".repeat(64000));
    for _ in 0..18 {
        s.trace_frame(&id, &text, &guard).unwrap();
    }
    o.check(
        s.traces(0).unwrap()[0].position > 1
            && s.purge_traces().unwrap() > 0
            && s.traces(0).unwrap().is_empty(),
        "eviction and explicit deletion",
    )?;
    s.trace_plan(&id, &plan).unwrap();
    s.delete().unwrap();
    o.check(
        db.attach(&actor, &SessionId::new("main").unwrap()).is_err(),
        "deletion leaves fork independent",
    )
}

pub(super) fn scale(o: &mut Observed) -> Check {
    use antigem_engine::budget::{Kind, MIB};
    let pool = Budget::process();
    let _lease = pool.reserve(Kind::Cache, None, MIB).unwrap();
    let mut p = profile("chat_completions", false);
    p.preset = Preset::Coding;
    let start = Instant::now();
    let mut registry = BTreeMap::new();
    for host in 0..10 {
        for i in 0..100 {
            let name = format!("host_{host}_action_{i:02}");
            registry.insert(name.clone(),json!({"name":name,"parameters":{"type":"object","additionalProperties":false},"description":"selected metadata"}));
        }
    }
    let mut req = request();
    req.tools = registry
        .keys()
        .filter(|k| k.starts_with("host_3_action_0"))
        .cloned()
        .collect();
    let plan = Preparation {
        privacy: &Privacy::default(),
        schemas: &registry,
        grant_generation: 1,
        now: 0,
        credential_version: None,
    }
    .prepare(&p, &req)
    .unwrap();
    let micros = start.elapsed().as_micros() as u64;
    let body = plan.body().unwrap();
    o.check(
        registry.len() == 1000
            && req.tools.len() == 10
            && !body.contains("host_9_")
            && serde_json::from_str::<Value>(body).unwrap()["tools"]
                .as_array()
                .unwrap()
                .len()
                == 10,
        "select only enabled schemas at B04 scale",
    )?;
    o.metrics = json!({"registrations":registry.len(),"selected":req.tools.len(),"preparedBytes":body.len(),"elapsedUs":micros});
    Ok(())
}
