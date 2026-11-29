//! ETag cache for API responses. A response is stored with its ETag; the next request sends
//! `If-None-Match`, and a `304 Not Modified` answer reuses the stored body. GitHub does not count
//! a 304 against the anonymous rate limit, so an unchanged check is cheap.

use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// `path` with a suffix no other writer in any process uses, for a temporary file that is then
/// renamed into place. A fixed name lets two writers truncate or rename each other's file.
pub(crate) fn temp_beside(path: &Path, ext: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}-{}.{ext}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    path.with_file_name(name)
}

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
        let tmp = temp_beside(&path, "tmp");
        let written = (|| {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(etag.as_bytes())?;
            f.write_all(b"\n")?;
            f.write_all(body)?;
            f.sync_all()?;
            drop(f);
            fs::rename(&tmp, &path)
        })();
        if written.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        written
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_stores_of_one_url_never_leave_a_partial_entry() {
        let dir = tempfile::tempdir().unwrap();
        let cache = std::sync::Arc::new(Cache::new(dir.path()));
        let writers: Vec<_> = (0..8u8)
            .map(|t| {
                let cache = std::sync::Arc::clone(&cache);
                std::thread::spawn(move || {
                    let body = vec![b'a' + t; 256 * 1024];
                    for _ in 0..20 {
                        cache.store("https://x/index.json", "etag", &body).expect("store");
                        let (_, read) = cache.load("https://x/index.json").expect("an entry");
                        assert_eq!(read.len(), body.len(), "a whole body");
                        assert!(read.iter().all(|b| *b == read[0]), "from one writer");
                    }
                })
            })
            .collect();
        for w in writers {
            w.join().unwrap();
        }
        let left: Vec<_> = fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left.len(), 1, "no temporary files left: {left:?}");
    }
}
