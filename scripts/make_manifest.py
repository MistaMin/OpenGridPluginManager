#!/usr/bin/env python3
"""Writes opengrid-manifest.json (schema 2) for a manager release folder.

The folder holds the finished installers, named as the build scripts name them:
  OpenGrid-Plugin-Manager-<version>-macos.pkg             (scripts/package_release.sh)
  OpenGrid-Plugin-Manager-<version>-windows-x64-setup.exe (scripts/build_win.bat)
  OpenGrid-Plugin-Manager-<version>-linux-<arch>.tar.gz   (scripts/package_linux.sh)
Each one found gets an archive entry with its size and SHA-256, so run this after the last file is
final (signed, notarized, stapled).

usage: make_manifest.py <release folder> --highlights notes.json [--linux-glibc 2.34]
  The folder is named after the version, as in Release Binaries/MistaMin/OpenGridPluginManager/0.2.0.
  --linux-glibc is the oldest glibc the Linux build runs on (package_linux.sh prints it).
"""

import argparse
import datetime
import hashlib
import json
import re
from pathlib import Path

NAME = "OpenGrid Plugin Manager"
FILE = "OpenGrid-Plugin-Manager"


def archive_for(path: Path, version: str, glibc: str | None) -> dict | None:
    """The manifest entry for one installer, or None for a file that is not one.

    >>> import tempfile
    >>> d = Path(tempfile.mkdtemp())
    >>> _ = (d / "OpenGrid-Plugin-Manager-1.0.0-linux-x86_64.tar.gz").write_bytes(b"abc")
    >>> a = archive_for(d / "OpenGrid-Plugin-Manager-1.0.0-linux-x86_64.tar.gz", "1.0.0", "2.34")
    >>> a["os"], a["arch"], a["min_os"], a["size"], a["sha256"][:8]
    ('linux', ['x86_64'], '2.34', 3, 'ba7816bf')
    >>> archive_for(d / "notes.txt", "1.0.0", None) is None
    True
    """
    name = path.name
    if name == f"{FILE}-{version}-macos.pkg":
        entry = {"os": "macos", "arch": ["universal"], "min_os": "10.6.8", "build_class": "legacy",
                 "installs": [{"format": "app", "path": f"Applications/{NAME}.app"}]}
    elif name == f"{FILE}-{version}-windows-x64-setup.exe":
        entry = {"os": "windows", "arch": ["x64"], "min_os": "10.0", "build_class": "modern",
                 "installs": [{"format": "app", "path": f"{NAME}/ogpm-gui.exe"}]}
    elif m := re.fullmatch(re.escape(f"{FILE}-{version}-linux-") + r"(x86_64|aarch64)\.tar\.gz", name):
        if not glibc:
            raise SystemExit(f"{name}: pass --linux-glibc, the oldest glibc the build runs on")
        entry = {"os": "linux", "arch": [m.group(1)], "min_os": glibc, "build_class": "modern",
                 "installs": [{"format": "app", "path": "usr/bin/ogpm-gui"}]}
    else:
        return None
    data = path.read_bytes()
    return {"os": entry["os"], "arch": entry["arch"], "min_os": entry["min_os"],
            "build_class": entry["build_class"], "name": name, "size": len(data),
            "sha256": hashlib.sha256(data).hexdigest(), "installs": entry["installs"]}


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("folder", type=Path)
    p.add_argument("--highlights", type=Path, required=True, help="JSON array of three to five short lines")
    p.add_argument("--linux-glibc")
    args = p.parse_args()
    version = args.folder.resolve().name
    highlights = json.loads(args.highlights.read_text())
    assert isinstance(highlights, list) and all(isinstance(h, str) for h in highlights), "highlights: a JSON array of strings"
    archives = [a for f in sorted(args.folder.iterdir()) if (a := archive_for(f, version, args.linux_glibc))]
    if not archives:
        raise SystemExit(f"no installers for {version} in {args.folder}")
    manifest = {"schema": 2, "plugin": NAME, "version": version,
                "released": datetime.date.today().isoformat(), "highlights": highlights, "archives": archives}
    out = args.folder / "opengrid-manifest.json"
    out.write_text(json.dumps(manifest, indent=2) + "\n")
    print(f"wrote {out}: " + ", ".join(a["name"] for a in archives))


if __name__ == "__main__":
    main()
