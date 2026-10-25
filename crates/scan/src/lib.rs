//! Finds installed OpenGrid plugin bundles and reads their versions. Mac bundles give their
//! version in `Contents/Info.plist`. Windows VST3 modules give it in `moduleinfo.json`, or in the
//! PE VERSIONINFO of the module. Nothing here loads a plugin.

pub mod pe;
pub mod read;
pub mod roots;

use ogpm_manifest::Version;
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
    pub const ALL: [Format; 5] = [Format::Vst3, Format::Au, Format::Clap, Format::Lv2, Format::Aax];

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

    /// The newest version among the copies that could be read. None if nothing could be read.
    pub fn version(&self) -> Option<Version> {
        self.bundles.iter().filter_map(|b| b.version.clone()).max()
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
