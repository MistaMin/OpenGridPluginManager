//! Background work: scanning and checking plugins, and downloading verified installers. Each job
//! runs on its own thread and reports back through a channel that the window drains on its tick,
//! so the window never waits on the network.

use crate::install;
use crate::model::Machine;
use ogpm_manifest::{InstallEntry, Platform};
use ogpm_manifest::{resolve, Asset, PluginRelease, Version};
use ogpm_scan::{installation, Installation, Roots};
use ogpm_updater::index::Index;
use ogpm_updater::Client;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, OnceLock};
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
    /// Plugins the site lists, read from its index.
    Discovered(Vec<ogpm_updater::index::Listed>),
    Progress { target: Target, done: u64, total: u64 },
    /// `asset` of release `version` finished downloading.
    Downloaded { target: Target, asset: String, version: Version, result: Result<PathBuf, String> },
    Installed { idx: usize, result: Result<(), String> },
    Removed { result: Result<(), String> },
}

/// A `Work` and the receiving end of its channel. The window keeps the receiver.
pub fn channel_work(client: Arc<Client>, roots: Arc<Roots>, downloads: PathBuf, machine: Machine) -> (Work, std::sync::mpsc::Receiver<Msg>) {
    let (tx, rx) = std::sync::mpsc::channel();
    let install_root = install::system_root(machine.platform);
    (Work { client, roots, downloads, machine, tx, install_root, elevate: true, index: None, round: Default::default() }, rx)
}

/// Installs the verified archive at `archive` into `work.install_root`. The archive's own folder
/// holds the staged copy and the script, so a later install starts clean.
pub fn install_archive(work: &Work, idx: usize, archive: PathBuf, installs: Vec<InstallEntry>, version: Version) {
    let work = work.clone();
    thread::spawn(move || {
        let result = run_install(&work, &archive, &installs).map(|dests| {
            // Linux bundles carry no version, so the check reads it from this record. A record that
            // cannot be written only leaves the version unknown.
            let _ = ogpm_scan::record::remember(&record_path(&work), &dests, &version);
        });
        let _ = work.tx.send(Msg::Installed { idx, result });
    });
}

/// Runs a downloaded pkg with the administrator prompt. The pkg removes the older versions of
/// its plugins before it installs the new ones.
pub fn install_pkg(work: &Work, idx: usize, pkg: PathBuf) {
    let work = work.clone();
    thread::spawn(move || {
        let result = (|| {
            let folder = pkg.parent().ok_or("the pkg has no folder")?;
            let script = folder.join("install-pkg.sh");
            std::fs::write(&script, install::mac_pkg_script(&pkg, &work.install_root)).map_err(|e| format!("cannot write the install script: {e}"))?;
            install::run(work.machine.platform, &script, work.elevate)
        })();
        let _ = work.tx.send(Msg::Installed { idx, result });
    });
}

/// Where the versions this manager installed are noted: beside the downloads folder.
fn record_path(work: &Work) -> PathBuf {
    ogpm_scan::record::path(work.downloads.parent().unwrap_or(&work.downloads))
}

/// Installs the archive and returns where each bundle went.
fn run_install(work: &Work, archive: &Path, installs: &[InstallEntry]) -> Result<Vec<PathBuf>, String> {
    let folder = archive.parent().ok_or("the archive has no folder")?;
    // A new folder for every install. An earlier install on the real system root leaves a root-owned
    // staging folder behind, which this process may not clear, so reusing one name fails with
    // "Permission denied". Old ones are cleared when possible and left alone when not.
    if let Ok(entries) = std::fs::read_dir(folder) {
        for e in entries.flatten() {
            if e.file_name().to_string_lossy().starts_with("staged") {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let staging = folder.join(format!("staged-{stamp}"));
    install::extract(archive, &staging)?;
    let staging = install::archive_root(&staging, installs);
    let tops = install::top_level(&staging)?;
    let copies = install::plan(&staging, installs, &work.install_root)?;
    let (script, name) = match work.machine.platform {
        Platform::Windows => (install::windows_script(&staging, &copies, &tops, &work.install_root), "install.ps1"),
        Platform::Linux => (install::linux_script(&copies), "install.sh"),
        _ => {
            let restart = work.install_root == Path::new("/");
            (install::mac_script(&staging, &copies, &tops, &work.install_root, restart), "install.sh")
        }
    };
    let script_path = folder.join(name);
    std::fs::write(&script_path, script).map_err(|e| format!("cannot write the install script: {e}"))?;
    // Linux installs go into the user's own folders, so they need no password.
    let elevate = work.elevate && work.machine.platform != Platform::Linux;
    install::run(work.machine.platform, &script_path, elevate)?;
    Ok(copies.into_iter().map(|c| c.dest).collect())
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
    /// Base address of a static release index. When set, releases come from there, not GitHub.
    pub index: Option<String>,
    /// The index for the current check round, read by the first check that needs it and shared
    /// by the rest. The window starts a new one for each round.
    pub round: Arc<OnceLock<Result<Index, String>>>,
}

/// The site's index for this check round.
fn site_index<'a>(work: &'a Work, base: &str) -> Result<&'a Index, String> {
    work.round.get_or_init(|| Index::fetch(&work.client, base).map_err(|e| e.to_string())).as_ref().map_err(Clone::clone)
}

/// The latest release of `repo`, with its manifest and checksums, and the recent releases for the
/// changes list. A history failure keeps the latest release and drops the list.
fn fetch(work: &Work, repo: &str) -> Result<(PluginRelease, Vec<PluginRelease>), String> {
    let client: &Client = &work.client;
    if let Some(base) = work.index.as_deref() {
        return fetch_index(work, base, repo);
    }
    let mut raw = client.latest(repo).map_err(|e| e.to_string())?;
    let manifest = client.manifest(&raw).map_err(|e| e.to_string())?;
    client.fill_digests(&mut raw).map_err(|e| e.to_string())?;
    let latest = resolve(repo, &raw, manifest.as_ref()).map_err(|e| e.to_string())?;
    let history = match client.releases(repo, 10) {
        // Each release with its own manifest, so manifest-only highlights reach the changes list.
        Ok(list) => list.iter().filter_map(|r| resolve(repo, r, client.manifest(r).ok().flatten().as_ref()).ok()).collect(),
        Err(_) => Vec::new(),
    };
    Ok((latest, history))
}

/// Scans the installed copies of `name` and checks `repo` for its latest release.
/// The same answer from a static index: the first manifest is the latest release.
fn fetch_index(work: &Work, base: &str, repo: &str) -> Result<(PluginRelease, Vec<PluginRelease>), String> {
    let list = ogpm_updater::index::releases(&work.client, site_index(work, base)?, repo).map_err(|e| e.to_string())?;
    let mut all = list.into_iter();
    let (raw, manifest) = all.next().ok_or("the index lists no releases for this plugin")?;
    let latest = resolve(repo, &raw, Some(&manifest)).map_err(|e| e.to_string())?;
    let mut history = vec![latest.clone()];
    history.extend(all.filter_map(|(r, m)| resolve(repo, &r, Some(&m)).ok()));
    Ok((latest, history))
}

pub fn check_plugin(work: &Work, idx: usize, name: &str, repo: &str, bundle: &str) {
    let work = work.clone();
    let repo = repo.to_string();
    let name = name.to_string();
    let bundle = bundle.to_string();
    thread::spawn(move || {
        let mut installed = installation(&work.roots, &name, &bundle);
        ogpm_scan::record::recall(&record_path(&work), &mut installed);
        let latest = fetch(&work, &repo);
        let _ = work.tx.send(Msg::Checked { idx, installed, latest });
    });
}

/// Reads the site's index for plugins the built-in list does not have.
pub fn discover(work: &Work) {
    let Some(base) = work.index.clone() else { return };
    let work = work.clone();
    thread::spawn(move || {
        if let Ok(index) = site_index(&work, &base) {
            let _ = work.tx.send(Msg::Discovered(ogpm_updater::index::discover(&work.client, index)));
        }
    });
}

pub fn check_manager(work: &Work, repo: &str) {
    let work = work.clone();
    let repo = repo.to_string();
    thread::spawn(move || {
        let result = fetch(&work, &repo).map(|(latest, _)| latest);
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
        let _ = work.tx.send(Msg::Downloaded { target, asset: asset.name.clone(), version: version.clone(), result: Err("no checksum to verify against".into()) });
        return;
    };
    let work = work.clone();
    let url = asset.url.clone();
    let name = asset.name.clone();
    let total = asset.size;
    let dest = download_path(&work.downloads, repo, &format!("v{version}"), &name);
    let version = version.clone();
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
        let _ = work.tx.send(Msg::Downloaded { target, asset: name, version, result });
    });
}

/// Removes the given bundle folders from the install root, with the administrator prompt.
pub fn remove_bundles(work: &Work, paths: Vec<PathBuf>) {
    let work = work.clone();
    thread::spawn(move || {
        let system = work.install_root == Path::new("/");
        let script = install::removal_script(work.machine.platform, &paths, system);
        let name = if work.machine.platform == Platform::Windows { "remove.ps1" } else { "remove.sh" };
        let folder = work.downloads.join("removal");
        let result = std::fs::create_dir_all(&folder)
            .and_then(|_| std::fs::write(folder.join(name), script))
            .map_err(|e| format!("cannot write the removal script: {e}"))
            .and_then(|_| {
                // On Linux only bundles outside the user's home (system folders) need the password.
                let elevate = work.elevate && (work.machine.platform != Platform::Linux || paths.iter().any(|p| !p.starts_with(&work.install_root)));
                install::run(work.machine.platform, &folder.join(name), elevate)
            });
        let _ = work.tx.send(Msg::Removed { result });
    });
}
