//! Client behaviour against a local HTTP server, so nothing here touches the network. Covers the
//! ETag cache, rate-limit errors, digests from checksum listings, and verified downloads.

use ogpm_manifest::{RawAsset, RawRelease};
use ogpm_updater::{Cache, Client, Error};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
struct Seen {
    path: String,
    if_none_match: Option<String>,
}

struct Reply {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
}

impl Reply {
    fn ok(body: impl Into<Vec<u8>>) -> Reply {
        Reply { status: 200, headers: vec![], body: body.into() }
    }
}

type Handler = Box<dyn Fn(&Seen) -> Reply + Send + Sync>;

struct Server {
    base: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

/// Starts a server on a free port. Each route is matched by exact path (no query string).
fn serve(routes: Vec<(&'static str, Handler)>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut stream) = conn else { continue };
            let request = read_head(&mut stream);
            let mut lines = request.lines();
            let target = lines.next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/").to_string();
            let path = target.split('?').next().unwrap_or("").to_string();
            let if_none_match = lines
                .filter_map(|l| l.split_once(':'))
                .find(|(k, _)| k.eq_ignore_ascii_case("if-none-match"))
                .map(|(_, v)| v.trim().to_string());
            let seen_req = Seen { path: path.clone(), if_none_match };
            log.lock().unwrap().push(seen_req.clone());
            let reply = match routes.iter().find(|(p, _)| *p == path) {
                Some((_, handler)) => handler(&seen_req),
                None => Reply { status: 404, headers: vec![], body: b"{\"message\":\"Not Found\"}".to_vec() },
            };
            let reason = match reply.status {
                200 => "OK",
                304 => "Not Modified",
                403 => "Forbidden",
                404 => "Not Found",
                _ => "Status",
            };
            let mut head = format!("HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n", reply.status, reason, reply.body.len());
            for (k, v) in &reply.headers {
                head.push_str(&format!("{k}: {v}\r\n"));
            }
            head.push_str("\r\n");
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&reply.body);
        }
    });
    Server { base, seen }
}

fn read_head(stream: &mut std::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 16 * 1024 {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    String::from_utf8_lossy(&buf).to_string()
}

fn release_json() -> String {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/HybridEQ-latest.json")).unwrap()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

#[test]
fn second_request_revalidates_with_etag_and_reuses_the_body() {
    let body = release_json();
    let served = body.clone();
    let server = serve(vec![(
        "/repos/MistaMin/HybridEQ/releases/latest",
        Box::new(move |req: &Seen| {
            if req.if_none_match.as_deref() == Some("\"v1\"") {
                Reply { status: 304, headers: vec![], body: vec![] }
            } else {
                Reply { status: 200, headers: vec![("ETag", "\"v1\"".into())], body: served.clone().into_bytes() }
            }
        }),
    )]);
    let dir = tempfile::tempdir().unwrap();
    let client = Client::new("ogpm-test").with_api_base(&server.base).with_cache(Cache::new(dir.path()));

    let first = client.latest("MistaMin/HybridEQ").expect("first");
    let second = client.latest("MistaMin/HybridEQ").expect("second, from the cache");
    assert_eq!(first.tag, "v1.6.13");
    assert_eq!(second.tag, first.tag);
    assert_eq!(second.assets.len(), first.assets.len());

    let seen = server.seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].path, "/repos/MistaMin/HybridEQ/releases/latest");
    assert_eq!(seen[0].if_none_match, None);
    assert_eq!(seen[1].if_none_match.as_deref(), Some("\"v1\""));
}

#[test]
fn a_304_without_a_cache_entry_is_an_error_not_a_panic() {
    let server = serve(vec![(
        "/repos/MistaMin/HybridEQ/releases/latest",
        Box::new(|_: &Seen| Reply { status: 304, headers: vec![], body: vec![] }),
    )]);
    let dir = tempfile::tempdir().unwrap();
    let client = Client::new("ogpm-test").with_api_base(&server.base).with_cache(Cache::new(dir.path()));
    assert!(matches!(client.latest("MistaMin/HybridEQ"), Err(Error::Status { code: 304, .. })));
}

#[test]
fn rate_limit_is_reported_with_its_reset_time() {
    let server = serve(vec![(
        "/repos/MistaMin/HybridEQ/releases/latest",
        Box::new(|_: &Seen| Reply {
            status: 403,
            headers: vec![("x-ratelimit-remaining", "0".into()), ("x-ratelimit-reset", "1900000000".into())],
            body: b"{\"message\":\"API rate limit exceeded\"}".to_vec(),
        }),
    )]);
    let client = Client::new("ogpm-test").with_api_base(&server.base);
    match client.latest("MistaMin/HybridEQ") {
        Err(Error::RateLimited { reset_at }) => assert_eq!(reset_at, Some(1_900_000_000)),
        other => panic!("expected a rate-limit error, got {other:?}"),
    }
}

#[test]
fn other_errors_keep_their_status() {
    let server = serve(vec![]);
    let client = Client::new("ogpm-test").with_api_base(&server.base);
    assert!(matches!(client.latest("MistaMin/Missing"), Err(Error::Status { code: 404, .. })));
}

#[test]
fn progress_reports_every_chunk_up_to_the_full_size() {
    let payload = vec![7u8; 200_000];
    let digest = hex(&Sha256::digest(&payload));
    let served = payload.clone();
    let server = serve(vec![("/dl/big.zip", Box::new(move |_: &Seen| Reply::ok(served.clone())))]);
    let client = Client::new("ogpm-test").with_api_base(&server.base);
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("big.zip");

    let mut reports = Vec::new();
    let size = client
        .download_with_progress(&format!("{}/dl/big.zip", server.base), &dest, &digest, &mut |n| reports.push(n))
        .expect("verified");
    assert_eq!(size, 200_000);
    assert!(reports.len() > 1, "more than one report for a multi-chunk file");
    assert!(reports.windows(2).all(|w| w[0] < w[1]), "reports only grow");
    assert_eq!(*reports.last().unwrap(), 200_000);
}

#[test]
fn bad_repository_names_fail_before_any_request() {
    let client = Client::new("ogpm-test").with_api_base("http://127.0.0.1:9");
    assert!(matches!(client.latest("HybridEQ"), Err(Error::BadRepo(_))));
    assert!(matches!(client.latest("a/b/c"), Err(Error::BadRepo(_))));
    assert!(matches!(client.releases("/x", 5), Err(Error::BadRepo(_))));
}

#[test]
fn digests_come_from_a_checksum_listing_when_the_service_has_none() {
    let payload = b"zip-bytes".to_vec();
    let digest = hex(&Sha256::digest(&payload));
    let sums = format!("{digest}  Demo-1.0-windows.zip\n{}  Other.zip\n", "0".repeat(64));
    let server = serve(vec![("/dl/SHA256SUMS", Box::new(move |_: &Seen| Reply::ok(sums.clone().into_bytes())))]);
    let client = Client::new("ogpm-test").with_api_base(&server.base);

    let mut raw = RawRelease {
        tag: "v1.0".into(),
        assets: vec![
            RawAsset { name: "Demo-1.0-windows.zip".into(), url: "http://unused/zip".into(), size: 9, digest: None },
            RawAsset { name: "Other.zip".into(), url: "http://unused/other".into(), size: 9, digest: None },
            RawAsset { name: "Third.zip".into(), url: "http://unused/third".into(), size: 9, digest: None },
            RawAsset { name: "SHA256SUMS".into(), url: format!("{}/dl/SHA256SUMS", server.base), size: 0, digest: None },
        ],
        ..Default::default()
    };
    client.fill_digests(&mut raw).expect("fills");
    assert_eq!(raw.assets[0].digest.as_deref(), Some(digest.as_str()));
    assert_eq!(raw.assets[1].digest.as_deref(), Some("0".repeat(64).as_str()));
    assert_eq!(raw.assets[2].digest, None, "not in the listing");
    assert_eq!(server.seen.lock().unwrap().len(), 1, "the listing is read once for every asset");
}

#[test]
fn downloads_are_kept_only_when_the_digest_matches() {
    let payload = b"opengrid installer bytes".to_vec();
    let good = hex(&Sha256::digest(&payload));
    let server = serve(vec![(
        "/dl/installer.pkg",
        Box::new(move |_: &Seen| Reply::ok(payload.clone())),
    )]);
    let client = Client::new("ogpm-test").with_api_base(&server.base);
    let url = format!("{}/dl/installer.pkg", server.base);
    let dir = tempfile::tempdir().unwrap();

    let ok_path = dir.path().join("installer.pkg");
    let size = client.download(&url, &ok_path, &good).expect("matches");
    assert_eq!(size, 24);
    assert_eq!(std::fs::read(&ok_path).unwrap(), b"opengrid installer bytes");

    let bad_path = dir.path().join("bad.pkg");
    let wrong = "f".repeat(64);
    match client.download(&url, &bad_path, &wrong) {
        Err(Error::Checksum { expected, actual }) => {
            assert_eq!(expected, wrong);
            assert_eq!(actual, good);
        }
        other => panic!("expected a checksum error, got {other:?}"),
    }
    assert!(!bad_path.exists(), "a file that fails its digest is not kept");
    assert!(!dir.path().join("bad.pkg.part").exists(), "and its partial copy is removed");
}

/// The site's web server sends .tar.gz files with "Content-Encoding: gzip". The archive must be kept
/// exactly as published, not unpacked in transit, or it can never match its SHA-256.
#[test]
fn a_tar_gz_labelled_gzip_encoded_is_kept_byte_for_byte() {
    let archive = b"\x1f\x8b\x08 published tar.gz bytes".to_vec();
    let sha = hex(&Sha256::digest(&archive));
    let body = archive.clone();
    let server = serve(vec![(
        "/dl/Plugin-linux-x86_64.tar.gz",
        Box::new(move |_: &Seen| Reply { status: 200, headers: vec![("Content-Encoding", "gzip".into())], body: body.clone() }),
    )]);
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("Plugin-linux-x86_64.tar.gz");
    let url = format!("{}/dl/Plugin-linux-x86_64.tar.gz", server.base);
    Client::new("ogpm-test").download(&url, &dest, &sha).expect("the published bytes, unchanged");
    assert_eq!(std::fs::read(&dest).unwrap(), archive);
}

#[test]
fn a_static_index_lists_releases_and_each_manifest_names_its_archives() {
    let manifest = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/HybridEQ-1.6.14-manifest.json")).unwrap();
    let manifest_text = String::from_utf8(manifest).unwrap();
    let index_text = |base: &str| format!(r#"{{"schema":1,"plugins":[{{"repo":"MistaMin/HybridEQ","manifests":["{base}/MistaMin/HybridEQ/1.6.14/opengrid-manifest.json"]}}]}}"#);
    let holder = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let h2 = std::sync::Arc::clone(&holder);
    let server = serve(vec![
        ("/index.json", Box::new(move |_: &Seen| Reply::ok(index_text(h2.lock().unwrap().as_str()).into_bytes()))),
        ("/MistaMin/HybridEQ/1.6.14/opengrid-manifest.json", Box::new(move |_: &Seen| Reply::ok(manifest_text.clone()))),
    ]);
    *holder.lock().unwrap() = server.base.clone();
    let dir = tempfile::tempdir().unwrap();
    let client = Client::new("ogpm-test").with_api_base(&server.base).with_cache(Cache::new(dir.path()));
    let index = ogpm_updater::index::Index::fetch(&client, &server.base).expect("index reads");
    let list = ogpm_updater::index::releases(&client, &index, "MistaMin/HybridEQ").expect("releases read");
    assert_eq!(list.len(), 1);
    let (raw, manifest) = &list[0];
    assert_eq!(raw.tag, "v1.6.14");
    let archive = raw.assets.iter().find(|a| a.name.ends_with("macos-bundles.zip")).expect("archive listed");
    assert_eq!(archive.url, format!("{}/MistaMin/HybridEQ/1.6.14/HybridEQ-1.6.14-macos-bundles.zip", server.base));
    assert_eq!(archive.digest.as_deref().map(str::len), Some(64));
    assert!(matches!(manifest, ogpm_manifest::Manifest::V2(_)));
}
