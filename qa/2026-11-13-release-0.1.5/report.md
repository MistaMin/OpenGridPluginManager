# OpenGrid Plugin Manager — QA and release 0.1.5

Date: 2026-11-13
Repo: /Volumes/Developer/OpenGrid/OpenGrid Plugin Manager, `main` @ f054f7a, clean
Machine: macOS, Apple silicon (ARM64), 1920x1080

## Scope

The manager is a standalone app, not a plugin, so the plugin skill's parameter/GUI-binding
and DAW checks do not apply. The scope below comes from `docs/PLAN.md`, `README.md` and the
Engineering Wiki page `plugin-manager.md`.

| # | Promised behaviour | Evidence | Result |
|---|---|---|---|
| 1 | Lists every plugin in `catalog.json` (9) | `ogpm check`; scroll test; live window screenshot | PASS |
| 2 | Compares installed with latest, shows status | CLI output for 9 plugins; GUI detail panel | PASS |
| 3 | Shows highlights / changes since installed | GUI detail panel (live + demo renders) | PASS |
| 4 | Install/update downloads, verifies SHA-256, keeps only a match | `app/tests/flows.rs` verified update, checksum failure, missing checksum | PASS |
| 5 | Hands off to the official installer | unit tests for pkg/zip/msi/exe commands; `--dry-run` prints them | PASS (data only) |
| 6 | Manager self-update from its own release | live window at 0.1.4: "up to date"; 0.1.5 with the same published 0.1.4 takes the same branch (`status_line`, model test) | PASS |
| 7 | Discovers plugins published after the build | live window: "New on the site: RadarVU." | PASS |
| 8 | Universal build, macOS 10.6.8 + 11.0 | `lipo -info`; `otool -l` minos 10.6 / 11.0 | PASS |
| 9 | App icon in the bundle | 10 sizes from `AppIcon.svg`, alpha, `CFBundleIconFile`, signed bundle | PASS |
| 10 | Window layout fits at 960x750 and 2x | `--render` 1x and 2x, live window, smoke | PASS |
| 11 | Windows lane | needs a Windows machine | SKIPPED |
| 12 | Real admin install / UAC | needs the password; not attempted | SKIPPED |
| 13 | Notarization | `notarytool` 403, Apple agreement expired | FAIL (blocked) |
| 14 | Runs on macOS 10.6.8 | no 10.6 machine; static symbol check only | SKIPPED |

Scope: 14 items, 10 verified, 1 failed, 3 skipped.

## Builds

- Commit a16ccbe, working tree clean, 8 commits ahead of `origin/main` (nothing pushed).
- `cargo test --workspace`: 90 passed, 0 failed, 8 ignored (the live suite).
- `cargo test --workspace -- --ignored`: 8 ran, all ok; one, `a_release_zip_installs_every_path_its_manifest_lists`,
  prints SKIPPED because `OGPM_TEST_ZIP` / `OGPM_TEST_MANIFEST` are not set. Counted as SKIPPED, not PASS.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo fmt --check`: 347 hunks in 32 files. The repo does not follow rustfmt (257 hunks even at
  width 120); formatting is manual. Not a release blocker; recorded as a finding.
- `scripts/build_universal.sh`: x86_64 minos 10.6, arm64 minos 11.0, no post-10.6 imports in either
  x86_64 slice (`getentropy`, `clock_gettime`, `os_log`, `os_unfair`, `__tlv_`, `copyfile`: 0).
- `scripts/package_release.sh --skip-notarize`: signed .app (hardened runtime, timestamped), signed
  .pkg, `opengrid-manifest.json`, SHA256SUMS.

## Checks

| Check | Result |
|---|---|
| Offline suite (90 tests) | PASS |
| Live suite (GitHub, downloads, installed scan) | PASS |
| Clippy -D warnings | PASS |
| rustfmt | NOT ADOPTED (finding) |
| CLI end-to-end, 9 catalogue plugins | PASS |
| New catalogue entry resolves (OpenGridder) | PASS after repo-key fix |
| GUI live window | PASS |
| GUI deterministic render 1x and 2x | PASS |
| List scrolls to the last plugin | PASS (new test) |
| Window smoke `--smoke 1500` | PASS (7 frames, 960x750, >=64 colours) |
| Universal slices and minimum OS | PASS |
| Icon: sizes, alpha, plist, in signed bundle | PASS |
| App bundle signature (hardened runtime) | PASS |
| Installer signature (Developer ID Installer) | PASS |
| SHA256SUMS verify | PASS |
| Gatekeeper on app and pkg | FAIL: unnotarized (expected) |
| Notarization | FAIL: HTTP 403, agreement expired |

## Fixes made

1. `catalog.json`: the OpenGridder entry pointed at `MistaMin/OpenGridder-Plugins`, which does not
   exist; the site index publishes `MistaMin/OpenGridder`. Before the fix the row read
   "latest unavailable"; after it, 0.1.0-alpha resolves and the status is "installed copy is newer
   than the release" (0.1.1-alpha is installed).
2. `crates/updater/tests/live.rs`: the download test pinned `HybridEQ-1.6.13-linux-aarch64.sha256`,
   which left the latest release and turned the live suite red. It now takes the smallest digested
   asset on whatever release is latest.
3. `app/tests/zip_install.rs`: the manifest install check panicked without its two fixture
   variables; it now prints SKIPPED and returns.
4. `app/tests/flows.rs`: added `the_list_scrolls_to_reach_the_last_catalogue_plugin`, because 9
   plugins no longer fit in the 460 px list. It drives the wheel and clicks the bottom row.
5. `README.md`: window is 960x750 (not 880x560), nine plugins (not four), the manager is published
   on the site index (not "not published yet"), and the packaging script is documented.
6. `scripts/package_release.sh`: new. The .app/.pkg/signing/notarization/manifest steps were manual
   and undocumented; they are now one script.
7. `scripts/package_release.sh --highlights FILE`: the manifest's highlights array was empty, so an
   update would offer no "what's new"; it is now supplied from a JSON array and 0.1.5 carries two lines.
8. Engineering Wiki `plugin-manager.md`: version, commit, 9 plugins, index-first lookups, the new
   scripts, and the notarization blocker.

## Not done / needs the user

- **Notarization is blocked.** `xcrun notarytool submit ... --keychain-profile AC_NOTARY` returns
  HTTP 403: "A required agreement is missing or has expired." The account holder must accept the
  current Apple Developer Program agreement in App Store Connect. Signing is unaffected.
- Nothing was uploaded and nothing was pushed. `origin/main` is 8 commits behind.
- Real install with the administrator prompt, Windows lane, macOS 10.6.8 runtime, and the AudioUnit
  rescan were not tested (no machine or no password).
- `dist/` holds the signed but unnotarized 0.1.5 candidate (`OpenGrid-Plugin-Manager-0.1.5-macos.pkg`,
  `opengrid-manifest.json`, `release/`). It is staged for the site, not published, and its hashes change
  when the package is notarized and stapled, so rerun `scripts/package_release.sh` without
  `--skip-notarize` before uploading.
- The demo fixtures still show hybridEQ 1.6.13 / 1.6.10 and "Manager 0.1.5: GitHub answered 404" in
  demo mode; demo data is a fixed fixture, so this is cosmetic but it looks like a live failure.
- OpenGridder 0.1.1-alpha is installed but only 0.1.0-alpha is published on the site index.
