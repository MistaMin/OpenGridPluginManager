//! Installs a verified bundle archive into the system plugin folders.
//!
//! The archive's root mirrors the install location (`Library/...` on macOS, `Common Files/...`
//! under Program Files on Windows). Installing unpacks it into a staging folder, then runs a small
//! script as an administrator: the old copy of each bundle is removed, the new one is copied in,
//! and the audio unit registrar is restarted on macOS. The administrator prompt is the system's
//! own dialog, so the app never sees a password.
//!
//! The script is plain text, built from the archive's install list, and it is tested by running it
//! against a temporary root with no elevation.

use ogpm_manifest::{InstallEntry, Platform};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command as Process;

/// Unpacks `archive` into `dest`. Entries that would leave `dest` (absolute paths, `..`) are refused.
pub fn extract(archive: &Path, dest: &Path) -> Result<(), String> {
    let file = fs::File::open(archive).map_err(|e| format!("cannot open {}: {e}", archive.display()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("{} is not a zip: {e}", archive.display()))?;
    if dest.exists() {
        fs::remove_dir_all(dest).map_err(|e| format!("cannot clear {}: {e}", dest.display()))?;
    }
    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    let mut links = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = entry.enclosed_name() else {
            return Err(format!("archive entry {:?} leaves the archive folder", entry.name()));
        };
        let out = dest.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        if entry.unix_mode().is_some_and(|mode| mode & 0o170000 == 0o120000) {
            #[cfg(unix)]
            {
                use std::io::Read;
                let mut target = String::new();
                entry.read_to_string(&mut target).map_err(|e| e.to_string())?;
                let target = PathBuf::from(target);
                if target.is_absolute() {
                    return Err("archive symlink has an absolute target".into());
                }
                links.push((out, target));
                continue;
            }
            #[cfg(not(unix))]
            return Err("symbolic links are not supported in Windows plug-in archives".into());
        }
        let mut f = fs::File::create(&out).map_err(|e| format!("cannot write {}: {e}", out.display()))?;
        io::copy(&mut entry, &mut f).map_err(|e| e.to_string())?;
        drop(f);
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            // Keep the executable bit: plugin binaries must stay runnable.
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&out, fs::Permissions::from_mode(mode & 0o777)).map_err(|e| e.to_string())?;
        }
    }
    #[cfg(unix)]
    {
        // Create links after regular files, so extraction cannot write through a link.
        // Signed AAX bundles use a relative link to their PACE signature.
        let base = fs::canonicalize(dest).map_err(|e| e.to_string())?;
        for (out, target) in &links {
            let parent = fs::canonicalize(out.parent().unwrap()).map_err(|e| e.to_string())?;
            if !parent.starts_with(&base) {
                return Err("archive symlink parent leaves the staging folder".into());
            }
            std::os::unix::fs::symlink(target, out).map_err(|e| e.to_string())?;
        }
        for (out, _) in &links {
            let target = fs::canonicalize(out).map_err(|e| e.to_string())?;
            if !target.starts_with(&base) {
                return Err("archive symlink target leaves the staging folder".into());
            }
        }
    }
    Ok(())
}

/// One bundle to install: the staged copy and where it goes under the install root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    pub format: String,
    pub source: PathBuf,
    pub dest: PathBuf,
}

/// Maps the install list onto the staged folder and the install root. Fails if the archive is
/// missing a bundle its own list names.
pub fn plan(staging: &Path, installs: &[InstallEntry], root: &Path) -> Result<Vec<Copy>, String> {
    installs
        .iter()
        .map(|i| {
            let rel = Path::new(&i.path);
            let source = staging.join(rel);
            if !source.exists() {
                return Err(format!("archive has no {} (listed as {})", i.path, i.format));
            }
            Ok(Copy { format: i.format.clone(), source, dest: root.join(rel) })
        })
        .collect()
}

/// The top-level folders in the staged archive, which are merged into the install root.
pub fn top_level(staging: &Path) -> Result<Vec<String>, String> {
    let mut names: Vec<String> = fs::read_dir(staging)
        .map_err(|e| format!("cannot read {}: {e}", staging.display()))?
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    Ok(names)
}

/// The system folder that installs go under, for the platform this build runs on.
pub fn system_root(platform: Platform) -> PathBuf {
    match platform {
        Platform::Windows => PathBuf::from(std::env::var_os("PROGRAMFILES").unwrap_or_else(|| "C:\\Program Files".into())),
        _ => PathBuf::from("/"),
    }
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// A path rendered for a POSIX shell script: always forward slashes. The script only ever runs on
/// macOS, but it is composed wherever the tests run, and on Windows `Path::join` inserts `\`.
fn sh_path(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// The macOS install script. `system` is true for the real system root: the staged files become
/// root-owned, and the audio unit registrar restarts so hosts see the new unit. Test roots pass false.
pub fn mac_script(staging: &Path, copies: &[Copy], roots: &[String], root: &Path, system: bool) -> String {
    let mut s = String::from("#!/bin/sh\nset -e\n");
    for c in copies {
        s.push_str(&format!("rm -rf {}\n", sh_quote(&sh_path(&c.dest))));
    }
    for top in roots {
        let from = staging.join(top);
        let to = root.join(top);
        // ditto keeps the owner and mode it finds, so on the system root the staged files become root-owned first.
        if system {
            s.push_str(&format!("chown -R root:wheel {}\n", sh_quote(&sh_path(&from))));
        }
        s.push_str(&format!("mkdir -p {}\n", sh_quote(&sh_path(&to))));
        s.push_str(&format!("ditto {} {}\n", sh_quote(&sh_path(&from)), sh_quote(&sh_path(&to))));
    }
    if system {
        // The staged files are root-owned now, so only root can clear them. Leaving them would make
        // the next install of this release fail with "Permission denied".
        s.push_str(&format!("rm -rf {}\n", sh_quote(&sh_path(staging))));
        s.push_str("/usr/bin/killall -9 AudioComponentRegistrar 2>/dev/null || true\n");
    }
    s
}

/// The Windows install script, run elevated. Removes each old module, then copies the staged
/// folders into the install root.
pub fn windows_script(staging: &Path, copies: &[Copy], roots: &[String], root: &Path) -> String {
    // Windows PowerShell 5.1 otherwise reads non-ASCII cache paths as ANSI.
    let mut s = String::from("\u{feff}$ErrorActionPreference = 'Stop'\n");
    for c in copies {
        s.push_str(&format!("Remove-Item -LiteralPath {} -Recurse -Force -ErrorAction SilentlyContinue\n", ps_quote(&c.dest.to_string_lossy())));
    }
    for top in roots {
        let from = staging.join(top);
        s.push_str(&format!(
            "New-Item -ItemType Directory -Force -Path {} | Out-Null\n",
            ps_quote(&root.to_string_lossy())
        ));
        s.push_str(&format!("Copy-Item -LiteralPath {} -Destination {} -Recurse -Force\n", ps_quote(&from.to_string_lossy()), ps_quote(&root.to_string_lossy())));
    }
    s
}

/// AppleScript that runs `script` with administrator rights through the system dialog.
pub fn mac_elevated_command(script: &Path) -> (String, Vec<String>) {
    let shell = format!("/bin/sh {}", sh_quote(&script.to_string_lossy()));
    let escaped = shell.replace('\\', "\\\\").replace('"', "\\\"");
    (
        "/usr/bin/osascript".into(),
        vec!["-e".into(), format!("do shell script \"{escaped}\" with administrator privileges")],
    )
}

/// The macOS script that runs a signed pkg. The pkg removes older versions itself (its preinstall
/// step), then installs into the system folders under /Library.
pub fn mac_pkg_script(pkg: &Path, target: &Path) -> String {
    format!(
        "#!/bin/sh\nset -e\n/usr/sbin/installer -pkg {} -target {}\n",
        sh_quote(&pkg.to_string_lossy()),
        sh_quote(&target.to_string_lossy())
    )
}

/// PowerShell that starts `script` elevated (UAC prompt) and waits for it to finish.
pub fn windows_elevated_command(script: &Path) -> (String, Vec<String>) {
    // Start-Process joins ArgumentList into a command line. Preserve the inner
    // double quotes so -File receives one path even when the cache contains spaces.
    let script_arg = format!("\"{}\"", script.to_string_lossy());
    let body = format!(
        "$p = Start-Process -FilePath powershell -Verb RunAs -Wait -PassThru -ArgumentList @('-NoProfile','-ExecutionPolicy','Bypass','-File',{}); exit $p.ExitCode",
        ps_quote(&script_arg)
    );
    ("powershell".into(), vec!["-NoProfile".into(), "-Command".into(), body])
}

/// Runs the script with elevation on the platform, or directly when `elevate` is false (tests).
/// Returns the process output on failure.
pub fn run(platform: Platform, script: &Path, elevate: bool) -> Result<(), String> {
    let (program, args) = match (platform, elevate) {
        (Platform::MacOs, true) => mac_elevated_command(script),
        (Platform::Windows, true) => windows_elevated_command(script),
        (Platform::Windows, false) => ("powershell".into(), vec!["-NoProfile".into(), "-ExecutionPolicy".into(), "Bypass".into(), "-File".into(), script.to_string_lossy().to_string()]),
        _ => ("/bin/sh".into(), vec![script.to_string_lossy().to_string()]),
    };
    let out = Process::new(&program).args(&args).output().map_err(|e| format!("could not run {program}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if msg.is_empty() { format!("install did not finish (exit {})", out.status) } else { msg })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[cfg(unix)]
    #[test]
    fn extraction_preserves_internal_signing_links_and_refuses_external_targets() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("linked.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        zip.start_file("Contents/signature.dsig", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b"signed data").unwrap();
        zip.add_symlink("Contents/Resources/codesign.dsig", "../signature.dsig", zip::write::SimpleFileOptions::default()).unwrap();
        zip.finish().unwrap();
        let staged = dir.path().join("staged");
        extract(&archive, &staged).unwrap();
        let link = staged.join("Contents/Resources/codesign.dsig");
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(fs::read(&link).unwrap(), b"signed data");

        let external = dir.path().join("outside.txt");
        fs::write(&external, b"untouched").unwrap();
        let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        zip.add_symlink("escape", "../outside.txt", zip::write::SimpleFileOptions::default()).unwrap();
        zip.finish().unwrap();
        assert!(extract(&archive, &staged).is_err());
        assert_eq!(fs::read(&external).unwrap(), b"untouched");
    }

    fn write_zip(path: &Path, files: &[(&str, &str)]) {
        let file = fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, body) in files {
            zip.start_file(*name, opts).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    fn entry(format: &str, path: &str) -> InstallEntry {
        InstallEntry { format: format.into(), path: path.into() }
    }

    #[test]
    fn extracts_the_tree_and_refuses_escaping_paths() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("a.zip");
        write_zip(&zip_path, &[("Library/Audio/Plug-Ins/VST3/X.vst3/Contents/Info.plist", "plist")]);
        let out = dir.path().join("staged");
        extract(&zip_path, &out).unwrap();
        assert!(out.join("Library/Audio/Plug-Ins/VST3/X.vst3/Contents/Info.plist").exists());

        let evil = dir.path().join("evil.zip");
        write_zip(&evil, &[("../escape.txt", "x")]);
        assert!(extract(&evil, &dir.path().join("e")).is_err());
        assert!(!dir.path().join("escape.txt").exists());
    }

    #[test]
    fn plan_maps_each_listed_bundle_and_rejects_missing_ones() {
        let dir = tempfile::tempdir().unwrap();
        let staged = dir.path().join("staged");
        fs::create_dir_all(staged.join("Library/Audio/Plug-Ins/CLAP")).unwrap();
        fs::write(staged.join("Library/Audio/Plug-Ins/CLAP/X.clap"), "c").unwrap();
        let root = dir.path().join("root");
        let ok = plan(&staged, &[entry("clap", "Library/Audio/Plug-Ins/CLAP/X.clap")], &root).unwrap();
        assert_eq!(ok[0].dest, root.join("Library/Audio/Plug-Ins/CLAP/X.clap"));
        assert!(plan(&staged, &[entry("vst3", "Library/Audio/Plug-Ins/VST3/Y.vst3")], &root).is_err());
    }

    #[test]
    fn quoting_survives_spaces_and_quotes() {
        assert_eq!(sh_quote("/a b/it's"), "'/a b/it'\\''s'");
        assert_eq!(ps_quote("C:\\a b\\it's"), "'C:\\a b\\it''s'");
    }

    #[test]
    fn windows_script_preserves_unicode_paths_for_legacy_powershell() {
        let script = windows_script(
            Path::new("C:\\Users\\Renée\\OpenGrid Plugin Manager\\staged"),
            &[],
            &["Common Files".into()],
            Path::new("C:\\Program Files"),
        );
        assert!(script.as_bytes().starts_with(&[0xef, 0xbb, 0xbf]));
        assert!(script.contains("C:\\Users\\Renée\\OpenGrid Plugin Manager\\staged"));
    }

    #[test]
    fn mac_script_removes_then_merges_and_only_restarts_audio_on_the_real_root() {
        let staged = Path::new("/stage");
        let copies = vec![Copy { format: "vst3".into(), source: staged.join("Library/VST3/X.vst3"), dest: PathBuf::from("/r/Library/VST3/X.vst3") }];
        let s = mac_script(staged, &copies, &["Library".into()], Path::new("/r"), false);
        assert!(s.contains("rm -rf '/r/Library/VST3/X.vst3'"));
        assert!(s.contains("ditto '/stage/Library' '/r/Library'"));
        assert!(!s.contains("chown"), "test roots are not chowned");
        assert!(mac_script(staged, &copies, &["Library".into()], Path::new("/"), true).contains("chown -R root:wheel '/stage/Library'"));
        assert!(!s.contains("killall"));
        assert!(mac_script(staged, &copies, &["Library".into()], Path::new("/"), true).contains("AudioComponentRegistrar"));
        // The real run clears its own root-owned staging folder; a test root leaves it for the caller.
        assert!(mac_script(staged, &copies, &["Library".into()], Path::new("/"), true).contains("rm -rf '/stage'\n"));
        assert!(!s.contains("rm -rf '/stage'"));
    }

    #[test]
    fn the_pkg_script_runs_the_system_installer_with_a_quoted_path() {
        let s = mac_pkg_script(Path::new("/Users/a b/it's/X.pkg"), Path::new("/"));
        assert!(s.starts_with("#!/bin/sh\nset -e\n"));
        assert!(s.contains("/usr/sbin/installer -pkg '/Users/a b/it'\\''s/X.pkg' -target '/'"), "{s}");
    }

    #[test]
    fn elevated_commands_pass_the_script_path_intact() {
        let (prog, args) = mac_elevated_command(Path::new("/tmp/it's \"here\"/install.sh"));
        assert_eq!(prog, "/usr/bin/osascript");
        assert!(args[1].starts_with("do shell script \"/bin/sh '/tmp/it'\\\\''s \\\"here\\\"/install.sh'\" with administrator privileges"), "{}", args[1]);
        let (prog, args) = windows_elevated_command(Path::new("C:\\temp\\it's\\install.ps1"));
        assert_eq!(prog, "powershell");
        assert!(args[2].contains("'\"C:\\temp\\it''s\\install.ps1\"'"));
    }

    /// The real script, run against a temporary root: an old copy is replaced, a file that is not in
    /// the archive stays, and the new copy is complete.
    #[cfg(unix)]
    #[test]
    fn extraction_keeps_the_executable_bit() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("exec.zip");
        let file = fs::File::create(&archive).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        zip.start_file("Library/Audio/Plug-Ins/VST3/X.vst3/Contents/MacOS/X", zip::write::SimpleFileOptions::default().unix_permissions(0o755)).unwrap();
        zip.write_all(b"#!/bin/sh\n").unwrap();
        zip.finish().unwrap();
        let out = dir.path().join("out");
        extract(&archive, &out).unwrap();
        let mode = fs::metadata(out.join("Library/Audio/Plug-Ins/VST3/X.vst3/Contents/MacOS/X")).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111, "executable bits kept");
    }

    #[cfg(unix)]
    #[test]
    fn the_mac_script_replaces_an_old_bundle_in_a_test_root() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("bundles.zip");
        write_zip(&archive, &[
            ("Library/Audio/Plug-Ins/VST3/X.vst3/Contents/MacOS/X", "new"),
            ("Library/Application Support/X/Licenses/LICENSE.txt", "mit"),
        ]);
        let staging = dir.path().join("staging");
        extract(&archive, &staging).unwrap();
        let root = dir.path().join("root");
        let old = root.join("Library/Audio/Plug-Ins/VST3/X.vst3/Contents/MacOS");
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("X"), "old").unwrap();
        fs::write(old.join("stale.txt"), "gone after install").unwrap();
        let other = root.join("Library/Audio/Plug-Ins/VST3/Other.vst3");
        fs::create_dir_all(&other).unwrap();

        let installs = vec![entry("vst3", "Library/Audio/Plug-Ins/VST3/X.vst3")];
        let copies = plan(&staging, &installs, &root).unwrap();
        let tops = top_level(&staging).unwrap();
        let script_path = dir.path().join("install.sh");
        fs::write(&script_path, mac_script(&staging, &copies, &tops, &root, false)).unwrap();
        run(Platform::MacOs, &script_path, false).unwrap();

        assert_eq!(fs::read_to_string(root.join("Library/Audio/Plug-Ins/VST3/X.vst3/Contents/MacOS/X")).unwrap(), "new");
        assert!(!root.join("Library/Audio/Plug-Ins/VST3/X.vst3/Contents/MacOS/stale.txt").exists(), "old copy removed");
        assert!(other.exists(), "other plugins are untouched");
        assert!(root.join("Library/Application Support/X/Licenses/LICENSE.txt").exists(), "resources installed");
    }
}


/// Script that removes the given bundle folders. On the system root it also restarts the audio unit
/// registrar, so hosts drop the removed units. Test roots pass system = false.
pub fn removal_script(platform: Platform, paths: &[PathBuf], system: bool) -> String {
    match platform {
        Platform::Windows => {
            let mut s = String::from("\u{feff}$ErrorActionPreference = 'Stop'\n");
            for p in paths {
                s.push_str(&format!("Remove-Item -LiteralPath {} -Recurse -Force -ErrorAction SilentlyContinue\n", ps_quote(&p.to_string_lossy())));
            }
            s
        }
        _ => {
            let mut s = String::from("#!/bin/sh\nset -e\n");
            for p in paths {
                s.push_str(&format!("rm -rf {}\n", sh_quote(&p.to_string_lossy())));
            }
            if system {
                s.push_str("/usr/bin/killall -9 AudioComponentRegistrar 2>/dev/null || true\n");
            }
            s
        }
    }
}

#[cfg(test)]
mod removal_tests {
    use super::*;

    #[test]
    fn removal_lists_only_the_given_paths_and_restarts_audio_only_on_the_system_root() {
        let paths = vec![PathBuf::from("/Library/Audio/Plug-Ins/VST3/HybridEQ.vst3")];
        let s = removal_script(Platform::MacOs, &paths, true);
        assert!(s.contains("rm -rf '/Library/Audio/Plug-Ins/VST3/HybridEQ.vst3'"));
        assert!(s.contains("AudioComponentRegistrar"));
        assert!(!removal_script(Platform::MacOs, &paths, false).contains("killall"));
        assert!(removal_script(Platform::Windows, &paths, true).contains("Remove-Item -LiteralPath"));
    }
}
