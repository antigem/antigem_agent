use crate::pixels::{self, Image, Input};
use antigem_contract::*;
use antigem_engine::budget::{Kind, MIB};
use antigem_providers::{
    editor::{Auth, OperationKind},
    plan::{Authorized, Plan, Preset, Profile, ServiceRequest},
    privacy::Privacy,
    recovery::Policy,
};
use antigem_store::{MediaReceipt, MediaState, SqlStore};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, io::Write};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Images,
    Gemini,
    Hosted,
    ChatVision,
    Async,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Generate,
    Edit,
    Vision,
}
impl Action {
    pub fn operation(self) -> OperationKind {
        match self {
            Self::Generate => OperationKind::Generation,
            Self::Edit => OperationKind::Edit,
            Self::Vision => OperationKind::Vision,
        }
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub id: String,
    pub actions: Vec<Action>,
    pub quote_micros: u64,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ImageProfile {
    pub id: ProfileId,
    pub revision: u64,
    pub provider: ProviderId,
    pub account: AccountId,
    pub format: Format,
    pub endpoint: String,
    pub models: Vec<Model>,
    pub status_endpoint: Option<String>,
    pub hosted_parent: Option<String>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub credential: Option<CredentialId>,
    #[serde(default)]
    pub auth: Auth,
    pub currency: String,
    pub max_micros: u64,
    pub size: Option<String>,
    pub quality: Option<String>,
    pub transparent: Option<bool>,
    pub partial_images: Option<u8>,
    #[serde(default)]
    pub recovery: Policy,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub id: RequestId,
    pub action: Action,
    pub model: String,
    pub prompt: String,
    pub source: Option<ArtifactId>,
    pub mask: Option<ArtifactId>,
    pub count: u8,
}
#[derive(Debug, Serialize)]
pub struct Preview {
    pub approval: DecisionId,
    pub binding: Binding,
    pub actor: ActorId,
    pub id: RequestId,
    pub model: String,
    pub format: Format,
    pub action: OperationKind,
    pub destination: String,
    pub account: AccountId,
    pub prompt: String,
    pub source: Option<Image>,
    pub mask: Option<Image>,
    pub count: u8,
    pub amount_micros: u64,
    pub currency: String,
    pub size: Option<String>,
    pub quality: Option<String>,
    pub transparent: Option<bool>,
    pub hosted_parent: Option<String>,
    pub partial_images: u8,
    pub bytes: usize,
    pub expires_at: u64,
    pub max_attempts: u16,
}
pub struct Prepared {
    pub(crate) plan: Plan,
    pub(crate) preview: Preview,
    pub(crate) receipt: MediaReceipt,
    pub(crate) digest: String,
}
pub struct Grant {
    pub approval: DecisionId,
    pub actor: ActorId,
    pub request: RequestId,
    pub destination: String,
    pub model: String,
    pub allow_pixels: bool,
    pub allow_hosted: bool,
    pub max_micros: u64,
}
pub struct Job {
    pub(crate) auth: Authorized,
    pub(crate) preview: Preview,
    pub(crate) receipt: MediaReceipt,
    pub(crate) digest: String,
}
impl Prepared {
    pub fn preview(&self) -> &Preview {
        &self.preview
    }
    pub fn plan(&self) -> &Plan {
        &self.plan
    }
    pub fn approve(self, store: &SqlStore, g: Grant, now: u64) -> Result<Job> {
        let p = &self.preview;
        if &p.binding != store.binding()
            || g.actor != p.actor
            || g.approval != p.approval
            || g.request != p.id
            || g.destination != p.destination
            || g.model != p.model
            || g.max_micros < p.amount_micros
            || p.source.is_some() && !g.allow_pixels
            || p.format == Format::Hosted && !g.allow_hosted
        {
            return Err(Error::Denied);
        }
        store.summary()?;
        for image in [p.source.as_ref(), p.mask.as_ref()].into_iter().flatten() {
            pixels::load(store, &image.artifact)?;
        }
        let auth = self.plan.authorize(p.binding.owner_generation, now)?;
        Ok(Job {
            auth,
            preview: self.preview,
            receipt: self.receipt,
            digest: self.digest,
        })
    }
}
impl ImageProfile {
    pub fn fingerprint(&self) -> Result<String> {
        Ok(format!("{:x}", Sha256::digest(encode(self)?)))
    }
    fn model(&self, id: &str) -> Result<&Model> {
        if self.models.is_empty()
            || self.models.len() > 32
            || self.revision == 0
            || self.currency.len() != 3
            || !self.currency.bytes().all(|b| b.is_ascii_uppercase())
            || self.partial_images.unwrap_or_default() > 3
        {
            return Err(Error::InvalidMessage);
        }
        let mut ids = BTreeSet::new();
        if self.models.iter().any(|m| {
            !ids.insert(&m.id)
                || m.id.is_empty()
                || m.id.len() > 256
                || m.id.chars().any(char::is_control)
        }) {
            return Err(Error::InvalidMessage);
        }
        self.models
            .iter()
            .find(|m| m.id == id)
            .ok_or(Error::Unavailable)
    }
    pub fn transport(&self, model: &str, action: OperationKind) -> Result<Profile> {
        self.model(model)?;
        let status = action == OperationKind::Status;
        let url = if status {
            self.status_endpoint.as_ref().ok_or(Error::Unsupported)?
        } else {
            &self.endpoint
        };
        let url = if self.format == Format::Images {
            if url
                .split_once("://")
                .and_then(|(_, rest)| rest.split_once('/'))
                .is_some_and(|(a, _)| a.contains('{'))
            {
                return Err(Error::Denied);
            }
            url.replace(
                "{operation}",
                if action == OperationKind::Edit {
                    "edits"
                } else {
                    "generations"
                },
            )
        } else {
            url.clone()
        };
        let mut p = Profile::preset(Preset::Blank, url, model.into());
        p.provider = self.provider.clone();
        p.account = self.account.clone();
        p.id = self.id.clone();
        p.revision = self.revision;
        p.credential = self.credential.clone();
        p.route.auth = self.auth.clone();
        p.recovery = self.recovery.clone();
        p.stream = self.partial_images.unwrap_or_default() > 0 && !status;
        if p.stream && self.format != Format::Images {
            return Err(Error::Unsupported);
        }
        if self.format == Format::Gemini && !p.endpoint.contains("{model}") {
            return Err(Error::WrongBinding);
        }
        if self.format == Format::Async
            && self
                .status_endpoint
                .as_ref()
                .is_none_or(|s| s == &self.endpoint)
        {
            return Err(Error::InvalidMessage);
        }
        if self.format == Format::Hosted && self.hosted_parent.as_ref().is_none_or(|s| s.is_empty())
        {
            return Err(Error::InvalidMessage);
        }
        p.validate()?;
        Ok(p)
    }
    pub fn scope(
        &self,
        model: &str,
        action: OperationKind,
    ) -> Result<Option<antigem_providers::plan::Scope>> {
        let mut scope = self.transport(model, action)?.scope()?;
        if let Some(s) = &mut scope {
            s.purpose = format!("media/{action:?}")
        }
        Ok(scope)
    }
}

fn image(store: &SqlStore, id: &ArtifactId, mask: bool) -> Result<(Image, Input)> {
    let reference = store.artifact(id)?;
    let info = pixels::inspect(store, &reference, mask)?;
    let data = pixels::load(store, &reference)?;
    // Accept only the minimal metadata-free representation produced on import.
    let mut rest = data.as_bytes().get(8..).ok_or(Error::InvalidMessage)?;
    let mut ended = false;
    while !rest.is_empty() {
        if rest.len() < 12 || ended {
            return Err(Error::InvalidMessage);
        }
        let n = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        match &rest[4..8] {
            b"IHDR" | b"IDAT" => {}
            b"IEND" => ended = true,
            _ => return Err(Error::Denied),
        }
        rest = rest
            .get(n.checked_add(12).ok_or(Error::TooLarge)?..)
            .ok_or(Error::InvalidMessage)?;
    }
    if !ended {
        return Err(Error::Interrupted);
    }
    Ok((info, data))
}
fn json_request(value: Value) -> Result<(String, Vec<u8>)> {
    Ok(("application/json".into(), bounded_json(&value, 16 << 20)?))
}
fn multipart(fields: Value, input: &Input, mask: Option<&Input>) -> Result<(String, Vec<u8>)> {
    let boundary = antigem_store::random_id("antigem")?;
    let mut bytes = vec![];
    for (key, value) in fields.as_object().ok_or(Error::InvalidMessage)? {
        let field = value
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| value.to_string());
        write!(
            bytes,
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{key}\"\r\n\r\n{field}\r\n"
        )
        .map_err(|_| Error::Storage)?;
    }
    for (name, data) in [("image", Some(input)), ("mask", mask)] {
        let Some(data) = data else { continue };
        write!(bytes,"--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{name}.png\"\r\nContent-Type: image/png\r\n\r\n").map_err(|_|Error::Storage)?;
        bytes.extend_from_slice(data.as_bytes());
        bytes.extend_from_slice(b"\r\n");
    }
    write!(bytes, "--{boundary}--\r\n").map_err(|_| Error::Storage)?;
    Ok((format!("multipart/form-data; boundary={boundary}"), bytes))
}
fn build(
    p: &ImageProfile,
    r: &Request,
    source: Option<&Input>,
    mask: Option<&Input>,
) -> Result<(String, Vec<u8>)> {
    if !matches!(
        (r.action, source.is_some()),
        (Action::Generate, false) | (Action::Edit | Action::Vision, true)
    ) || mask.is_some() && !(r.action == Action::Edit && p.format == Format::Images)
        || !(1..=4).contains(&r.count)
        || p.format != Format::Images && r.count != 1
    {
        return Err(Error::InvalidMessage);
    }
    if p.format != Format::Images
        && (p.size.is_some() || p.quality.is_some() || p.transparent.is_some())
    {
        return Err(Error::Unsupported);
    }
    match p.format {
        Format::Images => {
            if r.action == Action::Vision {
                return Err(Error::Unsupported);
            }
            let mut fields =
                json!({"model":r.model,"n":r.count,"prompt":r.prompt,"output_format":"png"});
            if let Some(size) = &p.size {
                if !matches!(
                    size.as_str(),
                    "auto" | "1024x1024" | "1024x1536" | "1536x1024"
                ) {
                    return Err(Error::Unsupported);
                }
                fields["size"] = json!(size);
            }
            if let Some(quality) = &p.quality {
                if !matches!(quality.as_str(), "low" | "medium" | "high" | "auto") {
                    return Err(Error::Unsupported);
                }
                fields["quality"] = json!(quality)
            }
            if let Some(alpha) = p.transparent {
                fields["background"] = json!(if alpha { "transparent" } else { "opaque" })
            }
            if let Some(n) = p.partial_images.filter(|n| *n > 0) {
                if r.count != 1 {
                    return Err(Error::InvalidMessage);
                }
                fields["stream"] = true.into();
                fields["partial_images"] = n.into()
            }
            match source {
                Some(s) => multipart(fields, s, mask),
                None => json_request(fields),
            }
        }
        Format::Gemini => {
            let mut parts = vec![json!({"text":r.prompt})];
            if let Some(s) = source {
                parts.push(json!({"inlineData":{"mimeType":"image/png","data":STANDARD.encode(s.as_bytes())}}));
            }
            let modality = if r.action == Action::Vision {
                "TEXT"
            } else {
                "IMAGE"
            };
            json_request(
                json!({"contents":[{"role":"user","parts":parts}],"generationConfig":{"responseModalities":[modality],"candidateCount":1}}),
            )
        }
        Format::ChatVision => {
            if r.action != Action::Vision {
                return Err(Error::Unsupported);
            }
            let encoded = STANDARD.encode(source.ok_or(Error::InvalidMessage)?.as_bytes());
            json_request(
                json!({"model":r.model,"messages":[{"role":"user","content":[{"type":"text","text":r.prompt},{"type":"image_url","image_url":{"url":format!("data:image/png;base64,{encoded}")}}]}]}),
            )
        }
        Format::Hosted => {
            if r.action != Action::Generate {
                return Err(Error::Unsupported);
            }
            json_request(
                json!({"model":p.hosted_parent,"input":r.prompt,"store":false,"max_tool_calls":1,
                "tools":[{"type":"image_generation","model":r.model}],"tool_choice":{"type":"image_generation"}}),
            )
        }
        Format::Async => {
            if r.action != Action::Generate {
                return Err(Error::Unsupported);
            }
            json_request(json!({"model":r.model,"prompt":r.prompt,"client_request_id":r.id}))
        }
    }
}

pub fn prepare(
    store: &SqlStore,
    p: &ImageProfile,
    r: Request,
    guard: &Privacy,
    now: u64,
) -> Result<Prepared> {
    let model = p.model(&r.model)?;
    if !model.actions.contains(&r.action) {
        return Err(Error::Unsupported);
    }
    let amount = model
        .quote_micros
        .checked_mul(u64::from(r.count))
        .ok_or(Error::Budget)?;
    if amount > p.max_micros {
        return Err(Error::Budget);
    }
    if r.prompt.trim().is_empty() || r.prompt.len() > 32768 {
        return Err(Error::InvalidMessage);
    }
    guard.require_clean(&r.prompt)?;
    if let Some(parent) = &p.hosted_parent {
        guard.require_clean(parent)?;
    }
    if store.media_job(&r.id)?.is_some() {
        return Err(Error::RequestConflict);
    }
    let action = r.action.operation();
    let mut base = p.transport(&r.model, action)?;
    let source = r
        .source
        .as_ref()
        .map(|id| image(store, id, false))
        .transpose()?;
    let mask = r
        .mask
        .as_ref()
        .map(|id| image(store, id, true))
        .transpose()?;
    if let (Some((a, _)), Some((b, _))) = (&source, &mask) {
        if a.width != b.width || a.height != b.height {
            return Err(Error::RevisionConflict);
        }
    }
    let raw = source.as_ref().map_or(0, |(_, s)| s.as_bytes().len())
        + mask.as_ref().map_or(0, |(_, s)| s.as_bytes().len());
    let pool = store.db().budget();
    if let Some(left) = pool.child_available(&store.binding().session_id) {
        // The receiver budgets three copies (wire, JSON and decoded body).
        // Leave space for the service transport, canvas and PNG writer.
        let response = left.saturating_sub(7 * MIB + raw as u64 * 2) / 3;
        if response < 65536 {
            return Err(Error::Budget);
        }
        base.max_response_bytes = base.max_response_bytes.min(response as usize);
    }
    if raw > 8 << 20 {
        return Err(Error::Budget);
    }
    let _scratch = pool.reserve(
        Kind::Request,
        Some(&store.binding().session_id),
        raw as u64 * 3 + MIB,
    )?;
    let (content_type, body) = build(
        p,
        &r,
        source.as_ref().map(|x| &x.1),
        mask.as_ref().map(|x| &x.1),
    )?;
    let bytes = body.len();
    let preview = Preview {
        approval: DecisionId::new(antigem_store::random_id("media-review")?)?,
        binding: store.binding().clone(),
        actor: store.actor().clone(),
        id: r.id.clone(),
        model: r.model.clone(),
        format: p.format,
        action,
        destination: p.route_url(&base)?,
        account: p.account.clone(),
        prompt: r.prompt,
        source: source.map(|v| v.0),
        mask: mask.map(|v| v.0),
        count: r.count,
        amount_micros: amount,
        currency: p.currency.clone(),
        size: p.size.clone(),
        quality: p.quality.clone(),
        transparent: p.transparent,
        hosted_parent: p.hosted_parent.clone(),
        partial_images: p.partial_images.unwrap_or(0),
        bytes,
        expires_at: now.saturating_add(300000),
        max_attempts: base.recovery.max_attempts(),
    };
    let receipt = MediaReceipt {
        request: r.id,
        revision: 1,
        profile: p.id.as_str().into(),
        model: r.model,
        profile_revision: p.revision,
        route_hash: p.fingerprint()?,
        amount_micros: amount,
        currency: p.currency.clone(),
        state: MediaState::Reserved,
        provider_job: None,
        receipt: None,
        charged_micros: None,
        billed: false,
        attempts: 0,
        polls: 0,
        usage: None,
        outputs: vec![],
    };
    seal(
        store,
        &base,
        preview,
        receipt,
        guard,
        now,
        (content_type, body),
    )
}
impl ImageProfile {
    fn route_url(&self, p: &Profile) -> Result<String> {
        p.route.build_url(p)
    }
}
fn seal(
    store: &SqlStore,
    base: &Profile,
    mut preview: Preview,
    receipt: MediaReceipt,
    guard: &Privacy,
    now: u64,
    wire: (String, Vec<u8>),
) -> Result<Prepared> {
    let (content_type, body) = wire;
    let digest = format!("{:x}", Sha256::digest(&body));
    let svc = ServiceRequest {
        operation: preview.action,
        body,
        content_type,
        preview: json!(preview),
        reserved_micros: preview.amount_micros,
    };
    let plan = svc.seal(
        base,
        store.binding(),
        guard,
        base.credential.as_ref().map(|_| 1),
        now,
        &store.db().budget(),
    )?;
    preview.max_attempts = plan.manifest().max_attempts;
    Ok(Prepared {
        plan,
        receipt,
        preview,
        digest,
    })
}
pub fn resume(
    store: &SqlStore,
    p: &ImageProfile,
    id: &RequestId,
    guard: &Privacy,
    now: u64,
) -> Result<Prepared> {
    let receipt = store.media_job(id)?.ok_or(Error::Unavailable)?;
    if p.format != Format::Async
        || p.fingerprint()? != receipt.route_hash
        || receipt.polls >= 32
        || !matches!(
            receipt.state,
            MediaState::Pending | MediaState::Review | MediaState::Cancelled
        )
    {
        return Err(Error::Denied);
    }
    let reference = receipt
        .provider_job
        .as_ref()
        .ok_or(Error::DeliveryUnknown)?;
    let body = json_request(json!({"job_id":reference}))?;
    let base = p.transport(&receipt.model, OperationKind::Status)?;
    let preview = Preview {
        approval: DecisionId::new(antigem_store::random_id("media-review")?)?,
        binding: store.binding().clone(),
        actor: store.actor().clone(),
        id: id.clone(),
        model: receipt.model.clone(),
        format: p.format,
        action: OperationKind::Status,
        destination: p.route_url(&base)?,
        account: p.account.clone(),
        prompt: String::new(),
        source: None,
        mask: None,
        count: 1,
        amount_micros: 0,
        currency: p.currency.clone(),
        size: None,
        quality: None,
        transparent: None,
        hosted_parent: None,
        partial_images: 0,
        bytes: body.1.len(),
        expires_at: now.saturating_add(300000),
        max_attempts: base.recovery.max_attempts(),
    };
    seal(store, &base, preview, receipt, guard, now, body)
}
