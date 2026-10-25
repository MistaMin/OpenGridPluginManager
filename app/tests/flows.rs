//! The window driven the way a user drives it: mouse clicks on the list and buttons, ticks that
//! deliver background results. The network is a local server that serves captured GitHub
//! responses, so the checks and downloads run for real without touching GitHub.

use goodlookindri_shell::{App, Event};
use ogpm_app::app::{id, GuiApp};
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

const MAC: Machine = Machine { platform: Platform::MacOs, cpu: Arch::Arm64 };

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

/// Centre of list row `k`, and of the buttons, from the window layout.
fn row(k: usize) -> (f32, f32) {
    (60.0, 93.0 + 18.0 * k as f32)
}
const ACTION_BUTTON: (f32, f32) = (465.0, 479.0);
const CHECK_BUTTON: (f32, f32) = (84.0, 479.0);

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
fn update_downloads_verifies_and_hands_off_as_a_dry_run() {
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
    assert_eq!(app.button_label(id::ACTION).unwrap(), "Open installer");
    assert!(app.status().starts_with("Downloaded and checked"), "{}", app.status());
    let path = match &app.plugins()[0].download {
        ogpm_app::model::Download::Verified { path, .. } => path.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(std::fs::read(&path).unwrap(), payload);
    assert!(path.starts_with(&downloads), "kept under the downloads folder");

    click(&mut app, ACTION_BUTTON.0, ACTION_BUTTON.1);
    assert_eq!(app.status(), "(dry run) /usr/bin/open ".to_string() + &path.to_string_lossy() + ". Approve it in the installer, then press Check now.");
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
