# OpenGrid Plugin Manager

**Installs, updates and removes OpenGrid's audio plugins on macOS, Windows and Linux. By OpenGrid.**

![The manager with HybridEQ selected: plugin cards on the left, the plugin's picture, installed and latest versions and what is new on the right](docs/images/window.png)

| An update waiting |
| --- |
| ![Blue Channel 0.1.0 installed, 1.1.0 available, with the changes since 0.1.0 and the Update button](docs/images/update.png) |

## Version 0.2.0 (beta)

0.2.0 is beta software: the first release for Windows and Linux, and a new window on every system.
Please report problems on the [issues page](https://github.com/MistaMin/OpenGridPluginManager/issues).

- A new window: plugin cards with pictures, installed and latest versions side by side, status lamps.
- Linux: plugins install into your own folders (`~/.vst3`, `~/.clap`, `~/.lv2`), no password needed.
- The manager itself now comes for Windows and Linux too.
- Safer installs: a failed update puts the previous version back, and install paths are checked.
- Fixes for partial installs, interrupted downloads, prerelease order and Windows setup programs.

## Download

| System | Installer | What it does |
| --- | --- | --- |
| macOS 10.6.8 or later, Intel and Apple silicon | [OpenGrid-Plugin-Manager-0.2.0-macos.pkg](https://github.com/MistaMin/OpenGridPluginManager/releases/download/v0.2.0/OpenGrid-Plugin-Manager-0.2.0-macos.pkg) | Puts the app in Applications. Signed with Developer ID and notarized by Apple. |
| Windows 10 or 11, x64 | [OpenGrid-Plugin-Manager-0.2.0-windows-x64-setup.exe](https://github.com/MistaMin/OpenGridPluginManager/releases/download/v0.2.0/OpenGrid-Plugin-Manager-0.2.0-windows-x64-setup.exe) | Installs into Program Files with a Start menu entry. Not code-signed, so Windows asks before the first run: choose **More info**, then **Run anyway**. |
| Linux x86_64, glibc 2.34 or later, an X11 or XWayland desktop | [OpenGrid-Plugin-Manager-0.2.0-linux-x86_64.tar.gz](https://github.com/MistaMin/OpenGridPluginManager/releases/download/v0.2.0/OpenGrid-Plugin-Manager-0.2.0-linux-x86_64.tar.gz) | Unpack it and run `./install.sh`: installs into `~/.local` for you, with a menu entry. `./install.sh --uninstall` removes it. |

Every file is listed with its SHA-256 on the [release page](https://github.com/MistaMin/OpenGridPluginManager/releases/tag/v0.2.0).
Not available yet: Linux on ARM (aarch64), a native Windows on ARM build, and Wayland sessions
without XWayland.

## Using it

The manager lists every OpenGrid plugin, with the version you have in each format, the latest
release and what changed since your version. It reads the plugins from `opengrid.studio`, and new
plugins on the site appear by themselves.

- **Install** or **Update** downloads the installer, checks its SHA-256 against the release, and
  installs it. The file is kept only if the check passes.
- **Update all** updates every plugin that has an update, one after the other.
- **Remove selected** and **Remove all** delete installed plugins. Both first show what they
  will delete; nothing is removed until you click the red button in that question.
- The manager updates itself the same way (the button at the top right).
- **Check now** asks the site again; the manager also checks every half hour while it is open.

Where plugins go:

| System | Folders | Password |
| --- | --- | --- |
| macOS | `/Library/Audio/Plug-Ins/{VST3,Components,CLAP,LV2}`, `/Library/Application Support/Avid/Audio/Plug-Ins` | The system asks for an administrator password; the manager never sees it. |
| Windows | `C:\Program Files\Common Files\{VST3,CLAP,LV2}` | The plugin's own setup program asks. |
| Linux | `~/.vst3`, `~/.clap`, `~/.lv2` (also found in `/usr/lib/...` and `/usr/local/lib/...`) | None, except to remove a copy from a system folder. |

On Linux the plugin files carry no version number, so the manager notes what it installed and
shows it while the files are unchanged. A plugin you installed by hand shows "version unknown" until
the manager installs it once.

## Build from source

A Rust workspace. The window uses goodlookindri and goodlookindri-shell from
`MistaMin/GoodLookinDri` (private), pinned to revision `d8311fa`, so building needs git access to
that repository.

| Crate | What it does |
| --- | --- |
| `ogpm-manifest` | Versions, asset classification, installer choice, highlights, checksums, the `opengrid-manifest.json` schema (no I/O) |
| `ogpm-updater` | Client for the site index and GitHub, with an ETag cache, checksum fill-in and verified downloads |
| `ogpm-scan` | Finds installed bundles and reads their versions: Info.plist, moduleinfo.json, PE VERSIONINFO, and the manager's own record of what it installed |
| `ogpm` (cli) | `ogpm check` and `ogpm show REPO` |
| `ogpm-app` | The window, `ogpm-gui`: install, update, remove, self-update |

```sh
cargo run -p ogpm-app --bin ogpm-gui                 # live: checks opengrid.studio and this machine
cargo run -p ogpm-app --bin ogpm-gui -- --demo       # fixed data, no network
cargo run -p ogpm-app --bin ogpm-gui -- --dry-run    # installers are printed, not run
cargo run -p ogpm -- check                           # the same check in the terminal
cargo test --workspace                               # offline tests
cargo test --workspace -- --ignored --nocapture      # live tests against the site and GitHub
```

The catalogue (`catalog.json`) is compiled in. Responses are cached in
`~/Library/Caches/OpenGrid Plugin Manager` (macOS), `%LOCALAPPDATA%\OpenGrid Plugin Manager\Cache`
(Windows) or `~/.cache/ogpm` (Linux); `OGPM_CACHE` changes that. `OGPM_INDEX` points at another
site index (`github` reads GitHub's releases), `OGPM_SELF_REPO` at another repository for the
manager's own update.

### Releases

Each platform is built on its own system, from the same commit.

- **macOS** (on a Mac): `scripts/build_universal.sh` builds the x86_64 slice for macOS 10.6.8 and
  later (the pinned Rust 1.74 nightly with std from source, `targets/x86_64-apple-darwin.json` and
  `targets/legacy-Cargo.lock`; it swaps the system `getentropy`, which needs 10.12, for one that
  reads `/dev/urandom`) and the arm64 slice for macOS 11, and joins them with `lipo` into `dist/`.
  It needs `rustup toolchain install nightly-2023-09-01 -c rust-src` and the `aarch64-apple-darwin`
  target. `scripts/package_release.sh` then signs the app, builds and signs
  `dist/OpenGrid-Plugin-Manager-<version>-macos.pkg`, and notarizes and staples it
  (`--skip-notarize` stops after signing).
- **Windows** (on Windows): `scripts\build_win.bat` builds and tests with the MSVC x64 toolchain and
  makes `dist\OpenGrid-Plugin-Manager-<version>-windows-x64-setup.exe` with Inno Setup
  (`installer/windows/OpenGridPluginManager.iss`).
- **Linux** (on Linux): `scripts/package_linux.sh` builds and tests, and packs
  `dist/OpenGrid-Plugin-Manager-<version>-linux-<arch>.tar.gz` with `install.sh`, the desktop entry
  and the icon (`packaging/linux/`). It needs the X11 development package (`libx11-dev` or
  `libX11-devel`) and prints the oldest glibc the build runs on. The shell has no Linux window, so
  the app opens its own X11 window (`app/src/x11.rs`) and reads the HiDPI scale from `Xft.dpi`. To
  try it on a Mac with an X11 server in `/opt/X11`:
  `RUSTFLAGS="-L /opt/X11/lib" cargo run -p ogpm-app --features x11 -- --demo` with `DISPLAY` set.

The three installers go into one release folder,
`Release Binaries/MistaMin/OpenGridPluginManager/<version>/`, and
`scripts/make_manifest.py <folder> --highlights notes.json --linux-glibc <version>` writes its
`opengrid-manifest.json`. `scripts/make_index.py` and `scripts/publish_site.sh` build and upload the
site index. Icons come from `app/resources/AppIcon.svg` (`scripts/build_icon.sh`), the plugin banners
from the plugins' screenshots (`scripts/make_previews.py`), and `THIRD_PARTY_LICENSES.md` from the
dependency tree (`scripts/third_party.py`).

## License

The source is MIT licensed ([LICENSE](LICENSE)), copyright Marcos Quirino Deida. The released
programs include the libraries and the font listed in [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md),
under their own licences.

VST is a trademark of Steinberg Media Technologies GmbH. Audio Units is a trademark of Apple Inc.
AAX and Pro Tools are trademarks of Avid Technology, Inc. CLAP and LV2 are open plugin standards.
