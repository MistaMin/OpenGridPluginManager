//! GitHub release client for OpenGrid plugins. Reads the latest public release and its manifest,
//! caches responses by ETag, fills in checksums, and downloads files that must match their digest.

pub mod cache;
pub mod client;
pub mod download;
pub mod error;
pub mod json;

pub use cache::Cache;
pub use client::{Client, MANIFEST_ASSET};
pub use error::Error;
