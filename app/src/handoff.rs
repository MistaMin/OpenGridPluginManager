//! Hands a verified download to the operating system. Installers open in their own program, which
//! asks the user to approve them. The app never runs an installer silently and never asks for a
//! password. Commands are built as plain data first, so tests can check them without running them.

use crate::model::Machine;
use ogpm_manifest::{Kind, Platform};
use std::path::Path;
use std::process::Command as Process;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub program: String,
    pub args: Vec<String>,
}

impl Command {
    pub fn display(&self) -> String {
        std::iter::once(self.program.as_str()).chain(self.args.iter().map(|a| a.as_str())).collect::<Vec<_>>().join(" ")
    }
}

/// How to open a verified installer on `machine`. None for kinds that are not installers (a zip
/// is shown in its folder instead; see [`reveal`]).
pub fn open_installer(path: &Path, kind: Kind, machine: Machine) -> Option<Command> {
    let p = path.to_string_lossy().to_string();
    match (machine.platform, kind) {
        (Platform::MacOs, Kind::Pkg) | (Platform::MacOs, Kind::Dmg) => Some(Command { program: "/usr/bin/open".into(), args: vec![p] }),
        (Platform::Windows, Kind::Msi) => Some(Command { program: "msiexec".into(), args: vec!["/i".into(), p] }),
        (Platform::Windows, Kind::SetupExe) => Some(Command { program: p, args: vec![] }),
        _ => None,
    }
}

/// Shows the file in Finder or Explorer.
pub fn reveal(path: &Path, machine: Machine) -> Command {
    let p = path.to_string_lossy().to_string();
    match machine.platform {
        Platform::MacOs => Command { program: "/usr/bin/open".into(), args: vec!["-R".into(), p] },
        Platform::Windows => Command { program: "explorer".into(), args: vec![format!("/select,{p}")] },
        Platform::Linux | Platform::Any => {
            let dir = path.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_else(|| ".".into());
            Command { program: "xdg-open".into(), args: vec![dir] }
        }
    }
}

/// Starts `command` and returns at once. The program's own window takes over from here.
pub fn start(command: &Command) -> Result<(), String> {
    Process::new(&command.program).args(&command.args).spawn().map(|_| ()).map_err(|e| format!("could not start {}: {e}", command.program))
}

/// Dry run: the command is printed instead of started. Set by `--dry-run` or `OGPM_DRY_RUN=1`.
pub fn run(command: &Command, dry_run: bool) -> Result<String, String> {
    if dry_run {
        return Ok(format!("(dry run) {}", command.display()));
    }
    start(command).map(|_| format!("Started {}", command.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const MAC: Machine = Machine { platform: Platform::MacOs, cpu: ogpm_manifest::Arch::Arm64, os: [15, 7, 5] };
    const WIN: Machine = Machine { platform: Platform::Windows, cpu: ogpm_manifest::Arch::X64, os: [10, 0, 0] };

    #[test]
    fn mac_installers_open_with_open() {
        let p = PathBuf::from("/d/HybridEQ-Installer.pkg");
        assert_eq!(open_installer(&p, Kind::Pkg, MAC).unwrap().display(), "/usr/bin/open /d/HybridEQ-Installer.pkg");
        assert!(open_installer(&p, Kind::Zip, MAC).is_none());
    }

    #[test]
    fn windows_msi_runs_through_msiexec_and_exe_runs_directly() {
        let msi = PathBuf::from(r"C:\d\HybridEQ.msi");
        let c = open_installer(&msi, Kind::Msi, WIN).unwrap();
        assert_eq!((c.program.as_str(), c.args[0].as_str()), ("msiexec", "/i"));
        let exe = PathBuf::from(r"C:\d\Setup.exe");
        assert_eq!(open_installer(&exe, Kind::SetupExe, WIN).unwrap(), Command { program: r"C:\d\Setup.exe".into(), args: vec![] });
    }

    #[test]
    fn reveal_selects_the_file_on_each_system() {
        let p = PathBuf::from("/d/x.zip");
        assert_eq!(reveal(&p, MAC).args, vec!["-R".to_string(), "/d/x.zip".to_string()]);
        let w = PathBuf::from(r"C:\d\x.zip");
        assert_eq!(reveal(&w, WIN).args, vec![r"/select,C:\d\x.zip".to_string()]);
    }

    #[test]
    fn dry_run_prints_and_starts_nothing() {
        let c = Command { program: "/usr/bin/open".into(), args: vec!["/d/x.pkg".into()] };
        assert_eq!(run(&c, true).unwrap(), "(dry run) /usr/bin/open /d/x.pkg");
    }
}
