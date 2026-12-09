#!/usr/bin/env python3
"""Scores the scanner on the independent benchmark (tests/bench/manifest.yaml).

Usage: python3 scripts/eval_bench.py [--split dev|holdout|holdout2|all] [--target app|library|all]
                                     [--tolerance N] [--json out.json] [--markdown]
                                     [--final-measurement]

Only `target: app` cases are scored by default (owner decision 2026-12-07: agentcanary targets
AI-agent applications, not library internals); `--target library|all` overrides. The report always
prints the case counts per target. `all` split = dev + holdout. holdout2 is sealed: it is refused
unless --final-measurement is given, which only the owner's final measurement may do.

Run scripts/bench_fetch.py first. The scanner is AGENTCANARY_BIN (default
target/debug/agentcanary), run with --preview --format json on each case dir.

Scoring per case:
  positive  hit  = a finding of the expected rule in the expected file, within
                   3 lines of the audited `sink_line` (a list means any of them; null
                   means any line), else within 5 lines of the legacy advisory `line`
                   for cases not audited; --tolerance overrides both; otherwise miss.
  negative  false = any finding of a must_not_report rule in the expected file
                   (file only: fixed-pair lines drift between commits).
  `new:` positives have no rule: counted apart as capability gaps, never as
  misses of an existing rule.
recall = hits / positives; precision = hits / (hits + false), where `false` are
the negatives that reported a rule under test. Cases that cannot be fetched or
scanned are listed as `unavailable` and counted nowhere else.

Holdout must not be used for tuning (see docs/development/evaluation-protocol.md).
"""
import argparse
import json
import os
import subprocess
import sys
import urllib.parse
from collections import defaultdict

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bench_fetch import ROOT, cache_root, load_manifest, select  # noqa: E402

SINK_TOLERANCE = 3  # lines around the audited sink_line
LEGACY_TOLERANCE = 5  # lines around the advisory fix-hunk `line` (cases without sink_line)
BIN = os.environ.get("AGENTCANARY_BIN", os.path.join(ROOT, "target", "debug", "agentcanary"))


def parse_findings(report):
    """Return (rule, normalized path, line) tuples from the scanner's JSON."""
    out = []
    for f in report["findings"]:
        path = urllib.parse.unquote(urllib.parse.urlparse(f["path"]).path)
        out.append((f["rule_id"], os.path.normpath(path), f["start"]["line"]))
    return out


def in_file(finding_path, rel):
    rel = os.path.normpath(rel)
    # the scanner reports paths relative to the scanned case dir (absolute in some modes)
    return finding_path == rel or finding_path.endswith(os.sep + rel)


def score_case(case, findings, tolerance=None):
    """Outcome of one case: hit | miss | gap | ok | false."""
    files = case["files"]
    expected = case["expected"]
    if case["kind"] == "negative":
        rules = set(case.get("must_not_report") or [])
        bad = any(r in rules and in_file(p, f["path"]) for r, p, _ in findings for f in files)
        return "false" if bad else "ok"
    if expected.startswith("new:"):
        return "gap"
    # sink_line (int, list of ints, or null = any line) wins over the legacy advisory `line`;
    # when any file has a sink_line, files without one are context only and are not scored.
    audited = any("sink_line" in f for f in files)
    for f in files:
        if audited and "sink_line" not in f:
            continue
        if "sink_line" in f:
            want, tol = f["sink_line"], SINK_TOLERANCE if tolerance is None else tolerance
        else:
            want, tol = f.get("line", f.get("advisory_line")), LEGACY_TOLERANCE if tolerance is None else tolerance
        wants = want if isinstance(want, list) else [want]
        for r, p, line in findings:
            if r == expected and in_file(p, f["path"]) and any(
                    w is None or abs(line - w) <= tol for w in wants):
                return "hit"
    return "miss"


def scan(case_dir):
    proc = subprocess.run([BIN, "check", case_dir, "--format", "json", "--preview"],
                          capture_output=True, text=True)
    try:
        return parse_findings(json.loads(proc.stdout))
    except (json.JSONDecodeError, KeyError) as e:
        raise ValueError(f"scanner output unusable (exit {proc.returncode}): {e}")


def target_counts(cases):
    """{target: {positive: n, negative: n}} over the manifest cases."""
    out = defaultdict(lambda: {"positive": 0, "negative": 0})
    for c in cases:
        out[c["target"]][c["kind"]] += 1
    return {k: dict(v) for k, v in sorted(out.items())}


def tally(rows):
    """rows: [(case, outcome)] -> per-family counts."""
    fam = defaultdict(lambda: dict(positives=0, hits=0, misses=0, negatives=0, false=0, gaps=0))
    for case, out in rows:
        t = fam[case["rule_family"]]
        if out == "gap":
            t["gaps"] += 1
        elif case["kind"] == "positive":
            t["positives"] += 1
            t["hits" if out == "hit" else "misses"] += 1
        else:
            t["negatives"] += 1
            t["false"] += out == "false"
    return fam


def ratio(n, d):
    return f"{n}/{d} = {n / d:.0%}" if d else "n/a"


def totals(fam):
    return {k: sum(t[k] for t in fam.values()) for k in ("positives", "hits", "misses", "negatives", "false", "gaps")}


def format_text(name, fam):
    lines = [f"== {name} =="]
    lines.append(f"{'family':8} {'pos':>4} {'hit':>4} {'miss':>5} {'neg':>4} {'false':>6} {'gaps':>5}  recall / precision")
    for k, t in sorted(list(fam.items()) + [("ALL", totals(fam))]):
        lines.append(f"{k:8} {t['positives']:>4} {t['hits']:>4} {t['misses']:>5} {t['negatives']:>4} "
                     f"{t['false']:>6} {t['gaps']:>5}  recall {ratio(t['hits'], t['positives'])}, "
                     f"precision {ratio(t['hits'], t['hits'] + t['false'])}")
    return "\n".join(lines)


def format_markdown(name, fam):
    lines = [f"**{name}**", "", "| family | positives | hits | misses | negatives | false | gaps (new) | recall | precision |",
             "|---|---|---|---|---|---|---|---|---|"]
    for k, t in sorted(list(fam.items()) + [("all", totals(fam))]):
        lines.append(f"| {k} | {t['positives']} | {t['hits']} | {t['misses']} | {t['negatives']} | {t['false']} | "
                     f"{t['gaps']} | {ratio(t['hits'], t['positives'])} | {ratio(t['hits'], t['hits'] + t['false'])} |")
    return "\n".join(lines) + "\n"


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--split", choices=["dev", "holdout", "holdout2", "all"], default="all")
    ap.add_argument("--target", choices=["app", "library", "all"], default="app",
                    help="which cases to score (default: app)")
    ap.add_argument("--final-measurement", action="store_true",
                    help="required for --split holdout2 (sealed split; owner's final measurement only)")
    ap.add_argument("--tolerance", type=int, default=None,
                    help="override both tolerances (default: 3 around sink_line, 5 around the legacy line)")
    ap.add_argument("--json")
    ap.add_argument("--markdown", action="store_true")
    ap.add_argument("--cache")
    args = ap.parse_args()
    if not (os.path.isfile(BIN) and os.access(BIN, os.X_OK)):
        print(f"ERROR {BIN}: binary not found (cargo build -p agentcanary-cli)")
        return 2
    if args.split == "holdout2" and not args.final_measurement:
        print("ERROR holdout2 is sealed: no tuning, no peeking. Only the owner's final measurement may pass --final-measurement.")
        return 2
    root = cache_root(args.cache)
    rows, unavailable, detail = [], [], []
    selected = select(load_manifest(), args.split)
    counts = target_counts(selected)
    print("cases by target (before filtering): " + ", ".join(
        f"{t} {v['positive']}+ {v['negative']}-" for t, v in counts.items()) + f"; scoring target={args.target}")
    for case in selected:
        if args.target != "all" and case["target"] != args.target:
            continue
        case_dir = os.path.join(root, case["id"])
        if not all(os.path.isfile(os.path.join(case_dir, f["path"])) for f in case["files"]):
            unavailable.append(f"{case['id']}: not fetched")
            continue
        try:
            out = score_case(case, scan(case_dir), args.tolerance)
        except (ValueError, OSError) as e:
            unavailable.append(f"{case['id']}: {e}")
            continue
        rows.append((case, out))
        detail.append({"id": case["id"], "split": case["split"], "family": case["rule_family"], "outcome": out})
    splits = ["dev", "holdout"] if args.split == "all" else [args.split]
    print(f"scored {len(rows)} cases (target={args.target})")
    result = {}
    for s in splits:
        fam = tally([(c, o) for c, o in rows if c["split"] == s])
        result[s] = {"families": fam, "total": totals(fam)}
        print((format_markdown if args.markdown else format_text)(s, fam))
    if "holdout" in splits:
        print("WARNING: holdout is spent (seen once on 2026-12-07): reporting only, no tuning claims.")
    if "holdout2" in splits:
        print("WARNING: holdout2 is sealed: final measurement only; never tune against it.")
    for u in unavailable:
        print(f"unavailable {u}")
    for d in detail:
        if d["outcome"] in ("miss", "false"):
            print(f"  {d['outcome']:5} {d['id']} [{d['split']}]")
    if args.json:
        with open(args.json, "w", encoding="utf-8") as f:
            json.dump({"binary": BIN, "tolerance": args.tolerance, "target": args.target, "target_counts": counts, "splits": result,
                       "cases": detail, "unavailable": unavailable}, f, indent=2)
    return 2 if unavailable else 0


if __name__ == "__main__":
    sys.exit(main())
