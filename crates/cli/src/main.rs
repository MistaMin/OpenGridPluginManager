//! `ogpm`: checks the OpenGrid plugin catalogue against this machine.
//!
//! ogpm check [--catalog FILE] [--cache DIR] [--index URL]      installed versus latest release
//!
//! The catalogue is built in; `--catalog FILE` reads another one.
//! ogpm show REPO [--catalog FILE] [--cache DIR] [--index URL]  one plugin: highlights, installers, changes since installed
//!
//! Releases come from the static index at https://opengrid.studio/ogpm. `--index URL` or the
//! OGPM_INDEX variable points at another index; `--index github` reads GitHub's releases instead.

use ogpm_manifest::{changes_since, resolve, Arch, Platform, PluginRelease, Status};
use ogpm_scan::{installation, Installation, Roots};
use ogpm_updater::index::Index;
use ogpm_updater::{Cache, Client};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USER_AGENT: &str = concat!("OpenGridPluginManager/", env!("CARGO_PKG_VERSION"));
const DEFAULT_INDEX: &str = "https://opengrid.studio/ogpm";
/// The same catalogue the window uses, so the CLI works from any folder.
const BUILT_IN_CATALOG: &str = include_str!("../../../catalog.json");

#[derive(Deserialize)]
struct Catalog {
    plugins: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    repo: String,
    name: String,
    #[serde(default)]
    bundle: Option<String>,
}

struct Options {
    command: String,
    target: Option<String>,
    /// None means the built-in catalogue.
    catalog: Option<PathBuf>,
    cache: PathBuf,
    /// Base address of the static index. None means GitHub.
    index: Option<String>,
}

fn main() -> ExitCode {
    let opts = match parse_args(std::env::args().skip(1).collect()) {
        Ok(o) => o,
        Err(msg) => {
            eprintln!("ogpm: {msg}\nusage: ogpm check|show REPO [--catalog FILE] [--cache DIR]");
            return ExitCode::from(2);
        }
    };
    let result = match opts.command.as_str() {
        "check" => run_check(&opts),
        "show" => match &opts.target {
            Some(repo) => run_show(&opts, repo),
            None => Err("show needs a repository, such as MistaMin/HybridEQ".to_string()),
        },
        other => Err(format!("unknown command {other:?}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("ogpm: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn parse_args(args: Vec<String>) -> Result<Options, String> {
    let mut command = None;
    let mut target = None;
    let mut catalog = None;
    let mut cache = ogpm_updater::default_cache_dir();
    let mut index = index_from(std::env::var("OGPM_INDEX").ok().as_deref());
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--catalog" => catalog = Some(PathBuf::from(it.next().ok_or("--catalog needs a file")?)),
            "--cache" => cache = PathBuf::from(it.next().ok_or("--cache needs a folder")?),
            "--index" => index = index_from(Some(&it.next().ok_or("--index needs a URL or github")?)),
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
            word if command.is_none() => command = Some(word.to_string()),
            word => target = Some(word.to_string()),
        }
    }
    Ok(Options { command: command.unwrap_or_else(|| "check".to_string()), target, catalog, cache, index })
}

/// The index to read: the given value, the site when nothing is given, or None for "github".
fn index_from(value: Option<&str>) -> Option<String> {
    match value {
        Some("github") => None,
        Some(v) if !v.is_empty() => Some(v.to_string()),
        _ => Some(DEFAULT_INDEX.to_string()),
    }
}

/// The installed copies, with the versions the window noted for copies that carry none (Linux).
fn installed_copies(roots: &Roots, name: &str, bundle: &str) -> ogpm_scan::Installation {
    let mut installed = installation(roots, name, bundle);
    ogpm_scan::record::recall(&ogpm_scan::record::path(&ogpm_updater::default_cache_dir()), &mut installed);
    installed
}

fn this_platform() -> Platform {
    if cfg!(target_os = "macos") {
        Platform::MacOs
    } else if cfg!(windows) {
        Platform::Windows
    } else {
        Platform::Linux
    }
}

fn this_cpu() -> Arch {
    if cfg!(target_arch = "aarch64") {
        Arch::Arm64
    } else {
        Arch::X64
    }
}

fn load_catalog(path: Option<&Path>) -> Result<Vec<Entry>, String> {
    let Some(path) = path else {
        return serde_json::from_str::<Catalog>(BUILT_IN_CATALOG).map(|c| c.plugins).map_err(|e| format!("built-in catalogue: {e}"));
    };
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let catalog: Catalog = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(catalog.plugins)
}

/// The site's index, read once per command. None for GitHub.
fn site_index(client: &Client, opts: &Options) -> Result<Option<Index>, String> {
    opts.index.as_deref().map(|base| Index::fetch(client, base).map_err(|e| e.to_string())).transpose()
}

fn client(opts: &Options) -> Client {
    let mut c = Client::new(USER_AGENT).with_cache(Cache::new(&opts.cache));
    if let Ok(token) = std::env::var("GITHUB_TOKEN") {
        c = c.with_token(token);
    }
    c
}

/// Latest release with its manifest and any missing digests filled in.
fn latest(client: &Client, repo: &str, index: Option<&Index>) -> Result<PluginRelease, String> {
    if let Some(index) = index {
        let list = ogpm_updater::index::releases(client, index, repo).map_err(|e| e.to_string())?;
        let (raw, manifest) = list.into_iter().next().ok_or("the index lists no releases for this plugin")?;
        return resolve(repo, &raw, Some(&manifest)).map_err(|e| e.to_string());
    }
    let mut raw = client.latest(repo).map_err(|e| e.to_string())?;
    let manifest = client.manifest(&raw).map_err(|e| e.to_string())?;
    client.fill_digests(&mut raw).map_err(|e| e.to_string())?;
    resolve(repo, &raw, manifest.as_ref()).map_err(|e| e.to_string())
}

fn run_check(opts: &Options) -> Result<(), String> {
    let entries = load_catalog(opts.catalog.as_deref())?;
    let roots = Roots::system();
    let client = client(opts);
    // An unreadable index still lists what is installed, as each plugin's check failing.
    let index = site_index(&client, opts);
    let platform = this_platform();
    for entry in entries {
        let bundle = entry.bundle.clone().unwrap_or_else(|| entry.name.clone());
        let installed = installed_copies(&roots, &entry.name, &bundle);
        println!("{}  ({})", entry.name, entry.repo);
        println!("  installed  {}", describe_installed(&installed));
        match index.as_ref().map_err(Clone::clone).and_then(|i| latest(&client, &entry.repo, i.as_ref())) {
            Ok(rel) => {
                let st = installed.status(&rel.version);
                println!("  latest     {}  published {}", rel.version, rel.published_at.as_deref().unwrap_or("unknown"));
                println!("  status     {}", status_text(st));
                // shortcut: the CLI only reports, so it skips the system version check; read the OS version if it ever installs.
                match rel.installer(platform, this_cpu(), [u64::MAX; 3]) {
                    Some(a) => println!(
                        "  installer  {}  ({})",
                        a.name,
                        if a.sha256.is_some() { "checksum known" } else { "no checksum" }
                    ),
                    None => println!("  installer  none for this platform"),
                }
                print_highlights(&rel);
            }
            Err(e) => println!("  latest     unavailable: {e}"),
        }
        println!();
    }
    Ok(())
}

fn run_show(opts: &Options, repo: &str) -> Result<(), String> {
    let client = client(opts);
    let entry = load_catalog(opts.catalog.as_deref()).ok().and_then(|es| es.into_iter().find(|e| e.repo.eq_ignore_ascii_case(repo)));
    let name = entry.as_ref().map(|e| e.name.clone()).unwrap_or_else(|| repo.rsplit('/').next().unwrap_or(repo).to_string());
    let bundle = entry.and_then(|e| e.bundle).unwrap_or_else(|| name.clone());
    let installed = installed_copies(&Roots::system(), &name, &bundle);

    let index = site_index(&client, opts)?;
    let rel = latest(&client, repo, index.as_ref())?;
    println!("{}  ({})", name, repo);
    println!("  installed  {}", describe_installed(&installed));
    println!("  latest     {}  published {}", rel.version, rel.published_at.as_deref().unwrap_or("unknown"));
    if let Some(url) = &rel.notes_url {
        println!("  notes      {url}");
    }
    println!("  files:");
    for a in &rel.assets {
        println!("    {:<48} {:>10}  {:?} {:?} {}", a.name, human_size(a.size), a.platform, a.kind, if a.sha256.is_some() { "sha256" } else { "" });
    }
    print_highlights(&rel);
    if let Some(installed_v) = installed.version() {
        let mut parsed = Vec::new();
        match &index {
            Some(index) => {
                let list = ogpm_updater::index::releases(&client, index, repo).map_err(|e| e.to_string())?;
                for (raw, manifest) in &list {
                    if let Ok(r) = resolve(repo, raw, Some(manifest)) {
                        parsed.push(r);
                    }
                }
            }
            None => {
                let releases = client.releases(repo, 30).map_err(|e| e.to_string())?;
                for raw in &releases {
                    // Each release with its own manifest, falling back to its notes.
                    if let Ok(r) = resolve(repo, raw, client.manifest(raw).ok().flatten().as_ref()) {
                        parsed.push(r);
                    }
                }
            }
        }
        let newer = changes_since(&parsed, &installed_v);
        println!("  changes since {}:", installed_v);
        if newer.is_empty() {
            println!("    none");
        }
        for r in newer {
            println!("    {}", r.version);
            for h in &r.highlights {
                println!("      - {h}");
            }
        }
    }
    Ok(())
}

fn describe_installed(installed: &Installation) -> String {
    if !installed.is_installed() {
        return "not installed".to_string();
    }
    let formats: Vec<&str> = installed.formats().iter().map(|f| f.label()).collect();
    let version = match installed.version() {
        Some(v) if installed.is_mixed() => format!("{v} (formats differ)"),
        Some(v) => v.to_string(),
        None => "version unreadable".to_string(),
    };
    format!("{}  ({})", version, formats.join(", "))
}

fn status_text(st: Status) -> &'static str {
    match st {
        Status::NotInstalled => "not installed",
        Status::Unknown => "installed, version unknown",
        Status::UpToDate => "up to date",
        Status::UpdateAvailable => "update available",
        Status::AheadOfRelease => "installed copy is newer than the release",
    }
}

fn print_highlights(rel: &PluginRelease) {
    if rel.highlights.is_empty() {
        println!("  highlights none");
        return;
    }
    println!("  highlights ({:?}):", rel.highlight_source);
    for h in &rel.highlights {
        println!("    - {h}");
    }
}

fn human_size(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1_048_576.0 {
        format!("{:.1} MB", b / 1_048_576.0)
    } else {
        format!("{:.0} KB", b / 1024.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_catalogue_needs_no_file_in_the_working_folder() {
        let folder = std::env::temp_dir();
        std::env::set_current_dir(&folder).unwrap();
        let opts = parse_args(vec!["check".into()]).unwrap();
        assert_eq!(opts.catalog, None);
        let entries = load_catalog(opts.catalog.as_deref()).expect("built in");
        assert!(entries.iter().any(|e| e.repo == "MistaMin/HybridEQ"));
        let opts = parse_args(vec!["check".into(), "--catalog".into(), "nope.json".into()]).unwrap();
        assert!(load_catalog(opts.catalog.as_deref()).is_err(), "--catalog still reads the named file");
    }
}
