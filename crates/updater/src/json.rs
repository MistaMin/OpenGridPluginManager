//! Reads GitHub's REST JSON for releases into the service-neutral [`RawRelease`].

use crate::error::Error;
use ogpm_manifest::{RawAsset, RawRelease};
use serde::Deserialize;

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

impl From<GhRelease> for RawRelease {
    fn from(r: GhRelease) -> RawRelease {
        RawRelease {
            tag: r.tag_name,
            title: r.name.filter(|n| !n.is_empty()),
            body: r.body.unwrap_or_default(),
            draft: r.draft,
            prerelease: r.prerelease,
            published_at: r.published_at,
            html_url: r.html_url,
            assets: r
                .assets
                .into_iter()
                .map(|a| RawAsset { name: a.name, url: a.browser_download_url, size: a.size, digest: a.digest })
                .collect(),
        }
    }
}

pub fn release(text: &str) -> Result<RawRelease, Error> {
    serde_json::from_str::<GhRelease>(text).map(Into::into).map_err(|e| Error::Json(e.to_string()))
}

pub fn releases(text: &str) -> Result<Vec<RawRelease>, Error> {
    serde_json::from_str::<Vec<GhRelease>>(text)
        .map(|v| v.into_iter().map(Into::into).collect())
        .map_err(|e| Error::Json(e.to_string()))
}
