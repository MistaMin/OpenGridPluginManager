//! Where each platform keeps its plugins.

use crate::Format;
use std::path::PathBuf;

pub struct Roots {
    dirs: Vec<(Format, PathBuf)>,
}

impl Roots {
    pub fn new(dirs: Vec<(Format, PathBuf)>) -> Roots {
        Roots { dirs }
    }

    pub fn dirs(&self) -> &[(Format, PathBuf)] {
        &self.dirs
    }

    /// The standard folders for the platform this is built for. Empty on other systems.
    pub fn system() -> Roots {
        Roots::new(system_dirs())
    }
}

#[cfg(target_os = "macos")]
fn system_dirs() -> Vec<(Format, PathBuf)> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let mut dirs = Vec::new();
    let mut add = |format: Format, system: &str, user: &str| {
        dirs.push((format, PathBuf::from(system)));
        dirs.push((format, home.join(user)));
    };
    add(Format::Vst3, "/Library/Audio/Plug-Ins/VST3", "Library/Audio/Plug-Ins/VST3");
    add(Format::Au, "/Library/Audio/Plug-Ins/Components", "Library/Audio/Plug-Ins/Components");
    add(Format::Clap, "/Library/Audio/Plug-Ins/CLAP", "Library/Audio/Plug-Ins/CLAP");
    add(Format::Lv2, "/Library/Audio/Plug-Ins/LV2", "Library/Audio/Plug-Ins/LV2");
    dirs.push((Format::Aax, PathBuf::from("/Library/Application Support/Avid/Audio/Plug-Ins")));
    dirs
}

#[cfg(windows)]
fn system_dirs() -> Vec<(Format, PathBuf)> {
    let common = std::env::var_os("COMMONPROGRAMFILES")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files\Common Files"));
    let mut dirs = vec![
        (Format::Vst3, common.join("VST3")),
        (Format::Clap, common.join("CLAP")),
        (Format::Lv2, common.join("LV2")),
        (Format::Aax, common.join("Avid").join("Audio").join("Plug-Ins")),
    ];
    // The VST3 and CLAP specifications also name per-user folders under %LOCALAPPDATA%.
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let common = PathBuf::from(local).join("Programs").join("Common");
        dirs.push((Format::Vst3, common.join("VST3")));
        dirs.push((Format::Clap, common.join("CLAP")));
    }
    dirs
}

/// The user's folders first (where the manager installs), then the system and local ones.
#[cfg(target_os = "linux")]
fn system_dirs() -> Vec<(Format, PathBuf)> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let mut dirs = Vec::new();
    for (format, name) in [(Format::Vst3, "vst3"), (Format::Clap, "clap"), (Format::Lv2, "lv2")] {
        dirs.push((format, home.join(format!(".{name}"))));
        dirs.push((format, PathBuf::from(format!("/usr/lib/{name}"))));
        dirs.push((format, PathBuf::from(format!("/usr/local/lib/{name}"))));
    }
    dirs
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
fn system_dirs() -> Vec<(Format, PathBuf)> {
    Vec::new()
}
