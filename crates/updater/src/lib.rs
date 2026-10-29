//! GitHub release client for OpenGrid plugins. Reads the latest public release and its manifest,
//! caches responses by ETag, fills in checksums, and downloads files that must match their digest.

pub mod cache;
pub mod client;
pub mod download;
pub mod error;
pub mod index;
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

/// `getentropy` for the macOS build. getrandom 0.2 (used by TLS) imports it, and it only exists
/// from macOS 10.12. Defining it here makes the linker use this copy, so the binary has no
/// dependency on the system's `getentropy`, and the 10.6 build loads. It reads /dev/urandom,
/// which every macOS version has, and follows the getentropy contract (at most 256 bytes).
#[cfg(target_os = "macos")]
#[no_mangle]
/// # Safety
/// `buf` must be valid for writes of `len` bytes, as the getentropy contract requires.
pub unsafe extern "C" fn getentropy(buf: *mut u8, len: usize) -> i32 {
    use std::io::Read;
    if len > 256 {
        return -1;
    }
    let out = std::slice::from_raw_parts_mut(buf, len);
    match std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(out)) {
        Ok(()) => 0,
        Err(_) => -1,
    }
}
