#!/bin/bash
# Render the editable vector icon with real alpha at every macOS icon size.
# Requires uv, macOS iconutil, and Cairo (brew install cairo).
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
OUT="${1:-$ROOT/app/resources/AppIcon.icns}"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/ogpm-icon.XXXXXX")
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK/AppIcon.iconset" "$(dirname "$OUT")"
export DYLD_FALLBACK_LIBRARY_PATH="/opt/homebrew/lib:/usr/local/lib:${DYLD_FALLBACK_LIBRARY_PATH:-}"
uv run --with cairosvg==2.8.2 python - "$ROOT/app/resources/AppIcon.svg" "$WORK/AppIcon.iconset" <<'PY'
import sys
from pathlib import Path
import cairosvg

source, output = sys.argv[1], Path(sys.argv[2])
for size in (16, 32, 128, 256, 512):
    for scale in (1, 2):
        suffix = '@2x' if scale == 2 else ''
        cairosvg.svg2png(url=source, write_to=str(output / f'icon_{size}x{size}{suffix}.png'),
                        output_width=size * scale, output_height=size * scale)
PY
iconutil -c icns "$WORK/AppIcon.iconset" -o "$OUT"
echo "Built $OUT"
