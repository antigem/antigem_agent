use super::*;
use antigem_native::{program, workspace::Workspace};
use rustix::fs::{self, Mode, OFlags, ResolveFlags};
use std::{
    fs::File,
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub id: ProfileId,
    pub revision: u64,
    pub host: HostId,
    pub provider: ProviderId,
    pub account: AccountId,
    pub executable: String,
    pub sha256: String,
    pub arguments: Vec<String>,
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub authentication: Option<String>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub permissions: bool,
    #[serde(default)]
    pub files: BTreeSet<String>,
    #[serde(default)]
    pub form: bool,
    #[serde(default)]
    pub servers: BTreeMap<RequestId, Server>,
    #[serde(default = "timeout")]
    pub timeout_ms: u64,
}
fn timeout() -> u64 {
    120000
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Server {
    Http {
        url: String,
    },
    Stdio {
        command: String,
        sha256: String,
        args: Vec<String>,
    },
}
impl Server {
    pub(super) fn wire(&self, name: &RequestId) -> Result<Value> {
        match self {
            Self::Http { url } => {
                let uri = antigem_providers::plan::destination(url)?;
                if uri.query().is_some() {
                    return Err(Error::Denied);
                }
                Ok(json!({"name":name,"type":"http","url":url,"headers":[]}))
            }
            Self::Stdio {
                command,
                sha256,
                args,
            } => {
                validate_args(args)?;
                program::pin(command, sha256)?;
                Ok(json!({"name":name,"command":command,"args":args,"env":[]}))
            }
        }
    }
}
fn validate_args(args: &[String]) -> Result<()> {
    if args.len() > 64
        || args.iter().any(|s| {
            s.len() > 4096
                || s.chars().any(char::is_control)
                || [
                    "--token",
                    "--password",
                    "--api-key",
                    "--access-token",
                    "--secret",
                    "--auth-token",
                    "--authorization",
                ]
                .iter()
                .any(|flag| {
                    s.split('=')
                        .next()
                        .is_some_and(|name| name.eq_ignore_ascii_case(flag))
                })
        })
    {
        return Err(Error::Denied);
    }
    Ok(())
}
impl Profile {
    pub fn load(path: &Path, root: &Path) -> Result<Self> {
        let real = path.canonicalize().map_err(|_| Error::Unavailable)?;
        if real.starts_with(root.canonicalize().map_err(|_| Error::Unavailable)?) {
            return Err(Error::Denied);
        }
        let f = File::options()
            .read(true)
            .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
            .open(path)
            .map_err(|_| Error::Unavailable)?;
        let m = f.metadata().map_err(|_| Error::Storage)?;
        if m.mode() & 0o077 != 0
            || !m.is_file()
            || m.uid() != rustix::process::geteuid().as_raw()
            || m.nlink() != 1
        {
            return Err(Error::Denied);
        }
        let mut buf = Vec::new();
        f.take(MAX_MESSAGE as u64 + 1)
            .read_to_end(&mut buf)
            .map_err(|_| Error::Storage)?;
        let v = antigem_providers::json::parse(&buf)?;
        serde_json::from_value(v).map_err(|_| Error::InvalidMessage)
    }
    pub fn review(
        &self,
        root: &Path,
        host: &HostId,
        selected: BTreeSet<RequestId>,
        guard: &Privacy,
    ) -> Result<Launch> {
        if self.disabled
            || &self.host != host
            || self.revision == 0
            || !root.is_absolute()
            || root.parent().is_none()
            || !(100..=1_800_000).contains(&self.timeout_ms)
            || self.environment.len() > 32
            || self.servers.len() > 16
            || self.files.len() > 64
            || self
                .files
                .iter()
                .any(|p| !safe(p, 2048) || p.split('/').any(|s| matches!(s, "" | "." | "..")))
            || self
                .model
                .iter()
                .chain(self.authentication.iter())
                .any(|s| !safe(s, 256))
        {
            return Err(Error::Denied);
        }
        validate_args(&self.arguments)?;
        if root.canonicalize().map_err(|_| Error::Denied)? != root
            || self.executable.chars().any(char::is_control)
        {
            return Err(Error::Denied);
        }
        for (key, val) in &self.environment {
            if !key.starts_with("ACP_")
                || key.len() > 64
                || !key
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                || ["TOKEN", "KEY", "SECRET", "PASS", "AUTH", "CREDENTIAL"]
                    .iter()
                    .any(|s| key.contains(s))
                || !safe(val, 4096)
            {
                return Err(Error::Denied);
            }
        }
        let workspace = Workspace::identity(root)?;
        let cwd = root
            .to_str()
            .filter(|s| safe(s, 4096))
            .ok_or(Error::Denied)?
            .to_owned();
        let directory = File::from(
            fs::openat2(
                fs::CWD,
                root,
                OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::RDONLY,
                Mode::empty(),
                ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_MAGICLINKS,
            )
            .map_err(|_| Error::Denied)?,
        );
        let executable = program::pin(&self.executable, &self.sha256)?;
        let mut servers = vec![];
        for id in &selected {
            servers.push(self.servers.get(id).ok_or(Error::Denied)?.wire(id)?);
        }
        let mut config = self.clone();
        config.servers.retain(|k, _| selected.contains(k));
        let review = json!({"profile":config,"cwd":cwd,"workspace":workspace,
            "trust":"External executable with this OS user's access. It can use files, network, processes and its own account outside mediated permissions. No sandbox or enforceable bill limit.",
            "environment":"Only the listed environment is supplied. No inherited credentials."});
        guard.validate_json(&review)?;
        let preview =
            String::from_utf8(bounded_json(&review, 65536)?).map_err(|_| Error::InvalidMessage)?;
        let stamp = digest(&review)?;
        let _lease =
            Budget::process().reserve(Kind::Cache, None, (preview.len() * 5 + 8192) as u64)?;
        let launch = Launch {
            profile: config,
            cwd,
            workspace,
            servers,
            executable,
            directory,
            stamp,
            preview,
            guard: guard.clone(),
            _lease,
        };
        Ok(launch)
    }
}
pub struct Launch {
    pub(super) profile: Profile,
    pub(super) cwd: String,
    pub(super) workspace: WorkspaceId,
    pub(super) servers: Vec<Value>,
    pub(super) executable: File,
    pub(super) directory: File,
    pub(super) stamp: String,
    preview: String,
    pub(super) guard: Privacy,
    _lease: Lease,
}
impl Launch {
    pub fn preview(&self) -> &str {
        &self.preview
    }
    pub fn stamp(&self) -> &str {
        &self.stamp
    }
    pub(super) fn recheck(&self) -> Result<()> {
        let now = Workspace::identity(Path::new(&self.cwd))?;
        let dir = Workspace::directory_identity(&self.directory)?;
        let exe = self.executable.metadata().map_err(|_| Error::Storage)?;
        let fresh = program::pin(&self.profile.executable, &self.profile.sha256)?
            .metadata()
            .map_err(|_| Error::Storage)?;
        if now != self.workspace
            || dir != now
            || (exe.dev(), exe.ino()) != (fresh.dev(), fresh.ino())
        {
            return Err(Error::RevisionConflict);
        }
        Ok(())
    }
}

/// Metadata only. A distribution record never becomes a program or install request.
#[derive(Debug, Serialize)]
pub struct Listing {
    pub id: String,
    pub name: String,
    pub version: String,
    pub formats: Vec<String>,
}
pub fn discover(data: &[u8]) -> Result<Vec<Listing>> {
    let value = antigem_providers::json::parse(data)?;
    let entries = value["agents"].as_array().ok_or(Error::InvalidMessage)?;
    if entries.len() > 512 {
        return Err(Error::TooLarge);
    }
    let mut ids = BTreeSet::new();
    let mut out = vec![];
    for item in entries {
        let id = field(item, "id", 128)?;
        if !ids.insert(id) {
            return Err(Error::RequestConflict);
        }
        let name = field(item, "name", 256)?;
        let version = field(item, "version", 128)?;
        let formats = ["binary", "npx", "uvx"]
            .into_iter()
            .filter(|k| item["distribution"].get(*k).is_some())
            .map(str::to_owned)
            .collect();
        out.push(Listing {
            id: id.into(),
            name: name.into(),
            version: version.into(),
            formats,
        });
    }
    Privacy::default().validate_json(&json!(out))?;
    encode(&out)?;
    Ok(out)
}
