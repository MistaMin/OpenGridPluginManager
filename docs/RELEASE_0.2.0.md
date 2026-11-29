**Beta.** OpenGrid Plugin Manager 0.2.0 installs, updates and removes OpenGrid's audio plugins. This
release has a new window, runs on Linux, and comes for Windows and Linux as well as macOS. It is
beta software: the first Windows and Linux release, and a new window on every system.

![The manager with HybridEQ selected](https://raw.githubusercontent.com/MistaMin/OpenGridPluginManager/main/docs/images/window.png)

## What's new

- A new window: plugin cards with pictures, installed and latest versions side by side, status lamps.
- Linux: plugins install into your own folders (`~/.vst3`, `~/.clap`, `~/.lv2`), no password needed.
- The manager itself now comes for Windows and Linux too.
- A failed update puts the previous version back, and install paths are checked.
- Fixes for partial installs, interrupted downloads, prerelease order and Windows setup programs.

The full list is in [CHANGELOG.md](https://github.com/MistaMin/OpenGridPluginManager/blob/main/CHANGELOG.md).

## Install

| System | File | |
| --- | --- | --- |
| macOS 10.6.8 or later, Intel and Apple silicon | `OpenGrid-Plugin-Manager-0.2.0-macos.pkg` | Signed with Developer ID and notarized by Apple. Installs the app into Applications. |
| Windows 10 or 11, x64 | `OpenGrid-Plugin-Manager-0.2.0-windows-x64-setup.exe` | Installs into Program Files with a Start menu entry. **Not code-signed**: Windows asks before the first run; choose More info, then Run anyway. |
| Linux x86_64, glibc 2.34 or later, X11 or XWayland | `OpenGrid-Plugin-Manager-0.2.0-linux-x86_64.tar.gz` | Unpack it and run `./install.sh` (installs into `~/.local`, with a menu entry); `./install.sh --uninstall` removes it. Needs libX11. |

Users of 0.1.x on macOS are offered this update in the manager itself.

## Checks

Each platform was built and tested on its own system from commit `e59a2c3` (tree `90e632d`):

- **macOS** 15.7.5 on Apple silicon, Rust 1.98.0, and the Rust 1.74 nightly for the 10.6.8 slice:
  113 tests pass. The app is universal (x86_64 for macOS 10.6 and later, arm64 for 11 and later).
  The installer is signed with Developer ID, notarized by Apple (accepted) and stapled; Gatekeeper
  accepts it; its payload holds only the app.
- **Windows 11 Pro** (build 26200), Rust 1.100.0 with MSVC: 104 tests pass, including the PowerShell
  install and removal scripts. The setup program installs the app with a Start menu entry and an
  uninstall entry, and its uninstaller removes everything; the window draws on the desktop.
- **Linux** x86_64 (kernel 7.2, glibc 2.44), Rust 1.100.0: 112 tests pass. `install.sh` installs
  into a test prefix with the menu entry and icon, the window runs under XWayland, and
  `--uninstall` removes it. The live app installed HybridEQ 2.0.0 from opengrid.studio into a test
  home folder and removed it again.
- The release manifest is read by this version and by 0.1.5; managers from 0.1.3 on accept it.

## Known limits

- The Windows installer is not code-signed, and the window's title bar on Windows shows a plain icon
  (the Start menu entry has the app icon).
- There is no Linux build for ARM (aarch64) and no native Windows on ARM build.
- Linux needs an X11 or XWayland session; a Wayland session without XWayland cannot show the window.
- The Linux glibc floor (2.34) comes from the binary's symbol versions; the build was run on glibc
  2.44 only.
- The macOS 10.6.8 to 10.15 lane is built and checked for its imports, not run on such a system for
  this release.
- Plugins installed by hand on Linux show "version unknown" until the manager installs them once.

## Files

| File | Size | SHA-256 |
| --- | --- | --- |
| `OpenGrid-Plugin-Manager-0.2.0-linux-x86_64.tar.gz` | 4 061 759 bytes | `0e5092c691bf34ec06c682f80fa5045101858220c567c2117f17f94725699a54` |
| `OpenGrid-Plugin-Manager-0.2.0-macos.pkg` | 5 165 395 bytes | `7c498c0891fe17bd706a7f5fd37e362de8f777a74e5ecf286afd85d7b006bd9f` |
| `OpenGrid-Plugin-Manager-0.2.0-windows-x64-setup.exe` | 4 076 366 bytes | `7c1619950be317842d84c0b71fbda1bad3da1d68315fccb7d06a7cb8160eaad9` |
| `opengrid-manifest.json` | | the manifest the manager reads |
