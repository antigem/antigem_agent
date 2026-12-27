#![cfg(unix)]
use antigem_contract::*;
use antigem_engine::budget::{Budget, Resources};
use antigem_packages::{
    archive::Stage,
    inspect::*,
    registry::*,
    source::{Source, Target},
};
use antigem_providers::privacy::Privacy;
use antigem_store::{
    Database,
    packages::{Control, Scope},
};
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};
fn id(name: &str) -> RequestId {
    RequestId::new(name).unwrap()
}
fn scope() -> Scope {
    Scope {
        actor: ActorId::new("owner").unwrap(),
        host: HostId::new("desktop").unwrap(),
        profile: ProfileId::new("coding").unwrap(),
        workspace: None,
    }
}
struct Lab {
    _home: tempfile::TempDir,
    dir: PathBuf,
    state: PathBuf,
    db: Database,
    lib: Library,
}
impl Lab {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("src");
        let state = home.path().join("private");
        fs::create_dir(&dir).unwrap();
        fs::create_dir(&state).unwrap();
        fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).unwrap();
        let db = Database::open(&state, Budget::new(Resources::default()).unwrap()).unwrap();
        let lib = Library::new(db.packages(scope()).unwrap(), Privacy::default());
        Self {
            _home: home,
            dir,
            state,
            db,
            lib,
        }
    }
    fn write(&self, path: &str, value: impl AsRef<[u8]>) {
        let dest = self.dir.join(path);
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::write(dest, value).unwrap()
    }
    fn stage(&self) -> Stage {
        Stage::local(
            &self.db,
            Source::parse(self.dir.to_str().unwrap(), Target::Agent).unwrap(),
        )
        .unwrap()
    }
    fn inspect(&self) -> Result<Inspected> {
        self.stage()
            .inspect(&self.db.budget(), &Privacy::default(), None)
    }
    fn skills(&self, word: &str) {
        self.write("skills/build/SKILL.md",format!("---\nname: build\ndescription: |\n  A build helper\nallowed-tools: [read_file, shell]\n---\n{word}\n"));
        self.write("skills/build/references/manual.md", "Reference only");
        self.write("skills/build/scripts/step.sh", "exit 1");
    }
}
fn text(discover: bool) -> Consent {
    Consent::Text {
        discover,
        references: ["references/manual.md".into()].into_iter().collect(),
    }
}
#[test]
fn activation_rollback_and_scope() {
    let lab = Lab::new();
    lab.skills("original marker");
    let alias = id("source");
    let skill = "skill:build";
    let selected = [skill.into()];
    let mut checked = lab.inspect().unwrap();
    assert_eq!(
        checked
            .report()
            .components
            .values()
            .filter(|v| v.available())
            .count(),
        2
    );
    let db = lab.lib.storage();
    let staged = lab.lib.stage(&alias, &mut checked).unwrap();
    drop(checked);
    assert!(db.head(&alias).unwrap().is_none());
    let first = lab
        .lib
        .activate(&alias, &staged.digest, 0, &selected, false)
        .unwrap();
    assert_eq!(
        lab.lib
            .enable(&alias, &staged.digest, skill, first, Consent::Hook),
        Err(Error::Denied)
    );
    let second = lab
        .lib
        .enable(&alias, &staged.digest, skill, first, text(false))
        .unwrap();
    let private = lab.lib.search("build", None, true).unwrap();
    assert!(private.hits.is_empty() && private.after.is_none() && !private.more);
    assert!(
        !String::from_utf8(encode(&private).unwrap())
            .unwrap()
            .contains("build")
    );
    let ticket = lab.lib.ticket("source/build/skill:build").unwrap();
    assert!(
        lab.lib
            .load(&ticket, None, false)
            .unwrap()
            .contains("original marker")
    );
    assert!(lab.lib.load(&ticket, None, true).is_err());
    assert!(
        lab.lib
            .load(&ticket, Some("references/manual.md"), false)
            .unwrap()
            .contains("Reference only")
    );
    assert!(
        lab.lib
            .load(&ticket, Some("scripts/step.sh"), false)
            .is_err()
    );
    let other = Library::new(
        lab.db
            .packages(Scope {
                profile: ProfileId::new("review").unwrap(),
                ..scope()
            })
            .unwrap(),
        Privacy::default(),
    );
    assert!(other.check(&ticket).is_err());
    assert!(other.search("", None, false).unwrap().hits.is_empty());
    let next = lab
        .lib
        .enable(&alias, &staged.digest, skill, second, text(true))
        .unwrap();
    assert!(lab.lib.check(&ticket).is_err());
    assert_eq!(lab.lib.search("build", None, true).unwrap().hits.len(), 1);
    lab.skills("new marker");
    let update = lab.lib.stage(&alias, &mut lab.inspect().unwrap()).unwrap();
    assert_eq!(update.diff.modified.len(), 1);
    let pinned = db
        .change(&alias, &staged.digest, next, Control::Pin(true))
        .unwrap();
    assert_eq!(
        lab.lib
            .activate(&alias, &update.digest, pinned, &selected, false),
        Err(Error::Denied)
    );
    let unpinned = db
        .change(&alias, &staged.digest, pinned, Control::Pin(false))
        .unwrap();
    let current = lab
        .lib
        .activate(&alias, &update.digest, unpinned, &selected, false)
        .unwrap();
    assert!(lab.lib.ticket("source/build/skill:build").is_err());
    assert_eq!(
        lab.lib
            .activate(&alias, &staged.digest, unpinned, &selected, false),
        Err(Error::RevisionConflict)
    );
    let after = lab.lib.rollback(&alias, current).unwrap();
    assert_eq!(db.head(&alias).unwrap().unwrap().digest, staged.digest);
    assert!(lab.lib.ticket("source/build/skill:build").is_err());
    let after = lab
        .lib
        .enable(&alias, &staged.digest, skill, after, text(true))
        .unwrap();
    assert!(
        lab.lib
            .load(
                &lab.lib.ticket("source/build/skill:build").unwrap(),
                None,
                true
            )
            .unwrap()
            .contains("original marker")
    );
    db.put_user_data(&alias, &id("local"), b"preference")
        .unwrap();
    let epoch = db
        .change(&alias, &update.digest, after, Control::Quarantine)
        .unwrap();
    assert!(!db.cached(&alias, &update.digest).unwrap());
    assert!(
        lab.lib
            .activate(&alias, &update.digest, epoch, &selected, true)
            .is_err()
    );
    db.change(&alias, &staged.digest, epoch, Control::Remove)
        .unwrap();
    assert_eq!(
        db.user_data(&alias, &id("local")).unwrap(),
        Some(b"preference".to_vec())
    );
    assert_eq!(db.delete_user_data(&alias).unwrap(), 1);
    lab.db.integrity().unwrap();
}
#[test]
fn tampering_and_hostile_metadata_fail_closed() {
    let lab = Lab::new();
    for body in [
        "name: test\nname: other\ndescription: collision",
        "name: test\ndescription: &x a\nextra: *x",
        "name: test\ndescription: !!str test",
        "name: ../test\ndescription: traversal",
        "name: test\ndescription: value\napi_key: invalid-fixture",
    ] {
        lab.write(
            "skills/test/SKILL.md",
            format!("---\n{body}\n---\nNo activation"),
        );
        assert!(lab.inspect().is_err())
    }
    lab.write(
        "skills/test/SKILL.md",
        format!(
            "---\nname: test\ndescription: {}\n---\nNo",
            "x".repeat(9000)
        ),
    );
    assert!(lab.inspect().is_err());
    lab.write(
        "skills/test/SKILL.md",
        "---\nname: test\ndescription: demo\n---\ninspect",
    );
    let alias = id("repo");
    let review = lab.lib.stage(&alias, &mut lab.inspect().unwrap()).unwrap();
    let conn = rusqlite::Connection::open(lab.state.join("agent.sqlite")).unwrap();
    conn.execute("UPDATE pkg_chunks SET data=zeroblob(length(data))", [])
        .unwrap();
    drop(conn);
    assert!(
        lab.lib
            .activate(&alias, &review.digest, 0, &["skill:test".into()], false)
            .is_err()
    );
    assert_eq!(lab.lib.storage().epoch().unwrap(), 0);
}
#[test]
fn marketplace_subpath_and_conflict() {
    let lab = Lab::new();
    let data = json!({"name":"team","plugins":[{"name":"review","source":"./plugins/review","commands":["./extra.md"]},{"name":"other","source":{"source":"github","repo":"example/other","ref":"main"}}]});
    lab.write(".claude-plugin/marketplace.json", data.to_string());
    lab.write(
        "plugins/review/.claude-plugin/plugin.json",
        r#"{"name":"review","commands":["./commands"]}"#,
    );
    lab.write("plugins/review/commands/local.md", "Local command");
    lab.write("plugins/review/extra.md", "Additional command");
    let mut inspected = lab.inspect().unwrap();
    assert_eq!(inspected.report().marketplaces.len(), 2);
    assert!(inspected.report().components.is_empty());
    let alias = id("team");
    let key = "marketplace:review";
    let staged = lab.lib.stage(&alias, &mut inspected).unwrap();
    let active = lab
        .lib
        .activate(
            &alias,
            &staged.digest,
            0,
            &[key.into(), "marketplace:other".into()],
            false,
        )
        .unwrap();
    let source = || Source::parse("/plugin install review@team", Target::Agent).unwrap();
    assert!(lab.lib.resolve_marketplace(source()).is_err());
    let generation = lab
        .lib
        .enable(&alias, &staged.digest, key, active, Consent::Marketplace)
        .unwrap();
    let selection = lab.lib.resolve_marketplace(source()).unwrap();
    assert!(selection.fetch_source().is_none());
    let plugin = selection.inspect(&lab.lib, None, None).unwrap();
    assert_eq!(plugin.report().components.len(), 2);
    assert!(plugin.report().header.provenance.parent.is_some());
    lab.lib
        .enable(
            &alias,
            &staged.digest,
            "marketplace:other",
            generation,
            Consent::Marketplace,
        )
        .unwrap();
    let external = lab
        .lib
        .resolve_marketplace(Source::parse("/plugin install other@team", Target::Agent).unwrap())
        .unwrap();
    assert_eq!(
        external.fetch_source().unwrap().canonical(),
        "https://github.com/example/other"
    );
    let mut entry = inspected.report().marketplaces["review"].clone();
    entry.strict = false;
    assert_eq!(
        entry.merge(Some(json!({"name":"review"}))),
        Err(Error::RequestConflict)
    );
}
#[test]
fn native_policy_and_deferred_role() {
    let lab = Lab::new();
    let mut policy = json!({"schema_version":1,"name":"rules","version":"1.0.0","author":"unverified",
        "dependencies":[{"package":"missing","version":"^1","optional":true}],
        "components":[{"kind":"hook","path":"ask.json"},{"kind":"role","path":"roles/one.json"}]});
    lab.write("antigem-plugin.json", policy.to_string());
    lab.write("ask.json",r#"{"name":"check","definition":{"id":"gate","event":"pre_tool","priority":10,"action":{"kind":"ask"}}}"#);
    lab.write(
        "roles/one.json",
        r#"{"name":"review","definition":{"instructions":"Review it","model":"unavailable"}}"#,
    );
    let alias = id("set");
    let mut inspected = lab.inspect().unwrap();
    assert_eq!(
        inspected.report().components["role:review"].level,
        Level::HostRequired
    );
    let staged = lab.lib.stage(&alias, &mut inspected).unwrap();
    let generation = lab
        .lib
        .activate(
            &alias,
            &staged.digest,
            0,
            &["hook:check".into(), "role:review".into()],
            false,
        )
        .unwrap();
    let next = lab
        .lib
        .enable(
            &alias,
            &staged.digest,
            "hook:check",
            generation,
            Consent::Hook,
        )
        .unwrap();
    assert_eq!(lab.lib.integrations().unwrap().hooks.len(), 1);
    assert_eq!(
        lab.lib.enable(
            &alias,
            &staged.digest,
            "role:review",
            next,
            Consent::Text {
                discover: false,
                references: Default::default()
            }
        ),
        Err(Error::Unsupported)
    );
    let disabled = lab
        .lib
        .disable(&alias, &staged.digest, "hook:check", next)
        .unwrap();
    assert!(lab.lib.integrations().unwrap().hooks.is_empty());
    policy["dependencies"][0]["optional"] = Value::Bool(false);
    lab.write("antigem-plugin.json", policy.to_string());
    let update = lab.lib.stage(&alias, &mut lab.inspect().unwrap()).unwrap();
    assert_eq!(
        lab.lib
            .activate(&alias, &update.digest, disabled, &[], false),
        Err(Error::Unavailable)
    );
    assert_eq!(
        lab.lib.storage().head(&alias).unwrap().unwrap().digest,
        staged.digest
    );
}

#[test]
fn detached_signature_and_unselected_secrets() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use sha2::{Digest, Sha256};
    let lab = Lab::new();
    lab.skills("synthetic");
    let signer = Ed25519KeyPair::from_seed_unchecked(&[4; 32]).unwrap();
    let key: [u8; 32] = signer.public_key().as_ref().try_into().unwrap();
    let mut hasher = Sha256::new();
    hasher.update(b"AntiGem package content v1\0");
    for file in lab.stage().entries() {
        hasher.update(encode(file).unwrap())
    }
    let signature = signer.sign(&hasher.finalize());
    lab.write("antigem.signature.json",json!({"algorithm":"Ed25519","publicKey":STANDARD.encode(key),"signature":STANDARD.encode(signature.as_ref())}).to_string());
    assert!(matches!(
        lab.inspect().unwrap().report().header.provenance.signature,
        Signature::SelfDeclared(_)
    ));
    let checked = lab
        .stage()
        .inspect(&lab.db.budget(), &Privacy::default(), Some(&key))
        .unwrap();
    assert!(matches!(
        checked.report().header.provenance.signature,
        Signature::Verified(_)
    ));
    assert!(
        lab.stage()
            .inspect(&lab.db.budget(), &Privacy::default(), Some(&[0; 32]))
            .is_err()
    );
    lab.skills("changed");
    assert!(lab.inspect().is_err());
    fs::remove_file(lab.dir.join("antigem.signature.json")).unwrap();
    lab.write("extra.txt", "password=unselected-sensitive-field");
    let mut other = lab.inspect().unwrap();
    assert!(matches!(
        lab.lib.stage(&id("other"), &mut other),
        Err(Error::Denied)
    ));
    for file in fs::read_dir(&lab.state).unwrap() {
        let bytes = fs::read(file.unwrap().path()).unwrap();
        let marker = b"unselected-sensitive-field";
        assert!(!bytes.windows(marker.len()).any(|w| w == marker))
    }
}
#[test]
fn collisions_reserved_commands_and_vendor_overlay() {
    let lab = Lab::new();
    lab.write("plugin.json",r#"{"name":"mixed","$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json"}"#);
    lab.write("commands/btw.md", "shadow");
    lab.write("commands/other.md", "! execute");
    lab.write("com.google.antigravity/rules/note.md", "A suggestion");
    lab.write(".codex-plugin/plugin.json", r#"{"name":"different"}"#);
    let mut doc = lab.inspect().unwrap();
    let formats = &doc.report().header.formats;
    for name in [Format::Portable, Format::Antigravity, Format::Codex] {
        assert!(formats.contains(&name))
    }
    assert!(!doc.report().header.conflicts.is_empty());
    for key in ["command:btw", "command:other"] {
        assert_eq!(doc.report().components[key].level, Level::Unsupported)
    }
    let staged = lab.lib.stage(&id("test"), &mut doc).unwrap();
    assert_eq!(
        lab.lib.activate(&id("test"), &staged.digest, 0, &[], false),
        Err(Error::RequestConflict)
    );
}
#[test]
fn command_comments_and_per_skill_discovery_optout() {
    let lab = Lab::new();
    lab.write(
        "opencode.jsonc",
        r#"{
        // Data only
        "command":{"check":{"template":"read https://example.invalid/first",},},
        /* Never activate it */ "plugin":["unsupported"],
    }"#,
    );
    lab.write(
        "skills/private/SKILL.md",
        "---\nname: private\ndescription: local\ndisable-model-invocation: true\n---\nManual only",
    );
    let alias = id("test");
    let mut doc = lab.inspect().unwrap();
    assert_eq!(
        doc.report().components["command:check"].level,
        Level::Converted
    );
    let review = lab.lib.stage(&alias, &mut doc).unwrap();
    let active = lab
        .lib
        .activate(
            &alias,
            &review.digest,
            0,
            &["command:check".into(), "skill:private".into()],
            false,
        )
        .unwrap();
    let choice = Consent::Text {
        discover: true,
        references: Default::default(),
    };
    assert_eq!(
        lab.lib.enable(
            &alias,
            &review.digest,
            "skill:private",
            active,
            choice.clone()
        ),
        Err(Error::Denied)
    );
    lab.lib
        .enable(&alias, &review.digest, "command:check", active, choice)
        .unwrap();
    let command = lab.lib.search("check", None, true).unwrap().hits.remove(0);
    let text = lab.lib.load(&command.ticket, None, true).unwrap();
    assert!(text.contains("https://example.invalid/first"));
    assert!(!text.contains("unsupported"));
}

#[test]
fn previous_manifest_converts_to_typed_components_without_grants() {
    let lab = Lab::new();
    lab.skills("one");
    lab.write("antigem-plugin.json",json!({"schema_version":1,"name":"previous","hook_files":["./gate.json"],"skill_dirs":["./skills"]}).to_string());
    lab.write("gate.json",r#"{"name":"stopper","definition":{"id":"deny","event":"pre_tool","priority":2,"when":{"tool":"apply_patch"},"action":{"kind":"deny"}}}"#);
    let mut input = parse_local(&lab.dir);
    input.skill = Some("build".into());
    let mut inspected = Stage::local(&lab.db, input)
        .unwrap()
        .inspect(&lab.db.budget(), &Privacy::default(), None)
        .unwrap();
    assert_eq!(inspected.report().requested_selection, vec!["skill:build"]);
    assert_eq!(
        inspected.report().components["hook:stopper"].level,
        Level::Native
    );
    assert!(
        inspected
            .report()
            .header
            .warnings
            .iter()
            .any(|v| v.contains("v1 to v2"))
    );
    let staged = lab.lib.stage(&id("test"), &mut inspected).unwrap();
    lab.lib
        .activate(
            &id("test"),
            &staged.digest,
            0,
            &["hook:stopper".into()],
            false,
        )
        .unwrap();
    assert!(lab.lib.integrations().unwrap().hooks.is_empty());
    lab.write(
        "antigem-plugin.json",
        r#"{"schema_version":2,"name":"test","grants":{"all":true}}"#,
    );
    assert!(matches!(lab.inspect(), Err(Error::Denied)));
}
fn parse_local(dir: &std::path::Path) -> Source {
    Source::parse(dir.to_str().unwrap(), Target::Agent).unwrap()
}
