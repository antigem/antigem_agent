use super::*;
use antigem_providers::editor::{Auth, Patch};
use std::{
    fs,
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    sync::Arc,
};
use zeroize::Zeroizing;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub name: String,
    pub profile: Profile,
    #[serde(default)]
    pub reasoning: BTreeMap<RequestId, Vec<Patch>>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Terminal {
    pub executable: String,
    pub arguments: Vec<String>,
    #[serde(default = "terminal_timeout")]
    pub timeout_ms: u64,
}
fn terminal_timeout() -> u64 {
    30000
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Services {
    pub client_read: bool,
    pub client_write: bool,
    pub ask_user: bool,
    pub terminals: BTreeMap<RequestId, Terminal>,
    pub system_prompt: bool,
    pub override_prompt: bool,
    pub delete: bool,
    pub fork: bool,
    pub inspector: bool,
    pub side: bool,
    pub agent_control: bool,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub id: RequestId,
    pub models: BTreeMap<RequestId, Model>,
    pub default_model: RequestId,
    #[serde(default)]
    pub policy: Policy,
    #[serde(default)]
    pub services: Services,
    #[serde(default = "requests")]
    pub max_requests: u16,
    #[serde(default = "sessions")]
    pub max_sessions: u16,
    #[serde(default = "ttl")]
    pub auth_ttl_ms: u64,
    #[serde(default = "approval")]
    pub approval_ms: u64,
    #[serde(default)]
    pub require_login: bool,
    #[cfg(feature = "media")]
    #[serde(default)]
    pub images: Option<Images>,
    #[cfg(feature = "mcp")]
    #[serde(default)]
    pub servers: Vec<antigem_mcp::Server>,
    #[cfg(feature = "delegation")]
    #[serde(default)]
    pub agents: Option<antigem_agents::Config>,
}
fn requests() -> u16 {
    16
}
fn sessions() -> u16 {
    4
}
fn ttl() -> u64 {
    3600000
}
fn approval() -> u64 {
    60000
}
#[cfg(feature = "media")]
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Images {
    pub profile: antigem_media::request::ImageProfile,
    pub vision: Option<String>,
}
fn private_file(path: &Path, max: usize) -> Result<Zeroizing<Vec<u8>>> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(path)
        .map_err(|_| Error::Unavailable)?;
    let m = file.metadata().map_err(|_| Error::Storage)?;
    if !m.is_file()
        || m.mode() & 0o077 != 0
        || m.uid() != rustix::process::geteuid().as_raw()
        || m.nlink() != 1
        || m.len() > max as u64
    {
        return Err(Error::Denied);
    }
    let mut raw = Zeroizing::new(vec![]);
    file.take(max as u64 + 1)
        .read_to_end(&mut raw)
        .map_err(|_| Error::Storage)?;
    if raw.len() > max {
        return Err(Error::TooLarge);
    }
    Ok(raw)
}
impl Config {
    pub fn load(path: &Path, root: &Path) -> Result<Self> {
        if path
            .canonicalize()
            .map_err(|_| Error::Unavailable)?
            .starts_with(root.canonicalize().map_err(|_| Error::Unavailable)?)
        {
            return Err(Error::Denied);
        }
        let value = antigem_providers::json::parse(&private_file(path, MAX_MESSAGE)?)?;
        let settings: Self = serde_json::from_value(value).map_err(|_| Error::InvalidMessage)?;
        settings.validate()?;
        Ok(settings)
    }
    pub fn validate(&self) -> Result<()> {
        let p = &self
            .models
            .get(&self.default_model)
            .ok_or(Error::InvalidMessage)?
            .profile;
        if self.models.len() > 32
            || !(1..=128).contains(&self.max_requests)
            || !(1..=32).contains(&self.max_sessions)
            || !(1..=86400000).contains(&self.auth_ttl_ms)
            || !(10..=300000).contains(&self.approval_ms)
            || self.services.terminals.len() > 32
            || self.services.client_write && !self.services.client_read
            || self.services.override_prompt && !self.services.system_prompt
        {
            return Err(Error::InvalidMessage);
        }
        let guard = Privacy::default();
        guard.validate_json(&serde_json::to_value(self).map_err(|_| Error::Protocol)?)?;
        encode(self)?;
        self.policy.validate(&guard)?;
        for model in self.models.values() {
            let q = &model.profile;
            q.validate()?;
            if q.route.preview_only
                || q.route.operation != OperationKind::Chat
                || q.route.dialect == Dialect::Embeddings
                || p.id != q.id
                || q.provider != p.provider
                || q.account != p.account
                || q.preset != p.preset
                || model.name.trim().is_empty()
                || model.name.len() > 256
                || model.reasoning.len() > 16
            {
                return Err(Error::WrongBinding);
            }
            for (id, patches) in &model.reasoning {
                if id.as_str() == "default" || patches.is_empty() || patches.len() > 32 {
                    return Err(Error::InvalidMessage);
                }
                let mut profile = q.clone();
                profile.route.overlays.extend(patches.clone());
                profile.validate()?;
            }
        }
        for entry in self.services.terminals.values() {
            if !Path::new(&entry.executable).is_absolute()
                || entry.executable.len() > 1024
                || entry.executable.chars().any(char::is_control)
                || entry.arguments.len() > 64
                || entry
                    .arguments
                    .iter()
                    .any(|v| v.len() > 4096 || v.chars().any(char::is_control))
                || !(10..=300000).contains(&entry.timeout_ms)
            {
                return Err(Error::InvalidMessage);
            }
        }
        #[cfg(feature = "media")]
        if let Some(images) = &self.images {
            use antigem_media::request::Action;
            if images.profile.models.is_empty() || images.profile.models.len() > 16 {
                return Err(Error::Unsupported);
            }
            if images.vision.as_ref().is_some_and(|id| {
                !images
                    .profile
                    .models
                    .iter()
                    .any(|m| &m.id == id && m.actions.contains(&Action::Vision))
            }) {
                return Err(Error::InvalidMessage);
            }
            let mut models = BTreeSet::new();
            for model in &images.profile.models {
                if !models.insert(&model.id) {
                    return Err(Error::RequestConflict);
                }
                for op in &model.actions {
                    use antigem_media::request::Format;
                    let supported = match images.profile.format {
                        Format::Images => *op != Action::Vision,
                        Format::ChatVision => *op == Action::Vision,
                        Format::Async | Format::Hosted => *op == Action::Generate,
                        Format::Gemini => true,
                    };
                    if !supported {
                        return Err(Error::Unsupported);
                    }
                    images
                        .profile
                        .transport(&model.id, op.operation())?
                        .validate()?;
                }
            }
        }
        #[cfg(feature = "mcp")]
        {
            let mut ids = BTreeSet::new();
            if self.servers.len() > 16 {
                return Err(Error::Budget);
            }
            for s in &self.servers {
                s.validate(&guard)?;
                if !ids.insert(&s.id) {
                    return Err(Error::RequestConflict);
                }
            }
        }
        #[cfg(feature = "delegation")]
        if let Some(c) = &self.agents {
            c.validate(&guard)?
        }
        Ok(())
    }
    pub fn default_profile(&self) -> &Profile {
        &self.models[&self.default_model].profile
    }
    pub fn needs_auth(&self) -> bool {
        if self.require_login || self.models.values().any(|m| m.profile.credential.is_some()) {
            return true;
        }
        #[cfg(feature = "media")]
        if self
            .images
            .as_ref()
            .is_some_and(|i| i.profile.credential.is_some())
        {
            return true;
        }
        #[cfg(feature = "mcp")]
        if self
            .servers
            .iter()
            .any(|s| s.connect != antigem_mcp::Connect::Disabled && s.endpoint.requires_secret())
        {
            return true;
        }
        #[cfg(feature = "delegation")]
        if self.agents.as_ref().is_some_and(|a|a.targets.values().any(|t|!t.disabled&&matches!(&t.backend,antigem_agents::Backend::Api{profile} if profile.credential.is_some()))){return true}
        false
    }
}

pub trait Credentials {
    fn read(&self, id: &CredentialId) -> Result<Zeroizing<String>>;
}
pub struct Files(pub PathBuf);
impl Credentials for Files {
    fn read(&self, id: &CredentialId) -> Result<Zeroizing<String>> {
        let bytes = private_file(&self.0.join(format!("credential-{}", id.as_str())), 8193)
            .map_err(|_| Error::Authentication)?;
        let value = std::str::from_utf8(&bytes).map_err(|_| Error::Authentication)?;
        let value = value.strip_suffix('\n').unwrap_or(value);
        if value.is_empty() || value.len() > 8192 || value.chars().any(char::is_control) {
            return Err(Error::Authentication);
        }
        Ok(Zeroizing::new(value.to_owned()))
    }
}
pub(super) struct Authenticated {
    pub privacy: Privacy,
    pub expires: Option<tokio::time::Instant>,
    pub generation: u64,
    pub clients: BTreeMap<RequestId, Rc<Client>>,
    keys: BTreeMap<CredentialId, Zeroizing<String>>,
}
impl Credentials for Authenticated {
    fn read(&self, id: &CredentialId) -> Result<Zeroizing<String>> {
        self.keys.get(id).cloned().ok_or(Error::Authentication)
    }
}
impl Config {
    pub fn credential_ids(&self) -> Result<BTreeSet<CredentialId>> {
        let ids = self
            .models
            .values()
            .filter_map(|m| m.profile.credential.clone())
            .collect::<BTreeSet<_>>();
        #[cfg(any(feature = "media", feature = "mcp", feature = "delegation"))]
        let mut ids = ids;
        #[cfg(feature = "media")]
        if let Some(i) = &self.images {
            ids.extend(i.profile.credential.clone())
        }
        #[cfg(feature = "mcp")]
        for s in &self.servers {
            if s.connect != antigem_mcp::Connect::Disabled && s.endpoint.requires_secret() {
                ids.insert(CredentialId::new(format!("mcp-{}", s.id.as_str()))?);
            }
        }
        #[cfg(feature = "delegation")]
        if let Some(cfg) = &self.agents {
            for t in cfg.targets.values().filter(|t| !t.disabled) {
                if let antigem_agents::Backend::Api { profile } = &t.backend {
                    ids.extend(profile.credential.clone())
                }
            }
        }
        if ids.len() > 48 {
            return Err(Error::Budget);
        }
        Ok(ids)
    }
}
impl Authenticated {
    pub fn provision(config: &Config, source: &dyn Credentials, generation: u64) -> Result<Self> {
        let mut auth = Self {
            clients: Default::default(),
            keys: BTreeMap::new(),
            privacy: Privacy::default(),
            generation,
            expires: config
                .needs_auth()
                .then(|| tokio::time::Instant::now() + Duration::from_millis(config.auth_ttl_ms)),
        };
        for key in config.credential_ids()? {
            let value = source.read(&key)?;
            auth.privacy.register(value.to_string())?;
            auth.keys.insert(key, value);
        }
        let mut vaults = BTreeMap::new();
        let mut guard = auth.privacy.clone();
        for (id, model) in &config.models {
            vaults.insert(
                id.clone(),
                vault(model.profile.scope()?, &auth, &mut guard)?,
            );
        }
        auth.privacy = guard;
        for (id, vault) in vaults {
            auth.clients.insert(
                id,
                Rc::new(Client::new(Arc::new(vault), auth.privacy.clone())),
            );
        }
        Ok(auth)
    }
    pub fn valid(&self) -> bool {
        self.expires
            .is_none_or(|end| tokio::time::Instant::now() < end)
    }
}
pub(super) fn vault(
    scope: Option<antigem_providers::plan::Scope>,
    source: &dyn Credentials,
    privacy: &mut Privacy,
) -> Result<EphemeralVault> {
    let mut v = EphemeralVault::default();
    if let Some(scope) = scope {
        let secret = source.read(&scope.id)?;
        privacy.register(secret.to_string())?;
        if matches!(scope.auth, Auth::Aws { .. }) {
            for part in secret.split(':') {
                privacy.register(part.into())?
            }
        }
        v.set(scope, 1, secret.to_string())?;
    }
    Ok(v)
}
