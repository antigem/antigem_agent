//! Inspect untrusted package data without running a shell or any package code.
pub mod archive;
mod frontmatter;
pub mod inspect;
pub mod registry;
pub mod repository;
pub mod source;
use antigem_contract::*;
use antigem_engine::budget::{Budget, Kind, Lease, MIB};
use antigem_providers::privacy::Privacy;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};
use unicode_normalization::UnicodeNormalization;
pub const LAYOUT_REVISION: u16 = 1;
pub const MAX_ENTRIES: usize = 512;
pub const MAX_EXPANDED: u64 = 32 * MIB;
pub const MAX_FETCH: u64 = 16 * MIB;
pub const MAX_FILE: u64 = 2 * MIB;
pub const MAX_DOCUMENT: usize = 65536;
pub const MAX_FRONTMATTER: usize = 8192;
pub const MAX_DEPTH: usize = 16;
pub const MAX_NESTED: usize = 4;
pub const MAX_COMPONENTS: usize = 256;
fn hash(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn normalized(s: &str) -> String {
    s.nfkc().flat_map(char::to_lowercase).collect()
}
