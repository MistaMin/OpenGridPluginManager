//! Real release JSON captured from GitHub (see tests/fixtures) through the same parser the client
//! uses, then resolved into the release model. Runs offline.

use ogpm_manifest::{changes_since, resolve, status, Arch, HighlightSource, Platform, PluginRelease, ResolveError, Status, Version};
use ogpm_updater::json;

fn load(file: &str) -> String {
    let path = format!("{}/tests/fixtures/{}", env!("CARGO_MANIFEST_DIR"), file);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn latest(repo: &str, file: &str) -> PluginRelease {
    let raw = json::release(&load(file)).expect("parses");
    resolve(repo, &raw, None).expect("resolves")
}

/// A system newer than any build's minimum.
const NEWEST: [u64; 3] = [99, 0, 0];

fn installer_name(rel: &PluginRelease, p: Platform, cpu: Arch) -> Option<String> {
    rel.installer(p, cpu, NEWEST).map(|a| a.name.clone())
}

#[test]
fn hybrideq_latest_resolves_with_notes_and_checksums() {
    let rel = latest("MistaMin/HybridEQ", "HybridEQ-latest.json");
    assert_eq!(rel.version.to_string(), "1.6.13");
    assert_eq!(rel.highlight_source, HighlightSource::NotesBullets);
    assert_eq!(rel.highlights.len(), 5);
    assert_eq!(rel.highlights[0], "Avid AAX Format");
    assert!(rel.assets.iter().all(|a| a.sha256.is_some()), "every asset carries the service digest");
    assert!(rel.notes_url.as_deref().unwrap_or("").contains("v1.6.13") || rel.notes_url.is_some());
}

#[test]
fn hybrideq_picks_the_right_installer_per_platform() {
    let rel = latest("MistaMin/HybridEQ", "HybridEQ-latest.json");
    assert_eq!(installer_name(&rel, Platform::MacOs, Arch::Arm64).as_deref(), Some("HybridEQ-Installer.pkg"));
    assert_eq!(installer_name(&rel, Platform::MacOs, Arch::X64).as_deref(), Some("HybridEQ-Installer.pkg"));
    assert_eq!(installer_name(&rel, Platform::Windows, Arch::X64).as_deref(), Some("HybridEQ-1.6.13-x64.msi"));
    assert_eq!(installer_name(&rel, Platform::Windows, Arch::Arm64).as_deref(), Some("HybridEQ-1.6.13-windows-arm64.zip"));
    assert_eq!(installer_name(&rel, Platform::Linux, Arch::X64).as_deref(), Some("HybridEQ-1.6.13-linux-x86_64.tar.gz"));
    assert_eq!(installer_name(&rel, Platform::Linux, Arch::Arm64).as_deref(), Some("HybridEQ-1.6.13-linux-aarch64.tar.gz"));
    assert!(rel.installer(Platform::Any, Arch::X64, NEWEST).is_none());
}

#[test]
fn openpreamp_prefers_pkg_and_matches_windows_cpu() {
    let raw = json::releases(&load("OpenPreamp-releases.json")).expect("parses");
    let newest = resolve("MistaMin/OpenPreamp", &raw[0], None).expect("resolves");
    assert_eq!(installer_name(&newest, Platform::MacOs, Arch::Arm64).as_deref(), Some("OpenPreamp-1.1.2-Installer.pkg"));
    assert_eq!(installer_name(&newest, Platform::Windows, Arch::X64).as_deref(), Some("OpenPreamp-1.1.2-windows-x86_64.zip"));
    assert_eq!(installer_name(&newest, Platform::Windows, Arch::Arm64).as_deref(), Some("OpenPreamp-1.1.2-windows-arm64.zip"));
    assert_eq!(newest.highlight_source, HighlightSource::NotesParagraph);
    assert!(newest.highlights[0].chars().count() <= 140);
}

#[test]
fn blue_and_tube_channel_installers() {
    let blue = latest("MistaMin/BlueChannel", "BlueChannel-latest.json");
    assert_eq!(installer_name(&blue, Platform::MacOs, Arch::Arm64).as_deref(), Some("BlueChannel-1.0.0-macos.pkg"));
    assert_eq!(installer_name(&blue, Platform::Windows, Arch::X64).as_deref(), Some("BlueChannel-1.0.0-windows-x64-setup.exe"));
    assert_eq!(blue.highlight_source, HighlightSource::NotesParagraph);

    let tube = latest("MistaMin/TubeChannel", "TubeChannel-latest.json");
    assert_eq!(tube.version.to_string(), "1.2.3");
    assert_eq!(installer_name(&tube, Platform::MacOs, Arch::Arm64).as_deref(), Some("TubeChannel-1.2.3.pkg"));
    assert_eq!(installer_name(&tube, Platform::Windows, Arch::X64).as_deref(), Some("TubeChannel-1.2.3-win.exe"));
    assert_eq!(tube.highlights, vec!["This patch release adds a dedicated standalone app icon and refreshes the cross-platform release packages.".to_string()]);
}

#[test]
fn version_comes_from_title_when_the_tag_has_no_number() {
    let mut raw = json::release(&load("TubeChannel-latest.json")).expect("parses");
    raw.tag = "latest".into();
    raw.title = Some("Tube Channel 1.2.1 — Offline Bounce".into());
    let rel = resolve("MistaMin/TubeChannel", &raw, None).expect("resolves");
    assert_eq!(rel.version.to_string(), "1.2.1");

    raw.title = None;
    assert!(matches!(resolve("x/y", &raw, None), Err(ResolveError::NoVersion(_))));
}

#[test]
fn drafts_are_never_offered() {
    let mut raw = json::release(&load("TubeChannel-latest.json")).expect("parses");
    raw.draft = true;
    assert_eq!(resolve("x/y", &raw, None).unwrap_err(), ResolveError::Draft);
}

#[test]
fn changes_since_lists_newer_releases_newest_first() {
    let raw = json::releases(&load("HybridEQ-releases.json")).expect("parses");
    let releases: Vec<PluginRelease> = raw.iter().map(|r| resolve("MistaMin/HybridEQ", r, None).unwrap()).collect();

    let since = changes_since(&releases, &Version::parse("1.6.10").unwrap());
    let versions: Vec<String> = since.iter().map(|r| r.version.to_string()).collect();
    assert_eq!(versions, vec!["1.6.13", "1.6.12", "1.6.11"]);

    assert!(changes_since(&releases, &Version::parse("1.6.13").unwrap()).is_empty());
}

#[test]
fn pre_releases_are_left_out_of_changes() {
    let mut raw = json::releases(&load("HybridEQ-releases.json")).expect("parses");
    raw[1].prerelease = true;
    let releases: Vec<PluginRelease> = raw.iter().map(|r| resolve("MistaMin/HybridEQ", r, None).unwrap()).collect();
    let versions: Vec<String> = changes_since(&releases, &Version::parse("1.6.10").unwrap()).iter().map(|r| r.version.to_string()).collect();
    assert_eq!(versions, vec!["1.6.13", "1.6.11"]);
}

#[test]
fn status_compares_installed_with_latest() {
    let v = |s: &str| Version::parse(s).unwrap();
    assert_eq!(status(None, Some(&v("1.0"))), Status::NotInstalled);
    assert_eq!(status(Some(&v("1.0")), None), Status::Unknown);
    assert_eq!(status(Some(&v("1.6.12")), Some(&v("1.6.13"))), Status::UpdateAvailable);
    assert_eq!(status(Some(&v("1.6.13")), Some(&v("1.6.13.0"))), Status::UpToDate);
    assert_eq!(status(Some(&v("1.7.0")), Some(&v("1.6.13"))), Status::AheadOfRelease);
}

#[test]
fn a_schema_2_manifest_points_the_installer_at_its_bundle_zip() {
    use ogpm_manifest::{parse_any, Manifest};
    let manifest = parse_any(&load("BlueChannel-bundles-schema2.json")).expect("schema 2 parses");
    assert!(matches!(manifest, Manifest::V2(_)));
    let raw = ogpm_manifest::RawRelease {
        tag: "v1.0.0".into(),
        assets: vec![ogpm_manifest::RawAsset {
            name: "Blue-Channel-1.0.0-macos-bundles.zip".into(),
            url: "https://example.invalid/bundles.zip".into(),
            size: 3967,
            digest: None,
        }],
        ..Default::default()
    };
    let rel = resolve("MistaMin/BlueChannel", &raw, Some(&manifest)).expect("resolves");
    assert_eq!(rel.highlight_source, HighlightSource::Manifest);
    let zip = rel.installer(Platform::MacOs, Arch::Arm64, NEWEST).expect("the bundle zip is the macOS installer");
    assert_eq!(zip.name, "Blue-Channel-1.0.0-macos-bundles.zip");
    assert_eq!(zip.sha256.as_deref(), Some("107a8c7ea664940d4b95be9319e62f6c0140f2a8b16234dcaca9efe181e7193a"));
    assert_eq!(zip.min_os.as_ref().map(|v| v.to_string()).as_deref(), Some("11.0"));
    assert_eq!(zip.installs.len(), 4);
    assert_eq!(zip.installs[0].path, "Library/Audio/Plug-Ins/VST3/Blue Channel.vst3");
}

fn raw_with(names: &[&str]) -> ogpm_manifest::RawRelease {
    ogpm_manifest::RawRelease {
        tag: "v1.0.0".into(),
        assets: names
            .iter()
            .map(|n| ogpm_manifest::RawAsset { name: (*n).into(), url: format!("https://example.invalid/{n}"), size: 1, digest: Some("a".repeat(64)) })
            .collect(),
        ..Default::default()
    }
}

#[test]
fn a_build_for_the_other_cpu_is_never_offered() {
    let rel = resolve("x/y", &raw_with(&["Demo-1.0.0-windows-arm64.zip"]), None).unwrap();
    assert_eq!(installer_name(&rel, Platform::Windows, Arch::X64), None, "an x64 machine cannot run an ARM64 build");
    assert_eq!(installer_name(&rel, Platform::Windows, Arch::Arm64).as_deref(), Some("Demo-1.0.0-windows-arm64.zip"));
}

#[test]
fn a_runnable_legacy_zip_wins_over_a_pkg_this_system_cannot_run() {
    let manifest = ogpm_manifest::parse_any(&format!(
        r#"{{"schema": 2, "plugin": "Demo", "version": "1.0.0", "archives": [
          {{"os": "macos", "arch": ["universal"], "min_os": "11.0", "name": "Demo-1.0.0-macos.pkg", "size": 1, "sha256": "{a}", "installs": []}},
          {{"os": "macos", "arch": ["universal"], "min_os": "10.6", "name": "Demo-1.0.0-macos-legacy.zip", "size": 1, "sha256": "{a}",
            "installs": [{{"format": "vst3", "path": "Library/Audio/Plug-Ins/VST3/Demo.vst3"}}]}}]}}"#,
        a = "a".repeat(64)
    ))
    .unwrap();
    let rel = resolve("x/y", &raw_with(&["Demo-1.0.0-macos.pkg", "Demo-1.0.0-macos-legacy.zip"]), Some(&manifest)).unwrap();
    let name = |os| rel.installer(Platform::MacOs, Arch::X64, os).map(|a| a.name.as_str());
    assert_eq!(name([10, 6, 8]), Some("Demo-1.0.0-macos-legacy.zip"));
    assert_eq!(name([15, 0, 0]), Some("Demo-1.0.0-macos.pkg"));
    assert_eq!(name([10, 5, 0]), None);
}
