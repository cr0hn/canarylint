"""Runs the scanner over the multi-file scenario corpus and prints per-scenario results.

Usage: python3 scripts/eval_scenarios.py   (from the repository root)

Environment:
  AGENTCANARY_BIN  scanner binary, default ./target/debug/agentcanary

For each directory under tests/eval/scenarios/ that holds an expected.json:
  - hit:   an expected rule/file/line entry matched by a finding (one finding consumed per entry)
  - miss:  an expected entry with no matching finding
  - false: a must_not_report rule appears among the findings for the scenario
  - extra: an unmatched finding not covered by must_not_report (unreviewed)
  - error: the scenario could not be run (missing binary, scan error or malformed expected.json)
Exit status: 0 all expected entries hit and no false, 1 otherwise, 2 when any scenario errored.
"""
import json
import os
import subprocess
import sys
import traceback
import urllib.parse
from collections import Counter

B = os.environ.get("AGENTCANARY_BIN", "./target/debug/agentcanary")
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SCENARIOS_DIR = os.path.join(ROOT, "tests", "eval", "scenarios")

REQUIRED_TOP_KEYS = ("scenario", "description", "files", "expected", "must_not_report")


def load_expected(path):
    """Parse and validate one expected.json; raise ValueError on malformed input."""
    with open(path, encoding="utf-8") as f:
        data = json.load(f)
    if not isinstance(data, dict):
        raise ValueError("top level must be an object")
    for key in REQUIRED_TOP_KEYS:
        if key not in data:
            raise ValueError(f"missing key {key!r}")
    if not isinstance(data["scenario"], str) or not isinstance(data["description"], str):
        raise ValueError("'scenario' and 'description' must be strings")
    if not isinstance(data["files"], list):
        raise ValueError("'files' must be a list")
    expected = data["expected"]
    must_not = data["must_not_report"]
    if not isinstance(expected, list) or not isinstance(must_not, list):
        raise ValueError("'expected' and 'must_not_report' must be lists")
    for i, entry in enumerate(expected):
        if not isinstance(entry, dict):
            raise ValueError(f"expected[{i}] must be an object")
        rule = entry.get("rule")
        file_rel = entry.get("file")
        line = entry.get("line")
        if not isinstance(rule, str) or not isinstance(file_rel, str) or isinstance(line, bool) or not isinstance(line, int) or line < 1:
            raise ValueError(f"expected[{i}] needs string 'rule', string 'file' and positive int 'line'")
    for i, rule in enumerate(must_not):
        if not isinstance(rule, str):
            raise ValueError(f"must_not_report[{i}] must be a string")
    return expected, must_not


def run_scanner(scenario_dir):
    """Run the scanner over a scenario directory; return the findings list."""
    proc = subprocess.run(
        [B, "check", scenario_dir, "--format", "json", "--preview"],
        capture_output=True, text=True, cwd=ROOT,
    )
    try:
        report = json.loads(proc.stdout)
    except json.JSONDecodeError:
        stderr = (proc.stderr or proc.stdout).strip().splitlines()
        detail = stderr[0] if stderr else f"no output (exit {proc.returncode})"
        return None, f"scanner output not JSON: {detail}"
    findings = report.get("findings")
    if not isinstance(findings, list):
        return None, "scanner JSON has no 'findings' list"
    parsed = []
    for f in findings:
        if not isinstance(f, dict):
            return None, "finding is not an object"
        rule = f.get("rule_id")
        path = f.get("path")
        if not isinstance(rule, str) or not isinstance(path, str):
            return None, "finding missing 'rule_id' or 'path'"
        start = f.get("start") or {}
        line = start.get("line") if isinstance(start, dict) else None
        if not isinstance(line, int):
            return None, f"finding {rule} missing start.line"
        # The scanner prints paths relative to the scanned directory.
        if urllib.parse.urlparse(path).scheme:
            path = urllib.parse.unquote(urllib.parse.urlparse(path).path)
        parsed.append((rule, os.path.basename(path), line))
    return parsed, None


def main():
    if not (os.path.isfile(B) and os.access(B, os.X_OK)):
        print(f"ERROR {B}: binary not found or not executable (build with: cargo build -p agentcanary-cli)")
        return 2
    try:
        names = sorted(
            d for d in os.listdir(SCENARIOS_DIR)
            if os.path.isdir(os.path.join(SCENARIOS_DIR, d))
            and os.path.isfile(os.path.join(SCENARIOS_DIR, d, "expected.json"))
        )
    except OSError as e:
        print(f"ERROR cannot list {SCENARIOS_DIR}: {e}")
        return 2

    totals = Counter()  # hit/miss/false/extra
    rows = []           # printable rows, one per scenario
    had_error = False
    failed_threshold = False

    for name in names:
        scenario_dir = os.path.join(SCENARIOS_DIR, name)
        exp_path = os.path.join(scenario_dir, "expected.json")
        try:
            expected, must_not = load_expected(exp_path)
        except (ValueError, json.JSONDecodeError, OSError) as e:
            rows.append(f"ERROR {name}: malformed expected.json: {e}")
            had_error = True
            continue
        findings, err = run_scanner(scenario_dir)
        if err is not None:
            rows.append(f"ERROR {name}: {err}")
            had_error = True
            continue

        # Multiset of finding keys so each finding is consumed at most once.
        available = Counter(findings)
        missed = []
        for entry in expected:
            key = (entry["rule"], os.path.basename(entry["file"]), entry["line"])
            if available[key] > 0:
                available[key] -= 1
                totals["hit"] += 1
            else:
                missed.append(f"{entry['rule']} {os.path.basename(entry['file'])}:{entry['line']}")
                totals["miss"] += 1
        false_rules = [rule for rule in must_not
                       if any(r == rule for r, _, _ in findings)]
        totals["false"] += len(false_rules)
        forbidden = set(must_not)
        # A rule may be expected at one location and produce unrelated
        # findings elsewhere. Do not silently hide these unreviewed results.
        extras = sorted(f"{r} {fn}:{ln}" for r, fn, ln in available.elements()
                        if r not in forbidden)
        totals["extra"] += len(extras)

        hit_here = len(expected) - len(missed)
        lines = [f"{name}  hit={hit_here} miss={len(missed)} false={len(false_rules)} extra={len(extras)}"]
        for m in missed:
            lines.append(f"    miss: {m}")
        for r in false_rules:
            lines.append(f"    false: {r}")
        for x in extras:
            lines.append(f"    extra: {x}")
        if missed or false_rules:
            failed_threshold = True
        rows.append("\n".join(lines))

    for text in rows:
        print(text)
    print(f"scenarios {len(names)}, hit {totals['hit']}, miss {totals['miss']}, "
          f"false {totals['false']}, extra {totals['extra']}")
    if had_error:
        print("error rows present: see ERROR lines above")
        return 2
    return 1 if failed_threshold else 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except SystemExit:
        raise
    except Exception:
        # A malformed corpus must be reported, never crash the runner.
        print("ERROR unexpected failure:")
        traceback.print_exc()
        sys.exit(2)
