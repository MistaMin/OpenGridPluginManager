//! `ogpm`: checks the OpenGrid plugin catalogue against this machine.
//!
//! ogpm check [--catalog FILE] [--cache DIR]      installed versus latest public release
//! ogpm show REPO [--catalog FILE] [--cache DIR]  one plugin: highlights, installers, changes since installed

use ogpm_manifest::{changes_since, resolve, status, Arch, Platform, PluginRelease, Status};
use ogpm_scan::{installation, Installation, Roots};
use ogpm_updater::{Cache, Client};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USER_AGENT: &str = concat!("OpenGridPluginManager/", env!("CARGO_PKG_VERSION"));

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
    catalog: PathBuf,
    cache: PathBuf,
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
    let mut catalog = PathBuf::from("catalog.json");
    let mut cache = default_cache_dir();
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--catalog" => catalog = PathBuf::from(it.next().ok_or("--catalog needs a file")?),
            "--cache" => cache = PathBuf::from(it.next().ok_or("--cache needs a folder")?),
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
            word if command.is_none() => command = Some(word.to_string()),
            word => target = Some(word.to_string()),
        }
    }
    Ok(Options { command: command.unwrap_or_else(|| "check".to_string()), target, catalog, cache })
}

fn default_cache_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("OGPM_CACHE") {
        return PathBuf::from(dir);
    }
    if cfg!(target_os = "macos") {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        return home.join("Library/Caches/OpenGrid Plugin Manager");
    }
    if cfg!(windows) {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default();
        return local.join("OpenGrid Plugin Manager").join("Cache");
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join(".cache").join("ogpm")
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

fn load_catalog(path: &Path) -> Result<Vec<Entry>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let catalog: Catalog = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(catalog.plugins)
}

fn client(opts: &Options) -> Client {
    let mut c = Client::new(USER_AGENT).with_cache(Cache::new(&opts.cache));
    if let Ok(token) = std::env::var("GITHUB_TOKEN") {
        c = c.with_token(token);
    }
    c
}

/// Latest release with its manifest and any missing digests filled in.
fn latest(client: &Client, repo: &str) -> Result<PluginRelease, String> {
    let mut raw = client.latest(repo).map_err(|e| e.to_string())?;
    let manifest = client.manifest(&raw).map_err(|e| e.to_string())?;
    client.fill_digests(&mut raw).map_err(|e| e.to_string())?;
    resolve(repo, &raw, manifest.as_ref()).map_err(|e| e.to_string())
}

fn run_check(opts: &Options) -> Result<(), String> {
    let entries = load_catalog(&opts.catalog)?;
    let roots = Roots::system();
    let client = client(opts);
    let platform = this_platform();
    for entry in entries {
        let bundle = entry.bundle.clone().unwrap_or_else(|| entry.name.clone());
        let installed = installation(&roots, &entry.name, &bundle);
        println!("{}  ({})", entry.name, entry.repo);
        println!("  installed  {}", describe_installed(&installed));
        match latest(&client, &entry.repo) {
            Ok(rel) => {
                let st = status(installed.version().as_ref(), Some(&rel.version));
                println!("  latest     {}  published {}", rel.version, rel.published_at.as_deref().unwrap_or("unknown"));
                println!("  status     {}", status_text(st));
                match rel.installer(platform, this_cpu()) {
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
    let entry = load_catalog(&opts.catalog).ok().and_then(|es| es.into_iter().find(|e| e.repo.eq_ignore_ascii_case(repo)));
    let name = entry.as_ref().map(|e| e.name.clone()).unwrap_or_else(|| repo.rsplit('/').next().unwrap_or(repo).to_string());
    let bundle = entry.and_then(|e| e.bundle).unwrap_or_else(|| name.clone());
    let installed = installation(&Roots::system(), &name, &bundle);

    let rel = latest(&client, repo)?;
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
        let releases = client.releases(repo, 30).map_err(|e| e.to_string())?;
        let mut parsed = Vec::new();
        for raw in &releases {
            if let Ok(r) = resolve(repo, raw, None) {
                parsed.push(r);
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
