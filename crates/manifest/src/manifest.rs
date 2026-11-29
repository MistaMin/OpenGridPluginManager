//! The `opengrid-manifest.json` schema, version 1. Each plugin release ships one, written by
//! `make-manifest` from the release script. It supplies the highlights, the minimum OS per
//! installer, and checksums for files the hosting service does not digest.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt;

pub const SCHEMA: u32 = 1;
pub const SCHEMA_BUNDLES: u32 = 2;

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

/// Schema 2: each installable archive lists where its files go. The archive's own root mirrors
/// the install location: `Library/...` on macOS, `Common Files/...` under Program Files on Windows.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestV2 {
    pub schema: u32,
    pub plugin: String,
    pub version: String,
    #[serde(default)]
    pub released: Option<String>,
    #[serde(default)]
    pub highlights: Vec<String>,
    #[serde(default)]
    pub archives: Vec<ArchiveEntry>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ArchiveEntry {
    /// `macos` or `windows`.
    pub os: String,
    pub arch: Vec<String>,
    pub min_os: String,
    /// `modern` or `legacy`: which operating system lane the archive was built for. Optional;
    /// older manifests leave it out.
    #[serde(default)]
    pub build_class: Option<String>,
    pub name: String,
    pub size: u64,
    pub sha256: String,
    /// Where each bundle goes. Only archives the app unpacks need it; see `parse_any`.
    #[serde(default)]
    pub installs: Vec<InstallEntry>,
}

/// One bundle or module in an archive, and its path relative to the archive root.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct InstallEntry {
    pub format: String,
    pub path: String,
}

/// Either manifest schema.
#[derive(Clone, Debug)]
pub enum Manifest {
    V1(PluginManifest),
    V2(ManifestV2),
}

impl Manifest {
    pub fn highlights(&self) -> &[String] {
        match self {
            Manifest::V1(m) => &m.highlights,
            Manifest::V2(m) => &m.highlights,
        }
    }
}

/// Reads either schema, choosing by the `schema` field.
pub fn parse_any(json: &str) -> Result<Manifest, ManifestError> {
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| ManifestError::Json(e.to_string()))?;
    match value.get("schema").and_then(|s| s.as_u64()) {
        Some(1) => parse(json).map(Manifest::V1),
        Some(2) => parse_v2(json).map(Manifest::V2),
        Some(n) => Err(ManifestError::Schema(n as u32)),
        None => Err(ManifestError::Json("no schema number".into())),
    }
}

/// Parses and checks a schema 2 manifest.
pub fn parse_v2(json: &str) -> Result<ManifestV2, ManifestError> {
    let m: ManifestV2 = serde_json::from_str(json).map_err(|e| ManifestError::Json(e.to_string()))?;
    if m.schema != SCHEMA_BUNDLES {
        return Err(ManifestError::Schema(m.schema));
    }
    if crate::Version::parse(&m.version).is_none() {
        return Err(ManifestError::BadVersion(m.version));
    }
    if m.highlights.len() > 5 {
        return Err(ManifestError::TooManyHighlights(m.highlights.len()));
    }
    for a in &m.archives {
        if a.sha256.len() != 64 || !a.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(ManifestError::BadVersion(format!("sha256 of {} is not a SHA-256 digest", a.name)));
        }
        // The app copies each listed path out of a zip or .tar.gz, so those need the list. An
        // installer (pkg, disk image, msi, setup program) installs itself and may leave it out.
        if a.installs.is_empty() && matches!(crate::classify::classify(&a.name).kind, crate::Kind::Zip | crate::Kind::TarGz) {
            return Err(ManifestError::BadVersion(format!("{} lists no installs", a.name)));
        }
    }
    Ok(m)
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

    const BUNDLES: &str = r#"{
      "schema": 2, "plugin": "Blue Channel", "version": "1.0.0", "released": "2026-10-26",
      "highlights": ["Bundles"],
      "archives": [{"os": "macos", "arch": ["universal"], "min_os": "11.0",
        "name": "Blue-Channel-1.0.0-macos-bundles.zip", "size": 3967,
        "sha256": "107a8c7ea664940d4b95be9319e62f6c0140f2a8b16234dcaca9efe181e7193a",
        "installs": [{"format": "vst3", "path": "Library/Audio/Plug-Ins/VST3/Blue Channel.vst3"}]}]
    }"#;

    #[test]
    fn parse_any_reads_schema_2_archives_and_install_paths() {
        match parse_any(BUNDLES).expect("valid") {
            Manifest::V2(m) => {
                assert_eq!(m.archives[0].installs[0].path, "Library/Audio/Plug-Ins/VST3/Blue Channel.vst3");
                assert_eq!(m.archives[0].sha256.len(), 64);
            }
            other => panic!("expected schema 2, got {other:?}"),
        }
        assert!(matches!(parse_any(GOOD).expect("valid"), Manifest::V1(_)));
    }

    #[test]
    fn a_pkg_archive_may_list_no_installs_but_a_zip_may_not() {
        let pkg = BUNDLES.replace("Blue-Channel-1.0.0-macos-bundles.zip", "Blue-Channel-1.0.0-macos.pkg")
            .replace("\"installs\": [{\"format\": \"vst3\", \"path\": \"Library/Audio/Plug-Ins/VST3/Blue Channel.vst3\"}]", "\"installs\": []");
        assert!(parse_any(&pkg).is_ok(), "a pkg needs no install list");
        let zip = pkg.replace(".pkg", ".zip");
        assert!(parse_any(&zip).is_err(), "a zip does");
        // A legacy disk image entry as the site publishes it: no install list at all.
        let dmg = pkg.replace("Blue-Channel-1.0.0-macos.pkg", "Blue-Channel-Legacy-1.0.0.dmg");
        let key = dmg.find("\"installs\": []").unwrap();
        let comma = dmg[..key].rfind(',').unwrap();
        let dmg = format!("{}{}", &dmg[..comma], &dmg[key + "\"installs\": []".len()..]);
        assert!(!dmg.contains("installs"), "{dmg}");
        assert!(parse_any(&dmg).is_ok(), "a disk image is opened, not unpacked");
        assert!(parse_any(&dmg.replace(".dmg", "-linux-x86_64.tar.gz")).is_err(), "a .tar.gz is unpacked");
    }

    #[test]
    fn build_class_is_optional_on_an_archive() {
        let with = BUNDLES.replace("\"min_os\": \"11.0\",", "\"min_os\": \"11.0\", \"build_class\": \"modern\",");
        match parse_any(&with).expect("valid") {
            Manifest::V2(m) => assert_eq!(m.archives[0].build_class.as_deref(), Some("modern")),
            other => panic!("expected schema 2, got {other:?}"),
        }
        match parse_any(BUNDLES).expect("valid") {
            Manifest::V2(m) => assert_eq!(m.archives[0].build_class, None),
            other => panic!("expected schema 2, got {other:?}"),
        }
    }

    #[test]
    fn parse_any_rejects_unknown_schemas_and_bad_archives() {
        assert!(matches!(parse_any(&BUNDLES.replace("\"schema\": 2", "\"schema\": 3")), Err(ManifestError::Schema(3))));
        assert!(parse_any("{}").is_err());
        assert!(parse_any(&BUNDLES.replace("107a8c7ea664940d4b95be9319e62f6c0140f2a8b16234dcaca9efe181e7193a", "xyz")).is_err());
        assert!(parse_any(&BUNDLES.replace("\"installs\": [{\"format\": \"vst3\", \"path\": \"Library/Audio/Plug-Ins/VST3/Blue Channel.vst3\"}]", "\"installs\": []")).is_err());
    }

    #[test]
    fn rejects_unknown_fields_and_long_highlight_lists() {
        assert!(matches!(parse(&GOOD.replace("\"plugin\"", "\"plugn\"")), Err(ManifestError::Json(_))));
        let six = GOOD.replace("[\"Signed AAX build\"]", "[\"a\",\"b\",\"c\",\"d\",\"e\",\"f\"]");
        assert!(matches!(parse(&six), Err(ManifestError::TooManyHighlights(6))));
    }
}
