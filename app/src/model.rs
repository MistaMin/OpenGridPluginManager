//! What the app knows about each plugin, and what the window should offer for it. Pure logic:
//! no threads, no windows, no network. The window reads these functions, and the background
//! tasks write into the state through the messages in `tasks`.

use ogpm_manifest::{changes_since, Arch, Asset, Kind, Platform, PluginRelease, Status, Version};
use ogpm_scan::Installation;
use serde::Deserialize;
use std::path::PathBuf;

/// Highlight lines shown in the detail panel, across all releases.
pub const MAX_BULLETS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Machine {
    pub platform: Platform,
    pub cpu: Arch,
    /// The system version as [major, minor, patch]: macOS 10.6.8 is [10, 6, 8], Windows 7 SP1 is
    /// [6, 1, 7601], Windows 11 is [10, 0, 22000] or later.
    pub os: [u64; 3],
}

/// The macOS version from SystemVersion.plist, or None when it cannot be read.
fn macos_version() -> Option<Version> {
    let value = plist::Value::from_file("/System/Library/CoreServices/SystemVersion.plist").ok()?;
    let product = value.as_dictionary()?.get("ProductVersion")?.as_string()?.to_string();
    Version::parse(&product)
}

/// The Windows version from RtlGetVersion, which, unlike GetVersionEx, is not capped at 8 for
/// programs without a compatibility manifest.
#[cfg(windows)]
fn windows_version() -> Option<[u64; 3]> {
    #[repr(C)]
    struct OsVersionInfoW {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service_pack: [u16; 128],
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(info: *mut OsVersionInfoW) -> i32;
    }
    let mut info = OsVersionInfoW { size: std::mem::size_of::<OsVersionInfoW>() as u32, major: 0, minor: 0, build: 0, platform: 0, service_pack: [0; 128] };
    // SAFETY: `info` is a correctly sized OSVERSIONINFOW with its size field set, as the call requires.
    let status = unsafe { RtlGetVersion(&mut info) };
    (status == 0).then(|| [info.major as u64, info.minor as u64, info.build as u64])
}

#[cfg(not(windows))]
fn windows_version() -> Option<[u64; 3]> {
    None
}

/// The C library version on GNU/Linux, which Linux archives give as their minimum system.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn glibc_version() -> Option<[u64; 3]> {
    extern "C" {
        fn gnu_get_libc_version() -> *const std::ffi::c_char;
    }
    // SAFETY: glibc returns a static NUL-terminated string such as "2.35".
    let text = unsafe { std::ffi::CStr::from_ptr(gnu_get_libc_version()) }.to_str().ok()?;
    Version::parse(text).map(|v| v.triple())
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn glibc_version() -> Option<[u64; 3]> {
    None
}

impl Machine {
    pub fn current() -> Machine {
        let platform = if cfg!(target_os = "macos") {
            Platform::MacOs
        } else if cfg!(windows) {
            Platform::Windows
        } else {
            Platform::Linux
        };
        let cpu = if cfg!(target_arch = "aarch64") { Arch::Arm64 } else { Arch::X64 };
        let os = match platform {
            Platform::MacOs => macos_version().map(|v| v.triple()).unwrap_or([10, 6, 8]),
            Platform::Windows => windows_version().unwrap_or([10, 0, 0]),
            // Linux archives name the glibc they need as their minimum system.
            _ => glibc_version().unwrap_or([0, 0, 0]),
        };
        Machine { platform, cpu, os }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct CatalogEntry {
    pub repo: String,
    pub name: String,
    #[serde(default)]
    pub bundle: Option<String>,
}

#[derive(Deserialize)]
struct Catalog {
    plugins: Vec<CatalogEntry>,
}

pub fn parse_catalog(json: &str) -> Result<Vec<CatalogEntry>, String> {
    serde_json::from_str::<Catalog>(json).map(|c| c.plugins).map_err(|e| format!("catalog.json: {e}"))
}

#[derive(Clone, Debug)]
pub enum Latest {
    Unchecked,
    Checking,
    Ready(Box<PluginRelease>),
    Failed(String),
}

impl Latest {
    pub fn release(&self) -> Option<&PluginRelease> {
        match self {
            Latest::Ready(r) => Some(r),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Download {
    Idle,
    Running { asset: String, done: u64, total: u64 },
    /// Downloaded and matched to its digest, kept at `path` until the user acts on it. `asset` and
    /// `version` name the file and release it came from.
    Verified { asset: String, version: Version, path: PathBuf },
    Failed { asset: String, reason: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonAction {
    None,
    Download,
    /// Opens a verified installer, or shows a verified file in its folder.
    Open,
    /// Installs a verified bundle archive into the system folders.
    Install,
}

/// Progress of installing a verified archive into the system folders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallState {
    Idle,
    Running,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ButtonPlan {
    pub label: String,
    pub action: ButtonAction,
}

fn none(label: impl Into<String>) -> ButtonPlan {
    ButtonPlan { label: label.into(), action: ButtonAction::None }
}

/// The button for an installer: download it if it can be verified, or say why not.
fn download_plan(installer: Option<&Asset>, verb: String) -> ButtonPlan {
    match installer {
        None => none("No installer for this system"),
        Some(a) if a.sha256.is_none() => none("No checksum, cannot verify"),
        Some(_) => ButtonPlan { label: verb, action: ButtonAction::Download },
    }
}

/// The label for a verified file: installers open, anything else is shown in its folder.
fn opened_label(kind: Option<Kind>) -> &'static str {
    match kind {
        Some(Kind::Pkg) | Some(Kind::Dmg) | Some(Kind::Msi) | Some(Kind::SetupExe) => "Open installer",
        _ => "Show download",
    }
}

/// "Needs macOS 10.6 or later": the oldest system that would get an installer from this release.
fn needs_newer_system(release: &PluginRelease, m: Machine) -> Option<ButtonPlan> {
    let min = release.assets.iter().filter_map(|a| a.min_os.clone()).filter(|v| release.installer(m.platform, m.cpu, v.triple()).is_some()).min()?;
    let system = match m.platform {
        Platform::Windows => "Windows",
        Platform::Linux => "glibc",
        _ => "macOS",
    };
    Some(none(format!("Needs {system} {min} or later")))
}

/// Whether `download` is a verified copy of `installer` from `release`. A copy of another file or
/// release, left from before a re-check, is not.
pub fn is_current(download: &Download, release: Option<&PluginRelease>, installer: Option<&Asset>) -> bool {
    match (download, release, installer) {
        (Download::Verified { asset, version, .. }, Some(r), Some(a)) => *asset == a.name && *version == r.version,
        _ => false,
    }
}

fn percent(done: u64, total: u64) -> u64 {
    (done.min(total) * 100).checked_div(total).unwrap_or(0)
}

/// The date part of an ISO 8601 timestamp such as `2026-10-17T16:29:01Z`.
fn day(timestamp: &str) -> &str {
    timestamp.get(..10).unwrap_or(timestamp)
}

#[derive(Clone, Debug)]
pub struct Plugin {
    pub name: String,
    pub repo: String,
    pub bundle: String,
    /// None until the installed copies have been scanned.
    pub installed: Option<Installation>,
    pub latest: Latest,
    /// Recent releases, newest first, for "changes since installed".
    pub history: Vec<PluginRelease>,
    pub download: Download,
    pub install: InstallState,
}

impl Plugin {
    pub fn new(entry: &CatalogEntry) -> Plugin {
        Plugin {
            name: entry.name.clone(),
            repo: entry.repo.clone(),
            bundle: entry.bundle.clone().unwrap_or_else(|| entry.name.clone()),
            installed: None,
            latest: Latest::Unchecked,
            history: Vec::new(),
            download: Download::Idle,
            install: InstallState::Idle,
        }
    }

    /// The bundle archive for this machine: an installer that lists where its files go.
    pub fn archive(&self, m: Machine) -> Option<&Asset> {
        // The app unpacks zips and .tar.gz files with an install list, and runs a macOS pkg even
        // without one. A setup program or disk image is opened instead, even when its manifest
        // lists where it installs.
        self.installer(m).filter(|a| match a.kind {
            Kind::Zip | Kind::TarGz => !a.installs.is_empty(),
            Kind::Pkg => m.platform == Platform::MacOs,
            _ => false,
        })
    }

    pub fn release(&self) -> Option<&PluginRelease> {
        self.latest.release()
    }

    pub fn installed_version(&self) -> Option<Version> {
        self.installed.as_ref().and_then(|i| i.version())
    }

    /// `None` until the installed copy has been scanned and, when it is installed, the latest
    /// release is known.
    pub fn status(&self) -> Option<Status> {
        let installed = self.installed.as_ref()?;
        if !installed.is_installed() {
            return Some(Status::NotInstalled);
        }
        Some(installed.status(&self.release()?.version))
    }

    pub fn installer(&self, m: Machine) -> Option<&Asset> {
        self.release()?.installer(m.platform, m.cpu, m.os)
    }

    /// The verified download, if it is this machine's installer from the current release.
    pub fn verified(&self, m: Machine) -> Option<&PathBuf> {
        match &self.download {
            Download::Verified { path, .. } if is_current(&self.download, self.release(), self.installer(m)) => Some(path),
            _ => None,
        }
    }

    /// The installed bundle folders of this plugin, for removal.
    pub fn bundle_paths(&self) -> Vec<PathBuf> {
        self.installed.as_ref().map(|i| i.bundles.iter().map(|b| b.path.clone()).collect()).unwrap_or_default()
    }

    /// Every build this release offers for `m`'s platform, with whether this system can run it.
    /// A build is modern or legacy as its manifest says. Without that, it is modern when it targets
    /// JUCE 8 or 9 (macOS 10.11 or later, Windows 10 or later) and legacy when it is older software
    /// for earlier systems.
    pub fn builds(&self, m: Machine) -> Vec<Build> {
        let Some(release) = self.release() else { return Vec::new() };
        release
            .assets
            .iter()
            .filter(|a| a.platform == m.platform && a.kind.is_installer())
            .map(|a| {
                let modern = match (a.build_class.as_deref(), &a.min_os, m.platform) {
                    (Some("modern"), _, _) => true,
                    (Some("legacy"), _, _) => false,
                    (_, None, _) => true,
                    (_, Some(v), Platform::Windows) => v.major_at_least(10),
                    (_, Some(v), _) => v.triple() >= [10, 11, 0],
                };
                Build {
                    name: a.name.clone(),
                    modern,
                    min_os: a.min_os.clone(),
                    runnable: match &a.min_os {
                        None => true,
                        Some(v) => v.triple() <= m.os,
                    },
                }
            })
            .collect()
    }

    /// The action button for this plugin. Download state takes priority over the version state.
    pub fn action(&self, m: Machine) -> ButtonPlan {
        let Some(release) = self.release() else {
            return none(match self.latest {
                Latest::Checking | Latest::Unchecked => "Checking...",
                _ => "Check first",
            });
        };
        let installer = self.installer(m);
        if installer.is_none() {
            if let Some(plan) = needs_newer_system(release, m) {
                return plan;
            }
        }
        if self.install == InstallState::Running {
            return none("Installing...");
        }
        if self.archive(m).is_some() && self.verified(m).is_some() {
            // A verified archive installs directly; a failed install may be tried again.
            return ButtonPlan { label: format!("Install {}", release.version), action: ButtonAction::Install };
        }
        match &self.download {
            Download::Running { done, total, .. } => none(format!("Downloading {}%", percent(*done, *total))),
            Download::Verified { .. } if self.verified(m).is_some() => ButtonPlan { label: opened_label(installer.map(|a| a.kind)).into(), action: ButtonAction::Open },
            Download::Failed { .. } if installer.is_some() => ButtonPlan { label: "Retry download".into(), action: ButtonAction::Download },
            _ => match self.status() {
                Some(Status::UpToDate) | Some(Status::AheadOfRelease) => none("Up to date"),
                Some(Status::UpdateAvailable) => download_plan(installer, format!("Update to {}", release.version)),
                _ => download_plan(installer, format!("Install {}", release.version)),
            },
        }
    }

    /// Fraction of the current download that is done, 0 to 1.
    pub fn progress(&self) -> f32 {
        match &self.download {
            Download::Running { done, total, .. } if *total > 0 => (*done as f32 / *total as f32).clamp(0.0, 1.0),
            Download::Verified { .. } => 1.0,
            _ => 0.0,
        }
    }

    /// One line for the list.
    pub fn list_row(&self) -> String {
        let latest = self.release().map(|r| r.version.to_string());
        match (self.status(), latest) {
            (Some(Status::NotInstalled), _) => match &self.latest {
                Latest::Failed(_) => format!("{}   not installed, check failed", self.name),
                _ => format!("{}   not installed", self.name),
            },
            (Some(Status::UpdateAvailable), Some(l)) => {
                format!("{}   {} to {}", self.name, self.installed_version().map(|v| v.to_string()).unwrap_or_default(), l)
            }
            (Some(Status::UpToDate), Some(l)) => format!("{}   {}, up to date", self.name, l),
            (Some(Status::AheadOfRelease), Some(l)) => format!("{}   newer than {}", self.name, l),
            (Some(Status::Unknown), _) => format!("{}   installed, version unknown", self.name),
            _ => match &self.latest {
                Latest::Checking => format!("{}   checking...", self.name),
                Latest::Failed(_) => format!("{}   check failed", self.name),
                _ => format!("{}   not checked", self.name),
            },
        }
    }

    pub fn detail(&self, m: Machine) -> String {
        let mut lines = vec![self.name.clone()];
        lines.push(match &self.installed {
            None => "Installed: scanning...".to_string(),
            Some(i) if !i.is_installed() => "Installed: no".to_string(),
            Some(i) => {
                let version = i.version().map(|v| v.to_string()).unwrap_or_else(|| "version unreadable".into());
                let formats: Vec<&str> = i.formats().iter().map(|f| f.label()).collect();
                let mixed = if i.is_mixed() { ", formats differ" } else { "" };
                format!("Installed: {} ({}{})", version, formats.join(", "), mixed)
            }
        });
        lines.push(match &self.latest {
            Latest::Ready(r) => format!("Latest: {} (published {})", r.version, r.published_at.as_deref().map(day).unwrap_or("unknown")),
            Latest::Checking => "Latest: checking...".to_string(),
            Latest::Unchecked => "Latest: not checked yet".to_string(),
            Latest::Failed(e) => format!("Latest: unavailable. {e}"),
        });
        lines.push(
            match self.status() {
                Some(Status::NotInstalled) => "Status: not installed",
                Some(Status::UpToDate) => "Status: up to date",
                Some(Status::UpdateAvailable) => "Status: update available",
                Some(Status::AheadOfRelease) => "Status: installed copy is newer than the release",
                Some(Status::Unknown) => "Status: installed, version unknown",
                None => "Status: waiting for a check",
            }
            .to_string(),
        );
        lines.push(String::new());

        let mut bullets = 0;
        let changes: Vec<PluginRelease> = match self.installed_version() {
            Some(v) if self.status() == Some(Status::UpdateAvailable) => changes_since(&self.history, &v).into_iter().cloned().collect(),
            _ => self.release().cloned().into_iter().collect(),
        };
        if self.status() == Some(Status::UpdateAvailable) {
            lines.push(format!("Changes since {}:", self.installed_version().map(|v| v.to_string()).unwrap_or_default()));
        } else {
            lines.push("What's new:".to_string());
        }
        for r in &changes {
            if changes.len() > 1 {
                lines.push(r.version.to_string());
            }
            for h in &r.highlights {
                if bullets >= MAX_BULLETS {
                    break;
                }
                lines.push(format!("- {h}"));
                bullets += 1;
            }
        }
        if bullets == 0 && self.release().is_some() {
            lines.push("No release notes published.".to_string());
        }
        if self.release().is_some() {
            lines.push(String::new());
            lines.push(match self.installer(m) {
                Some(a) => format!("Installer: {} ({})", a.name, if a.sha256.is_some() { "checksum checked on download" } else { "no checksum" }),
                None => "No installer for this system.".to_string(),
            });
        }
        lines.join("\n")
    }
}

/// One build of a release, for the modern and legacy tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Build {
    pub name: String,
    pub modern: bool,
    pub min_os: Option<Version>,
    /// False when this system is older than the build's minimum: such builds are greyed out.
    pub runnable: bool,
}

/// The manager's own update state, from its own repository's releases.
#[derive(Clone, Debug)]
pub struct Manager {
    pub current: Version,
    pub repo: String,
    pub latest: Latest,
    pub download: Download,
}

impl Manager {
    pub fn new(current: Version, repo: impl Into<String>) -> Manager {
        Manager { current, repo: repo.into(), latest: Latest::Unchecked, download: Download::Idle }
    }

    pub fn release(&self) -> Option<&PluginRelease> {
        self.latest.release()
    }

    pub fn installer(&self, m: Machine) -> Option<&Asset> {
        self.release()?.installer(m.platform, m.cpu, m.os)
    }

    /// The verified download, if it is this machine's installer from the current release.
    pub fn verified(&self, m: Machine) -> Option<&PathBuf> {
        match &self.download {
            Download::Verified { path, .. } if is_current(&self.download, self.release(), self.installer(m)) => Some(path),
            _ => None,
        }
    }

    pub fn update_available(&self) -> bool {
        self.release().is_some_and(|r| r.version > self.current)
    }

    pub fn status_line(&self) -> String {
        match &self.latest {
            Latest::Unchecked | Latest::Checking => format!("Manager {}: checking for updates...", self.current),
            Latest::Failed(e) => format!("Manager {}: could not check for updates ({e})", self.current),
            Latest::Ready(r) if r.version > self.current => format!("Manager {}: version {} is available", self.current, r.version),
            Latest::Ready(_) => format!("Manager {}: up to date", self.current),
        }
    }

    pub fn action(&self, m: Machine) -> ButtonPlan {
        match &self.download {
            Download::Running { done, total, .. } => none(format!("Downloading {}%", percent(*done, *total))),
            Download::Verified { .. } if self.verified(m).is_some() => ButtonPlan { label: "Open installer".into(), action: ButtonAction::Open },
            Download::Failed { .. } if self.update_available() => ButtonPlan { label: "Retry download".into(), action: ButtonAction::Download },
            _ => match self.release() {
                Some(r) if r.version > self.current => match self.installer(m) {
                    None => needs_newer_system(r, m).unwrap_or_else(|| none("No installer for this system")),
                    installer => download_plan(installer, format!("Update manager to {}", r.version)),
                },
                Some(_) => none("Manager up to date"),
                None => match self.latest {
                    Latest::Failed(_) => none("Update check failed"),
                    _ => none("Checking..."),
                },
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ogpm_manifest::{resolve, RawRelease};
    use ogpm_scan::{Bundle, Format, VersionSource};

    fn machine_mac_arm() -> Machine {
        Machine { platform: Platform::MacOs, cpu: Arch::Arm64, os: [15, 7, 5] }
    }

    fn entry() -> CatalogEntry {
        CatalogEntry { repo: "MistaMin/HybridEQ".into(), name: "HybridEQ".into(), bundle: None }
    }

    fn installed(version: Option<&str>) -> Installation {
        let bundles = match version {
            Some(v) => vec![Bundle {
                format: Format::Vst3,
                path: PathBuf::from("/x/HybridEQ.vst3"),
                version: Some(Version::parse(v).unwrap()),
                source: Some(VersionSource::InfoPlist),
            }],
            None => vec![],
        };
        Installation { name: "HybridEQ".into(), bundles }
    }

    /// A release with an installer for every platform and a real checksum.
    fn release(tag: &str, highlights: &[&str]) -> PluginRelease {
        let asset = |name: &str| ogpm_manifest::RawAsset {
            name: name.into(),
            url: format!("https://example.invalid/{name}"),
            size: 10,
            digest: Some("a".repeat(64)),
        };
        let raw = RawRelease {
            tag: tag.into(),
            body: format!("## What's new\n{}", highlights.iter().map(|h| format!("- {h}\n")).collect::<String>()),
            published_at: Some("2026-10-17T16:29:01Z".into()),
            assets: vec![asset("HybridEQ-Installer.pkg"), asset("HybridEQ-1.6.13-x64.msi")],
            ..Default::default()
        };
        resolve("MistaMin/HybridEQ", &raw, None).unwrap()
    }

    fn checked(installed_version: Option<&str>, latest: PluginRelease) -> Plugin {
        let mut p = Plugin::new(&entry());
        p.installed = Some(installed(installed_version));
        p.latest = Latest::Ready(Box::new(latest.clone()));
        p.history = vec![latest];
        p
    }

    #[test]
    fn update_offers_an_update_button_and_lists_changes() {
        let p = checked(Some("1.6.10"), release("v1.6.13", &["Avid AAX Format", "Direct Toggle Controls"]));
        assert_eq!(p.status(), Some(Status::UpdateAvailable));
        let plan = p.action(machine_mac_arm());
        assert_eq!(plan, ButtonPlan { label: "Update to 1.6.13".into(), action: ButtonAction::Download });
        assert_eq!(p.list_row(), "HybridEQ   1.6.10 to 1.6.13");
        let detail = p.detail(machine_mac_arm());
        assert!(detail.contains("Changes since 1.6.10:"));
        assert!(detail.contains("- Avid AAX Format"));
        assert!(detail.contains("Installer: HybridEQ-Installer.pkg (checksum checked on download)"));
    }

    #[test]
    fn up_to_date_has_no_action() {
        let p = checked(Some("1.6.13"), release("v1.6.13", &["x"]));
        assert_eq!(p.action(machine_mac_arm()), none("Up to date"));
        assert!(p.list_row().ends_with("up to date"));
    }

    #[test]
    fn not_installed_offers_install_with_the_right_installer_for_the_machine() {
        let p = checked(None, release("v1.6.13", &["x"]));
        assert_eq!(p.status(), Some(Status::NotInstalled));
        assert_eq!(p.action(machine_mac_arm()).label, "Install 1.6.13");
        let win = Machine { platform: Platform::Windows, cpu: Arch::X64, os: [10, 0, 0] };
        assert_eq!(p.action(win).label, "Install 1.6.13", "the x64 MSI is the Windows installer");
        let linux = Machine { platform: Platform::Linux, cpu: Arch::X64, os: [0, 0, 0] };
        assert_eq!(p.action(linux), none("No installer for this system"));
    }

    #[test]
    fn unscanned_or_unchecked_plugins_say_what_they_are_waiting_for() {
        let p = Plugin::new(&entry());
        assert_eq!(p.status(), None);
        assert_eq!(p.action(machine_mac_arm()), none("Checking..."));
        assert_eq!(p.list_row(), "HybridEQ   not checked");
        assert!(p.detail(machine_mac_arm()).contains("Status: waiting for a check"));
    }

    #[test]
    fn a_failed_check_is_visible_and_offers_no_download() {
        let mut p = Plugin::new(&entry());
        p.installed = Some(installed(Some("1.6.10")));
        p.latest = Latest::Failed("network error: timeout".into());
        assert_eq!(p.action(machine_mac_arm()), none("Check first"));
        assert_eq!(p.list_row(), "HybridEQ   check failed");
        assert!(p.detail(machine_mac_arm()).contains("Latest: unavailable. network error: timeout"));
    }

    #[test]
    fn download_progress_drives_the_button_and_the_bar() {
        let mut p = checked(Some("1.6.10"), release("v1.6.13", &["x"]));
        p.download = Download::Running { asset: "HybridEQ-Installer.pkg".into(), done: 25, total: 100 };
        assert_eq!(p.action(machine_mac_arm()), none("Downloading 25%"));
        assert!((p.progress() - 0.25).abs() < 1e-6);

        p.download = Download::Verified { asset: "HybridEQ-Installer.pkg".into(), version: Version::parse("1.6.13").unwrap(), path: PathBuf::from("/d/x.pkg") };
        // The app runs a macOS pkg itself; it no longer hands the file to the user.
        assert_eq!(p.action(machine_mac_arm()), ButtonPlan { label: "Install 1.6.13".into(), action: ButtonAction::Install });
        assert_eq!(p.progress(), 1.0);

        p.download = Download::Failed { asset: "HybridEQ-Installer.pkg".into(), reason: "checksum".into() };
        assert_eq!(p.action(machine_mac_arm()), ButtonPlan { label: "Retry download".into(), action: ButtonAction::Download });
    }

    #[test]
    fn a_verified_zip_is_shown_in_its_folder_not_opened() {
        let raw = RawRelease {
            tag: "v1.0".into(),
            assets: vec![ogpm_manifest::RawAsset { name: "Demo-1.0-windows-x64.zip".into(), url: "u".into(), size: 1, digest: Some("b".repeat(64)) }],
            ..Default::default()
        };
        let rel = resolve("x/y", &raw, None).unwrap();
        let mut p = checked(Some("0.9"), rel);
        p.download = Download::Verified { asset: "Demo-1.0-windows-x64.zip".into(), version: Version::parse("1.0").unwrap(), path: PathBuf::from("/d/x.zip") };
        let win = Machine { platform: Platform::Windows, cpu: Arch::X64, os: [10, 0, 0] };
        assert_eq!(p.action(win).label, "Show download");
    }

    #[test]
    fn a_release_without_checksums_is_not_offered_for_download() {
        let raw = RawRelease {
            tag: "v2.0".into(),
            assets: vec![ogpm_manifest::RawAsset { name: "Demo-2.0.pkg".into(), url: "u".into(), size: 1, digest: None }],
            ..Default::default()
        };
        let p = checked(Some("1.0"), resolve("x/y", &raw, None).unwrap());
        assert_eq!(p.action(machine_mac_arm()), none("No checksum, cannot verify"));
    }

    #[test]
    fn manager_update_is_offered_only_when_newer() {
        let mut m = Manager::new(Version::parse("0.1.0").unwrap(), "MistaMin/OpenGridPluginManager");
        m.latest = Latest::Ready(Box::new(release("v0.1.0", &["x"])));
        assert!(!m.update_available());
        assert_eq!(m.action(machine_mac_arm()), none("Manager up to date"));
        assert_eq!(m.status_line(), "Manager 0.1.0: up to date");

        m.latest = Latest::Ready(Box::new(release("v0.2.0", &["x"])));
        assert!(m.update_available());
        assert_eq!(m.action(machine_mac_arm()).label, "Update manager to 0.2.0");
        assert_eq!(m.status_line(), "Manager 0.1.0: version 0.2.0 is available");
    }

    #[test]
    fn manager_without_a_published_repo_reports_it() {
        let mut m = Manager::new(Version::parse("0.1.0").unwrap(), "MistaMin/OpenGridPluginManager");
        m.latest = Latest::Failed("GitHub answered 404: Not Found".into());
        assert_eq!(m.action(machine_mac_arm()), none("Update check failed"));
        assert!(m.status_line().contains("could not check for updates"));
    }

    fn archive_release() -> PluginRelease {
        let json = r#"{"schema": 2, "plugin": "Demo", "version": "1.1", "highlights": [],
          "archives": [{"os": "macos", "arch": ["universal"], "min_os": "11.0", "name": "Demo-1.1-macos-bundles.zip",
            "size": 10, "sha256": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
            "installs": [{"format": "vst3", "path": "Library/Audio/Plug-Ins/VST3/Demo.vst3"}]}]}"#;
        let manifest = ogpm_manifest::parse_any(json).unwrap();
        let raw = RawRelease {
            tag: "v1.1".into(),
            assets: vec![ogpm_manifest::RawAsset { name: "Demo-1.1-macos-bundles.zip".into(), url: "u".into(), size: 10, digest: None }],
            ..Default::default()
        };
        resolve("x/y", &raw, Some(&manifest)).unwrap()
    }

    #[test]
    fn a_verified_bundle_archive_installs_directly() {
        let mut p = checked(Some("1.0"), archive_release());
        assert!(p.archive(machine_mac_arm()).is_some());
        p.download = Download::Verified { asset: "Demo-1.1-macos-bundles.zip".into(), version: Version::parse("1.1").unwrap(), path: PathBuf::from("/d/x.zip") };
        assert_eq!(p.action(machine_mac_arm()), ButtonPlan { label: "Install 1.1".into(), action: ButtonAction::Install });
        p.install = InstallState::Running;
        assert_eq!(p.action(machine_mac_arm()), none("Installing..."));
        p.install = InstallState::Failed("admin cancelled".into());
        assert_eq!(p.action(machine_mac_arm()).action, ButtonAction::Install, "a failed install can be retried");
    }

    fn pkg_release() -> PluginRelease {
        let json = r#"{"schema": 2, "plugin": "Demo", "version": "1.1", "highlights": [],
          "archives": [{"os": "macos", "arch": ["universal"], "min_os": "11.0", "name": "Demo-1.1-macos.pkg",
            "size": 10, "sha256": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
            "installs": []}]}"#;
        let manifest = ogpm_manifest::parse_any(json).unwrap();
        let raw = RawRelease {
            tag: "v1.1".into(),
            assets: vec![ogpm_manifest::RawAsset { name: "Demo-1.1-macos.pkg".into(), url: "u".into(), size: 10, digest: None }],
            ..Default::default()
        };
        resolve("x/y", &raw, Some(&manifest)).unwrap()
    }

    /// HybridEQ 2.0.0's shape: a Windows setup program and a Linux .tar.gz, both with install lists.
    fn setup_and_tar_release() -> PluginRelease {
        let json = r#"{"schema": 2, "plugin": "Demo", "version": "2.0.0", "highlights": [],
          "archives": [
            {"os": "windows", "arch": ["x64"], "min_os": "10.0", "name": "Demo-2.0.0-windows-x64-setup.exe",
             "size": 10, "sha256": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
             "installs": [{"format": "vst3", "path": "Common Files/VST3/Demo.vst3"}]},
            {"os": "linux", "arch": ["x86_64"], "min_os": "2.35", "name": "Demo-2.0.0-linux-x86_64.tar.gz",
             "size": 10, "sha256": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
             "installs": [{"format": "vst3", "path": "usr/lib/vst3/Demo.vst3"}]}]}"#;
        let manifest = ogpm_manifest::parse_any(json).unwrap();
        let asset = |name: &str| ogpm_manifest::RawAsset { name: name.into(), url: "u".into(), size: 10, digest: None };
        let raw = RawRelease {
            tag: "v2.0.0".into(),
            assets: vec![asset("Demo-2.0.0-windows-x64-setup.exe"), asset("Demo-2.0.0-linux-x86_64.tar.gz")],
            ..Default::default()
        };
        resolve("x/y", &raw, Some(&manifest)).unwrap()
    }

    #[test]
    fn a_setup_program_is_opened_and_a_linux_tar_is_installed() {
        let verified = |name: &str| Download::Verified { asset: name.into(), version: Version::parse("2.0.0").unwrap(), path: PathBuf::from("/d/f") };
        let win = Machine { platform: Platform::Windows, cpu: Arch::X64, os: [10, 0, 0] };
        let mut p = checked(Some("1.0"), setup_and_tar_release());
        assert!(p.archive(win).is_none(), "a setup program is not unpacked as a zip");
        p.download = verified("Demo-2.0.0-windows-x64-setup.exe");
        assert_eq!(p.action(win), ButtonPlan { label: "Open installer".into(), action: ButtonAction::Open });

        let linux = Machine { platform: Platform::Linux, cpu: Arch::X64, os: [2, 39, 0] };
        let mut p = checked(Some("1.0"), setup_and_tar_release());
        assert_eq!(p.archive(linux).map(|a| a.name.as_str()), Some("Demo-2.0.0-linux-x86_64.tar.gz"));
        p.download = verified("Demo-2.0.0-linux-x86_64.tar.gz");
        assert_eq!(p.action(linux), ButtonPlan { label: "Install 2.0.0".into(), action: ButtonAction::Install });

        let old_glibc = Machine { platform: Platform::Linux, cpu: Arch::X64, os: [2, 31, 0] };
        assert_eq!(checked(Some("1.0"), setup_and_tar_release()).action(old_glibc), none("Needs glibc 2.35 or later"));
    }

    #[test]
    fn a_verified_macos_pkg_is_run_by_the_app_not_just_opened() {
        let mut p = checked(Some("1.0"), pkg_release());
        assert!(p.archive(machine_mac_arm()).is_some());
        p.download = Download::Verified { asset: "Demo-1.1-macos.pkg".into(), version: Version::parse("1.1").unwrap(), path: PathBuf::from("/d/Demo-1.1-macos.pkg") };
        assert_eq!(p.action(machine_mac_arm()), ButtonPlan { label: "Install 1.1".into(), action: ButtonAction::Install });
    }

    #[test]
    fn a_download_from_an_older_release_is_not_installed_under_the_new_version() {
        let mut p = checked(Some("1.0"), archive_release());
        p.download = Download::Verified { asset: "Demo-1.1-macos-bundles.zip".into(), version: Version::parse("1.1").unwrap(), path: PathBuf::from("/d/1.1.zip") };
        assert!(p.verified(machine_mac_arm()).is_some());
        // A re-check finds 1.2 with an archive of the same name.
        let newer = archive_release_named("1.2", "Demo-1.1-macos-bundles.zip");
        p.latest = Latest::Ready(Box::new(newer));
        assert_eq!(p.verified(machine_mac_arm()), None, "the 1.1 file is not the 1.2 release");
        assert_eq!(p.action(machine_mac_arm()), ButtonPlan { label: "Update to 1.2".into(), action: ButtonAction::Download });
        // Same version, another file name: also a new download.
        p.latest = Latest::Ready(Box::new(archive_release_named("1.1", "Demo-1.1-macos-bundles-r2.zip")));
        assert_eq!(p.verified(machine_mac_arm()), None);
    }

    fn archive_release_named(version: &str, zip: &str) -> PluginRelease {
        let json = format!(
            r#"{{"schema": 2, "plugin": "Demo", "version": "{version}", "highlights": [],
          "archives": [{{"os": "macos", "arch": ["universal"], "min_os": "11.0", "name": "{zip}",
            "size": 10, "sha256": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
            "installs": [{{"format": "vst3", "path": "Library/Audio/Plug-Ins/VST3/Demo.vst3"}}]}}]}}"#
        );
        let manifest = ogpm_manifest::parse_any(&json).unwrap();
        let raw = RawRelease {
            tag: format!("v{version}"),
            assets: vec![ogpm_manifest::RawAsset { name: zip.into(), url: "u".into(), size: 10, digest: None }],
            ..Default::default()
        };
        resolve("x/y", &raw, Some(&manifest)).unwrap()
    }

    #[test]
    fn a_partial_install_is_judged_by_its_oldest_copy_and_unreadable_copies_are_not_absent() {
        let bundle = |format, version: Option<&str>| Bundle {
            format,
            path: PathBuf::from("/x"),
            version: version.map(|v| Version::parse(v).unwrap()),
            source: None,
        };
        let mut p = checked(Some("1.6.13"), release("v1.6.13", &["x"]));
        p.installed = Some(Installation { name: "HybridEQ".into(), bundles: vec![bundle(Format::Vst3, Some("1.6.13")), bundle(Format::Au, Some("1.6.12"))] });
        assert_eq!(p.status(), Some(Status::UpdateAvailable), "the AU is behind");
        assert_eq!(p.list_row(), "HybridEQ   1.6.12 to 1.6.13");

        p.installed = Some(Installation { name: "HybridEQ".into(), bundles: vec![bundle(Format::Vst3, None)] });
        assert_eq!(p.status(), Some(Status::Unknown));
        assert_eq!(p.list_row(), "HybridEQ   installed, version unknown");
    }

    #[test]
    fn a_legacy_zip_is_offered_where_the_pkg_needs_a_newer_system() {
        let json = r#"{"schema": 2, "plugin": "Demo", "version": "1.1", "highlights": [],
          "archives": [
            {"os": "macos", "arch": ["universal"], "min_os": "11.0", "name": "Demo-1.1-macos.pkg", "size": 10,
             "sha256": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc", "installs": []},
            {"os": "macos", "arch": ["universal"], "min_os": "10.6", "build_class": "legacy", "name": "Demo-1.1-macos-legacy.zip", "size": 10,
             "sha256": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
             "installs": [{"format": "vst3", "path": "Library/Audio/Plug-Ins/VST3/Demo.vst3"}]}]}"#;
        let manifest = ogpm_manifest::parse_any(json).unwrap();
        let raw = RawRelease {
            tag: "v1.1".into(),
            assets: ["Demo-1.1-macos.pkg", "Demo-1.1-macos-legacy.zip"]
                .iter()
                .map(|n| ogpm_manifest::RawAsset { name: (*n).into(), url: "u".into(), size: 10, digest: None })
                .collect(),
            ..Default::default()
        };
        let rel = resolve("x/y", &raw, Some(&manifest)).unwrap();
        let p = checked(None, rel.clone());
        let snow_leopard = Machine { platform: Platform::MacOs, cpu: Arch::X64, os: [10, 6, 8] };
        assert_eq!(p.installer(snow_leopard).map(|a| a.name.as_str()), Some("Demo-1.1-macos-legacy.zip"));
        assert_eq!(p.action(snow_leopard), ButtonPlan { label: "Install 1.1".into(), action: ButtonAction::Download });
        let leopard = Machine { os: [10, 5, 8], ..snow_leopard };
        assert_eq!(p.action(leopard), none("Needs macOS 10.6 or later"));

        let mut m = Manager::new(Version::parse("1.0").unwrap(), "x/y");
        m.latest = Latest::Ready(Box::new(rel));
        assert_eq!(m.installer(snow_leopard).map(|a| a.name.as_str()), Some("Demo-1.1-macos-legacy.zip"), "the manager checks min_os too");
        assert_eq!(m.action(leopard), none("Needs macOS 10.6 or later"));
    }

    #[test]
    fn a_declared_build_class_wins_over_the_minimum_system() {
        let json = r#"{"schema": 2, "plugin": "Demo", "version": "1.1", "highlights": [],
          "archives": [{"os": "macos", "arch": ["universal"], "min_os": "11.0", "build_class": "legacy", "name": "Demo-1.1-macos-bundles.zip",
            "size": 10, "sha256": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
            "installs": [{"format": "vst3", "path": "Library/Audio/Plug-Ins/VST3/Demo.vst3"}]}]}"#;
        let manifest = ogpm_manifest::parse_any(json).unwrap();
        let raw = RawRelease {
            tag: "v1.1".into(),
            assets: vec![ogpm_manifest::RawAsset { name: "Demo-1.1-macos-bundles.zip".into(), url: "u".into(), size: 10, digest: None }],
            ..Default::default()
        };
        let p = checked(None, resolve("x/y", &raw, Some(&manifest)).unwrap());
        let builds = p.builds(machine_mac_arm());
        assert_eq!(builds.len(), 1);
        assert!(!builds[0].modern, "the manifest says legacy");
        // Without a declared class, minimum macOS 11 still reads as modern.
        assert!(checked(None, archive_release()).builds(machine_mac_arm())[0].modern);
    }

    #[test]
    fn percent_and_day_helpers() {
        assert_eq!(percent(1, 3), 33);
        assert_eq!(percent(5, 0), 0);
        assert_eq!(day("2026-10-17T16:29:01Z"), "2026-10-17");
        assert_eq!(day("soon"), "soon");
    }

    #[test]
    fn catalog_parses_with_optional_bundle_names() {
        let c = parse_catalog(r#"{"plugins":[{"repo":"a/b","name":"B"},{"repo":"c/d","name":"Tube Channel","bundle":"Tube Channel"}]}"#).unwrap();
        assert_eq!(c[0].bundle, None);
        assert_eq!(c[1].bundle.as_deref(), Some("Tube Channel"));
        assert!(parse_catalog("{").is_err());
    }
}
