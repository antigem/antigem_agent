//! Offline inventory only. No SDK paths, environment lookups or implicit routing.
use crate::{
    editor::{Auth, Dialect, OperationKind, Price},
    plan::{Preset, Profile},
    privacy::Privacy,
};
use antigem_contract::*;
use antigem_engine::budget::{Budget, Kind, Lease, MIB};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const INDEX: &str = include_str!("../catalog/index.tsv");
pub const PLUGINS: &str = include_str!("../catalog/plugins.tsv");
pub const NOTICE: &str = include_str!("../../research/models-dev-LICENSE.txt");
pub const VERSION: &str = "2026-12-27";
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    pub id: &'a str,
    pub feed: &'a str,
    pub sdk: &'a str,
    pub chat: Option<u32>,
    pub tools: Option<u32>,
    pub images: Option<u32>,
    pub routes: &'a str,
    pub preferred: Option<Dialect>,
    pub auth: &'a str,
    pub disposition: &'a str,
    pub opt_in: bool,
    pub live_verified: bool,
}
pub fn dialect(s: &str) -> Option<Dialect> {
    match s {
        "chat-completions" => Some(Dialect::ChatCompletions),
        "responses" => Some(Dialect::Responses),
        "messages" => Some(Dialect::Messages),
        "generate-content" => Some(Dialect::Gemini),
        "converse" => Some(Dialect::Converse),
        "embeddings" => Some(Dialect::Embeddings),
        _ => None,
    }
}
fn count(s: &str) -> Result<Option<u32>> {
    if s == "-" {
        Ok(None)
    } else {
        s.parse().map(Some).map_err(|_| Error::InvalidMessage)
    }
}
fn parse(line: &str) -> Result<Entry<'_>> {
    let fields = line.split('\t').collect::<Vec<_>>();
    let &[id, feed, sdk, c, t, i, routes, priority, auth, disposition] = fields.as_slice() else {
        return Err(Error::InvalidMessage);
    };
    ProviderId::new(id)?;
    let chat = count(c)?;
    let tools = count(t)?;
    let images = count(i)?;
    if !matches!(feed, "both" | "v1" | "v2")
        || tools > chat
        || !matches!(disposition, "partial" | "pending" | "blocked")
        || (priority != "-"
            && (dialect(priority).is_none() || !routes.split(',').any(|k| k == priority)))
        || (disposition == "partial" && (chat.unwrap_or_default() == 0 || priority == "-"))
    {
        return Err(Error::InvalidMessage);
    }
    Ok(Entry {
        id,
        feed,
        sdk,
        chat,
        tools,
        images,
        routes,
        preferred: dialect(priority),
        auth,
        disposition,
        opt_in: matches!(id, "openai-codex" | "openai-chatgpt"),
        live_verified: false,
    })
}
pub fn rows() -> impl Iterator<Item = Result<Entry<'static>>> {
    INDEX.lines().skip(1).map(parse)
}
pub fn lookup(id: &str) -> Result<Entry<'static>> {
    for row in rows() {
        let row = row?;
        if row.id == id {
            return Ok(row);
        }
    }
    Err(Error::Unavailable)
}
pub fn search(text: &str, offset: usize, limit: usize) -> Result<Vec<Entry<'static>>> {
    let cap = Budget::process().policy().context.search_results as usize;
    if text.len() > 256 || limit == 0 || limit > cap {
        return Err(Error::Budget);
    }
    let key = text.to_ascii_lowercase();
    rows()
        .filter(|e| {
            e.as_ref().is_err()
                || e.as_ref()
                    .is_ok_and(|r| r.id.to_ascii_lowercase().contains(&key))
        })
        .skip(offset)
        .take(limit)
        .collect()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub id: String,
    pub operation: OperationKind,
    pub dialect: Dialect,
    pub tools: bool,
    pub context_tokens: u32,
    pub price: Option<Price>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Shard {
    pub provider: ProviderId,
    pub endpoint: String,
    pub auth: Auth,
    pub models: Vec<Model>,
}
impl Shard {
    pub fn validate(&self) -> Result<()> {
        if self.models.is_empty() || self.models.len() > 512 {
            return Err(Error::InvalidMessage);
        }
        let mut seen = BTreeSet::new();
        for model in &self.models {
            if !seen.insert((&model.id, model.dialect))
                || model.context_tokens < 2
                || !matches!(model.operation, OperationKind::Chat | OperationKind::Embed)
                || model.tools && !model.dialect.caps().tools
            {
                return Err(Error::InvalidMessage);
            }
            let profile = self.profile(&model.id, model.dialect)?;
            if !profile.route.build_url(&profile)?.starts_with("https://") {
                return Err(Error::Denied);
            }
        }
        Ok(())
    }
    pub fn profile(&self, id: &str, dialect: Dialect) -> Result<Profile> {
        let model = self
            .models
            .iter()
            .find(|m| m.id == id && m.dialect == dialect)
            .ok_or(Error::Unavailable)?;
        let mut profile = Profile::preset(Preset::Blank, self.endpoint.clone(), model.id.clone());
        profile.provider = self.provider.clone();
        profile.route.dialect = dialect;
        profile.route.operation = model.operation;
        profile.route.auth = self.auth.clone();
        profile.stream = dialect.caps().streaming;
        profile.context_tokens = model.context_tokens;
        profile.output_reserve = (profile.context_tokens / 4).clamp(1, 4096);
        profile.route.price = model.price.clone();
        if dialect == Dialect::Gemini {
            profile.route.query.insert("alt".into(), "sse".into());
        }
        if let Some(price) = &profile.route.price {
            price.reserve(&profile, profile.recovery.max_attempts())?;
        }
        profile.validate()?;
        Privacy::default().require_clean(&profile.route.build_url(&profile)?)?;
        Ok(profile)
    }
}
/// Small reviewed examples. Only the requested provider's model shard is decoded.
pub fn built_in(id: &str) -> Result<Shard> {
    let text = match id {
        "openai" => include_str!("../catalog/openai.json"),
        "anthropic" => include_str!("../catalog/anthropic.json"),
        "google" => include_str!("../catalog/google.json"),
        _ => return Err(Error::Unavailable),
    };
    let shard: Shard = decode(text.as_bytes())?;
    shard.validate()?;
    Ok(shard)
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Update {
    pub schema: u16,
    pub revision: u64,
    pub source: ProviderId,
    pub license: String,
    pub shards: Vec<Shard>,
}
pub struct CheckedUpdate {
    pub data: Update,
    _lease: Lease,
}
impl CheckedUpdate {
    pub fn read(bytes: &[u8]) -> Result<Self> {
        let pool = Budget::process();
        if bytes.len() as u64 > pool.policy().context.catalog_mib * MIB || bytes.len() > 2 << 20 {
            return Err(Error::TooLarge);
        }
        let lease = pool.reserve(Kind::Cache, None, bytes.len() as u64 * 5 + 4096)?;
        let data: Update = serde_json::from_slice(bytes).map_err(|_| Error::InvalidMessage)?;
        if data.schema != 1
            || data.revision == 0
            || data.license.is_empty()
            || data.license.len() > 128
            || data.shards.is_empty()
            || data.shards.len() > 512
        {
            return Err(Error::InvalidMessage);
        }
        let mut seen = BTreeSet::new();
        for s in &data.shards {
            if !seen.insert(s.provider.clone()) {
                return Err(Error::RequestConflict);
            }
            s.validate()?;
            encode(s)?;
        }
        Ok(Self {
            data,
            _lease: lease,
        })
    }
}
/// Merge a bounded, explicitly supplied model-discovery page. Keep pins and
/// unknown entries until an owner removes them, including on partial failure.
pub fn merge_discovery(current: &Shard, pages: &[Vec<Model>], complete: bool) -> Result<Shard> {
    if !complete || pages.is_empty() || pages.len() > 16 {
        return Err(Error::Interrupted);
    }
    let mut next = current.clone();
    for page in pages {
        if page.len() > 128 {
            return Err(Error::TooLarge);
        }
        for model in page {
            if let Some(known) = next
                .models
                .iter()
                .find(|m| m.id == model.id && m.dialect == model.dialect)
            {
                if known != model {
                    return Err(Error::RevisionConflict);
                }
            } else {
                if next.models.len() >= 512 {
                    return Err(Error::TooLarge);
                }
                next.models.push(model.clone());
            }
        }
    }
    next.validate()?;
    Ok(next)
}
