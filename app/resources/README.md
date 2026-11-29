The manager icon is maintained in `AppIcon.svg`. Its canvas and rounded corners are
transparent; keep that transparency when exporting it.

Run `scripts/build_icon.sh` from the repository root to regenerate `AppIcon.icns`,
`AppIcon.ico` (the Windows installer and shortcuts) and `AppIcon.png` (256 px, the
Linux desktop entry). The script renders every standard and Retina macOS icon size
from the vector source. It requires `uv`, Cairo, and macOS `iconutil`.

`previews.zip` holds the plugin banners of the detail panel; `scripts/make_previews.py`
makes it from the plugins' screenshots.

`scripts/build_universal.sh` also exports `dist/AppIcon.icns`. When packaging the
manager, copy it to `Contents/Resources/AppIcon.icns` before signing the app.
