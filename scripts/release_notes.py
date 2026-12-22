"""Print the changelog section for a release tag, after checking the versions.

Usage: python scripts/release_notes.py v0.1.0
"""

import re
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).parents[1]


def release_notes(tag: str) -> str:
    cargo = tomllib.loads((ROOT / "Cargo.toml").read_text("utf-8"))
    version = cargo["workspace"]["package"]["version"]
    if tag != f"v{version}":
        raise SystemExit(f"tag {tag} does not match version {version} in Cargo.toml")
    changelog = (ROOT / "CHANGELOG.md").read_text("utf-8")
    heading = rf"^## {re.escape(version)}\b[^\n]*\n(.*?)(?=^## |\Z)"
    section = re.search(heading, changelog, re.M | re.S)
    if section is None or not section[1].strip():
        raise SystemExit(f"CHANGELOG.md has no entries for {version}")
    return section[1].strip()


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    print(release_notes(sys.argv[1]))
