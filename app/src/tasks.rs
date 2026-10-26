//! Background work: scanning and checking plugins, and downloading verified installers. Each job
//! runs on its own thread and reports back through a channel that the window drains on its tick,
//! so the window never waits on the network.

use crate::install;
use crate::model::Machine;
use ogpm_manifest::{InstallEntry, Platform};
use ogpm_manifest::{resolve, Asset, PluginRelease, Version};
use ogpm_scan::{installation, Installation, Roots};
use ogpm_updater::Client;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Plugin(usize),
    Manager,
}

#[derive(Debug)]
pub enum Msg {
    Checked { idx: usize, installed: Installation, latest: Result<(PluginRelease, Vec<PluginRelease>), String> },
    ManagerChecked(Result<PluginRelease, String>),
    Progress { target: Target, done: u64, total: u64 },
    Downloaded { target: Target, asset: String, result: Result<PathBuf, String> },
    Installed { idx: usize, result: Result<(), String> },
}

/// A `Work` and the receiving end of its channel. The window keeps the receiver.
pub fn channel_work(client: Arc<Client>, roots: Arc<Roots>, downloads: PathBuf, machine: Machine) -> (Work, std::sync::mpsc::Receiver<Msg>) {
    let (tx, rx) = std::sync::mpsc::channel();
    let install_root = install::system_root(machine.platform);
    (Work { client, roots, downloads, machine, tx, install_root, elevate: true }, rx)
}

/// Installs the verified archive at `archive` into `work.install_root`. The archive's own folder
/// holds the staged copy and the script, so a later install starts clean.
pub fn install_archive(work: &Work, idx: usize, archive: PathBuf, installs: Vec<InstallEntry>) {
    let work = work.clone();
    thread::spawn(move || {
        let result = run_install(&work, &archive, &installs);
        let _ = work.tx.send(Msg::Installed { idx, result });
    });
}

fn run_install(work: &Work, archive: &Path, installs: &[InstallEntry]) -> Result<(), String> {
    let folder = archive.parent().ok_or("the archive has no folder")?;
    let staging = folder.join("staged");
    install::extract(archive, &staging)?;
    let tops = install::top_level(&staging)?;
    let copies = install::plan(&staging, installs, &work.install_root)?;
    let (script, name) = match work.machine.platform {
        Platform::Windows => (install::windows_script(&staging, &copies, &tops, &work.install_root), "install.ps1"),
        _ => {
            let restart = work.install_root == Path::new("/");
            (install::mac_script(&staging, &copies, &tops, &work.install_root, restart), "install.sh")
        }
    };
    let script_path = folder.join(name);
    std::fs::write(&script_path, script).map_err(|e| format!("cannot write the install script: {e}"))?;
    install::run(work.machine.platform, &script_path, work.elevate)
}

/// Everything a background job needs. Cheap to clone; the client and roots are shared.
#[derive(Clone)]
pub struct Work {
    pub client: Arc<Client>,
    pub roots: Arc<Roots>,
    pub downloads: PathBuf,
    pub machine: Machine,
    pub tx: Sender<Msg>,
    /// Where archives are installed: the system folder, unless a test points it elsewhere.
    pub install_root: PathBuf,
    /// Whether install scripts run with administrator rights (the system prompt). Off in tests.
    pub elevate: bool,
}

/// The latest release of `repo`, with its manifest and checksums, and the recent releases for the
/// changes list. A history failure keeps the latest release and drops the list.
fn fetch(client: &Client, repo: &str) -> Result<(PluginRelease, Vec<PluginRelease>), String> {
    let mut raw = client.latest(repo).map_err(|e| e.to_string())?;
    let manifest = client.manifest(&raw).map_err(|e| e.to_string())?;
    client.fill_digests(&mut raw).map_err(|e| e.to_string())?;
    let latest = resolve(repo, &raw, manifest.as_ref()).map_err(|e| e.to_string())?;
    let history = match client.releases(repo, 10) {
        Ok(list) => list.iter().filter_map(|r| resolve(repo, r, None).ok()).collect(),
        Err(_) => Vec::new(),
    };
    Ok((latest, history))
}

/// Scans the installed copies of `name` and checks `repo` for its latest release.
pub fn check_plugin(work: &Work, idx: usize, name: &str, repo: &str, bundle: &str) {
    let work = work.clone();
    let repo = repo.to_string();
    let name = name.to_string();
    let bundle = bundle.to_string();
    thread::spawn(move || {
        let installed = installation(&work.roots, &name, &bundle);
        let latest = fetch(&work.client, &repo);
        let _ = work.tx.send(Msg::Checked { idx, installed, latest });
    });
}

pub fn check_manager(work: &Work, repo: &str) {
    let work = work.clone();
    let repo = repo.to_string();
    thread::spawn(move || {
        let result = fetch(&work.client, &repo).map(|(latest, _)| latest);
        let _ = work.tx.send(Msg::ManagerChecked(result));
    });
}

/// Where a verified download lives: `<downloads>/<owner>/<repo>/<tag>/<file>`.
pub fn download_path(downloads: &Path, repo: &str, tag: &str, file: &str) -> PathBuf {
    let mut p = downloads.to_path_buf();
    for part in repo.split('/').chain(std::iter::once(tag)) {
        p.push(part.replace(['/', '\\'], "_"));
    }
    p.push(file.replace(['/', '\\'], "_"));
    p
}

/// Downloads `asset` and checks it against its digest. The caller has already confirmed the asset
/// has a checksum; this refuses without one anyway.
pub fn download(work: &Work, target: Target, repo: &str, version: &Version, asset: &Asset) {
    let Some(sha) = asset.sha256.clone() else {
        let _ = work.tx.send(Msg::Downloaded { target, asset: asset.name.clone(), result: Err("no checksum to verify against".into()) });
        return;
    };
    let work = work.clone();
    let url = asset.url.clone();
    let name = asset.name.clone();
    let total = asset.size;
    let dest = download_path(&work.downloads, repo, &format!("v{version}"), &name);
    thread::spawn(move || {
        let tx = work.tx.clone();
        let mut report = |done: u64| {
            let _ = tx.send(Msg::Progress { target, done, total });
        };
        let result = work
            .client
            .download_with_progress(&url, &dest, &sha, &mut report)
            .map(|_| dest.clone())
            .map_err(|e| e.to_string());
        let _ = work.tx.send(Msg::Downloaded { target, asset: name, result });
    });
}
