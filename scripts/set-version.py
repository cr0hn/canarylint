#!/usr/bin/env python3
"""Set the workspace version in Cargo.toml, the crate path-dependency pins and Cargo.lock."""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def sub(path, pattern, repl, flags=0):
    text = path.read_text(encoding="utf-8")
    new, count = re.subn(pattern, repl, text, flags=flags)
    path.write_text(new, encoding="utf-8")
    return count


def main():
    if len(sys.argv) != 2 or not re.fullmatch(r"\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?", sys.argv[1]):
        print("usage: set-version.py X.Y.Z", file=sys.stderr)
        return 2
    v = sys.argv[1]
    if sub(ROOT / "Cargo.toml", r'(?m)^(version\s*=\s*")[^"]+(")', rf"\g<1>{v}\2") != 1:
        raise RuntimeError("expected exactly one version in Cargo.toml")
    for manifest in (ROOT / "crates").glob("*/Cargo.toml"):
        sub(manifest, r'(agentcanary-[a-z]+ = \{ version = ")[^"]+(")', rf"\g<1>{v}\2")
    sub(ROOT / "Cargo.lock", r'(?m)(^name = "agentcanary-[a-z]+"\nversion = ")[^"]+(")', rf"\g<1>{v}\2")
    print(f"Set version {v}. Run cargo build --locked to confirm the lockfile.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
