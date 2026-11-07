//! A static release index on any web server. `index.json` lists, for each plugin, the URLs of its
//! `opengrid-manifest.json` files, newest first. Each manifest names its archives (relative to the
//! manifest's own folder) with their SHA-256, so nothing here needs an API or a rate limit.

use crate::error::Error;
use crate::client::Client;
use ogpm_manifest::{parse_any, Manifest, RawAsset, RawRelease};
use serde::Deserialize;

/// How many releases to read per plugin (the newest ones).
pub const MAX_RELEASES: usize = 10;

#[derive(Deserialize)]
struct Index {
    schema: u32,
    plugins: Vec<IndexPlugin>,
}

#[derive(Deserialize)]
struct IndexPlugin {
    repo: String,
    manifests: Vec<String>,
}

/// A plugin the index lists, with the name and bundle file name read from its newest manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub repo: String,
    pub name: String,
    pub bundle: String,
}

/// Every plugin the index lists, so the app can show plugins published after it was built. A
/// plugin whose newest manifest cannot be read is left out.
pub fn discover(client: &Client, base: &str) -> Result<Vec<Listed>, Error> {
    let index_url = format!("{}/index.json", base.trim_end_matches('/'));
    let index: Index = serde_json::from_str(&client.text(&index_url)?).map_err(|e| Error::Json(e.to_string()))?;
    if index.schema != 1 {
        return Err(Error::Json(format!("index schema {} is not supported", index.schema)));
    }
    let mut out = Vec::new();
    for p in &index.plugins {
        let Some(url) = p.manifests.first() else { continue };
        let Ok(text) = client.text(url) else { continue };
        let Ok(manifest) = parse_any(&text) else { continue };
        if let Manifest::V2(m) = &manifest {
            out.push(Listed { repo: p.repo.clone(), name: m.plugin.clone(), bundle: bundle_name(m) });
        }
    }
    Ok(out)
}

/// The file name, without its extension, of the first plug-in bundle a macOS archive installs.
fn bundle_name(m: &ogpm_manifest::manifest::ManifestV2) -> String {
    m.archives
        .iter()
        .filter(|a| a.os == "macos")
        .flat_map(|a| a.installs.iter())
        .find(|i| matches!(i.format.as_str(), "vst3" | "au" | "clap" | "lv2" | "vst" | "aax"))
        .and_then(|i| i.path.rsplit('/').next())
        .and_then(|f| f.rsplit_once('.').map(|(stem, _)| stem.to_string()))
        .unwrap_or_else(|| m.plugin.clone())
}

/// The release list for `repo`, newest first, as the same model the GitHub path produces.
pub fn releases(client: &Client, base: &str, repo: &str) -> Result<Vec<(RawRelease, Manifest)>, Error> {
    let index_url = format!("{}/index.json", base.trim_end_matches('/'));
    let index: Index = serde_json::from_str(&client.text(&index_url)?).map_err(|e| Error::Json(e.to_string()))?;
    if index.schema != 1 {
        return Err(Error::Json(format!("index schema {} is not supported", index.schema)));
    }
    let plugin = index
        .plugins
        .iter()
        .find(|p| p.repo.eq_ignore_ascii_case(repo))
        .ok_or_else(|| Error::Missing(format!("{repo} in the index")))?;
    let mut out = Vec::new();
    for url in plugin.manifests.iter().take(MAX_RELEASES) {
        let manifest = parse_any(&client.text(url)?).map_err(|e| Error::Json(e.to_string()))?;
        let raw = raw_from_manifest(url, &manifest);
        out.push((raw, manifest));
    }
    Ok(out)
}

/// Turns a manifest and its URL into a release: each archive becomes an asset at the URL beside the
/// manifest, with its SHA-256 as the digest.
pub fn raw_from_manifest(manifest_url: &str, manifest: &Manifest) -> RawRelease {
    let dir = manifest_url.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    match manifest {
        Manifest::V2(m) => RawRelease {
            tag: format!("v{}", m.version),
            title: Some(format!("{} {}", m.plugin, m.version)),
            body: String::new(),
            draft: false,
            prerelease: false,
            published_at: m.released.clone(),
            html_url: None,
            assets: m
                .archives
                .iter()
                .map(|a| RawAsset {
                    name: a.name.clone(),
                    url: format!("{dir}/{}", a.name),
                    size: a.size,
                    digest: Some(a.sha256.clone()),
                })
                .collect(),
        },
        Manifest::V1(m) => RawRelease {
            tag: format!("v{}", m.version),
            title: Some(format!("{} {}", m.plugin, m.version)),
            published_at: m.released.clone(),
            ..Default::default()
        },
    }
}
