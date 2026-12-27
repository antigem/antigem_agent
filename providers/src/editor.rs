//! Data-only request editing. None of the patch operations can create
//! capabilities, modify the sealed input or install credentials.
use crate::{
    plan::Profile,
    privacy::Privacy,
    recovery::{Mode, Policy},
};
use antigem_contract::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dialect {
    #[default]
    ChatCompletions,
    Responses,
    Messages,
    Gemini,
    Converse,
    Custom,
    Embeddings,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Auth {
    #[default]
    Bearer,
    Header {
        name: String,
    },
    Query {
        name: String,
    },
    Aws {
        region: String,
    },
    #[serde(rename = "oauth", alias = "o_auth")]
    OAuth,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FieldMap {
    pub model_key: String,
    pub messages_key: String,
    pub text_pointer: String,
    pub done_pointer: String,
    pub input_pointer: Option<String>,
    pub output_pointer: Option<String>,
}
#[derive(Debug, Clone, Default, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OperationKind {
    #[default]
    Chat,
    Summary,
    Memory,
    Side,
    Child,
    Discovery,
    Generation,
    Vision,
    Edit,
    Status,
    Embed,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Price {
    pub version: u64,
    pub currency: String,
    /// Millionths of the currency per million tokens, including cache units.
    pub input: u64,
    pub output: u64,
    pub cached: Option<u64>,
    pub cache_write: Option<u64>,
}
#[derive(Clone, Debug, Default, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Units {
    pub input: u64,
    pub output: u64,
    pub cached: u64,
    pub cache_write: u64,
    pub reasoning: u64,
}
impl Price {
    pub fn micros(&self, usage: Units) -> Result<u64> {
        if self.currency.len() != 3
            || !self.currency.bytes().all(|b| b.is_ascii_uppercase())
            || self.version == 0
        {
            return Err(Error::InvalidMessage);
        }
        let plain = usage
            .input
            .checked_sub(usage.cached)
            .and_then(|n| n.checked_sub(usage.cache_write))
            .ok_or(Error::Protocol)?;
        if usage.reasoning > usage.output {
            return Err(Error::Protocol);
        }
        let costs = [
            (plain, self.input),
            (usage.output, self.output),
            (usage.cached, self.cached.unwrap_or(self.input)),
            (usage.cache_write, self.cache_write.unwrap_or(self.input)),
        ];
        let sum = costs
            .into_iter()
            .try_fold(0u128, |acc, (qty, price)| {
                acc.checked_add(u128::from(qty) * u128::from(price))
            })
            .ok_or(Error::Budget)?;
        u64::try_from(sum.div_ceil(1_000_000)).map_err(|_| Error::Budget)
    }
    pub fn reserve(&self, p: &Profile, attempts: u16) -> Result<u64> {
        let max_rate = self
            .input
            .max(self.cache_write.unwrap_or(0))
            .max(self.cached.unwrap_or(0));
        let higher = Self {
            input: max_rate,
            ..self.clone()
        };
        higher
            .micros(Units {
                input: p.context_tokens.into(),
                output: p.output_reserve.into(),
                ..Units::default()
            })?
            .checked_mul(attempts.into())
            .ok_or(Error::Budget)
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Patch {
    Add { path: String, value: Value },
    Replace { path: String, value: Value },
    Remove { path: String },
    Append { path: String, value: Value },
    Merge { path: String, value: Value },
}
fn merge(dst: &mut Value, src: &Value, depth: usize) -> Result<()> {
    if depth > 16 {
        return Err(Error::TooLarge);
    }
    let d = dst.as_object_mut().ok_or(Error::InvalidMessage)?;
    for (k, v) in src.as_object().ok_or(Error::InvalidMessage)? {
        if d.get(k).is_some_and(Value::is_object) && v.is_object() {
            merge(d.get_mut(k).unwrap(), v, depth + 1)?;
        } else {
            d.insert(k.clone(), v.clone());
        }
    }
    Ok(())
}
fn key(part: &str) -> Result<String> {
    let mut chars = part.chars();
    let mut text = String::new();
    while let Some(c) = chars.next() {
        text.push(if c == '~' {
            match chars.next() {
                Some('0') => '~',
                Some('1') => '/',
                _ => return Err(Error::InvalidMessage),
            }
        } else {
            c
        });
    }
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err(Error::InvalidMessage);
    }
    Ok(text)
}
fn index(key: &str) -> Result<usize> {
    if key.starts_with('+') || key.len() > 1 && key.starts_with('0') {
        return Err(Error::InvalidMessage);
    }
    key.parse().map_err(|_| Error::InvalidMessage)
}
impl Patch {
    pub fn path(&self) -> &str {
        match self {
            Self::Add { path, .. }
            | Self::Replace { path, .. }
            | Self::Remove { path }
            | Self::Append { path, .. }
            | Self::Merge { path, .. } => path,
        }
    }
    pub fn apply(&self, root: &mut Value) -> Result<()> {
        let path = self.path();
        if path.len() > 512 || !path.starts_with('/') || path.split('/').count() > 18 {
            return Err(Error::InvalidMessage);
        }
        let (parent, last) = path.rsplit_once('/').ok_or(Error::InvalidMessage)?;
        let k = key(last)?;
        let obj = root.pointer_mut(parent).ok_or(Error::InvalidMessage)?;
        match self {
            Self::Add { value, .. } => match obj {
                Value::Object(map) if !map.contains_key(&k) => {
                    map.insert(k, value.clone());
                }
                Value::Array(items) => {
                    let at = if k == "-" { items.len() } else { index(&k)? };
                    if at > items.len() {
                        return Err(Error::InvalidMessage);
                    }
                    items.insert(at, value.clone());
                }
                _ => return Err(Error::RequestConflict),
            },
            Self::Remove { .. } => match obj {
                Value::Object(map) => {
                    map.remove(&k).ok_or(Error::InvalidMessage)?;
                }
                Value::Array(items) => {
                    let n = index(&k)?;
                    if n >= items.len() {
                        return Err(Error::InvalidMessage);
                    }
                    items.remove(n);
                }
                _ => return Err(Error::InvalidMessage),
            },
            _ => {
                let slot = if obj.is_array() {
                    obj.get_mut(index(&k)?)
                } else {
                    obj.get_mut(&k)
                }
                .ok_or(Error::InvalidMessage)?;
                match self {
                    Self::Replace { value, .. } => *slot = value.clone(),
                    Self::Append { value, .. } => slot
                        .as_array_mut()
                        .ok_or(Error::InvalidMessage)?
                        .push(value.clone()),
                    Self::Merge { value, .. } => merge(slot, value, 0)?,
                    _ => unreachable!(),
                }
            }
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Default, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    User,
    Workspace,
    #[default]
    Profile,
    Conversation,
    Invocation,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rule {
    pub layer: Layer,
    pub provider: Option<ProviderId>,
    pub account: Option<AccountId>,
    pub model: Option<String>,
    pub operation: Option<OperationKind>,
    pub settings: BTreeMap<String, Value>,
}
impl Rule {
    fn priority(&self) -> (Layer, u8) {
        (
            self.layer,
            u8::from(self.provider.is_some())
                + 2 * u8::from(self.account.is_some())
                + 4 * u8::from(self.model.is_some())
                + 8 * u8::from(self.operation.is_some()),
        )
    }
    fn applies(&self, p: &Profile) -> bool {
        self.provider.as_ref().is_none_or(|v| *v == p.provider)
            && self.account.as_ref().is_none_or(|v| *v == p.account)
            && self.model.as_ref().is_none_or(|v| *v == p.model)
            && self.operation.is_none_or(|v| v == p.route.operation)
    }
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryPreset {
    Interactive,
    NoRetries,
    SlowReasoning,
}
impl RecoveryPreset {
    pub fn policy(&self) -> Policy {
        match self {
            Self::Interactive => Policy::default(),
            Self::NoRetries => Policy {
                mode: Mode::Off,
                max_retries: 0,
                ..Policy::default()
            },
            Self::SlowReasoning => Policy {
                first_event_timeout_ms: Some(300000),
                stream_idle_timeout_ms: Some(120000),
                attempt_timeout_ms: 900000,
                overall_timeout_ms: 1200000,
                ..Policy::default()
            },
        }
    }
}
pub fn resolve(p: &Profile, once: Option<&Rule>) -> Result<(Policy, BTreeMap<String, String>)> {
    let mut v = json!(p.recovery);
    let mut origins = BTreeMap::new();
    let mut rules = p
        .route
        .recovery_rules
        .iter()
        .enumerate()
        .collect::<Vec<_>>();
    if rules.len() > 128 || rules.iter().any(|(_, r)| r.layer == Layer::Invocation) {
        return Err(Error::InvalidMessage);
    }
    if let Some(rule) = once {
        if rule.layer != Layer::Invocation || !rule.applies(p) {
            return Err(Error::WrongBinding);
        }
        rules.push((rules.len(), rule))
    }
    rules.sort_by_key(|(_, rule)| rule.priority());
    for (index, rule) in rules {
        let mut probe = json!(Policy::default());
        for (name, value) in &rule.settings {
            let item = probe.get_mut(name).ok_or(Error::InvalidMessage)?;
            *item = value.clone();
            if rule.applies(p) {
                v[name] = value.clone();
                origins.insert(name.clone(), format!("{:?} rule {}", rule.layer, index + 1));
            }
        }
        serde_json::from_value::<Policy>(probe)
            .map_err(|_| Error::InvalidMessage)?
            .validate()?;
    }
    let effective: Policy = serde_json::from_value(v).map_err(|_| Error::InvalidMessage)?;
    effective.validate()?;
    Ok((effective, origins))
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Framing {
    #[default]
    Sse,
    Ndjson,
    JsonArray,
}
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Route {
    /// Explicit route capability. Never inferred from a provider name.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub client_search: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cache_system: bool,
    pub framing: Framing,
    pub dialect: Dialect,
    pub auth: Auth,
    pub operation: OperationKind,
    pub deployment: Option<String>,
    pub project: Option<String>,
    pub tenant: Option<String>,
    pub region: Option<String>,
    pub query: BTreeMap<String, String>,
    pub headers: BTreeMap<String, Option<String>>,
    pub overlays: Vec<Patch>,
    pub aliases: BTreeMap<String, String>,
    pub developer_role: bool,
    pub compatibility_fields: BTreeSet<String>,
    pub recovery_rules: Vec<Rule>,
    pub price: Option<Price>,
    pub cap_micros: Option<u64>,
    pub custom: Option<FieldMap>,
    pub stateless: bool,
    pub gzip: bool,
    /// Require separate operator selection before routing a DNS name to a private network.
    pub private_network: bool,
    pub preview_only: bool,
    pub keep_alive_ms: Option<u64>,
}
#[derive(Debug, Serialize, Clone)]
pub struct Capabilities {
    pub streaming: bool,
    pub tools: bool,
    pub continuation: bool,
    pub model_in_url: bool,
    pub version: &'static str,
}
impl Dialect {
    pub fn caps(self) -> Capabilities {
        Capabilities {
            streaming: !matches!(self, Self::Converse | Self::Embeddings),
            tools: !matches!(self, Self::Custom | Self::Embeddings),
            continuation: matches!(self, Self::Responses | Self::Messages | Self::Gemini),
            model_in_url: matches!(self, Self::Gemini | Self::Converse),
            version: match self {
                Self::ChatCompletions => "chat-completions/1",
                Self::Responses => "responses/1",
                Self::Messages => "2023-06-01",
                Self::Gemini => "generateContent/v1beta",
                Self::Converse => "converse/1",
                Self::Custom => "mapping/1",
                Self::Embeddings => "embeddings/1",
            },
        }
    }
    fn allowed(self, name: &str) -> bool {
        match self {
            Self::ChatCompletions => matches!(
                name,
                "temperature"
                    | "top_p"
                    | "max_completion_tokens"
                    | "max_tokens"
                    | "response_format"
                    | "seed"
                    | "stop"
                    | "frequency_penalty"
                    | "presence_penalty"
                    | "reasoning_effort"
                    | "verbosity"
                    | "service_tier"
                    | "store"
                    | "parallel_tool_calls"
                    | "tool_choice"
            ),
            Self::Responses => matches!(
                name,
                "temperature"
                    | "top_p"
                    | "max_output_tokens"
                    | "reasoning"
                    | "text"
                    | "service_tier"
                    | "store"
                    | "parallel_tool_calls"
                    | "tool_choice"
            ),
            Self::Messages => matches!(
                name,
                "temperature"
                    | "top_p"
                    | "top_k"
                    | "max_tokens"
                    | "stop_sequences"
                    | "thinking"
                    | "tool_choice"
                    | "output_config"
            ),
            Self::Gemini => matches!(name, "generationConfig" | "safetySettings" | "toolConfig"),
            Self::Converse => matches!(name, "inferenceConfig" | "additionalModelRequestFields"),
            Self::Embeddings => matches!(name, "dimensions" | "encoding_format"),
            Self::Custom => false,
        }
    }
}
pub fn escape(text: &str) -> String {
    let mut s = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            s.push(b as char)
        } else {
            use std::fmt::Write;
            let _ = write!(s, "%{b:02X}");
        }
    }
    s
}
fn sensitive(s: &str) -> bool {
    let key = s.to_ascii_lowercase();
    [
        "token",
        "key",
        "auth",
        "signature",
        "secret",
        "password",
        "credential",
        "session",
        "cookie",
    ]
    .iter()
    .any(|n| key.contains(n))
}
pub fn header_slot(k: &str) -> bool {
    let name = k.to_ascii_lowercase();
    !matches!(
        name.as_str(),
        "host"
            | "content-length"
            | "content-type"
            | "content-encoding"
            | "accept"
            | "transfer-encoding"
            | "connection"
            | "expect"
            | "upgrade"
            | "trailer"
            | "te"
            | "authorization"
            | "cookie"
            | "set-cookie"
            | "accept-encoding"
            | "user-agent"
            | "anthropic-version"
    ) && !name.starts_with("proxy-")
        && !name.starts_with("x-amz-")
        && http::HeaderName::from_bytes(k.as_bytes()).is_ok()
}
impl Route {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub fn build_url(&self, p: &Profile) -> Result<String> {
        let endpoint = p.endpoint.as_str();
        if endpoint.contains(['?', '#', '%']) || self.query.len() > 32 {
            return Err(Error::Denied);
        }
        let (scheme, rest) = endpoint.split_once("://").ok_or(Error::InvalidMessage)?;
        let (origin, path) = rest.split_once('/').unwrap_or((rest, ""));
        if self.dialect.caps().model_in_url && !path.contains("{model}") && !path.contains(&p.model)
        {
            return Err(Error::WrongBinding);
        }
        if origin.contains(['{', '}']) || origin.is_empty() {
            return Err(Error::Denied);
        }
        let mut path = path.to_owned();
        for (name, value) in [
            ("model", Some(&p.model)),
            ("deployment", self.deployment.as_ref()),
            ("region", self.region.as_ref()),
            ("project", self.project.as_ref()),
            ("tenant", self.tenant.as_ref()),
        ] {
            if let Some(value) = value {
                if value.is_empty()
                    || value.len() > 256
                    || value.contains(['\\', '/']) && path.contains(&format!("{{{name}}}"))
                    || matches!(value.as_str(), "." | "..")
                {
                    return Err(Error::InvalidMessage);
                }
                path = path.replace(&format!("{{{name}}}"), &escape(value))
            }
        }
        if path.contains(['{', '}']) {
            return Err(Error::InvalidMessage);
        }
        let mut url = format!("{scheme}://{origin}/{path}");
        for (idx, (k, v)) in self.query.iter().enumerate() {
            if sensitive(k) || k.is_empty() || v.len() > 1024 {
                return Err(Error::Denied);
            }
            Privacy::default().require_clean(v)?;
            url.push(if idx == 0 { '?' } else { '&' });
            url.push_str(&escape(k));
            url.push('=');
            url.push_str(&escape(v));
        }
        Ok(url)
    }
    pub fn validate(&self, p: &Profile) -> Result<()> {
        if self.keep_alive_ms.is_some_and(|n| n > 300000) {
            return Err(Error::InvalidMessage);
        }
        if self.overlays.len() > 64
            || self.headers.len() > 32
            || self.aliases.len() > 256
            || p.stream && !self.dialect.caps().streaming
        {
            return Err(Error::Unsupported);
        }
        if self.framing != Framing::Sse
            && (!p.stream || !matches!(self.dialect, Dialect::Custom | Dialect::Gemini))
        {
            return Err(Error::Unsupported);
        }
        if self.client_search && (self.dialect != Dialect::Responses || !self.aliases.is_empty())
            || self.cache_system && self.dialect != Dialect::Messages
        {
            return Err(Error::Unsupported);
        }
        if self.developer_role
            && !matches!(self.dialect, Dialect::Responses | Dialect::ChatCompletions)
        {
            return Err(Error::Unsupported);
        }
        if self.custom.is_some() != (self.dialect == Dialect::Custom)
            || (self.dialect == Dialect::Embeddings) != (self.operation == OperationKind::Embed)
        {
            return Err(Error::InvalidMessage);
        }
        if matches!(
            self.operation,
            OperationKind::Generation
                | OperationKind::Vision
                | OperationKind::Edit
                | OperationKind::Status
                | OperationKind::Discovery
        ) {
            return Err(Error::Unsupported);
        }
        match &self.auth {
            Auth::Header { name } if !header_slot(name) => return Err(Error::Denied),
            Auth::Query { name }
                if name.is_empty()
                    || name.len() > 64
                    || !name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
                    || self.query.keys().any(|k| k.eq_ignore_ascii_case(name)) =>
            {
                return Err(Error::Denied);
            }
            Auth::Aws { region }
                if self.dialect != Dialect::Converse
                    || !self.query.is_empty()
                    || region.is_empty()
                    || !region
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-') =>
            {
                return Err(Error::Denied);
            }
            _ => {}
        }
        if matches!(self.auth, Auth::Aws { .. }) && p.credential.is_none() {
            return Err(Error::Authentication);
        }
        if self.cap_micros.is_some()
            && (self.price.is_none()
                || matches!(self.dialect, Dialect::Custom | Dialect::Embeddings))
        {
            return Err(Error::Budget);
        }
        if let Some(c) = &self.custom {
            if c.messages_key == c.model_key
                || c.input_pointer.is_some() != c.output_pointer.is_some()
            {
                return Err(Error::InvalidMessage);
            }
            for k in [&c.messages_key, &c.model_key] {
                if k.is_empty()
                    || sensitive(k)
                    || k == "stream"
                    || !k
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
                {
                    return Err(Error::Denied);
                }
            }
            for ptr in [
                Some(&c.text_pointer),
                Some(&c.done_pointer),
                c.input_pointer.as_ref(),
                c.output_pointer.as_ref(),
            ]
            .into_iter()
            .flatten()
            {
                if ptr.len() > 512 || !ptr.starts_with('/') {
                    return Err(Error::InvalidMessage);
                }
            }
        }
        let mut aliases = BTreeSet::new();
        for v in self.aliases.values() {
            if !aliases.insert(v)
                || v.is_empty()
                || v.len() > 64
                || !v
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            {
                return Err(Error::InvalidMessage);
            }
        }
        Ok(())
    }
    pub fn apply(&self, body: &mut Value, guard: &Privacy, output: u32) -> Result<()> {
        for op in &self.overlays {
            let part = key(op.path().split('/').nth(1).ok_or(Error::InvalidMessage)?)?;
            if matches!(
                part.as_str(),
                "tools"
                    | "input"
                    | "messages"
                    | "model"
                    | "contents"
                    | "system"
                    | "instructions"
                    | "systemInstruction"
                    | "stream"
                    | "stream_options"
                    | "previous_response_id"
                    | "background"
                    | "conversation"
                    | "file_ids"
                    | "web_search_options"
                    | "include"
                    | "modalities"
                    | "audio"
                    | "image"
                    | "n"
            ) || self
                .custom
                .as_ref()
                .is_some_and(|c| c.model_key == part || c.messages_key == part)
                || (sensitive(&part) && !self.dialect.allowed(&part))
            {
                return Err(Error::Denied);
            }
            if !self.dialect.allowed(&part)
                && (!self.compatibility_fields.contains(&part)
                    || (!part.starts_with("x_") && part != "vendor_options"))
            {
                return Err(Error::Unsupported);
            }
            op.apply(body)?;
            check_overlay(&body[&part], 0)?;
        }
        if self.stateless && matches!(self.dialect, Dialect::Responses | Dialect::ChatCompletions) {
            if body["store"] == true {
                return Err(Error::Denied);
            }
            body["store"] = false.into()
        }
        for name in [
            "temperature",
            "top_p",
            "frequency_penalty",
            "presence_penalty",
        ] {
            if let Some(v) = body.get(name) {
                if !v.is_number() && !v.is_null() {
                    return Err(Error::InvalidMessage);
                }
            }
        }
        for path in [
            "/max_completion_tokens",
            "/max_output_tokens",
            "/max_tokens",
            "/generationConfig/maxOutputTokens",
            "/inferenceConfig/maxTokens",
        ] {
            if let Some(n) = body.pointer(path) {
                if !n.as_u64().is_some_and(|v| v > 0 && v <= u64::from(output)) {
                    return Err(Error::Budget);
                }
            }
        }
        for name in [
            "generationConfig",
            "inferenceConfig",
            "reasoning",
            "thinking",
            "response_format",
            "output_config",
            "toolConfig",
        ] {
            if body.get(name).is_some_and(|v| !v.is_object()) {
                return Err(Error::InvalidMessage);
            }
        }
        if body.get("max_tokens").is_some() && body.get("max_completion_tokens").is_some() {
            return Err(Error::RequestConflict);
        }
        if body
            .pointer("/generationConfig/candidateCount")
            .is_some_and(|v| v != 1)
            || body
                .pointer("/generationConfig/responseModalities")
                .is_some()
        {
            return Err(Error::Denied);
        }
        if body.get("store").is_some_and(|v| !v.is_boolean()) {
            return Err(Error::InvalidMessage);
        }
        if self.cap_micros.is_some() {
            match self.dialect {
                Dialect::ChatCompletions => {
                    if body.get("max_tokens").is_none()
                        && body.get("max_completion_tokens").is_none()
                    {
                        body["max_completion_tokens"] = output.into()
                    }
                }
                Dialect::Responses => {
                    if body.get("max_output_tokens").is_none() {
                        body["max_output_tokens"] = output.into()
                    }
                }
                Dialect::Gemini => {
                    if body.pointer("/generationConfig/maxOutputTokens").is_none() {
                        body["generationConfig"]["maxOutputTokens"] = output.into()
                    }
                }
                Dialect::Converse => {
                    if body.pointer("/inferenceConfig/maxTokens").is_none() {
                        body["inferenceConfig"]["maxTokens"] = output.into()
                    }
                }
                Dialect::Messages => {
                    if body.get("max_tokens").is_none() {
                        return Err(Error::Budget);
                    }
                }
                _ => return Err(Error::Unsupported),
            }
        }
        guard.validate_json(body)
    }
}
/// Content comparison is volatile. Persist offsets and changed keys only.
#[derive(Debug, Serialize)]
pub struct Difference {
    pub first_byte: Option<usize>,
    pub fields: Vec<String>,
    pub before_bytes: usize,
    pub after_bytes: usize,
}
pub fn compare(before: &[u8], after: &[u8], privacy: &Privacy) -> Result<Difference> {
    if before.len().max(after.len()) > MAX_MESSAGE {
        return Err(Error::TooLarge);
    }
    let mut raw = vec![];
    for bytes in [before, after] {
        let parsed = crate::json::parse(bytes)?;
        if !parsed.is_object() {
            return Err(Error::InvalidMessage);
        }
        raw.push(parsed);
    }
    let keys = raw
        .iter()
        .flat_map(|v| v.as_object().unwrap().keys())
        .collect::<BTreeSet<_>>();
    let fields = keys
        .into_iter()
        .filter(|k| raw[0].get(*k) != raw[1].get(*k))
        .map(|k| {
            if sensitive(k) {
                "[redacted]".into()
            } else {
                privacy.clean(k)
            }
        })
        .collect();
    Ok(Difference {
        first_byte: before
            .iter()
            .zip(after)
            .position(|(a, b)| a != b)
            .or_else(|| (before.len() != after.len()).then_some(before.len().min(after.len()))),
        fields,
        before_bytes: before.len(),
        after_bytes: after.len(),
    })
}

fn check_overlay(v: &Value, depth: usize) -> Result<()> {
    if depth > 32 {
        return Err(Error::TooLarge);
    }
    match v {
        Value::Array(items) => {
            for item in items {
                check_overlay(item, depth + 1)?
            }
        }
        Value::Object(map) => {
            for (name, item) in map {
                if matches!(
                    name.to_ascii_lowercase().as_str(),
                    "tools"
                        | "hosted_tools"
                        | "web_search"
                        | "file_id"
                        | "image_url"
                        | "url"
                        | "authorization"
                        | "headers"
                        | "credential"
                        | "access_token"
                        | "account"
                        | "endpoint"
                        | "destination"
                        | "messages"
                        | "toolconfig"
                        | "systeminstruction"
                ) {
                    return Err(Error::Denied);
                }
                check_overlay(item, depth + 1)?
            }
        }
        _ => {}
    }
    Ok(())
}
