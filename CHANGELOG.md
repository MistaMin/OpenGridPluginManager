# Changelog

## Unreleased

### Fixed

- A double-click on **Remove selected** or **Remove all** no longer confirms the removal. Both now
  open a question with its own Remove and Cancel buttons, and act when the mouse is released.

## 0.2.0 (2026-11-29, beta)

### New

- A redesigned window: plugin cards with each plugin's initials and status, a picture of the selected
  plugin, installed and latest versions side by side with the installed formats, lamps for the
  modern and legacy builds, and a status display that shows when work is running or failed.
- Linux: an X11 window (XWayland on Wayland desktops) with HiDPI scaling; plugins found in
  `~/.vst3`, `~/.clap`, `~/.lv2` and the system folders; `.tar.gz` releases installed into the
  user's folders without a password; the installed version remembered, since Linux bundles carry
  none.
- The manager is released for Windows (x64 setup program) and Linux (x86_64 `.tar.gz` with
  `install.sh`) as well as macOS.
- A plugin's minimum system is shown as "Needs macOS / Windows / glibc x or later".

### Changed

- A failed update puts the previous version of every bundle back.
- Removing a bundle that cannot be deleted reports a failure instead of "Removed".
- Install paths in a manifest must be one bundle in a known plug-in folder.
- An installed plugin is judged by its oldest copy, and a copy whose version cannot be read shows as
  installed with an unknown version.
- The site index is read once per check; checksum listings once per release.
- The command-line tool has the catalogue built in.

### Fixed

- A Windows setup program that lists its install paths is opened, not unpacked as a zip.
- `.tar.gz` downloads keep their exact bytes, so they match their published SHA-256.
- A manifest entry for a disk image or setup program without an install list is accepted.
- A download that finishes after a newer release was found is not installed under the new version.
- Builds for the other processor and builds that need a newer system are no longer offered.
- The real Windows version is read; `beta.10` sorts after `beta.2`; a stable release sorts after its
  prereleases on the site index.
- Downloads and the cache no longer share one temporary file name.

## 0.1.5 and earlier

See the git history.
