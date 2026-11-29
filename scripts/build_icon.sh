#!/bin/bash
# Render the editable vector icon with real alpha at every macOS icon size, plus the Windows .ico
# (installer and shortcuts) and the 256 px PNG for Linux desktops, beside the .icns.
# Requires uv, macOS iconutil, and Cairo (brew install cairo).
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
OUT="${1:-$ROOT/app/resources/AppIcon.icns}"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/ogpm-icon.XXXXXX")
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK/AppIcon.iconset" "$(dirname "$OUT")"
export DYLD_FALLBACK_LIBRARY_PATH="/opt/homebrew/lib:/usr/local/lib:${DYLD_FALLBACK_LIBRARY_PATH:-}"
uv run --with cairosvg==2.8.2 --with pillow python - "$ROOT/app/resources/AppIcon.svg" "$WORK/AppIcon.iconset" "$(dirname "$OUT")" <<'PY'
import sys
from pathlib import Path
import cairosvg
from PIL import Image

source, output, resources = sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3])
for size in (16, 32, 128, 256, 512):
    for scale in (1, 2):
        suffix = '@2x' if scale == 2 else ''
        cairosvg.svg2png(url=source, write_to=str(output / f'icon_{size}x{size}{suffix}.png'),
                        output_width=size * scale, output_height=size * scale)
png = output / 'icon_256x256.png'
(resources / 'AppIcon.png').write_bytes(png.read_bytes())
Image.open(png).save(resources / 'AppIcon.ico', sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
PY
iconutil -c icns "$WORK/AppIcon.iconset" -o "$OUT"
echo "Built $OUT"
