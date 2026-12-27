//! A report is built from the staged data, never by evaluating the package.
//! Conversion produces inert, revision-scoped input to a host gate.
use super::*;
use crate::{
    archive::Stage,
    source::{Origin, Source, Target, relative},
};
use antigem_mcp::Server;
use antigem_native::policy::{Action, Hook, Policy};
use antigem_providers::plan::Profile;
use base64::{Engine, engine::general_purpose::STANDARD};
mod layout;
pub mod market;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    AgentSkills,
    AntiGem,
    Claude,
    ClaudeMarketplace,
    Antigravity,
    Portable,
    Codex,
    CodexMarketplace,
    OpenCode,
    Pi,
    AppExtension,
    Unknown,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Native,
    Converted,
    HostRequired,
    Unsupported,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum ComponentKind {
    Skill,
    Command,
    Prompt,
    Rule,
    Role,
    Hook,
    Mcp,
    Tool,
    Workflow,
    Provider,
    Runtime,
    Marketplace,
    Asset,
    Reference,
}
impl ComponentKind {
    pub fn text(self) -> bool {
        matches!(
            self,
            Self::Skill | Self::Command | Self::Prompt | Self::Rule
        )
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    pub package: RequestId,
    pub version: String,
    #[serde(default)]
    pub optional: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Component {
    pub id: String,
    pub name: String,
    pub description: String,
    pub kind: ComponentKind,
    pub level: Level,
    pub format: Format,
    pub path: String,
    pub digest: String,
    pub requested: Vec<String>,
    pub domains: BTreeSet<String>,
    pub credentials: BTreeSet<String>,
    pub runtime: Option<String>,
    pub warnings: Vec<String>,
    pub dependencies: Vec<Dependency>,
    pub definition: Option<Value>,
}
impl Component {
    pub fn available(&self) -> bool {
        matches!(self.level, Level::Native | Level::Converted)
    }
    pub fn qualified(&self, alias: &RequestId, package: &str) -> String {
        format!("{}/{package}/{}", alias.as_str(), self.id)
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Provenance {
    pub origin: String,
    pub revision: String,
    pub digest: String,
    pub requested_ref: Option<String>,
    pub subpath: String,
    pub signature: Signature,
    pub parent: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Signature {
    Absent,
    SelfDeclared(String),
    Verified(String),
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Header {
    pub schema: u16,
    pub name: String,
    pub version: Option<String>,
    pub author: Option<String>,
    pub license: Option<String>,
    pub formats: BTreeSet<Format>,
    pub provenance: Provenance,
    pub target: Target,
    pub files: usize,
    pub bytes: u64,
    pub warnings: Vec<String>,
    pub conflicts: Vec<String>,
    pub dependencies: Vec<Dependency>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Report {
    pub requested_selection: Vec<String>,
    pub header: Header,
    pub components: BTreeMap<String, Component>,
    pub marketplaces: BTreeMap<String, market::Entry>,
}
pub struct Inspected {
    pub(crate) stage: Stage,
    pub(crate) report: Report,
    _lease: Lease,
}
impl Inspected {
    pub fn report(&self) -> &Report {
        &self.report
    }
    pub fn document(&mut self, path: &str, guard: &Privacy) -> Result<String> {
        self.stage.document(path, guard)
    }
    pub fn files(&self) -> impl Iterator<Item = &archive::Entry> {
        self.stage.entries()
    }
}
pub(crate) fn slug(name: &str) -> bool {
    (1..=64).contains(&name.chars().count())
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
        && name
            .chars()
            .all(|c| c == '-' || c.is_alphanumeric() && !c.is_uppercase())
}
fn identifier(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !name.contains("..")
}
fn signature(stage: &mut Stage, trusted: Option<&[u8; 32]>) -> Result<Signature> {
    let path = "antigem.signature.json";
    if !stage.files.contains_key(path) {
        if trusted.is_some() {
            return Err(Error::Denied);
        }
        return Ok(Signature::Absent);
    }
    let manifest = antigem_providers::json::parse(&stage.read(path, 2048)?)?;
    if manifest["algorithm"] != "Ed25519" {
        return Err(Error::Unsupported);
    }
    let read = |key: &str| {
        STANDARD
            .decode(manifest[key].as_str().ok_or(Error::InvalidMessage)?)
            .map_err(|_| Error::InvalidMessage)
    };
    let key = read("publicKey")?;
    let signature = read("signature")?;
    if key.len() != 32 || signature.len() != 64 || trusted.is_some_and(|k| k.as_slice() != key) {
        return Err(Error::Denied);
    }
    let mut digest = Sha256::new();
    digest.update(b"AntiGem package content v1\0");
    for entry in stage.entries().filter(|e| e.path != path) {
        digest.update(encode(entry)?)
    }
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &key)
        .verify(&digest.finalize(), &signature)
        .map_err(|_| Error::Denied)?;
    Ok(if trusted.is_some() {
        Signature::Verified(hash(key))
    } else {
        Signature::SelfDeclared(hash(key))
    })
}
struct Inspector<'a> {
    overlay: Option<market::Entry>,
    stage: &'a mut Stage,
    guard: &'a Privacy,
    report: Report,
    referenced: BTreeMap<String, (ComponentKind, Format)>,
    format: Format,
    remaining: usize,
}
impl Stage {
    pub fn inspect(
        self,
        pool: &Budget,
        privacy: &Privacy,
        trusted: Option<&[u8; 32]>,
    ) -> Result<Inspected> {
        self.inspect_with(pool, privacy, trusted, None)
    }
    pub(crate) fn inspect_with(
        mut self,
        pool: &Budget,
        privacy: &Privacy,
        trusted: Option<&[u8; 32]>,
        overlay: Option<(market::Entry, String)>,
    ) -> Result<Inspected> {
        let _lease = pool.reserve(Kind::Cache, None, 6 * MIB)?;
        let signature = signature(&mut self, trusted)?;
        let (requested_ref, subpath) = match &self.source.origin {
            Origin::GitHub {
                reference, subpath, ..
            } => (Some(reference.clone()), subpath.clone()),
            _ => (None, String::new()),
        };
        let header = Header {
            schema: LAYOUT_REVISION,
            name: "package".into(),
            version: None,
            author: None,
            license: None,
            formats: BTreeSet::new(),
            provenance: Provenance {
                origin: self.source.canonical(),
                revision: self.revision.clone(),
                digest: self.digest.clone(),
                requested_ref,
                subpath,
                signature,
                parent: overlay.as_ref().map(|(_, v)| v.clone()),
            },
            target: self.source.target,
            files: self.files.len(),
            bytes: self.total(),
            warnings: vec![],
            conflicts: vec![],
            dependencies: vec![],
        };
        let mut inspector = Inspector {
            overlay: overlay.map(|v| v.0),
            stage: &mut self,
            guard: privacy,
            report: Report {
                requested_selection: vec![],
                header,
                components: BTreeMap::new(),
                marketplaces: BTreeMap::new(),
            },
            referenced: BTreeMap::new(),
            format: Format::Unknown,
            remaining: 2 * MIB as usize,
        };
        inspector.discover()?;
        let mut report = inspector.report;
        if let Some(name) = &self.source.skill {
            let selected = report
                .components
                .values()
                .find(|item| item.kind == ComponentKind::Skill && &item.name == name)
                .ok_or(Error::Unavailable)?;
            report.requested_selection.push(selected.id.clone());
        }
        if report.components.is_empty() && report.marketplaces.is_empty() {
            return Err(Error::Unsupported);
        }
        bounded_json(&report.header, 65536)?;
        Ok(Inspected {
            stage: self,
            report,
            _lease,
        })
    }
}
