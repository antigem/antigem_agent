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
        let uri = destination(&self.endpoint)?;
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
            endpoint: self.endpoint.clone(),
            purpose: "chat".into(),
        }))
    }
}

pub fn destination(s: &str) -> Result<Uri> {
    if !s.is_ascii()
        || s.len() > 4096
        || s.bytes()
            .any(|b| b <= 32 || b == 127 || b"\\@#?".contains(&b))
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
        || uri.path().contains('%')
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
}
#[derive(Clone, Debug, Serialize)]
pub struct Manifest {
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
    method: &'static str,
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
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }
    pub fn body(&self) -> Option<&str> {
        self.body.resident()
    }
    pub fn payload(&self) -> &Payload {
        &self.body
    }
    pub fn spill(&mut self, spool: std::sync::Arc<dyn Spool>) -> Result<()> {
        self.body.spill(spool)
    }
    pub fn headers(&self) -> &BTreeMap<String, String> {
        &self.headers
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
        let policy = pool.policy().provider;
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
        if scope.is_some() {
            headers.insert("authorization".into(), "Bearer [host credential]".into());
        }
        for (k, v) in &p.headers {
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
            ) || name.starts_with("proxy-")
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
        let mut manifest = Manifest {
            profile: p.id.clone(),
            revision: p.revision,
            account: p.account.clone(),
            provider: p.provider.clone(),
            included: vec![],
            omitted: vec![],
            redactions: vec![],
            estimated_input_tokens: 0,
            output_reserve: p.output_reserve,
            known_price: false,
            requested_response_bytes: p.max_response_bytes,
            effective_response_bytes: p.max_response_bytes.min(policy.max_response_bytes as usize),
            max_attempts: p.recovery.max_attempts(),
            recovery: p.recovery.clone(),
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
        let body = Payload::new(bytes, pool, chat)?;
        manifest.estimated_input_tokens = (body.len() as u64).div_ceil(3);
        if manifest.estimated_input_tokens + u64::from(p.output_reserve)
            > u64::from(p.context_tokens)
        {
            return Err(Error::Budget);
        }
        Ok(Plan {
            method: "POST",
            endpoint: p.endpoint.clone(),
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
