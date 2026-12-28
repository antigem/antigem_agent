//! Release evidence uses normal stores and protocol fixtures. No user profiles.
use super::*;
use antigem_contract::*;
use antigem_engine::{Clock, Frame, budget::Budget};
use antigem_providers::{catalog as providers, privacy::Privacy};
use antigem_store::{Database, Phase, Resolution, SqlStore};
use std::{collections::BTreeMap, os::unix::fs::PermissionsExt, path::Path};

fn actor() -> ActorId {
    ActorId::new("operator").unwrap()
}
fn binding() -> Binding {
    let example: Value = serde_json::from_str(include_str!("../../examples/replay.json")).unwrap();
    let mut binding: Binding = serde_json::from_value(example["binding"].clone()).unwrap();
    binding.owner_generation = 1;
    binding
}
fn command(key: &str) -> Command {
    let b = binding();
    Command {
        schema_version: VERSION,
        client_request_id: RequestId::new(key).unwrap(),
        expected_owner_generation: 1,
        session_id: b.session_id,
        thread_id: b.thread_id,
        action: Action::Send {
            profile_revision: 1,
            text: "approved question".into(),
        },
    }
}
fn database(path: &Path) -> Database {
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    Database::open(path, Budget::process()).unwrap()
}
fn setup(path: &Path) -> SqlStore {
    database(path).create(&actor(), binding()).unwrap()
}
pub(super) fn run(case: &Case, seed: u64, root: &Path, o: &mut Observed) -> Check {
    let before = Budget::process().stats().current;
    match case.id.as_str() {
        "release-coverage" => coverage(o)?,
        "release-transcript" => transcript(&root.join("vault"), o)?,
        "release-rollback" => rollback(root, o)?,
        "release-evidence" => evidence(seed, root, o)?,
        _ => return Err("release case".into()),
    }
    o.check(
        Budget::process().stats().current == before,
        "all release fixture leases released",
    )
}
fn coverage(o: &mut Observed) -> Check {
    let mut gateways = BTreeMap::new();
    let mut names = BTreeSet::new();
    for row in providers::PLUGINS.lines().skip(1) {
        let fields = row.split('\t').collect::<Vec<_>>();
        let [name, status, detail] = fields.as_slice() else {
            return Err("gateway row".into());
        };
        if !names.insert(*name) || detail.is_empty() {
            return Err("missing gateway".into());
        }
        *gateways.entry(*status).or_insert(0) += 1;
    }
    o.check(
        json!(gateways) == json!({"partial":10,"blocked":5,"pending":3}),
        "all 18 gateways have a bounded offline disposition",
    )?;
    let mut rows = 0;
    let mut statuses = BTreeMap::new();
    for item in providers::rows() {
        let entry = item.map_err(|_| "provider row")?;
        if entry.live_verified {
            return Err("live compatibility claim".into());
        }
        *statuses.entry(entry.disposition).or_insert(0) += 1;
        rows += 1
    }
    o.check(
        rows == 338 && json!(statuses) == json!({"partial":327,"blocked":9,"pending":2}),
        "provider counts separated from account access",
    )?;
    let mut models = BTreeMap::new();
    for (key, name) in [
        ("openai", "gpt-4.1-mini"),
        ("anthropic", "claude-sonnet-4-5"),
        ("google", "gemini-2.5-flash"),
    ] {
        let shard = providers::built_in(key).unwrap();
        shard.validate().unwrap();
        assert_eq!(shard.models.len(), 1);
        assert_eq!(shard.models[0].id, name);
        assert!(shard.models[0].price.is_none());
        models.insert(key, name);
    }
    let sdk = include_str!("../acp-compat/Cargo.toml");
    let contract = gate::scope()?;
    for key in ["acpSchema", "editorSdk"] {
        let version = contract["protocols"][key]
            .as_str()
            .ok_or("missing protocol pin")?;
        if !sdk.contains(&format!("\"={version}\"")) {
            return Err("independent SDK pin mismatch".into());
        }
    }
    o.check(
        antigem_acp::PROTOCOL_VERSION == 1
            && antigem_mcp::MODERN == "2026-07-28"
            && antigem_mcp::LEGACY == "2025-11-25"
            && providers::NOTICE.contains("MIT License")
            && include_str!("../../LICENSE").contains("GNU GENERAL PUBLIC LICENSE"),
        "pinned ACP and MCP roles, project license and catalog attribution",
    )?;
    o.metrics = json!({"providers":statuses,"gateways":gateways,"localModelMetadata":models,"liveProviderClaims":0});
    Ok(())
}

fn transcript(path: &Path, o: &mut Observed) -> Check {
    let s = setup(path);
    let mut engine = s.engine(vec![], 1).unwrap();
    engine
        .submit(&actor(), &command("first"), Clock::default())
        .unwrap();
    let ticket = engine.dispatch(Clock::default()).unwrap();
    for chunk in ["synthetic-", "recovery-", "sensitive"] {
        engine
            .receive(&ticket, Frame::Text(chunk.into()), Clock::default())
            .unwrap()
    }
    engine
        .receive(&ticket, Frame::Done, Clock::default())
        .unwrap();
    o.requests += 1;
    let mut privacy = Privacy::default();
    privacy
        .register("synthetic-recovery-sensitive".into())
        .unwrap();
    s.import(&[("tool", "raw-tool-canary")]).unwrap();
    let batch = vec![("note", "recovery reference"); 200];
    for _ in 0..50 {
        s.import(&batch).unwrap()
    }
    let before = s.summary().unwrap().cursor;
    let mut short = [0u8; 128];
    assert_eq!(
        s.transcript(short.as_mut_slice(), &privacy),
        Err(Error::Storage)
    );
    let mut file = s.db().private_scratch(1 << 20).unwrap();
    let started = Instant::now();
    s.transcript(&mut file, &privacy).unwrap();
    let duration = started.elapsed().as_micros();
    let bytes = file.metadata().unwrap().len();
    use std::io::{BufRead, BufReader, Seek};
    file.rewind().unwrap();
    let mut notes = 0;
    let mut withheld = false;
    let mut ended = false;
    for line in BufReader::new(file).lines() {
        let line = line.unwrap();
        if line.contains("raw-tool") || line.contains("synthetic-") || line.contains("sensitive") {
            return Err("transcript disclosure".into());
        }
        if line == "    recovery reference" {
            notes += 1
        }
        withheld |= line.contains("withheld by privacy filter");
        ended = line == "End of history | 10003 entries";
    }
    o.metrics = json!({"entries":10003,"bytes":bytes,"exportUs":duration});
    o.check(ended && withheld && notes==10000 && s.summary().unwrap().cursor==before,"readable export groups split input, labels omissions and preserves 10K safe records after output failure")
}

fn rollback(root: &Path, o: &mut Observed) -> Check {
    let path = root.join("vault");
    let s = setup(&path);
    s.import(&[("note", "before upgrade")]).unwrap();
    s.queue(&command("waiting")).unwrap();
    drop(s);
    let filename = path.join("agent.sqlite");
    let raw = rusqlite::Connection::open(&filename).unwrap();
    raw.execute_batch(include_str!("../../store/tests/fixtures/without_hosts.sql"))
        .unwrap();
    raw.execute_batch(include_str!(
        "../../store/tests/fixtures/without_portable.sql"
    ))
    .unwrap();
    raw.execute_batch("DROP TABLE native_claims; PRAGMA user_version=9;")
        .unwrap();
    drop(raw);
    let archive = root.join("output/previous.sqlite");
    fs::copy(&filename, &archive).unwrap();
    let raw = rusqlite::Connection::open(&filename).unwrap();
    raw.execute_batch("CREATE TABLE portable_routes(wrong_version INTEGER);")
        .unwrap();
    drop(raw);
    assert!(Database::open(&path, Budget::process()).is_err());
    let raw = rusqlite::Connection::open(&filename).unwrap();
    assert_eq!(
        raw.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))
            .unwrap(),
        9
    );
    assert_eq!(
        raw.query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name='native_claims'",
            [],
            |r| r.get::<_, u32>(0)
        )
        .unwrap(),
        0
    );
    raw.execute_batch("DROP TABLE portable_routes;").unwrap();
    drop(raw);
    let db = database(&path);
    let s = db.attach(&actor(), &binding().session_id).unwrap();
    assert_eq!(s.next_queued().unwrap(), Some(command("waiting")));
    let mut engine = s.engine(vec![], 1).unwrap();
    assert_eq!(
        engine.submit(&actor(), &command("out-of-order"), Clock::default()),
        Err(Error::RequestConflict)
    );
    engine
        .submit(&actor(), &command("waiting"), Clock::default())
        .unwrap();
    s.queue(&command("next")).unwrap();
    let key = engine.dispatch(Clock::default()).unwrap();
    engine
        .transport(&key, Data::UploadStarted {}, Clock::default())
        .unwrap();
    engine
        .receive(&key, Frame::Text("partial reply".into()), Clock::default())
        .unwrap();
    drop((s, db, engine));
    o.requests += 1;
    let db = database(&path);
    let s = db
        .attach(&actor(), &binding().session_id)
        .unwrap()
        .claim(Clock::default())
        .unwrap();
    let current = s.summary().unwrap();
    assert_eq!(current.phase, Phase::Review);
    assert_eq!(current.queued, 1);
    assert!(s.engine(vec![], 1).is_err());
    let mut raw = vec![];
    s.transcript(&mut raw, &Privacy::default()).unwrap();
    let text = String::from_utf8(raw).unwrap();
    assert!(
        text.contains("before upgrade")
            && text.contains("Assistant (incomplete)")
            && text.contains("Queued 1")
    );
    s.acknowledge(Resolution::AbandonWithoutReplay).unwrap();
    assert_eq!(s.summary().unwrap().phase, Phase::Idle);
    let mut next = command("next");
    next.expected_owner_generation = 2;
    assert_eq!(s.next_queued().unwrap(), Some(next));
    db.integrity().unwrap();
    let old =
        rusqlite::Connection::open_with_flags(archive, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let old_version = old
        .query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))
        .unwrap();
    assert_eq!(
        old.query_row("SELECT count(*) FROM queue", [], |r| r.get::<_, u32>(0))
            .unwrap(),
        1
    );
    o.metrics =
        json!({"previous":old_version,"current":antigem_store::SCHEMA,"pending":current.queued});
    o.check(old_version==9 && antigem_store::SCHEMA==12,"failed migration atomic, old copy readable, interrupted upload held and queue retained without resend")
}

fn evidence(seed: u64, root: &Path, o: &mut Observed) -> Check {
    let scope = gate::scope()?;
    let mut cases = catalog()?;
    let map = gate::registry(&cases, &scope)?;
    let stress = cases.iter().filter(|c| c.tagged("stress")).count();
    o.check(
        map.len() == 34 && stress == 4,
        "all 23 acceptance and 11 benchmark identifiers mapped to frozen fixtures",
    )?;
    assert!(gate::registry(&cases[1..], &scope).is_err());
    cases[0].revision += 1;
    assert!(gate::registry(&cases, &scope).is_err());
    cases[0].revision -= 1;
    let c = &cases[0];
    let mut sample = Observed::default();
    let dir = tempfile::tempdir_in(root).unwrap();
    let start = Instant::now();
    p01::run(c, seed, &mut sample)?;
    let cleanup = dir.close().is_ok();
    let sample = json!({"case":c,"seed":seed,"status":"passed offline","firstMismatch":null,"observed":sample,
        "cleanup":cleanup,"elapsedUs":start.elapsed().as_micros(),"replay":format!("cargo sim case {} --seed {seed}",c.id)});
    gate::validate_row(c, &sample, seed)?;
    assert!(gate::review(&cases, std::slice::from_ref(&sample), seed).is_err());
    for (pointer, invalid) in [
        ("/cleanup", json!(false)),
        ("/observed/external_attempts", json!(1)),
        ("/observed/real_spend_micros", json!(1)),
        ("/observed/assertions", json!([])),
        ("/status", json!("skipped")),
        ("/firstMismatch", json!("failure")),
        ("/case/revision", json!(0)),
        ("/seed", Value::Null),
        ("/replay", Value::Null),
        ("/observed/requests", Value::Null),
    ] {
        let mut altered = sample.clone();
        *altered
            .pointer_mut(pointer)
            .ok_or("missing evidence field")? = invalid;
        if gate::validate_row(c, &altered, seed).is_ok() {
            return Err(format!("mismatch accepted {pointer}"));
        }
    }
    o.requests = sample["observed"]["requests"].as_u64().unwrap() as usize;
    o.reads = sample["observed"]["reads"].as_u64().unwrap() as usize;
    o.writes = sample["observed"]["writes"].as_u64().unwrap() as usize;
    o.metrics =
        json!({"registered":cases.len(),"stress":stress,"coverage":map.len(),"invalidReports":11});
    o.check(
        true,
        "missing, stale, externally charged, unclean, incomplete and skipped records fail closed",
    )
}
