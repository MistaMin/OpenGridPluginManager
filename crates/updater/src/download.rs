//! Downloads a release file to disk and checks its SHA-256 before it is kept.

use crate::error::Error;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;

/// Streams `reader` into `dest`, hashing as it goes. The data goes to a `.part` file of its own first, and is
/// renamed to `dest` only when the digest matches `expected` (lower-case hex). Otherwise the
/// partial file is removed and [`Error::Checksum`] is returned. `progress` receives the running
/// byte count after each chunk.
pub fn stream_verified(mut reader: impl Read, dest: &Path, expected: &str, progress: &mut dyn FnMut(u64)) -> Result<u64, Error> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let part = crate::cache::temp_beside(dest, "part");
    let result = write_verified(&mut reader, &part, dest, expected, progress);
    if result.is_err() {
        // The name is unique to this download, so nothing else would ever clear it.
        let _ = fs::remove_file(&part);
    }
    result
}

fn write_verified(reader: &mut impl Read, part: &Path, dest: &Path, expected: &str, progress: &mut dyn FnMut(u64)) -> Result<u64, Error> {
    let mut out = fs::File::create(part)?;
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => return Err(Error::Transport(e.to_string())),
        };
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n])?;
        total += n as u64;
        progress(total);
    }
    out.sync_all()?;
    drop(out);

    let actual: String = hasher.finalize().iter().map(|b| format!("{:02x}", b)).collect();
    if actual != expected.to_ascii_lowercase() {
        return Err(Error::Checksum { expected: expected.to_string(), actual });
    }
    fs::rename(part, dest)?;
    Ok(total)
}
