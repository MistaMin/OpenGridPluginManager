#!/usr/bin/env python3
"""Writes index.json for the OpenGrid plugin manager from a local release folder.

Layout expected (one folder per plugin and version, each with its opengrid-manifest.json and archives):
  <site>/<owner>/<repo>/<version>/opengrid-manifest.json
  <site>/<owner>/<repo>/<version>/<archive>.zip

Usage: make_index.py <site folder> <public base URL>
Writes <site folder>/index.json. The manifest URLs are <base>/<owner>/<repo>/<version>/opengrid-manifest.json,
newest version first. Nothing is uploaded by this script.
"""
import json
import re
import sys
from pathlib import Path


def version_key(v: str):
    parts = [int(p) if p.isdigit() else 0 for p in re.split(r"[.\-]", v)]
    return tuple(parts)


def main() -> None:
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    site = Path(sys.argv[1]).resolve()
    base = sys.argv[2].rstrip("/")
    plugins = []
    for owner in sorted(p for p in site.iterdir() if p.is_dir()):
        for repo in sorted(p for p in owner.iterdir() if p.is_dir()):
            manifests = []
            for version in sorted((v for v in repo.iterdir() if (v / "opengrid-manifest.json").exists()),
                                  key=lambda v: version_key(v.name), reverse=True):
                rel = f"{owner.name}/{repo.name}/{version.name}/opengrid-manifest.json"
                manifests.append(f"{base}/{rel}")
            if manifests:
                plugins.append({"repo": f"{owner.name}/{repo.name}", "manifests": manifests})
    index = {"schema": 1, "plugins": plugins}
    (site / "index.json").write_text(json.dumps(index, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {site / 'index.json'} with {len(plugins)} plugin(s)")


if __name__ == "__main__":
    main()
