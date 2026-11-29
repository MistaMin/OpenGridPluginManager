//! The versions the manager installed, for copies whose files give none (Linux bundles carry no
//! version). An entry counts only while the copy keeps the modification time it had when the entry
//! was written, so a copy replaced by hand is not given the old version.

use crate::{Installation, VersionSource};
use ogpm_manifest::Version;
use serde_json::{json, Map, Value};
use std::io;
use std::path::{Path, PathBuf};

/// The record's file in the manager's cache folder.
pub fn path(cache_dir: &Path) -> PathBuf {
    cache_dir.join("installed.json")
}

fn modified(path: &Path) -> Option<u64> {
    let t = std::fs::symlink_metadata(path).ok()?.modified().ok()?;
    Some(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as u64)
}

fn load(record: &Path) -> Map<String, Value> {
    std::fs::read_to_string(record).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Notes that `version` is now installed at each of `paths`.
// shortcut: two installs finishing at the same moment can drop one entry (that copy then shows
// "version unknown" until it is installed again); lock the file if installs ever run in parallel.
pub fn remember(record: &Path, paths: &[PathBuf], version: &Version) -> io::Result<()> {
    let mut all = load(record);
    for p in paths {
        if let Some(m) = modified(p) {
            all.insert(p.to_string_lossy().into(), json!({ "version": version.to_string(), "modified": m }));
        }
    }
    if let Some(dir) = record.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = record.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&Value::Object(all))?)?;
    std::fs::rename(tmp, record)
}

/// Gives each copy that has no version the one `remember` noted for it, if the copy is unchanged.
pub fn recall(record: &Path, installed: &mut Installation) {
    let all = load(record);
    for b in installed.bundles.iter_mut().filter(|b| b.version.is_none()) {
        let Some(entry) = all.get(&*b.path.to_string_lossy()) else { continue };
        if entry["modified"].as_u64().is_some() && entry["modified"].as_u64() == modified(&b.path) {
            if let Some(v) = entry["version"].as_str().and_then(Version::parse) {
                b.version = Some(v);
                b.source = Some(VersionSource::Recorded);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bundle, Format};

    #[test]
    fn a_recorded_version_counts_until_the_copy_changes() {
        let dir = tempfile::tempdir().unwrap();
        let record = dir.path().join("state").join("installed.json");
        let bundle = dir.path().join("X.clap");
        std::fs::write(&bundle, b"one").unwrap();
        let installation = || Installation {
            name: "X".into(),
            bundles: vec![Bundle { format: Format::Clap, path: bundle.clone(), version: None, source: None }],
        };

        let mut before = installation();
        recall(&record, &mut before);
        assert_eq!(before.version(), None, "nothing recorded yet");

        remember(&record, std::slice::from_ref(&bundle), &Version::parse("2.0.0").unwrap()).unwrap();
        let mut known = installation();
        recall(&record, &mut known);
        assert_eq!(known.version(), Version::parse("2.0.0"));
        assert_eq!(known.bundles[0].source, Some(VersionSource::Recorded));

        // Replaced by hand: a different modification time, so the record no longer applies.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&bundle, b"two").unwrap();
        let mut replaced = installation();
        recall(&record, &mut replaced);
        assert_eq!(replaced.version(), None);
    }
}
