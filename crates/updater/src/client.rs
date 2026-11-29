//! Client for the GitHub REST API and release downloads. Anonymous by default. Every request
//! sends a User-Agent, which GitHub requires.

use crate::cache::Cache;
use crate::download;
use crate::error::Error;
use crate::json;
use ogpm_manifest::{checksum, manifest, Manifest, RawRelease};
use std::io::Read;
use std::path::Path;
use std::time::Duration;

pub const MANIFEST_ASSET: &str = "opengrid-manifest.json";
const API_VERSION: &str = "2022-11-28";

pub struct Client {
    agent: ureq::Agent,
    api: String,
    user_agent: String,
    token: Option<String>,
    cache: Option<Cache>,
}

impl Client {
    pub fn new(user_agent: impl Into<String>) -> Client {
        Client {
            agent: ureq::AgentBuilder::new().timeout(Duration::from_secs(30)).build(),
            api: "https://api.github.com".to_string(),
            user_agent: user_agent.into(),
            token: None,
            cache: None,
        }
    }

    pub fn with_cache(mut self, cache: Cache) -> Client {
        self.cache = Some(cache);
        self
    }

    /// Points the client at another API host. Used by the offline tests.
    pub fn with_api_base(mut self, base: impl Into<String>) -> Client {
        self.api = base.into().trim_end_matches('/').to_string();
        self
    }

    /// Optional token for a higher rate limit. Sent to the API only, never to download hosts.
    pub fn with_token(mut self, token: impl Into<String>) -> Client {
        self.token = Some(token.into());
        self
    }

    /// The newest published release. GitHub leaves out drafts and pre-releases here.
    pub fn latest(&self, repo: &str) -> Result<RawRelease, Error> {
        let url = format!("{}/repos/{}/releases/latest", self.api, checked_repo(repo)?);
        json::release(&self.api_text(&url)?)
    }

    /// Recent releases, newest first, including pre-releases. Drafts are never returned.
    pub fn releases(&self, repo: &str, per_page: u32) -> Result<Vec<RawRelease>, Error> {
        let url = format!("{}/repos/{}/releases?per_page={}", self.api, checked_repo(repo)?, per_page.clamp(1, 100));
        json::releases(&self.api_text(&url)?)
    }

    /// The body of any URL as text, with the client's cache. Used for the static index.
    pub fn text(&self, url: &str) -> Result<String, Error> {
        self.download_text(url)
    }

    /// The parsed `opengrid-manifest.json` attached to `release`, or None if it has none.
    pub fn manifest(&self, release: &RawRelease) -> Result<Option<Manifest>, Error> {
        let Some(asset) = release.assets.iter().find(|a| a.name == MANIFEST_ASSET) else {
            return Ok(None);
        };
        let text = self.download_text(&asset.url)?;
        manifest::parse_any(&text).map(Some).map_err(|e| Error::Json(e.to_string()))
    }

    /// Fills in missing digests from checksum files on the release: `<file>.sha256` or a listing
    /// such as `SHA256SUMS`. Assets that already have a digest are left alone.
    pub fn fill_digests(&self, release: &mut RawRelease) -> Result<(), Error> {
        let listings: Vec<(String, String)> = release
            .assets
            .iter()
            .map(|a| (a.name.to_ascii_lowercase(), a.url.clone()))
            .filter(|(lower, _)| lower.ends_with(".sha256") || lower.contains("sha256sums"))
            .collect();
        // Each listing is read once, then matched against every asset still missing a digest.
        for (listing, url) in &listings {
            let covers = |name: &str| *listing == format!("{}.sha256", name.to_ascii_lowercase()) || listing.contains("sha256sums");
            if !release.assets.iter().any(|a| a.digest.is_none() && covers(&a.name)) {
                continue;
            }
            let text = self.download_text(url)?;
            for asset in release.assets.iter_mut().filter(|a| a.digest.is_none() && covers(&a.name)) {
                asset.digest = checksum::from_listing(&text, &asset.name);
            }
        }
        Ok(())
    }

    /// Downloads `url` to `dest`. The file must match `sha256` (lower-case hex) or it is removed
    /// and [`Error::Checksum`] is returned. Returns the byte count.
    pub fn download(&self, url: &str, dest: &Path, sha256: &str) -> Result<u64, Error> {
        self.download_with_progress(url, dest, sha256, &mut |_| {})
    }

    /// As [`Client::download`], calling `progress` with the running byte count as data arrives.
    pub fn download_with_progress(&self, url: &str, dest: &Path, sha256: &str, progress: &mut dyn FnMut(u64)) -> Result<u64, Error> {
        let resp = self.request(url, false, None)?;
        download::stream_verified(resp.into_reader(), dest, sha256, progress)
    }

    fn api_text(&self, url: &str) -> Result<String, Error> {
        self.fetch(url, true)
    }

    fn download_text(&self, url: &str) -> Result<String, Error> {
        self.fetch(url, false)
    }

    /// GET with ETag revalidation. Reuses the cached body when the server answers 304.
    fn fetch(&self, url: &str, api: bool) -> Result<String, Error> {
        let cached = self.cache.as_ref().and_then(|c| c.load(url));
        let if_none_match = cached.as_ref().map(|(etag, _)| etag.as_str()).filter(|e| !e.is_empty());
        let resp = self.request(url, api, if_none_match)?;
        let body = if resp.status() == 304 {
            match cached {
                Some((_, body)) => body,
                None => return Err(Error::Status { code: 304, message: "not modified, but nothing is cached".into() }),
            }
        } else {
            let etag = resp.header("ETag").unwrap_or("").to_string();
            let mut body = Vec::new();
            resp.into_reader().read_to_end(&mut body).map_err(|e| Error::Transport(e.to_string()))?;
            if let Some(cache) = &self.cache {
                // An unwritable cache only costs a full download next time.
                let _ = cache.store(url, &etag, &body);
            }
            body
        };
        String::from_utf8(body).map_err(|e| Error::Json(e.to_string()))
    }

    fn request(&self, url: &str, api: bool, if_none_match: Option<&str>) -> Result<ureq::Response, Error> {
        let mut req = self.agent.get(url).set("User-Agent", &self.user_agent);
        if api {
            req = req.set("Accept", "application/vnd.github+json").set("X-GitHub-Api-Version", API_VERSION);
            if let Some(token) = &self.token {
                req = req.set("Authorization", &format!("Bearer {token}"));
            }
        }
        if let Some(etag) = if_none_match {
            req = req.set("If-None-Match", etag);
        }
        match req.call() {
            Ok(resp) => Ok(resp),
            // ureq may hand a 304 back as a normal response or as a status error; both mean "unchanged".
            Err(ureq::Error::Status(304, resp)) => Ok(resp),
            Err(ureq::Error::Status(code, resp)) => {
                let limited = resp.header("x-ratelimit-remaining") == Some("0");
                if (code == 403 || code == 429) && limited {
                    let reset_at = resp.header("x-ratelimit-reset").and_then(|s| s.parse().ok());
                    return Err(Error::RateLimited { reset_at });
                }
                let message: String = resp.into_string().unwrap_or_default().chars().take(200).collect();
                Err(Error::Status { code, message })
            }
            Err(ureq::Error::Transport(t)) => Err(Error::Transport(t.to_string())),
        }
    }
}

fn checked_repo(repo: &str) -> Result<&str, Error> {
    match repo.split_once('/') {
        Some((owner, name)) if !owner.is_empty() && !name.is_empty() && !name.contains('/') => Ok(repo),
        _ => Err(Error::BadRepo(repo.to_string())),
    }
}
