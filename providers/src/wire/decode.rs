//! Untrusted bytes -> bounded, provisional records -> one confirmed outcome.
use super::*;
use crate::{
    chat::{self, Batch},
    editor::{Framing, Units},
    json::parse,
    privacy::Privacy,
};
use antigem_engine::{Call, Frame};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
};

pub struct Decoded {
    pub batch: Batch,
    pub continuation: Continuation,
    pub usage: Option<Units>,
    pub embedding: Option<Vec<f32>>,
}
#[derive(Default)]
struct Block {
    item: Value,
    args: String,
    ended: bool,
    arguments_done: bool,
}
struct Stream {
    client_search: bool,
    prior_calls: usize,
    limits: antigem_engine::budget::Provider,
    left: usize,
    stream: bool,
    line: Vec<u8>,
    data: Vec<u8>,
    cr: bool,
    events: BTreeMap<u64, u64>,
    blocks: BTreeMap<u64, Block>,
    calls: Vec<Call>,
    opaque: Vec<Value>,
    continuation: Continuation,
    usage: Option<Units>,
    text: String,
    total_draft: usize,
    started: bool,
    done: bool,
    stop: Option<String>,
    emitted: bool,
    failed: bool,
    privacy: Privacy,
    private_block: bool,
    embedding: Option<Vec<f32>>,
}
fn num(v: &Value, k: &str) -> Result<u64> {
    v.get(k)
        .map_or(Ok(0), |v| v.as_u64().ok_or(Error::Protocol))
}
fn required(v: &Value, k: &str) -> Result<u64> {
    v[k].as_u64().ok_or(Error::Protocol)
}
fn sum(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b).ok_or(Error::Protocol)
}
fn classify(v: &Value) -> Error {
    match v["error"]["type"]
        .as_str()
        .or_else(|| v["error"]["status"].as_str())
    {
        Some("rate_limit_error" | "RESOURCE_EXHAUSTED") => Error::RateLimited,
        Some("authentication_error" | "UNAUTHENTICATED") => Error::Authentication,
        Some("permission_error" | "PERMISSION_DENIED") => Error::Denied,
        Some("overloaded_error") => Error::Unavailable,
        _ => chat::classify_error(v),
    }
}
pub struct Decoder {
    route: Route,
    chat: Option<chat::Decoder>,
    state: Stream,
}
impl Decoder {
    pub fn for_plan(plan: &Plan, guard: Privacy) -> Self {
        let mut decoder = Self::new(
            plan.route(),
            plan.stream(),
            plan.max_response_bytes(),
            Identity::from_plan(plan),
            guard,
        );
        decoder.state.prior_calls = plan.manifest().previous_calls;
        decoder
    }
    pub fn for_profile(p: &Profile, version: Option<u64>, guard: Privacy) -> Result<Self> {
        p.validate()?;
        Ok(Self::new(
            &p.route,
            p.stream,
            p.max_response_bytes,
            Identity::from_profile(p, version)?,
            guard,
        ))
    }
    fn new(route: &Route, stream: bool, max: usize, identity: Identity, guard: Privacy) -> Self {
        let limits = Budget::process().policy().provider;
        let inner = (route.dialect == Dialect::ChatCompletions)
            .then(|| chat::Decoder::new(stream, max, guard.clone()));
        Self {
            route: route.clone(),
            chat: inner,
            state: Stream {
                client_search: route.client_search,
                prior_calls: 0,
                limits,
                left: max.min(limits.max_response_bytes as usize),
                stream,
                line: vec![],
                data: vec![],
                cr: false,
                events: BTreeMap::new(),
                blocks: BTreeMap::new(),
                calls: vec![],
                opaque: vec![],
                continuation: Continuation {
                    identity: Some(identity),
                    ..Default::default()
                },
                usage: None,
                text: String::new(),
                total_draft: 0,
                started: false,
                done: false,
                stop: None,
                emitted: false,
                failed: false,
                privacy: guard,
                private_block: false,
                embedding: None,
            },
        }
    }
    pub fn can_display(&self, text: &str) -> bool {
        self.state.privacy.require_clean(text).is_ok()
    }
    pub fn complete(&self) -> bool {
        if let Some(chat) = &self.chat {
            return chat.complete();
        }
        self.state.done
            && !self.state.failed
            && self.route.framing != Framing::JsonArray
            && self.route.dialect != Dialect::Gemini
    }
    pub fn partial(&mut self) -> Vec<Frame> {
        if let Some(chat) = &mut self.chat {
            return chat.partial();
        }
        let mut batch = Batch::default();
        self.state.flush(&mut batch);
        batch.frames
    }
    pub fn feed(&mut self, bytes: &[u8]) -> Result<Batch> {
        if let Some(chat) = &mut self.chat {
            let batch = chat.feed(bytes)?;
            if batch.details.is_some() {
                self.state.usage = batch.details;
            }
            return Ok(batch);
        }
        if self.state.failed {
            return Err(Error::Protocol);
        }
        self.state.failed = true;
        let batch = self.state.feed(&self.route, bytes)?;
        self.state.failed = false;
        Ok(batch)
    }
    pub fn finish(self) -> Result<Batch> {
        Ok(self.finish_with_details()?.batch)
    }
    pub fn finish_with_details(mut self) -> Result<Decoded> {
        let mut batch = if let Some(chat) = self.chat.take() {
            let batch = chat.finish()?;
            self.state.usage = batch.details.or(self.state.usage);
            batch
        } else {
            self.state.finish(&self.route)?
        };
        if let Some(Frame::Calls(calls)) = batch.frames.last_mut() {
            for call in calls.iter_mut() {
                if let Some((original, _)) =
                    self.route.aliases.iter().find(|(_, v)| **v == call.name)
                {
                    call.name = original.clone()
                } else if self.route.aliases.contains_key(&call.name) {
                    return Err(Error::Denied);
                }
            }
            self.state
                .continuation
                .groups
                .push(calls.iter().map(|c| c.id.clone()).collect());
        }
        Ok(Decoded {
            batch,
            continuation: self.state.continuation,
            usage: self.state.usage,
            embedding: self.state.embedding,
        })
    }
}
impl Stream {
    fn feed(&mut self, route: &Route, bytes: &[u8]) -> Result<Batch> {
        self.left = self.left.checked_sub(bytes.len()).ok_or(Error::TooLarge)?;
        let mut out = Batch::default();
        let max = self.limits.event_kib as usize * 1024;
        if !self.stream || route.framing == Framing::JsonArray {
            if self.data.len() + bytes.len() > max {
                return Err(Error::TooLarge);
            }
            self.data.extend_from_slice(bytes);
            return Ok(out);
        }
        for &b in bytes {
            if std::mem::take(&mut self.cr) && b == b'\n' {
                continue;
            }
            if !matches!(b, b'\n' | b'\r') {
                if self.line.len() >= max {
                    return Err(Error::TooLarge);
                }
                self.line.push(b);
                continue;
            }
            self.cr = b == b'\r';
            if route.framing == Framing::Ndjson {
                if !self.line.is_empty() {
                    let value = parse(&self.line)?;
                    self.receive(route, &value, &mut out)?;
                }
            } else if self.line.is_empty() {
                if !self.data.is_empty() {
                    self.data.pop();
                    if self.data == b"[DONE]" {
                        if !self.done {
                            return Err(Error::Interrupted);
                        }
                    } else {
                        let value = parse(&self.data)?;
                        self.receive(route, &value, &mut out)?;
                    }
                    self.data.clear();
                }
            } else if let Some(raw) = self.line.strip_prefix(b"data:") {
                if self.data.len() + raw.len() > max {
                    return Err(Error::TooLarge);
                }
                self.data
                    .extend_from_slice(raw.strip_prefix(b" ").unwrap_or(raw));
                self.data.push(b'\n');
            } else if ![b":".as_slice(), b"id:", b"event:", b"retry:"]
                .iter()
                .any(|prefix| self.line.starts_with(prefix))
            {
                return Err(Error::Protocol);
            }
            self.line.clear();
            if out.frames.len() > 1024 {
                return Err(Error::TooLarge);
            }
        }
        Ok(out)
    }
    fn flush(&mut self, out: &mut Batch) {
        let clean = self.privacy.clean(&self.text);
        if self.private_block {
            if self.text.contains("-----END ") && self.text.contains("PRIVATE KEY-----") {
                self.private_block = false;
            }
            self.text.clear();
            return;
        }
        if clean == "[redacted private key]" {
            self.private_block = true
        }
        self.text.clear();
        let mut tail = clean.as_str();
        while !tail.is_empty() {
            let mut n = tail.len().min(32768);
            while !tail.is_char_boundary(n) {
                n -= 1;
            }
            if let Some(Frame::Text(previous)) = out
                .frames
                .last_mut()
                .filter(|f| matches!(f,Frame::Text(s) if s.len()+n<=32768))
            {
                previous.push_str(&tail[..n]);
            } else {
                out.frames.push(Frame::Text(tail[..n].into()));
            }
            tail = &tail[n..];
        }
    }
    fn public(&mut self, text: &str, out: &mut Batch) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        self.emitted = true;
        out.progress = true;
        for part in text.split_inclusive('\n') {
            if self.text.len() + part.len() > self.limits.event_kib as usize * 1024 {
                return Err(Error::TooLarge);
            }
            self.text.push_str(part);
            if part.ends_with('\n') {
                self.flush(out)
            }
        }
        Ok(())
    }
    fn set_usage(&mut self, u: Units) -> Result<()> {
        if self.usage.is_some_and(|old| old != u)
            || sum(u.cached, u.cache_write)? > u.input
            || u.reasoning > u.output
        {
            return Err(Error::Protocol);
        }
        self.usage = Some(u);
        Ok(())
    }
    fn add_call(&mut self, id: &str, name: &str, input: Value) -> Result<()> {
        self.privacy.require_clean(id)?;
        self.privacy.require_clean(name)?;
        let id = CallId::new(id)?;
        if self.calls.len() >= 32
            || self.calls.iter().any(|c| c.id == id)
            || name.is_empty()
            || name.len() > 128
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
            || !input.is_object()
        {
            return Err(Error::Protocol);
        }
        self.privacy.validate_json(&input)?;
        bounded_json(&input, self.limits.draft_kib as usize * 1024)?;
        self.continuation
            .record(id.clone(), std::mem::take(&mut self.opaque))?;
        self.calls.push(Call {
            id,
            name: name.into(),
            arguments: input,
        });
        bounded_json(
            &self.calls,
            (self.limits.draft_total_kib as usize * 1024).min(MAX_MESSAGE),
        )?;
        Ok(())
    }
    fn start(&mut self, index: u64, item: Value) -> Result<()> {
        if index >= 128
            || self
                .blocks
                .insert(
                    index,
                    Block {
                        item,
                        ..Default::default()
                    },
                )
                .is_some()
        {
            return Err(Error::Protocol);
        }
        Ok(())
    }
    fn fragment(&mut self, index: u64, raw: &str, out: &mut Batch) -> Result<()> {
        let d = self.blocks.get_mut(&index).ok_or(Error::Protocol)?;
        if d.ended || d.arguments_done {
            return Err(Error::Protocol);
        }
        self.total_draft += raw.len();
        if d.args.len() + raw.len() > self.limits.draft_kib as usize * 1024
            || self.total_draft > self.limits.draft_total_kib as usize * 1024
        {
            return Err(Error::TooLarge);
        }
        d.args.push_str(raw);
        let id = d
            .item
            .get("call_id")
            .unwrap_or(&d.item["id"])
            .as_str()
            .ok_or(Error::Protocol)?;
        self.privacy.require_clean(id)?;
        out.frames.push(Frame::Draft {
            call: CallId::new(id)?,
            bytes: d.args.len() as u32,
        });
        out.progress |= !raw.is_empty();
        Ok(())
    }
    fn receipt(&mut self, id: &Value) -> Result<()> {
        if let Some(s) = id.as_str() {
            self.privacy.require_clean(s)?;
            let id = RequestId::new(s)?;
            if self
                .continuation
                .receipt
                .as_ref()
                .is_some_and(|old| *old != id)
            {
                return Err(Error::Protocol);
            }
            self.continuation.receipt = Some(id);
        }
        Ok(())
    }
    fn receive(&mut self, route: &Route, v: &Value, out: &mut Batch) -> Result<()> {
        if !v.is_object() {
            return Err(Error::Protocol);
        }
        if !v["error"].is_null() || v["type"] == "error" {
            return Err(classify(v));
        }
        if self.done {
            return Err(Error::Protocol);
        }
        match route.dialect {
            Dialect::Responses => self.responses(v, out),
            Dialect::Messages => self.messages(v, out),
            Dialect::Gemini => self.gemini(v, out),
            Dialect::Converse => self.converse(v, out),
            Dialect::Custom => {
                let map = route.custom.as_ref().ok_or(Error::InvalidMessage)?;
                if let Some(value) = v.pointer(&map.text_pointer) {
                    self.public(value.as_str().ok_or(Error::Protocol)?, out)?
                }
                if let Some(done) = v.pointer(&map.done_pointer) {
                    self.done = done.as_bool().ok_or(Error::Protocol)?
                }
                if self.done {
                    if let (Some(a), Some(b)) = (&map.input_pointer, &map.output_pointer) {
                        self.set_usage(Units {
                            input: v
                                .pointer(a)
                                .and_then(Value::as_u64)
                                .ok_or(Error::Protocol)?,
                            output: v
                                .pointer(b)
                                .and_then(Value::as_u64)
                                .ok_or(Error::Protocol)?,
                            ..Default::default()
                        })?
                    }
                    if !self.emitted {
                        return Err(Error::Protocol);
                    }
                }
                Ok(())
            }
            Dialect::Embeddings => {
                let entries = v["data"].as_array().ok_or(Error::Protocol)?;
                if entries.len() != 1 || entries[0]["index"] != 0 {
                    return Err(Error::Protocol);
                }
                let numbers = entries[0]["embedding"].as_array().ok_or(Error::Protocol)?;
                if numbers.is_empty() || numbers.len() > 16384 {
                    return Err(Error::TooLarge);
                }
                self.embedding = Some(
                    numbers
                        .iter()
                        .map(|n| {
                            n.as_f64()
                                .map(|x| x as f32)
                                .filter(|f| f.is_finite())
                                .ok_or(Error::Protocol)
                        })
                        .collect::<Result<_>>()?,
                );
                if !v["usage"].is_null() {
                    self.set_usage(Units {
                        input: required(&v["usage"], "prompt_tokens")?,
                        ..Default::default()
                    })?
                }
                self.done = true;
                Ok(())
            }
            Dialect::ChatCompletions => Err(Error::Unsupported),
        }
    }
    fn finish(&mut self, route: &Route) -> Result<Batch> {
        if self.failed {
            return Err(Error::Protocol);
        }
        let mut out = Batch::default();
        if !self.stream {
            self.receive(route, &parse(&self.data)?, &mut out)?;
        } else {
            match route.framing {
                Framing::JsonArray => {
                    let values = parse(&self.data)?;
                    for v in values.as_array().ok_or(Error::Protocol)? {
                        self.receive(route, v, &mut out)?;
                    }
                }
                Framing::Ndjson if !self.line.is_empty() => {
                    self.receive(route, &parse(&self.line)?, &mut out)?
                }
                Framing::Sse if !self.data.is_empty() || !self.line.is_empty() => {
                    return Err(Error::Interrupted);
                }
                _ => {}
            }
        }
        if !self.done {
            return Err(Error::Interrupted);
        }
        self.flush(&mut out);
        if let Some(units) = self.usage {
            out.details = Some(units);
            out.frames.push(Frame::Usage {
                input: units.input,
                output: units.output,
            });
        }
        if !self.calls.is_empty() {
            out.frames
                .push(Frame::Calls(std::mem::take(&mut self.calls)))
        } else {
            out.frames.push(Frame::Done)
        }
        Ok(out)
    }
    fn responses(&mut self, v: &Value, out: &mut Batch) -> Result<()> {
        if !self.stream {
            return self.response_finished(v, out);
        }
        if let Some(number) = v.get("sequence_number") {
            let n = number.as_u64().ok_or(Error::Protocol)?;
            let mut h = DefaultHasher::new();
            v.hash(&mut h);
            let hash = h.finish();
            if let Some(prev) = self.events.get(&n) {
                return if *prev == hash {
                    Ok(())
                } else {
                    Err(Error::Protocol)
                };
            }
            if self.events.len() >= 65536
                || self.events.last_key_value().is_some_and(|(&k, _)| k >= n)
            {
                return Err(Error::Protocol);
            }
            self.events.insert(n, hash);
        }
        match v["type"].as_str().ok_or(Error::Protocol)? {
            "response.created" | "response.in_progress" => self.receipt(&v["response"]["id"]),
            "response.output_text.delta" | "response.refusal.delta" => {
                self.public(&field(v, "delta")?, out)
            }
            "response.output_item.added" => {
                if !v["item"].is_object() {
                    return Err(Error::Protocol);
                }
                self.start(required(v, "output_index")?, v["item"].clone())
            }
            "response.function_call_arguments.delta" | "response.function_call_arguments.done" => {
                let i = required(v, "output_index")?;
                let d = self.blocks.get_mut(&i).ok_or(Error::Protocol)?;
                if d.item["type"] != "function_call"
                    || d.item["id"] != v["item_id"]
                    || d.ended
                    || d.arguments_done
                {
                    return Err(Error::Protocol);
                }
                if v["type"] == "response.function_call_arguments.done" {
                    let args = field(v, "arguments")?;
                    if !d.args.is_empty() && d.args != args {
                        return Err(Error::Protocol);
                    }
                    d.args = args;
                    d.arguments_done = true;
                    Ok(())
                } else {
                    self.fragment(i, &field(v, "delta")?, out)
                }
            }
            "response.output_item.done" => {
                let d = self
                    .blocks
                    .get_mut(&required(v, "output_index")?)
                    .ok_or(Error::Protocol)?;
                let final_item = &v["item"];
                if d.ended
                    || d.item["id"] != final_item["id"]
                    || d.item["type"] != final_item["type"]
                    || d.item["type"] == "function_call"
                        && (d.item["call_id"] != final_item["call_id"]
                            || d.item["name"] != final_item["name"]
                            || !d.args.is_empty() && d.args != final_item["arguments"])
                {
                    return Err(Error::Protocol);
                }
                d.ended = true;
                d.item = final_item.clone();
                Ok(())
            }
            "response.completed" => self.response_finished(&v["response"], out),
            "response.incomplete" | "response.cancelled" => Err(Error::Interrupted),
            "response.failed" => Err(classify(&v["response"])),
            "response.content_part.added"
            | "response.content_part.done"
            | "response.output_text.done"
            | "response.refusal.done"
            | "response.reasoning_summary_text.delta"
            | "response.reasoning_summary_text.done"
            | "response.reasoning_summary_part.added"
            | "response.reasoning_summary_part.done"
            | "response.output_text.annotation.added"
            | "response.queued" => Ok(()),
            _ => Err(Error::Unsupported),
        }
    }
    fn response_finished(&mut self, v: &Value, out: &mut Batch) -> Result<()> {
        if v["status"] != "completed" || !v["error"].is_null() {
            return Err(Error::Interrupted);
        }
        self.receipt(&v["id"])?;
        let items = v["output"].as_array().ok_or(Error::Protocol)?;
        for (&i, block) in &self.blocks {
            let item = items.get(i as usize).ok_or(Error::Protocol)?;
            if !block.ended
                || block.item["id"] != item["id"]
                || block.item["type"] != item["type"]
                || item["type"] == "tool_search_call"
                    && (block.item["arguments"] != item["arguments"]
                        || block.item["call_id"] != item["call_id"]
                        || block.item["execution"] != item["execution"])
                || item["type"] == "function_call"
                    && (block.item["arguments"] != item["arguments"]
                        || block.item["call_id"] != item["call_id"]
                        || block.item["name"] != item["name"])
            {
                return Err(Error::Interrupted);
            }
        }
        let mut seen = BTreeSet::new();
        let had_delta = self.emitted;
        for item in items {
            if let Some(id) = item["id"].as_str() {
                if !seen.insert(id) {
                    return Err(Error::Protocol);
                }
            }
            if item.get("status").is_some_and(|s| s != "completed") {
                return Err(Error::Interrupted);
            }
            match item["type"].as_str() {
                Some("message") => {
                    if item["role"] != "assistant" {
                        return Err(Error::Protocol);
                    }
                    for part in item["content"].as_array().ok_or(Error::Protocol)? {
                        let kind = match part["type"].as_str() {
                            Some("output_text") => "text",
                            Some("refusal") => "refusal",
                            _ => return Err(Error::Unsupported),
                        };
                        if !had_delta {
                            self.public(&field(part, kind)?, out)?
                        }
                    }
                }
                Some("tool_search_call") if self.client_search && item["execution"] == "client" => {
                    self.add_call(
                        &field(item, "call_id")?,
                        NATIVE_SEARCH,
                        item["arguments"].clone(),
                    )?;
                }
                Some("function_call") => {
                    if item["name"] == NATIVE_SEARCH {
                        return Err(Error::Denied);
                    }
                    self.add_call(
                        &field(item, "call_id")?,
                        &field(item, "name")?,
                        parse(field(item, "arguments")?.as_bytes())?,
                    )?;
                }
                Some("reasoning") => {
                    if let Some(data) = item["encrypted_content"].as_str() {
                        self.opaque.push(
                            json!({"type":"reasoning","encrypted_content":data,"summary":[]}),
                        );
                    }
                }
                _ => return Err(Error::Unsupported),
            }
        }
        if !self.emitted && self.calls.is_empty() {
            return Err(Error::Protocol);
        }
        let u = &v["usage"];
        if !u.is_null() {
            self.set_usage(Units {
                input: required(u, "input_tokens")?,
                output: required(u, "output_tokens")?,
                cached: num(&u["input_tokens_details"], "cached_tokens")?,
                reasoning: num(&u["output_tokens_details"], "reasoning_tokens")?,
                cache_write: num(&u["input_tokens_details"], "cache_write_tokens")?,
            })?;
        }
        self.done = true;
        Ok(())
    }
    fn anthropic_usage(&mut self, v: &Value) -> Result<()> {
        if v.is_null() {
            return Ok(());
        }
        let previous = self.usage.unwrap_or_default();
        let cached = if v.get("cache_read_input_tokens").is_some() {
            required(v, "cache_read_input_tokens")?
        } else {
            previous.cached
        };
        let cache_write = if v.get("cache_creation_input_tokens").is_some() {
            required(v, "cache_creation_input_tokens")?
        } else {
            previous.cache_write
        };
        let input = if v.get("input_tokens").is_some() {
            sum(required(v, "input_tokens")?, sum(cached, cache_write)?)?
        } else {
            previous.input
        };
        let output = required(v, "output_tokens")?;
        if output < previous.output || input < previous.input {
            return Err(Error::Protocol);
        }
        self.usage = Some(Units {
            input,
            output,
            cached,
            cache_write,
            reasoning: 0,
        });
        Ok(())
    }
    fn anthropic_item(&mut self, item: &Value, out: &mut Batch) -> Result<()> {
        match item["type"].as_str() {
            Some("text") => self.public(&field(item, "text")?, out),
            Some("tool_use") => self.add_call(
                &field(item, "id")?,
                &field(item, "name")?,
                item["input"].clone(),
            ),
            Some("thinking") if item["signature"].is_string() && item["thinking"].is_string() => {
                self.opaque.push(json!({"type":"thinking","signature":item["signature"],"thinking":item["thinking"]}));
                Ok(())
            }
            Some("redacted_thinking") if item["data"].is_string() => {
                self.opaque
                    .push(json!({"type":"redacted_thinking","data":item["data"]}));
                Ok(())
            }
            _ => Err(Error::Unsupported),
        }
    }
    fn anthropic_stop(&mut self) -> Result<()> {
        match self.stop.as_deref() {
            Some("end_turn" | "stop_sequence" | "refusal") if self.calls.is_empty() => {}
            Some("tool_use") if !self.calls.is_empty() => {}
            Some("max_tokens" | "model_context_window_exceeded") => return Err(Error::Budget),
            _ => return Err(Error::Interrupted),
        }
        self.done = true;
        Ok(())
    }
    fn messages(&mut self, v: &Value, out: &mut Batch) -> Result<()> {
        if !self.stream {
            if v["role"] != "assistant" || v["type"] != "message" {
                return Err(Error::Protocol);
            }
            self.receipt(&v["id"])?;
            self.anthropic_usage(&v["usage"])?;
            for item in v["content"].as_array().ok_or(Error::Protocol)? {
                self.anthropic_item(item, out)?
            }
            self.stop = Some(field(v, "stop_reason")?);
            return self.anthropic_stop();
        }
        let typ = v["type"].as_str().ok_or(Error::Protocol)?;
        if typ == "ping" {
            return Ok(());
        }
        if typ == "message_start" {
            if self.started || v["message"]["role"] != "assistant" {
                return Err(Error::Protocol);
            }
            self.started = true;
            self.receipt(&v["message"]["id"])?;
            return self.anthropic_usage(&v["message"]["usage"]);
        }
        if !self.started {
            return Err(Error::Protocol);
        }
        match typ {
            "content_block_start" => {
                if self.stop.is_some() {
                    return Err(Error::Protocol);
                }
                let block = &v["content_block"];
                let idx = required(v, "index")?;
                if idx != self.blocks.len() as u64 {
                    return Err(Error::Protocol);
                }
                if block["type"] == "text" {
                    self.public(&field(block, "text")?, out)?
                }
                self.start(idx, block.clone())
            }
            "content_block_delta" => {
                let index = required(v, "index")?;
                let block = self.blocks.get_mut(&index).ok_or(Error::Protocol)?;
                if block.ended {
                    return Err(Error::Protocol);
                }
                let delta = &v["delta"];
                match (block.item["type"].as_str(), delta["type"].as_str()) {
                    (Some("text"), Some("text_delta")) => self.public(&field(delta, "text")?, out),
                    (Some("tool_use"), Some("input_json_delta")) => {
                        self.fragment(index, &field(delta, "partial_json")?, out)
                    }
                    (Some("thinking"), Some("thinking_delta" | "signature_delta")) => {
                        let k = if delta["type"] == "thinking_delta" {
                            "thinking"
                        } else {
                            "signature"
                        };
                        let mut s = block.item[k].take().as_str().unwrap_or_default().to_owned();
                        s.push_str(&field(delta, k)?);
                        if s.len() > 128 << 10 {
                            return Err(Error::TooLarge);
                        }
                        block.item[k] = s.into();
                        Ok(())
                    }
                    _ => Err(Error::Protocol),
                }
            }
            "content_block_stop" => {
                let block = self
                    .blocks
                    .get_mut(&required(v, "index")?)
                    .ok_or(Error::Protocol)?;
                if block.ended {
                    return Err(Error::Protocol);
                }
                block.ended = true;
                let mut item = block.item.take();
                if item["type"] == "tool_use" && !block.args.is_empty() {
                    if item["input"] != json!({}) {
                        return Err(Error::Protocol);
                    }
                    item["input"] = parse(block.args.as_bytes())?;
                }
                if item["type"] != "text" {
                    self.anthropic_item(&item, out)?;
                }
                Ok(())
            }
            "message_delta" => {
                if self.blocks.values().any(|b| !b.ended) {
                    return Err(Error::Protocol);
                }
                if !v["delta"]["stop_reason"].is_null() {
                    self.stop = Some(field(&v["delta"], "stop_reason")?)
                }
                self.anthropic_usage(&v["usage"])
            }
            "message_stop" => self.anthropic_stop(),
            _ => Err(Error::Unsupported),
        }
    }
    fn gemini(&mut self, v: &Value, out: &mut Batch) -> Result<()> {
        self.receipt(&v["responseId"])?;
        if !v["promptFeedback"]["blockReason"].is_null() {
            return Err(Error::Denied);
        }
        if let Some(candidates) = v["candidates"].as_array() {
            if candidates.len() != 1 || candidates[0].get("index").is_some_and(|x| x != 0) {
                return Err(Error::Protocol);
            }
            let c = &candidates[0];
            if c["content"].get("role").is_some_and(|r| r != "model") {
                return Err(Error::Protocol);
            }
            if let Some(parts) = c["content"]["parts"].as_array() {
                for part in parts {
                    if let Some(call) = part.get("functionCall") {
                        if call["partialArgs"].is_array() || call["willContinue"] == true {
                            return Err(Error::Unsupported);
                        }
                        let local = format!("gem-local-{}", self.prior_calls + self.calls.len());
                        if let Some(sig) = part.get("thoughtSignature") {
                            if !sig.is_string() {
                                return Err(Error::Protocol);
                            }
                            self.opaque.push(sig.clone());
                        }
                        if call["id"]
                            .as_str()
                            .is_some_and(|s| s.starts_with("gem-local-"))
                        {
                            return Err(Error::Protocol);
                        }
                        self.add_call(
                            call["id"].as_str().unwrap_or(&local),
                            &field(call, "name")?,
                            call["args"].clone(),
                        )?;
                        out.progress = true;
                    } else if let Some(text) = part["text"].as_str() {
                        if part["thought"] != true {
                            self.public(text, out)?
                        }
                    } else {
                        return Err(Error::Unsupported);
                    }
                }
            }
            if let Some(reason) = c["finishReason"].as_str() {
                match reason {
                    "STOP" => self.done = true,
                    "MAX_TOKENS" => return Err(Error::Budget),
                    "SAFETY" | "PROHIBITED_CONTENT" => return Err(Error::Denied),
                    _ => return Err(Error::Interrupted),
                }
            }
        } else if v["usageMetadata"].is_null() {
            return Err(Error::Protocol);
        }
        let u = &v["usageMetadata"];
        if !u.is_null() {
            let reasoning = num(u, "thoughtsTokenCount")?;
            self.usage = Some(Units {
                input: required(u, "promptTokenCount")?,
                output: sum(num(u, "candidatesTokenCount")?, reasoning)?,
                cached: num(u, "cachedContentTokenCount")?,
                cache_write: 0,
                reasoning,
            });
        }
        if self.done && !self.emitted && self.calls.is_empty() {
            return Err(Error::Protocol);
        }
        Ok(())
    }
    fn converse(&mut self, v: &Value, out: &mut Batch) -> Result<()> {
        let msg = &v["output"]["message"];
        if msg["role"] != "assistant" {
            return Err(Error::Protocol);
        }
        for part in msg["content"].as_array().ok_or(Error::Protocol)? {
            if let Some(text) = part["text"].as_str() {
                self.public(text, out)?
            } else if let Some(t) = part.get("toolUse") {
                self.add_call(
                    &field(t, "toolUseId")?,
                    &field(t, "name")?,
                    t["input"].clone(),
                )?
            } else {
                return Err(Error::Unsupported);
            }
        }
        let u = &v["usage"];
        if !u.is_null() {
            let cached = num(u, "cacheReadInputTokens")?;
            let cache_write = num(u, "cacheWriteInputTokens")?;
            self.set_usage(Units {
                input: sum(required(u, "inputTokens")?, sum(cached, cache_write)?)?,
                output: required(u, "outputTokens")?,
                cached,
                cache_write,
                reasoning: 0,
            })?;
        }
        self.stop = Some(field(v, "stopReason")?);
        self.anthropic_stop()
    }
}
