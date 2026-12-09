#!/usr/bin/env python3
"""Clones the projects of an evaluation set at their pinned commits.

Usage: python3 scripts/fetch_corpus.py tests/eval/holdout4_real_projects.json [--root DIR]

Works for every set: entries carry `repo` and `commit`. The root
defaults to the set's `corpus_root_default` (under ~/.cache). Code is only cloned, never run.
Idempotent: a project already at its commit is skipped.
"""
import argparse
import json
import os
import subprocess
import sys


def git(*args):
    return subprocess.run(["git", *args], check=True, capture_output=True, text=True).stdout.strip()


def current(dest):
    try:
        return git("-C", dest, "rev-parse", "HEAD")
    except subprocess.CalledProcessError:
        return ""  # fresh --no-checkout clone has no HEAD commit checked out yet


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("set_file")
    ap.add_argument("--root")
    a = ap.parse_args()
    data = json.load(open(a.set_file, encoding="utf-8"))
    root = os.path.expanduser(a.root or data["corpus_root_default"])
    os.makedirs(root, exist_ok=True)
    bad = 0
    for p in data["projects"]:
        if "repo" not in p or "commit" not in p:
            print("skip %s: no repo/commit in this set" % p["name"])
            continue
        dest = os.path.join(root, p["name"])
        try:
            if not os.path.isdir(dest):
                git("clone", "--quiet", "--no-checkout", p["repo"], dest)
            elif not os.path.isdir(os.path.join(dest, ".git")):
                raise subprocess.CalledProcessError(1, "git", stderr=dest + " exists and is not a clone")
            if current(dest) != p["commit"]:
                git("-C", dest, "fetch", "--quiet", "origin", p["commit"])
                git("-C", dest, "checkout", "--quiet", p["commit"])
            print("ok   %s" % p["name"])
        except subprocess.CalledProcessError as e:
            bad += 1
            print("FAIL %s: %s" % (p["name"], (e.stderr or "").strip()[:120]))
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
