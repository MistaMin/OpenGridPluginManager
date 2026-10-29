//! Offline data for `--demo` and `--render`: real release JSON captured for the catalogue, and
//! made-up installed copies, so the window can be shown without a network or installed plugins.

use crate::model::{parse_catalog, Latest, Manager, Plugin};
use ogpm_manifest::{resolve, PluginRelease, Version};
use ogpm_scan::{Bundle, Format, Installation, VersionSource};
use ogpm_updater::json;
use std::path::PathBuf;

const CATALOG: &str = include_str!("../../catalog.json");
const HYBRID_LATEST: &str = include_str!("../../crates/updater/tests/fixtures/HybridEQ-latest.json");
const HYBRID_RELEASES: &str = include_str!("../../crates/updater/tests/fixtures/HybridEQ-releases.json");
const OPEN_RELEASES: &str = include_str!("../../crates/updater/tests/fixtures/OpenPreamp-releases.json");
const BLUE_LATEST: &str = include_str!("../../crates/updater/tests/fixtures/BlueChannel-latest.json");
const TUBE_LATEST: &str = include_str!("../../crates/updater/tests/fixtures/TubeChannel-latest.json");

fn installed(name: &str, version: &str) -> Installation {
    Installation {
        name: name.into(),
        bundles: vec![Bundle {
            format: Format::Vst3,
            path: PathBuf::from(format!("/Library/Audio/Plug-Ins/VST3/{name}.vst3")),
            version: Some(Version::parse(version).unwrap()),
            source: Some(VersionSource::InfoPlist),
        }],
    }
}

fn resolved(repo: &str, raw: &str) -> Vec<PluginRelease> {
    let list = json::releases(raw).unwrap_or_else(|_| vec![json::release(raw).expect("fixture")]);
    list.iter().filter_map(|r| resolve(repo, r, None).ok()).collect()
}

/// Four catalogue plugins in demo state: one update waiting, one not installed, two current.
pub fn plugins() -> Vec<Plugin> {
    let catalog = parse_catalog(CATALOG).expect("catalog.json");
    let mut out = Vec::new();
    for entry in &catalog {
        let mut p = Plugin::new(entry);
        let (latest, history) = match entry.name.as_str() {
            "HybridEQ" => (resolve(&entry.repo, &json::release(HYBRID_LATEST).unwrap(), None).unwrap(), resolved(&entry.repo, HYBRID_RELEASES)),
            "OpenPreamp" => {
                let list = resolved(&entry.repo, OPEN_RELEASES);
                (list[0].clone(), list)
            }
            "Blue Channel" => {
                let r = resolve(&entry.repo, &json::release(BLUE_LATEST).unwrap(), None).unwrap();
                (r.clone(), vec![r])
            }
            "Tube Channel" => {
                let r = resolve(&entry.repo, &json::release(TUBE_LATEST).unwrap(), None).unwrap();
                (r.clone(), vec![r])
            }
            _ => {
                // No captured release for this plugin: the demo says so instead of inventing one.
                p.latest = Latest::Failed("no captured release in demo mode".into());
                out.push(p);
                continue;
            }
        };
        p.installed = Some(match entry.name.as_str() {
            "HybridEQ" => installed("HybridEQ", "1.6.10"),
            "OpenPreamp" => Installation { name: "OpenPreamp".into(), bundles: vec![] },
            "Blue Channel" => installed("Blue Channel", "1.0.0"),
            _ => installed("Tube Channel", "1.2.3"),
        });
        p.latest = Latest::Ready(Box::new(latest));
        p.history = history;
        out.push(p);
    }
    out
}

/// The manager's own update check has no published repository in demo mode.
pub fn manager() -> Manager {
    let mut m = Manager::new(Version::parse(env!("CARGO_PKG_VERSION")).unwrap(), "MistaMin/OpenGridPluginManager");
    m.latest = Latest::Failed("GitHub answered 404: Not Found".into());
    m
}
