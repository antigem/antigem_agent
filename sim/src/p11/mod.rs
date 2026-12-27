use super::*;
use antigem_contract::*;
use antigem_engine::budget::{Budget, Resources};
use antigem_packages::{
    archive::Stage,
    inspect::{ComponentKind as K, Format as F, Inspected, Level as L},
    registry::{Consent, Library},
    source::{Source, Target},
};
use antigem_providers::privacy::Privacy;
use antigem_store::{
    Database,
    packages::{Control, Scope},
};
use std::{
    io::Write,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
};
mod marketplace;
mod transactions;
fn id(s: &str) -> RequestId {
    RequestId::new(s).unwrap()
}
fn scope() -> Scope {
    Scope {
        actor: ActorId::new("operator").unwrap(),
        host: HostId::new("fixture").unwrap(),
        profile: ProfileId::new("coding").unwrap(),
        workspace: None,
    }
}
fn folder(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    path
}
fn put(root: &Path, name: &str, data: impl AsRef<[u8]>) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap()
}
fn source(path: &Path) -> Source {
    Source::parse(path.to_str().unwrap(), Target::Agent).unwrap()
}
fn inspect(db: &Database, path: &Path) -> Result<Inspected> {
    Stage::local(db, source(path))?.inspect(&db.budget(), &Privacy::default(), None)
}
fn skill(name: &str) -> String {
    format!("---\nname: {name}\ndescription: Select {name}\n---\nHIDDEN_BODY_{name}\n")
}
fn consent() -> Consent {
    Consent::Text {
        discover: true,
        references: BTreeSet::new(),
    }
}
fn children() -> String {
    let pid = std::process::id();
    fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).unwrap()
}
pub(super) fn run(case: &Case, root: &Path, o: &mut Observed) -> Check {
    let state = folder(root, "vault");
    let pool = Budget::process();
    let db = Database::open(&state, pool).unwrap();
    let lib = Library::new(db.packages(scope()).unwrap(), Privacy::default());
    let before = children();
    match case.id.as_str() {
        "package-layouts" => layouts(root, &db, &lib, o)?,
        "package-archive" => archives(root, &db, o)?,
        "package-index" => index(root, &db, &lib, o)?,
        "marketplace-review" => marketplace::run(root, &db, &lib, o)?,
        "package-rollback" => transactions::run(root, &db, &lib, o)?,
        _ => return Err("unknown importer".into()),
    }
    db.integrity().map_err(|_| "integrity")?;
    o.check(
        children() == before && !root.join("unexpected").exists(),
        "no child, installer file or executable effect",
    )
}
fn layouts(root: &Path, db: &Database, lib: &Library, o: &mut Observed) -> Check {
    let original = Source::parse("npx skills add demo/pack --skill helper", Target::Agent).unwrap();
    o.check(
        original.skill.as_deref() == Some("helper")
            && original.canonical() == "https://github.com/demo/pack",
        "command parsed as data",
    )?;
    let plans=[
        (F::AgentSkills,"SKILL.md",skill("helper"),K::Skill),
        (F::Claude,"commands/a.md","Markdown only".into(),K::Command),
        (F::Claude,".claude-plugin/plugin.json",json!({"name":"review","agents":["./roles"]}).to_string(),K::Role),
        (F::Codex,".codex-plugin/plugin.json",json!({"name":"review","skills":"./skills","apps":"./.app.json"}).to_string(),K::Skill),
        (F::Antigravity,".antigravity-plugin/plugin.json",r#"{"name":"notes"}"#.into(),K::Mcp),
        (F::Antigravity,"plugin.json",json!({"$schema":"https://antigravity.google/schemas/v1/plugin.json","name":"notes"}).to_string(),K::Rule),
        (F::Portable,"plugin.json",json!({"$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"portable","version":"1.0.0"}).to_string(),K::Mcp),
        (F::OpenCode,".opencode/opencode.json",json!({"command":{"review":{"template":"Check the code"}},"plugin":["blocked"]}).to_string(),K::Command),
        (F::Pi,"package.json",json!({"name":"pi-thing","pi":{"prompts":["./prompts"],"extensions":["./x.ts"]},"scripts":{"install":"exit 1"}}).to_string(),K::Prompt),
        (F::AppExtension,"skills/app.md","Reference only".into(),K::Prompt),
        (F::AntiGem,"antigem-plugin.json",json!({"schema_version":2,"name":"mytools","components":[{"kind":"workflow","path":"pick.json"},{"kind":"role","path":"role.json"}]}).to_string(),K::Workflow)
    ];
    let count = plans.len();
    for (i, (format, path, document, kind)) in plans.into_iter().enumerate() {
        let folder = folder(root, &format!("pack-{i}"));
        put(&folder, path, document);
        match format {
            F::Claude if i == 2 => {
                put(
                    &folder,
                    "roles/reviewer.md",
                    "---\nname: review\n---\nNo authority",
                );
                put(
                    &folder,
                    "hooks/hooks.json",
                    r#"{"hooks":{"PreToolUse":[{"command":"exit 1"}]}}"#,
                );
            }
            F::Codex => put(&folder, "skills/helper/SKILL.md", skill("helper")),
            F::Antigravity => {
                put(
                    &folder,
                    "mcp_config.json",
                    r#"{"mcpServers":{"one":{"serverUrl":"https://service.invalid/mcp"}}}"#,
                );
                put(&folder, "rules/notes.md", "Note")
            }
            F::Portable => {
                put(&folder,"mcp.json",json!({"$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json","mcpServers":{"approved":{"type":"streamable-http","url":"https://example.invalid/mcp"},"binary":{"type":"stdio","command":"unknown"}}}).to_string());
                put(&folder,"hooks.json",json!({"$schema":"https://agent-plugins.org/schemas/1.1.0/hooks.schema.json","hooks":{"PreToolUse":[]}}).to_string());
                put(
                    &folder,
                    "com.google.antigravity/rules/overlay.md",
                    "Data only",
                )
            }
            F::Pi => {
                put(&folder, "prompts/prompt.md", "Portable prompt");
                put(&folder, "x.ts", "throw 'never'")
            }
            F::AntiGem => {
                put(&folder,"pick.json",json!({"name":"pick","definition":{"language":"structured","workflow_id":"pick","steps":[{"op":"call","as":"v","tool":"list_files","args":{}}],"output":{"$":"v"}}}).to_string());
                put(
                    &folder,
                    "role.json",
                    json!({"name":"review","definition":{"role":"review"}}).to_string(),
                )
            }
            _ => {}
        }
        let mut inspected = inspect(db, &folder).map_err(|e| format!("layout {format:?} {e}"))?;
        let report = inspected.report();
        o.check(
            report.header.formats.contains(&format)
                && report.components.values().any(|c| c.kind == kind),
            "recognized expected package and component",
        )?;
        o.check(
            report
                .components
                .values()
                .all(|c| !matches!(c.kind, K::Runtime | K::Role | K::Hook) || !c.available()),
            "foreign runtime, lifecycle and pending roles inactive",
        )?;
        let staged = lib
            .stage(&id(&format!("sample{i}")), &mut inspected)
            .unwrap();
        assert_eq!(staged.expected_generation, 0);
        assert!(lib.storage().head(&staged.alias).unwrap().is_none());
    }
    let mixed = folder(root, "mixed");
    put(&mixed, "plugin.json", r#"{"name":"ambiguous"}"#);
    put(&mixed, "commands/btw.md", "Never shadow");
    let pack = inspect(db, &mixed).unwrap();
    o.check(
        !pack.report().header.formats.contains(&F::Antigravity)
            && pack.report().components["command:btw"].level == L::Unsupported,
        "root name alone cannot claim a vendor layout or reserved command",
    )?;
    o.metrics = json!({"layouts":count,"installers":0,"modelRequests":0,"processes":0});
    Ok(())
}
fn archives(root: &Path, db: &Database, o: &mut Observed) -> Check {
    let archive = root.join("hostile.tar");
    let mut rejected = 0;
    for (name, kind) in [
        ("../unexpected", tar::EntryType::Regular),
        ("/absolute", tar::EntryType::Regular),
        ("link", tar::EntryType::Link),
        ("sym", tar::EntryType::Symlink),
        ("pipe", tar::EntryType::Fifo),
        ("raw", tar::EntryType::Block),
        ("device", tar::EntryType::Char),
        ("bad\\x", tar::EntryType::Regular),
    ] {
        let mut out = tar::Builder::new(vec![]);
        let mut h = tar::Header::new_gnu();
        h.set_mode(0o644);
        h.set_size(1);
        h.set_entry_type(kind);
        h.as_mut_bytes()[..name.len()].copy_from_slice(name.as_bytes());
        h.set_cksum();
        out.append(&h, &b"x"[..]).unwrap();
        fs::write(&archive, out.into_inner().unwrap()).unwrap();
        o.check(
            Stage::local(db, source(&archive)).is_err(),
            "hostile archive rejected before publication",
        )?;
        rejected += 1
    }
    let pack = folder(root, "local");
    put(&pack, "SKILL.md", skill("helper"));
    symlink("../unexpected", pack.join("symlink")).unwrap();
    o.check(
        Stage::local(db, source(&pack)).is_err(),
        "local symlink refused",
    )?;
    fs::remove_file(pack.join("symlink")).unwrap();
    put(
        &pack,
        "antigem.signature.json",
        json!({"algorithm":"Ed25519","publicKey":"not-a-key","signature":"invalid"}).to_string(),
    );
    o.check(inspect(db, &pack).is_err(), "invalid signature refused")?;
    for s in [
        "npx skills add t/x --skill reader && touch unexpected",
        "/plugin marketplace add x/y; echo bad",
        "agy plugin install ./x | sh",
        "a/b --ref a/../../x",
        "https://user:pwd@github.com/any/repo",
    ] {
        o.check(
            Source::parse(s, Target::Agent).is_err(),
            "pasted syntax cannot spawn shell or supply credentials",
        )?
    }
    o.metrics = json!({"hostileArchiveMembers":rejected,"escapedPaths":0});
    Ok(())
}

fn index(root: &Path, db: &Database, lib: &Library, o: &mut Observed) -> Check {
    let begin = Instant::now();
    let mut generation = 0;
    for n in 0..5 {
        let name = format!("collection{n}");
        let alias = id(&name);
        let dir = folder(root, &name);
        put(
            &dir,
            "antigem-plugin.json",
            json!({"name":name,"schema_version":2}).to_string(),
        );
        let mut keys = vec![];
        for index in 0..200 {
            let skill_name = format!("topic-{:04}", index + 200 * n);
            put(
                &dir,
                &format!("skills/{skill_name}/SKILL.md"),
                skill(&skill_name),
            );
            keys.push(format!("skill:{skill_name}"));
        }
        let staged = lib
            .stage(
                &alias,
                &mut inspect(db, &dir).map_err(|e| format!("inspect {e}"))?,
            )
            .map_err(|e| format!("stage {e}"))?;
        generation = lib
            .activate(&alias, &staged.digest, generation, &keys, false)
            .unwrap();
        for key in keys {
            generation = lib
                .enable(&alias, &staged.digest, &key, generation, consent())
                .unwrap();
        }
    }
    let setup = begin.elapsed();
    let initial = Instant::now();
    let runtime = lib.integrations().unwrap();
    let startup = initial.elapsed();
    o.check(
        runtime.hooks.is_empty() && runtime.servers.is_empty() && runtime.generation == generation,
        "no executable integrations at startup",
    )?;
    let mut after = None;
    let mut handles = BTreeSet::new();
    let mut sizes = vec![];
    let mut samples = vec![];
    let mut last = None;
    loop {
        let start = Instant::now();
        let page = lib
            .search(
                "",
                after
                    .as_ref()
                    .map(|(id, key): &(RequestId, String)| (id, key.as_str())),
                true,
            )
            .unwrap();
        samples.push(start.elapsed().as_micros() as u64);
        let raw = encode(&page).unwrap();
        sizes.push(raw.len());
        if raw.len() > 32768
            || String::from_utf8(raw).unwrap().contains("HIDDEN_BODY")
            || page.hits.len() > 20
        {
            return Err("body or overlong index page".into());
        }
        for hit in page.hits {
            assert!(handles.insert(hit.ticket.qualified()));
            last = Some(hit.ticket)
        }
        if !page.more {
            break;
        }
        after = page.after;
        if after.is_none() {
            return Err("missing continuation".into());
        }
    }
    let selected = lib.load(&last.ok_or("skill")?, None, true).unwrap();
    let peak = fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find(|l| l.starts_with("VmHWM:"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse::<u64>()
        .unwrap();
    o.check(
        handles.len() == 1000 && selected.contains("HIDDEN_BODY_topic-0999") && peak < 128 * 1024,
        "one selected body out of 1000 entries",
    )?;
    o.metrics = json!({"setupUs":setup.as_micros() as u64,"startupUs":startup.as_micros() as u64,"pageUs":samples,"pageBytes":sizes,
        "peakKiB":peak,"tracked":db.budget().stats().peak,"entries":1000,"loaded":1});
    Ok(())
}
