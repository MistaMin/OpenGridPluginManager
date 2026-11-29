# 0.2.0 release (beta), 2026-11-29

Source: commit `e59a2c3`, tree `90e632d`. Each platform was built and tested on its own machine from
a clean copy of that commit.

| Platform | Machine | Toolchain | Tests | Installer |
| --- | --- | --- | --- | --- |
| macOS | macOS 15.7.5, Apple silicon | Rust 1.98.0; Rust 1.74 nightly for the 10.6.8 slice | 113 passed, 8 live tests skipped (`macos-tests.log`) | `OpenGrid-Plugin-Manager-0.2.0-macos.pkg`: universal app (x86_64 for 10.6, arm64 for 11), Developer ID signed, notarized (accepted), stapled, Gatekeeper accepts, no AppleDouble entries (`macos-build.log`, `macos-package.log`) |
| Windows | Windows 11 Pro 10.0.26200, x64 | Rust 1.100.0, MSVC, Inno Setup 7 | 104 passed, 8 skipped (`windows-build-and-tests.log`) | `...-windows-x64-setup.exe`: silent install, Start menu and uninstall entries, the CLI reads the installed plugins, uninstall leaves nothing (`windows-install-test.log`); not code-signed |
| Linux | x86_64, kernel 7.2, glibc 2.44 | Rust 1.100.0 | 112 passed, 8 skipped (`linux-build-and-tests.log`) | `...-linux-x86_64.tar.gz`: `install.sh` into a prefix, the window runs under XWayland, `--uninstall` removes it (`linux-install-test.log`); needs glibc 2.34 (newest non-weak symbol) and libX11 |

Also checked by hand during the release:

- The live app on Linux downloaded HybridEQ 2.0.0 from opengrid.studio, verified it, installed
  VST3, CLAP and LV2 into a test home, read the recorded version back ("up to date"), and removed it.
- The window draws on Windows 11 (desktop session) and on Linux (XWayland).
- `opengrid-manifest.json` is read by this version and by the 0.1.5 command-line tool from a local
  copy of the site; every manager from 0.1.3 on accepts its fields.

Not checked: macOS 10.6.8 to 10.15 at run time, Windows on ARM, Linux on ARM, Linux with a glibc
older than 2.44, Wayland without XWayland.

Files: `SHA256SUMS`, `opengrid-manifest.json` and `highlights-0.2.0.json` are the published ones.
