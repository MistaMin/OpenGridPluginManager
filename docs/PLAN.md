# OpenGrid Plugin Manager: plan

A desktop app that lists every public OpenGrid plugin, compares the latest public GitHub release with what is installed, shows a short list of new features, and installs updates.

Written in Rust. The GUI is GoodLookinDri, painted over a small host framework (below, "the shell") that owns the window, rasteriser, text and input.

## Supported systems

| Lane | Systems | CPU | Toolchain |
| --- | --- | --- | --- |
| macOS modern | 10.11 to 27 | universal arm64 + x86_64 | stable Rust |
| macOS legacy | 10.6.8 to 10.10 | x86_64 (i386 optional, for 32-bit-only Macs) | pinned older Rust, custom target, `build-std` |
| Windows | 7 SP1 to 11 | x64, x86, arm64 | `*-win7-windows-msvc` targets (one binary covers 7 to 11) |

Notes:

- macOS 27 runs on Apple silicon only, so the modern lane's arm64 slice is the one that matters there.
- Current Rust std targets macOS 10.12 at the lowest. The legacy lane needs a custom target (`x86_64-apple-macosx10.6.0`, `has-thread-local: false`, because dyld on 10.6 has no thread-local variables) and an older pinned toolchain whose std avoids 10.7+ calls such as `clock_gettime`. It also needs a linker and SDK that can still target 10.6. **Phase 0 proves this before anything else is built on it.**
- The current plugins need macOS 11 or later. On older systems the app still runs, lists the plugins and their notes, and shows "Requires macOS 11" instead of an Install button. Each manifest entry carries its own `min_os`, so a future plugin build for older systems works without an app change.
- The core crates keep a minimum Rust version low enough for the legacy lane. CI builds every lane on every push.

## Repositories and crates

```
GoodLookinDri/                     (existing repo, becomes a workspace)
  goodlookindri/                   unchanged core: design CSV, Scene, knobs, plates, meters
  goodlookindri-shell/             NEW: the host framework
OpenGrid Plugin Manager/           (new repo)
  crates/manifest/                 manifest + catalogue types, version compare (no I/O)
  crates/updater/                  GitHub client, cache, download, sha256, install hand-off
  crates/scan/                     finds installed plugin bundles and reads their versions
  app/                             the GUI, built on goodlookindri-shell
  tools/make-manifest/             CLI that writes opengrid-manifest.json for a release
```

The shell is not plugin code, so it can sit beside the core crate in the GoodLookinDri workspace. The core crate stays standard-library only.

## The shell (goodlookindri-shell)

What GoodLookinDri says it does not do, the shell does:

- **Window and event loop.** Win32 (`CreateWindowEx`, `WM_PAINT`, `StretchDIBits`): works from Windows 7 to 11 with no GPU. Cocoa through the Objective-C runtime (`NSWindow`, an `NSView` subclass whose `drawRect:` blits a `CGImage`): works from 10.6 to 27. No Metal or OpenGL, so no driver problems on old machines or VMs.
- **Software rasteriser.** Replays every `scene::Cmd` (gradients, round rects, arcs, polygons, clips) into an RGBA framebuffer with anti-aliasing. Pure Rust (tiny-skia, or our own if its MSRV is too new for the legacy lane). This is also the "raster backend" GoodLookinDri's own plan lists as missing, and gives it pixel tests against the gallery images.
- **Text.** Rasterises `Cmd::Text` with a bundled open-source font (SIL OFL, licence file shipped). Adds measurement, wrapping and ellipsis, which release notes need.
- **HiDPI.** Retina backing scale on macOS 10.7+, per-monitor DPI on Windows 8.1+, plain 1x on older systems.
- **Input and hit-testing.** Mouse, wheel, keyboard focus, Tab order. Hit regions recorded next to the commands.
- **App widgets** drawn with GoodLookinDri parts: push buttons and lamps (`switches`), plates (`hardware`), progress bar (LED ladder from `meters`), scrolling list, text block, status readout.
- **Timers and redraw** on the UI thread; background work (network, hashing) on worker threads that post results back.

Gaps checked against GoodLookinUI: its JUCE adapter supplies window, text and hit-testing through JUCE, so those come from the shell here. Its Studio and LookStudio inspector patterns are the reference if the manager later gets a development inspector.

## Release data: the manifest

Every plugin release adds one asset, `opengrid-manifest.json`, written by `tools/make-manifest` (called from Make-Plugin-Release):

```json
{
  "schema": 1,
  "plugin": "HybridEQ",
  "id": "org.opengrid.hybrideq",
  "version": "1.6.13",
  "released": "2026-10-17",
  "highlights": [
    "Signed AAX build in the macOS installer",
    "Direct toggle controls"
  ],
  "bundles": {
    "vst3": "HybridEQ.vst3",
    "au": "HybridEQ.component",
    "clap": "HybridEQ.clap",
    "aax": "HybridEQ.aaxplugin"
  },
  "assets": [
    { "os": "macos", "arch": ["arm64", "x86_64"], "min_os": "11.0",
      "kind": "pkg", "name": "HybridEQ-Installer.pkg", "sha256": "…" },
    { "os": "windows", "arch": ["x64"], "min_os": "10.0",
      "kind": "msi", "name": "HybridEQ-1.6.13-x64.msi", "sha256": "…" }
  ]
}
```

- `highlights`: three to five short lines, the "new features" the app shows. The app also offers the full release notes.
- Releases without a manifest (everything published so far) fall back to: version from the tag, highlights from the first bullets under a "What's new" heading or the first bullets in the body, and asset choice by filename patterns. Those entries are marked "no checksum" when no `.sha256` asset exists.

## Which plugins appear

Public repositories under MistaMin with the GitHub topic `opengrid-plugin`. Adding the topic to a public repo is how a plugin joins the list; private repos are never shown. A small `catalog.json` in the manager's own repo can override display names, order, or hide a repo.

## Latest public version

- `GET /repos/{owner}/{repo}/releases/latest` returns the newest published release that is not a draft or pre-release, which is exactly "latest publicly available".
- For "what's new since your version", `GET /releases?per_page=30`, keep non-draft, non-pre-release entries newer than the installed version, and merge their highlights newest first.
- No token: the anonymous limit is 60 requests an hour per IP. Every response is cached with its ETag, and a `304 Not Modified` does not count against the limit. Checks run at launch and then at most every 6 hours.
- HTTPS uses rustls with bundled Mozilla roots. The operating system's TLS is not used: Windows 7 without updates and macOS 10.6 cannot do the TLS 1.2+ that GitHub requires, and their root stores are out of date.

## Installed versions

Scans the standard folders for the bundle names in the manifest:

- macOS: `/Library/Audio/Plug-Ins/{VST3,Components,CLAP,LV2}`, the same under `~/Library`, and `/Library/Application Support/Avid/Audio/Plug-Ins`. Version from the bundle's `Info.plist` (`CFBundleShortVersionString`).
- Windows: `%CommonProgramFiles%\VST3`, `\CLAP`, `\LV2`, `\Avid\Audio\Plug-Ins`. Version from the PE `VERSIONINFO` of the module, or `moduleinfo.json` inside the VST3 bundle.

Each plugin shows one of: Not installed, Up to date, Update available (with highlights), Requires newer OS, or Mixed versions (formats on different versions).

## Installing

1. Download the asset into the app's cache folder and check its sha256 against the manifest. A mismatch stops the install.
2. Hand off to the official installer: macOS opens the `.pkg` in Installer (the user approves with their own password); Windows runs the `.msi` or setup `.exe`, and Windows shows the UAC prompt.
3. Rescan and update the list.

The app never asks for or stores the user's password. Installing loose bundles from the zip archives, without the installer, can come later as an option.

The manager updates itself the same way, from its own repository's releases.

## Screens

One window: a plate with the plugin list (name, installed version, latest version, status lamp, Install/Update button). Selecting a plugin shows its highlights and a "Full release notes" link. A status readout shows last check time and rate-limit state. Scales with the window.

## Phases

0. **Toolchain spike.** A "hello window" built by CI for all three lanes, opening a window and drawing one GoodLookinDri knob. Run on real or virtual 10.6.8, 10.12, current macOS, Windows 7 SP1 and Windows 11. Decide tiny-skia versus our own rasteriser by the legacy MSRV.
1. **Shell.** Rasteriser for every `Cmd`, text, input, widgets. Pixel tests against GoodLookinDri's gallery images.
2. **Data.** Manifest crate, GitHub client with ETag cache, fallback parser, scanner. Tested against the current public releases.
3. **App.** List, detail, download, checksum, installer hand-off, self-update.
4. **Release side.** `make-manifest` in Make-Plugin-Release; add the manifest to new releases of HybridEQ, OpenPreamp, Blue Channel and Tube Channel; add the `opengrid-plugin` topic.
5. **Qualification.** Signed and notarised macOS builds (modern lane; the legacy lane is signed but cannot be notarised for 10.6), signed Windows builds, test pass on every listed system.

## Open questions

- App and shell crate names.
- Whether Linux joins later (the releases already have Linux assets).
- A 10.6.8 machine or VM for testing. CI cannot run 10.6.
