# Engine architecture: dataflow core on Grafeo

Status: design, 2026-12-06. Replaces the per-call AST engine (`agentcanary-python/src/engine.rs` `Scope`),
the hand-written `agentcanary-core/src/graph.rs`, the Rust tables (`SINK_TABLE` flow.rs:9,
`CTOR_TABLE` recognize.rs:49, `DESTRUCTIVE_TABLE` recognize.rs:106, `RECOGNIZED_RUN_SUFFIXES`)
and the second name resolver (recognize.rs `Walker`). Kept: ruff parser, `Model` as the rule
contract, CLI, pattern and query rules. Assumes the origin set (`OriginSet`, ir.rs) has landed.
Evidence: an architecture review of the engine and a Grafeo benchmark (612k nodes, 1.5M edges, bulk build about 1 s); the raw notes are not published.

## 1. Graph schema

One in-memory `GrafeoDB` per scan (`grafeo 0.6.3`, features `cypher`), wrapped by
`agentcanary_core::graph::AnalysisGraph`. Label and relationship names are constants in
`agentcanary_core::graph::schema` and are the only names the code uses.
**Rule: names that start with `_` are internal**. Cypher rules may read them but get no
stability promise. Everything else is the public schema documented in the README.

Common properties on every located node (public): `file` (display path), `line`, `col`
(1-based, the same convention as `position.rs`), `end_line`, `end_col`. Internal: `_src`
(SourceId), `_start`, `_end` (byte span).

Public node labels:
| Label | Properties (besides location) |
|---|---|
| `File` | `path`, `parse_ok` |
| `Function` | `name`, `qualname`, `is_module`, `is_tool`, `complete`, `incomplete_reason` |
| `Call` | `callee` (qualified name or null), `resolved`, `in_loop` (`no`/`bounded`/`unbounded`) |
| `Arg` (also `Value`) | `pos` (-1 for keyword), `keyword`, `origins` |
| `Value` | `name` (bound name or null), `origins` (list of origin labels, e.g. `["model-output"]`) |
| `Source` (on the `Value` of a call result or tool param) | `origin`, `spec` (spec entry id) |
| `Sink` (extra label on `Call`) | `kind` (`shell`, `sql`...), `spec`, `arg` (dangerous arg description) |
| `Sanitizer` (extra label on `Call`) | `spec`, `clears` (list of sink kinds) |
| `Agent`, `Tool`, `ModelInvocation`, `McpServer`, `Guardrail` | the fields of the `ir.rs` struct, labels as strings |
| `Flow` | `origin`, `origins`, `sink`, `kind`, `confidence` (one per `Model.flows` entry) |
| `Fact` | `kind` (`fail-open`, `validation-discarded`, ...), plus the variant's fields |

Public relationships:
| Type | From → To | Meaning |
|---|---|---|
| `CONTAINS` | File→Function, Function→Call, Function→Function | lexical nesting |
| `CALLS` | Call→Function | resolved callee (same file or cross-file) |
| `ARG_OF` | Arg→Call | argument; `pos`/`keyword` repeated on the edge |
| `PARAM_OF` | Value→Function | parameter `pos`, `name` |
| `RESULT_OF` | Value→Call | value produced by the call |
| `FLOWS_TO` | Value→Value | data may flow (assignment, composition, propagator, arg→param, summary) |
| `FLOW_SOURCE` / `FLOW_SINK` | Flow→Value / Flow→Arg | endpoints of a materialized `Flow` |
| `USES_TOOL`, `HAS_GUARDRAIL`, `INVOKES` | Agent→Tool, Agent→Guardrail, Function→ModelInvocation | framework structure |
| `IMPLEMENTED_BY` | Tool→Function | tool body |

Internal: `_Block` nodes (CFG statement/condition), `_CFG`, `_CFG_TRUE`, `_CFG_FALSE`,
`_CFG_EXC` edges, `_DEF`/`_USE` (Block→Value / Value→Block), `_SUMMARY` (Arg→Value call result,
derived), properties `_origin_bits` (u8 mirror of `origins`), `_spec_flags`.
Origin sets are written once as a list. If Grafeo list properties turn out awkward in Cypher
(`'model-output' IN v.origins`), the fallback is one boolean per origin (`from_model_output`).
Measure this in step 2.

## 2. Pipeline

| # | Phase | Threads | Output |
|---|---|---|---|
| 1 | Discover + read files | parallel IO (as today) | `DiscoveredFile` |
| 2 | Parse + per-file semantic model (scopes, bindings, imports, classes, `self.attr`) + CFG per function + lowering to `FileIr` (values, calls, args, local `FLOWS_TO` from reaching definitions over the CFG, `_DEF/_USE`) | **parallel per file** (`std::thread::scope`, chunked; `FileIr` is `Send`, no `Rc`/`RefCell`) | `Vec<FileIr>` in file order |
| 3 | Graph build in Grafeo, batch API, file order | **single thread** (spike: 1.0 s for 612k nodes/1.5M edges; 8 threads was slower) | `AnalysisGraph`, dense id map |
| 4 | Cross-file module resolution: import → `Function`; `CALLS` edges | single | call graph |
| 5 | Spec application: label `Source`/`Sink`/`Sanitizer` from callee qualnames + conditions; framework adapters mark tool params (`model-output`) and tool returns, add `Agent`/`Tool`/... nodes | single (adapters are cheap) | labelled graph |
| 6 | Intra fixpoint: origin bitsets along `FLOWS_TO` without call edges, killed at `Sanitizer` results for the kinds they clear; read **live** from a Grafeo snapshot (0.17 s measured) | parallel per function is possible (GrafeoDB is Send+Sync), start single | per-value bits |
| 7 | Summaries: Tarjan SCC on `CALLS` (own code; Grafeo algos ignore edge types), bottom-up per SCC: param_i→return, param_i→sink(kind,arg), source→return. Write `_SUMMARY` edges Arg→call result | single, worklist | summaries |
| 8 | Inter fixpoint: re-run phase 6 with `_SUMMARY` + arg→param `FLOWS_TO` edges (no return edges: returns only through summaries, so no unrealizable paths), bounded by budget | single | final bits → `origins` props (batch write) |
| 9 | Facts: build `Model` (flows from sink args with non-empty origins whose spec conditions hold; secrets; fail-open by CFG reachability; validation-discarded = def with no use), materialize `Flow`/`Fact` nodes | single | `Model` + graph |
| 10 | Rules: Rust (`RuleContext`), pattern, query, Cypher (read-only session) | sequential (rules are cheap; `Rule: Sync` allows parallel later) | violations |
| 11 | Findings: witness path from the graph (section 4), suppression, rendering | single | report |

Budgets: per function node cap (as today in `walk.rs`) and per-phase worklist cap. Hitting a cap marks
the function incomplete; it does not abort the scan.

## 3. Declarative spec

The embedded spec is `crates/agentcanary-core/spec/python.yaml` (stdlib and generic entries: sinks,
method tables, generic hints, sanitizers, validators, propagators) plus one file per framework in
`crates/agentcanary-core/spec/frameworks/<slug>.yaml` (`types`, `sources`, framework `hints`,
`adapter_paths`): openai, anthropic, langchain, crewai, llamaindex, mcp, pydantic-ai, nvidia. All are
embedded with `include_str!` in the fixed order of `EMBEDDED_FILES` in `spec.rs` (generic file first,
then the frameworks in the order above) and concatenated into one embedded layer, so parallel work
on a framework touches only its own file. Each file is validated on its own (an error names the
file) and a duplicate id across files is a validation error. To add a framework, create its file and
add one line to `EMBEDDED_FILES`. The merged result is pinned by the snapshot test
`embedded_spec_equals_snapshot` (`crates/agentcanary-core/tests/fixtures/embedded-spec.snap`; regenerate
on purpose with `UPDATE_SPEC_SNAPSHOT=1`). It is parsed by
`agentcanary_core::spec` (serde). It uses YAML because users extend it inside `agentcanary-rules.yaml`,
which is already YAML. Callee matching = qualified name with dot-boundary suffix
(`recognize::boundary_suffix`, moved to core).

```yaml
version: 1
types:                     # replaces CTOR_TABLE; drives method resolution on bound objects
  - ctor: [openai.OpenAI, openai.AsyncOpenAI]
    type: openai.OpenAI
    attrs: { responses: openai.resources.responses.Responses,
             chat.completions: openai.resources.chat.completions.Completions }
sources:
  - id: openai.responses.create
    call: openai.resources.responses.Responses.create
    origin: model-output   # origin of the call result
    model_call: true       # replaces RECOGNIZED_RUN_SUFFIXES
sinks:
  - id: subprocess.shell
    call: [subprocess.run, subprocess.call, subprocess.check_call, subprocess.check_output, subprocess.Popen]
    kind: shell
    arg: { pos: 0, kw: args }        # only this argument; timeout=/cwd= never count
    when: { kw: shell, equals: true }
    destructive: true                # replaces DESTRUCTIVE_TABLE
  - id: subprocess.argv
    call: [subprocess.run, subprocess.Popen]
    kind: shell
    arg: { pos: 0, kw: args, head: true }   # a list literal: only argv[0] counts
    when: { kw: shell, absent_or: false }
    confidence: medium
  - id: dbapi.execute
    call: [sqlite3.Cursor.execute, psycopg2.cursor.execute, mysql.connector.MySQLCursor.execute]
    kind: sql
    arg: { pos: 0, kw: sql }         # parameters (arg 1) are safe by design
  - id: builtins.eval
    call: [eval, exec, compile]
    kind: dynamic-code
    arg: { pos: 0 }
    destructive: true
sanitizers:
  - id: shlex.quote
    call: shlex.quote
    clears: [shell]
  - id: scalar-casts
    call: [int, float, bool, len]
    clears: all
propagators:               # result carries the union of the listed inputs
  - { call: str, from: [arg0] }
  - { call: str.join, from: [receiver, arg0] }   # " ".join(xs); xs element taint = container taint
  - { call: str.format, from: [receiver, args] }
unknown_calls: propagate   # owner decision, see open questions; `kill` reproduces today
```

Sections beyond the example, all in the embedded file and applied today:

- `known_base_methods`: method names on a resolved, recognized base object (`cursor.execute`);
  the base pins the library, so the method pins the sink kind. Last matching entry wins.
- `unambiguous_methods`: method names of calls whose callee did not resolve, only when the name
  belongs to one sink kind (`executemany`, `rmtree`, `urlopen`). `run`, `get`, `open` stay out.
- `adapter_paths`: named groups of exact effective paths the framework adapters look up
  (`openai-agents.run`, `pydantic-ai.tools`, ...).
- `sources[].model_call: true` lists the callee suffixes that are model requests or agent runs
  (replaces `RECOGNIZED_RUN_SUFFIXES`); `types` binds constructors to canonical types.

`arg` and `when` (sinks and both method sections, applied in `fill_sink_flows`):

- No `arg` means every argument counts. `arg: {pos, kw, head}` selects only those arguments:
  `pos` counts positional arguments (one index or a list), `kw` is the same data passed by
  keyword. `arg: {}` selects none (the data is the receiver, e.g. `Path.unlink`).
- `head: true`: when the argument is a list or tuple literal (an argv) only its first element is
  the program and counts. A fixed program (`["ls", out]`) is not a finding; a fixed shell or
  interpreter (`["bash", "-c", out]`) still is. Only the syntax of the first element is checked.
- `when: {kw, equals | absent_or}` is evaluated on the call's keyword: `equals: true` holds for
  literal `True` and for a dynamic value (it may be true); `absent_or: false` holds when the
  keyword is absent or literal `False`; a dynamic value does not hold it.
- Several entries for one name apply together: an argument is a flow when any entry whose `when`
  holds selects it, at that entry's `confidence` (default high). A name with no entry, or a
  method with no entry, keeps every argument.

Extension: `agentcanary-rules.yaml` may hold a top-level `spec:` with the same schema. Merge order:
embedded → embedded packs (Pro) → user files. An entry with an existing `id` replaces it, and
`disable: [id, ...]` removes entries. Errors name the file and entry id (exit 2, like rule files).
Sink kinds are the closed `Sink` enum (new kinds would need new rules; user sinks may use `other`
or an existing kind).

Implemented (step 10). `spec:` is parsed from the same file by `rules_file::load_pack` into a
`SpecLayer` (validated alone, errors prefixed with the file). `Spec::with_layers(&[SpecLayer])`
merges onto the embedded spec at the raw-entry level: `disable` first (an id that matches nothing
is an error), then replace-or-add by `id` (`types` by `type`, `adapter_paths` by group name;
`propagators` have no id and are appended; `unknown_calls` is overridden when present).
`RuleRegistry::add_pack` keeps the pack layers and checks the merge at add time.

Delivery: the effective spec is built once per scan (`scan::with_effective_spec`: embedded →
registry packs → the scan root's file) and installed with `spec::scoped(Arc<Spec>, body)`.
`spec::python()` returns the `Arc<Spec>` of the enclosing scope, else the embedded one. This is a
per-thread scoped handle, restored on exit (also on panic), not a process global: nothing is
ever mutated in place, and two scans on different threads cannot see each other's spec. Threading
`&Spec` explicitly would touch about 60 call sites in `recognize.rs`, the framework adapters and
the engine; it is the cleaner end state and can replace the handle later without changing the
YAML or the merge. Limits: work moved to another thread inside a scan would see the embedded spec
(the scan is single-threaded today); `agentcanary inventory` does not load the rule file, so it
uses the embedded spec.

## 4. Witness paths and incompleteness

Witness: for each `Flow`, BFS backwards on `FLOWS_TO`/`_SUMMARY` from the sink `Arg`, only through
values whose `_origin_bits` contain the flow's origin and never through a clearing `Sanitizer`
result, stopping at a `Source`. The predecessor map gives the shortest path (same technique as crefy's
`witness_path`). Each hop becomes `Evidence { kind: Step, span, message }`. Add `EvidenceKind::Step`;
`Source` and `Sink` stay the endpoints. Consecutive hops on one line collapse, at most 12 steps (middle elided
with a "… N steps" message). Fingerprints do not include evidence, so baselines stay stable.

Incomplete analysis is explicit and never silent:
- `Function.complete=false` + `incomplete_reason` (`budget`, `syntax-error`, `dynamic-call`,
  `unresolved-import`, `star-import`) in the graph, and a `CoverageNote` in `Model` (existing type).
- A value whose origin could not be determined has empty `origins` and stays `Origin::Unknown` (existing
  semantics: unknown ≠ clean).
- A flow whose witness crosses an incomplete function or an `unknown_calls: propagate` hop gets
  confidence at most `medium`. The witness step message says why.

## 5. Rule API and RuleRegistry

```rust
// agentcanary-core::rule
pub struct RuleContext<'a> { pub model: &'a Model, pub graph: &'a AnalysisGraph }
pub trait Rule: Send + Sync {
    fn metadata(&self) -> &RuleMetadata;            // fields become Cow<'static, str>
    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>);
}
// agentcanary-core::graph
impl AnalysisGraph {
    pub fn query(&self, cypher: &str) -> Result<Rows, GraphError>; // read-only session, as crefy
    pub fn snapshot(&self) -> Snapshot<'_>;                       // live typed edge reads
    pub fn witness(&self, flow: &Flow) -> Vec<Evidence>;
    pub fn node_at(&self, source: SourceId, span: Span) -> Option<NodeId>;
}
```
Rust rules therefore see `Model` plus the full graph: at least what YAML (Model lists, `calls`) and
Cypher (graph) see. Pattern, query and Cypher rules are implemented as `Rule`s
(`PatternRule`, `QueryRule`, `CypherRule`) so one loop runs all of them.

`cypher:` kind in `agentcanary-rules.yaml`: `statement_writes` pre-check, then execute on a session
with `Identity::new(..,[Role::ReadOnly]).with_external_access(false)`. Columns must be unique. Each row
is one finding. Location: a returned node with `file`/`line` (first such column) or explicit `file`/`line`
columns. Without one, it is a configuration error. Row cap per rule (default 1000) reported as a coverage note.

```rust
// agentcanary-cli
pub struct RuleRegistry { /* rules: Vec<Box<dyn Rule>>, spec: Spec */ }
impl RuleRegistry {
    pub fn builtin() -> Self;                                   // agentcanary-rules + embedded spec
    pub fn add_rule(&mut self, rule: Box<dyn Rule>) -> Result<(), String>;  // duplicate id = error
    pub fn add_pack(&mut self, name: &str, yaml: &str) -> Result<(), String>; // same loader as user files
}
pub fn main_with(registry: RuleRegistry) -> ExitCode;          // whole CLI: check, rules, explain
```
`src/main.rs` becomes `main_with(RuleRegistry::builtin())`. User rule files are loaded on top of the
registry at scan time, as today. `rules`/`explain` list registry rules (and read
`metadata.lifecycle`, which fixes the hard-coded `stable` bug).

### Pro branch (owner decision)

Branch `pro`, never merged into `main`, rebased on it. It only adds files:
```
crates/agentcanary-pro/Cargo.toml       # lib + [[bin]] name = "agentcanary-pro"
crates/agentcanary-pro/src/lib.rs       # pub fn register(r: &mut RuleRegistry) -> Result<(), String>
crates/agentcanary-pro/src/main.rs      # main_with({ let mut r = builtin(); register(&mut r)?; r })
crates/agentcanary-pro/src/rules/*.rs   # Rust rules
crates/agentcanary-pro/packs/*.yaml     # pattern/query/cypher rules + spec: entries, include_str!
crates/agentcanary-pro/tests/*.rs
```
`main` must expose and keep stable: workspace `members = ["crates/*"]` (so no edit to the root
`Cargo.toml`); `RuleRegistry::{builtin, add_rule, add_pack}`; `main_with`; `Rule`, `RuleContext`,
`RuleMetadata`, `Violation`, `AnalysisGraph`, `schema` constants; the pack YAML format; and
`agentcanary_cli::testing::scan_with(registry, &[(path, text)]) -> Report` for Pro tests. The only expected
rebase conflict is `Cargo.lock`. Resolve it by taking `main`'s copy and running `cargo build`. The eval scripts
already take `AGENTCANARY_BIN`, so they run against `agentcanary-pro` unchanged.

## 6. Migration plan

Gates for every step: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
`cargo test --workspace --locked`, and the three `scripts/eval_*.py` with numbers recorded in the
commit message, never worse than the previous step (real-projects needs the `/tmp` corpus). One commit per step.
"∥" = can run in parallel with the listed steps (disjoint files).

1. **Toolchain 1.100 + grafeo dep.** `rust-toolchain.toml`, `rust-version`, `grafeo` in workspace and
   core `Cargo.toml`, `Cargo.lock`. Nothing uses it yet.
2. **AnalysisGraph on Grafeo.** Rewrite `core/src/graph.rs` (+ `graph/schema.rs`): builder (batch),
   location props, `query` read-only, `snapshot`, BFS witness; unit tests incl. list-property and
   read-only rejection. Delete old `Graph`, `ControlFlowProjection`/`append_to_graph` in
   `control_flow.rs`. ∥ 3, 4.
3. **Labels in one place.** `as_str`/`parse` for `Origin`, `Sink`, `FlowKind`, `LoopBound`, `Severity`,
   `Confidence` in core; delete the copies in `custom_rules.rs`, `query_rules.rs`, `render.rs`. ∥ 2, 4.
4. **Spec, behaviour-equivalent.** `core/src/spec.rs` + `spec/python.yaml` holding today's tables
   (no `arg`/`when`); `flow::sink_of`, `is_destructive_call`, `ctor_tag`, `is_recognized_run_call`
   read the spec. Delete `SINK_TABLE`, `DESTRUCTIVE_TABLE`, `CTOR_TABLE`, `RECOGNIZED_RUN_SUFFIXES`. ∥ 2, 3.
5. **Semantic model (no consumers).** `python/src/semantic.rs`: scopes, bindings, imports, classes,
   `self.attr`; parity tests against `ImportTable` and the `Walker` on fixtures. ∥ 2, 3, 4.
6. **Sink arguments and conditions.** Add `arg`/`when` to the spec and apply them in `fill_sink_flows`
   (frameworks/lib.rs). Regression tests: `timeout=out`/`cwd=out` give no AGL101, `shell=True` with arg0 does. After 4.
7. **Sanitizers and propagators in the current engine.** Apply spec entries at the unknown-call point
   (engine.rs ~2283); tests `str(out)`, `" ".join([out])`, `shlex.quote(out)`. After 4. ∥ 8.
8. **RuleRegistry + RuleContext.** `Rule` signature change across the 24 rules (mechanical);
   `RuleMetadata` to `Cow`; `main_with`; members glob; pattern/query rules become `Rule`s; lifecycle fix.
   The graph in the context is a *facts graph* projected from `Model` (File, Function, Call, Arg, Flow,
   Agent, Tool, Fact). After 2, 3.
9. **Cypher rules + README schema.** `cli/src/cypher_rules.rs`, loader branch in `rules_file.rs`;
   e2e test over a Python fixture; `testing::scan_with`. After 8.
10. **User spec extension.** `spec:` section in `agentcanary-rules.yaml`, `add_pack`, merge/disable,
    errors. After 6, 8.
11. **Walker → semantic model.** `recognize.rs` resolves through `semantic.rs`; delete Walker resolution.
    After 5. ∥ 8–10.
12. **Lowering to FileIr.** `python/src/ir_lower.rs`: values, calls, args, reaching definitions over
    `control_flow.rs` (bounded loop fixpoint, `_CFG_EXC` edges, incomplete flag). Unit tests only. After 5.
13. **Graph engine in shadow mode.** Build Grafeo from `FileIr`, apply the spec (phase 5), intra
    fixpoint (phase 6), produce `CallInfo`-shaped rows so the adapters keep their contract. Env
    `AGENTCANARY_ENGINE=graph`; a test diffs both engines over `tests/eval` fixtures, with the diffs documented.
    After 2, 4, 12.
14. **Adapters mark on the graph.** `MarkMaps` targets graph nodes (tool params, model-call results);
    run 200-file benchmark (today 13.7 s) and stop + report if not faster. After 13.
15. **Switch default to graph engine; delete old evaluator.** Remove `Scope`, `Value`, `PreludeTimeline`,
    `call_marks`, `RefCell`/`Rc`, `imported_return_origin`, `validate_expression` path; facts phase 9
    builds `Model` from the graph; the facts graph of step 8 becomes the real graph. Only when the eval is at least as good. After 14.
16. **Witness paths.** `EvidenceKind::Step`, BFS from section 4 into every flow finding; render in
    text/JSON/SARIF (`codeFlows`). After 15.
17. **Same-file summaries.** `CALLS`, SCC, `_SUMMARY`, arg→param edges (phases 7–8). Regression:
    helper `def run(c): subprocess.run(c, shell=True)` called with model output. After 15.
18. **Cross-file summaries.** Module resolver (paths, relative imports, `__init__` re-exports) in
    `semantic.rs`; cross-file `CALLS`. After 17.
19. **AGL305 and AGL304 on the graph.** Fail-open = handler `_Block` reaching a sensitive call with no
    raise on the path; validation-discarded via `_DEF` without `_USE`. Delete `CONTROL_WORDS`,
    `fail_open_signals`, `sink_sensitive`, `reaches_sensitive_operation`, textual heuristics. After 15. ∥ 17.
20. **Parallel per-file phase 2 + perf pass.** `std::thread::scope` over files; remove
    `Function::calls()` cloning; measure the benchmark and RSS. After 15. ∥ 17–19.
21. **Cleanup and docs.** Stale comments (frameworks/lib.rs:24-31), `ModelSource.path`, `engine-*.md`
    notes, README schema examples, project state note.

## 7. Risks and what to measure

- **Grafeo maturity** (0.6.x, recent, pinned Rust 1.100): API churn, bugs. Pin `=0.6.3`, keep all
  Grafeo calls inside `AnalysisGraph`, so a swap touches one module.
- **Unverified API surface**: list properties in Cypher, multi-label nodes, id density after deletes,
  query timeout/cancellation (none seen). Steps 2 and 9 test these first.
- **User Cypher blowups**: variable-length paths (`*1..10` gave 1.47M paths in 0.24 s on the spike; worse
  on dense graphs). Mitigate with a row cap and a documented max depth. A timeout needs Grafeo support.
- **Precision drop** from `unknown_calls: propagate` and from summaries reaching more sinks. Watch the
  "false"/"extra" counts in eval_scenarios and real-projects per step.
- **Determinism**: findings order and witness choice must not depend on threads. Build single-threaded
  in file order and break BFS ties by node id.
- **Schema as public contract at v0.1**: every rename becomes a breaking change for Cypher users.
- **Corpus in `/tmp`** is wiped on reboot, so real-project numbers may be missing at a gate (hygiene item in AGENTS.md).

Measure per step: 50- and 200-file benchmark wall time (today 1.36 s / 13.7 s), split by phase
(parse+lower, build, fixpoint, summaries, rules), peak RSS, count of incomplete functions and why,
eval numbers (hits/misses/false/extras), Cypher rule latency on the corpus.

## Open questions for the owner

1. Unknown calls: propagate taint with `medium` confidence (more recall, more FPs) or kill it (today)?
2. `subprocess.run(argv_list)` without `shell=True` and model-controlled arg0: report at medium, or not at all?
3. Promise schema stability from v0.1, or mark it experimental until 1.0?
4. Pro rule id prefix: reuse `AGL` (and the category digit) or a separate prefix (e.g. `AGP`)?
5. `serde_yaml` 0.9 is unmaintained: keep it, or switch to a maintained fork for spec + rules?
6. Cypher limits: is a per-rule row cap (default 1000) acceptable as the only guard for now?

### Provisional defaults (taken 2026-12-06 while the owner was away; reversible)

1. Unknown calls **kill** taint, as today; recall comes from explicit `propagators` in the spec.
2. `subprocess` without `shell=True`: report only when the program itself (argv[0]) is model-controlled, at `medium`.
3. Cypher schema marked **experimental** until 1.0.
4. Pro prefix: undecided; nothing Pro is built on `main`.
5. Keep `serde_yaml` 0.9 for now.
6. Row cap 1000 per Cypher rule is the only guard for now.
