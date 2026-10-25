//! The `opengrid-manifest.json` schema, version 1. Each plugin release ships one, written by
//! `make-manifest` from the release script. It supplies the highlights, the minimum OS per
//! installer, and checksums for files the hosting service does not digest.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt;

pub const SCHEMA: u32 = 1;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginManifest {
    pub schema: u32,
    pub plugin: String,
    #[serde(default)]
    pub id: Option<String>,
    pub version: String,
    #[serde(default)]
    pub released: Option<String>,
    #[serde(default)]
    pub highlights: Vec<String>,
    #[serde(default)]
    pub bundles: BTreeMap<String, String>,
    #[serde(default)]
    pub assets: Vec<ManifestAsset>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestAsset {
    /// `macos`, `windows` or `linux`.
    pub os: String,
    #[serde(default)]
    pub arch: Vec<String>,
    #[serde(default)]
    pub min_os: Option<String>,
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub sha256: Option<String>,
}

#[derive(Debug)]
pub enum ManifestError {
    Json(String),
    Schema(u32),
    BadVersion(String),
    TooManyHighlights(usize),
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ManifestError::Json(e) => write!(f, "manifest is not valid JSON: {e}"),
            ManifestError::Schema(n) => write!(f, "manifest schema {n} is not supported (expected {SCHEMA})"),
            ManifestError::BadVersion(v) => write!(f, "manifest version {v:?} is not a version number"),
            ManifestError::TooManyHighlights(n) => write!(f, "manifest has {n} highlights; at most 5 are shown"),
        }
    }
}

impl std::error::Error for ManifestError {}

/// Parses and checks a manifest. Highlights are limited to five so the app's list stays short.
pub fn parse(json: &str) -> Result<PluginManifest, ManifestError> {
    let m: PluginManifest = serde_json::from_str(json).map_err(|e| ManifestError::Json(e.to_string()))?;
    if m.schema != SCHEMA {
        return Err(ManifestError::Schema(m.schema));
    }
    if crate::Version::parse(&m.version).is_none() {
        return Err(ManifestError::BadVersion(m.version));
    }
    if m.highlights.len() > 5 {
        return Err(ManifestError::TooManyHighlights(m.highlights.len()));
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"{
      "schema": 1, "plugin": "HybridEQ", "id": "org.opengrid.hybrideq", "version": "1.6.13",
      "released": "2026-10-17", "highlights": ["Signed AAX build"],
      "bundles": {"vst3": "HybridEQ.vst3"},
      "assets": [{"os": "macos", "arch": ["arm64", "x86_64"], "min_os": "11.0", "kind": "pkg",
                  "name": "HybridEQ-Installer.pkg", "sha256": "ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789"}]
    }"#;

    #[test]
    fn parses_a_valid_manifest() {
        let m = parse(GOOD).expect("valid");
        assert_eq!(m.plugin, "HybridEQ");
        assert_eq!(m.assets[0].min_os.as_deref(), Some("11.0"));
    }

    #[test]
    fn rejects_other_schemas_and_bad_versions() {
        assert!(matches!(parse(&GOOD.replace("\"schema\": 1", "\"schema\": 2")), Err(ManifestError::Schema(2))));
        assert!(matches!(parse(&GOOD.replace("1.6.13", "soon")), Err(ManifestError::BadVersion(_))));
    }

    #[test]
    fn rejects_unknown_fields_and_long_highlight_lists() {
        assert!(matches!(parse(&GOOD.replace("\"plugin\"", "\"plugn\"")), Err(ManifestError::Json(_))));
        let six = GOOD.replace("[\"Signed AAX build\"]", "[\"a\",\"b\",\"c\",\"d\",\"e\",\"f\"]");
        assert!(matches!(parse(&six), Err(ManifestError::TooManyHighlights(6))));
    }
}
