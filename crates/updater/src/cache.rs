//! ETag cache for API responses. A response is stored with its ETag; the next request sends
//! `If-None-Match`, and a `304 Not Modified` answer reuses the stored body. GitHub does not count
//! a 304 against the anonymous rate limit, so an unchanged check is cheap.

use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

pub struct Cache {
    dir: PathBuf,
}

impl Cache {
    pub fn new(dir: impl Into<PathBuf>) -> Cache {
        Cache { dir: dir.into() }
    }

    fn path(&self, url: &str) -> PathBuf {
        let digest = Sha256::digest(url.as_bytes());
        let name: String = digest.iter().map(|b| format!("{:02x}", b)).collect();
        self.dir.join(format!("{name}.cache"))
    }

    /// The stored ETag and body for `url`. Corrupt or missing entries read as absent.
    pub fn load(&self, url: &str) -> Option<(String, Vec<u8>)> {
        let bytes = fs::read(self.path(url)).ok()?;
        let split = bytes.iter().position(|b| *b == b'\n')?;
        let etag = String::from_utf8(bytes[..split].to_vec()).ok()?;
        Some((etag, bytes[split + 1..].to_vec()))
    }

    /// Stores a response. Written to a temporary file and renamed, so a crash never leaves half an entry.
    pub fn store(&self, url: &str, etag: &str, body: &[u8]) -> std::io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let path = self.path(url);
        let tmp = path.with_extension("tmp");
        let mut f = fs::File::create(&tmp)?;
        f.write_all(etag.as_bytes())?;
        f.write_all(b"\n")?;
        f.write_all(body)?;
        f.sync_all()?;
        fs::rename(tmp, path)
    }
}
