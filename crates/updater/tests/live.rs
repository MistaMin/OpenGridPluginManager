//! Checks against the real GitHub API and the four catalogue plugins. Network needed, so these
//! are ignored by default. Run with: cargo test -p ogpm-updater --test live -- --ignored --nocapture

use ogpm_manifest::{resolve, Arch, Platform};
use ogpm_updater::{Cache, Client};

fn client(dir: &std::path::Path) -> Client {
    Client::new(concat!("OpenGridPluginManager-tests/", env!("CARGO_PKG_VERSION"))).with_cache(Cache::new(dir))
}

#[test]
#[ignore]
fn latest_release_of_each_catalogue_plugin_resolves_with_an_installer() {
    let dir = tempfile::tempdir().unwrap();
    let client = client(dir.path());
    for repo in ["MistaMin/HybridEQ", "MistaMin/OpenPreamp", "MistaMin/BlueChannel", "MistaMin/TubeChannel"] {
        let mut raw = client.latest(repo).unwrap_or_else(|e| panic!("{repo}: {e}"));
        let manifest = client.manifest(&raw).unwrap();
        client.fill_digests(&mut raw).unwrap();
        let rel = resolve(repo, &raw, manifest.as_ref()).unwrap_or_else(|e| panic!("{repo}: {e}"));
        println!("{repo}: {} ({:?}, {} highlights)", rel.version, rel.highlight_source, rel.highlights.len());
        assert!(rel.installer(Platform::MacOs, Arch::Arm64, [99, 0, 0]).is_some(), "{repo} has a macOS installer");
        assert!(rel.installer(Platform::Windows, Arch::X64, [99, 0, 0]).is_some(), "{repo} has a Windows installer");
        assert!(!rel.highlights.is_empty(), "{repo} has highlights");
    }
}

#[test]
#[ignore]
fn recent_releases_list_is_newest_first_without_drafts() {
    let dir = tempfile::tempdir().unwrap();
    let releases = client(dir.path()).releases("MistaMin/HybridEQ", 10).unwrap();
    assert!(releases.len() >= 3);
    assert!(releases.iter().all(|r| !r.draft));
    let versions: Vec<_> = releases.iter().filter_map(|r| ogpm_manifest::Version::parse(&r.tag)).collect();
    assert!(versions.windows(2).all(|w| w[0] >= w[1]), "newest first: {versions:?}");
}

#[test]
#[ignore]
fn a_real_asset_downloads_and_verifies_against_its_digest() {
    let dir = tempfile::tempdir().unwrap();
    let client = client(dir.path());
    let raw = client.latest("MistaMin/HybridEQ").unwrap();
    // Any digested asset proves the path; the smallest keeps the test quick and survives releases.
    let asset = raw
        .assets
        .iter()
        .filter(|a| a.digest.is_some())
        .min_by_key(|a| a.size)
        .expect("a digested asset on the latest release");
    let digest = asset.digest.clone().expect("the service digests every asset").trim_start_matches("sha256:").to_string();
    let dest = dir.path().join("out").join(&asset.name);
    let bytes = client.download(&asset.url, &dest, &digest).unwrap();
    assert_eq!(bytes, asset.size);
    assert!(dest.exists());
}
