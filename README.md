# OpenGrid Plugin Manager

A desktop app that lists OpenGrid plugins, compares what is installed with the latest public
GitHub release, shows the newest changes, and installs updates. See [docs/PLAN.md](docs/PLAN.md).

This folder holds the data layer (Phase 2). The GUI comes in Phase 3.

## Crates

| Crate | What it does | I/O |
| --- | --- | --- |
| `ogpm-manifest` | Versions, asset classification, installer choice, highlights from notes, checksums, the `opengrid-manifest.json` schema | none |
| `ogpm-updater` | GitHub REST client with ETag cache, checksum fill-in, verified downloads | network, files |
| `ogpm-scan` | Finds installed bundles and reads their versions: Info.plist, moduleinfo.json, PE VERSIONINFO | files |
| `ogpm` (cli) | `ogpm check` and `ogpm show REPO`, using `catalog.json` | all |

## Try it

```sh
cargo run -p ogpm -- check
cargo run -p ogpm -- show MistaMin/HybridEQ
```

`check` reads the plugins in `catalog.json`, looks at the bundles installed in the standard
folders, and asks GitHub for each plugin's latest public release. Responses are cached in
`~/Library/Caches/OpenGrid Plugin Manager` (macOS), `%LOCALAPPDATA%\OpenGrid Plugin Manager\Cache`
(Windows) or `~/.cache/ogpm`. Set `OGPM_CACHE` to change that. Set `GITHUB_TOKEN` for a higher
rate limit.

## Tests

```sh
cargo test --workspace                       # offline: fixtures, a local HTTP server, PE fixtures
cargo test --workspace -- --ignored --nocapture   # live: GitHub API, downloads, installed plugins
```

Offline fixtures are real GitHub responses saved in `crates/updater/tests/fixtures`, captured
2026-10-25. The PE fixtures (`crates/scan/tests/fixtures/demo_*.dll`) come from MinGW; rebuild them
with `crates/scan/tests/fixtures/make.sh`.

## Status

- Phase 2 (data): manifest model, GitHub client, installed-version scan and the `ogpm` check are
  in place. Verified: offline tests, live checks of the four catalogue plugins, and the installed
  versions on the development Mac.
- Not yet verified: the Windows reader on a real Windows machine, the 10.6 build of these crates
  (`ureq` uses rustls, which the legacy toolchain may not compile), and `opengrid-manifest.json`
  (no release has one yet; it arrives with Phase 4).
