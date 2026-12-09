#!/usr/bin/env python3
"""Fetches the pinned source files of every benchmark case (phase 2).

Usage: python3 scripts/bench_fetch.py [--split dev|holdout|holdout2|all] [--cache DIR]

`all` is dev + holdout. holdout2 is sealed (final measurement only): fetching it to validate
file paths is fine, scanning it is not (see docs/development/evaluation-protocol.md).

Reads tests/bench/manifest.yaml and downloads each case's `files[].path` at
`source.ref` from raw.githubusercontent.com into
~/.cache/agentcanary-bench/<case-id>/<path> (override with AGENTCANARY_BENCH_CACHE
or --cache). Only the listed files are fetched, as plain text; nothing is
executed, imported or installed. Idempotent: a file already present is kept.

shortcut: single files only (no sibling modules), so cross-file flows are not
reconstructed; fetch the whole directory if a case ever needs it.

Reports `broken` (file missing at the pin, or line beyond the end of file) and
`approximate` (ref_kind head-at-publication: the pin may not hold the flaw).
Exit status: 0 when nothing is broken, 1 otherwise.
"""
import argparse
import os
import ssl
import sys
import urllib.error
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor

import yaml

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
MANIFEST = os.path.join(ROOT, "tests", "bench", "manifest.yaml")
DEFAULT_CACHE = os.path.expanduser("~/.cache/agentcanary-bench")


# macOS python.org builds ship without CA roots; use the system bundle when present.
CTX = ssl.create_default_context(cafile="/etc/ssl/cert.pem" if os.path.isfile("/etc/ssl/cert.pem") else None)


def cache_root(override=None):
    return os.path.abspath(override or os.environ.get("AGENTCANARY_BENCH_CACHE") or DEFAULT_CACHE)


def load_manifest(path=MANIFEST):
    with open(path, encoding="utf-8") as f:
        return yaml.safe_load(f)["cases"]


def select(cases, split):
    """`all` = dev + holdout; the sealed holdout2 is only selected by name."""
    return [c for c in cases if c["split"] == split or (split == "all" and c["split"] in ("dev", "holdout"))]


def fetch_file(repo, ref, rel, dest):
    """Download one file unless present. Returns an error string or None."""
    if os.path.isfile(dest) and os.path.getsize(dest) > 0:
        return None
    url = f"https://raw.githubusercontent.com/{repo}/{ref}/{urllib.parse.quote(rel)}"
    try:
        with urllib.request.urlopen(url, timeout=30, context=CTX) as r:
            data = r.read()
    except urllib.error.HTTPError as e:
        return f"HTTP {e.code} for {rel}"
    except (urllib.error.URLError, TimeoutError, OSError) as e:
        return f"{type(e).__name__} for {rel}: {str(e)[:80]}"
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    with open(dest, "wb") as f:
        f.write(data)
    return None


def fetch_case(case, root):
    """Fetch every file of a case; return a list of problem strings."""
    problems = []
    src = case["source"]
    for f in case["files"]:
        dest = os.path.join(root, case["id"], f["path"])
        err = fetch_file(src["repo"], src["ref"], f["path"], dest)
        if err:
            problems.append(err)
            continue
        lines = []
        for key in ("sink_line", "source_line", "advisory_line", "line"):
            value = f.get(key)
            lines += value if isinstance(value, list) else [value]
        lines = [x for x in lines if isinstance(x, int)]
        if lines:
            with open(dest, encoding="utf-8", errors="replace") as fh:
                n = sum(1 for _ in fh)
            for line in lines:
                if line > n:
                    problems.append(f"{f['path']}: line {line} beyond end of file ({n} lines)")
    return problems


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--split", choices=["dev", "holdout", "holdout2", "all"], default="all")
    ap.add_argument("--cache")
    args = ap.parse_args()
    root = cache_root(args.cache)
    cases = select(load_manifest(), args.split)
    with ThreadPoolExecutor(max_workers=8) as ex:
        results = list(ex.map(lambda c: fetch_case(c, root), cases))
    broken = [(c, p) for c, p in zip(cases, results) if p]
    approx = [c for c, p in zip(cases, results) if not p and c["source"]["ref_kind"] == "head-at-publication"]
    print(f"cases {len(cases)}, fetched ok {len(cases) - len(broken)}, broken {len(broken)}, "
          f"approximate pin {len(approx)}  (cache {root})")
    for c, p in broken:
        print(f"BROKEN {c['id']} [{c['split']}]: {'; '.join(p)}")
    for c in approx:
        print(f"approximate {c['id']} [{c['split']}]: head-at-publication pin")
    return 1 if broken else 0


if __name__ == "__main__":
    sys.exit(main())
