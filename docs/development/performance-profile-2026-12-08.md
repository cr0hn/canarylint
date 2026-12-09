# Performance profile, 2026-12-08

Goal set by the owner: Ruff-like speed and memory. `agentcanary check
~/.cache/agentcanary-corpus/nanobot --preview` (153k lines of Python) took ~4.2 s
and ~1.9 GB peak RSS; the target is < 1 s and < 300 MB.

## Method

- Release build with debug symbols (`CARGO_PROFILE_RELEASE_DEBUG=true`), commit `49b4c07`.
- Wall time and peak RSS: `/usr/bin/time -l`, best of 3 runs. The Mac Studio ran other
  agents (load average 18-50 on 12 cores), so wall times carry +-20 % noise; user CPU and
  RSS are steadier.
- Per phase: temporary `Instant` + `ps -o rss=` marks in `scan.rs`, plus the existing
  `AGENTCANARY_TIMING` phases of the graph engine (instrumentation not committed).
  RSS on macOS does not shrink after a free, so the RSS column is the running peak.
- Hot functions: `sample <pid> 30 1` over a nanobot scan, inclusive samples per function
  on the main thread (1618 samples). `samply` and `heaptrack` are not installed.

## Per phase, nanobot, before (commit 49b4c07)

| Phase | Time | RSS after |
|---|---:|---:|
| Discovery + read | 37-104 ms | 18 MB |
| Rule files, ty oracle open, spec + versions | 17 ms | 27 MB |
| Parse (`Engine::add_file`, sequential) | 118 ms | 108 MB |
| Framework recognition + marking (adapters, `FileStructure`) | ~160 ms | 271 MB |
| IR lowering (already parallel) | 90-130 ms | 392 MB |
| ty type resolution (already parallel, salsa DB) | 0.7-1.5 s | 797 MB |
| Engine graph: collect nodes (`NodeSpec` builder) | 0.65 s | 1122 MB |
| Engine graph: Grafeo batch write (515k nodes, 757k edges) | 1.6-2.3 s | 1695 MB |
| Origin fixpoint (BFS over the graph) | 0.02 s | 1695 MB |
| Origins write-back to Grafeo | 0.05 s | 1717 MB |
| Adapters `run` (rest of `run_all`) | ~1.0 s | 1752 MB |
| Facts graph build (CLI, 60k nodes, Grafeo) | 0.31-0.54 s | 1856 MB |
| Rules (all of them) | 4 ms | 1856 MB |
| Suppressions, render, drop of engine and ty DB | 0.23 s | - |
| Agent config files | 19 ms | - |

## Top hot functions (main thread, inclusive)

| Samples | Share | Function |
|---:|---:|---|
| 928 | 57 % | `agentcanary_core::graph::GraphBuilder::build` (Grafeo writes, both graphs) |
| 810 | 50 % | `graph_engine::analyze` (engine graph: collect + build + solve) |
| 256 | 16 % | `facts_graph::build` (CLI facts graph) |
| 140 | 9 % | `ExposureAdapter::run`, of which `guardrail_writes` 79: a scan of every engine call per file (quadratic) |
| 98 | 6 % | drop of the ty `ProjectDatabase` (salsa) at exit |
| 52 | 3 % | drop of `Engine` (ASTs, on a grown stack) at exit |

ty runs on worker threads, so its 0.7-1.5 s is wall time not visible in these main-thread samples.

## Share of the Grafeo graph

- Time: Grafeo writes are 57 % of main-thread CPU. In wall time, engine graph build (collect +
  batch write) plus the facts graph were ~2.6 s of ~4.8 s instrumented.
- Memory: the engine graph build added ~900 MB of the 1.86 GB peak (325 MB of `NodeSpec` builder
  data, 572 MB of Grafeo store); the facts graph ~100 MB.
- Our own code: parse + marking + lowering ~390 MB, ty ~400 MB, adapters ~1 s.

What the engine graph is used for in production: only `solve`, a BFS that reads
`snapshot.out(node, [FLOWS_TO, SUMMARY, SUMMARY_DERIVED])` (0.02 s), and a write-back of
`origins` that no production code reads back (`GraphRows.graph` is read only by two unit
tests). No rule queries it: rules read the CLI facts graph (`RuleContext.graph`).

## Fixes applied (findings byte-identical)

1. `graph_engine.rs`: `Value` nodes no longer carry the five location props (`file`, `line`,
   `col`, `end_line`, `end_col`). Nothing reads them; the `Value` label is not in the facts
   graph that Cypher rules query. Saves ~340 MB on nanobot.
2. `exposure.rs`: engine calls grouped by file once instead of a scan of every call for every
   file (`guardrail_writes` and the `gradio_share` loop). Same calls, same order per file.

## After

| Project | real before | real after | user before | user after | RSS before | RSS after |
|---|---:|---:|---:|---:|---:|---:|
| nanobot | 4.23 s | 3.47 s | 7.93 s | 7.17 s | 1809 MB | 1459 MB |
| windows-mcp | 0.71 s | 0.61 s | 1.29 s | 1.20 s | 374 MB | 320 MB |
| crewai-studio | 0.18 s | 0.16 s | 0.31 s | 0.29 s | 128 MB | 118 MB |
| agent-service-toolkit | 0.16 s | 0.15 s | 0.26 s | 0.26 s | 123 MB | 119 MB |

After, nanobot per phase: collect nodes 0.44 s (to 1007 MB), Grafeo batch write 0.94 s
(to 1339 MB), `run_all` 2.98 s in total.

Verification: `--preview --format json` byte-identical on the 65 battery projects
(base vs new binary); `scripts/eval_battery.py --json` identical; `scripts/eval_scenarios.py`
output identical (9 scenarios, same 3 known misses before and after).

## Second round, 2026-12-09 (findings byte-identical)

3. Engine graph out of Grafeo (`graph_engine.rs`): one node id per IR value and two edge lists
   (full and secret-dropping), turned into a CSR for the fixpoint. File, function, block and
   call nodes, all properties, the `CALLS`/`CFG`/`DEF`/`USE`/`ARG_OF` edges and the `origins`
   write-back are gone: nothing read them (`GraphRows.graph` was read only by two unit tests,
   now rewritten to assert the same behaviour through the rows). Grafeo stays for the CLI facts
   graph that Cypher rules query.
4. ty asked less (`types.rs`): the oracle types a receiver only when some `{class}.{rest}` could
   pass `spec_knows` (`rest` is a dotted suffix of a spec sink, model-call source or adapter
   path, or ends in a model-call source entry). The answer is otherwise discarded, so this is
   exact. ty was already lazy (per-expression queries on unresolved calls only); skipping files
   with no framework import is not exact (a receiver typed across modules), so not done.
5. Exit teardown (task C) not done: the engine and the ty DB are dropped inside
   `scan::scan_files`, a library function also used by tests; skipping the drop needs a CLI-only
   flag through `ScanOptions` (CLI crate, owned by another task at the time).

| Project | base (fde4e47) | after 3 | after 4 |
|---|---:|---:|---:|
| nanobot | 3.41 s / 1441 MB | 2.36 s / 968 MB | 2.20 s / 951 MB |
| windows-mcp | 0.70 s / 314 MB | 0.47 s / 235 MB | 0.38 s / 211 MB |
| crewai-studio | 0.16 s / 117 MB | 0.12 s / 97 MB | 0.11 s / 92 MB |

Best of 3 real time / peak RSS, `/usr/bin/time -l`. nanobot phases after 4
(`AGENTCANARY_TIMING`): lowering 0.06 s, types 0.38 s (0.51 s after 3), collect-nodes 0.35 s,
fixpoint 0.00 s, facts graph (Grafeo) 0.26 s.

Verification per step: `--preview --format json` byte-identical on the 65 battery projects,
`scripts/eval_battery.py --json` identical, `scripts/eval_scenarios.py` output identical.

## Remaining costs toward < 1 s / < 300 MB

- `collect-nodes` (0.35 s): no longer graph writes; it is spec planning (`plan_call`), the
  per-function seed/gate maps and the summaries. Profile it next.
- ty: 0.38 s and a large share of the RSS (salsa DB with typeshed and every inferred scope).
  Options: answer typing from the facts layer first for more shapes, or drop ty's memo tables
  for a file once its calls are resolved.
- Facts graph build in Grafeo: ~0.26 s.
- Marking + lowering: ~285 MB; the per-file `FileStructure` and IR stay alive for the whole
  scan.
- Exit: dropping the ty DB and the ASTs (see 5).
- Parse is sequential (118 ms); parallel parsing would save ~90 ms.

## Third round, 2026-12-09 (findings byte-identical)

6. Facts graph built only when a selected rule reads it (`Rule::reads_graph`, true only for the
   user rule-file kinds: Cypher, query, pattern). Built-in rules never read `RuleContext::graph`,
   so a scan without a rule file skips Grafeo entirely (~0.25 s, ~100 MB on nanobot). The
   in-memory replacement of Grafeo was not needed.
7. `ScanOptions::skip_teardown`, set only by the CLI: the engine, ty database and model are
   leaked at the end of the scan instead of dropped (~0.1 s). Tests keep freeing.
8. `agentcanary_python::par_map` (ordered, panics resumed): parsing (`Engine::add_files`, call ids
   offset at registration), recognition and lowering run in parallel. Recognition parsed every
   file twice; now once. nanobot: parse 0.12 -> 0.03 s, recognize 0.26 -> 0.04 s.

| Project | base (826040b) | after |
|---|---:|---:|
| nanobot | 2.26 s / 907 MB | 1.46 s / 796 MB |
| windows-mcp | 0.38 s / 211 MB | 0.28 s / 192 MB |
| crewai-studio | 0.11 s / 90 MB | 0.09 s / 86 MB |

Memory breakdown, nanobot (RSS after each phase, temporary instrumentation; a run with ty off
peaks at 484 MB against 839 MB with it): ty ~340 MB; ours ~455 MB: parse (ASTs + texts) ~85 MB,
recognition contexts (`FileContext`: module, text copy, semantic model per file) ~125 MB,
marking ~35 MB, IR lowering ~120 MB, collect-nodes ~50 MB, adapters ~20 MB.

## Remaining toward < 1 s / < 300 MB

- ty: ~0.4-0.6 s wall and ~340 MB. The largest single item.
- collect-nodes (0.35 s), hot spots from `sample`: `ModuleResolver::resolve_bound` /
  `follow` / `locate` (~130 of 385 samples, called per call in the `bound_through_class` and
  `guarded_args` closures, inside the validated-params fixpoint, never memoized),
  `validation::validated_params` + `call_events` (~90), `plan_call` (~50). Memoizing
  `resolve_bound` per `(file, callee)` is the next step.
- Marks 0.17 s and adapters 0.24 s, sequential.
- Memory: the recognition `FileContext` keeps a second AST and a text copy per file for the whole
  scan; the engine already holds both. Sharing them saves ~125 MB.

## Fourth round, 2026-12-09 (findings byte-identical)

The Mac Studio ran at load average 38-72 during this round, so wall times carry more noise than
before; RSS is steady.

9. `ModuleResolver::resolve_bound` memoized per `(file, callee)` (a `RefCell` map per calling
   file). nanobot collect-nodes 0.35 -> 0.24 s.
10. Framework recognition reuses the engine's parse (`Engine::shared_module`, an `Arc<Module>`)
    instead of parsing every file a second time. Every engine file is `.py`, so the parse is the
    same. The text copy in `FileContext` stays (a few MB). -70 MB on nanobot.
11. Lowering and ty typing are cached apart from the graph rows (`Engine::typed_irs`): marks do
    not change them, so dispatch rounds that re-solve the graph no longer lower and type again.
    The ty oracle is taken out of the engine once the IRs are typed and dropped on a background
    thread, so its memory is reused by the later phases. `fill_validation_facts` runs per file
    in parallel (`par_map`, appended in file order; ~0.07 s sequential before).

| Project | base (f05e28a) | after 9 | after 10 | after 11 |
|---|---:|---:|---:|---:|
| nanobot | 1.46 s / 797 MB | 1.35 s / 799 MB | 1.30 s / 730 MB | 1.54 s* / 697 MB |
| windows-mcp | 0.28 s / 190 MB | 0.25 s / 189 MB | 0.25 s / 178 MB | 0.26 s / 170 MB |
| crewai-studio | 0.08 s / 85 MB | 0.08 s / 84 MB | 0.07 s / 83 MB | 0.08 s / 80 MB |

Best of 3 real time / peak RSS. *Measured at load average ~40 against ~20 for the earlier
columns; per-phase timings did not get slower.

Measured and not kept:

- ty queries scheduled one file at a time (`par_map`) instead of static chunks per worker: no
  difference beyond noise in an interleaved A/B (0.50-1.50 s both ways at load 70).
- Marking (~0.08 s over 15 adapters) and adapter `run` (~0.13 s) per file in parallel: each
  adapter marks through `&mut Engine` and `run` appends to the shared `Model`, some reading what
  earlier adapters wrote. Doing it exactly means splitting every adapter into a read pass and an
  apply pass, inside the adapter code (owned by other tasks at the time). Not done.

nanobot `run_all` breakdown after this round (temporary instrumentation): recognition +
`MarkMaps` + marks 0.18 s, graph (lowering 0.07, ty 0.38, collect-nodes 0.24) ~0.76 s, adapters
`run` 0.13 s, `fill_*` 0.11 s.

## Remaining toward < 1 s / < 300 MB (after round four)

- ty is still the largest item (~0.4 s wall, most of the remaining ~300 MB above ours). Not
  measured this round: limiting the ty project to framework-importing files and their imports,
  and ty's own memory knobs. ty is already lazy per query; the oracle now frees right after use.
- Freeing per-file data early (step 4 of the brief): the typed IR and the recognition contexts
  are read again if any mark invalidates the graph, so dropping them needs a "no more marks"
  point in `run_all`. Not done.
- Overlap: lowering + ty need only `&Engine` and could run on a thread while recognition and
  `MarkMaps` run (~0.1 s).

## Fifth round (2026-12-09): ty opt-in

- ty answers ~6.6k queries on nanobot (mostly `pathlib.Path.*`) and changes no finding on the 65 battery projects (full JSON byte-identical with it off).
- It is now opt-in (`type-inference = true` / `--type-inference`), off by default: nanobot 0.95 s / 418 MB off, 1.53 s / 741 MB on (load 16).
- Tried and dropped: typing beside recognition (no measurable gain, ty already uses every core); limiting ty to the framework import closure (700 -> 670 MB, no time gain, misses sinks in sibling modules).
