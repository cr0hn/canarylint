# Development documents

| Document | What it is |
| --- | --- |
| `engine-architecture.md` | Design of the analysis engine: IR, graph, specs, framework models |
| `engine-reference.md` | The Python engine API as implemented (wins over `contracts.md` on the engine) |
| `contracts.md` | Interfaces between the crates and the IR |
| `rules-backlog.md` | What each rule must detect and its false-positive boundary |
| `adr-unrecognized-sdk-calls.md` | Decision: how a model call that no adapter recognizes is identified |
| `custom-rules-format.md`, `custom-rules-query.md`, `custom-rules-cypher.md` | Custom rules: patterns, queries, Cypher |
| `verification.md` | How the analyzer is verified |
| `evaluation-protocol.md` | How detection and false findings are measured |
| `corpus.md` | The real projects used for measurement, pinned to commits, and how to fetch them |
| `blind-agent-brief.md`, `blind-agent-analysis-2026-12-09.md` | Blind labelling of real projects and what it measured |
| `rule-precision-2026-12-09.md`, `holdout4-results-2026-12-09.md`, `competitors-2026-12-09.md` | Measurements cited by the README |
| `performance-profile-2026-12-08.md` | Where scan time and memory go |

Framework research is in `docs/frameworks/`. Measurement scripts are in `scripts/`
(`eval_battery.py`, `eval_scenarios.py`, `eval_real_projects.py`, `eval_bench.py`); the corpora
default to `~/.cache/agentcanary-corpus*` and `scripts/bench_fetch.py` downloads the benchmark files and `fetch_corpus.py` the pinned corpora.
