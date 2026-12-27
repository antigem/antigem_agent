//! Bounded Chat Completions decoder. Only complete provider responses can
//! release an executable call. A draft reports a length, never raw arguments.
use crate::{json::parse, privacy::Privacy};
use antigem_contract::*;
use antigem_engine::{Call, Frame};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const MAX_EVENT: usize = 1 << 20;
const MAX_ARGUMENT: usize = 128 << 10;
#[derive(Default)]
struct Draft {
    id: Option<CallId>,
    name: String,
    args: String,
}
#[derive(Default)]
pub struct Batch {
    pub frames: Vec<Frame>,
    pub progress: bool,
}
pub struct Decoder {
    stream: bool,
    left: usize,
    privacy: Privacy,
    line: Vec<u8>,
    data: Vec<u8>,
    cr: bool,
    drafts: BTreeMap<u64, Draft>,
    text: String,
    usage: Option<(u64, u64)>,
    finish: Option<String>,
    done: bool,
    response_id: Option<String>,
    private_block: bool,
    poisoned: bool,
}
impl Decoder {
    pub fn new(stream: bool, max_bytes: usize, privacy: Privacy) -> Self {
        Self {
            stream,
            left: max_bytes.min(16 << 20),
            privacy,
            line: vec![],
            data: vec![],
            cr: false,
            drafts: BTreeMap::new(),
            text: String::new(),
            usage: None,
            finish: None,
            done: false,
            response_id: None,
            private_block: false,
            poisoned: false,
        }
    }
    pub fn complete(&self) -> bool {
        self.done && !self.poisoned
    }
    pub fn feed(&mut self, bytes: &[u8]) -> Result<Batch> {
        if self.poisoned {
            return Err(Error::Protocol);
        }
        self.poisoned = true;
        self.left = self.left.checked_sub(bytes.len()).ok_or(Error::TooLarge)?;
        let mut out = Batch::default();
        if !self.stream {
            self.data.extend_from_slice(bytes)
        } else {
            for &b in bytes {
                if std::mem::take(&mut self.cr) && b == b'\n' {
                    continue;
                }
                match b {
                    b'\n' | b'\r' => {
                        self.cr = b == b'\r';
                        self.consume_line(&mut out)?;
                    }
                    _ => {
                        if self.line.len() >= MAX_EVENT {
                            return Err(Error::TooLarge);
                        }
                        self.line.push(b);
                    }
                }
            }
        }
        self.poisoned = false;
        Ok(out)
    }
    fn consume_line(&mut self, out: &mut Batch) -> Result<()> {
        let line = std::str::from_utf8(&self.line).map_err(|_| Error::Protocol)?;
        if line.is_empty() {
            if !self.data.is_empty() {
                self.data.pop();
                if self.done {
                    return Err(Error::Protocol);
                }
                if self.data == b"[DONE]" {
                    if self.finish.is_none() {
                        return Err(Error::Protocol);
                    }
                    self.done = true;
                } else {
                    let value = parse(&self.data)?;
                    self.chunk(value, out)?;
                }
                self.data.clear();
            }
        } else if let Some(data) = line.strip_prefix("data:") {
            if self.done || self.data.len() + data.len() > MAX_EVENT {
                return Err(Error::Protocol);
            }
            self.data
                .extend_from_slice(data.strip_prefix(' ').unwrap_or(data).as_bytes());
            self.data.push(b'\n');
        } else if !line.starts_with(':')
            && !line.starts_with("event:")
            && !line.starts_with("id:")
            && !line.starts_with("retry:")
        {
            return Err(Error::Protocol);
        }
        self.line.clear();
        Ok(())
    }
    fn flush_text(&mut self, out: &mut Batch) {
        if !self.text.is_empty() {
            let clean = self.privacy.clean(&self.text);
            if self.private_block {
                if self.text.contains("-----END ") && self.text.contains("PRIVATE KEY-----") {
                    self.private_block = false;
                }
                self.text.clear();
                return;
            }
            if clean == "[redacted private key]" {
                self.private_block = true;
            }
            self.text.clear();
            if !clean.is_empty() {
                out.frames.push(Frame::Text(clean));
            }
        }
    }
    fn chunk(&mut self, value: Value, out: &mut Batch) -> Result<()> {
        if !value["error"].is_null() {
            return Err(classify_error(&value));
        }
        if let Some(id) = value["id"].as_str() {
            if id.len() > 256 || self.response_id.as_ref().is_some_and(|old| old != id) {
                return Err(Error::Protocol);
            }
            self.response_id.get_or_insert_with(|| id.to_string());
        }
        if !value["usage"].is_null() {
            let usage = &value["usage"];
            let pair = (
                usage["prompt_tokens"].as_u64().ok_or(Error::Protocol)?,
                usage["completion_tokens"].as_u64().ok_or(Error::Protocol)?,
            );
            if let Some(old) = self.usage {
                if pair != old {
                    return Err(Error::Protocol);
                }
            } else {
                self.usage = Some(pair);
                out.frames.push(Frame::Usage {
                    input: pair.0,
                    output: pair.1,
                });
            }
        }
        let choices = value["choices"].as_array().ok_or(Error::Protocol)?;
        if choices.is_empty() && self.stream && !value["usage"].is_null() {
            return Ok(());
        }
        if choices.len() != 1 || self.finish.is_some() {
            return Err(Error::Protocol);
        }
        let choice = &choices[0];
        if choice.get("index").is_some_and(|v| v != 0) {
            return Err(Error::Protocol);
        }
        let msg = &choice[if self.stream { "delta" } else { "message" }];
        if !msg.is_object()
            || msg.get("role").is_some_and(|v| v != "assistant")
            || !msg["function_call"].is_null()
        {
            return Err(Error::Protocol);
        }
        for field in ["content", "refusal"] {
            if msg[field].is_null() {
                continue;
            }
            let text = msg[field].as_str().ok_or(Error::Protocol)?;
            if !text.is_empty() {
                out.progress = true;
            }
            // Scan only complete records so a secret split across frames cannot leak.
            for segment in text.split_inclusive('\n') {
                self.text.push_str(segment);
                if self.text.len() > 128 << 10 {
                    return Err(Error::TooLarge);
                }
                if segment.ends_with('\n') {
                    self.flush_text(out)
                }
            }
        }
        if !msg["tool_calls"].is_null() {
            let calls = msg["tool_calls"].as_array().ok_or(Error::Protocol)?;
            for (i, t) in calls.iter().enumerate() {
                let index = if self.stream {
                    t["index"].as_u64().ok_or(Error::Protocol)?
                } else {
                    i as u64
                };
                if index >= 32 || t.get("type").is_some_and(|v| v != "function") {
                    return Err(Error::Protocol);
                }
                let d = self.drafts.entry(index).or_default();
                if let Some(id) = t.get("id").filter(|id| !id.is_null()) {
                    let id = id.as_str().ok_or(Error::Protocol)?;
                    self.privacy.require_clean(id)?;
                    if d.id.replace(CallId::new(id)?).is_some() {
                        return Err(Error::Protocol);
                    }
                }
                let f = &t["function"];
                if !f.is_object() {
                    return Err(Error::Protocol);
                }
                if let Some(name) = f.get("name").filter(|v| !v.is_null()) {
                    let name = name.as_str().ok_or(Error::Protocol)?;
                    if !d.name.is_empty()
                        || name.len() > 128
                        || !name
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
                    {
                        return Err(Error::Protocol);
                    }
                    self.privacy.require_clean(name)?;
                    d.name = name.into();
                }
                if let Some(arg) = f.get("arguments").filter(|v| !v.is_null()) {
                    let arg = arg.as_str().ok_or(Error::Protocol)?;
                    if d.args.len() + arg.len() > MAX_ARGUMENT {
                        return Err(Error::TooLarge);
                    }
                    d.args.push_str(arg);
                    if !arg.is_empty() {
                        out.progress = true;
                        if let Some(id) = &d.id {
                            out.frames.push(Frame::Draft {
                                call: id.clone(),
                                bytes: d.args.len() as u32,
                            })
                        }
                    }
                }
            }
        }
        if !choice["finish_reason"].is_null() {
            let reason = choice["finish_reason"].as_str().ok_or(Error::Protocol)?;
            if !matches!(reason, "stop" | "tool_calls" | "length" | "content_filter") {
                return Err(Error::Protocol);
            }
            self.finish = Some(reason.into());
            out.progress = true;
        }
        Ok(())
    }
    pub fn partial(&mut self) -> Vec<Frame> {
        let mut out = Batch::default();
        self.flush_text(&mut out);
        out.frames
    }
    pub fn finish(mut self) -> Result<Batch> {
        if self.poisoned {
            return Err(Error::Protocol);
        }
        let mut out = Batch::default();
        if !self.stream {
            let value = parse(&self.data)?;
            self.chunk(value, &mut out)?;
        } else if !self.done || !self.line.is_empty() || !self.data.is_empty() {
            return Err(Error::Interrupted);
        }
        self.flush_text(&mut out);
        let terminal = match self.finish.as_deref() {
            Some("stop") if self.drafts.is_empty() => Frame::Done,
            Some("length") => Frame::Failed(Error::Budget),
            Some("content_filter") => Frame::Failed(Error::Denied),
            Some("tool_calls") if !self.drafts.is_empty() => {
                let mut seen = BTreeSet::new();
                let mut calls = vec![];
                for (idx, d) in self.drafts {
                    let id = d.id.ok_or(Error::Protocol)?;
                    if idx != calls.len() as u64 || d.name.is_empty() || !seen.insert(id.clone()) {
                        return Err(Error::Protocol);
                    }
                    let arguments = parse(d.args.as_bytes())?;
                    if !arguments.is_object() {
                        return Err(Error::Protocol);
                    }
                    self.privacy.validate_json(&arguments)?;
                    calls.push(Call {
                        id,
                        name: d.name,
                        arguments,
                    });
                }
                Frame::Calls(calls)
            }
            _ => return Err(Error::Protocol),
        };
        out.frames.push(terminal);
        Ok(out)
    }
}
pub fn classify_error(value: &Value) -> Error {
    match value["error"]["code"].as_str() {
        Some("invalid_api_key" | "expired_token") => Error::Authentication,
        Some("insufficient_quota" | "billing_hard_limit_reached") => Error::Budget,
        Some("rate_limit_exceeded") => Error::RateLimited,
        _ => Error::Protocol,
    }
}
