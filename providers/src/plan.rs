use crate::editor::{self, Auth, Capabilities, Dialect, OperationKind, Price, Route, Rule};
use crate::payload::{Payload, Spool};
use crate::{privacy::Privacy, recovery::Policy};
use antigem_contract::*;
use antigem_engine::Request;
use antigem_engine::budget::{Budget, Kind, MIB};
use http::Uri;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const CODING: &str = "Help with the requested coding task. Explain changes and report only verification actually performed.";
const REVIEW: &str = "Review the supplied code. Identify concrete defects and their consequences.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    Blank,
    Coding,
    Review,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Personal,
    Project,
    Guidance,
    Environment,
    Memory,
    History,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub id: String,
    pub kind: SourceKind,
    pub enabled: bool,
    pub required: bool,
    pub revision: u64,
    pub text: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub id: ProfileId,
    pub revision: u64,
    pub preset: Preset,
    pub endpoint: String,
    pub provider: ProviderId,
    pub account: AccountId,
    pub model: String,
    /// Explicit null selects unauthenticated dispatch. Never accepts a raw key.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub credential: Option<CredentialId>,
    pub stream: bool,
    pub base: Option<String>,
    pub sources: Vec<Source>,
    pub context_tokens: u32,
    pub output_reserve: u32,
    pub max_response_bytes: usize,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub recovery: Policy,
    #[serde(default, skip_serializing_if = "Route::is_default")]
    pub route: Route,
}
impl Profile {
    pub fn preset(preset: Preset, endpoint: String, model: String) -> Self {
        Self {
            id: ProfileId::new(match preset {
                Preset::Blank => "blank",
                Preset::Coding => "coding",
                Preset::Review => "review",
            })
            .unwrap(),
            revision: 1,
            preset,
            endpoint,
            provider: ProviderId::new("custom").unwrap(),
            account: AccountId::new("default").unwrap(),
            model,
            credential: Some(CredentialId::new("prompt").unwrap()),
            stream: true,
            base: match preset {
                Preset::Blank => None,
                Preset::Coding => Some(CODING.into()),
                Preset::Review => Some(REVIEW.into()),
            },
            sources: vec![],
            context_tokens: 32768,
            output_reserve: 4096,
            max_response_bytes: 4 << 20,
            headers: BTreeMap::new(),
            recovery: Policy::default(),
            route: Route::default(),
        }
    }
    pub fn revise(&self, edit: impl FnOnce(&mut Profile)) -> Result<Self> {
        let mut next = self.clone();
        edit(&mut next);
        next.id = self.id.clone();
        next.revision = self.revision.checked_add(1).ok_or(Error::Budget)?;
        next.validate()?;
        Ok(next)
    }
    pub fn validate(&self) -> Result<Uri> {
        self.route.validate(self)?;
        let uri = wire_destination(&self.route.build_url(self)?)?;
        editor::resolve(self, None)?;
        if self.revision == 0
            || self.model.trim().is_empty()
            || self.model.len() > 256
            || self.model.chars().any(char::is_control)
            || self.sources.len() > 128
            || self.headers.len() > 32
            || self.output_reserve >= self.context_tokens
            || !(1..=16 << 20).contains(&self.max_response_bytes)
            || self.output_reserve == 0
        {
            return Err(Error::InvalidMessage);
        }
        self.recovery.validate()?;
        Ok(uri)
    }
    pub fn scope(&self) -> Result<Option<Scope>> {
        self.validate()?;
        Ok(self.credential.clone().map(|id| Scope {
            id,
            profile: self.id.clone(),
            provider: self.provider.clone(),
            account: self.account.clone(),
            endpoint: self.route.build_url(self).expect("validated URL"),
            purpose: format!("{:?}/{:?}", self.route.dialect, self.route.operation),
            auth: self.route.auth.clone(),
        }))
    }
}

pub fn destination(s: &str) -> Result<Uri> {
    if s.contains(['%', '?']) {
        return Err(Error::InvalidMessage);
    }
    wire_destination(s)
}
pub fn wire_destination(s: &str) -> Result<Uri> {
    if !s.is_ascii()
        || s.len() > 4096
        || s.bytes()
            .any(|b| b <= 32 || b == 127 || b"\\@#".contains(&b))
    {
        return Err(Error::InvalidMessage);
    }
    let uri = s.parse::<Uri>().map_err(|_| Error::InvalidMessage)?;
    let host = uri.host().ok_or(Error::InvalidMessage)?;
    if host.is_empty()
        || uri.port_u16() == Some(0)
        || uri
            .authority()
            .is_some_and(|a| a.as_str() != host && uri.port_u16().is_none())
        || uri.path().split('/').any(|part| matches!(part, "." | ".."))
        || host.contains('%')
    {
        return Err(Error::InvalidMessage);
    }
    match uri.scheme_str() {
        Some("https") => Ok(uri),
        Some("http") if matches!(host, "127.0.0.1" | "[::1]") => Ok(uri),
        _ => Err(Error::Denied),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub id: CredentialId,
    pub profile: ProfileId,
    pub provider: ProviderId,
    pub account: AccountId,
    pub endpoint: String,
    pub purpose: String,
    pub auth: Auth,
}
#[derive(Clone, Debug, Serialize)]
pub struct Manifest {
    pub previous_calls: usize,
    pub preview_only: bool,
    pub dialect: Dialect,
    pub operation: OperationKind,
    pub model: String,
    pub capabilities: Capabilities,
    pub pricing: Option<Price>,
    pub reserved_micros: Option<u64>,
    pub recovery_origins: BTreeMap<String, String>,
    pub query_credential: Option<String>,
    pub private_network: bool,
    pub keep_alive_ms: u64,
    pub overlay_paths: Vec<String>,
    pub profile: ProfileId,
    pub revision: u64,
    pub account: AccountId,
    pub provider: ProviderId,
    pub included: Vec<String>,
    pub omitted: Vec<String>,
    pub redactions: Vec<String>,
    pub estimated_input_tokens: u64,
    pub output_reserve: u32,
    pub known_price: bool,
    pub requested_response_bytes: usize,
    pub effective_response_bytes: usize,
    pub max_attempts: u16,
    pub recovery: Policy,
    pub grant_generation: u64,
    pub expires_at: u64,
}
/// Plan serialization is the inspector view. No credential value is present.
/// There is deliberately no Deserialize implementation.
#[derive(Clone, Serialize)]
pub struct Plan {
    #[serde(skip)]
    route: std::sync::Arc<Route>,
    method: &'static str,
    #[serde(skip)]
    service: bool,
    endpoint: String,
    headers: BTreeMap<String, String>,
    body: Payload,
    manifest: Manifest,
    #[serde(skip)]
    scope: Option<Scope>,
    #[serde(skip)]
    credential_version: Option<u64>,
    #[serde(skip)]
    stream: bool,
    #[serde(skip)]
    max_response_bytes: usize,
}
impl Plan {
    pub fn is_service(&self) -> bool {
        self.service
    }
    pub fn route(&self) -> &Route {
        &self.route
    }
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }
    pub fn body(&self) -> Option<&str> {
        self.body.preview()
    }
    pub fn payload(&self) -> &Payload {
        &self.body
    }
    pub fn spill(&mut self, spool: std::sync::Arc<dyn Spool>) -> Result<()> {
        if self.manifest.operation == OperationKind::Side {
            return Err(Error::Denied);
        }
        self.body.spill(spool)
    }
    pub fn headers(&self) -> &BTreeMap<String, String> {
        &self.headers
    }
    /// Produce an ordinary, screenable inspector view. Host credentials are
    /// described by source and scheme, never formatted as key/value secrets.
    /// All user-configured fields and the frozen outbound bytes are unchanged.
    pub fn approval_text(&self, limit: usize) -> Result<String> {
        let max = limit.min(MAX_MESSAGE);
        let mut view: Value = decode(&bounded_json(self, max)?)?;
        if let Some(scope) = &self.scope {
            let host_header = match &scope.auth {
                Auth::Header { name } => Some((name.to_ascii_lowercase(), "credential")),
                Auth::Query { .. } => None,
                Auth::Aws { .. } => Some(("authorization".into(), "signature")),
                _ => Some(("authorization".into(), "bearer")),
            };
            if let Some((name, scheme)) = host_header {
                let headers = view["headers"].as_object_mut().ok_or(Error::Protocol)?;
                headers.remove(&name).ok_or(Error::Protocol)?;
                view["host_header"] = json!({"name":name,"scheme":scheme});
            }
        }
        String::from_utf8(bounded_json(&view, max)?).map_err(|_| Error::Protocol)
    }
    pub fn scope(&self) -> Option<&Scope> {
        self.scope.as_ref()
    }
    pub fn version(&self) -> Option<u64> {
        self.credential_version
    }
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }
    pub fn stream(&self) -> bool {
        self.stream
    }
    pub fn max_response_bytes(&self) -> usize {
        self.max_response_bytes
    }
    pub fn authorize(self, grant_generation: u64, now: u64) -> Result<Authorized> {
        if self.route.preview_only {
            return Err(Error::Denied);
        }
        self.check(grant_generation, now)?;
        Ok(Authorized(self))
    }
    pub fn check(&self, generation: u64, now: u64) -> Result<()> {
        if generation != self.manifest.grant_generation {
            return Err(Error::Denied);
        }
        if now >= self.manifest.expires_at {
            return Err(Error::Expired);
        }
        Ok(())
    }
}
pub struct Authorized(Plan);
impl Authorized {
    pub fn plan(&self) -> &Plan {
        &self.0
    }
}

pub struct Preparation<'a> {
    pub privacy: &'a Privacy,
    pub schemas: &'a BTreeMap<String, Value>,
    pub grant_generation: u64,
    pub now: u64,
    pub credential_version: Option<u64>,
}
impl Preparation<'_> {
    pub fn prepare(&self, p: &Profile, r: &Request) -> Result<Plan> {
        self.prepare_for(p, r, &Budget::process(), None)
    }
    pub fn prepare_for(
        &self,
        p: &Profile,
        r: &Request,
        pool: &Budget,
        chat: Option<&SessionId>,
    ) -> Result<Plan> {
        self.with_options(p, r, pool, chat, None, None)
    }
    pub fn with_options(
        &self,
        p: &Profile,
        r: &Request,
        pool: &Budget,
        chat: Option<&SessionId>,
        once: Option<&Rule>,
        continuation: Option<&crate::wire::Continuation>,
    ) -> Result<Plan> {
        if p.route.operation == OperationKind::Side
            && (!p.route.stateless
                || !r.tools.is_empty()
                || !r.pairs.is_empty()
                || continuation.is_some()
                || !p.route.overlays.is_empty()
                || matches!(p.route.dialect, Dialect::Custom | Dialect::Embeddings))
        {
            return Err(Error::Denied);
        }
        let policy = pool.policy().provider;
        let (recovery, origins) = editor::resolve(p, once)?;
        if let Some(prior) = continuation {
            prior.check(p, self.credential_version)?;
        }
        let endpoint = p.route.build_url(p)?;
        if !p.route.dialect.caps().tools && (!r.tools.is_empty() || !r.pairs.is_empty()) {
            return Err(Error::Unsupported);
        }
        let max = (policy.scratch_mib * MIB) as usize;
        let _scratch = pool.reserve(Kind::Request, chat, max as u64 * 2 + 65536)?;
        let mut estimate = r
            .text
            .len()
            .checked_add(p.model.len())
            .ok_or(Error::Budget)?;
        if r.pairs.len() > 128 || r.tools.len() > 256 {
            return Err(Error::TooLarge);
        }
        for source in p
            .sources
            .iter()
            .filter(|s| s.enabled && p.preset != Preset::Blank)
        {
            estimate = estimate
                .checked_add(source.text.as_ref().map_or(0, String::len))
                .ok_or(Error::Budget)?;
        }
        estimate = estimate
            .checked_add(p.base.as_ref().map_or(0, String::len))
            .ok_or(Error::Budget)?;
        if estimate > max {
            return Err(Error::Budget);
        }
        let scope = p.scope()?;
        if scope.is_some() != self.credential_version.is_some() {
            return Err(Error::Authentication);
        }
        if r.profile_revision != p.revision || r.text.trim().is_empty() {
            return Err(Error::RevisionConflict);
        }
        let blank = p.preset == Preset::Blank;
        if blank && (!r.tools.is_empty() || !r.pairs.is_empty()) {
            return Err(Error::Denied);
        }
        let guard = self.privacy;
        let (headers, query_credential) = application_headers(p, &endpoint, &scope, guard)?;
        let reserved = p
            .route
            .price
            .as_ref()
            .map(|price| price.reserve(p, recovery.max_attempts()))
            .transpose()?;
        if p.route
            .cap_micros
            .is_some_and(|limit| reserved.is_none_or(|cost| cost > limit))
        {
            return Err(Error::Budget);
        }
        let mut manifest = Manifest {
            previous_calls: r.pairs.len(),
            preview_only: p.route.preview_only,
            model: p.model.clone(),
            dialect: p.route.dialect,
            operation: p.route.operation,
            capabilities: p.route.dialect.caps(),
            pricing: p.route.price.clone(),
            reserved_micros: reserved,
            recovery_origins: origins,
            query_credential,
            private_network: p.route.private_network,
            keep_alive_ms: p.route.keep_alive_ms.unwrap_or(30000),
            overlay_paths: p
                .route
                .overlays
                .iter()
                .map(|patch| patch.path().to_string())
                .collect(),
            profile: p.id.clone(),
            revision: p.revision,
            account: p.account.clone(),
            provider: p.provider.clone(),
            included: vec![],
            omitted: vec![],
            redactions: vec![],
            estimated_input_tokens: 0,
            output_reserve: p.output_reserve,
            known_price: reserved.is_some(),
            requested_response_bytes: p.max_response_bytes,
            effective_response_bytes: p.max_response_bytes.min(policy.max_response_bytes as usize),
            max_attempts: recovery.max_attempts(),
            recovery,
            grant_generation: self.grant_generation,
            expires_at: self.now.saturating_add(300000),
        };
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(estimate.min(max))
            .map_err(|_| Error::Budget)?;
        let mut push = |raw: &[u8]| -> Result<()> {
            if raw.len() > max - bytes.len() {
                return Err(Error::TooLarge);
            }
            if bytes.capacity() - bytes.len() < raw.len() {
                let total = max.min((bytes.len() + raw.len()).max(bytes.capacity() * 2));
                bytes
                    .try_reserve_exact(total - bytes.len())
                    .map_err(|_| Error::Budget)?;
            }
            bytes.extend_from_slice(raw);
            Ok(())
        };
        push(br#"{"messages":["#)?;
        let mut first = true;
        let mut add = |id: &str, role: &str, text: &str| -> Result<()> {
            let clean = guard.clean(text);
            if clean != text {
                manifest.redactions.push(id.into());
            }
            if !first {
                push(b",")?
            }
            first = false;
            guard.require_clean(&clean)?;
            push(&bounded_json(&json!({"role":role,"content":clean}), max)?)?;
            manifest.included.push(id.to_string());
            Ok(())
        };
        let mut ids = BTreeSet::from(["base", "input"]);
        if let Some(base) = p.base.as_ref().filter(|_| !blank) {
            add("base", "system", base)?
        } else {
            manifest.omitted.push("base".into());
        }
        for source in &p.sources {
            guard.require_clean(&source.id)?;
            if !ids.insert(&source.id) || source.id.is_empty() || source.id.len() > 128 {
                return Err(Error::RequestConflict);
            }
            let label = format!("{}@{}", source.id, source.revision);
            if blank || !source.enabled {
                manifest.omitted.push(label);
                continue;
            }
            let Some(text) = source.text.as_ref() else {
                if source.required {
                    return Err(Error::Unavailable);
                }
                manifest.omitted.push(label);
                continue;
            };
            add(
                &label,
                if matches!(source.kind, SourceKind::Personal | SourceKind::Guidance) {
                    "system"
                } else {
                    "user"
                },
                text,
            )?;
        }
        add("input", "user", &r.text)?;
        let mut calls = BTreeSet::new();
        for pair in &r.pairs {
            let c = &pair.call;
            if !calls.insert(&c.id) {
                return Err(Error::Protocol);
            }
            guard.validate_json(&c.arguments)?;
            guard.require_clean(&c.name)?;
            guard.require_clean(&pair.content)?;
            let args = String::from_utf8(bounded_json(&c.arguments, 128 << 10)?)
                .map_err(|_| Error::Protocol)?;
            push(b",")?;
            push(&bounded_json(
                &json!({"role":"assistant","tool_calls":[{"id":c.id,"type":"function","function":{"name":c.name,"arguments":args}}]}),
                max,
            )?)?;
            push(b",")?;
            push(&bounded_json(
                &json!({"role":"tool","tool_call_id":c.id,"content":pair.content}),
                max,
            )?)?;
        }
        push(br#"],"model":"#)?;
        push(&bounded_json(&p.model, max)?)?;
        if p.stream {
            push(br#","stream":true,"stream_options":{"include_usage":true}"#)?;
        }
        if !r.tools.is_empty() {
            push(br#","tools":["#)?;
        }
        let mut seen = BTreeSet::new();
        for name in &r.tools {
            if !seen.insert(name)
                || (p.preset == Preset::Review
                    && !matches!(
                        name.as_str(),
                        "read_file" | "search" | "list_files" | "ask_user"
                    ))
            {
                return Err(Error::Denied);
            }
            let schema = self.schemas.get(name).ok_or(Error::Unsupported)?;
            guard.validate_json(schema)?;
            if schema["name"] != *name || !schema["parameters"].is_object() {
                return Err(Error::Protocol);
            }
            if seen.len() > 1 {
                push(b",")?
            }
            push(br#"{"function":"#)?;
            push(&bounded_json(schema, max)?)?;
            push(br#","type":"function"}"#)?;
        }
        if !r.tools.is_empty() {
            push(b"]")?
        }
        push(b"}")?;
        let mut masked = None;
        if continuation.is_some()
            || p.route.dialect != Dialect::ChatCompletions
            || !p.route.overlays.is_empty()
            || p.route.developer_role
            || !p.route.aliases.is_empty()
            || p.route.stateless
            || p.route.cap_micros.is_some()
        {
            let _projection = pool.reserve(
                Kind::Request,
                chat,
                (bytes.len() as u64).saturating_mul(4) + 16384,
            )?;
            let source = crate::json::parse(&bytes)?;
            drop(bytes);
            let mut projected = crate::wire::project(p, source, continuation)?;
            p.route.apply(&mut projected, guard, p.output_reserve)?;
            bytes = bounded_json(&projected, max)?;
            if continuation.is_some_and(crate::wire::Continuation::protected) {
                crate::wire::mask_private(&mut projected);
                masked = Some(bounded_json(&projected, max)?);
            }
        }
        let mut body = Payload::new(bytes, pool, chat)?;
        if let Some(preview) = masked {
            body.mask(preview, pool, chat)?;
        }
        manifest.estimated_input_tokens = (body.len() as u64).div_ceil(3);
        if manifest.estimated_input_tokens + u64::from(p.output_reserve)
            > u64::from(p.context_tokens)
        {
            return Err(Error::Budget);
        }
        Ok(Plan {
            method: "POST",
            service: false,
            endpoint,
            route: std::sync::Arc::new(p.route.clone()),
            headers,
            body,
            manifest,
            scope,
            credential_version: self.credential_version,
            stream: p.stream,
            max_response_bytes: p.max_response_bytes.min(policy.max_response_bytes as usize),
        })
    }
}

fn application_headers(
    p: &Profile,
    endpoint: &str,
    scope: &Option<Scope>,
    guard: &Privacy,
) -> Result<(BTreeMap<String, String>, Option<String>)> {
    for s in [
        &p.endpoint,
        &p.model,
        p.account.as_str(),
        p.provider.as_str(),
        p.id.as_str(),
    ] {
        guard.require_clean(s)?
    }
    let mut headers = BTreeMap::from([
        ("content-type".into(), "application/json".into()),
        (
            "accept".into(),
            if p.stream {
                "text/event-stream".into()
            } else {
                "application/json".into()
            },
        ),
    ]);
    guard.require_clean(endpoint)?;
    let mut query_credential = None;
    if scope.is_some() {
        match &p.route.auth {
            Auth::Header { name } => {
                headers.insert(name.to_ascii_lowercase(), "[host credential]".into());
            }
            Auth::Query { name } => {
                query_credential = Some(name.clone());
            }
            Auth::Aws { .. } => {
                headers.insert("authorization".into(), "[host signature]".into());
            }
            _ => {
                headers.insert("authorization".into(), "Bearer [host credential]".into());
            }
        }
    }
    if p.route.dialect == Dialect::Messages {
        headers.insert("anthropic-version".into(), "2023-06-01".into());
    }
    if p.route.gzip {
        headers.insert("accept-encoding".into(), "gzip".into());
    }
    let mut custom = p.headers.clone();
    let mut seen_headers = BTreeSet::new();
    for (name, v) in &p.route.headers {
        if !seen_headers.insert(name.to_ascii_lowercase()) {
            return Err(Error::RequestConflict);
        }
        custom.retain(|k, _| !k.eq_ignore_ascii_case(name));
        if let Some(text) = v {
            custom.insert(name.clone(), text.clone());
        }
    }
    for (k, v) in &custom {
        guard.require_clean(k)?;
        guard.require_clean(v)?;
        let name = k.to_ascii_lowercase();
        if matches!(
            name.as_str(),
            "host"
                | "content-length"
                | "content-encoding"
                | "transfer-encoding"
                | "connection"
                | "expect"
                | "upgrade"
                | "trailer"
                | "te"
                | "authorization"
                | "cookie"
                | "set-cookie"
                | "x-api-key"
                | "accept-encoding"
        ) || name.starts_with("x-amz-")
            || name.starts_with("proxy-")
            || name.contains("token")
            || name.contains("secret")
            || name.ends_with("-key")
            || http::HeaderName::from_bytes(k.as_bytes()).is_err()
            || http::HeaderValue::from_str(v).is_err()
            || v.trim() != v
            || v.len() > 4096
            || headers.insert(name, v.clone()).is_some()
        {
            return Err(Error::Denied);
        }
    }

    Ok((headers, query_credential))
}

/// Host-built, separately consented media transfer. Raw inputs are never
/// serialized as a transcript or accepted as profile overlays.
pub struct ServiceRequest {
    pub operation: OperationKind,
    pub body: Vec<u8>,
    pub content_type: String,
    pub preview: serde_json::Value,
    pub reserved_micros: u64,
}
impl ServiceRequest {
    pub fn seal(
        self,
        p: &Profile,
        binding: &Binding,
        privacy: &Privacy,
        version: Option<u64>,
        now: u64,
        pool: &Budget,
    ) -> Result<Plan> {
        if !matches!(
            self.operation,
            OperationKind::Generation
                | OperationKind::Edit
                | OperationKind::Status
                | OperationKind::Vision
        ) || !p.route.overlays.is_empty()
            || !p.route.aliases.is_empty()
            || p.route.cap_micros.is_some()
            || p.route.dialect != Dialect::ChatCompletions
            || p.preset != Preset::Blank
            || !p.sources.is_empty()
            || p.base.is_some()
        {
            return Err(Error::Denied);
        }
        if self.body.len() > 16 << 20 || self.body.is_empty() {
            return Err(Error::TooLarge);
        }
        if self.content_type != "application/json"
            && !(self.operation == OperationKind::Edit
                && self
                    .content_type
                    .strip_prefix("multipart/form-data; boundary=")
                    .is_some_and(|s| {
                        s.len() <= 70
                            && !s.is_empty()
                            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    }))
        {
            return Err(Error::InvalidMessage);
        }
        let endpoint = p.route.build_url(p)?;
        let mut scope = p.scope()?;
        if scope.is_some() != version.is_some() {
            return Err(Error::Authentication);
        }
        if let Some(s) = &mut scope {
            s.purpose = format!("media/{:?}", self.operation);
        }
        let (mut headers, query_credential) = application_headers(p, &endpoint, &scope, privacy)?;
        headers.insert("content-type".into(), self.content_type);
        privacy.validate_json(&self.preview)?;
        let body = Payload::binary(self.body, encode(&self.preview)?, pool, &binding.session_id)?;
        privacy.check_payload(&body)?;
        let mut selected = p.clone();
        selected.route.operation = self.operation;
        let (recovery, origins) = editor::resolve(&selected, None)?;
        let limit = p
            .max_response_bytes
            .min(pool.policy().provider.max_response_bytes as usize);
        let manifest = Manifest {
            previous_calls: 0,
            preview_only: p.route.preview_only,
            model: p.model.clone(),
            dialect: p.route.dialect,
            operation: self.operation,
            capabilities: Capabilities {
                tools: false,
                streaming: p.stream,
                continuation: false,
                model_in_url: p.endpoint.contains("{model}"),
                version: "media/1",
            },
            pricing: None,
            reserved_micros: Some(self.reserved_micros),
            recovery_origins: origins,
            query_credential,
            private_network: p.route.private_network,
            keep_alive_ms: p.route.keep_alive_ms.unwrap_or(30000),
            overlay_paths: vec![],
            profile: p.id.clone(),
            revision: p.revision,
            account: p.account.clone(),
            provider: p.provider.clone(),
            included: vec!["media".into()],
            omitted: vec![],
            redactions: vec![],
            estimated_input_tokens: 0,
            output_reserve: 0,
            known_price: true,
            requested_response_bytes: p.max_response_bytes,
            effective_response_bytes: limit,
            max_attempts: recovery.max_attempts(),
            recovery,
            grant_generation: binding.owner_generation,
            expires_at: now.saturating_add(300000),
        };
        Ok(Plan {
            service: true,
            method: "POST",
            endpoint,
            scope,
            headers,
            body,
            manifest,
            route: std::sync::Arc::new(selected.route),
            stream: p.stream,
            credential_version: version,
            max_response_bytes: limit,
        })
    }
}
