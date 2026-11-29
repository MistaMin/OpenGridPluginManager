//! The release model the app works with. Built from a GitHub release (or its manifest) and
//! judged against what is installed. Nothing here does I/O.

use crate::checksum;
use crate::classify::{classify, Arch, Classified, Kind, Platform};
use crate::manifest::{InstallEntry, Manifest};
use crate::notes::{self, Source as NotesSource};
use crate::version::Version;

/// A release as the hosting service describes it, before any interpretation.
#[derive(Clone, Debug, Default)]
pub struct RawRelease {
    pub tag: String,
    pub title: Option<String>,
    pub body: String,
    pub draft: bool,
    pub prerelease: bool,
    pub published_at: Option<String>,
    pub html_url: Option<String>,
    pub assets: Vec<RawAsset>,
}

#[derive(Clone, Debug, Default)]
pub struct RawAsset {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// The SHA-256 the hosting service reports for the file, if it does.
    pub digest: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// Lower-case hex. None when neither the service nor a checksum file gave one.
    pub sha256: Option<String>,
    pub platform: Platform,
    pub arch: Arch,
    pub kind: Kind,
    /// Minimum OS the build runs on, from the manifest. None when not stated.
    pub min_os: Option<Version>,
    /// Where the archive's files go, from a schema 2 manifest. Empty otherwise.
    pub installs: Vec<InstallEntry>,
    /// `modern` or `legacy` when a schema 2 manifest says so. None otherwise.
    pub build_class: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HighlightSource {
    Manifest,
    NotesBullets,
    NotesParagraph,
    None,
}

#[derive(Clone, Debug)]
pub struct PluginRelease {
    pub repo: String,
    pub tag: String,
    pub version: Version,
    pub published_at: Option<String>,
    pub prerelease: bool,
    pub highlights: Vec<String>,
    pub highlight_source: HighlightSource,
    pub notes_url: Option<String>,
    pub assets: Vec<Asset>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolveError {
    /// The tag and the title both lack a version number.
    NoVersion(String),
    /// The release is a draft, which is never offered.
    Draft,
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResolveError::NoVersion(tag) => write!(f, "release {tag:?} has no version number"),
            ResolveError::Draft => write!(f, "draft releases are not offered"),
        }
    }
}

impl std::error::Error for ResolveError {}

/// Builds the release model. `manifest` is the parsed `opengrid-manifest.json` for this release,
/// if the release has one. Without it, highlights come from the notes and checksums come from the
/// service's digests.
pub fn resolve(repo: &str, raw: &RawRelease, manifest: Option<&Manifest>) -> Result<PluginRelease, ResolveError> {
    if raw.draft {
        return Err(ResolveError::Draft);
    }
    let version = Version::parse(&raw.tag)
        .or_else(|| raw.title.as_deref().and_then(Version::find_in))
        .or_else(|| Version::find_in(&raw.tag))
        .ok_or_else(|| ResolveError::NoVersion(raw.tag.clone()))?;

    let mut assets: Vec<Asset> = raw
        .assets
        .iter()
        .map(|a| {
            let Classified { platform, arch, kind } = classify(&a.name);
            Asset {
                name: a.name.clone(),
                url: a.url.clone(),
                size: a.size,
                sha256: a.digest.as_deref().and_then(checksum::normalise),
                platform,
                arch,
                kind,
                min_os: None,
                installs: Vec::new(),
                build_class: None,
            }
        })
        .collect();

    let (highlights, highlight_source) = match manifest {
        Some(m) => {
            apply_manifest(&mut assets, m);
            (m.highlights().to_vec(), HighlightSource::Manifest)
        }
        None => {
            let (items, src) = notes::highlights(&raw.body);
            let source = match src {
                NotesSource::NotesBullets => HighlightSource::NotesBullets,
                NotesSource::NotesParagraph => HighlightSource::NotesParagraph,
                NotesSource::None => HighlightSource::None,
            };
            (items, source)
        }
    };

    Ok(PluginRelease {
        repo: repo.to_string(),
        tag: raw.tag.clone(),
        version,
        published_at: raw.published_at.clone(),
        prerelease: raw.prerelease,
        highlights,
        highlight_source,
        notes_url: raw.html_url.clone(),
        assets,
    })
}

/// Copies what a manifest says about each file onto the matching asset: checksums, minimum OS and
/// install paths. Files the manifest does not mention keep what the hosting service gave.
fn apply_manifest(assets: &mut [Asset], manifest: &Manifest) {
    match manifest {
        Manifest::V1(m) => {
            for ma in &m.assets {
                if let Some(asset) = assets.iter_mut().find(|a| a.name == ma.name) {
                    asset.min_os = ma.min_os.as_deref().and_then(Version::parse);
                    if let Some(sha) = ma.sha256.as_deref().and_then(checksum::normalise) {
                        asset.sha256 = Some(sha);
                    }
                }
            }
        }
        Manifest::V2(m) => {
            for archive in &m.archives {
                if let Some(asset) = assets.iter_mut().find(|a| a.name == archive.name) {
                    asset.min_os = Version::parse(&archive.min_os);
                    asset.sha256 = checksum::normalise(&archive.sha256);
                    asset.installs = archive.installs.clone();
                    asset.build_class = archive.build_class.clone();
                }
            }
        }
    }
}

impl PluginRelease {
    /// The file to install on `platform` for a machine with `cpu` running system version `os`, or
    /// None when the release has none it can run. Files built for the other CPU, or for a newer
    /// system than `os`, are left out. Matching CPU comes before universal or unlabelled files.
    /// Within that, the file kind decides: pkg, dmg, msi, setup exe, zip, tar.gz.
    pub fn installer(&self, platform: Platform, cpu: Arch, os: [u64; 3]) -> Option<&Asset> {
        let kinds: &[Kind] = match platform {
            Platform::MacOs => &[Kind::Pkg, Kind::Dmg, Kind::Zip],
            Platform::Windows => &[Kind::Msi, Kind::SetupExe, Kind::Zip],
            Platform::Linux => &[Kind::TarGz, Kind::Zip],
            Platform::Any => return None,
        };
        self.assets
            .iter()
            .filter(|a| a.platform == platform && kinds.contains(&a.kind))
            .filter(|a| a.arch == cpu || matches!(a.arch, Arch::Universal | Arch::Any))
            .filter(|a| a.min_os.as_ref().filter(|v| v.triple() > os).is_none())
            .min_by_key(|a| (a.arch != cpu, kinds.iter().position(|k| *k == a.kind).unwrap_or(usize::MAX)))
    }
}

/// Where the installed copy of a plugin stands against the latest release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    NotInstalled,
    /// Installed version could not be read.
    Unknown,
    UpToDate,
    UpdateAvailable,
    /// Installed copy is newer than the published release (a development build, usually).
    AheadOfRelease,
}

pub fn status(installed: Option<&Version>, latest: Option<&Version>) -> Status {
    match (installed, latest) {
        (None, _) => Status::NotInstalled,
        (Some(_), None) => Status::Unknown,
        (Some(i), Some(l)) => match i.cmp(l) {
            std::cmp::Ordering::Less => Status::UpdateAvailable,
            std::cmp::Ordering::Equal => Status::UpToDate,
            std::cmp::Ordering::Greater => Status::AheadOfRelease,
        },
    }
}

/// The published releases newer than `installed`, newest first. Pre-releases are left out.
pub fn changes_since<'a>(releases: &'a [PluginRelease], installed: &Version) -> Vec<&'a PluginRelease> {
    let mut newer: Vec<&PluginRelease> = releases.iter().filter(|r| !r.prerelease && r.version > *installed).collect();
    newer.sort_by(|a, b| b.version.cmp(&a.version));
    newer
}
