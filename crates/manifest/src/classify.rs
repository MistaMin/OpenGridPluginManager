//! Reads what a release asset is from its file name: which OS, which CPU, and what kind of file.
//! Names are free-form, so this is a set of rules over lower-cased tokens. Every rule here is
//! checked against the real assets of the four catalogue plugins in the tests.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    MacOs,
    Windows,
    Linux,
    /// Documents, sources and checksums that belong to no OS in particular.
    Any,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    /// One binary for Apple silicon and Intel, or a file with no CPU in its name.
    Universal,
    X64,
    Arm64,
    Any,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pkg,
    Dmg,
    Msi,
    SetupExe,
    Zip,
    TarGz,
    Checksum,
    Manual,
    Source,
    Other,
}

impl Kind {
    /// Whether the file installs or contains plugin binaries.
    pub fn is_installer(self) -> bool {
        matches!(self, Kind::Pkg | Kind::Dmg | Kind::Msi | Kind::SetupExe | Kind::Zip | Kind::TarGz)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Classified {
    pub platform: Platform,
    pub arch: Arch,
    pub kind: Kind,
}

pub fn classify(name: &str) -> Classified {
    let lower = name.to_ascii_lowercase();
    let kind = kind_of(&lower);

    // "x86_64" and "x86-64" would otherwise split into "x86" and "64".
    let normalised = lower.replace("x86_64", "x64").replace("x86-64", "x64");
    let tokens: Vec<&str> = normalised.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| !t.is_empty()).collect();
    let has = |words: &[&str]| tokens.iter().any(|t| words.contains(t));

    let platform = if has(&["linux"]) {
        Platform::Linux
    } else if has(&["win", "windows"]) || matches!(kind, Kind::Msi | Kind::SetupExe) {
        Platform::Windows
    } else if has(&["macos", "mac", "osx"]) || matches!(kind, Kind::Pkg | Kind::Dmg) {
        Platform::MacOs
    } else {
        Platform::Any
    };

    let arch = if has(&["universal"]) {
        Arch::Universal
    } else if has(&["arm64", "aarch64"]) {
        Arch::Arm64
    } else if has(&["x64", "amd64", "intel"]) {
        Arch::X64
    } else if platform == Platform::MacOs {
        // Mac installers and disk images ship as universal binaries.
        Arch::Universal
    } else {
        Arch::Any
    };

    Classified { platform, arch, kind }
}

fn kind_of(lower: &str) -> Kind {
    if lower.ends_with(".sha256") || lower.contains("sha256sums") {
        Kind::Checksum
    } else if lower.ends_with(".pkg") {
        Kind::Pkg
    } else if lower.ends_with(".dmg") {
        Kind::Dmg
    } else if lower.ends_with(".msi") {
        Kind::Msi
    } else if lower.ends_with(".exe") {
        Kind::SetupExe
    } else if lower.contains("source") {
        Kind::Source
    } else if lower.ends_with(".zip") {
        Kind::Zip
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        Kind::TarGz
    } else if lower.ends_with(".pdf") || lower.ends_with(".md") || lower.ends_with(".txt") && lower.contains("manual") {
        Kind::Manual
    } else {
        Kind::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(name: &str) -> Classified {
        classify(name)
    }

    #[test]
    fn mac_installers_are_universal_macos() {
        let pkg = c("HybridEQ-Installer.pkg");
        assert_eq!((pkg.platform, pkg.arch, pkg.kind), (Platform::MacOs, Arch::Universal, Kind::Pkg));
        assert_eq!(c("TubeChannel-1.2.3.dmg").kind, Kind::Dmg);
        assert_eq!(c("OpenPreamp-1.1.2-macOS.dmg").platform, Platform::MacOs);
        assert_eq!(c("BlueChannel-1.0.0-macos-bundles.zip").platform, Platform::MacOs);
    }

    #[test]
    fn windows_assets_and_their_cpus() {
        let msi = c("HybridEQ-1.6.13-x64.msi");
        assert_eq!((msi.platform, msi.arch, msi.kind), (Platform::Windows, Arch::X64, Kind::Msi));
        let arm = c("HybridEQ-1.6.13-windows-arm64.zip");
        assert_eq!((arm.platform, arm.arch, arm.kind), (Platform::Windows, Arch::Arm64, Kind::Zip));
        assert_eq!(c("OpenPreamp-1.1.2-windows-x86_64.zip").arch, Arch::X64);
        assert_eq!(c("BlueChannel-1.0.0-windows-x64-setup.exe").kind, Kind::SetupExe);
        assert_eq!(c("TubeChannel-1.2.3-win.exe").platform, Platform::Windows);
    }

    #[test]
    fn linux_and_checksums_and_sources() {
        assert_eq!(c("HybridEQ-1.6.13-linux-x86_64.tar.gz").platform, Platform::Linux);
        assert_eq!(c("HybridEQ-1.6.13-linux-x86_64.tar.gz").kind, Kind::TarGz);
        assert_eq!(c("TubeChannel-1.2.3.sha256").kind, Kind::Checksum);
        assert_eq!(c("OpenPreamp-1.1.2-SHA256SUMS.txt").kind, Kind::Checksum);
        assert_eq!(c("TubeChannel-1.2.3-SHA256SUMS").kind, Kind::Checksum);
        assert_eq!(c("BlueChannel-1.0.0-ngspice-source.tar.gz").kind, Kind::Source);
        assert_eq!(c("OpenPreamp-1.1.2-User-Manual.pdf").kind, Kind::Manual);
        assert_eq!(c("OpenPreamp-1.1.2-Validation.json").kind, Kind::Other);
    }
}
