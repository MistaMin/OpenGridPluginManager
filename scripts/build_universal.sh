#!/bin/bash
# Builds the OpenGrid Plugin Manager as universal macOS binaries:
#   x86_64 slice: macOS 10.6.8 and later, built with the pinned Rust 1.74 nightly and std from source
#                 (targets/x86_64-apple-darwin.json, targets/legacy-Cargo.lock)
#   arm64 slice:  Apple silicon, macOS 11.0 and later (stable Rust)
# Output: dist/ogpm-gui and dist/ogpm (universal), AppIcon.icns, plus dist/SHA256SUMS.
# Run from the repository root. Needs: rustup toolchain nightly-2023-09-01 with rust-src,
# the aarch64-apple-darwin target on stable, and Xcode command-line tools.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
DIST="$ROOT/dist"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/ogpm-universal.XXXXXX")
trap 'rm -rf "$WORK"' EXIT
rm -rf "$DIST"; mkdir -p "$DIST"

echo "== arm64 (macOS 11.0 and later)"
MACOSX_DEPLOYMENT_TARGET=11.0 cargo build --release --locked \
  --target aarch64-apple-darwin -p ogpm-app -p ogpm --manifest-path "$ROOT/Cargo.toml"
ARM="$ROOT/target/aarch64-apple-darwin/release"

echo "== x86_64 (macOS 10.6.8 and later), from a copy with the Rust 1.74 lock file"
(cd "$ROOT" && tar --exclude=./target --exclude=./dist -cf - .) | (cd "$WORK" && tar -xf -)
cp "$ROOT/targets/legacy-Cargo.lock" "$WORK/Cargo.lock"
for f in app crates/manifest crates/updater crates/scan crates/cli; do
  sed -i.bak '/^\[package\]/a\
rust-version = "1.74"
' "$WORK/$f/Cargo.toml"
done
MACOSX_DEPLOYMENT_TARGET=10.6 cargo +nightly-2023-09-01 build --release --locked \
  -Zbuild-std=std,panic_abort --target "$ROOT/targets/x86_64-apple-darwin.json" \
  -p ogpm-app -p ogpm --manifest-path "$WORK/Cargo.toml" --target-dir "$WORK/target"
X86="$WORK/target/x86_64-apple-darwin/release"

for b in ogpm-gui ogpm; do
  lipo -create -output "$DIST/$b" "$X86/$b" "$ARM/$b"
  chmod 755 "$DIST/$b"
done

echo "== checks"
for b in ogpm-gui ogpm; do
  lipo -info "$DIST/$b"
  for slice in x86_64 arm64; do
    minos=$(lipo -thin "$slice" "$DIST/$b" -output "$WORK/$b.$slice" && otool -l "$WORK/$b.$slice" | awk '/LC_VERSION_MIN_MACOSX|LC_BUILD_VERSION/{f=1} f&&/version|minos/{print; n++} n==1{exit}' | awk '{print $2}')
    echo "  $slice minimum: $minos"
    # The 10.6 slice may import nothing newer than 10.6. The arm64 slice needs macOS 11 anyway.
    if [ "$slice" = "x86_64" ] && nm -u "$WORK/$b.$slice" | grep -qE '_getentropy|_clock_gettime|_os_log|_os_unfair|__tlv_|_copyfile'; then
      echo "  x86_64 slice imports a symbol newer than 10.6" >&2; exit 1
    fi
  done
done
"$ROOT/scripts/build_icon.sh" "$DIST/AppIcon.icns"
(cd "$DIST" && shasum -a 256 ogpm-gui ogpm AppIcon.icns > SHA256SUMS)
cat "$DIST/SHA256SUMS"
echo "done: $DIST"
