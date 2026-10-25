//! Version of one installed bundle or module, and where it came from.

use crate::VersionSource;
use ogpm_manifest::Version;
use std::fs;
use std::path::{Path, PathBuf};

/// The version of the plugin at `path`, with the source it came from. Tries the macOS
/// `Info.plist` first, then `moduleinfo.json`, then the PE VERSIONINFO of a Windows binary.
pub fn version_of(path: &Path) -> (Option<Version>, Option<VersionSource>) {
    if path.is_file() {
        return from_binary(path);
    }
    if let Some(v) = plist_version(&path.join("Contents").join("Info.plist")) {
        return (Some(v), Some(VersionSource::InfoPlist));
    }
    for info in [path.join("Contents").join("moduleinfo.json"), path.join("Contents").join("Resources").join("moduleinfo.json")] {
        if let Some(v) = module_info_version(&info) {
            return (Some(v), Some(VersionSource::ModuleInfo));
        }
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let mut binaries = binaries_under(&path.join("Contents"), 2);
    // Prefer the binary named after the bundle.
    binaries.sort_by_key(|p| p.file_stem().map(|s| s.to_string_lossy().to_string()) != Some(stem.clone()));
    for bin in binaries {
        let (v, src) = from_binary(&bin);
        if v.is_some() {
            return (v, src);
        }
    }
    (None, None)
}

fn from_binary(path: &Path) -> (Option<Version>, Option<VersionSource>) {
    match fs::read(path) {
        Ok(bytes) => match crate::pe::file_version(&bytes) {
            Some(v) => (Some(v), Some(VersionSource::PeVersionInfo)),
            None => (None, None),
        },
        Err(_) => (None, None),
    }
}

/// `CFBundleShortVersionString`, or `CFBundleVersion` when the short string is missing.
pub fn plist_version(info_plist: &Path) -> Option<Version> {
    let value = plist::Value::from_file(info_plist).ok()?;
    let dict = value.as_dictionary()?;
    ["CFBundleShortVersionString", "CFBundleVersion"]
        .iter()
        .filter_map(|key| dict.get(key)?.as_string())
        .find_map(version_text)
}

/// The `Version` field of a VST3 `moduleinfo.json`.
pub fn module_info_version(path: &Path) -> Option<Version> {
    let text = fs::read_to_string(path).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    json.get("Version")?.as_str().and_then(version_text)
}

fn version_text(s: &str) -> Option<Version> {
    Version::parse(s).or_else(|| Version::find_in(s))
}

/// Files with a plugin-like extension, up to `depth` folders below `dir`, that start with `MZ`
/// (Windows images). Mach-O and other files are skipped by the caller's PE check.
fn binaries_under(dir: &Path, depth: u32) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 {
                found.extend(binaries_under(&path, depth - 1));
            }
            continue;
        }
        let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
        if matches!(ext.as_deref(), Some("dll") | Some("vst3") | Some("clap") | Some("aaxplugin")) {
            found.push(path);
        }
    }
    found
}
