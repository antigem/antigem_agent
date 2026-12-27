//! Resource policy schema. Only user overrides and preset identity are persisted.
use antigem_contract::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    Compact,
    #[default]
    Balanced,
    Roomy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct History {
    pub visible_messages: u64,
    pub window_mib: u64,
    pub page_events: u64,
    pub page_kib: u64,
    pub preview_kib: u64,
    pub prefetch_pages: u64,
    pub inactive_chats: u64,
    pub trim_on_return_to_end: bool,
}
impl Default for History {
    fn default() -> Self {
        Self {
            visible_messages: 50,
            window_mib: 8,
            page_events: 50,
            page_kib: 256,
            preview_kib: 32,
            prefetch_pages: 1,
            inactive_chats: 2,
            trim_on_return_to_end: true,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sqlite {
    pub cache_total_mib: u64,
    pub readers: u64,
    pub statements_per_connection: u64,
    pub chunk_kib: u64,
    pub query_rows: u64,
    pub checkpoint_mib: u64,
    pub reader_idle_s: u64,
    pub mapped_mib: u64,
}
impl Default for Sqlite {
    fn default() -> Self {
        Self {
            cache_total_mib: 8,
            readers: 2,
            statements_per_connection: 32,
            chunk_kib: 64,
            query_rows: 50,
            checkpoint_mib: 8,
            reader_idle_s: 30,
            mapped_mib: 0,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provider {
    pub scratch_mib: u64,
    pub spool_after_mib: u64,
    pub chunk_kib: u64,
    pub max_response_bytes: u64,
    pub event_kib: u64,
    pub draft_kib: u64,
    pub draft_total_kib: u64,
    pub concurrent_attempts: u64,
}
impl Default for Provider {
    fn default() -> Self {
        Self {
            scratch_mib: 4,
            spool_after_mib: 1,
            chunk_kib: 64,
            max_response_bytes: 4194304,
            event_kib: 1024,
            draft_kib: 128,
            draft_total_kib: 1024,
            concurrent_attempts: 2,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Queues {
    pub display_kib: u64,
    pub display_updates: u64,
    pub flush_ms: u64,
    pub save_ms: u64,
    pub commands: u64,
    pub detail_kib: u64,
}
impl Default for Queues {
    fn default() -> Self {
        Self {
            display_kib: 512,
            display_updates: 128,
            flush_ms: 40,
            save_ms: 500,
            commands: 32,
            detail_kib: 256,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tools {
    pub parallel_reads: u64,
    pub preview_kib: u64,
    pub job_buffer_kib: u64,
    pub job_buffers_mib: u64,
    pub workflow_mib: u64,
    pub script_cache_mib: u64,
}
impl Default for Tools {
    fn default() -> Self {
        Self {
            parallel_reads: 4,
            preview_kib: 32,
            job_buffer_kib: 512,
            job_buffers_mib: 4,
            workflow_mib: 4,
            script_cache_mib: 1,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Context {
    pub lookup_rows: u64,
    pub summary_chunk_kib: u64,
    pub index_entries: u64,
    pub schema_cache_mib: u64,
    pub catalog_mib: u64,
    pub search_results: u64,
}
impl Default for Context {
    fn default() -> Self {
        Self {
            lookup_rows: 32,
            summary_chunk_kib: 256,
            index_entries: 8,
            schema_cache_mib: 4,
            catalog_mib: 2,
            search_results: 20,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Images {
    pub thumbnail_count: u64,
    pub thumbnail_total_mib: u64,
    pub scratch_mib: u64,
    pub concurrent_decodes: u64,
    pub preview_mib: u64,
    pub max_side_px: u64,
    pub max_input_pixels: u64,
    pub decoded_total_mib: u64,
}
impl Default for Images {
    fn default() -> Self {
        Self {
            thumbnail_count: 16,
            thumbnail_total_mib: 4,
            scratch_mib: 2,
            concurrent_decodes: 1,
            preview_mib: 6,
            max_side_px: 16384,
            max_input_pixels: 32000000,
            decoded_total_mib: 12,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Children {
    pub max_active: u64,
    pub per_child_mib: u64,
    pub side_requests: u64,
    pub wait_queue: u64,
    pub report_kib: u64,
}
impl Default for Children {
    fn default() -> Self {
        Self {
            max_active: 2,
            per_child_mib: 12,
            side_requests: 1,
            wait_queue: 32,
            report_kib: 32,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Disk {
    pub job_spool_mib: u64,
    pub total_spool_mib: u64,
    pub orphan_ttl_s: u64,
    pub preview_cache_mib: u64,
    pub min_free_mib: u64,
    pub trace_mib: u64,
    pub trace_ttl_s: u64,
    pub history_warning_mib: u64,
}
impl Default for Disk {
    fn default() -> Self {
        Self {
            job_spool_mib: 128,
            total_spool_mib: 512,
            orphan_ttl_s: 3600,
            preview_cache_mib: 256,
            min_free_mib: 256,
            trace_mib: 0,
            trace_ttl_s: 86400,
            history_warning_mib: 2048,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resources {
    pub version: u64,
    pub preset: Preset,
    pub budget_mib: u64,
    pub control_reserve_mib: u64,
    pub foreground_chat_mib: u64,
    pub inactive_total_mib: u64,
    pub trim_start_percent: u64,
    pub trim_target_percent: u64,
    pub recovery_delay_ms: u64,
    pub inactive_timeout_s: u64,
    pub history: History,
    pub sqlite: Sqlite,
    pub provider: Provider,
    pub queues: Queues,
    pub tools: Tools,
    pub context: Context,
    pub images: Images,
    pub children: Children,
    pub disk: Disk,
}
impl Default for Resources {
    fn default() -> Self {
        Self {
            version: 1,
            preset: Preset::Balanced,
            budget_mib: 64,
            control_reserve_mib: 4,
            foreground_chat_mib: 40,
            inactive_total_mib: 6,
            trim_start_percent: 75,
            trim_target_percent: 60,
            recovery_delay_ms: 5000,
            inactive_timeout_s: 60,
            history: Default::default(),
            sqlite: Default::default(),
            provider: Default::default(),
            queues: Default::default(),
            tools: Default::default(),
            context: Default::default(),
            images: Default::default(),
            children: Default::default(),
            disk: Default::default(),
        }
    }
}
pub const RANGES: &[(&str, u64, u64)] = &[
    ("/version", 1, 1),
    ("/budget_mib", 32, 512),
    ("/control_reserve_mib", 2, 32),
    ("/foreground_chat_mib", 12, 512),
    ("/inactive_total_mib", 0, 256),
    ("/trim_start_percent", 25, 95),
    ("/trim_target_percent", 10, 90),
    ("/recovery_delay_ms", 0, 600000),
    ("/inactive_timeout_s", 0, 86400),
    ("/history/visible_messages", 1, 1000),
    ("/history/window_mib", 1, 64),
    ("/history/page_events", 1, 50),
    ("/history/page_kib", 4, 256),
    ("/history/preview_kib", 1, 128),
    ("/history/prefetch_pages", 0, 4),
    ("/history/inactive_chats", 0, 16),
    ("/sqlite/cache_total_mib", 1, 64),
    ("/sqlite/readers", 0, 8),
    ("/sqlite/statements_per_connection", 0, 256),
    ("/sqlite/chunk_kib", 1, 256),
    ("/sqlite/query_rows", 1, 256),
    ("/sqlite/checkpoint_mib", 1, 128),
    ("/sqlite/reader_idle_s", 0, 3600),
    ("/sqlite/mapped_mib", 0, 64),
    ("/provider/scratch_mib", 1, 32),
    ("/provider/spool_after_mib", 0, 32),
    ("/provider/chunk_kib", 1, 256),
    ("/provider/max_response_bytes", 1024, 16777216),
    ("/provider/event_kib", 1, 4096),
    ("/provider/draft_kib", 1, 512),
    ("/provider/draft_total_kib", 1, 4096),
    ("/provider/concurrent_attempts", 1, 16),
    ("/queues/display_kib", 1, 4096),
    ("/queues/display_updates", 1, 1024),
    ("/queues/flush_ms", 1, 5000),
    ("/queues/save_ms", 1, 60000),
    ("/queues/commands", 1, 1024),
    ("/queues/detail_kib", 1, 1024),
    ("/tools/parallel_reads", 1, 16),
    ("/tools/preview_kib", 1, 32),
    ("/tools/job_buffer_kib", 1, 4096),
    ("/tools/job_buffers_mib", 1, 64),
    ("/tools/workflow_mib", 1, 64),
    ("/tools/script_cache_mib", 0, 64),
    ("/context/lookup_rows", 1, 512),
    ("/context/summary_chunk_kib", 1, 1024),
    ("/context/index_entries", 0, 256),
    ("/context/schema_cache_mib", 0, 64),
    ("/context/catalog_mib", 0, 64),
    ("/context/search_results", 1, 256),
    ("/images/thumbnail_count", 0, 256),
    ("/images/thumbnail_total_mib", 0, 32),
    ("/images/scratch_mib", 1, 64),
    ("/images/concurrent_decodes", 0, 8),
    ("/images/preview_mib", 1, 64),
    ("/images/max_side_px", 1, 65536),
    ("/images/max_input_pixels", 1, 100000000),
    ("/images/decoded_total_mib", 1, 128),
    ("/children/max_active", 0, 32),
    ("/children/per_child_mib", 1, 64),
    ("/children/side_requests", 0, 16),
    ("/children/wait_queue", 1, 256),
    ("/children/report_kib", 1, 128),
    ("/disk/job_spool_mib", 1, 4096),
    ("/disk/total_spool_mib", 1, 16384),
    ("/disk/orphan_ttl_s", 1, 604800),
    ("/disk/preview_cache_mib", 0, 4096),
    ("/disk/min_free_mib", 16, 65536),
    ("/disk/trace_mib", 0, 4096),
    ("/disk/trace_ttl_s", 1, 31536000),
    ("/disk/history_warning_mib", 1, 1048576),
];
impl Resources {
    pub fn preset(preset: Preset) -> Self {
        let mut p = Self {
            preset,
            ..Default::default()
        };
        match preset {
            Preset::Balanced => {}
            Preset::Compact => {
                p.budget_mib = 48;
                p.control_reserve_mib = 3;
                p.foreground_chat_mib = 28;
                p.inactive_total_mib = 2;
                p.history.window_mib = 4;
                p.history.visible_messages = 30;
                p.history.prefetch_pages = 0;
                p.sqlite.cache_total_mib = 4;
                p.children.max_active = 1;
                p.images.decoded_total_mib = 6;
                p.images.preview_mib = 4;
            }
            Preset::Roomy => {
                p.budget_mib = 96;
                p.control_reserve_mib = 6;
                p.foreground_chat_mib = 60;
                p.inactive_total_mib = 12;
                p.history.window_mib = 12;
                p.history.visible_messages = 100;
                p.history.prefetch_pages = 2;
                p.sqlite.cache_total_mib = 12;
                p.children.max_active = 3;
                p.images.decoded_total_mib = 20;
            }
        }
        p
    }
    pub fn validate(&self) -> Result<()> {
        let v = json!(self);
        for (path, min, max) in RANGES {
            let n = v
                .pointer(path)
                .and_then(Value::as_u64)
                .ok_or(Error::InvalidMessage)?;
            if n < *min || n > *max {
                return Err(Error::InvalidMessage);
            }
        }
        let ordinary = self
            .budget_mib
            .checked_sub(self.control_reserve_mib)
            .ok_or(Error::Budget)?;
        if ordinary < 24
            || self.foreground_chat_mib + self.sqlite.cache_total_mib > ordinary
            || self.inactive_total_mib > ordinary
            || self.trim_target_percent >= self.trim_start_percent
            || self.history.window_mib > self.foreground_chat_mib
            || self.provider.draft_kib > self.provider.draft_total_kib
            || self.provider.spool_after_mib > self.provider.scratch_mib
            || self.provider.scratch_mib > self.foreground_chat_mib
            || self.images.preview_mib + self.images.scratch_mib > self.images.decoded_total_mib
            || self.images.decoded_total_mib > self.foreground_chat_mib
            || self.disk.job_spool_mib > self.disk.total_spool_mib
            || self.tools.job_buffer_kib > self.tools.job_buffers_mib * 1024
            || self.children.per_child_mib > self.foreground_chat_mib
            || self.sqlite.mapped_mib + self.sqlite.cache_total_mib > ordinary
        {
            return Err(Error::Budget);
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub version: u16,
    pub preset: Preset,
    #[serde(default)]
    pub overrides: BTreeMap<String, Value>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            version: 1,
            preset: Preset::Balanced,
            overrides: BTreeMap::new(),
        }
    }
}
impl Settings {
    pub fn resolve(&self) -> Result<Resources> {
        if self.version != 1 {
            return Err(Error::IncompatibleVersion);
        }
        let mut v = json!(Resources::preset(self.preset));
        for (pointer, value) in &self.overrides {
            let path = pointer
                .strip_prefix("/resources")
                .ok_or(Error::InvalidMessage)?;
            if !path.starts_with('/') || matches!(path, "/version" | "/preset") {
                return Err(Error::InvalidMessage);
            }
            let field = v.pointer_mut(path).ok_or(Error::InvalidMessage)?;
            if !field.is_number() && !field.is_boolean() {
                return Err(Error::InvalidMessage);
            }
            *field = value.clone();
        }
        let r: Resources = serde_json::from_value(v).map_err(|_| Error::InvalidMessage)?;
        r.validate()?;
        Ok(r)
    }
    pub fn edit(&self, pointer: &str, value: Option<Value>) -> Result<Self> {
        let mut next = self.clone();
        if let Some(v) = value {
            next.overrides.insert(pointer.into(), v);
        } else if pointer == "/resources" {
            next = Self::default()
        } else {
            let path = pointer
                .strip_prefix("/resources")
                .ok_or(Error::InvalidMessage)?;
            if json!(Resources::default()).pointer(path).is_none() {
                return Err(Error::InvalidMessage);
            }
            next.overrides
                .retain(|k, _| k != pointer && !k.starts_with(&format!("{pointer}/")));
        }
        next.resolve()?;
        Ok(next)
    }
}
