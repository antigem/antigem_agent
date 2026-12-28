//! Receiving side of named host operations. The embedding bridge authenticates
//! the channel, resolves local handles and enforces its own lease. This module
//! owns no listener, connection discovery, secret store or remote filesystem.
use super::*;
use antigem_providers::privacy::Privacy;
use sha2::{Digest, Sha256};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    rc::Weak,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
mod operations;
mod service;
mod stream;
mod types;
mod viewer;
pub use operations::*;
pub use stream::*;
pub use types::*;
pub use viewer::*;

pub const CHUNK: usize = 32 << 10;
const MAX_CHANNELS: usize = 16;
const MAX_MS: u64 = 60_000;
fn hash(v: &impl Serialize) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(encode(v)?)))
}
fn clean(privacy: &Privacy, v: &impl Serialize) -> Result<()> {
    privacy.validate_json(&decode(&encode(v)?)?)
}
fn fresh() -> Result<RequestId> {
    RequestId::new(random_id("link")?)
}
#[derive(Debug, Clone)]
struct Guard {
    channel: Channel,
    service: Service,
    epoch: u64,
    expires: u64,
}
/// Only the trusted local review surface sees the scope and full action.
#[derive(Debug, Serialize)]
pub struct Review {
    #[serde(skip)]
    guard: Guard,
    peer: Peer,
    endpoint: Endpoint,
    frame: Frame,
    decision_preview: Option<String>,
    stamp: String,
    operator_key: String,
    #[serde(skip)]
    _lease: Lease,
    #[serde(skip)]
    _control: Option<Rc<()>>,
}
impl Review {
    pub fn stamp(&self) -> &str {
        &self.stamp
    }
    pub fn operator_key(&self) -> &str {
        &self.operator_key
    }
}
/// One reviewed operation. This is single-use and cannot be deserialized.
#[derive(Debug)]
pub struct Grant(Review);

/// Trusted deployment inputs, independent of remote frames. Unreachable
/// workspaces and unavailable credentials start disabled.
pub struct Authority {
    store: SqlStore,
    config: Registration,
    endpoint: Endpoint,
    privacy: Privacy,
    clock: Cell<u64>,
    channels: BTreeMap<(HostId, ProfileId), RequestId>,
    disabled: BTreeSet<Service>,
    epochs: BTreeMap<Service, u64>,
    approvals: BTreeMap<String, u64>,
    feeds: Vec<Weak<()>>,
    control: RefCell<Vec<(Service, Weak<()>)>>,
    live: bool,
    vault: Option<(u64, u64)>,
    foreground: bool,
    active: Option<Slot>,
    _owner: fs::File,
    _lease: Lease,
}
impl Drop for Authority {
    fn drop(&mut self) {
        if let Some(slot) = &self.active {
            slot.stop.store(true, Ordering::Release)
        }
    }
}
