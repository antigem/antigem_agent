use crate::{
    pixels::{self, Image},
    request::{Format, Job},
};
use antigem_contract::*;
use antigem_engine::{
    SessionStore,
    budget::{Kind, MIB},
};
use antigem_native::http::{Client, Control, Notice, Traffic};
use antigem_providers::{
    editor::OperationKind,
    privacy::Privacy,
    recovery::{Delivery, Stage},
};
use antigem_store::{MediaReceipt, MediaState, SqlStore};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Serialize;
use serde_json::Value;
use tokio::sync::mpsc::Receiver;

#[derive(Serialize, Debug)]
pub enum Progress {
    Started {
        number: u16,
    },
    Received {
        bytes: u64,
    },
    Preview {
        width: u32,
        height: u32,
        local: String,
    },
    Accepted {
        provider_job: Option<RequestId>,
        billed: bool,
    },
    Saved {
        artifact: ArtifactRef,
    },
    Slow {
        stage: Stage,
    },
    Retry {
        ms: u64,
    },
}
#[derive(Debug, Serialize)]
pub struct Output {
    pub receipt: MediaReceipt,
    pub images: Vec<Image>,
    pub text: Option<String>,
    pub error: Option<Error>,
}
fn parse(bytes: &[u8]) -> Result<Value> {
    let value = antigem_providers::json::parse(bytes)?;
    if !value.is_object() || !value["error"].is_null() {
        return Err(Error::Protocol);
    }
    Ok(value)
}
fn decoded(s: &str) -> Result<Vec<u8>> {
    if s.is_empty() || s.len() > ((pixels::COMPRESSED_LIMIT * 4 / 3) + 4) as usize {
        return Err(Error::TooLarge);
    }
    STANDARD.decode(s).map_err(|_| Error::InvalidMessage)
}
struct ReceiverState<'a> {
    store: &'a SqlStore,
    guard: &'a Privacy,
    format: Format,
    action: OperationKind,
    receipt: MediaReceipt,
    bytes: Vec<u8>,
    stream: bool,
    seen: u64,
    max: usize,
    limit: u8,
    partial_limit: usize,
    partials: usize,
    finished: bool,
    images: Vec<Image>,
    text: Option<String>,
}
impl ReceiverState<'_> {
    fn save(&mut self) -> Result<()> {
        self.store.update_media(&mut self.receipt)
    }
    fn note(&mut self, v: &Value, observer: &mut impl FnMut(Progress)) -> Result<()> {
        let mut changed = false;
        if self.format == Format::Async {
            if let Some(s) = v["job_id"].as_str() {
                self.guard.require_clean(s)?;
                let id = RequestId::new(s)?;
                if self
                    .receipt
                    .provider_job
                    .as_ref()
                    .is_some_and(|old| old != &id)
                {
                    return Err(Error::WrongBinding);
                }
                if self.receipt.provider_job.is_none() {
                    self.receipt.provider_job = Some(id);
                    changed = true
                }
            }
            if let Some(cost) = v["charged_micros"].as_u64() {
                if self.receipt.charged_micros.is_some_and(|old| old != cost) {
                    return Err(Error::RequestConflict);
                }
                if self.receipt.charged_micros.is_none() {
                    self.receipt.charged_micros = Some(cost);
                    self.receipt.billed = true;
                    changed = true;
                }
            }
            if v["billed"] == true && !self.receipt.billed {
                self.receipt.billed = true;
                changed = true;
            }
        }
        if let (Some(i), Some(o)) = (
            v.pointer("/usage/input_tokens").and_then(Value::as_u64),
            v.pointer("/usage/output_tokens").and_then(Value::as_u64),
        ) {
            self.receipt.usage = Some((i, o));
            changed = true;
        }
        if let (Some(i), Some(o)) = (
            v.pointer("/usageMetadata/promptTokenCount")
                .and_then(Value::as_u64),
            v.pointer("/usageMetadata/candidatesTokenCount")
                .and_then(Value::as_u64),
        ) {
            self.receipt.usage = Some((i, o));
            changed = true
        }
        if changed {
            if self.receipt.provider_job.is_some() {
                self.receipt.state = MediaState::Pending;
            }
            self.save()?;
            observer(Progress::Accepted {
                provider_job: self.receipt.provider_job.clone(),
                billed: self.receipt.billed,
            });
        }
        if self
            .receipt
            .charged_micros
            .is_some_and(|cost| cost > self.receipt.amount_micros)
        {
            return Err(Error::Budget);
        }
        Ok(())
    }
    fn image(&mut self, b64: &str, observer: &mut impl FnMut(Progress)) -> Result<()> {
        if self.images.len() >= self.limit as usize {
            return Err(Error::Protocol);
        }
        let raw = decoded(b64)?;
        let info = pixels::from_response(self.store, raw)?;
        self.receipt.outputs.push(info.artifact.id.clone());
        if let Err(e) = self.save() {
            let _ = self.store.release(&info.artifact.id);
            self.receipt.outputs.pop();
            return Err(e);
        }
        observer(Progress::Saved {
            artifact: info.artifact.clone(),
        });
        self.images.push(info);
        Ok(())
    }
    fn record(&mut self, v: &Value, observer: &mut impl FnMut(Progress)) -> Result<()> {
        if self.finished {
            return Err(Error::Protocol);
        }
        self.note(v, observer)?;
        match self.format {
            Format::Images if self.stream => {
                let kind = v["type"].as_str().ok_or(Error::Protocol)?;
                let b64 = v["b64_json"].as_str().ok_or(Error::Protocol)?;
                match kind {
                    "image_generation.partial_image" | "image_edit.partial_image" => {
                        if self.partials >= self.partial_limit {
                            return Err(Error::TooLarge);
                        }
                        self.partials += 1;
                        let (width, height, local) =
                            pixels::partial_preview(self.store, &decoded(b64)?)?;
                        observer(Progress::Preview {
                            width,
                            height,
                            local,
                        });
                        return Ok(());
                    }
                    "image_generation.completed" | "image_edit.completed" => {
                        self.image(b64, observer)?
                    }
                    _ => return Err(Error::Protocol),
                }
            }
            Format::Images | Format::Async => {
                if self.format == Format::Async {
                    if self.receipt.provider_job.is_none() {
                        return Err(Error::Protocol);
                    }
                    match v["state"].as_str() {
                        Some("pending" | "processing") => {
                            self.receipt.state = MediaState::Pending;
                            self.save()?;
                            return Ok(());
                        }
                        Some("completed") => {}
                        _ => return Err(Error::Protocol),
                    }
                }
                let data = v["data"].as_array().ok_or(Error::Protocol)?;
                if data.len() != self.limit as usize {
                    return Err(Error::Protocol);
                }
                for item in data {
                    self.image(
                        item["b64_json"].as_str().ok_or(Error::Unsupported)?,
                        observer,
                    )?;
                }
            }
            Format::Hosted => {
                if v["status"] != "completed" {
                    return Err(Error::Interrupted);
                }
                let outputs = v["output"].as_array().ok_or(Error::Protocol)?;
                let mut items = outputs
                    .iter()
                    .filter(|item| item["type"] == "image_generation_call");
                let first = items.next().ok_or(Error::Protocol)?;
                if items.next().is_some() || first.get("status").is_some_and(|s| s != "completed") {
                    return Err(Error::Denied);
                }
                self.image(first["result"].as_str().ok_or(Error::Protocol)?, observer)?;
            }
            Format::ChatVision => {
                let choice = &v["choices"][0];
                if choice["finish_reason"] != "stop" || !choice["message"]["tool_calls"].is_null() {
                    return Err(Error::Denied);
                }
                self.text = Some(
                    self.guard.clean(
                        choice["message"]["content"]
                            .as_str()
                            .ok_or(Error::Protocol)?,
                    ),
                );
            }
            Format::Gemini => {
                let c = &v["candidates"][0];
                if c["finishReason"] != "STOP"
                    || v["candidates"].as_array().is_none_or(|v| v.len() != 1)
                {
                    return Err(Error::Denied);
                }
                let parts = c["content"]["parts"].as_array().ok_or(Error::Protocol)?;
                for part in parts {
                    if part["thought"] == true {
                        continue;
                    }
                    if part.get("functionCall").is_some() {
                        return Err(Error::Denied);
                    }
                    if let Some(data) = part.get("inlineData").or_else(|| part.get("inline_data")) {
                        if self.action == OperationKind::Vision {
                            return Err(Error::Denied);
                        }
                        self.image(data["data"].as_str().ok_or(Error::Protocol)?, observer)?;
                    } else if let Some(s) = part["text"].as_str() {
                        self.text.get_or_insert_with(String::new).push_str(s);
                    }
                }
                if let Some(s) = &mut self.text {
                    *s = self.guard.clean(s);
                }
            }
        }
        if self.text.as_ref().is_some_and(|t| t.len() > 32768) {
            return Err(Error::TooLarge);
        }
        if self.action == OperationKind::Vision {
            if self.text.as_ref().is_none_or(|t| t.is_empty()) {
                return Err(Error::Protocol);
            }
        } else if self.images.len() != usize::from(self.limit) {
            return Err(Error::Interrupted);
        }
        self.finished = true;
        Ok(())
    }
    fn chunk(&mut self, bytes: &[u8], observer: &mut impl FnMut(Progress)) -> Result<()> {
        self.seen = self
            .seen
            .checked_add(bytes.len() as u64)
            .ok_or(Error::TooLarge)?;
        if self.seen > self.max as u64 {
            return Err(Error::TooLarge);
        }
        if self.stream {
            for segment in bytes.split_inclusive(|&b| b == b'\n') {
                self.bytes.extend_from_slice(segment);
                if self.bytes.ends_with(b"\n") {
                    let line = std::str::from_utf8(&self.bytes)
                        .map_err(|_| Error::InvalidMessage)?
                        .trim();
                    if let Some(data) = line.strip_prefix("data:") {
                        if data.trim() == "[DONE]" && self.finished {
                            self.bytes.clear();
                            continue;
                        }
                        let value = parse(data.trim().as_bytes())?;
                        self.record(&value, observer)?;
                    } else if !line.is_empty()
                        && !line.starts_with(':')
                        && !line.starts_with("event:")
                    {
                        return Err(Error::Protocol);
                    }
                    self.bytes.clear();
                }
            }
        } else {
            self.bytes.extend_from_slice(bytes);
            if self.format == Format::Async
                && self.bytes.len() <= 32768
                && self.bytes.ends_with(b"}")
            {
                if let Ok(value) = parse(&self.bytes) {
                    self.note(&value, observer)?;
                }
            }
        }
        observer(Progress::Received { bytes: self.seen });
        Ok(())
    }
}
impl Job {
    pub fn preview(&self) -> &crate::request::Preview {
        &self.preview
    }
    pub fn request_fingerprint(&self) -> &str {
        &self.digest
    }
    pub async fn run(
        self,
        store: &SqlStore,
        client: &Client,
        guard: &Privacy,
        controls: &mut Receiver<Control>,
        observer: impl FnMut(Progress),
    ) -> Result<Output> {
        self.run_observed(store, client, guard, controls, observer, |_| Ok(()))
            .await
    }
    pub async fn run_observed(
        self,
        store: &SqlStore,
        client: &Client,
        guard: &Privacy,
        controls: &mut Receiver<Control>,
        observer: impl FnMut(Progress),
        admit: impl FnMut(&Notice) -> Result<()>,
    ) -> Result<Output> {
        let _fence = store.fence()?;
        self.execute(
            store,
            client,
            guard,
            controls,
            observer,
            Traffic {
                pool: store.db().budget(),
                child: None,
                cooldown: || Ok(0),
            },
            admit,
        )
        .await
    }
    pub async fn run_as_tool(
        self,
        permit: &antigem_engine::Permit,
        store: &SqlStore,
        client: &Client,
        guard: &Privacy,
        controls: &mut Receiver<Control>,
        observer: impl FnMut(Progress),
    ) -> Result<Output> {
        self.run_as_tool_observed(permit, store, client, guard, controls, observer, |_| Ok(()))
            .await
    }
    #[allow(clippy::too_many_arguments)]
    pub async fn run_as_tool_observed(
        self,
        permit: &antigem_engine::Permit,
        store: &SqlStore,
        client: &Client,
        guard: &Privacy,
        controls: &mut Receiver<Control>,
        observer: impl FnMut(Progress),
        admit: impl FnMut(&Notice) -> Result<()>,
    ) -> Result<Output> {
        if permit.binding() != store.binding() || permit.actor() != store.actor() {
            return Err(Error::Denied);
        }
        let expected = match self.preview.action {
            OperationKind::Generation => "generate_image",
            OperationKind::Edit => "edit_image",
            OperationKind::Vision => "view_image",
            _ => return Err(Error::Unsupported),
        };
        if permit.call().name != expected {
            return Err(Error::Denied);
        }
        self.execute(
            store,
            client,
            guard,
            controls,
            observer,
            Traffic {
                pool: store.db().budget(),
                child: None,
                cooldown: || Ok(0),
            },
            admit,
        )
        .await
    }
    /// A delegated image job shares account and memory limits with the
    /// coordinator and records every attempt before dispatch.
    pub async fn run_child(
        self,
        store: &SqlStore,
        client: &Client,
        guard: &Privacy,
        controls: &mut Receiver<Control>,
        cooldown: impl Fn() -> Result<u64>,
        admit: impl FnMut(&Notice) -> Result<()>,
    ) -> Result<Output> {
        let _fence = store.fence()?;
        let traffic = Traffic {
            pool: store.db().budget(),
            child: Some(&store.binding().session_id),
            cooldown,
        };
        self.execute(store, client, guard, controls, |_| {}, traffic, admit)
            .await
    }
    #[allow(clippy::too_many_arguments)]
    async fn execute(
        self,
        store: &SqlStore,
        client: &Client,
        guard: &Privacy,
        controls: &mut Receiver<Control>,
        mut observer: impl FnMut(Progress),
        traffic: Traffic<'_, impl Fn() -> Result<u64>>,
        mut admit: impl FnMut(&Notice) -> Result<()>,
    ) -> Result<Output> {
        let binding = &self.preview.binding;
        if binding != store.binding() {
            return Err(Error::WrongBinding);
        }
        let check_inputs = || -> Result<()> {
            for image in [self.preview.source.as_ref(), self.preview.mask.as_ref()]
                .into_iter()
                .flatten()
            {
                if store.artifact(&image.artifact.id)? != image.artifact {
                    return Err(Error::Denied);
                }
            }
            Ok(())
        };
        check_inputs()?;
        let plan = self.auth.plan();
        plan.check(binding.owner_generation, client.now())?;
        let max = plan.max_response_bytes();
        let _lease = store.budget().reserve(
            Kind::Stream,
            Some(&binding.session_id),
            max as u64 * 3 + MIB,
        )?;
        let mut state = ReceiverState {
            store,
            guard,
            format: self.preview.format,
            action: self.preview.action,
            receipt: self.receipt,
            bytes: vec![],
            stream: plan.stream(),
            seen: 0,
            max,
            limit: self.preview.count,
            partial_limit: usize::from(self.preview.partial_images),
            partials: 0,
            finished: false,
            images: vec![],
            text: None,
        };
        if self.preview.action == OperationKind::Status {
            state.receipt.polls = state.receipt.polls.checked_add(1).ok_or(Error::Budget)?;
            state.save()?;
        } else {
            store.reserve_media(&state.receipt)?;
        }
        let request = state.receipt.request.clone();
        let mut delivery = Delivery::Unsent;
        let attempts = plan.manifest().max_attempts;
        let outcome = client
            .run_with(
                self.auth,
                &request,
                binding.owner_generation,
                attempts,
                controls,
                traffic,
                |notice| {
                    admit(&notice)?;
                    match notice {
                        Notice::Started { number, .. } => {
                            if state.action != OperationKind::Status {
                                state.receipt.attempts = number;
                            }
                            observer(Progress::Started { number });
                        }
                        Notice::Progress(Stage::Upload) if delivery == Delivery::Unsent => {
                            check_inputs()?;
                            delivery = Delivery::Unknown;
                            if state.action != OperationKind::Status {
                                state.receipt.state = MediaState::Sent;
                                state.save()?;
                            }
                        }
                        Notice::Checkpoint(snapshot) => {
                            delivery = snapshot.delivery;
                            if state.action != OperationKind::Status
                                && state.receipt.receipt.is_none()
                                && snapshot.receipt.is_some()
                            {
                                state.receipt.receipt = snapshot.receipt;
                                state.save()?;
                            }
                        }
                        Notice::ServiceBytes(bytes) => {
                            let before = state.partials;
                            state.chunk(bytes.as_bytes(), &mut observer)?;
                            if state.finished
                                || state.partials > before
                                || state.receipt.provider_job.is_some()
                            {
                                bytes.mark_progress();
                            }
                        }
                        Notice::Slow { stage, .. } => observer(Progress::Slow { stage }),
                        Notice::Retry { delay_ms, .. } => {
                            observer(Progress::Retry { ms: delay_ms })
                        }
                        _ => {}
                    }
                    Ok(())
                },
            )
            .await;
        let result = outcome.and_then(|v| {
            if let Some(error) = v.error {
                return Err(error);
            }
            if !state.stream {
                let data = std::mem::take(&mut state.bytes);
                state.record(&parse(&data)?, &mut observer)?;
            } else if !state.bytes.is_empty() || !state.finished {
                return Err(Error::Interrupted);
            }
            if !state.finished && state.receipt.provider_job.is_none() {
                return Err(Error::Interrupted);
            }
            Ok(())
        });
        state.receipt.state = match result {
            Ok(()) if state.finished => MediaState::Complete,
            Ok(()) => MediaState::Pending,
            Err(Error::Cancelled) => MediaState::Cancelled,
            Err(_) if delivery == Delivery::Unsent && state.action != OperationKind::Status => {
                MediaState::Failed
            }
            Err(_) if state.receipt.provider_job.is_some() && state.images.is_empty() => {
                MediaState::Pending
            }
            Err(_) => MediaState::Review,
        };
        state.save()?;
        Ok(Output {
            receipt: state.receipt,
            images: state.images,
            text: state.text,
            error: result.err(),
        })
    }
}
