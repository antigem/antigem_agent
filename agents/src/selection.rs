//! Pure selection. The host supplies actual provisioned capabilities and
//! trusted intent separately from model-written task data.
use super::*;
use antigem_providers::{
    editor::{self, OperationKind, Patch},
    plan::{Preset, Profile, Source, SourceKind},
};

pub type Id = RequestId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerKind {
    Acp,
    Native,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Backend {
    Api {
        profile: Box<Profile>,
    },
    #[cfg(feature = "media")]
    Image {
        profile: Box<antigem_media::request::ImageProfile>,
        model: String,
    },
    /// An external adapter is eligible only when the host also supplies its
    /// validated capabilities and an executor bound to this exact identity.
    Peer {
        protocol: PeerKind,
        profile: ProfileId,
        revision: u64,
        provider: ProviderId,
        account: AccountId,
        model: String,
        estimate_micros: Option<u64>,
    },
}

impl Backend {
    pub fn profile_id(&self) -> &ProfileId {
        match self {
            Self::Api { profile } => &profile.id,
            Self::Peer { profile, .. } => profile,
            #[cfg(feature = "media")]
            Self::Image { profile, .. } => &profile.id,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub backend: Backend,
    pub host: HostId,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub isolated_workspace: Option<Id>,
    #[serde(default)]
    pub bucket: Option<Id>,
    #[serde(default)]
    pub max_active: Option<u16>,
    #[serde(default)]
    pub max_micros: Option<u64>,
    #[serde(default)]
    pub latency_rank: u16,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Destination {
    pub host: HostId,
    pub workspace: WorkspaceId,
    pub provider: ProviderId,
    pub account: AccountId,
    pub endpoint: String,
    pub model: String,
    pub profile: ProfileId,
    pub revision: u64,
    pub credential_revision: Option<u64>,
    pub host_generation: u64,
    pub route_hash: String,
}
impl Destination {
    pub fn same_recipient(&self, other: &Self) -> bool {
        self.host == other.host
            && self.workspace == other.workspace
            && self.provider == other.provider
            && self.account == other.account
            && self.endpoint == other.endpoint
    }
    pub fn api(profile: &Profile, host: HostId, available: &Support) -> Result<Self> {
        profile.validate()?;
        Ok(Self {
            host,
            workspace: available.workspace.clone(),
            provider: profile.provider.clone(),
            account: profile.account.clone(),
            endpoint: profile.route.build_url(profile)?,
            model: profile.model.clone(),
            profile: profile.id.clone(),
            revision: profile.revision,
            credential_revision: available.credential_revision,
            host_generation: available.generation,
            route_hash: digest(profile)?,
        })
    }
}

/// Supplied by the execution host after checking access. Missing entries
/// mean unavailable. An ordinary role cannot manufacture these facts.
#[derive(Clone, Debug, Serialize)]
pub struct Support {
    policy: Option<String>,
    services: BTreeMap<Id, String>,
    pub generation: u64,
    pub workspace: WorkspaceId,
    pub credential_revision: Option<u64>,
    pub guarded: bool,
    pub tools: BTreeSet<String>,
    pub mcp: BTreeSet<Id>,
    pub process_servers: BTreeSet<Id>,
    pub writing_servers: BTreeSet<Id>,
    pub images: bool,
    pub isolation: Option<Id>,
    pub lineage: bool,
    pub remaining_micros: Option<u64>,
}
impl Support {
    pub fn policy(&mut self, policy: &impl Serialize) -> Result<()> {
        self.policy = Some(digest(policy)?);
        Ok(())
    }
    pub fn server(&mut self, id: &Id, definition: &impl Serialize) -> Result<()> {
        self.services.insert(id.clone(), digest(definition)?);
        self.mcp.insert(id.clone());
        Ok(())
    }
    pub fn local(workspace: WorkspaceId) -> Self {
        Self {
            generation: 1,
            policy: None,
            services: BTreeMap::new(),
            workspace,
            credential_revision: None,
            guarded: true,
            tools: Default::default(),
            mcp: Default::default(),
            process_servers: Default::default(),
            writing_servers: Default::default(),
            images: false,
            isolation: None,
            lineage: true,
            remaining_micros: None,
        }
    }
}
#[derive(Debug, Clone, Default, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Invocation {
    Off,
    #[default]
    Manual,
    Ask,
    Rules,
}
#[derive(Debug, Clone, Default, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Prefer {
    #[default]
    Order,
    Local,
    Price,
    Latency,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Selection {
    #[default]
    Disabled,
    Pinned {
        target: Id,
    },
    Inherit,
    AlwaysAsk,
    Pool {
        #[serde(default)]
        prefer: Prefer,
        #[serde(default)]
        allow_suggestion: bool,
    },
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    Review,
    AfterEdit,
    FileType(Id),
    Image,
    Phase(Id),
}
#[derive(Debug, Clone, Default, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Output {
    #[default]
    Text,
    Structured,
}
#[derive(Debug, Clone, Default, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Isolation {
    #[default]
    ReadOnly,
    Serialized,
    Worktree,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Role {
    pub revision: u64,
    pub name: String,
    pub purpose: String,
    pub instructions: Option<String>,
    pub source_ids: BTreeSet<String>,
    pub settings: Vec<Patch>,
    pub invocation: Invocation,
    pub triggers: BTreeSet<Trigger>,
    pub select: Selection,
    pub targets: Vec<Id>,
    pub tools: BTreeSet<String>,
    pub servers: BTreeSet<Id>,
    pub context_tokens: Option<u32>,
    pub history: bool,
    pub memory: bool,
    pub images: bool,
    pub isolation: Isolation,
    pub output: Output,
    pub children: BTreeSet<Id>,
    pub timeout_ms: u64,
    pub max_requests: u16,
    pub max_tools: u16,
    pub retries: u16,
    pub max_micros: Option<u64>,
    pub allow_unmediated: bool,
    pub package: Option<Import>,
    #[cfg(feature = "workflow")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workflow: Option<antigem_flow::Policy>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Import {
    pub qualified: String,
    pub digest: String,
    pub workspace: bool,
}
impl Default for Role {
    fn default() -> Self {
        Self {
            revision: 1,
            name: String::new(),
            purpose: String::new(),
            instructions: None,
            source_ids: Default::default(),
            settings: vec![],
            invocation: Invocation::Manual,
            triggers: Default::default(),
            select: Selection::Disabled,
            targets: vec![],
            tools: Default::default(),
            servers: Default::default(),
            context_tokens: None,
            history: false,
            memory: false,
            images: false,
            isolation: Isolation::ReadOnly,
            output: Output::Text,
            children: Default::default(),
            timeout_ms: 600000,
            max_requests: 4,
            max_tools: 8,
            retries: 1,
            max_micros: None,
            allow_unmediated: false,
            package: None,
            #[cfg(feature = "workflow")]
            workflow: None,
        }
    }
}
impl Role {
    pub fn has_workflow(&self) -> bool {
        #[cfg(feature = "workflow")]
        {
            self.workflow
                .as_ref()
                .is_some_and(|w| w.mode != antigem_flow::Mode::Native)
        }
        #[cfg(not(feature = "workflow"))]
        {
            false
        }
    }
    pub fn permits_tool(&self, name: &str) -> bool {
        self.tools.contains(name)
            || name == "execute_workflow" && self.has_workflow()
            || !self.servers.is_empty()
                && (name.starts_with("mcp_")
                    || matches!(
                        name,
                        "search_tools" | "call_tool" | "describe_tools" | "antigem_tool_search"
                    ))
    }
    pub fn enabled(&self) -> bool {
        self.invocation != Invocation::Off && self.select != Selection::Disabled
    }
    /// Restrict an existing profile. No main transcript, system sources or
    /// credential values are copied from the caller.
    pub fn profile(&self, target: &Target) -> Result<Profile> {
        let Backend::Api { profile } = &target.backend else {
            return Err(Error::Unsupported);
        };
        let mut p = profile.as_ref().clone();
        if !matches!(
            p.route.operation,
            OperationKind::Chat | OperationKind::Child
        ) || p.route.preview_only
            || p.route.dialect == editor::Dialect::Embeddings
        {
            return Err(Error::Unsupported);
        }
        p.route.operation = OperationKind::Child;
        p.route.overlays.extend(self.settings.iter().cloned());
        if let Some(tokens) = self.context_tokens {
            p.context_tokens = p.context_tokens.min(tokens)
        }
        p.sources
            .retain(|s| s.enabled && self.source_ids.contains(&s.id));
        if self
            .source_ids
            .iter()
            .any(|id| !p.sources.iter().any(|s| s.id == *id && s.text.is_some()))
        {
            return Err(Error::Unavailable);
        }
        if let Some(text) = &self.instructions {
            p.sources.push(Source {
                id: "child-role".into(),
                kind: SourceKind::Guidance,
                revision: self.revision,
                enabled: true,
                required: true,
                text: Some(text.clone()),
            });
        }
        if p.preset == Preset::Blank
            && (!p.sources.is_empty()
                || !self.tools.is_empty()
                || self.history
                || self.memory
                || self.package.is_some())
        {
            return Err(Error::Unsupported);
        }
        if (!self.servers.is_empty() || self.has_workflow()) && p.preset != Preset::Coding {
            return Err(Error::Unsupported);
        }
        if (!self.tools.is_empty() || !self.servers.is_empty() || self.has_workflow())
            && !p.route.dialect.caps().tools
            || self.isolation != Isolation::ReadOnly && p.preset != Preset::Coding
        {
            return Err(Error::Unsupported);
        }
        let (mut policy, _) = editor::resolve(&p, None)?;
        policy.max_retries = policy.max_retries.min(self.retries);
        p.recovery = policy;
        p.route.recovery_rules.clear();
        p.validate()?;
        Ok(p)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub currency: String,
    pub limit_micros: Option<u64>,
    pub interactive_reserve: u64,
    pub active: u16,
    pub fanout: u16,
    pub depth: u16,
    pub descendants: u16,
    pub timeout_ms: u64,
    pub max_attempts: u32,
    pub max_tools: u32,
    pub waiters: u16,
    pub allow_automatic: bool,
    pub spawning: bool,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            currency: "USD".into(),
            limit_micros: None,
            interactive_reserve: 0,
            active: 2,
            fanout: 4,
            depth: 1,
            descendants: 4,
            timeout_ms: 3600000,
            max_attempts: 64,
            max_tools: 64,
            waiters: 32,
            allow_automatic: false,
            spawning: true,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub revision: u64,
    #[serde(default)]
    pub limits: Limits,
    pub roles: BTreeMap<Id, Role>,
    pub targets: BTreeMap<Id, Target>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Context {
    pub messages: Vec<u64>,
    pub memories: BTreeMap<Id, u64>,
    /// Selected pixels refer to the parent's private artifact namespace.
    pub image: Option<ArtifactId>,
    pub mask: Option<ArtifactId>,
}
impl Context {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    pub nonce: RequestId,
    pub role: Id,
    pub text: String,
    #[serde(default)]
    pub preferred: Option<Id>,
    #[serde(default)]
    pub context: Context,
}
impl Assignment {
    pub fn task(nonce: RequestId, role: Id, text: String) -> Self {
        Self {
            nonce,
            role,
            text,
            preferred: None,
            context: Context::default(),
        }
    }
    fn validate(&self, guard: &Privacy) -> Result<()> {
        if self.text.trim().is_empty()
            || self.text.len() > 65536
            || self.context.messages.len() > 32
            || self.context.memories.len() > 32
            || self.context.mask.is_some() && self.context.image.is_none()
            || self.context.messages.contains(&0)
            || self.context.messages.windows(2).any(|n| n[0] >= n[1])
        {
            return Err(Error::InvalidMessage);
        }
        let head = self
            .text
            .split_whitespace()
            .next()
            .ok_or(Error::InvalidMessage)?;
        if head.starts_with("/btw")
            || matches!(
                head,
                "/approve" | "/agent" | "/agents" | "/account" | "/stop"
            )
        {
            return Err(Error::Denied);
        }
        guard.validate_json(&serde_json::to_value(self).map_err(|_| Error::InvalidMessage)?)?;
        Ok(())
    }
}
/// Created only by a trusted input adapter. There is deliberately no wire
/// deserializer that would let a tool submission claim an owner's selection.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Choice {
    pub target: Option<Id>,
    pub override_pin: bool,
}
impl Choice {
    pub fn mention(line: &str, nonce: RequestId) -> Result<(Assignment, Self)> {
        let (head, text) = line
            .strip_prefix('@')
            .and_then(|s| s.split_once(char::is_whitespace))
            .ok_or(Error::InvalidMessage)?;
        let (role, target) = match head.split_once('/') {
            None => (head, None),
            Some((name, route)) => (name, Some(Id::new(route)?)),
        };
        let task = Assignment::task(nonce, Id::new(role)?, text.trim().into());
        task.validate(&Privacy::default())?;
        Ok((
            task,
            Self {
                target,
                override_pin: false,
            },
        ))
    }
}
#[derive(Clone, Debug, Serialize)]
pub enum Intent {
    Picked(Choice),
    Owner(Choice),
    Model,
    Automatic(Trigger),
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Locked,
    Inherited,
    Ordered,
    Local,
    Price,
    Latency,
    Owner,
    Override,
    Suggestion,
    Ask,
    Unavailable,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Candidate {
    pub authority_hash: String,
    pub target: Id,
    pub destination: Destination,
    pub maximum_micros: Option<u64>,
    pub max_attempts: u16,
    pub bucket: String,
    pub isolated: Option<Id>,
    pub guarded: bool,
}
#[derive(Clone, Debug, Serialize)]
pub struct Resolution {
    pub role: Id,
    pub revision: u64,
    pub reason: Reason,
    pub selected: Option<Candidate>,
    pub eligible: Vec<Candidate>,
    pub exclusions: BTreeMap<Id, Error>,
    pub preferred: Option<Id>,
    pub confirmation: bool,
    pub transfer: bool,
}
pub struct Routing<'a> {
    pub support: &'a BTreeMap<Id, Support>,
    pub parent: Option<(&'a Id, &'a Destination)>,
    pub local: &'a HostId,
    pub workspace: &'a WorkspaceId,
    pub allowed: &'a BTreeSet<Id>,
    pub guard: &'a Privacy,
}
impl Config {
    pub fn validate(&self, guard: &Privacy) -> Result<()> {
        let l = &self.limits;
        if self.revision == 0
            || self.targets.len() > 64
            || self.roles.len() > 64
            || l.currency.len() != 3
            || !l.currency.bytes().all(|c| c.is_ascii_uppercase())
            || l.limit_micros.is_some_and(|n| n < l.interactive_reserve)
            || !(1..=32).contains(&l.active)
            || !(1..=256).contains(&l.fanout)
            || !(1..=8).contains(&l.depth)
            || !(1..=256).contains(&l.descendants)
            || !(1..=86400000).contains(&l.timeout_ms)
            || !(1..=65536).contains(&l.max_attempts)
            || l.max_tools > 65536
            || !(1..=256).contains(&l.waiters)
        {
            return Err(Error::InvalidMessage);
        }
        encode(self)?;
        guard.validate_json(&serde_json::to_value(self).map_err(|_| Error::InvalidMessage)?)?;
        for (id, r) in &self.roles {
            #[cfg(feature = "workflow")]
            if let Some(w) = &r.workflow {
                if r.has_workflow()
                    && (!w.tools.iter().all(|n| r.permits_tool(n))
                        || w.writes && r.isolation == Isolation::ReadOnly
                        || w.external && r.servers.is_empty()
                        || w.tools.is_empty())
                {
                    return Err(Error::Denied);
                }
                w.limits.validate()?;
            }
            if r.revision == 0
                || r.name.trim().is_empty()
                || r.name.len() > 128
                || r.purpose.len() > 2048
                || r.instructions.as_ref().is_some_and(|s| s.len() > 32768)
                || r.tools.len() > 64
                || r.tools.contains("execute_workflow")
                || r.children.is_empty()
                    && r.tools
                        .iter()
                        .any(|t| crate::tools::NAMES.contains(&t.as_str()))
                || r.servers.len() > 16
                || r.settings.len() > 64
                || r.targets.len() > 32
                || r.targets.iter().collect::<BTreeSet<_>>().len() != r.targets.len()
                || r.children
                    .iter()
                    .any(|child| child == id || !self.roles.contains_key(child))
                || !(1..=128).contains(&r.max_requests)
                || r.max_tools > 128
                || r.retries > 32
                || !(1..=86400000).contains(&r.timeout_ms)
                || r.isolation == Isolation::ReadOnly && r.tools.contains("apply_patch")
                || r.enabled()
                    && (r.targets.is_empty()
                        || r.targets.iter().any(|t| !self.targets.contains_key(t))
                        || matches!(&r.select,Selection::Pinned{target} if !r.targets.contains(target)))
            {
                return Err(Error::InvalidMessage);
            }
        }
        for target in self.targets.values() {
            if target.max_active.is_some_and(|n| n == 0 || n > 32) {
                return Err(Error::InvalidMessage);
            }
            match &target.backend {
                Backend::Api { profile } => {
                    profile.validate()?;
                }
                #[cfg(feature = "media")]
                Backend::Image { profile, model } => {
                    profile
                        .transport(model, OperationKind::Generation)?
                        .validate()?;
                }
                Backend::Peer {
                    revision, model, ..
                } if *revision == 0 || model.is_empty() || model.len() > 256 => {
                    return Err(Error::InvalidMessage);
                }
                _ => {}
            }
        }
        Ok(())
    }
    pub fn visible(&self, allowed: &BTreeSet<Id>) -> Vec<&Id> {
        self.roles
            .iter()
            .filter_map(|(i, r)| (r.enabled() && allowed.contains(i)).then_some(i))
            .collect()
    }
    pub fn suggestions(&self, allowed: &BTreeSet<Id>, trigger: &Trigger) -> Vec<&Id> {
        self.visible(allowed)
            .into_iter()
            .filter(|id| self.roles[*id].triggers.contains(trigger))
            .collect()
    }
    pub(crate) fn candidate(
        &self,
        id: &Id,
        r: &Role,
        ctx: &Context,
        b: &Routing<'_>,
    ) -> Result<Candidate> {
        let t = self.targets.get(id).ok_or(Error::Unavailable)?;
        if t.disabled {
            return Err(Error::Unavailable);
        }
        let s = b.support.get(id).ok_or(Error::Unavailable)?;
        if s.generation == 0
            || s.isolation != t.isolated_workspace
            || (r.isolation == Isolation::Worktree) != s.isolation.is_some()
            || s.isolation.is_none() && &s.workspace != b.workspace
            || !s.guarded && !r.allow_unmediated
            || !r.children.is_empty() && !s.lineage
        {
            return Err(Error::Denied);
        }
        if !s.process_servers.is_disjoint(&r.servers)
            && (!r.allow_unmediated
                || self.limits.limit_micros.is_some()
                || !r.children.is_empty()
                || !ctx.is_empty())
            || !s.writing_servers.is_disjoint(&r.servers) && r.isolation == Isolation::ReadOnly
        {
            return Err(Error::Denied);
        }
        if r.has_workflow() && !s.tools.contains("execute_workflow")
            || !s.tools.is_superset(&r.tools)
            || !s.mcp.is_superset(&r.servers)
            || r.images && !s.images
            || ctx.image.is_some() && !r.images
        {
            return Err(Error::Unsupported);
        }
        let (destination, maximum_micros, max_attempts, origin) = match &t.backend {
            Backend::Api { profile } => {
                if profile.credential.is_some() != s.credential_revision.is_some() {
                    return Err(Error::Authentication);
                }
                if ctx.image.is_some() {
                    return Err(Error::Unsupported);
                }
                let p = r.profile(t)?;
                let attempts = p.recovery.max_attempts();
                let quote = p
                    .route
                    .price
                    .as_ref()
                    .map(|price| {
                        if price.currency != self.limits.currency {
                            return Err(Error::Budget);
                        }
                        price.reserve(&p, attempts)
                    })
                    .transpose()?;
                if p.route
                    .cap_micros
                    .is_some_and(|n| quote.is_none_or(|q| q > n))
                {
                    return Err(Error::Budget);
                }
                let cost = quote
                    .map(|q| q.checked_mul(r.max_requests.into()).ok_or(Error::Budget))
                    .transpose()?;
                let uri = p.validate()?;
                let origin = format!(
                    "{}://{}",
                    uri.scheme_str().ok_or(Error::InvalidMessage)?,
                    uri.authority().ok_or(Error::InvalidMessage)?
                );
                (
                    Destination::api(profile, t.host.clone(), s)?,
                    cost,
                    attempts,
                    origin,
                )
            }
            #[cfg(feature = "media")]
            Backend::Image { profile, model } => {
                use antigem_media::request::Action;
                if !r.images
                    || !s.images
                    || r.max_requests != 1
                    || !r.tools.is_empty()
                    || !r.servers.is_empty()
                    || !ctx.memories.is_empty()
                    || !ctx.messages.is_empty()
                    || r.package.is_some()
                    || !r.settings.is_empty()
                    || !r.source_ids.is_empty()
                    || profile.currency != self.limits.currency
                    || profile.credential.is_some() != s.credential_revision.is_some()
                    || profile.recovery.max_retries > r.retries
                {
                    return Err(Error::Unsupported);
                }
                let action = if ctx.image.is_some() {
                    Action::Edit
                } else {
                    Action::Generate
                };
                let price = profile
                    .models
                    .iter()
                    .find(|m| m.id == *model && m.actions.contains(&action))
                    .ok_or(Error::Unsupported)?
                    .quote_micros;
                if price > profile.max_micros {
                    return Err(Error::Budget);
                }
                let api = profile.transport(model, action.operation())?;
                let uri = api.validate()?;
                let origin = format!(
                    "{}://{}",
                    uri.scheme_str().ok_or(Error::InvalidMessage)?,
                    uri.authority().ok_or(Error::InvalidMessage)?
                );
                let mut d = Destination::api(&api, t.host.clone(), s)?;
                d.route_hash = digest(&t.backend)?;
                (d, Some(price), profile.recovery.max_attempts(), origin)
            }
            Backend::Peer {
                protocol,
                profile,
                revision,
                provider,
                account,
                model,
                estimate_micros,
            } => {
                let endpoint = format!("{protocol:?}/{}", profile.as_str());
                let dest = Destination {
                    host: t.host.clone(),
                    workspace: s.workspace.clone(),
                    provider: provider.clone(),
                    account: account.clone(),
                    endpoint: endpoint.clone(),
                    model: model.clone(),
                    profile: profile.clone(),
                    revision: *revision,
                    credential_revision: s.credential_revision,
                    host_generation: s.generation,
                    route_hash: digest(&t.backend)?,
                };
                (dest, *estimate_micros, 1, endpoint)
            }
        };
        if [
            t.max_micros,
            r.max_micros,
            s.remaining_micros,
            self.limits.limit_micros,
        ]
        .into_iter()
        .flatten()
        .any(|lim| maximum_micros.is_none_or(|q| q > lim))
        {
            return Err(Error::Budget);
        }
        let bucket = digest((
            &destination.provider,
            origin,
            &destination.account,
            t.bucket.as_ref().unwrap_or(id),
        ))?;
        let services = r
            .servers
            .iter()
            .map(|id| (id, s.services.get(id)))
            .collect::<Vec<_>>();
        Ok(Candidate {
            authority_hash: digest((&s.policy, services, s.lineage))?,
            target: id.clone(),
            destination,
            maximum_micros,
            max_attempts,
            bucket,
            isolated: s.isolation.clone(),
            guarded: s.guarded && s.process_servers.is_disjoint(&r.servers),
        })
    }
    pub fn resolve(&self, a: &Assignment, intent: &Intent, b: &Routing<'_>) -> Result<Resolution> {
        if !self.limits.spawning || !b.allowed.contains(&a.role) {
            return Err(Error::Denied);
        }
        a.validate(b.guard)?;
        let r = self
            .roles
            .get(&a.role)
            .filter(|r| r.enabled())
            .ok_or(Error::Unavailable)?;
        if !r.history && !a.context.messages.is_empty()
            || !r.memory && !a.context.memories.is_empty()
        {
            return Err(Error::Denied);
        }
        let choice = match intent {
            Intent::Owner(c) => Some(c),
            Intent::Picked(c) if r.invocation != Invocation::Manual && a.context.is_empty() => {
                Some(c)
            }
            Intent::Model if r.invocation != Invocation::Manual && a.context.is_empty() => None,
            Intent::Automatic(t)
                if self.limits.allow_automatic
                    && r.invocation == Invocation::Rules
                    && r.triggers.contains(t)
                    && a.context.is_empty() =>
            {
                None
            }
            _ => return Err(Error::Denied),
        };
        let mut eligible = vec![];
        let mut exclusions = BTreeMap::new();
        for id in &r.targets {
            match self.candidate(id, r, &a.context, b) {
                Ok(c) => eligible.push(c),
                Err(e) => {
                    exclusions.insert(id.clone(), e);
                }
            }
        }
        let mut reason = Reason::Unavailable;
        let by_id = |target: &Id| eligible.iter().find(|c| c.target == *target);
        let pick = choice.and_then(|c| c.target.as_ref());
        let selected = match &r.select {
            Selection::Disabled => return Err(Error::Denied),
            Selection::Pinned { target } if pick.is_some_and(|p| p != target) => {
                if !choice.is_some_and(|c| c.override_pin) {
                    return Err(Error::Denied);
                }
                reason = Reason::Override;
                pick.and_then(by_id)
            }
            Selection::Pinned { target } => {
                reason = Reason::Locked;
                by_id(target)
            }
            Selection::AlwaysAsk if pick.is_none() => {
                reason = Reason::Ask;
                None
            }
            _ if pick.is_some() => {
                reason = Reason::Owner;
                pick.and_then(by_id)
            }
            Selection::AlwaysAsk => None,
            Selection::Inherit => {
                reason = Reason::Inherited;
                b.parent
                    .and_then(|(id, d)| by_id(id).filter(|c| &c.destination == d))
            }
            Selection::Pool {
                prefer,
                allow_suggestion,
            } => {
                let proposed = if *allow_suggestion {
                    a.preferred.as_ref().and_then(by_id)
                } else {
                    None
                };
                if proposed.is_some() {
                    reason = Reason::Suggestion;
                    proposed
                } else {
                    reason = match prefer {
                        Prefer::Order => Reason::Ordered,
                        Prefer::Local => Reason::Local,
                        Prefer::Price => Reason::Price,
                        Prefer::Latency => Reason::Latency,
                    };
                    eligible.iter().min_by_key(|c| match prefer {
                        Prefer::Order => 0,
                        Prefer::Local => u64::from(&c.destination.host != b.local),
                        Prefer::Price => c.maximum_micros.unwrap_or(u64::MAX),
                        Prefer::Latency => self.targets[&c.target].latency_rank.into(),
                    })
                }
            }
        }
        .cloned();
        if selected.is_none() && reason != Reason::Ask {
            reason = Reason::Unavailable
        }
        let transfer = selected.as_ref().is_some_and(|c| {
            b.parent
                .is_none_or(|(_, d)| !d.same_recipient(&c.destination))
        });
        let confirmation = !matches!(intent, Intent::Automatic(_))
            || r.select == Selection::AlwaysAsk
            || transfer
            || selected.as_ref().is_some_and(|c| !c.guarded)
            || r.package.is_some();
        Ok(Resolution {
            role: a.role.clone(),
            revision: r.revision,
            reason,
            selected,
            eligible,
            exclusions,
            preferred: a.preferred.clone(),
            confirmation,
            transfer,
        })
    }
}
