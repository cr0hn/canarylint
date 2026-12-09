#!/usr/bin/env python3
"""Scores competitor tool outputs against the blind agent-practice labels.

Usage: python3 tools/score_competitors.py [--bench DIR] [--blind-dir blind-agent] [--sets FILE...] [--ours bat-agent2.json] [--json out.json]

Same matching as scripts/eval_battery.py: normalized relative path equal and
|line diff| <= 3. Blind labels with "scope": "out" are skipped. Stdlib only.
"""
import argparse
import json
import os
import sys
from collections import defaultdict
from dataclasses import asdict, dataclass, field
from typing import Callable

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
EVAL = os.path.join(ROOT, "tests", "eval")
SETS = ["real_projects.json", "holdout_real_projects.json", "probe_real_projects.json"]
NEAR = 3
DEFAULT_BENCH = os.path.expanduser("~/.cache/agentcanary-bench/competitors-2026-12-09")
TOOLS = ["autonomyproof", "bandit", "semgrep", "semgrep-python", "agentic-radar"]

Loc = tuple[str, int]


def near(path: str, line: int, entries: list[Loc]) -> bool:
    """Same test as eval_battery.near: same path, lines within NEAR."""
    return any(p == path and abs(ln - line) <= NEAR for p, ln in entries)


def rel(path: str, project_dir: str) -> str:
    if os.path.isabs(path):
        path = os.path.relpath(path, project_dir)
    return os.path.normpath(path)


def _line(v: object) -> int | None:
    return v if isinstance(v, int) else None


def _items(d: dict[str, object], key: str) -> list[dict[str, object]]:
    v = d.get(key)
    return [x for x in v if isinstance(x, dict)] if isinstance(v, list) else []


def parse_autonomyproof(d: dict[str, object], pdir: str) -> list[Loc]:
    out: list[Loc] = []
    for f in _items(d, "findings"):
        p, ln = f.get("file"), _line(f.get("line"))
        if isinstance(p, str) and ln is not None:
            out.append((rel(p, pdir), ln))
    return out


def parse_bandit(d: dict[str, object], pdir: str) -> list[Loc]:
    out: list[Loc] = []
    for f in _items(d, "results"):
        p, ln = f.get("filename"), _line(f.get("line_number"))
        if isinstance(p, str) and ln is not None:
            out.append((rel(p, pdir), ln))
    return out


def parse_semgrep(d: dict[str, object], pdir: str) -> list[Loc]:
    out: list[Loc] = []
    for f in _items(d, "results"):
        p, st = f.get("path"), f.get("start")
        ln = _line(st.get("line")) if isinstance(st, dict) else None
        if isinstance(p, str) and ln is not None:
            out.append((rel(p, pdir), ln))
    return out


def parse_radar(d: dict[str, object], pdir: str) -> list[Loc]:
    # agentic-radar emits a workflow graph without file/line locations: nothing locatable.
    return []


PARSERS: dict[str, Callable[[dict[str, object], str], list[Loc]]] = {
    "autonomyproof": parse_autonomyproof, "bandit": parse_bandit,
    "semgrep": parse_semgrep, "semgrep-python": parse_semgrep, "agentic-radar": parse_radar,
}


def load_projects(sets: list[str]) -> dict[str, str]:
    """name -> project dir, for the projects of the given set files (names under tests/eval)."""
    out: dict[str, str] = {}
    for fname in sets:
        with open(os.path.join(EVAL, fname), encoding="utf-8") as fh:
            data = json.load(fh)
        root = os.path.expanduser(data["corpus_root_default"])
        for p in data["projects"]:
            out[p["name"]] = os.path.join(root, p["name"])
    return out


def load_blind(name: str, blind_dir: str) -> list[dict[str, object]]:
    path = os.path.join(EVAL, blind_dir, name + ".json")
    if not os.path.isfile(path):
        return []
    with open(path, encoding="utf-8") as fh:
        found = json.load(fh).get("findings", [])
    return [b for b in found if b.get("scope") != "out"]


def load_tool(bench: str, tool: str, name: str, pdir: str) -> list[Loc]:
    """Findings of one tool on one project; radar files are named <project>.<framework>.json."""
    d = os.path.join(bench, tool)
    files = [f for f in os.listdir(d) if f == name + ".json" or f.startswith(name + ".")]
    out: list[Loc] = []
    for f in files:
        try:
            with open(os.path.join(d, f), encoding="utf-8") as fh:
                data = json.load(fh)
        except (OSError, json.JSONDecodeError):
            continue
        if isinstance(data, dict):
            out += PARSERS[tool](data, pdir)
    return out


@dataclass
class Result:
    projects: int = 0
    findings: int = 0
    on_target: int = 0
    hm_hit: int = 0
    hm_total: int = 0
    low_hit: int = 0
    low_total: int = 0
    seconds: int = 0
    kinds: dict[str, list[int]] = field(default_factory=dict)  # kind -> [hit, total], high+medium only

    def add_label(self, kind: str, high_med: bool, hit: bool) -> None:
        if high_med:
            self.hm_total += 1
            self.hm_hit += hit
            k = self.kinds.setdefault(kind, [0, 0])
            k[1] += 1
            k[0] += hit
        else:
            self.low_total += 1
            self.low_hit += hit


Blind = list[dict[str, object]]


def label_loc(b: dict[str, object]) -> Loc:
    return os.path.normpath(str(b["path"])), int(str(b["line"]))


def score(per_project: dict[str, tuple[list[Loc], Blind]]) -> Result:
    """per_project: name -> (findings, blind labels)."""
    r = Result(projects=len(per_project))
    for locs, blind in per_project.values():
        labels = [label_loc(b) for b in blind]
        r.findings += len(locs)
        r.on_target += sum(near(p, ln, labels) for p, ln in locs)
        for b in blind:
            p, ln = label_loc(b)
            r.add_label(str(b.get("kind")), b.get("confidence") in ("high", "medium"), near(p, ln, locs))
    return r


def score_ours(path: str, projects: dict[str, str], blind: dict[str, Blind]) -> Result:
    """agentcanary row from eval_battery --json: its own hit flag also counts evidence-trace matches."""
    with open(path, encoding="utf-8") as fh:
        ours = json.load(fh)["projects"]
    r = Result()
    for key, v in ours.items():
        n = key.split("/", 1)[1]
        if n not in projects:
            continue
        r.projects += 1
        labels = [label_loc(b) for b in blind[n]]
        locs = [(str(f[1]), int(f[2])) for f in v["findings"]]
        r.findings += len(locs)
        r.on_target += sum(near(p, ln, labels) for p, ln in locs)
        for b in v["blind"]:
            if (os.path.normpath(str(b["path"])), int(b["line"])) not in labels:
                continue  # label dropped since the run (scope "out"), keep rows comparable
            r.add_label(str(b["kind"]), b["confidence"] in ("high", "medium"), bool(b["hit"]))
    return r


def self_check() -> None:
    assert near("a.py", 10, [("a.py", 13)]) and not near("a.py", 10, [("a.py", 14)])
    assert not near("a.py", 10, [("b.py", 10)])
    assert rel("/c/proj/src/../a.py", "/c/proj") == "a.py" and rel("./x/a.py", "/c") == "x/a.py"
    s = score({"p": ([("a.py", 10), ("z.py", 1)], [
        {"path": "a.py", "line": 12, "kind": "k", "confidence": "high"},
        {"path": "a.py", "line": 50, "kind": "k", "confidence": "low"}])})
    assert (s.findings, s.on_target, s.hm_hit, s.hm_total, s.low_hit, s.low_total) == (2, 1, 1, 1, 0, 1)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--bench", default=DEFAULT_BENCH)
    ap.add_argument("--blind-dir", default="blind-agent", help="label dir under tests/eval")
    ap.add_argument("--sets", nargs="+", default=SETS, help="project list files under tests/eval")
    ap.add_argument("--ours", help="eval_battery --json output, adds the agentcanary row")
    ap.add_argument("--json")
    args = ap.parse_args()
    self_check()
    projects = load_projects(args.sets)
    blind = {n: load_blind(n, args.blind_dir) for n in projects}
    runtime: dict[str, int] = defaultdict(int)
    with open(os.path.join(args.bench, "runs.tsv"), encoding="utf-8") as fh:
        for row in list(map(str.split, fh))[1:]:
            runtime[row[0]] += int(row[3])
    results: dict[str, Result] = {}
    if args.ours:
        results["agentcanary"] = score_ours(args.ours, projects, blind)
    for tool in (t for t in TOOLS if os.path.isdir(os.path.join(args.bench, t))):
        results[tool] = score({n: (load_tool(args.bench, tool, n, d), blind[n]) for n, d in projects.items()})
        results[tool].seconds = runtime[tool]
    if args.json:
        with open(args.json, "w", encoding="utf-8") as fh:
            json.dump({t: asdict(r) for t, r in results.items()}, fh, indent=1)
    print("| tool | recall high+med | recall low | findings | per project | on-target | seconds |")
    print("|---|---|---|---|---|---|---|")
    for t, r in results.items():
        pct = 100 * r.on_target / r.findings if r.findings else 0
        print(f"| {t} | {r.hm_hit}/{r.hm_total} | {r.low_hit}/{r.low_total} | {r.findings} | "
              f"{r.findings / r.projects:.1f} | {r.on_target}/{r.findings} ({pct:.1f}%) | {r.seconds or 'n/a'} |")
    print()
    kinds = sorted({k for r in results.values() for k in r.kinds})
    print("| kind (high+med) | " + " | ".join(results) + " |")
    print("|---|" + "---|" * len(results))
    for k in kinds:
        tot = max(r.kinds.get(k, [0, 0])[1] for r in results.values())
        print(f"| {k} | " + " | ".join(f"{r.kinds.get(k, [0, 0])[0]}/{tot}" for r in results.values()) + " |")
    return 0


if __name__ == "__main__":
    sys.exit(main())
