//! A bounded JSON Schema subset. Unknown validation keywords, cycles, network
//! references and unbounded regular expressions are refused at discovery.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use regex_lite::RegexBuilder;

#[derive(Debug)]
pub struct Schema {
    root: Value,
    depth: u16,
    headers: BTreeMap<String, Vec<String>>,
}
pub fn header_value(s: &str) -> Result<String> {
    if s.len() > 4096 {
        return Err(Error::TooLarge);
    }
    if s.trim() != s
        || !s.bytes().all(|b| (32..=126).contains(&b) || b == b'\t')
        || s.starts_with("=?base64?") && s.ends_with("?=")
    {
        Ok(format!("=?base64?{}?=", STANDARD.encode(s)))
    } else {
        Ok(s.into())
    }
}
fn pattern(value: &Value) -> Result<regex_lite::Regex> {
    let s = value
        .as_str()
        .filter(|s| s.len() <= 512)
        .ok_or(Error::InvalidMessage)?;
    RegexBuilder::new(s)
        .size_limit(32768)
        .build()
        .map_err(|_| Error::Unsupported)
}
fn type_ok(name: &str, v: &Value) -> bool {
    match name {
        "integer" => v.is_i64() || v.is_u64(),
        "number" => v.is_number(),
        "array" => v.is_array(),
        "object" => v.is_object(),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        "string" => v.is_string(),
        _ => false,
    }
}
impl Schema {
    pub fn new(value: &Value, limits: Limits, http: bool) -> Result<Self> {
        bounded_json(value, limits.schema_bytes)?;
        if value["type"] != "object" {
            return Err(Error::Unsupported);
        }
        let mut out = Self {
            root: value.clone(),
            depth: limits.schema_depth,
            headers: BTreeMap::new(),
        };
        let mut units = 2048;
        out.check(value, &mut units, 0, &mut vec![], http, true)?;
        Ok(out)
    }
    pub fn json(&self) -> &Value {
        &self.root
    }
    fn check(
        &mut self,
        node: &Value,
        units: &mut usize,
        depth: u16,
        path: &mut Vec<String>,
        http: bool,
        direct: bool,
    ) -> Result<()> {
        *units = units.checked_sub(1).ok_or(Error::TooLarge)?;
        if depth > self.depth {
            return Err(Error::TooLarge);
        }
        if node.is_boolean() {
            return Ok(());
        }
        let fields = node.as_object().ok_or(Error::Protocol)?;
        for (k, v) in fields {
            match k.as_str() {
                "description" | "title" | "$comment" | "$id" | "$schema" if v.is_string() => {}
                "default" | "examples" | "deprecated" | "readOnly" | "writeOnly" => {}
                "type" => {
                    let kinds = v.as_array().map_or(std::slice::from_ref(v), Vec::as_slice);
                    if kinds.is_empty()
                        || kinds.iter().any(|t| {
                            !matches!(
                                t.as_str(),
                                Some(
                                    "integer"
                                        | "number"
                                        | "array"
                                        | "object"
                                        | "boolean"
                                        | "null"
                                        | "string"
                                )
                            )
                        })
                    {
                        return Err(Error::Unsupported);
                    }
                }
                "properties" | "$defs" | "definitions" => {
                    for (key, sub) in v.as_object().ok_or(Error::Protocol)? {
                        if key.is_empty() || key.len() > 256 {
                            return Err(Error::InvalidMessage);
                        }
                        path.push(key.clone());
                        self.check(
                            sub,
                            units,
                            depth + 1,
                            path,
                            http,
                            direct && k == "properties",
                        )?;
                        path.pop();
                    }
                }
                "$ref" => {
                    let sub = self.reference(v)?.clone();
                    self.check(&sub, units, depth + 1, path, http, false)?;
                }
                "items" | "additionalProperties" | "not" => {
                    self.check(v, units, depth + 1, path, http, false)?
                }
                "oneOf" | "anyOf" | "allOf" => {
                    for sub in v
                        .as_array()
                        .filter(|a| !a.is_empty() && a.len() <= 32)
                        .ok_or(Error::Protocol)?
                    {
                        self.check(sub, units, depth + 1, path, http, false)?
                    }
                }
                "required" if v.as_array().is_some_and(|a| a.iter().all(Value::is_string)) => {}
                "enum"
                    if v.as_array()
                        .is_some_and(|a| !a.is_empty() && a.len() <= 512) => {}
                "const" => {}
                "uniqueItems" if v.is_boolean() => {}
                "minimum" | "maximum" | "exclusiveMinimum" | "exclusiveMaximum"
                    if v.is_number() => {}
                "minItems" | "maxItems" | "minLength" | "maxLength" | "minProperties"
                | "maxProperties"
                    if v.is_u64() => {}
                "pattern" => {
                    pattern(v)?;
                }
                "x-mcp-header" if !http => {}
                "x-mcp-header" => {
                    let name = v
                        .as_str()
                        .filter(|name| !name.is_empty() && name.len() <= 96)
                        .ok_or(Error::InvalidMessage)?;
                    let header = format!("mcp-param-{name}").to_ascii_lowercase();
                    if !direct
                        || path.is_empty()
                        || self.headers.len() >= 16
                        || http::HeaderName::from_bytes(header.as_bytes()).is_err()
                        || !matches!(
                            node["type"].as_str(),
                            Some("string" | "integer" | "boolean")
                        )
                        || self.headers.insert(header, path.clone()).is_some()
                    {
                        return Err(Error::Denied);
                    }
                }
                _ => return Err(Error::Unsupported),
            }
        }
        Ok(())
    }
    fn reference(&self, v: &Value) -> Result<&Value> {
        let ptr = v
            .as_str()
            .and_then(|v| v.strip_prefix('#'))
            .ok_or(Error::Unsupported)?;
        if !ptr.starts_with("/$defs/") && !ptr.starts_with("/definitions/") {
            return Err(Error::Unsupported);
        }
        self.root.pointer(ptr).ok_or(Error::Protocol)
    }
    pub fn headers(
        &self,
        args: &Value,
        allowed: &BTreeSet<String>,
    ) -> Result<BTreeMap<String, String>> {
        let mut headers = BTreeMap::new();
        let mut bytes = 0;
        for (header, path) in &self.headers {
            let Some(value) = path.iter().try_fold(args, |v, k| v.get(k)) else {
                continue;
            };
            if !allowed
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&header["mcp-param-".len()..]))
            {
                return Err(Error::Denied);
            }
            let text = match value {
                Value::String(s) => header_value(s)?,
                Value::Number(n) if n.as_i64().is_some_and(|n| n.unsigned_abs() < (1 << 53)) => {
                    n.to_string()
                }
                Value::Bool(b) => b.to_string(),
                _ => return Err(Error::InvalidMessage),
            };
            bytes += text.len() + header.len();
            if bytes > 8192 {
                return Err(Error::TooLarge);
            }
            headers.insert(header.clone(), text);
        }
        Ok(headers)
    }
    pub fn validate(&self, args: &Value) -> Result<()> {
        let mut units = 32768;
        if self.matches(&self.root, args, &mut units, 0)? {
            Ok(())
        } else {
            Err(Error::InvalidMessage)
        }
    }
    fn matches(&self, node: &Value, data: &Value, units: &mut usize, depth: u16) -> Result<bool> {
        *units = units.checked_sub(1).ok_or(Error::TooLarge)?;
        if depth > self.depth {
            return Err(Error::TooLarge);
        }
        if let Some(flag) = node.as_bool() {
            return Ok(flag);
        }
        let go = |s: &Value, d: &Value, c: &mut usize| self.matches(s, d, c, depth + 1);
        if let Some(kind) = node.get("type") {
            let kinds = kind
                .as_array()
                .map_or(std::slice::from_ref(kind), Vec::as_slice);
            if !kinds
                .iter()
                .any(|v| type_ok(v.as_str().unwrap_or(""), data))
            {
                return Ok(false);
            }
        }
        if node.get("const").is_some_and(|v| v != data)
            || node["enum"].as_array().is_some_and(|a| !a.contains(data))
        {
            return Ok(false);
        }
        if let Some(v) = node.get("$ref") {
            if !go(self.reference(v)?, data, units)? {
                return Ok(false);
            }
        }
        if let Some(v) = node.get("not") {
            if go(v, data, units)? {
                return Ok(false);
            }
        }
        for k in ["oneOf", "allOf", "anyOf"] {
            if let Some(options) = node[k].as_array() {
                let mut hit = 0;
                for sub in options {
                    hit += usize::from(go(sub, data, units)?)
                }
                if hit == 0 || k == "oneOf" && hit != 1 || k == "allOf" && hit != options.len() {
                    return Ok(false);
                }
            }
        }
        let within = |n: usize, lo: &str, hi: &str| {
            node[lo].as_u64().is_none_or(|min| min <= n as u64)
                && node[hi].as_u64().is_none_or(|max| max >= n as u64)
        };
        match data {
            Value::Object(obj) => {
                if !within(obj.len(), "minProperties", "maxProperties")
                    || node["required"].as_array().is_some_and(|keys| {
                        keys.iter()
                            .any(|k| !obj.contains_key(k.as_str().unwrap_or("")))
                    })
                {
                    return Ok(false);
                }
                for (k, v) in obj {
                    if let Some(sub) = node["properties"]
                        .get(k)
                        .or_else(|| node.get("additionalProperties"))
                    {
                        if !go(sub, v, units)? {
                            return Ok(false);
                        }
                    }
                }
            }
            Value::Array(list) => {
                if !within(list.len(), "minItems", "maxItems") {
                    return Ok(false);
                }
                if node["uniqueItems"] == true {
                    if list.len() > 256 {
                        return Err(Error::TooLarge);
                    }
                    for (i, v) in list.iter().enumerate() {
                        if list[..i].contains(v) {
                            return Ok(false);
                        }
                    }
                }
                if let Some(sub) = node.get("items") {
                    for v in list {
                        if !go(sub, v, units)? {
                            return Ok(false);
                        }
                    }
                }
            }
            Value::Number(n) => {
                let value = n.as_f64().ok_or(Error::InvalidMessage)?;
                if value.abs() >= 9007199254740992.0
                    || node["minimum"].as_f64().is_some_and(|n| value < n)
                    || node["maximum"].as_f64().is_some_and(|n| value > n)
                    || node["exclusiveMinimum"]
                        .as_f64()
                        .is_some_and(|n| value <= n)
                    || node["exclusiveMaximum"]
                        .as_f64()
                        .is_some_and(|n| value >= n)
                {
                    return Ok(false);
                }
            }
            Value::String(s) => {
                if !within(s.chars().count(), "minLength", "maxLength") {
                    return Ok(false);
                }
                if let Some(rule) = node.get("pattern") {
                    if !pattern(rule)?.is_match(s) {
                        return Ok(false);
                    }
                }
            }
            _ => {}
        }
        Ok(true)
    }
}
