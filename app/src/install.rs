//! Installs a verified bundle archive into the plugin folders.
//!
//! The archive's root mirrors the install location (`Library/...` on macOS, `Common Files/...`
//! under Program Files on Windows, `usr/lib/...` on Linux, inside one top folder). Installing
//! unpacks it into a staging folder, then runs a small script: the old copy of each bundle is moved
//! aside, the new one is copied in, the old copies are deleted only once every copy succeeded (and
//! put back if one failed), and the audio unit registrar is restarted on macOS. On macOS and Windows
//! the script runs as an administrator through the system's own dialog, so the app never sees a
//! password. On Linux it installs for the user (`~/.vst3`, `~/.clap`, `~/.lv2`) and needs none.
//!
//! The script is plain text, built from the archive's install list, and it is tested by running it
//! against a temporary root with no elevation.

use ogpm_manifest::{InstallEntry, Platform};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command as Process;

/// Unpacks `archive` (a zip, or a .tar.gz on Linux) into `dest`. Entries that would leave `dest`
/// (absolute paths, `..`) are refused.
pub fn extract(archive: &Path, dest: &Path) -> Result<(), String> {
    let name = archive.to_string_lossy().to_ascii_lowercase();
    if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        return extract_tar(archive, dest);
    }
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

/// Unpacks a .tar.gz with the system's tar, after reading its listing: entries with an absolute
/// path or `..`, and links of any kind, are refused before anything is written.
fn extract_tar(archive: &Path, dest: &Path) -> Result<(), String> {
    let tar = |args: &[&str]| -> Result<String, String> {
        let out = Process::new("tar").args(args).arg(archive).output().map_err(|e| format!("could not run tar: {e}"))?;
        if !out.status.success() {
            return Err(format!("{} is not a readable .tar.gz: {}", archive.display(), String::from_utf8_lossy(&out.stderr).trim()));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    for entry in tar(&["-tzf"])?.lines() {
        if entry.starts_with('/') || entry.split('/').any(|part| part == "..") {
            return Err(format!("archive entry {entry:?} leaves the archive folder"));
        }
    }
    if tar(&["-tvzf"])?.lines().any(|line| line.starts_with('l') || line.starts_with('h')) {
        return Err("links are not allowed in Linux plug-in archives".into());
    }
    if dest.exists() {
        fs::remove_dir_all(dest).map_err(|e| format!("cannot clear {}: {e}", dest.display()))?;
    }
    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let out = Process::new("tar").arg("-xzf").arg(archive).arg("-C").arg(dest).output().map_err(|e| format!("could not run tar: {e}"))?;
    if !out.status.success() {
        return Err(format!("could not unpack {}: {}", archive.display(), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(())
}

/// One bundle to install: the staged copy and where it goes under the install root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    pub source: PathBuf,
    pub dest: PathBuf,
}

/// The plug-in folders, under the install root, that a manifest may name a bundle in. The install
/// script deletes each listed path as an administrator, so nothing else may be listed.
const PLUGIN_DIRS: &[&str] = &[
    "Library/Audio/Plug-Ins/VST3",
    "Library/Audio/Plug-Ins/VST",
    "Library/Audio/Plug-Ins/Components",
    "Library/Audio/Plug-Ins/CLAP",
    "Library/Audio/Plug-Ins/LV2",
    "Library/Application Support/Avid/Audio/Plug-Ins",
    "Common Files/VST3",
    "Common Files/CLAP",
    "Common Files/LV2",
    "Common Files/Avid/Audio/Plug-Ins",
    "usr/lib/vst3",
    "usr/lib/clap",
    "usr/lib/lv2",
];

/// Where a listed bundle goes under the install root. Linux archives lay bundles out as a system
/// package would (`usr/lib/vst3/X.vst3`); the manager installs them for the user instead
/// (`~/.vst3/X.vst3`), where every Linux host looks and no password is needed.
fn dest_of(path: &str) -> String {
    match path.strip_prefix("usr/lib/") {
        Some(rest) => format!(".{rest}"),
        None => path.to_string(),
    }
}

/// Where the listed paths start in an unpacked archive: its root, or else the one folder it holds
/// (Linux archives wrap everything in `<name>-<version>-linux-<arch>/`).
pub fn archive_root(staging: &Path, installs: &[InstallEntry]) -> PathBuf {
    if installs.iter().all(|i| staging.join(&i.path).exists()) {
        return staging.to_path_buf();
    }
    let entries: Vec<PathBuf> = fs::read_dir(staging).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    match entries.as_slice() {
        [only] if only.is_dir() => only.clone(),
        _ => staging.to_path_buf(),
    }
}

/// True when `path` is one bundle directly inside a plug-in folder: relative, no `.` or `..`, no
/// drive letter.
fn is_plugin_path(path: &str) -> bool {
    let parts: Vec<&str> = path.split(['/', '\\']).collect();
    let Some((_, dir)) = parts.split_last() else { return false };
    parts.iter().all(|p| !p.is_empty() && *p != "." && *p != ".." && !p.contains(':'))
        && PLUGIN_DIRS.iter().any(|d| d.split('/').eq(dir.iter().copied()))
}

/// Maps the install list onto the staged folder and the install root. Fails if a listed path is
/// not a bundle in a plug-in folder, or if the archive is missing a bundle its own list names.
pub fn plan(staging: &Path, installs: &[InstallEntry], root: &Path) -> Result<Vec<Copy>, String> {
    installs
        .iter()
        .map(|i| {
            if !is_plugin_path(&i.path) {
                return Err(format!("refusing to install {} ({}): not a bundle in a plug-in folder", i.path, i.format));
            }
            let rel = Path::new(&i.path);
            let source = staging.join(rel);
            if !source.exists() {
                return Err(format!("archive has no {} (listed as {})", i.path, i.format));
            }
            Ok(Copy { source, dest: root.join(dest_of(&i.path)) })
        })
        .collect()
}

/// Where an old copy waits until the new one is in place.
fn backup_of(dest: &Path) -> PathBuf {
    let mut name = dest.as_os_str().to_os_string();
    name.push(".ogpm-old");
    PathBuf::from(name)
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

/// The folder that installs go under, for the platform this build runs on: the system's, or on
/// Linux the user's home.
pub fn system_root(platform: Platform) -> PathBuf {
    match platform {
        Platform::Windows => PathBuf::from(std::env::var_os("PROGRAMFILES").unwrap_or_else(|| "C:\\Program Files".into())),
        Platform::Linux => std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into()),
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

/// A POSIX script that moves each old bundle aside, runs `copy`, then deletes the old bundles, or
/// puts them back if anything in `copy` failed.
fn guarded(copies: &[Copy], copy: &str) -> String {
    let pairs: Vec<(String, String)> = copies.iter().map(|c| (sh_quote(&sh_path(&c.dest)), sh_quote(&sh_path(&backup_of(&c.dest))))).collect();
    let mut s = String::from("#!/bin/sh\nset -e\n");
    for (_, old) in &pairs {
        s.push_str(&format!("rm -rf {old}\n"));
    }
    // Until every new copy is in, a failure puts each old copy back in place.
    s.push_str("restore() {\n");
    for (dest, old) in &pairs {
        s.push_str(&format!("  if [ -e {old} ] || [ -L {old} ]; then rm -rf {dest}; mv {old} {dest}; fi\n"));
    }
    s.push_str("}\ntrap restore EXIT\n");
    for (dest, old) in &pairs {
        s.push_str(&format!("if [ -e {dest} ] || [ -L {dest} ]; then mv {dest} {old}; fi\n"));
    }
    s.push_str(copy);
    s.push_str("trap - EXIT\n");
    for (_, old) in &pairs {
        s.push_str(&format!("rm -rf {old} || true\n"));
    }
    s
}

/// The macOS install script. `system` is true for the real system root: the staged files become
/// root-owned, and the audio unit registrar restarts so hosts see the new unit. Test roots pass false.
pub fn mac_script(staging: &Path, copies: &[Copy], roots: &[String], root: &Path, system: bool) -> String {
    let mut copy = String::new();
    for top in roots {
        let from = staging.join(top);
        let to = root.join(top);
        // ditto keeps the owner and mode it finds, so on the system root the staged files become root-owned first.
        if system {
            copy.push_str(&format!("chown -R root:wheel {}\n", sh_quote(&sh_path(&from))));
        }
        copy.push_str(&format!("mkdir -p {}\n", sh_quote(&sh_path(&to))));
        copy.push_str(&format!("ditto {} {}\n", sh_quote(&sh_path(&from)), sh_quote(&sh_path(&to))));
    }
    let mut s = guarded(copies, &copy);
    if system {
        // The staged files are root-owned now, so only root can clear them. Leaving them would make
        // the next install of this release fail with "Permission denied".
        s.push_str(&format!("rm -rf {}\n", sh_quote(&sh_path(staging))));
        s.push_str("/usr/bin/killall -9 AudioComponentRegistrar 2>/dev/null || true\n");
    }
    s
}

/// The Linux install script, run as the user: copies only the listed bundles (not the archive's
/// documents) into the user's plug-in folders.
pub fn linux_script(copies: &[Copy]) -> String {
    let mut copy = String::new();
    for c in copies {
        if let Some(parent) = c.dest.parent() {
            copy.push_str(&format!("mkdir -p {}\n", sh_quote(&sh_path(parent))));
        }
        copy.push_str(&format!("cp -R {} {}\n", sh_quote(&sh_path(&c.source)), sh_quote(&sh_path(&c.dest))));
    }
    guarded(copies, &copy)
}

/// The Windows install script, run elevated. Moves each old module aside, copies the staged
/// folders into the install root, then deletes the old modules, or puts them back if a copy failed.
pub fn windows_script(staging: &Path, copies: &[Copy], roots: &[String], root: &Path) -> String {
    let pairs: Vec<(String, String)> = copies.iter().map(|c| (ps_quote(&c.dest.to_string_lossy()), ps_quote(&backup_of(&c.dest).to_string_lossy()))).collect();
    // Windows PowerShell 5.1 otherwise reads non-ASCII cache paths as ANSI.
    let mut s = String::from("\u{feff}$ErrorActionPreference = 'Stop'\n");
    for (_, old) in &pairs {
        s.push_str(&format!("if (Test-Path -LiteralPath {old}) {{ Remove-Item -LiteralPath {old} -Recurse -Force }}\n"));
    }
    s.push_str("try {\n");
    for (dest, old) in &pairs {
        s.push_str(&format!("  if (Test-Path -LiteralPath {dest}) {{ Move-Item -LiteralPath {dest} -Destination {old} }}\n"));
    }
    for top in roots {
        let from = staging.join(top);
        s.push_str(&format!("  New-Item -ItemType Directory -Force -Path {} | Out-Null\n", ps_quote(&root.to_string_lossy())));
        s.push_str(&format!("  Copy-Item -LiteralPath {} -Destination {} -Recurse -Force\n", ps_quote(&from.to_string_lossy()), ps_quote(&root.to_string_lossy())));
    }
    s.push_str("} catch {\n");
    for (dest, old) in &pairs {
        s.push_str(&format!(
            "  if (Test-Path -LiteralPath {old}) {{ if (Test-Path -LiteralPath {dest}) {{ Remove-Item -LiteralPath {dest} -Recurse -Force }}; Move-Item -LiteralPath {old} -Destination {dest} }}\n"
        ));
    }
    s.push_str("  throw\n}\n");
    // A host may still hold the old module open; it is only a leftover then, not a failed install.
    for (_, old) in &pairs {
        s.push_str(&format!("Remove-Item -LiteralPath {old} -Recurse -Force -ErrorAction SilentlyContinue\n"));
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
        // The desktop's own password dialog (polkit), for bundles in the system folders.
        (Platform::Linux, true) => ("pkexec".into(), vec!["/bin/sh".into(), script.to_string_lossy().to_string()]),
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
    fn plan_refuses_paths_outside_the_plug_in_folders_before_any_script_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let staged = dir.path().join("staged");
        fs::create_dir_all(staged.join("Library/Audio/Plug-Ins/VST3/X.vst3")).unwrap();
        fs::create_dir_all(staged.join("Applications")).unwrap();
        let root = Path::new("/");
        for hostile in [
            "/Applications",
            "Applications",
            "../Applications",
            "Library/Audio/Plug-Ins/VST3/../../../../Applications",
            "Library/Audio/Plug-Ins/VST3/./X.vst3",
            "Library/Audio/Plug-Ins/VST3",
            "Library/Audio/Plug-Ins/VST3/",
            "Library/Audio/Plug-Ins/VST3//X.vst3",
            "Library/Audio/Plug-Ins/VST3/X.vst3/Contents",
            "Library/Preferences/X.plist",
            "C:\\Windows",
            "Common Files\\..\\..\\Windows",
            "Common Files/VST3/C:X.vst3",
        ] {
            assert!(plan(&staged, &[entry("vst3", hostile)], root).is_err(), "{hostile} must be refused");
        }
        assert!(plan(&staged, &[entry("vst3", "Library/Audio/Plug-Ins/VST3/X.vst3")], root).is_ok());
        assert!(is_plugin_path("Common Files\\VST3\\X.vst3"));
        assert!(is_plugin_path("Library/Application Support/Avid/Audio/Plug-Ins/X.aaxplugin"));
    }

    #[test]
    fn windows_scripts_fail_on_a_bundle_they_cannot_remove() {
        let paths = vec![PathBuf::from("C:\\Program Files\\Common Files\\VST3\\X.vst3")];
        let s = removal_script(Platform::Windows, &paths, true);
        assert!(!s.contains("SilentlyContinue"), "{s}");
        assert!(s.contains("if (Test-Path -LiteralPath 'C:\\Program Files\\Common Files\\VST3\\X.vst3') { Remove-Item -LiteralPath 'C:\\Program Files\\Common Files\\VST3\\X.vst3' -Recurse -Force -ErrorAction Stop }"), "{s}");

        let copies = vec![Copy { source: PathBuf::from("C:\\s\\Common Files\\VST3\\X.vst3"), dest: paths[0].clone() }];
        let s = windows_script(Path::new("C:\\s"), &copies, &["Common Files".into()], Path::new("C:\\Program Files"));
        let moved = s.find("Move-Item -LiteralPath 'C:\\Program Files\\Common Files\\VST3\\X.vst3' -Destination").expect("old copy moved aside");
        let copied = s.find("Copy-Item").unwrap();
        let restored = s.find("} catch {").unwrap();
        assert!(moved < copied && copied < restored, "{s}");
        assert!(s[restored..].contains("throw"), "a failed copy still fails the script");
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
        let copies = vec![Copy { source: staged.join("Library/VST3/X.vst3"), dest: PathBuf::from("/r/Library/VST3/X.vst3") }];
        let s = mac_script(staged, &copies, &["Library".into()], Path::new("/r"), false);
        assert!(s.contains("then mv '/r/Library/VST3/X.vst3' '/r/Library/VST3/X.vst3.ogpm-old'; fi"), "{s}");
        assert!(s.contains("rm -rf '/r/Library/VST3/X.vst3.ogpm-old' || true"));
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

    // The macOS script copies with ditto, which only macOS has.
    #[cfg(target_os = "macos")]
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
        assert!(!root.join("Library/Audio/Plug-Ins/VST3/X.vst3.ogpm-old").exists(), "the old copy is deleted once the new one is in");
    }

    /// A copy that fails after the old bundle was moved aside puts the old bundle back.
    // The macOS script copies with ditto, which only macOS has.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_failed_copy_restores_the_old_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("bundles.zip");
        write_zip(&archive, &[("Library/Audio/Plug-Ins/VST3/X.vst3/Contents/MacOS/X", "new")]);
        let staging = dir.path().join("staging");
        extract(&archive, &staging).unwrap();
        let root = dir.path().join("root");
        let old = root.join("Library/Audio/Plug-Ins/VST3/X.vst3/Contents/MacOS");
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("X"), "old").unwrap();

        let copies = plan(&staging, &[entry("vst3", "Library/Audio/Plug-Ins/VST3/X.vst3")], &root).unwrap();
        // "Missing" is not in the staging folder, so its copy fails after the VST3 was replaced.
        let tops = vec!["Library".to_string(), "Missing".to_string()];
        let script_path = dir.path().join("install.sh");
        fs::write(&script_path, mac_script(&staging, &copies, &tops, &root, false)).unwrap();
        assert!(run(Platform::MacOs, &script_path, false).is_err(), "the install reports the failure");

        assert_eq!(fs::read_to_string(old.join("X")).unwrap(), "old", "the working plugin is back");
        assert!(!root.join("Library/Audio/Plug-Ins/VST3/X.vst3.ogpm-old").exists());
    }

    #[cfg(unix)]
    #[test]
    fn removal_fails_when_a_bundle_cannot_be_deleted() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let locked = dir.path().join("VST3");
        fs::create_dir_all(locked.join("X.vst3")).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
        let script_path = dir.path().join("remove.sh");
        fs::write(&script_path, removal_script(Platform::MacOs, &[locked.join("X.vst3")], false)).unwrap();
        let result = run(Platform::MacOs, &script_path, false);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(result.is_err(), "a bundle that stays must not read as removed");
        assert!(locked.join("X.vst3").exists());
    }

    /// A .tar.gz laid out like the published Linux archives: one top folder, the bundles under
    /// usr/lib, the documents under usr/share.
    #[cfg(unix)]
    fn linux_archive(dir: &Path, marker: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let top = dir.join("src").join("X-1.0.0-linux-x86_64");
        let so = top.join("usr/lib/vst3/X.vst3/Contents/x86_64-linux/X.so");
        fs::create_dir_all(so.parent().unwrap()).unwrap();
        fs::write(&so, marker).unwrap();
        fs::set_permissions(&so, fs::Permissions::from_mode(0o755)).unwrap();
        fs::create_dir_all(top.join("usr/lib/clap")).unwrap();
        fs::write(top.join("usr/lib/clap/X.clap"), marker).unwrap();
        fs::create_dir_all(top.join("usr/lib/lv2/X.lv2")).unwrap();
        fs::write(top.join("usr/lib/lv2/X.lv2/manifest.ttl"), marker).unwrap();
        fs::create_dir_all(top.join("usr/share/doc/x")).unwrap();
        fs::write(top.join("usr/share/doc/x/LICENSE"), "MIT").unwrap();
        let archive = dir.join(format!("X-{marker}-linux-x86_64.tar.gz"));
        let ok = Process::new("tar").arg("-czf").arg(&archive).arg("-C").arg(dir.join("src")).arg("X-1.0.0-linux-x86_64").status().unwrap();
        assert!(ok.success());
        fs::remove_dir_all(dir.join("src")).unwrap();
        archive
    }

    #[cfg(unix)]
    #[test]
    fn a_linux_archive_installs_its_bundles_into_the_users_folders() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let installs: Vec<InstallEntry> = [("vst3", "usr/lib/vst3/X.vst3"), ("clap", "usr/lib/clap/X.clap"), ("lv2", "usr/lib/lv2/X.lv2")]
            .iter()
            .map(|(format, path)| InstallEntry { format: format.to_string(), path: path.to_string() })
            .collect();
        for marker in ["old", "new"] {
            let archive = linux_archive(dir.path(), marker);
            let staging = dir.path().join("staged");
            extract(&archive, &staging).unwrap();
            let staging = archive_root(&staging, &installs);
            assert!(staging.ends_with("X-1.0.0-linux-x86_64"), "{}", staging.display());
            let copies = plan(&staging, &installs, &home).unwrap();
            let script = dir.path().join("install.sh");
            fs::write(&script, linux_script(&copies)).unwrap();
            run(Platform::Linux, &script, false).unwrap();
        }
        let so = home.join(".vst3/X.vst3/Contents/x86_64-linux/X.so");
        assert_eq!(fs::read_to_string(&so).unwrap(), "new", "the second install replaced the first");
        assert_eq!(fs::metadata(&so).unwrap().permissions().mode() & 0o111, 0o111, "still executable");
        assert_eq!(fs::read_to_string(home.join(".clap/X.clap")).unwrap(), "new");
        assert!(home.join(".lv2/X.lv2/manifest.ttl").exists());
        assert!(!home.join("usr").exists() && !home.join(".vst3/X.vst3.ogpm-old").exists(), "only the bundles, no leftovers");
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_linux_copy_puts_the_old_bundle_back() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let old = home.join(".clap/X.clap");
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::write(&old, "old").unwrap();
        // The staged copy is missing, so cp fails after the old bundle was moved aside.
        let copies = [Copy { source: dir.path().join("staged/usr/lib/clap/X.clap"), dest: old.clone() }];
        let script = dir.path().join("install.sh");
        fs::write(&script, linux_script(&copies)).unwrap();
        assert!(run(Platform::Linux, &script, false).is_err(), "the install reports the failure");
        assert_eq!(fs::read_to_string(&old).unwrap(), "old", "the working plugin is back");
        assert!(!home.join(".clap/X.clap.ogpm-old").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_tar_with_a_link_is_refused_before_anything_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        fs::create_dir_all(&src).unwrap();
        std::os::unix::fs::symlink("/etc", src.join("escape")).unwrap();
        let archive = dir.path().join("bad.tar.gz");
        assert!(Process::new("tar").arg("-czf").arg(&archive).arg("-C").arg(&src).arg("escape").status().unwrap().success());
        let staging = dir.path().join("staged");
        assert!(extract(&archive, &staging).unwrap_err().contains("links"));
        assert!(!staging.exists());
    }
}


/// Script that removes the given bundle folders. On the system root it also restarts the audio unit
/// registrar, so hosts drop the removed units. Test roots pass system = false.
pub fn removal_script(platform: Platform, paths: &[PathBuf], system: bool) -> String {
    match platform {
        Platform::Windows => {
            let mut s = String::from("\u{feff}$ErrorActionPreference = 'Stop'\n");
            // A locked or protected bundle must fail the script, not report "Removed".
            for p in paths {
                let p = ps_quote(&p.to_string_lossy());
                s.push_str(&format!("if (Test-Path -LiteralPath {p}) {{ Remove-Item -LiteralPath {p} -Recurse -Force -ErrorAction Stop }}\n"));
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
