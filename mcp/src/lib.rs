//! MCP client boundary. The catalog, live transport, provider exposure and
//! permission to invoke a specific version are deliberately independent.
pub mod catalog;
pub mod prefix;
pub mod protocol;
mod schema;
#[cfg(feature = "transport")]
pub mod transport;

use antigem_contract::*;
use antigem_engine::budget::{Budget, Kind, Lease};
use antigem_providers::privacy::Privacy;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

pub const MODERN: &str = "2026-07-28";
pub const LEGACY: &str = "2025-11-25";
pub const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
pub const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
pub const INFO_KEY: &str = "io.modelcontextprotocol/clientInfo";
pub const SUBSCRIPTION_KEY: &str = "io.modelcontextprotocol/subscriptionId";
pub type ServerId = RequestId;
pub type Handle = RequestId;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    #[default]
    Auto,
    Modern,
    Legacy,
}
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Connect {
    #[default]
    Disabled,
    Lazy,
    Eager,
}
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Exposure {
    #[default]
    Hidden,
    Portable,
    Eager,
    Native,
}
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Read,
    Write,
    #[default]
    Opaque,
}
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Adapter {
    #[default]
    Standard,
    TextJson,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rule {
    pub effect: Effect,
    pub alias: Option<String>,
    pub pinned: bool,
    pub adapter: Adapter,
    pub headers: BTreeSet<String>,
    pub restrict: BTreeMap<String, Value>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Grants {
    pub tools: BTreeMap<String, Rule>,
    pub resources: BTreeSet<String>,
    pub prompts: BTreeSet<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OAuth {
    pub issuer: String,
    pub client_id: String,
    #[serde(default)]
    pub scopes: BTreeSet<String>,
    #[serde(default)]
    pub callback_port: u16,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Endpoint {
    Host {
        service: RequestId,
    },
    Http {
        url: String,
        #[serde(default)]
        private_network: bool,
        #[serde(default)]
        bearer: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        oauth: Option<OAuth>,
    },
    Stdio {
        executable: String,
        sha256: String,
        directory: String,
        #[serde(default)]
        arguments: Vec<String>,
        #[serde(default)]
        environment: BTreeMap<String, String>,
        #[serde(default)]
        credential_env: Option<String>,
        trusted_process: bool,
    },
}
impl Endpoint {
    pub fn is_http(&self) -> bool {
        matches!(self, Self::Http { .. })
    }
    pub fn requires_secret(&self) -> bool {
        matches!(
            self,
            Self::Http { bearer: true, .. }
                | Self::Http { oauth: Some(_), .. }
                | Self::Stdio {
                    credential_env: Some(_),
                    ..
                }
        )
    }
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub pages: u16,
    pub descriptors: u16,
    pub schema_depth: u16,
    pub schema_bytes: usize,
    pub description_bytes: usize,
    pub response_bytes: usize,
    pub result_bytes: usize,
    pub timeout_ms: u64,
    pub refresh_ms: u64,
    pub idle_ms: u64,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            pages: 32,
            descriptors: 1024,
            schema_depth: 16,
            schema_bytes: 32768,
            description_bytes: 2048,
            response_bytes: MAX_MESSAGE,
            result_bytes: 32768,
            timeout_ms: 15000,
            refresh_ms: 30000,
            idle_ms: 300000,
        }
    }
}
impl Limits {
    pub fn check(&self) -> Result<()> {
        if !(1..=128).contains(&self.pages)
            || !(1..=4096).contains(&self.descriptors)
            || !(1..=32).contains(&self.schema_depth)
            || !(64..=65536).contains(&self.schema_bytes)
            || self.description_bytes > 8192
            || !(512..=MAX_MESSAGE).contains(&self.response_bytes)
            || !(128..=MAX_MESSAGE).contains(&self.result_bytes)
            || !(5..=300000).contains(&self.timeout_ms)
            || !(5..=600000).contains(&self.refresh_ms)
            || !(100..=86400000).contains(&self.idle_ms)
        {
            return Err(Error::InvalidMessage);
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Server {
    pub id: ServerId,
    pub label: String,
    pub endpoint: Endpoint,
    #[serde(default)]
    pub protocol: Protocol,
    #[serde(default)]
    pub connect: Connect,
    #[serde(default)]
    pub exposure: Exposure,
    #[serde(default)]
    pub grants: Grants,
    #[serde(default)]
    pub limits: Limits,
    #[serde(default)]
    pub notifications: bool,
}
impl Server {
    pub fn validate(&self, p: &Privacy) -> Result<()> {
        self.limits.check()?;
        if self.label.trim().is_empty()
            || self.label.len() > 128
            || self.label.chars().any(char::is_control)
            || self.grants.tools.len() + self.grants.resources.len() + self.grants.prompts.len()
                > self.limits.descriptors as usize
        {
            return Err(Error::InvalidMessage);
        }
        let raw = encode(self)?;
        p.require_clean(std::str::from_utf8(&raw).map_err(|_| Error::InvalidMessage)?)?;
        p.require_clean(&self.label)?;
        for (key, rule) in &self.grants.tools {
            if !tool_name(key)
                || rule.alias.as_ref().is_some_and(|s| !valid_alias(s))
                || rule.restrict.len() > 64
                || rule.headers.len() > 16
            {
                return Err(Error::InvalidMessage);
            }
            for (field, value) in &rule.restrict {
                p.require_clean(field)?;
                p.validate_json(value)?
            }
        }
        for value in self.grants.resources.iter().chain(&self.grants.prompts) {
            if value.is_empty() || value.len() > 2048 || value.chars().any(char::is_control) {
                return Err(Error::InvalidMessage);
            }
            p.require_clean(value)?;
        }
        match &self.endpoint {
            Endpoint::Http {
                url, bearer, oauth, ..
            } => {
                if let Some(oauth) = oauth {
                    if *bearer
                        || !clean_id(&oauth.client_id)
                        || oauth.scopes.len() > 32
                        || oauth
                            .scopes
                            .iter()
                            .any(|s| !clean_id(s) || s.contains(['"', '\\']))
                    {
                        return Err(Error::InvalidMessage);
                    }
                    antigem_providers::plan::destination(&oauth.issuer)?;
                }
                antigem_providers::plan::destination(url)?;
            }
            Endpoint::Stdio {
                executable,
                sha256,
                directory,
                arguments,
                environment,
                credential_env,
                trusted_process,
            } => {
                if !trusted_process
                    || !std::path::Path::new(directory).is_absolute()
                    || !std::path::Path::new(executable).is_absolute()
                    || sha256.len() != 64
                    || !sha256.bytes().all(|c| c.is_ascii_hexdigit())
                    || arguments.len() > 64
                    || environment.len() > 32
                    || credential_env
                        .as_ref()
                        .is_some_and(|k| environment.contains_key(k))
                {
                    return Err(Error::Denied);
                }
                for name in environment.keys().chain(credential_env) {
                    if name.is_empty()
                        || name.len() > 128
                        || !name
                            .bytes()
                            .all(|c| c.is_ascii_uppercase() || c == b'_' || c.is_ascii_digit())
                        || [
                            "LD_",
                            "DYLD_",
                            "BASH",
                            "ENV",
                            "PYTHON",
                            "NODE_OPTIONS",
                            "GIT_",
                            "RUSTC",
                        ]
                        .iter()
                        .any(|v| name.starts_with(v))
                    {
                        return Err(Error::Denied);
                    }
                }
                for value in arguments
                    .iter()
                    .chain(environment.values())
                    .chain([directory, executable])
                {
                    if value.len() > 4096 || value.chars().any(char::is_control) {
                        return Err(Error::InvalidMessage);
                    }
                    p.require_clean(value)?;
                }
            }
            Endpoint::Host { .. } => {}
        }
        Ok(())
    }
}
fn valid_alias(name: &str) -> bool {
    name.starts_with("mcp_")
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
fn tool_name(name: &str) -> bool {
    (1..=128).contains(&name.len())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
}
fn digest(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn clean_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 512 && s.is_ascii() && s.bytes().all(|b| (33..=126).contains(&b))
}
