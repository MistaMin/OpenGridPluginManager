//! GitHub release client for OpenGrid plugins. Reads the latest public release and its manifest,
//! caches responses by ETag, fills in checksums, and downloads files that must match their digest.

pub mod cache;
pub mod client;
pub mod download;
pub mod error;
pub mod json;

use std::path::PathBuf;

pub use cache::Cache;
pub use client::{Client, MANIFEST_ASSET};
pub use error::Error;

/// Where cached responses and downloads go. `OGPM_CACHE` overrides it.
pub fn default_cache_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("OGPM_CACHE") {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    if cfg!(target_os = "macos") {
        return home.join("Library/Caches/OpenGrid Plugin Manager");
    }
    if cfg!(windows) {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default();
        return local.join("OpenGrid Plugin Manager").join("Cache");
    }
    home.join(".cache").join("ogpm")
}
