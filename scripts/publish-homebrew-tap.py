#!/usr/bin/env python3
"""Publish the reviewed formula to a GitHub-hosted Homebrew tap."""

import argparse
from pathlib import Path
import shutil
import subprocess
import tempfile


def run(command, cwd=None):
    subprocess.run(command, cwd=cwd, check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--formula", type=Path, required=True)
    parser.add_argument("--repository", required=True, help="GitHub repository in owner/name form")
    args = parser.parse_args()
    formula = args.formula.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="agentcanary-homebrew-tap-") as temporary:
        checkout = Path(temporary) / "tap"
        run(["git", "clone", f"https://github.com/{args.repository}.git", str(checkout)])
        destination = checkout / "Formula" / formula.name
        destination.parent.mkdir(parents=True, exist_ok=True)
        if destination.is_file() and destination.read_bytes() == formula.read_bytes():
            print("Homebrew formula already matches the tap.")
            return 0
        shutil.copyfile(formula, destination)
        run(["git", "add", str(destination.relative_to(checkout))], cwd=checkout)
        run(["git", "commit", "-m", f"Update agentcanary formula {formula.stem}"], cwd=checkout)
        run(["git", "push", "origin", "HEAD:main"], cwd=checkout)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
