#!/bin/sh
# Builds, tests and packs the Linux release on this Linux machine:
#   dist/OpenGrid-Plugin-Manager-<version>-linux-<arch>.tar.gz
# Inside, one folder OpenGrid-Plugin-Manager-<version>-linux-<arch>/ holds install.sh and the install
# layout: usr/bin/{ogpm-gui,ogpm}, the desktop entry, the 256 px icon and the licences.
# Needs Rust and the X11 development package (libx11-dev or libX11-devel). CARGO_FLAGS is passed to
# cargo (for example --offline).
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
ARCH=$(uname -m)
NAME="OpenGrid-Plugin-Manager-$VERSION-linux-$ARCH"

cargo build --release --locked ${CARGO_FLAGS:-} -p ogpm-app -p ogpm
cargo test --workspace --locked ${CARGO_FLAGS:-}

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
TOP="$WORK/$NAME"
mkdir -p "$TOP/usr/bin" "$TOP/usr/share/applications" "$TOP/usr/share/icons/hicolor/256x256/apps" "$TOP/usr/share/doc/opengrid-plugin-manager"
install -m 755 target/release/ogpm-gui target/release/ogpm "$TOP/usr/bin/"
install -m 644 packaging/linux/opengrid-plugin-manager.desktop "$TOP/usr/share/applications/"
install -m 644 app/resources/AppIcon.png "$TOP/usr/share/icons/hicolor/256x256/apps/opengrid-plugin-manager.png"
install -m 644 LICENSE THIRD_PARTY_LICENSES.md "$TOP/usr/share/doc/opengrid-plugin-manager/"
install -m 755 packaging/linux/install.sh "$TOP/install.sh"

mkdir -p dist
# Owner and group are not kept, so the archive unpacks as whoever unpacks it.
tar --owner=0 --group=0 -czf "dist/$NAME.tar.gz" -C "$WORK" "$NAME"
echo "glibc needed (newest required symbol version):"
objdump -T "$TOP/usr/bin/ogpm-gui" "$TOP/usr/bin/ogpm" | grep -v ' w ' | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1
sha256sum "dist/$NAME.tar.gz"
