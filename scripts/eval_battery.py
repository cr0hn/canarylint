#!/usr/bin/env python3
"""Runs the whole 65-app battery (corpus + holdout + probe) in one go.

Usage: python3 scripts/eval_battery.py [--json out.json] [--diff old.json] [--workers N]

Binary: env AGENTCANARY_BIN, default ./target/release/agentcanary. Each project
is scanned once with `--preview --format json`; labels come from the three
tests/eval/*_real_projects.json files plus optional blind labels in
tests/eval/blind/<project>.json (env AGENTCANARY_BLIND picks another
label dir under tests/eval, e.g. blind-agent). Never reads holdout3 (sealed control).
Last line is machine-readable: `battery projects N, default_precision X/Y, ...`.
Exit status: 0 on success, 2 when any project could not be measured.
"""
import argparse
import json
import os
import subprocess
import sys
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from eval_real_projects import ROOT, parse_findings  # noqa: E402

BIN = os.environ.get("AGENTCANARY_BIN", "./target/release/agentcanary")
SETS = os.environ.get("AGENTCANARY_SETS", "real_projects.json,holdout_real_projects.json,probe_real_projects.json").split(",")
BLIND_DIR = os.path.join(ROOT, "tests", "eval", os.environ.get("AGENTCANARY_BLIND", "blind"))
NEAR = 3  # lines of tolerance for missed/blind matching


def norm(e):
    return (e["rule"], os.path.normpath(e["path"]), e["line"])


def load_projects():
    projects = []
    for fname in SETS:
        with open(os.path.join(ROOT, "tests", "eval", fname), encoding="utf-8") as f:
            data = json.load(f)
        root = os.path.expanduser(data["corpus_root_default"])
        for p in data["projects"]:
            projects.append({
                "name": p["name"], "set": fname.split("_")[0], "dir": os.path.join(root, p["name"]),
                "expected": [norm(e) for e in p.get("expected", [])],
                "false": {norm(e) for e in p.get("known_false_positives", [])},
                "debatable": {norm(e) for e in p.get("debatable", [])},
                "missed": [norm(e) for e in p.get("missed", [])],
            })
    return projects


def default_rules():
    out = subprocess.run([BIN, "rules"], capture_output=True, text=True, check=True).stdout
    rules = {}
    for line in out.splitlines():
        cols = line.split("\t")
        if len(cols) >= 4:
            rules[cols[0]] = cols[3].strip() != "preview"
    return rules


def scan(project):
    proc = subprocess.run([BIN, "check", project["dir"], "--preview", "--format", "json"],
                          capture_output=True, text=True)
    try:
        report = json.loads(proc.stdout)
        findings = parse_findings(report)
    except (json.JSONDecodeError, ValueError) as e:
        raise ValueError(f"{(proc.stderr or str(e)).strip()[:120]}")
    # Evidence steps (source, call sites on the flow) also locate a finding for blind matching:
    # a reviewer may label the tool call site while the finding sits at the inner sink.
    trace = {(os.path.normpath(e["path"]), e["line"]) for f in report["findings"]
             for e in f.get("evidence") or [] if isinstance(e.get("path"), str) and isinstance(e.get("line"), int)}
    return findings, trace


def near(path, line, entries):
    return any(p == path and abs(l - line) <= NEAR for p, l in entries)


def measure(project, scanned):
    findings, trace = scanned
    avail = Counter(findings)
    hit = []
    for k in project["expected"]:
        if avail[k] > 0:
            avail[k] -= 1
            hit.append(k)
    miss = [k for k in project["expected"] if k not in hit]
    labelled = []  # (rule, path, line, label)
    pool = Counter(hit)
    for k in findings:
        if pool[k] > 0:
            pool[k] -= 1
            labelled.append((*k, "true"))
        elif k in project["false"]:
            labelled.append((*k, "false"))
        elif k in project["debatable"]:
            labelled.append((*k, "debatable"))
        else:
            labelled.append((*k, "unreviewed"))
    located = {(p, l) for _, p, l in findings}
    missed_hit = [m for m in project["missed"] if near(m[1], m[2], located)]
    blind = []
    bpath = os.path.join(BLIND_DIR, project["name"] + ".json")
    if os.path.isfile(bpath):
        with open(bpath, encoding="utf-8") as f:
            labels = {(x[1], x[2]) for x in project["expected"]} | {(x[1], x[2]) for x in project["false"]}
            for b in json.load(f).get("findings", []):
                if b.get("scope") == "out":  # out of scope by owner decision (MCP server code)
                    continue
                path = os.path.normpath(b["path"])
                blind.append({
                    "path": path, "line": b["line"], "kind": b.get("kind"),
                    "confidence": b.get("confidence"),
                    "hit": near(path, b["line"], located | trace),
                    "labelled": near(path, b["line"], labels),
                })
    return {"findings": labelled, "expected": len(project["expected"]), "expected_hit": len(hit),
            "missed_total": len(project["missed"]), "missed_hit": len(missed_hit),
            "expected_miss": [list(m) for m in miss], "blind": blind}


def fmt(x, y):
    return f"{x}/{y}" + (f" ({100 * x / y:.1f}%)" if y else "")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--json")
    ap.add_argument("--diff")
    ap.add_argument("--workers", type=int, default=4)
    args = ap.parse_args()
    if not (os.path.isfile(BIN) and os.access(BIN, os.X_OK)):
        print(f"ERROR {BIN}: binary not found (cargo build --release -p agentcanary-cli)")
        return 2
    projects = load_projects()
    is_default = default_rules()

    def job(p):
        if not os.path.isdir(p["dir"]):
            return p, None, f"project directory not found: {p['dir']}"
        try:
            return p, scan(p), None
        except (ValueError, OSError) as e:
            return p, None, str(e)

    results, errors = {}, []
    with ThreadPoolExecutor(max_workers=args.workers) as ex:
        for p, findings, err in ex.map(job, projects):
            key = f"{p['set']}/{p['name']}"
            if err:
                errors.append(f"ERROR {key}: {err}")
            else:
                results[key] = measure(p, findings)

    per_rule = defaultdict(Counter)
    tot = Counter()
    for r in results.values():
        tot["exp"] += r["expected"]
        tot["exp_hit"] += r["expected_hit"]
        tot["missed"] += r["missed_total"]
        tot["missed_hit"] += r["missed_hit"]
        for rule, _, _, label in r["findings"]:
            per_rule[rule][label] += 1
        for b in r["blind"]:
            if b["confidence"] == "low":
                tot["blind_low"] += 1
                tot["blind_low_hit"] += b["hit"]
            else:
                tot["blind"] += 1
                tot["blind_hit"] += b["hit"]
            if not b["labelled"]:
                tot["blind_only"] += 1
    print(f"{'rule':8} {'life':8} {'true':>5} {'false':>5} {'debat':>5} {'unrev':>5}  precision")
    sums = {True: Counter(), False: Counter()}
    for rule in sorted(per_rule):
        c = per_rule[rule]
        d = is_default.get(rule, False)
        sums[d].update(c)
        print(f"{rule:8} {'default' if d else 'preview':8} {c['true']:>5} {c['false']:>5} "
              f"{c['debatable']:>5} {c['unreviewed']:>5}  {fmt(c['true'], c['true'] + c['false'])}")
    allc = sums[True] + sums[False]
    for name, c in (("DEFAULT", sums[True]), ("ALL", allc)):
        print(f"{name:8} {'':8} {c['true']:>5} {c['false']:>5} {c['debatable']:>5} {c['unreviewed']:>5}  "
              f"{fmt(c['true'], c['true'] + c['false'])}")
    print(f"recall vs expected: {fmt(tot['exp_hit'], tot['exp'])}")
    print(f"recall vs reviewer missed: {fmt(tot['missed_hit'], tot['missed'])}")
    print(f"recall vs blind: {fmt(tot['blind_hit'], tot['blind'])}; low confidence: "
          f"{fmt(tot['blind_low_hit'], tot['blind_low'])}")
    if tot["blind_only"]:
        print("blind-only candidates (matched by no expected/known_false label):")
        for key, r in sorted(results.items()):
            for b in r["blind"]:
                if not b["labelled"]:
                    print(f"  {key} {b['path']}:{b['line']} {b['kind']} [{b['confidence']}] hit={b['hit']}")
    for key, r in sorted(results.items()):
        unrev = [f for f in r["findings"] if f[3] == "unreviewed"]
        for m in r["expected_miss"]:
            print(f"  miss {key} {m[0]} {m[1]}:{m[2]}")
        if unrev:
            print(f"  unreviewed {key}: " + ", ".join(f"{a} {b}:{c}" for a, b, c, _ in unrev))
    for e in errors:
        print(e)

    if args.diff:
        with open(args.diff, encoding="utf-8") as f:
            old = json.load(f)["projects"]
        for key in sorted(set(old) | set(results)):
            o = {tuple(x[:3]) for x in old.get(key, {}).get("findings", [])}
            n = {tuple(x[:3]) for x in results.get(key, {}).get("findings", [])}
            for x in sorted(n - o):
                print(f"diff {key} appeared {x[0]} {x[1]}:{x[2]}")
            for x in sorted(o - n):
                print(f"diff {key} disappeared {x[0]} {x[1]}:{x[2]}")
    if args.json:
        with open(args.json, "w", encoding="utf-8") as f:
            json.dump({"projects": results, "errors": errors}, f, indent=1)

    d, a = sums[True], allc
    print(f"battery projects {len(projects)}, default_precision {d['true']}/{d['true'] + d['false']}, "
          f"all_precision {a['true']}/{a['true'] + a['false']}, expected_hit {tot['exp_hit']}/{tot['exp']}, "
          f"blind_hit {tot['blind_hit']}/{tot['blind']}, unreviewed {a['unreviewed']}")
    return 2 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
