//! Bounded data transformations. Only the session host can execute a call.
use antigem_contract::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Native,
    Code,
    Hybrid,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    Structured,
    Rhai,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub source_bytes: usize,
    pub operations: u64,
    pub compiled_nodes: usize,
    pub steps: u16,
    pub parallel: u16,
    pub active_ms: u64,
    pub approval_ms: u64,
    pub data_bytes: usize,
    pub result_bytes: usize,
    pub depth: u16,
    pub variables: usize,
    pub string_bytes: usize,
    pub items: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            source_bytes: 16384,
            operations: 100000,
            compiled_nodes: 1024,
            steps: 30,
            parallel: 4,
            active_ms: 60000,
            approval_ms: 60000,
            data_bytes: 4 << 20,
            result_bytes: 16384,
            depth: 16,
            variables: 32,
            string_bytes: 8192,
            items: 64,
        }
    }
}
impl Limits {
    pub fn validate(self) -> Result<()> {
        if !(128..=32768).contains(&self.source_bytes)
            || !(1..=2048).contains(&self.compiled_nodes)
            || !(1..=1000000).contains(&self.operations)
            || !(1..=64).contains(&self.steps)
            || !(1..=8).contains(&self.parallel)
            || !(1..=120000).contains(&self.active_ms)
            || !(1..=60000).contains(&self.approval_ms)
            || !(1024..=16 << 20).contains(&self.data_bytes)
            || !(64..=24576).contains(&self.result_bytes)
            || !(2..=24).contains(&self.depth)
            || !(1..=64).contains(&self.variables)
            || !(32..=16384).contains(&self.string_bytes)
            || !(1..=128).contains(&self.items)
        {
            return Err(Error::InvalidMessage);
        }
        Ok(())
    }
}

pub mod data;
#[cfg(feature = "scripting")]
mod script;
pub mod structured;
mod worker;
use antigem_engine::budget::{Budget, MIB};
use antigem_providers::privacy::Privacy;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
pub use worker::*;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Read,
    Write,
    RemoteRead,
    Remote,
}
impl Access {
    pub fn writes(self) -> bool {
        matches!(self, Self::Write | Self::Remote)
    }
    pub fn remote(self) -> bool {
        matches!(self, Self::RemoteRead | Self::Remote)
    }
}
/// The trusted host intersects this configuration with its current registry.
/// No user or model-provided argument may assign an effect classification.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    pub mode: Mode,
    pub languages: BTreeSet<String>,
    pub tools: BTreeSet<String>,
    pub direct: BTreeSet<String>,
    pub writes: bool,
    pub external: bool,
    pub forward_data: bool,
    pub limits: Limits,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            mode: Mode::Native,
            languages: BTreeSet::from(["structured".into()]),
            tools: ["search", "read_file", "list_files"]
                .into_iter()
                .map(String::from)
                .collect(),
            direct: ["read_file", "ask_user", "search"]
                .into_iter()
                .map(String::from)
                .collect(),
            writes: false,
            external: false,
            forward_data: false,
            limits: Limits::default(),
        }
    }
}
pub type Registry = BTreeMap<String, Access>;
fn eligible(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && !matches!(
            name,
            "execute_workflow"
                | "workflow"
                | "eval"
                | "run_process"
                | "git"
                | "shell"
                | "ask_user"
                | "spawn_agent"
                | "delegate"
                | "load_skill"
                | "read_output"
        )
}
impl Policy {
    pub fn resolve(&self, pool: &Budget, allowed: &Registry) -> Result<Resolved> {
        self.limits.validate()?;
        if self.mode == Mode::Native {
            return Err(Error::Denied);
        }
        if self.languages.is_empty()
            || self
                .languages
                .iter()
                .any(|s| s != "structured" && s != "rhai")
            || self.tools.len() > 128
            || self.direct.len() > 128
            || self.tools.iter().any(|name| !eligible(name))
        {
            return Err(Error::InvalidMessage);
        }
        if !cfg!(feature = "scripting") && self.languages.contains("rhai") {
            return Err(Error::Unsupported);
        }
        let mut registry = Registry::new();
        for name in &self.tools {
            if let Some(access) = allowed.get(name) {
                if (access.writes() && !self.writes) || (access.remote() && !self.external) {
                    continue;
                }
                registry.insert(name.clone(), *access);
            }
        }
        let settings = pool.policy().tools;
        let mut limits = self.limits;
        limits.data_bytes = limits
            .data_bytes
            .min((settings.workflow_mib * MIB) as usize);
        limits.parallel = limits.parallel.min(settings.parallel_reads as u16);
        if limits.parallel == 0 || registry.is_empty() {
            return Err(Error::Unavailable);
        }
        Ok(Resolved {
            registry,
            limits,
            policy: self.clone(),
        })
    }
    pub fn project(&self, tools: &mut BTreeMap<String, Value>, resolved: &Resolved) -> Result<()> {
        if self.mode == Mode::Native {
            return Ok(());
        }
        tools.retain(|name, _| {
            matches!(
                name.as_str(),
                "ask_user" | "search_tools" | "describe_tools" | "antigem_tool_search"
            ) || self.mode == Mode::Hybrid && self.direct.contains(name)
        });
        if tools
            .insert("execute_workflow".into(), resolved.schema())
            .is_some()
        {
            return Err(Error::RequestConflict);
        }
        Ok(())
    }
}
#[derive(Clone, Debug)]
pub struct Resolved {
    registry: Registry,
    limits: Limits,
    policy: Policy,
}
impl Resolved {
    pub fn limits(&self) -> Limits {
        self.limits
    }
    pub fn registry(&self) -> &Registry {
        &self.registry
    }
    pub fn schema(&self) -> Value {
        let mut props = json!({"workflow_id":{"type":"string","description":"Unique stable key. Never retry completed effects."},
            "language":{"type":"string","enum":self.policy.languages}});
        if self.policy.languages.contains("structured") {
            props["steps"] = json!({"type":"array","items":{"type":"object"},"description":"Example [{\"op\":\"call\",\"tool\":\"list_files\",\"args\":{},\"as\":\"page\"}]"});
            props["output"] = json!({"description":"Literal or reference such as {\"$\":\"page\",\"path\":\"/files\"}"});
        }
        if self.policy.languages.contains("rhai") {
            props["source"] = json!({"type":"string","description":"Example let x=tool(\"list_files\", #{}); return get(x,\"/files\");"});
        }
        json!({"name":"execute_workflow","description":format!("Bounded local workflow, up to {} operations. Each tool action is checked. Available: {}",self.limits.steps,self.registry.keys().cloned().collect::<Vec<_>>().join(", ")),
            "parameters":{"type":"object","properties":props,"required":["workflow_id","language"],"additionalProperties":false}})
    }
    pub fn prepare(&self, args: &Value, privacy: &Privacy) -> Result<Plan> {
        let bytes = bounded_json(args, self.limits.source_bytes)?;
        privacy.validate_json(args)?;
        let raw = antigem_providers::json::parse(&bytes)?;
        if raw.get("language").and_then(Value::as_str) == Some("structured") {
            let mut remaining = self.limits.compiled_nodes;
            fn count(v: &Value, n: &mut usize, depth: u16) -> Result<()> {
                *n = n.checked_sub(1).ok_or(Error::Budget)?;
                if depth == 0 {
                    return Err(Error::TooLarge);
                }
                match v {
                    Value::Array(a) => {
                        for value in a {
                            count(value, n, depth - 1)?
                        }
                    }
                    Value::Object(o) => {
                        for value in o.values() {
                            count(value, n, depth - 1)?
                        }
                    }
                    _ => {}
                }
                Ok(())
            }
            count(&raw, &mut remaining, self.limits.depth + 4)?;
        }
        let spec: Input = serde_json::from_value(raw).map_err(|_| Error::InvalidMessage)?;
        let (id, program) = match spec {
            Input::Structured {
                workflow_id,
                steps,
                output,
            } if self.policy.languages.contains("structured") => {
                if steps.is_empty() || steps.len() > self.limits.steps as usize * 4 {
                    return Err(Error::InvalidMessage);
                }
                structured::validate(&steps, &output, self)?;
                (workflow_id, Program::Structured(steps, output))
            }
            #[cfg(feature = "scripting")]
            Input::Rhai {
                workflow_id,
                source,
            } if self.policy.languages.contains("rhai") => {
                if source.trim().is_empty() {
                    return Err(Error::InvalidMessage);
                }
                (workflow_id, Program::Rhai(source))
            }
            _ => return Err(Error::Denied),
        };
        let digest = fingerprint(&bytes);
        Ok(Plan {
            id,
            digest,
            program,
            options: self.clone(),
            source_bytes: bytes.len(),
        })
    }
}
#[derive(Deserialize)]
#[serde(tag = "language", rename_all = "snake_case", deny_unknown_fields)]
enum Input {
    Structured {
        workflow_id: RequestId,
        steps: Vec<structured::Step>,
        output: Value,
    },
    #[cfg(feature = "scripting")]
    Rhai {
        workflow_id: RequestId,
        source: String,
    },
}
enum Program {
    Structured(Vec<structured::Step>, Value),
    #[cfg(feature = "scripting")]
    Rhai(String),
}
pub struct Plan {
    id: RequestId,
    digest: String,
    program: Program,
    options: Resolved,
    source_bytes: usize,
}
impl Plan {
    pub fn id(&self) -> &RequestId {
        &self.id
    }
    pub fn digest(&self) -> &str {
        &self.digest
    }
    pub fn language(&self) -> Language {
        match &self.program {
            Program::Structured(..) => Language::Structured,
            #[cfg(feature = "scripting")]
            Program::Rhai(_) => Language::Rhai,
        }
    }
    pub fn limits(&self) -> Limits {
        self.options.limits
    }
}
pub fn fingerprint(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
