//! The window driven the way a user drives it: mouse clicks on the list and buttons, ticks that
//! deliver background results. The network is a local server that serves captured GitHub
//! responses, so the checks and downloads run for real without touching GitHub.

use goodlookindri_shell::{App, Event};
use ogpm_app::app::{id, layout, GuiApp};
use ogpm_app::demo;
use ogpm_app::model::{parse_catalog, Latest, Machine, Manager, Plugin};
use ogpm_app::tasks::channel_work;
use ogpm_manifest::{resolve, Arch, Platform, RawAsset, RawRelease, Version};
use ogpm_scan::{Format, Roots};
use ogpm_updater::{Cache, Client};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAC: Machine = Machine { platform: Platform::MacOs, cpu: Arch::Arm64, os: [15, 7, 5] };

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/updater/tests/fixtures").join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Serves `routes` by exact path. Anything else is a 404.
fn serve(routes: Vec<(String, Vec<u8>)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut stream) = conn else { continue };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 1024];
            while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 16 * 1024 {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
            }
            let head = String::from_utf8_lossy(&buf).to_string();
            let target = head.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/").to_string();
            let path = target.split('?').next().unwrap_or("").to_string();
            let (status, body) = match routes.iter().find(|(p, _)| *p == path) {
                Some((_, b)) => ("200 OK", b.clone()),
                None => ("404 Not Found", b"{\"message\":\"Not Found\"}".to_vec()),
            };
            let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(&body);
        }
    });
    base
}

/// The four catalogue plugins served from the captured fixtures, as GitHub would answer.
fn github_routes() -> Vec<(String, Vec<u8>)> {
    vec![
        ("/repos/MistaMin/HybridEQ/releases/latest".into(), fixture("HybridEQ-latest.json")),
        ("/repos/MistaMin/HybridEQ/releases".into(), fixture("HybridEQ-releases.json")),
        ("/repos/MistaMin/OpenPreamp/releases/latest".into(), fixture("OpenPreamp-latest.json")),
        ("/repos/MistaMin/OpenPreamp/releases".into(), fixture("OpenPreamp-releases.json")),
        ("/repos/MistaMin/BlueChannel/releases/latest".into(), fixture("BlueChannel-latest.json")),
        ("/repos/MistaMin/TubeChannel/releases/latest".into(), fixture("TubeChannel-latest.json")),
        ("/repos/MistaMin/TubeChannel/releases".into(), fixture("TubeChannel-releases.json")),
    ]
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

fn click(app: &mut GuiApp, x: f32, y: f32) {
    app.event(Event::MouseMove { x, y });
    app.event(Event::MouseDown { x, y });
    app.event(Event::MouseUp { x, y });
}

/// Centre of plugin row `k` in the tree, and of the buttons, from the window layout.
fn row(k: usize) -> (f32, f32) {
    layout::plugin_row_centre(k)
}
const ACTION_BUTTON: (f32, f32) = (282.0, 614.0);
const CHECK_BUTTON: (f32, f32) = (88.0, 614.0);

fn pump_until(app: &mut GuiApp, what: &str, mut done: impl FnMut(&GuiApp) -> bool) {
    let start = Instant::now();
    while !done(app) {
        assert!(start.elapsed() < Duration::from_secs(20), "timed out waiting for {what}; status: {:?}", app.status());
        app.event(Event::Tick { dt: 0.016 });
        std::thread::sleep(Duration::from_millis(5));
    }
    app.event(Event::Tick { dt: 0.016 });
}

fn catalog() -> Vec<Plugin> {
    parse_catalog(include_str!("../../catalog.json")).unwrap().iter().map(Plugin::new).collect()
}

fn manager_for(repo: &str) -> Manager {
    Manager::new(Version::parse("0.1.0").unwrap(), repo)
}

#[test]
fn clicking_a_plugin_row_shows_its_details() {
    let mut app = GuiApp::demo(demo::plugins(), demo::manager(), true);
    assert!(app.text(id::DETAIL).unwrap().starts_with("HybridEQ"));
    click(&mut app, row(1).0, row(1).1);
    let detail = app.text(id::DETAIL).unwrap();
    assert!(detail.starts_with("OpenPreamp"), "{detail}");
    assert!(detail.contains("Status: not installed"));
    assert_eq!(app.button_label(id::ACTION).unwrap(), "Install 1.1.2");
}

#[test]
fn demo_mode_offers_the_update_but_downloads_nothing() {
    let mut app = GuiApp::demo(demo::plugins(), demo::manager(), true);
    assert_eq!(app.button_label(id::ACTION).unwrap(), "Update to 1.6.13");
    click(&mut app, ACTION_BUTTON.0, ACTION_BUTTON.1);
    assert!(app.status().starts_with("Demo data"), "{}", app.status());
    assert_eq!(app.button_label(id::ACTION).unwrap(), "Update to 1.6.13");
    assert!(!app.manager().update_available());
}

#[test]
fn checks_run_in_the_background_and_fill_the_list() {
    let base = serve(github_routes());
    let scratch = tempfile::tempdir().unwrap();
    // A HybridEQ 1.6.10 installed in a temporary VST3 folder; the others are not installed.
    let vst3 = scratch.path().join("VST3");
    let bundle = vst3.join("HybridEQ.vst3").join("Contents");
    std::fs::create_dir_all(&bundle).unwrap();
    std::fs::write(
        bundle.join("Info.plist"),
        "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>CFBundleShortVersionString</key><string>1.6.10</string></dict></plist>",
    )
    .unwrap();
    let client = Client::new("ogpm-flows").with_api_base(base).with_cache(Cache::new(scratch.path().join("cache")));
    let (work, rx) = channel_work(Arc::new(client), Arc::new(Roots::new(vec![(Format::Vst3, vst3)])), scratch.path().join("downloads"), MAC);
    let mut app = GuiApp::with_work(catalog(), manager_for("MistaMin/OpenGridPluginManager"), work, rx, true);
    app.check_all();

    pump_until(&mut app, "all checks", |a| {
        a.plugins().iter().all(|p| !matches!(p.latest, Latest::Checking | Latest::Unchecked))
    });

    assert_eq!(app.button_label(id::CHECK).unwrap(), "Check now");
    let rows: Vec<String> = app.plugins().iter().map(|p| p.list_row()).collect();
    assert_eq!(rows[0], "HybridEQ   1.6.10 to 1.6.13");
    assert_eq!(rows[1], "OpenPreamp   not installed");
    assert!(app.text(id::DETAIL).unwrap().contains("Changes since 1.6.10:"));
    assert!(app.text(id::DETAIL).unwrap().contains("1.6.12"));
    // The manager's repository is not published in this test: its line says so.
    assert!(app.manager().status_line().contains("could not check for updates"), "{}", app.manager().status_line());
    assert_eq!(app.button_label(id::MANAGER).unwrap(), "Update check failed");
}

#[test]
fn an_unreachable_plugin_is_reported_as_failed_and_the_others_still_load() {
    let mut routes = github_routes();
    routes.retain(|(p, _)| p != "/repos/MistaMin/TubeChannel/releases/latest");
    let base = serve(routes);
    let scratch = tempfile::tempdir().unwrap();
    let client = Client::new("ogpm-flows").with_api_base(base).with_cache(Cache::new(scratch.path()));
    let (work, rx) = channel_work(Arc::new(client), Arc::new(Roots::new(vec![])), scratch.path().join("downloads"), MAC);
    let mut app = GuiApp::with_work(catalog(), manager_for("MistaMin/OpenGridPluginManager"), work, rx, true);
    app.check_all();
    pump_until(&mut app, "checks", |a| a.plugins().iter().all(|p| !matches!(p.latest, Latest::Checking | Latest::Unchecked)));
    let tube = &app.plugins()[3];
    assert!(matches!(tube.latest, Latest::Failed(_)), "{:?}", tube.latest);
    assert_eq!(tube.list_row(), "Tube Channel   not installed, check failed");
    assert!(matches!(app.plugins()[0].latest, Latest::Ready(_)));
}

/// A release whose one installer is served by the local server, with the given digest.
fn local_release(base: &str, digest: String, size: u64) -> ogpm_manifest::PluginRelease {
    let raw = RawRelease {
        tag: "v1.1".into(),
        assets: vec![RawAsset { name: "Demo-1.1-Installer.pkg".into(), url: format!("{base}/dl/Demo-1.1-Installer.pkg"), size, digest: Some(digest) }],
        ..Default::default()
    };
    resolve("MistaMin/Demo", &raw, None).unwrap()
}

fn plugin_with(release: ogpm_manifest::PluginRelease, installed: &str) -> Plugin {
    let mut p = Plugin::new(&parse_catalog(r#"{"plugins":[{"repo":"MistaMin/Demo","name":"Demo"}]}"#).unwrap()[0]);
    p.installed = Some(ogpm_scan::Installation {
        name: "Demo".into(),
        bundles: vec![ogpm_scan::Bundle {
            format: Format::Vst3,
            path: PathBuf::from("/x/Demo.vst3"),
            version: Some(Version::parse(installed).unwrap()),
            source: None,
        }],
    });
    p.latest = Latest::Ready(Box::new(release.clone()));
    p.history = vec![release];
    p
}

#[test]
fn update_downloads_verifies_and_installs_a_pkg_as_a_dry_run() {
    let payload = b"pretend installer bytes".to_vec();
    let base = serve(vec![("/dl/Demo-1.1-Installer.pkg".into(), payload.clone())]);
    let scratch = tempfile::tempdir().unwrap();
    let client = Client::new("ogpm-flows").with_api_base(base.clone()).with_cache(Cache::new(scratch.path()));
    let downloads = scratch.path().join("downloads");
    let (work, rx) = channel_work(Arc::new(client), Arc::new(Roots::new(vec![])), downloads.clone(), MAC);
    let plugin = plugin_with(local_release(&base, hex(&Sha256::digest(&payload)), payload.len() as u64), "1.0");
    let mut app = GuiApp::with_work(vec![plugin], manager_for("x/y"), work, rx, true);

    assert_eq!(app.button_label(id::ACTION).unwrap(), "Update to 1.1");
    click(&mut app, ACTION_BUTTON.0, ACTION_BUTTON.1);
    assert!(app.status().starts_with("Downloading Demo-1.1-Installer.pkg"), "{}", app.status());

    pump_until(&mut app, "the download", |a| matches!(a.plugins()[0].download, ogpm_app::model::Download::Verified { .. }));
    assert_eq!(app.button_label(id::ACTION).unwrap(), "Install 1.1");
    assert!(app.status().starts_with("Downloaded and checked"), "{}", app.status());
    let path = match &app.plugins()[0].download {
        ogpm_app::model::Download::Verified { path, .. } => path.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(std::fs::read(&path).unwrap(), payload);
    assert!(path.starts_with(&downloads), "kept under the downloads folder");

    click(&mut app, ACTION_BUTTON.0, ACTION_BUTTON.1);
    assert_eq!(app.status(), format!("(dry run) would run the installer on {} with administrator rights.", path.to_string_lossy()));
}

#[test]
fn a_download_that_fails_its_checksum_is_not_kept_and_can_be_retried() {
    let payload = b"tampered bytes".to_vec();
    let base = serve(vec![("/dl/Demo-1.1-Installer.pkg".into(), payload.clone())]);
    let scratch = tempfile::tempdir().unwrap();
    let client = Client::new("ogpm-flows").with_api_base(base.clone()).with_cache(Cache::new(scratch.path()));
    let (work, rx) = channel_work(Arc::new(client), Arc::new(Roots::new(vec![])), scratch.path().join("downloads"), MAC);
    let plugin = plugin_with(local_release(&base, "0".repeat(64), payload.len() as u64), "1.0");
    let mut app = GuiApp::with_work(vec![plugin], manager_for("x/y"), work, rx, true);

    click(&mut app, ACTION_BUTTON.0, ACTION_BUTTON.1);
    pump_until(&mut app, "the failed download", |a| matches!(a.plugins()[0].download, ogpm_app::model::Download::Failed { .. }));
    assert_eq!(app.button_label(id::ACTION).unwrap(), "Retry download");
    assert!(app.status().contains("failed") && app.status().contains("checksum"), "{}", app.status());
    let kept = scratch.path().join("downloads").join("x").join("y").join("v1.1").join("Demo-1.1-Installer.pkg");
    assert!(!kept.exists(), "a file that fails its digest is removed");
}

#[test]
fn a_release_without_a_checksum_cannot_be_downloaded() {
    let base = "http://127.0.0.1:9";
    let raw = RawRelease {
        tag: "v1.1".into(),
        assets: vec![RawAsset { name: "Demo-1.1-Installer.pkg".into(), url: format!("{base}/x"), size: 1, digest: None }],
        ..Default::default()
    };
    let release = resolve("x/y", &raw, None).unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let client = Client::new("ogpm-flows").with_cache(Cache::new(scratch.path()));
    let (work, rx) = channel_work(Arc::new(client), Arc::new(Roots::new(vec![])), scratch.path().join("downloads"), MAC);
    let mut app = GuiApp::with_work(vec![plugin_with(release, "1.0")], manager_for("x/y"), work, rx, true);
    assert_eq!(app.button_label(id::ACTION).unwrap(), "No checksum, cannot verify");
    click(&mut app, ACTION_BUTTON.0, ACTION_BUTTON.1);
    assert!(matches!(app.plugins()[0].download, ogpm_app::model::Download::Idle));
}

#[test]
fn the_check_button_is_inert_in_demo_mode() {
    let mut app = GuiApp::demo(demo::plugins(), demo::manager(), true);
    click(&mut app, CHECK_BUTTON.0, CHECK_BUTTON.1);
    assert!(app.status().starts_with("Demo data"));
}

/// A schema 2 release whose one archive is `zip_bytes`, served from the local server.
fn bundle_release(base: &str, zip_name: &str, zip_bytes: &[u8]) -> ogpm_manifest::PluginRelease {
    let manifest_json = format!(
        r#"{{"schema": 2, "plugin": "Demo", "version": "1.1", "highlights": ["Bundles"],
          "archives": [{{"os": "macos", "arch": ["universal"], "min_os": "11.0", "name": "{zip_name}",
            "size": {}, "sha256": "{}",
            "installs": [{{"format": "vst3", "path": "Library/Audio/Plug-Ins/VST3/Demo.vst3"}}]}}]}}"#,
        zip_bytes.len(),
        hex(&Sha256::digest(zip_bytes))
    );
    let manifest = ogpm_manifest::parse_any(&manifest_json).unwrap();
    let raw = RawRelease {
        tag: "v1.1".into(),
        assets: vec![RawAsset { name: zip_name.into(), url: format!("{base}/dl/{zip_name}"), size: zip_bytes.len() as u64, digest: None }],
        ..Default::default()
    };
    resolve("MistaMin/Demo", &raw, Some(&manifest)).unwrap()
}

fn demo_bundle_zip() -> Vec<u8> {
    let mut buf = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let opts = zip::write::SimpleFileOptions::default();
        for (name, body) in [
            ("Library/Audio/Plug-Ins/VST3/Demo.vst3/Contents/MacOS/Demo", "binary 1.1"),
            ("Library/Application Support/Demo/Licenses/LICENSE.txt", "MIT"),
        ] {
            use std::io::Write;
            zip.start_file(name, opts).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }
    buf
}

fn pump_to_verified(app: &mut GuiApp) {
    pump_until(app, "the archive download", |a| matches!(a.plugins()[0].download, ogpm_app::model::Download::Verified { .. }));
}

/// The same flow on Windows: the generated script is PowerShell, and the archive's
/// "Common Files" tree is copied into the install root.
#[cfg(windows)]
#[test]
fn a_verified_archive_installs_into_the_install_root_and_reports_it_windows() {
    const WIN: Machine = Machine { platform: Platform::Windows, cpu: Arch::X64, os: [10, 0, 0] };
    let mut buf = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let opts = zip::write::SimpleFileOptions::default();
        for (name, body) in [
            ("Common Files/VST3/Demo.vst3/Contents/x86_64-win/Demo.vst3", "binary 1.1"),
            ("Common Files/Demo/Licenses/LICENSE.txt", "MIT"),
        ] {
            zip.start_file(name, opts).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }
    let zip_bytes = buf;
    let zip_name = "Demo-1.1-windows-bundles.zip";
    let base = serve(vec![(format!("/dl/{zip_name}"), zip_bytes.clone())]);
    let manifest_json = format!(
        r#"{{"schema": 2, "plugin": "Demo", "version": "1.1", "highlights": ["Bundles"],
          "archives": [{{"os": "windows", "arch": ["x64"], "min_os": "10.0", "name": "{zip_name}",
            "size": {}, "sha256": "{}",
            "installs": [{{"format": "vst3", "path": "Common Files/VST3/Demo.vst3"}}]}}]}}"#,
        zip_bytes.len(),
        hex(&Sha256::digest(&zip_bytes))
    );
    let manifest = ogpm_manifest::parse_any(&manifest_json).unwrap();
    let raw = RawRelease {
        tag: "v1.1".into(),
        assets: vec![RawAsset { name: zip_name.into(), url: format!("{base}/dl/{zip_name}"), size: zip_bytes.len() as u64, digest: None }],
        ..Default::default()
    };
    let release = resolve("MistaMin/Demo", &raw, Some(&manifest)).unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let client = Client::new("ogpm-flows").with_api_base(base.clone()).with_cache(Cache::new(scratch.path()));
    let (mut work, rx) = channel_work(Arc::new(client), Arc::new(Roots::new(vec![])), scratch.path().join("downloads"), WIN);
    let install_root = scratch.path().join("system");
    work.install_root = install_root.clone();
    work.elevate = false;
    let plugin = plugin_with(release, "1.0");
    let mut app = GuiApp::with_work(vec![plugin], manager_for("x/y"), work, rx, false);

    click(&mut app, ACTION_BUTTON.0, ACTION_BUTTON.1);
    pump_to_verified(&mut app);
    assert_eq!(app.button_label(id::ACTION).unwrap(), "Install 1.1");

    click(&mut app, ACTION_BUTTON.0, ACTION_BUTTON.1);
    assert_eq!(app.button_label(id::ACTION).unwrap(), "Installing...");
    pump_until(&mut app, "the install", |a| !matches!(a.plugins()[0].install, ogpm_app::model::InstallState::Running));

    assert!(app.status().starts_with("Installed Demo 1.1"), "{}", app.status());
    assert_eq!(
        std::fs::read_to_string(install_root.join("Common Files/VST3/Demo.vst3/Contents/x86_64-win/Demo.vst3")).unwrap(),
        "binary 1.1"
    );
    assert!(install_root.join("Common Files/Demo/Licenses/LICENSE.txt").exists(), "resources come too");
}

// Runs the generated macOS shell script through /bin/sh, so it can only run where one exists.
// The Windows host runs the PowerShell twin above instead.
#[cfg(not(windows))]
#[test]
fn a_verified_archive_installs_into_the_install_root_and_reports_it() {
    let zip_bytes = demo_bundle_zip();
    let zip_name = "Demo-1.1-macos-bundles.zip";
    let base = serve(vec![(format!("/dl/{zip_name}"), zip_bytes.clone())]);
    let scratch = tempfile::tempdir().unwrap();
    let client = Client::new("ogpm-flows").with_api_base(base.clone()).with_cache(Cache::new(scratch.path()));
    let (mut work, rx) = channel_work(Arc::new(client), Arc::new(Roots::new(vec![])), scratch.path().join("downloads"), MAC);
    let install_root = scratch.path().join("system");
    work.install_root = install_root.clone();
    work.elevate = false;
    let plugin = plugin_with(bundle_release(&base, zip_name, &zip_bytes), "1.0");
    let mut app = GuiApp::with_work(vec![plugin], manager_for("x/y"), work, rx, false);

    click(&mut app, ACTION_BUTTON.0, ACTION_BUTTON.1);
    pump_to_verified(&mut app);
    assert_eq!(app.button_label(id::ACTION).unwrap(), "Install 1.1");

    click(&mut app, ACTION_BUTTON.0, ACTION_BUTTON.1);
    assert_eq!(app.button_label(id::ACTION).unwrap(), "Installing...");
    pump_until(&mut app, "the install", |a| !matches!(a.plugins()[0].install, ogpm_app::model::InstallState::Running));

    assert!(app.status().starts_with("Installed Demo 1.1"), "{}", app.status());
    assert_eq!(std::fs::read_to_string(install_root.join("Library/Audio/Plug-Ins/VST3/Demo.vst3/Contents/MacOS/Demo")).unwrap(), "binary 1.1");
    assert!(install_root.join("Library/Application Support/Demo/Licenses/LICENSE.txt").exists(), "resources come too");
}

#[test]
fn a_dry_run_describes_the_install_and_changes_nothing() {
    let zip_bytes = demo_bundle_zip();
    let zip_name = "Demo-1.1-macos-bundles.zip";
    let base = serve(vec![(format!("/dl/{zip_name}"), zip_bytes.clone())]);
    let scratch = tempfile::tempdir().unwrap();
    let client = Client::new("ogpm-flows").with_api_base(base.clone()).with_cache(Cache::new(scratch.path()));
    let (mut work, rx) = channel_work(Arc::new(client), Arc::new(Roots::new(vec![])), scratch.path().join("downloads"), MAC);
    let install_root = scratch.path().join("system");
    work.install_root = install_root.clone();
    work.elevate = false;
    let plugin = plugin_with(bundle_release(&base, zip_name, &zip_bytes), "1.0");
    let mut app = GuiApp::with_work(vec![plugin], manager_for("x/y"), work, rx, true);

    click(&mut app, ACTION_BUTTON.0, ACTION_BUTTON.1);
    pump_to_verified(&mut app);
    click(&mut app, ACTION_BUTTON.0, ACTION_BUTTON.1);
    assert!(app.status().starts_with("(dry run) would install 1 bundle(s)"), "{}", app.status());
    assert!(!install_root.exists(), "nothing was written to the install root");
}

/// The catalogue has more plugins than the list shows at once, so the wheel has to reach the last
/// one. Without the scroll the extra plugins exist in the data and are invisible in the window.
#[test]
fn the_list_scrolls_to_reach_the_last_catalogue_plugin() {
    let mut app = GuiApp::demo(catalog(), manager_for("MistaMin/OpenGridPluginManager"), true);
    let names: Vec<String> = app.plugins().iter().map(|p| p.name.clone()).collect();
    assert_eq!(names.len(), 9, "{names:?}");
    let last = names.last().unwrap().clone();

    for _ in 0..6 {
        app.event(Event::MouseWheel { x: layout::LIST.x + 60.0, y: 300.0, dy: -50.0 });
    }
    // The tree is clamped at the bottom, so the last plugin's row sits just above the list's edge.
    click(&mut app, layout::LIST.x + 60.0, layout::LIST.y + layout::LIST.h - 20.0);
    let detail = app.text(id::DETAIL).unwrap();
    assert!(detail.starts_with(&last), "expected {last}, got {detail}");
}
