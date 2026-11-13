//! Zip install path: fetch the manager zip, verify its SHA-256 the way the app does, extract it, and
//! install it into a test root. Needs the network, so both tests are ignored by default.
//! Run with: cargo test -p ogpm-app --test zip_install -- --ignored
//! Set OGPM_TEST_ZIP to a local copy of the zip to test the install step before it is uploaded.
//! Set OGPM_TEST_ZIP and OGPM_TEST_MANIFEST (its opengrid-manifest.json) to install every path a
//! plugin release lists, as the app would.

use ogpm_app::install;
use ogpm_manifest::{InstallEntry, Platform};
use ogpm_updater::Client;
use std::path::PathBuf;

const URL: &str = "https://opengrid.studio/ogpm/MistaMin/OpenGridPluginManager/0.1.1/OpenGridPluginManager-0.1.1-macos.zip";
const SHA: &str = "8306c321f2d243b5f25caa648583a5a4d2b794ac191ee6ad03d9c0f08fedafcd";

#[test]
#[ignore = "needs a zip: the network, or OGPM_TEST_ZIP"]
fn zip_verifies_and_installs_into_a_test_root() {
    let dir = tempfile::tempdir().unwrap();
    let zip: PathBuf = match std::env::var_os("OGPM_TEST_ZIP") {
        Some(local) => PathBuf::from(local),
        None => {
            let zip = dir.path().join("download").join("manager.zip");
            std::fs::create_dir_all(zip.parent().unwrap()).unwrap();
            let size = Client::new("ogpm-test").download(URL, &zip, SHA).expect("download and verify");
            assert!(size > 0);
            zip
        }
    };

    let staging = dir.path().join("staging");
    install::extract(&zip, &staging).expect("extract");
    let root = dir.path().join("root");
    let installs = vec![InstallEntry { format: "app".into(), path: "Applications/OpenGrid Plugin Manager.app".into() }];
    let copies = install::plan(&staging, &installs, &root).expect("plan");
    let tops = install::top_level(&staging).unwrap();
    let script = dir.path().join("install.sh");
    std::fs::write(&script, install::mac_script(&staging, &copies, &tops, &root, false)).unwrap();
    install::run(Platform::MacOs, &script, false).expect("install script");

    let app = root.join("Applications/OpenGrid Plugin Manager.app");
    assert!(app.join("Contents/Info.plist").exists(), "bundle installed");
    assert!(app.join("Contents/MacOS/ogpm-gui").exists(), "binary installed");
}

#[test]
#[ignore = "needs the network and the published zip"]
fn wrong_checksum_is_refused_and_nothing_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("manager.zip");
    let bad = "0".repeat(64);
    assert!(Client::new("ogpm-test").download(URL, &zip, &bad).is_err());
    assert!(!zip.exists(), "a failed download leaves no file");
}

#[test]
#[ignore = "needs OGPM_TEST_ZIP and OGPM_TEST_MANIFEST"]
fn a_release_zip_installs_every_path_its_manifest_lists() {
    let (Some(zip), Some(manifest)) = (std::env::var_os("OGPM_TEST_ZIP"), std::env::var_os("OGPM_TEST_MANIFEST")) else {
        eprintln!("SKIPPED: set OGPM_TEST_ZIP and OGPM_TEST_MANIFEST to run this check");
        return;
    };
    let text = std::fs::read_to_string(manifest).unwrap();
    let ogpm_manifest::Manifest::V2(m) = ogpm_manifest::parse_any(&text).expect("manifest parses") else { panic!("schema 2 manifest") };
    let archive = m.archives.iter().find(|a| a.os == "macos").expect("a macOS archive");

    let dir = tempfile::tempdir().unwrap();
    let staging = dir.path().join("staging");
    install::extract(&PathBuf::from(zip), &staging).expect("extract");
    let root = dir.path().join("root");
    let installs: Vec<InstallEntry> = archive.installs.iter().map(|i| InstallEntry { format: i.format.clone(), path: i.path.clone() }).collect();
    let copies = install::plan(&staging, &installs, &root).expect("plan");
    let tops = install::top_level(&staging).unwrap();
    let script = dir.path().join("install.sh");
    std::fs::write(&script, install::mac_script(&staging, &copies, &tops, &root, false)).unwrap();
    install::run(Platform::MacOs, &script, false).expect("install script");

    for i in &installs {
        assert!(root.join(&i.path).exists(), "{} was not installed", i.path);
    }
}
