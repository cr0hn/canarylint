# agentcanary internal contracts (v1, frozen for the first implementation pass)

Read this before touching any crate. Keep changes inside your owned files.
If a contract here is wrong or insufficient, stop and report it instead of
changing shared types silently.

## Dependency direction

`agentcanary-core` <- `agentcanary-python` <- `agentcanary-frameworks` <- `agentcanary-rules` <- `agentcanary-cli`.

`agentcanary-core` knows nothing about Python syntax or frameworks.

## Pipeline

1. `agentcanary-python` parses Python with `ruff_python_parser` / `ruff_python_ast`
   (pinned `=0.0.23`) and builds raw facts: imports resolved to qualified
   names, local bindings, bounded intraprocedural flow.
2. `agentcanary-frameworks` adapters turn raw facts into the normalized IR
   (`agentcanary_core::ir::Model`). Adapters never emit diagnostics.
3. `agentcanary-rules` rules implement `agentcanary_core::rule::Rule` and read only
   the `Model`.
4. `agentcanary-cli` discovers files, loads config, runs the pipeline, filters,
   applies suppressions and baseline, renders.

## Core types (already implemented in `agentcanary-core`)

- `model::{SourceId(u32), Span{start, end}}` byte offsets, half-open.
- `diagnostic::{Severity, Confidence, Lifecycle, Category, Certainty, EvidenceKind, Evidence, Diagnostic}`.
- `rule::{RuleMetadata, Violation, Rule}`; `Rule::check(&self, model: &Model, out: &mut Vec<Violation>)`.
- `fingerprint::fingerprint(path, source, &Diagnostic) -> String`.
- `ir::{Origin, Sink}` exist. `Origin` = ModelOutput | ToolResult | Secret | ExternalContent | UserInput | Unknown.
- `Origin::Unknown` means the analysis saw a value reach the sink but could not determine where it comes from. It never means sanitized.
- `Flow.origin` holds exactly one origin. A value carrying several origins (for example a secret that is also part of a model request) produces one `Flow` per origin; an adapter never picks one.
- `Sink` = Shell | DynamicCode | Sql | Filesystem | Network | Deserialization | Log | ToolReturn | Instruction | ModelRequest | Persistence | Other.

## IR to add in `crates/agentcanary-core/src/ir.rs` (owner: the "CoreIR" task)

Every type derives `Clone, Debug, PartialEq, Serialize, Deserialize`; enums use `#[serde(rename_all = "kebab-case")]`. `LimitValue`, `LimitFact`, `ModelInvocation` and `Model` do not derive `Eq`, because `LimitValue::Number(f64)` cannot. Rules must not rely on `Eq` on `Model`.

- `FlowKind` = Direct | Composed | ThroughCall | FunctionArgument | FunctionReturn.
- `Flow { origin, kind, sink, sink_span: Span, origin_span: Span, source: SourceId, confidence: Confidence }`
- `Agent { span, source, framework: String, name: Option<String> }`
- `Tool { span, source, framework: String, name: Option<String>, function: Option<FunctionRef>, approval: Option<Approval> }`
- `Approval { span: Span, source: SourceId, mechanism: String }` — an approval observed on the path into the tool.
- `FunctionRef { source: SourceId, span: Span, name: String }` — the implementing function of a tool.
- `ModelInvocation { span, source, framework: String, provider: Option<String>, in_loop: LoopBound, limit: Option<LimitFact> }`
- `LoopBound` = Bounded | Unbounded | NotInLoop.
- `LimitFact { name: String, value: LimitValue, span: Span }`; `LimitValue` = Disabled | Number(f64) | Other.
- `McpServer { span, source, framework: String, transport: Option<String>, executable: Option<String>, tls_verify_disabled: bool }`
- `Guardrail { span, source, framework: String }`
- `ToolParam { name: String, annotation: Option<String>, schema_constrained: bool }`; `Tool` gains `params: Vec<ToolParam>` (`schema_constrained` is true only when the framework validates the parameter through a recognized schema).
- `Fact = ValidationDiscarded { span, source, function: Option<FunctionRef> } | FailOpen { span, source, guarded_span: Span } | SecretSource { span, source, kind: String }`; `Model` gains `facts: Vec<Fact>`.
- `Flow` gains `function: Option<FunctionRef>`.
- `Tool.destructive: bool`, set by the adapter when the tool's implementation reaches a destructive operation.
- `Fact` also has `HardcodedCredential { span, source, parameter }`, `TlsVerificationDisabled { span, source, client }`, `TimeoutDisabled { span, source, call }` `LimitDisabled { span, source, limit }` and `PermissionChecksBypassed { span, source, mechanism }`. None of them carries a secret value.
- `Model` gains `policy: Policy { allowed_mcp_executables: Vec<String>, require_explicit_run_limit: bool }`.
- `Model { sources: Vec<ModelSource>, flows, agents, tools, model_invocations, mcp_servers, guardrails, coverage: Vec<CoverageNote> }`
- `ModelSource { path: String, text: String }` indexed by `SourceId`.
- `CoverageNote { source: SourceId, span: Option<Span>, framework: Option<String>, message: String }`

## Python facts (`agentcanary-python`) — OBSOLETE

> **Superseded.** This section describes an API that no longer exists.
> `docs/development/engine-reference.md` describes the engine as implemented and
> takes precedence over everything below in this section. Do not implement
> against `flow::taint`, `Taint`, `Aliases` or `taint_of_function`: they were removed.
> `SourceManager` and `flow::sink_of` still exist; `resolve_call_target` is still
> exported but adapters go through `CallInfo.qualname` instead.

The text below is kept only as a record of the first contract.

- `SourceManager::add(path, text) -> SourceId`, `text(SourceId) -> &str`, `path(SourceId) -> &str`.
- `Module` — one parsed file: `ast()`, `source()`, `calls()`, `functions()`.
- `Resolved` — qualified name of a call target, e.g. `os.system`, `openai.resources.chat.completions.Completions.create`, or `None` when shadowed or dynamic.
- `resolve::resolve_call_target(&Module, &ExprCall) -> Option<String>`.
- `flow::taint(src: SourceId, expr: &Expr) -> Taint` where `Taint = Origin(Origin) | Unknown`, tracking local aliases, f-strings, concatenation, containers and function arguments, with node and depth limits.
- Parsing uses `parse_unchecked_source`; syntax errors are returned, never panics.

## Adapters (`agentcanary-frameworks`)

- `Adapter` trait: `fn id(&self) -> &'static str; fn run(&self, input: &AdapterInput, model: &mut Model);`
- One file per family: `openai_direct` (OpenAI + Anthropic SDK), `openai_agents`, `pydantic_ai`, `langchain`, `crewai`, `mcp`.
- API facts live in constant tables at the top of each family file.
- Recognizing an unsupported construct adds a `CoverageNote`, never a finding.

## Rules (`agentcanary-rules`)

- Rule IDs and detection targets follow `docs/development/rules-backlog.md`.
- Metadata is declared once per rule in a `RuleMetadata` constant.
- `all_rules() -> Vec<Box<dyn Rule>>`.

## Quality bar

- `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings` must pass.
- No `unwrap`/`expect`/`panic` on input, no `unsafe`, no `todo!()`.
- Rule tests: positive, negative and unknown fixture for every rule.
- Never print a secret literal; messages carry the kind of value, not its content.
