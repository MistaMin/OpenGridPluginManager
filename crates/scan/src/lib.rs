//! Finds installed OpenGrid plugin bundles and reads their versions. Mac bundles give their
//! version in `Contents/Info.plist`. Windows VST3 modules give it in `moduleinfo.json`, or in the
//! PE VERSIONINFO of the module. Linux bundles carry no version, so for them the manager's own
//! record of what it installed is used (`record`). Nothing here loads a plugin.

pub mod pe;
pub mod read;
pub mod record;
pub mod roots;

use ogpm_manifest::{Status, Version};
use std::path::PathBuf;

pub use roots::Roots;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Vst3,
    Au,
    Clap,
    Lv2,
    Aax,
}

impl Format {
    /// The file or folder extension a plugin of this format uses.
    pub fn extension(self) -> &'static str {
        match self {
            Format::Vst3 => "vst3",
            Format::Au => "component",
            Format::Clap => "clap",
            Format::Lv2 => "lv2",
            Format::Aax => "aaxplugin",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Vst3 => "VST3",
            Format::Au => "AU",
            Format::Clap => "CLAP",
            Format::Lv2 => "LV2",
            Format::Aax => "AAX",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VersionSource {
    InfoPlist,
    ModuleInfo,
    PeVersionInfo,
    /// The manager installed this copy and noted its version (see `record`).
    Recorded,
}

/// One installed copy of a plugin in one format.
#[derive(Clone, Debug, PartialEq)]
pub struct Bundle {
    pub format: Format,
    pub path: PathBuf,
    pub version: Option<Version>,
    pub source: Option<VersionSource>,
}

/// Every installed copy of one plugin, across formats.
#[derive(Clone, Debug, PartialEq)]
pub struct Installation {
    pub name: String,
    pub bundles: Vec<Bundle>,
}

impl Installation {
    pub fn is_installed(&self) -> bool {
        !self.bundles.is_empty()
    }

    /// The oldest version among the copies that could be read, so a format left behind still gets
    /// its update. None if nothing could be read.
    pub fn version(&self) -> Option<Version> {
        self.bundles.iter().filter_map(|b| b.version.clone()).min()
    }

    /// Where these copies stand against `latest`. Copies whose version cannot be read are
    /// installed, version unknown, not absent.
    pub fn status(&self, latest: &Version) -> Status {
        match (self.is_installed(), self.version()) {
            (false, _) => Status::NotInstalled,
            (true, None) => Status::Unknown,
            (true, Some(v)) => ogpm_manifest::status(Some(&v), Some(latest)),
        }
    }

    /// True when the readable copies disagree, for example VST3 is updated and AAX is not.
    pub fn is_mixed(&self) -> bool {
        let mut versions = self.bundles.iter().filter_map(|b| b.version.as_ref());
        match versions.next() {
            Some(first) => versions.any(|v| v != first),
            None => false,
        }
    }

    pub fn formats(&self) -> Vec<Format> {
        let mut f: Vec<Format> = self.bundles.iter().map(|b| b.format).collect();
        f.dedup();
        f
    }
}

/// Looks for `<bundle>.<extension>` in every root and reads each copy's version.
pub fn installation(roots: &Roots, name: &str, bundle: &str) -> Installation {
    let mut bundles = Vec::new();
    for (format, dir) in roots.dirs() {
        let path = dir.join(format!("{}.{}", bundle, format.extension()));
        if !path.exists() {
            continue;
        }
        let (version, source) = read::version_of(&path);
        bundles.push(Bundle { format: *format, path, version, source });
    }
    Installation { name: name.to_string(), bundles }
}
