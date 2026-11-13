# OpenGrid Plugin Manager

A desktop app that lists OpenGrid plugins, compares what is installed with the latest public
GitHub release, shows the newest changes, and installs updates. See [docs/PLAN.md](docs/PLAN.md).

This folder holds the data layer (Phase 2) and the window (Phase 3).

## Crates

| Crate | What it does | I/O |
| --- | --- | --- |
| `ogpm-manifest` | Versions, asset classification, installer choice, highlights from notes, checksums, the `opengrid-manifest.json` schema | none |
| `ogpm-updater` | GitHub REST client with ETag cache, checksum fill-in, verified downloads | network, files |
| `ogpm-scan` | Finds installed bundles and reads their versions: Info.plist, moduleinfo.json, PE VERSIONINFO | files |
| `ogpm` (cli) | `ogpm check` and `ogpm show REPO`, using `catalog.json` | all |
| `ogpm-app` | The window (`ogpm-gui`), built on goodlookindri-shell: plugin list, details, install or update, manager self-update | all |

## The window

```sh
cargo run -p ogpm-app --bin ogpm-gui                 # live: checks opengrid.studio and this Mac's plugins
cargo run -p ogpm-app --bin ogpm-gui -- --demo       # fixed data, no network
cargo run -p ogpm-app --bin ogpm-gui -- --dry-run    # installers are printed, not opened
```

Pressing **Install** or **Update** downloads the file and checks its SHA-256 against the release's
digest. It is kept only if the digest matches.

- **macOS pkg** (schema 2 manifest, a `.pkg` archive): the button becomes **Install X**. The app runs
  the pkg with `installer -pkg` after the administrator prompt. The pkg removes the older versions
  of the plugin first, then installs into `/Library/Audio/Plug-Ins/...` and
  `/Library/Application Support/Avid/Audio/Plug-Ins`.
- **Windows zip** (schema 2 manifest): the button becomes **Install X**. The app unpacks the zip and
  copies each listed path into `C:\Program Files\Common Files\...` (VST3, CLAP, LV2, and AAX under
  `Avid\Audio\Plug-Ins`), replacing the old copy. Windows asks through UAC. CLAP copies in
  `%LOCALAPPDATA%\Programs\Common\CLAP` are detected too.
- **Other releases** (DMG, MSI or setup EXE): the button becomes **Open installer**, which hands
  the file to the system. macOS zips from older releases still unpack and copy as before.

The app never sees the administrator password.

The manager checks its own release on the site index (`OGPM_SELF_REPO`, default
`MistaMin/OpenGridPluginManager`) and offers its installer the same way. The same `ogpm` CLI and
`catalog.json` drive both the window and `ogpm check`; the catalogue is compiled into the binaries,
so adding a plugin needs a new build.

## Building

The window depends on goodlookindri-shell and goodlookindri from `MistaMin/GoodLookinDri` (private),
pinned to revision `d8311fa`. You need git access to that repository.

## Universal build (macOS 10.6.8 to current)

`scripts/build_universal.sh` builds both slices and combines them with `lipo` into `dist/`:

- **x86_64, macOS 10.6.8 and later.** Built with the pinned Rust 1.74 nightly and std from source
  (`targets/x86_64-apple-darwin.json`), using `targets/legacy-Cargo.lock` so the dependencies compile
  on that toolchain. The build replaces the system `getentropy` (which only exists from 10.12) with a
  copy that reads `/dev/urandom`, so the binary imports nothing newer than 10.6.
- **arm64, macOS 11.0 and later** (Apple silicon, stable Rust).

Requires `rustup toolchain install nightly-2023-09-01 -c rust-src` and the `aarch64-apple-darwin`
target. Run the script from the repository root.

`scripts/package_release.sh` then assembles `OpenGrid Plugin Manager.app` from `dist/ogpm-gui` and
`dist/AppIcon.icns`, signs it with the Developer ID Application certificate, builds and signs
`dist/OpenGrid-Plugin-Manager-<version>-macos.pkg` with the Developer ID Installer certificate, and
writes `dist/opengrid-manifest.json` (schema 2) plus a `SHA256SUMS` covering the installer. Pass
`--skip-notarize` to stop after signing, and `--highlights notes.json` (a JSON array of short
strings) so the update shows what's new.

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
  in place. Verified: offline tests, live checks of the nine catalogue plugins, and the installed
  versions on the development Mac.
- Phase 3 (window): the list, details, download and verify, hand-off and manager update are in
  place. Verified by 29 unit tests (14 of them the model), 11 click-driven flow tests against a local
  stand-in for GitHub (checks, a verified update, a checksum failure, a missing checksum, the list
  scrolling to the last catalogue plugin), and a live window smoke run.
  Installers were not actually opened; hand-off commands are checked as data, and dry-run prints them.
  The window has not been seen on Windows, and the layout is a fixed 960 x 750, scaled down on
  Windows when the screen cannot fit it.
- Bundle installs: the archive's unpacking and install script are tested against a temporary root,
  and the end-to-end flow (download, verify, install) runs against a local server. The real
  administrator prompt, the Windows script and the AudioUnit rescan on a real Mac are not tested.
  Uninstall and rollback are not built.
- Not yet verified: the Windows reader on a real Windows machine, the 10.6 build of these crates
  (`ureq` uses rustls, which the legacy toolchain may not compile), and `opengrid-manifest.json`
  (no release has one yet; it arrives with Phase 4).
