#!/usr/bin/env python3
"""Makes app/resources/previews.zip: one banner per catalogue plugin for the detail panel.

Each entry is "<plugin name>.ppm", a binary PPM of BANNER points, cut from a screenshot so it fills
the banner: trimmed (window chrome, the panels' corner screws), scaled to cover, centred across and
`focus` of the way down. The window draws these
itself, so the size here is the size on screen. Needs Pillow.

Run from the repository root:  python3 scripts/make_previews.py ../..
The argument is the folder holding "Dev Projects/opengrid-studio" and "OpenGrid/<plugin>".
"""

import io
import sys
import zipfile
from pathlib import Path

from PIL import Image

BANNER = (524, 128)

NONE = (0, 0, 0, 0)

# plugin name, screenshot, pixels trimmed (left, top, right, bottom), focus
SOURCES = [
    ("HybridEQ", "Dev Projects/opengrid-studio/assets/plugins/hybrideq-preview.png", (60, 60, 60, 60), 0.0),
    ("OpenPreamp", "Dev Projects/opengrid-studio/assets/plugins/openpreamp-preview.png", NONE, 0.0),
    ("Blue Channel", "Dev Projects/opengrid-studio/assets/plugins/bluechannel-preview.png", NONE, 0.5),
    ("Tube Channel", "Dev Projects/opengrid-studio/assets/plugins/tubechannel-preview.png", (64, 0, 64, 0), 0.5),
    ("Water Channel", "Dev Projects/opengrid-studio/assets/plugins/waterchannel-preview.png", NONE, 0.0),
    ("Harmonic Compressor", "OpenGrid/HarmonicCompressor/Docs/harmonic-compressor-autoscale.png", NONE, 0.0),
    ("DualSone", "OpenGrid/DualSone/docs/images/dualsone-dark.png", NONE, 0.0),
    ("ArcVu", "OpenGrid/ArcVu/layout.png", (0, 100, 0, 0), 0.3),
    ("OpenGridder", "OpenGrid/OpenGridder/Documentation/images/editor.png", NONE, 0.0),
]


def banner(path: Path, trim: tuple, focus: float) -> Image.Image:
    """The screenshot scaled to cover BANNER and cut to it.

    >>> img = Image.new("RGB", (400, 400), (10, 20, 30))
    >>> b = banner_of(img, NONE, 0.0)
    >>> b.size, b.getpixel((0, 0))
    ((524, 128), (10, 20, 30))
    """
    return banner_of(Image.open(path), trim, focus)


def banner_of(img: Image.Image, trim: tuple, focus: float) -> Image.Image:
    img = img.convert("RGB")
    left, top, right, bottom = trim
    img = img.crop((left, top, img.width - right, img.height - bottom))
    w, h = BANNER
    scale = max(w / img.width, h / img.height)
    img = img.resize((max(w, round(img.width * scale)), max(h, round(img.height * scale))), Image.LANCZOS)
    left = (img.width - w) // 2
    top = round((img.height - h) * focus)
    return img.crop((left, top, left + w, top + h))


def main(root: Path) -> None:
    out = Path(__file__).resolve().parent.parent / "app" / "resources" / "previews.zip"
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for name, rel, trim, focus in SOURCES:
            buf = io.BytesIO()
            banner(root / rel, trim, focus).save(buf, "PPM")
            z.writestr(f"{name}.ppm", buf.getvalue())
    print(f"wrote {out} ({out.stat().st_size} bytes)")


if __name__ == "__main__":
    main(Path(sys.argv[1] if len(sys.argv) > 1 else "../.."))
