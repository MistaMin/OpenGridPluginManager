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
    serve_with(|_| routes)
}

/// As `serve`, for routes whose bodies name the server's own address.
fn serve_with(make: impl FnOnce(&str) -> Vec<(String, Vec<u8>)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let routes = make(&base);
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
/// Clicks the centre of a button's rectangle.
fn press(app: &mut GuiApp, r: goodlookindri::scene::Rect) {
    let (x, y) = layout::centre(r);
    click(app, x, y);
}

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
    press(&mut app, layout::ACTION);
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
    press(&mut app, layout::ACTION);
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

    press(&mut app, layout::ACTION);
    assert_eq!(app.status(), format!("(dry run) would run the installer on {} with administrator rights.", path.to_string_lossy()));
}

#[test]
fn a_download_that_finishes_after_a_newer_release_was_found_is_dropped() {
    use ogpm_app::model::Download;
    use ogpm_app::tasks::{Msg, Target};
    let release = local_release("http://unused", "a".repeat(64), 1);
    // A Mac, whatever the host: the release only has a macOS installer.
    let scratch = tempfile::tempdir().unwrap();
    let (work, rx) = channel_work(Arc::new(Client::new("ogpm-flows")), Arc::new(Roots::new(vec![])), scratch.path().join("downloads"), MAC);
    let mut app = GuiApp::with_work(vec![plugin_with(release, "1.0")], manager_for("x/y"), work, rx, true);
    let finished = |version: &str| Msg::Downloaded {
        target: Target::Plugin(0),
        asset: "Demo-1.1-Installer.pkg".into(),
        version: Version::parse(version).unwrap(),
        result: Ok(PathBuf::from("/d/Demo-1.1-Installer.pkg")),
    };
    app.apply_msg(finished("1.0"));
    assert_eq!(app.plugins()[0].download, Download::Idle, "{}", app.status());
    assert_eq!(app.button_label(id::ACTION).unwrap(), "Update to 1.1", "a new download is needed");
    app.apply_msg(finished("1.1"));
    assert!(matches!(app.plugins()[0].download, Download::Verified { .. }));
    assert_eq!(app.button_label(id::ACTION).unwrap(), "Install 1.1");
}

#[test]
fn github_history_reads_each_release_manifest_for_its_highlights() {
    let gh = |tag: &str, base: &str| {
        format!(r#"{{"tag_name":"{tag}","body":"","assets":[{{"name":"opengrid-manifest.json","browser_download_url":"{base}/dl/{tag}/opengrid-manifest.json","size":1}}]}}"#)
    };
    let manifest = |v: &str, h: &str| format!(r#"{{"schema":2,"plugin":"Demo","version":"{v}","highlights":["{h}"],"archives":[]}}"#).into_bytes();
    let base = serve_with(|base| {
        vec![
            ("/repos/MistaMin/Demo/releases/latest".into(), gh("v1.2", base).into_bytes()),
            ("/repos/MistaMin/Demo/releases".into(), format!("[{},{}]", gh("v1.2", base), gh("v1.1", base)).into_bytes()),
            ("/dl/v1.2/opengrid-manifest.json".into(), manifest("1.2", "Only in the 1.2 manifest")),
            ("/dl/v1.1/opengrid-manifest.json".into(), manifest("1.1", "Only in the 1.1 manifest")),
        ]
    });
    let scratch = tempfile::tempdir().unwrap();
    let vst3 = scratch.path().join("VST3");
    let bundle = vst3.join("Demo.vst3").join("Contents");
    std::fs::create_dir_all(&bundle).unwrap();
    std::fs::write(
        bundle.join("Info.plist"),
        "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>CFBundleShortVersionString</key><string>1.0</string></dict></plist>",
    )
    .unwrap();
    let client = Client::new("ogpm-flows").with_api_base(base).with_cache(Cache::new(scratch.path().join("cache")));
    let (work, rx) = channel_work(Arc::new(client), Arc::new(Roots::new(vec![(Format::Vst3, vst3)])), scratch.path().join("downloads"), MAC);
    let plugins = parse_catalog(r#"{"plugins":[{"repo":"MistaMin/Demo","name":"Demo"}]}"#).unwrap().iter().map(Plugin::new).collect();
    let mut app = GuiApp::with_work(plugins, manager_for("x/y"), work, rx, true);
    app.check_all();
    pump_until(&mut app, "the check", |a| a.plugins()[0].release().is_some());
    let detail = app.text(id::DETAIL).unwrap();
    assert!(detail.contains("Changes since 1.0:"), "{detail}");
    assert!(detail.contains("- Only in the 1.2 manifest") && detail.contains("- Only in the 1.1 manifest"), "{detail}");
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

    press(&mut app, layout::ACTION);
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
    press(&mut app, layout::ACTION);
    assert!(matches!(app.plugins()[0].download, ogpm_app::model::Download::Idle));
}

#[test]
fn the_check_button_is_inert_in_demo_mode() {
    let mut app = GuiApp::demo(demo::plugins(), demo::manager(), true);
    press(&mut app, layout::CHECK);
    assert!(app.status().starts_with("Demo data"));
}

/// A schema 2 release whose one archive is `zip_bytes`, served from the local server.
fn bundle_release(base: &str, zip_name: &str, zip_bytes: &[u8]) -> ogpm_manifest::PluginRelease {
    archive_release(base, zip_name, zip_bytes, r#""os": "macos", "arch": ["universal"], "min_os": "11.0""#, "Library/Audio/Plug-Ins/VST3/Demo.vst3")
}

/// Release 1.1 with one schema 2 archive for `target` (its os, arch and min_os) that installs `install`.
fn archive_release(base: &str, zip_name: &str, zip_bytes: &[u8], target: &str, install: &str) -> ogpm_manifest::PluginRelease {
    let manifest_json = format!(
        r#"{{"schema": 2, "plugin": "Demo", "version": "1.1", "highlights": ["Bundles"],
          "archives": [{{{target}, "name": "{zip_name}",
            "size": {}, "sha256": "{}",
            "installs": [{{"format": "vst3", "path": "{install}"}}]}}]}}"#,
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

    press(&mut app, layout::ACTION);
    pump_to_verified(&mut app);
    assert_eq!(app.button_label(id::ACTION).unwrap(), "Install 1.1");

    press(&mut app, layout::ACTION);
    assert_eq!(app.button_label(id::ACTION).unwrap(), "Installing...");
    pump_until(&mut app, "the install", |a| !matches!(a.plugins()[0].install, ogpm_app::model::InstallState::Running));

    assert!(app.status().starts_with("Installed Demo 1.1"), "{}", app.status());
    assert_eq!(
        std::fs::read_to_string(install_root.join("Common Files/VST3/Demo.vst3/Contents/x86_64-win/Demo.vst3")).unwrap(),
        "binary 1.1"
    );
    assert!(install_root.join("Common Files/Demo/Licenses/LICENSE.txt").exists(), "resources come too");
}

// Runs the generated macOS shell script, which copies with ditto, so it runs on macOS only.
// The Windows host runs the PowerShell twin above, and every Unix host the Linux twin below.
#[cfg(target_os = "macos")]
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

    press(&mut app, layout::ACTION);
    pump_to_verified(&mut app);
    assert_eq!(app.button_label(id::ACTION).unwrap(), "Install 1.1");

    press(&mut app, layout::ACTION);
    assert_eq!(app.button_label(id::ACTION).unwrap(), "Installing...");
    pump_until(&mut app, "the install", |a| !matches!(a.plugins()[0].install, ogpm_app::model::InstallState::Running));

    assert!(app.status().starts_with("Installed Demo 1.1"), "{}", app.status());
    assert_eq!(std::fs::read_to_string(install_root.join("Library/Audio/Plug-Ins/VST3/Demo.vst3/Contents/MacOS/Demo")).unwrap(), "binary 1.1");
    assert!(install_root.join("Library/Application Support/Demo/Licenses/LICENSE.txt").exists(), "resources come too");
}

/// A .tar.gz shaped like the published Linux archives: one top folder, the bundle under usr/lib.
#[cfg(unix)]
fn demo_linux_tar(dir: &Path) -> Vec<u8> {
    let so = dir.join("src/Demo-1.1-linux-x86_64/usr/lib/vst3/Demo.vst3/Contents/x86_64-linux/Demo.so");
    std::fs::create_dir_all(so.parent().unwrap()).unwrap();
    std::fs::write(&so, "binary 1.1").unwrap();
    std::fs::create_dir_all(dir.join("src/Demo-1.1-linux-x86_64/usr/share/doc/demo")).unwrap();
    std::fs::write(dir.join("src/Demo-1.1-linux-x86_64/usr/share/doc/demo/LICENSE"), "MIT").unwrap();
    let tar = dir.join("demo.tar.gz");
    let ok = std::process::Command::new("tar").arg("-czf").arg(&tar).arg("-C").arg(dir.join("src")).arg("Demo-1.1-linux-x86_64").status().unwrap();
    assert!(ok.success());
    std::fs::read(tar).unwrap()
}

// The Linux path: tar unpacks, /bin/sh copies into the user's folders, so any Unix host runs it.
#[cfg(unix)]
#[test]
fn a_linux_archive_installs_into_the_users_folders_and_its_version_is_remembered() {
    const LINUX: Machine = Machine { platform: Platform::Linux, cpu: Arch::X64, os: [2, 39, 0] };
    let scratch = tempfile::tempdir().unwrap();
    let name = "Demo-1.1-linux-x86_64.tar.gz";
    let tar_bytes = demo_linux_tar(scratch.path());
    let base = serve(vec![(format!("/dl/{name}"), tar_bytes.clone())]);
    let home = scratch.path().join("home");
    let client = Client::new("ogpm-flows").with_api_base(base.clone()).with_cache(Cache::new(scratch.path()));
    // The re-check after the install scans the user's VST3 folder, where Linux bundles carry no version.
    let roots = Roots::new(vec![(Format::Vst3, home.join(".vst3"))]);
    let (mut work, rx) = channel_work(Arc::new(client), Arc::new(roots), scratch.path().join("cache").join("downloads"), LINUX);
    work.install_root = home.clone();
    work.elevate = false;
    let release = archive_release(&base, name, &tar_bytes, r#""os": "linux", "arch": ["x86_64"], "min_os": "2.35""#, "usr/lib/vst3/Demo.vst3");
    let mut app = GuiApp::with_work(vec![plugin_with(release, "1.0")], manager_for("x/y"), work, rx, false);

    press(&mut app, layout::ACTION);
    pump_to_verified(&mut app);
    assert_eq!(app.button_label(id::ACTION).unwrap(), "Install 1.1");
    press(&mut app, layout::ACTION);
    pump_until(&mut app, "the install", |a| !matches!(a.plugins()[0].install, ogpm_app::model::InstallState::Running));

    assert!(app.status().starts_with("Installed Demo 1.1"), "{}", app.status());
    assert_eq!(std::fs::read_to_string(home.join(".vst3/Demo.vst3/Contents/x86_64-linux/Demo.so")).unwrap(), "binary 1.1");
    assert!(!home.join("usr").exists(), "only the bundle, not the archive's documents");
    pump_until(&mut app, "the re-check to read the recorded version", |a| a.plugins()[0].installed_version() == Version::parse("1.1"));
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

    press(&mut app, layout::ACTION);
    pump_to_verified(&mut app);
    press(&mut app, layout::ACTION);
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
        app.event(Event::MouseWheel { x: layout::LIST.x + 60.0, y: 300.0, dy: 50.0 });
    }
    // The tree is clamped at the bottom, so the last plugin's row sits just above the list's edge.
    click(&mut app, layout::LIST.x + 60.0, layout::LIST.y + layout::LIST.h - 20.0);
    let detail = app.text(id::DETAIL).unwrap();
    assert!(detail.starts_with(&last), "expected {last}, got {detail}");
}

/// Two installed plugins on a Mac, whatever the host, in a dry run: a confirmed removal shows as
/// "(dry run) would remove" in the status line and deletes nothing.
fn removal_app() -> GuiApp {
    let release = local_release("http://unused", "a".repeat(64), 1);
    let first = plugin_with(release.clone(), "1.0");
    let mut second = plugin_with(release, "1.0");
    second.name = "Other".into();
    let (work, rx) = channel_work(Arc::new(Client::new("ogpm-flows")), Arc::new(Roots::new(vec![])), PathBuf::from("/nowhere"), MAC);
    GuiApp::with_work(vec![first, second], manager_for("x/y"), work, rx, true)
}

const REMOVE_BUTTONS: [goodlookindri::scene::Rect; 2] = [layout::REMOVE_ONE, layout::REMOVE_ALL];

/// The events carry no time, so only where the second click lands can tell it from a deliberate one:
/// repeated clicks on one spot must not confirm, however slowly they come.
#[test]
fn repeated_clicks_on_a_remove_button_never_confirm() {
    for button in REMOVE_BUTTONS {
        for pause in [0.0, 0.5, 5.0] {
            let mut app = removal_app();
            for _ in 0..4 {
                press(&mut app, button);
                app.event(Event::Tick { dt: pause });
            }
            assert!(!app.status().contains("would remove"), "{button:?}, {pause} s apart: {}", app.status());
        }
    }
}

#[test]
fn a_remove_button_acts_on_release_and_sliding_off_cancels() {
    for (button, id) in [(layout::REMOVE_ONE, id::REMOVE_ONE), (layout::REMOVE_ALL, id::REMOVE_ALL)] {
        let mut app = removal_app();
        let (idle, status) = (app.button_label(id), app.status().to_string());
        let (x, y) = layout::centre(button);
        app.event(Event::MouseDown { x, y });
        assert_eq!(app.button_label(id), idle, "nothing happens before the release");
        app.event(Event::MouseMove { x: 300.0, y: 710.0 });
        app.event(Event::MouseUp { x: 300.0, y: 710.0 });
        assert_eq!((app.button_label(id), app.status()), (idle.clone(), status.as_str()), "released off the button");
        press(&mut app, button);
        assert_ne!(app.button_label(id), idle, "a full click asks");
    }
}

#[test]
fn choosing_another_plugin_takes_the_question_and_its_warning_back() {
    for (button, id) in [(layout::REMOVE_ONE, id::REMOVE_ONE), (layout::REMOVE_ALL, id::REMOVE_ALL)] {
        let mut app = removal_app();
        let (idle, status) = (app.button_label(id), app.status().to_string());
        press(&mut app, button);
        assert_ne!(app.button_label(id), idle);
        click(&mut app, row(1).0, row(1).1);
        assert_eq!((app.button_label(id), app.status()), (idle, status.as_str()));
    }
}

#[test]
fn the_question_names_what_goes_and_its_own_button_confirms() {
    for (button, id, title, confirm, paths) in [
        (layout::REMOVE_ONE, id::REMOVE_ONE, "Remove Demo?", "Remove Demo", 1),
        (layout::REMOVE_ALL, id::REMOVE_ALL, "Remove all plugins?", "Remove 2 plugin(s)", 2),
    ] {
        let mut app = removal_app();
        assert_eq!(app.text(id::QUESTION), None);
        press(&mut app, layout::CONFIRM);
        assert_eq!(app.status(), "", "the confirm button is not there until something is asked");

        press(&mut app, button);
        let question = app.text(id::QUESTION).unwrap();
        assert!(question.starts_with(title) && question.contains(&format!("{paths} ")), "{question}");
        assert_eq!(app.button_label(id).unwrap(), "Confirm above");
        assert_eq!(app.button_label(id::CONFIRM).unwrap(), confirm);
        press(&mut app, layout::CONFIRM);
        assert!(app.status().starts_with(&format!("(dry run) would remove {paths} folder(s)")), "{}", app.status());
        assert_eq!(app.text(id::QUESTION), None);
    }
}

#[test]
fn a_press_that_starts_on_another_button_does_not_confirm() {
    let mut app = removal_app();
    press(&mut app, layout::REMOVE_ONE);
    for from in [layout::REMOVE_ONE, layout::CANCEL] {
        let ((x, y), (to_x, to_y)) = (layout::centre(from), layout::centre(layout::CONFIRM));
        app.event(Event::MouseDown { x, y });
        app.event(Event::MouseMove { x: to_x, y: to_y });
        app.event(Event::MouseUp { x: to_x, y: to_y });
        assert_eq!(app.status(), "");
        assert!(app.text(id::QUESTION).is_some(), "still asking");
    }
}

#[test]
fn cancel_and_every_other_action_take_the_question_back() {
    for (asking, id) in [(layout::REMOVE_ONE, id::REMOVE_ONE), (layout::REMOVE_ALL, id::REMOVE_ALL)] {
        for other in [layout::CANCEL, layout::CHECK, layout::UPDATE_ALL, layout::ACTION, layout::MANAGER] {
            let mut app = GuiApp::demo(demo::plugins(), demo::manager(), true);
            let idle = app.button_label(id);
            press(&mut app, asking);
            assert!(app.text(id::QUESTION).is_some());
            press(&mut app, other);
            assert_eq!((app.text(id::QUESTION), app.button_label(id)), (None, idle), "{other:?}");
        }
    }
    // The other remove button asks its own question instead.
    let mut app = removal_app();
    press(&mut app, layout::REMOVE_ALL);
    press(&mut app, layout::REMOVE_ONE);
    assert!(app.text(id::QUESTION).unwrap().starts_with("Remove Demo?"));
    assert_eq!(app.button_label(id::REMOVE_ALL).unwrap(), "Remove all");
}

/// A shaky or drifting second click must not reach the confirm button either.
#[test]
fn the_confirm_button_is_well_away_from_both_remove_buttons() {
    for button in REMOVE_BUTTONS {
        assert!(button.y - layout::CONFIRM.bottom() >= 40.0, "{button:?}");
        assert!(!layout::QUESTION.contains(goodlookindri::scene::Point::new(button.x, button.y)), "{button:?}");
    }
}

// Runs the generated shell script on temporary folders, so any Unix host runs it.
#[cfg(unix)]
#[test]
fn a_confirmed_removal_deletes_the_named_plugin_and_no_other() {
    const LINUX: Machine = Machine { platform: Platform::Linux, cpu: Arch::X64, os: [2, 39, 0] };
    let scratch = tempfile::tempdir().unwrap();
    let release = local_release("http://unused", "a".repeat(64), 1);
    let mut plugins = vec![plugin_with(release.clone(), "1.0"), plugin_with(release, "1.0")];
    let folders = [scratch.path().join("Demo.vst3"), scratch.path().join("Other.vst3")];
    for (plugin, folder) in plugins.iter_mut().zip(&folders) {
        std::fs::create_dir(folder).unwrap();
        plugin.installed.as_mut().unwrap().bundles[0].path = folder.clone();
    }
    let client = Client::new("ogpm-flows").with_api_base("http://127.0.0.1:9");
    let (mut work, rx) = channel_work(Arc::new(client), Arc::new(Roots::new(vec![])), scratch.path().join("downloads"), LINUX);
    work.install_root = scratch.path().to_path_buf();
    work.elevate = false;
    let mut app = GuiApp::with_work(plugins, manager_for("x/y"), work, rx, false);

    press(&mut app, layout::REMOVE_ONE);
    press(&mut app, layout::REMOVE_ONE);
    assert_eq!(app.button_label(id::REMOVE_ONE).unwrap(), "Confirm above");
    assert!(folders[0].exists(), "only asked");
    press(&mut app, layout::CONFIRM);
    assert_eq!(app.button_label(id::REMOVE_ONE).unwrap(), "Removing...");
    pump_until(&mut app, "the removal", |a| a.button_label(id::REMOVE_ONE).unwrap() != "Removing...");
    assert!(!folders[0].exists() && folders[1].exists(), "{}", app.status());
}

/// The text drawn inside the release-notes area, joined with spaces, after painting the window.
fn notes_drawn(app: &mut GuiApp) -> String {
    use goodlookindri::scene::{Cmd, Scene};
    use ogpm_app::app::{HEIGHT, WIDTH};
    let mut scene = Scene::new();
    app.paint(&mut scene, WIDTH as f32, HEIGHT as f32);
    let texts: Vec<String> = scene
        .cmds
        .iter()
        .filter_map(|c| match c {
            Cmd::Text { at, text, .. }
                if at.x >= layout::DETAIL.x && at.y >= layout::DETAIL.y + 240.0 && at.y < layout::DETAIL.y + 364.0 =>
            {
                Some(text.clone())
            }
            _ => None,
        })
        .collect();
    texts.join(" ")
}

/// The release notes of the selected plugin: the notes run past the area, the wheel scrolls them to
/// the end, and selecting another plugin starts its notes from the top again.
#[test]
fn the_release_notes_scroll_to_the_end_and_start_again_on_a_new_plugin() {
    let mut app = GuiApp::demo(demo::plugins(), demo::manager(), true);
    let notes = |detail: &str| -> Vec<String> {
        detail.lines().skip(5).filter_map(|l| l.strip_prefix("- ").map(str::to_string)).collect()
    };
    let first_detail = app.text(id::DETAIL).unwrap();
    let first_notes = notes(&first_detail);
    assert!(first_notes.len() >= 3, "the test needs notes that overflow: {first_notes:?}");
    let (first, last) = (first_notes[0].clone(), first_notes.last().unwrap().clone());

    assert!(notes_drawn(&mut app).contains(&first), "the first note is drawn at the top");
    for _ in 0..30 {
        app.event(Event::MouseWheel { x: layout::DETAIL.x + 100.0, y: layout::DETAIL.y + 294.0, dy: 1.0 });
    }
    let scrolled = notes_drawn(&mut app);
    assert!(scrolled.contains(&last), "the last note is drawn at the end: {scrolled}");
    assert!(!scrolled.contains(&first), "the first note has scrolled out: {scrolled}");

    click(&mut app, row(1).0, row(1).1);
    let other_detail = app.text(id::DETAIL).unwrap();
    let other_first = notes(&other_detail).first().cloned().expect("the second plugin has notes");
    let drawn = notes_drawn(&mut app);
    assert!(drawn.contains(&other_first), "the second plugin's notes start at the top: {drawn}");
}

/// The notes text drawn in the notes column, with its y position, painting the window once.
fn notes_lines(app: &mut GuiApp) -> Vec<(f32, String)> {
    use goodlookindri::scene::{Cmd, Scene};
    use ogpm_app::app::{HEIGHT, WIDTH};
    let mut scene = Scene::new();
    app.paint(&mut scene, WIDTH as f32, HEIGHT as f32);
    scene
        .cmds
        .iter()
        .filter_map(|c| match c {
            Cmd::Text { at, text, .. } if at.x >= layout::DETAIL.x && at.y >= layout::DETAIL.y + 200.0 && at.y < layout::DETAIL.y + 400.0 => {
                Some((at.y, text.clone()))
            }
            _ => None,
        })
        .collect()
}

/// A note that wraps: every wrapped line that reaches into the notes area must be drawn at every scroll
/// position, including the one where the note's first line is fully above the area and its second line
/// is still inside it. The demo's own notes never wrap and overflow together, so the first plugin gets a
/// release whose first note runs to two lines, followed by many short notes so that the list can scroll
/// one notch (24 pt) at a time. Notes are 16 pt in a 464 pt column, and the area is 396..520.
#[test]
fn a_wrapped_note_keeps_its_visible_lines_while_scrolling() {
    use goodlookindri_shell::text;
    let long = "The release notes wrap over two lines in the notes column, so scrolling takes the first line out of the area while the second one stays in it";
    let lines = text::wrap(long, 16.0, 464.0);
    assert!(lines.len() >= 2, "the note must wrap: {lines:?}");
    let lh = text::line_height(16.0);
    let (top, bottom) = (layout::DETAIL.y + 240.0, layout::DETAIL.y + 364.0);

    let mut highlights = vec![long.to_string()];
    highlights.extend((1..=12).map(|n| format!("Short note {n}")));
    let mut plugins = demo::plugins();
    if let Latest::Ready(release) = &mut plugins[0].latest {
        release.highlights = highlights;
        let release = (**release).clone();
        plugins[0].history = vec![release];
    }
    let mut app = GuiApp::demo(plugins, demo::manager(), true);
    let start = notes_lines(&mut app);
    let y0 = start.iter().find(|(_, t)| *t == lines[0]).map(|(y, _)| *y).expect("the first line is drawn at the top");

    let mut window_hits = 0;
    for k in 0..8 {
        let drawn = notes_lines(&mut app);
        let scrolled = y0 - 24.0 * k as f32;
        for (j, line) in lines.iter().enumerate() {
            let y = scrolled + j as f32 * lh;
            let visible = y + lh > top && y <= bottom;
            if j == 1 && y - lh <= top && y + lh > top {
                window_hits += 1;
            }
            if visible {
                assert!(
                    drawn.iter().any(|(dy, t)| t == line && (dy - y).abs() < 0.5),
                    "wrapped line {j} is inside the area at scroll {} but not drawn: {drawn:?}",
                    24 * k
                );
            }
        }
        app.event(Event::MouseWheel { x: layout::DETAIL.x + 100.0, y: layout::DETAIL.y + 294.0, dy: 1.0 });
    }
    assert!(window_hits >= 1, "no scroll position put the first line fully above the area with the second still in it");
}

/// The question covers the release notes: the wheel over it must not scroll them out of sight.
#[test]
fn the_wheel_does_not_scroll_the_notes_behind_the_question() {
    let mut app = GuiApp::demo(demo::plugins(), demo::manager(), true);
    let before = notes_drawn(&mut app);
    let (x, y) = layout::centre(layout::NOTES);
    press(&mut app, layout::REMOVE_ONE);
    notes_drawn(&mut app);
    app.event(Event::MouseWheel { x, y, dy: 2.0 });
    press(&mut app, layout::CANCEL);
    assert_eq!(notes_drawn(&mut app), before);
    app.event(Event::MouseWheel { x, y, dy: 2.0 });
    assert_ne!(notes_drawn(&mut app), before, "without the question they scroll");
}
