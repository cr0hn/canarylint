#!/usr/bin/env python3
"""Measures the scanner against findings a person confirmed on real projects.

Usage: python3 scripts/eval_real_projects.py   (from the repository root)

The corpus of real projects lives under a corpus root directory:
  - override with AGENTCANARY_CORPUS_ROOT, default ~/.cache/agentcanary-corpus.

Which findings are true and which are false is decided by a person who read
the code and is recorded in tests/eval/real_projects.json. A finding that
appears in the scanner output but in neither list is `unreviewed`: it is
reported and listed, but it counts for neither pass nor failure until that
person labels it. This script never guesses labels.

Per project and in the totals:
  reported    findings the scanner reported
  hit         expected findings matched by a scanner finding (rule, path, line)
  miss        expected findings the scanner did not report
  known_false reported findings labeled known_false_positives
  unreviewed  reported findings with no label yet (listed by rule, path, line)

ERROR rows mark projects that could not be measured (missing directory,
missing binary, scanner failure or malformed JSON) and force exit status 2.
Exit status: 0 when every expected finding is hit, 1 otherwise, 2 when any
project could not be run.
"""
import json
import os
import subprocess
import sys
import urllib.parse
from collections import Counter

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
JSON_PATH = os.environ.get("AGENTCANARY_LABELS", os.path.join(ROOT, "tests", "eval", "real_projects.json"))
ENV = "AGENTCANARY_BIN"
BIN = os.environ.get(ENV, "./target/debug/agentcanary")


def load_labels(path):
    """Parse and validate real_projects.json; raise ValueError on malformed input."""
    with open(path, encoding="utf-8") as f:
        data = json.load(f)
    if not isinstance(data, dict):
        raise ValueError("top level must be an object")
    if not isinstance(data.get("projects"), list):
        raise ValueError("'projects' must be a list")
    projects = []
    for i, proj in enumerate(data["projects"]):
        if not isinstance(proj, dict) or not isinstance(proj.get("name"), str) or not proj["name"].strip():
            raise ValueError(f"projects[{i}] needs a non-empty string 'name'")
        for key in ("expected", "known_false_positives"):
            value = proj.get(key)
            if not isinstance(value, list):
                raise ValueError(f"projects[{i}].{key} must be a list")
            for j, entry in enumerate(value):
                if not isinstance(entry, dict):
                    raise ValueError(f"projects[{i}].{key}[{j}] must be an object")
                rule = entry.get("rule")
                file_rel = entry.get("path")
                line = entry.get("line")
                if (
                    not isinstance(rule, str)
                    or not isinstance(file_rel, str)
                    or isinstance(line, bool)
                    or not isinstance(line, int)
                    or line < 1
                ):
                    raise ValueError(
                        f"projects[{i}].{key}[{j}] needs string 'rule', string 'path' and positive int 'line'"
                    )
                # Every label must say who reviewed it, when, and why: a
                # label without a note cannot be trusted and must not be
                # added silently.
                for field in ("reviewed_at", "reviewer_note"):
                    if not isinstance(entry.get(field), str) or not entry[field].strip():
                        raise ValueError(
                            f"projects[{i}].{key}[{j}] is missing non-empty '{field}'"
                        )
        projects.append(
            {
                "name": proj["name"],
                "expected": [
                    (e["rule"], os.path.normpath(e["path"]), e["line"]) for e in proj["expected"]
                ],
                "known_false_positives": [
                    (e["rule"], os.path.normcase(os.path.normpath(e["path"])) if os.name == "nt" else os.path.normpath(e["path"]), e["line"])
                    for e in proj["known_false_positives"]
                ],
            }
        )
    return projects


def parse_findings(report):
    """Extract (rule, relative path, line) from scanner JSON; raise ValueError on bad shape."""
    if not isinstance(report, dict) or not isinstance(report.get("findings"), list):
        raise ValueError("scanner JSON has no 'findings' list")
    parsed = []
    for f in report["findings"]:
        if not isinstance(f, dict):
            raise ValueError("finding is not an object")
        rule = f.get("rule_id")
        path = f.get("path")
        if not isinstance(rule, str) or not isinstance(path, str):
            raise ValueError("finding missing 'rule_id' or 'path'")
        start = f.get("start") or {}
        line = start.get("line") if isinstance(start, dict) else None
        if not isinstance(line, int):
            raise ValueError(f"finding {rule} missing start.line")
        # vFile:// paths (virtual documents) carry the path in the fragment.
        path = urllib.parse.unquote(urllib.parse.urlparse(path).path)
        parsed.append((rule, os.path.normpath(path), line))
    return parsed


def run_scanner(project_dir):
    """Run the scanner over one project; return the findings list or raise ValueError."""
    proc = subprocess.run(
        [BIN, "check", project_dir, "--format", "json", "--preview"],
        capture_output=True, text=True,
    )
    try:
        report = json.loads(proc.stdout)
    except json.JSONDecodeError:
        stderr = (proc.stderr or proc.stdout).strip().splitlines()
        detail = stderr[0] if stderr else f"no output (exit {proc.returncode})"
        raise ValueError(f"scanner output not JSON: {detail}")
    return parse_findings(report)


def measure(project, project_dir):
    """Compute one project's labeled counts. Returns (row_lines, counts, had_error)."""
    counts = {"reported": 0, "hit": 0, "miss": 0, "known_false": 0, "unreviewed": 0}
    lines = []
    try:
        findings = run_scanner(project_dir)
    except ValueError as e:
        lines.append(f"ERROR {project['name']}: {e}")
        return lines, counts, True
    except OSError as e:
        lines.append(f"ERROR {project['name']}: cannot run scanner: {e}")
        return lines, counts, True

    counts["reported"] = len(findings)
    expected = project["expected"]
    known_fp = set(project["known_false_positives"])

    # Expected entries matched one-to-one against a multiset of findings, so
    # one finding is consumed per expected entry it matches.
    available = Counter(findings)
    missed = []
    for rule, file_rel, line in expected:
        key = (rule, file_rel, line)
        if available[key] > 0:
            available[key] -= 1
            counts["hit"] += 1
        else:
            missed.append(f"{rule} {file_rel}:{line}")
            counts["miss"] += 1

    # Label each reported finding. A finding consumed as a hit is labeled
    # expected; the rest must carry a known_false_positives entry from the
    # person who read the code, or it stays unreviewed.
    unreviewed = sorted(
        f"{rule} {file_rel}:{line}"
        for rule, file_rel, line in findings
        if available[(rule, file_rel, line)] > 0  # not consumed as a hit
        and (rule, file_rel, line) not in known_fp
    )
    known_cnt = sum(1 for f in findings if f in known_fp)
    counts["known_false"] = known_cnt
    counts["unreviewed"] = len(unreviewed)

    lines.append(
        f"{project['name']}  reported={len(findings)} hit={counts['hit']} miss={counts['miss']}"
        f" known_false={counts['known_false']} unreviewed={counts['unreviewed']}"
    )
    for m in missed:
        lines.append(f"    miss: {m}")
    for u in unreviewed:
        lines.append(f"    unreviewed: {u}")
    return lines, counts, False


def main():
    if not (os.path.isfile(BIN) and os.access(BIN, os.X_OK)):
        print(f"ERROR {BIN}: binary not found or not executable (build with: cargo build -p agentcanary-cli)")
        print("projects 0, expected 0, hit 0, miss 0, reported 0, known_false 0, unreviewed 0")
        return 2
    try:
        projects = load_labels(JSON_PATH)
    except (ValueError, json.JSONDecodeError, OSError) as e:
        print(f"ERROR cannot load {JSON_PATH}: {e}")
        print("projects 0, expected 0, hit 0, miss 0, reported 0, known_false 0, unreviewed 0")
        return 2

    corpus_root = os.path.abspath(
        os.environ.get("AGENTCANARY_CORPUS_ROOT", os.path.expanduser("~/.cache/agentcanary-corpus"))
    )
    total = {
        "projects": 0, "expected": 0, "hit": 0, "miss": 0,
        "reported": 0, "known_false": 0, "unreviewed": 0,
    }
    all_rows = []
    had_error = False

    for project in projects:
        name = project["name"]
        project_dir = os.path.join(corpus_root, name)
        if not os.path.isdir(project_dir):
            all_rows.append(f"ERROR {name}: project directory not found: {project_dir}")
            had_error = True
            total["expected"] += len(project["expected"])  # expected but unmeasurable
            total["miss"] += len(project["expected"])
            continue
        row_lines, counts, err = measure(project, project_dir)
        all_rows.extend(row_lines)
        had_error = had_error or err
        total["projects"] += 1
        total["expected"] += len(project["expected"])
        total["hit"] += counts["hit"]
        total["miss"] += counts["miss"]
        total["reported"] += counts["reported"]
        total["known_false"] += counts["known_false"]
        total["unreviewed"] += counts["unreviewed"]

    for line in all_rows:
        print(line)
    print(
        f"projects {total['projects']}, expected {total['expected']}, hit {total['hit']},"
        f" miss {total['miss']}, reported {total['reported']},"
        f" known_false {total['known_false']}, unreviewed {total['unreviewed']}"
    )
    if had_error:
        return 2
    return 0 if total["miss"] == 0 else 1


if __name__ == "__main__":
    try:
        sys.exit(main())
    except SystemExit:
        raise
    except Exception:
        # Never crash on malformed input; report it as an error row.
        import traceback
        print("ERROR unexpected failure:")
        traceback.print_exc()
        sys.exit(2)
