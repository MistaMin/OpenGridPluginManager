#!/bin/sh
# Installs OpenGrid Plugin Manager from this unpacked archive for the current user, into ~/.local
# (no password needed), or anywhere else with PREFIX, for example: sudo PREFIX=/usr/local ./install.sh
#   ./install.sh              install or update
#   ./install.sh --uninstall  remove it again
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
PREFIX=${PREFIX:-$HOME/.local}
BIN="$PREFIX/bin"
APPS="$PREFIX/share/applications"
ICONS="$PREFIX/share/icons/hicolor/256x256/apps"
DOC="$PREFIX/share/doc/opengrid-plugin-manager"

if [ "${1:-}" = "--uninstall" ]; then
  rm -f "$BIN/ogpm-gui" "$BIN/ogpm" "$APPS/opengrid-plugin-manager.desktop" "$ICONS/opengrid-plugin-manager.png"
  rm -rf "$DOC"
  command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APPS" >/dev/null 2>&1 || true
  echo "Removed OpenGrid Plugin Manager from $PREFIX."
  exit 0
fi

mkdir -p "$BIN" "$APPS" "$ICONS" "$DOC"
install -m 755 "$HERE/usr/bin/ogpm-gui" "$HERE/usr/bin/ogpm" "$BIN/"
install -m 644 "$HERE/usr/share/icons/hicolor/256x256/apps/opengrid-plugin-manager.png" "$ICONS/"
install -m 644 "$HERE"/usr/share/doc/opengrid-plugin-manager/* "$DOC/"
# The menu entry names the binary by its full path, so it starts even when $BIN is not on PATH.
sed "s|^Exec=.*|Exec=$BIN/ogpm-gui|" "$HERE/usr/share/applications/opengrid-plugin-manager.desktop" > "$APPS/opengrid-plugin-manager.desktop"
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APPS" >/dev/null 2>&1 || true
echo "Installed OpenGrid Plugin Manager into $PREFIX. Start it from the applications menu or with $BIN/ogpm-gui."
