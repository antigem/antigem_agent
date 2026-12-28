//! One host-owned delegation authority for Rust calls and protocol adapters.
use antigem_contract::*;
use antigem_engine::budget::{Budget, Kind, Lease};
use antigem_providers::privacy::Privacy;
use antigem_store::{Database, SqlStore, random_id};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};
fn digest(value: impl Serialize) -> Result<String> {
    use sha2::{Digest, Sha256};
    Ok(format!("{:x}", Sha256::digest(encode(&value)?)))
}
pub mod selection;
pub mod snapshot;
pub use selection::*;
mod accounting;
pub use accounting::*;
mod coordinator;
pub use coordinator::*;
#[cfg(all(target_os = "linux", feature = "local"))]
pub mod local;
pub mod tools;

pub type LocalFuture<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = Result<T>> + 'a>>;
/// A single execution owner. Adapters must invoke one selected target and
/// preserve the claim until the child is finished or needs review.
pub trait Executor {
    fn execute(&self, run: Run) -> LocalFuture<'_, ()>;
}
impl Coordinator {
    /// Drain runnable work on a current-thread Tokio LocalSet. No helper
    /// process, polling task or provider request is needed for a parked wait.
    pub async fn drain(&self, executor: Rc<dyn Executor>, now: u64) -> Result<()> {
        let start = tokio::time::Instant::now();
        let mut active = tokio::task::JoinSet::new();
        let mut signal = self.wakeups();
        let mut capacity = self.capacity_changes();
        let mut error = None;
        loop {
            signal.borrow_and_update();
            capacity.borrow_and_update();
            let at = now.saturating_add(start.elapsed().as_millis() as u64);
            let ready = self.schedule(at)?;
            if let Some(run) = ready.run {
                let executor = executor.clone();
                active.spawn_local(async move { executor.execute(run).await });
                continue;
            }
            if active.is_empty() && !ready.queued {
                break;
            }
            let wake = ready.wake_ms.unwrap_or(at).saturating_sub(at);
            tokio::select! {
                item=active.join_next(),if !active.is_empty()=>{
                    match item{
                        Some(Ok(Ok(())))=>{},
                        Some(Ok(Err(e)))=>{error.get_or_insert(e);},
                        _=>{error.get_or_insert(Error::Interrupted);}
                    }
                }
                _=tokio::time::sleep(std::time::Duration::from_millis(wake)),if ready.wake_ms.is_some()=>{},
                _=signal.changed()=>{},
                _=capacity.changed()=>{},
            }
        }
        error.map_or(Ok(()), Err)
    }
}
