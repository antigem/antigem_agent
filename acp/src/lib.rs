//! ACP v1, bounded JSON-RPC on a host-supplied stream. The upstream schema
//! and SDK are pinned in the separate interoperating test workspace.
pub const PROTOCOL_VERSION: u16 = 1;
pub const SCHEMA: &str = "1.26.1";
pub mod rpc;
pub use rpc::{Answer, Fault, Id, Peer, Stop};
#[cfg(all(feature = "agent", target_os = "linux"))]
pub mod agent;
#[cfg(all(feature = "client", target_os = "linux"))]
pub mod client;
