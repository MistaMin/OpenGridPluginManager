#!/bin/bash
# Packages the built manager as a signed (and, unless --skip-notarize, notarized) macOS installer.
#
# Usage: scripts/package_release.sh [--skip-notarize]
# Run scripts/build_universal.sh first; this reads dist/ogpm-gui, dist/AppIcon.icns and Cargo.toml.
# Output: dist/OpenGrid-Plugin-Manager-<version>-macos.pkg and dist/SHA256SUMS. The release's
# manifest, with the Windows and Linux installers beside the pkg, comes from scripts/make_manifest.py.
# Needs: Developer ID Application and Developer ID Installer in the keychain, notarytool profile
# AC_NOTARY for notarization, and the icon (scripts/build_icon.sh).
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
DIST="$ROOT/dist"
NOTARIZE=1
while [ $# -gt 0 ]; do
  case "$1" in
    --skip-notarize) NOTARIZE=0 ;;
    *) echo "unknown argument: $1" >&2; exit 1 ;;
  esac
  shift
done

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)
APP_SIGN="Developer ID Application: Marcos Deida (ZQYU67JUBH)"
PKG_SIGN="Developer ID Installer: Marcos Deida (ZQYU67JUBH)"
PKG_ID="com.opengrid.pluginmanager.pkg"
BUNDLE_ID="com.opengrid.pluginmanager"
NAME="OpenGrid Plugin Manager"
PKG="$DIST/OpenGrid-Plugin-Manager-$VERSION-macos.pkg"

[ -x "$DIST/ogpm-gui" ] || { echo "no dist/ogpm-gui; run scripts/build_universal.sh first" >&2; exit 1; }
[ -f "$DIST/AppIcon.icns" ] || { echo "no dist/AppIcon.icns; run scripts/build_universal.sh first" >&2; exit 1; }

WORK=$(mktemp -d "${TMPDIR:-/tmp}/ogpm-pkg.XXXXXX")
trap 'rm -rf "$WORK"' EXIT
STAGE="$WORK/stage"
APP="$STAGE/Applications/$NAME.app"

# The bundle the installer puts in /Applications. The CLI binary stays in dist/.
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$DIST/ogpm-gui" "$APP/Contents/MacOS/ogpm-gui"
chmod 755 "$APP/Contents/MacOS/ogpm-gui"
cp "$DIST/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"
cp "$ROOT/LICENSE" "$ROOT/THIRD_PARTY_LICENSES.md" "$APP/Contents/Resources/"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDisplayName</key><string>$NAME</string>
	<key>CFBundleExecutable</key><string>ogpm-gui</string>
	<key>CFBundleIconFile</key><string>AppIcon</string>
	<key>CFBundleIdentifier</key><string>$BUNDLE_ID</string>
	<key>CFBundleName</key><string>$NAME</string>
	<key>CFBundlePackageType</key><string>APPL</string>
	<key>CFBundleShortVersionString</key><string>$VERSION</string>
	<key>CFBundleVersion</key><string>$VERSION</string>
	<key>LSMinimumSystemVersion</key><string>10.6.8</string>
	<key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
plutil -lint "$APP/Contents/Info.plist" >/dev/null

echo "== signing the app"
codesign --force --deep --options runtime --timestamp --sign "$APP_SIGN" "$APP"
codesign --verify --deep --strict --verbose=2 "$APP" 2>&1 | tail -2

echo "== building the installer"
SCRIPTS="$WORK/scripts"
mkdir -p "$SCRIPTS"
cat > "$SCRIPTS/preinstall" <<'SH'
#!/bin/sh
# Removes the older copy of each bundle this package installs, so no stale file stays inside one.
# $3 is the target volume.
T="$3"; [ "$T" = "/" ] && T=""
rm -rf "$T"'/Applications/OpenGrid Plugin Manager.app'
exit 0
SH
cat > "$SCRIPTS/postinstall" <<'SH'
#!/bin/sh
# Make the new audio units visible to hosts without a restart.
/usr/bin/killall -9 AudioComponentRegistrar 2>/dev/null || true
exit 0
SH
chmod 755 "$SCRIPTS"/preinstall "$SCRIPTS"/postinstall

rm -f "$PKG" "$DIST/OpenGrid-Plugin-Manager-$VERSION-macos-unsigned.pkg"
pkgbuild --root "$STAGE" --identifier "$PKG_ID" --version "$VERSION" \
  --scripts "$SCRIPTS" --install-location "/" \
  "$DIST/OpenGrid-Plugin-Manager-$VERSION-macos-unsigned.pkg"
# pkgbuild stores macOS's protected provenance attribute as "._" entries; take them out again.
python3 "$ROOT/scripts/strip_appledouble.py" "$DIST/OpenGrid-Plugin-Manager-$VERSION-macos-unsigned.pkg"
productsign --sign "$PKG_SIGN" \
  "$DIST/OpenGrid-Plugin-Manager-$VERSION-macos-unsigned.pkg" "$PKG"
rm -f "$DIST/OpenGrid-Plugin-Manager-$VERSION-macos-unsigned.pkg"
pkgutil --check-signature "$PKG" | head -4
if pkgutil --payload-files "$PKG" | grep -q '/\._'; then echo "the payload has AppleDouble files" >&2; exit 1; fi

if [ "$NOTARIZE" = 1 ]; then
  echo "== notarizing (needs the AC_NOTARY keychain profile)"
  xcrun notarytool submit "$PKG" --keychain-profile AC_NOTARY --wait
  xcrun stapler staple "$PKG"
  xcrun stapler validate "$PKG"
else
  echo "== notarization skipped (--skip-notarize): the installer is signed but not notarized"
fi

(cd "$DIST" && shasum -a 256 ogpm-gui ogpm AppIcon.icns "$(basename "$PKG")" > SHA256SUMS)
echo "== built $PKG"
shasum -a 256 "$PKG"
