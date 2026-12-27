//! Project prepared, policy-checked messages onto one selected dialect.
//! Continuation material stays off the public event and persistence surfaces.
pub mod decode;
pub const NATIVE_SEARCH: &str = "antigem_tool_search";
use crate::{
    editor::{Dialect, Route},
    plan::{Plan, Profile},
};
use antigem_contract::*;
use antigem_engine::budget::{Budget, Kind, Lease};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    endpoint: String,
    account: AccountId,
    provider: ProviderId,
    profile: ProfileId,
    revision: u64,
    dialect: Dialect,
    model: String,
    secret_version: Option<u64>,
    scope: Option<crate::plan::Scope>,
}
impl Identity {
    pub fn from_profile(p: &Profile, version: Option<u64>) -> Result<Self> {
        Ok(Self {
            endpoint: p.route.build_url(p)?,
            account: p.account.clone(),
            provider: p.provider.clone(),
            profile: p.id.clone(),
            revision: p.revision,
            dialect: p.route.dialect,
            model: p.model.clone(),
            secret_version: version,
            scope: p.scope()?,
        })
    }
    pub fn from_plan(p: &Plan) -> Self {
        let m = p.manifest();
        Self {
            endpoint: p.endpoint().into(),
            account: m.account.clone(),
            provider: m.provider.clone(),
            profile: m.profile.clone(),
            revision: m.revision,
            dialect: m.dialect,
            model: m.model.clone(),
            secret_version: p.version(),
            scope: p.scope().cloned(),
        }
    }
}
#[derive(Default)]
pub struct Continuation {
    identity: Option<Identity>,
    by_call: BTreeMap<CallId, Vec<Value>>,
    groups: Vec<Vec<CallId>>,
    leases: Vec<Lease>,
    receipt: Option<RequestId>,
}
impl std::fmt::Debug for Continuation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Continuation")
            .field("groups", &self.groups.len())
            .field("protected", &!self.by_call.is_empty())
            .finish()
    }
}
impl Continuation {
    pub fn receipt(&self) -> Option<&RequestId> {
        self.receipt.as_ref()
    }
    pub fn protected(&self) -> bool {
        !self.by_call.is_empty()
    }
    pub fn check(&self, p: &Profile, version: Option<u64>) -> Result<()> {
        if let Some(id) = &self.identity {
            if *id != Identity::from_profile(p, version)? {
                return Err(Error::WrongBinding);
            }
        }
        Ok(())
    }
    pub fn extend(&mut self, mut other: Self) -> Result<()> {
        if other.identity.is_none() {
            return Ok(());
        }
        if self.identity.is_some() && self.identity != other.identity {
            return Err(Error::WrongBinding);
        }
        if self.groups.len() + other.groups.len() > 128 {
            return Err(Error::Budget);
        }
        if other
            .groups
            .iter()
            .flatten()
            .any(|id| self.groups.iter().flatten().any(|old| old == id))
        {
            return Err(Error::RequestConflict);
        }
        self.identity = other.identity;
        self.groups.append(&mut other.groups);
        self.by_call.append(&mut other.by_call);
        self.leases.append(&mut other.leases);
        self.receipt = other.receipt;
        Ok(())
    }
    fn record(&mut self, id: CallId, items: Vec<Value>) -> Result<()> {
        if !items.is_empty() {
            let len = bounded_json(&items, 128 << 10)?.len();
            self.leases.push(Budget::process().reserve(
                Kind::Request,
                None,
                len as u64 * 3 + 1024,
            )?);
            self.by_call.insert(id, items);
        }
        Ok(())
    }
}

fn field(v: &Value, name: &str) -> Result<String> {
    v[name].as_str().map(str::to_owned).ok_or(Error::Protocol)
}
fn alias<'a>(r: &'a Route, k: &'a str) -> &'a str {
    r.aliases.get(k).map_or(k, String::as_str)
}
fn convert_tools(r: &Route, tools: &[Value]) -> Result<Vec<Value>> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(tools.len());
    for value in tools {
        let f = &value["function"];
        let name = alias(r, f["name"].as_str().ok_or(Error::Protocol)?);
        if !seen.insert(name) {
            return Err(Error::RequestConflict);
        }
        let desc = f["description"].as_str().unwrap_or(name);
        let schema = &f["parameters"];
        out.push(match r.dialect{
            Dialect::ChatCompletions=>{let mut t=value.clone();t["function"]["name"]=json!(name);t}
            Dialect::Responses if name==NATIVE_SEARCH && r.client_search=>json!({"type":"tool_search","execution":"client","description":desc,"parameters":schema}),
            Dialect::Responses if name==NATIVE_SEARCH=>return Err(Error::Unsupported),
            Dialect::Responses=>json!({"type":"function","name":name,"description":desc,"parameters":schema,"strict":false}),
            Dialect::Messages=>json!({"name":name,"description":desc,"input_schema":schema}),
            Dialect::Gemini=>json!({"name":name,"description":desc,"parameters":schema}),
            Dialect::Converse=>json!({"toolSpec":{"name":name,"description":desc,"inputSchema":{"json":schema}}}),
            _=>return Err(Error::Unsupported),
        })
    }
    Ok(out)
}
fn message(d: Dialect, role: &str, parts: Vec<Value>) -> Value {
    if d == Dialect::Gemini {
        json!({"role":if role=="assistant"{"model"}else{role},"parts":parts})
    } else {
        json!({"role":role,"content":parts})
    }
}
pub(crate) fn project(p: &Profile, mut raw: Value, prior: Option<&Continuation>) -> Result<Value> {
    let r = &p.route;
    let d = r.dialect;
    let tools = convert_tools(r, raw["tools"].as_array().map_or(&[], Vec::as_slice))?;
    let source = raw["messages"].as_array_mut().ok_or(Error::Protocol)?;
    if matches!(d, Dialect::Embeddings) {
        if source.len() != 1 || source[0]["role"] != "user" {
            return Err(Error::Unsupported);
        }
        return Ok(json!({"model":p.model,"input":source[0]["content"]}));
    }
    if d == Dialect::Custom {
        let c = r.custom.as_ref().ok_or(Error::InvalidMessage)?;
        let mut out = json!({});
        out[&c.messages_key] = Value::Array(std::mem::take(source));
        out[&c.model_key] = json!(p.model);
        if p.stream {
            out["stream"] = true.into()
        }
        return Ok(out);
    }
    let mut system = vec![];
    let mut messages = vec![];
    let mut index = 0;
    while index < source.len() {
        let item = &source[index];
        let mut role = field(item, "role")?;
        if matches!(role.as_str(), "system" | "user") {
            if r.developer_role && role == "system" {
                role = "developer".into()
            }
            let text = field(item, "content")?;
            if matches!(d, Dialect::ChatCompletions | Dialect::Responses) {
                messages.push(json!({"role":role,"content":text}));
            } else {
                let part = if d == Dialect::Messages {
                    json!({"type":"text","text":text})
                } else {
                    json!({"text":text})
                };
                if role == "system" {
                    if !messages.is_empty() || text.is_empty() {
                        return Err(Error::Unsupported);
                    }
                    system.push(part);
                } else {
                    messages.push(message(d, "user", vec![part]));
                }
            }
            index += 1;
            continue;
        }
        let first_id = CallId::new(field(&item["tool_calls"][0], "id")?)?;
        let group = prior.and_then(|c| c.groups.iter().find(|g| g.first() == Some(&first_id)));
        let mut calls = vec![];
        let mut results = vec![];
        for slot in 0..group.map_or(1, Vec::len) {
            let c = source.get(index).ok_or(Error::Protocol)?;
            let pair = source.get(index + 1).ok_or(Error::Protocol)?;
            if c["role"] != "assistant" || pair["role"] != "tool" {
                return Err(Error::Protocol);
            }
            let call = &c["tool_calls"][0];
            let id = CallId::new(field(call, "id")?)?;
            if group.is_some_and(|g| g[slot] != id) || pair["tool_call_id"] != id.as_str() {
                return Err(Error::Protocol);
            }
            let f = &call["function"];
            let name = alias(r, f["name"].as_str().ok_or(Error::Protocol)?);
            let args = crate::json::parse(field(f, "arguments")?.as_bytes())?;
            let content = field(pair, "content")?;
            let opaque = prior.and_then(|c| c.by_call.get(&id));
            match d {
                Dialect::ChatCompletions => {
                    let mut t = call.clone();
                    t["function"]["name"] = json!(name);
                    calls.push(t);
                    results.push(pair.clone());
                }
                Dialect::Responses => {
                    if let Some(items) = opaque {
                        calls.extend(items.iter().cloned())
                    }
                    if name == NATIVE_SEARCH {
                        if !r.client_search {
                            return Err(Error::Unsupported);
                        }
                        let tools = match content.as_str() {
                            "blocked" | "denied" => vec![],
                            _ => {
                                let payload = crate::json::parse(content.as_bytes())?;
                                let tools = payload["tools"].as_array().ok_or(Error::Protocol)?;
                                if tools.len() > 64
                                    || tools.iter().any(|t| {
                                        t["type"] != "function"
                                            || !t["name"]
                                                .as_str()
                                                .is_some_and(|n| n.starts_with("mcp_"))
                                            || !t["parameters"].is_object()
                                            || t.get("defer_loading").is_some()
                                    })
                                {
                                    return Err(Error::Denied);
                                }
                                tools.clone()
                            }
                        };
                        calls.push(json!({"type":"tool_search_call","execution":"client","status":"completed","call_id":id,"arguments":args}));
                        results.push(json!({"type":"tool_search_output","execution":"client","status":"completed","call_id":id,"tools":tools}));
                    } else {
                        calls.push(json!({"type":"function_call","call_id":id,"name":name,"arguments":f["arguments"]}));
                        results.push(
                            json!({"type":"function_call_output","call_id":id,"output":content}),
                        );
                    }
                }
                Dialect::Messages => {
                    if let Some(parts) = opaque {
                        calls.extend(parts.iter().cloned())
                    }
                    calls.push(json!({"type":"tool_use","id":id,"name":name,"input":args}));
                    results.push(json!({"type":"tool_result","tool_use_id":id,"content":content}));
                }
                Dialect::Gemini => {
                    let mut part = json!({"functionCall":{"name":name,"args":args}});
                    let mut result =
                        json!({"functionResponse":{"name":name,"response":{"result":content}}});
                    if !id.as_str().starts_with("gem-local-") {
                        part["functionCall"]["id"] = json!(id);
                        result["functionResponse"]["id"] = json!(id);
                    }
                    if let Some(signature) = opaque.and_then(|items| items.first()) {
                        part["thoughtSignature"] = signature.clone();
                    }
                    calls.push(part);
                    results.push(result);
                }
                Dialect::Converse => {
                    calls.push(json!({"toolUse":{"toolUseId":id,"name":name,"input":args}}));
                    results
                        .push(json!({"toolResult":{"toolUseId":id,"content":[{"text":content}]}}));
                }
                _ => return Err(Error::Unsupported),
            }
            index += 2;
        }
        match d {
            Dialect::ChatCompletions => {
                messages.push(json!({"role":"assistant","tool_calls":calls}));
                messages.extend(results);
            }
            Dialect::Responses => {
                messages.extend(calls);
                messages.extend(results);
            }
            _ => {
                messages.push(message(d, "assistant", calls));
                messages.push(message(d, "user", results));
            }
        }
    }
    let mut out = json!({});
    if !d.caps().model_in_url {
        out["model"] = json!(p.model);
    }
    if p.stream && !d.caps().model_in_url {
        out["stream"] = true.into()
    }
    match d {
        Dialect::ChatCompletions => {
            out["messages"] = Value::Array(messages);
            if p.stream {
                out["stream_options"] = json!({"include_usage":true})
            }
        }
        Dialect::Responses => {
            out["input"] = Value::Array(messages);
        }
        Dialect::Messages => {
            if r.cache_system {
                let tail = system.last_mut().ok_or(Error::Unavailable)?;
                tail["cache_control"] = json!({"type":"ephemeral"});
            }
            if !system.is_empty() {
                out["system"] = Value::Array(system)
            }
            out["messages"] = Value::Array(messages);
            out["max_tokens"] = p.output_reserve.into();
        }
        Dialect::Gemini => {
            if !system.is_empty() {
                out["systemInstruction"] = json!({"parts":system});
            }
            out["contents"] = Value::Array(messages);
        }
        Dialect::Converse => {
            if !system.is_empty() {
                out["system"] = Value::Array(system)
            }
            out["messages"] = Value::Array(messages);
        }
        _ => return Err(Error::Unsupported),
    }
    if !tools.is_empty() {
        match d {
            Dialect::Gemini => out["tools"] = json!([{"functionDeclarations":tools}]),
            Dialect::Converse => out["toolConfig"] = json!({"tools":tools}),
            _ => out["tools"] = Value::Array(tools),
        }
    }
    Ok(out)
}

pub(crate) fn mask_private(value: &mut Value) {
    match value {
        Value::Array(items) => {
            for v in items {
                mask_private(v)
            }
        }
        Value::Object(fields) => {
            let thinking = matches!(
                fields.get("type").and_then(Value::as_str),
                Some("thinking" | "redacted_thinking")
            );
            for (key, item) in fields {
                if matches!(
                    key.as_str(),
                    "signature" | "thoughtSignature" | "encrypted_content"
                ) || (thinking && matches!(key.as_str(), "data" | "thinking"))
                {
                    *item = json!("[protected continuation]")
                } else {
                    mask_private(item)
                }
            }
        }
        _ => {}
    }
}
