use super::*;
use std::sync::{Arc, Barrier};
fn write_pack(dir: &Path, version: &str, host: &str) {
    put(
        dir,
        "antigem-plugin.json",
        json!({"name":"project","schema_version":2,"version":version,
        "components":[{"kind":"hook","path":"check.json"}]})
        .to_string(),
    );
    put(
        dir,
        "check.json",
        json!({"name":"ask","definition":{"id":"review","event":"pre_tool","priority":20,
        "action":{"kind":"ask"}}})
        .to_string(),
    );
    put(
        dir,
        "skills/tools/SKILL.md",
        format!("{}Release {version}", skill("tools")),
    );
    put(
        dir,
        ".mcp.json",
        json!({"mcpServers":{"notes":{"type":"http","url":format!("https://{host}/mcp")}}})
            .to_string(),
    );
}
pub(super) fn run(root: &Path, db: &Database, lib: &Library, o: &mut Observed) -> Check {
    let dir = folder(root, "project-pack");
    let alias = id("plugins");
    let path = "plugins/project/skill:tools";
    let keys = ["hook:ask".into(), "mcp:notes".into(), "skill:tools".into()];
    write_pack(&dir, "1.0.0", "first.invalid");
    let staged = lib.stage(&alias, &mut inspect(db, &dir).unwrap()).unwrap();
    let first = staged.digest;
    let generation = lib.activate(&alias, &first, 0, &keys, false).unwrap();
    let generation = lib
        .enable(&alias, &first, &keys[0], generation, Consent::Hook)
        .unwrap();
    let generation = lib
        .enable(
            &alias,
            &first,
            &keys[1],
            generation,
            Consent::Service {
                grants: Default::default(),
                exposure: antigem_mcp::Exposure::Portable,
                connect: antigem_mcp::Connect::Lazy,
                bearer: false,
            },
        )
        .unwrap();
    let generation = lib
        .enable(&alias, &first, &keys[2], generation, consent())
        .unwrap();
    let old = lib.ticket(path).unwrap();
    let services = lib.integrations().unwrap();
    o.check(
        services.servers.len() == 1 && services.hooks.len() == 1,
        "explicit hook and service grants",
    )?;
    write_pack(&dir, "2.0.0", "changed.invalid");
    let update = lib.stage(&alias, &mut inspect(db, &dir).unwrap()).unwrap();
    let revision = update.digest;
    o.check(
        update.diff.modified.iter().any(|v| {
            v.id == "mcp:notes" && v.prior_domains.contains("first.invalid") && v.definition_changed
        }),
        "endpoint trust change visible",
    )?;
    let state = root.join("vault");
    let raw = rusqlite::Connection::open(state.join("agent.sqlite")).unwrap();
    raw.execute_batch("CREATE TRIGGER package_abort BEFORE INSERT ON pkg_selected BEGIN SELECT RAISE(ABORT,'simulated crash'); END;").unwrap();
    o.check(
        lib.activate(&alias, &revision, generation, &keys, false)
            .is_err()
            && lib.check(&old).is_ok()
            && lib.storage().epoch().unwrap() == generation,
        "failed publish rolls back pointer and all prior permissions",
    )?;
    raw.execute_batch("DROP TRIGGER package_abort;").unwrap();
    drop(raw);
    let barrier = Arc::new(Barrier::new(2));
    let results = std::thread::scope(|scope_guard| {
        let mut threads = vec![];
        for _ in 0..2 {
            let signal = barrier.clone();
            let state = state.clone();
            let revision = revision.clone();
            let keys = keys.clone();
            let alias = alias.clone();
            threads.push(scope_guard.spawn(move || {
                let another =
                    Database::open(&state, Budget::new(Resources::default()).unwrap()).unwrap();
                let library = Library::new(another.packages(scope()).unwrap(), Privacy::default());
                signal.wait();
                library.activate(&alias, &revision, generation, &keys, false)
            }))
        }
        threads
            .into_iter()
            .map(|j| j.join().unwrap())
            .collect::<Vec<_>>()
    });
    o.check(
        results.iter().filter(|r| r.is_ok()).count() == 1 && lib.check(&old).is_err(),
        "one winning generation and all previous handles revoked",
    )?;
    let current = lib.integrations().unwrap();
    o.check(
        current.hooks.is_empty()
            && current.servers.is_empty()
            && lib.ticket(path).is_err()
            && services.tickets.iter().all(|t| lib.check(t).is_err()),
        "no old hook or service on updated revision",
    )?;
    let rollback = lib.rollback(&alias, current.generation).unwrap();
    o.check(
        lib.ticket(path).is_err() && lib.storage().head(&alias).unwrap().unwrap().digest == first,
        "offline rollback restores no implicit power",
    )?;
    let next = lib
        .enable(&alias, &first, &keys[2], rollback, consent())
        .unwrap();
    let unaffected = lib.storage().head(&alias).unwrap().unwrap().digest;
    lib.storage()
        .change(&alias, &revision, next, Control::Quarantine)
        .unwrap();
    o.check(
        lib.storage().head(&alias).unwrap().unwrap().digest == unaffected
            && lib
                .load(&lib.ticket(path).unwrap(), None, true)
                .unwrap()
                .contains("Release 1.0.0"),
        "quarantine leaves prior validated version usable",
    )?;
    o.metrics = json!({"concurrentWinners":1,"restoredCapabilities":0,"unexpectedStarts":0});
    Ok(())
}
